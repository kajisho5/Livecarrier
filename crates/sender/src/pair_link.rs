//! 二重化の LAN の知らせ（#18、設計書 7.6）。
//!
//! - 相手の PC（現場ファイルの `pair.peer`）とだけ、UDP で知らせを送り合う。名前は引かない。ほかの宛先には送らない
//! - 受け取るのは、送り主の IP アドレスが `pair.peer` と同じものだけ。印（合言葉の HMAC）と時刻は中核の [`Watch`] が確かめる
//! - 知らせは 1 秒ごとに送る（[`SEND_EVERY`]）
//! - 合言葉はこの処理の中だけに持つ。記録・画面・エラー文には出さない

use livecarrier_core::ipc::Refusal;
use livecarrier_core::pair::{self, Clock, Heard, Notice, OutNotice, Watch, MAX_LEN};
use livecarrier_core::profile::{Pair, Role};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

/// 知らせを送る間隔。
pub const SEND_EVERY: Duration = Duration::from_secs(1);

/// 1回の見回りで読む知らせの数の上限（受け取りが詰まっても、送出の見張りを待たせないため）。
const READ_AT_MOST: usize = 64;

pub struct Link {
    socket: UdpSocket,
    peer: SocketAddr,
    passphrase: String,
    role: Role,
    clock: Clock,
    pub watch: Watch,
    last_sent: Option<Duration>,
}

impl Link {
    /// 知らせを受け取るポートを開く。相手が同じ PC（ループバック）ならループバックだけで受け取る。
    pub fn open(pair: &Pair, role: Role, passphrase: String) -> Result<Self, Refusal> {
        // 現場ファイルを読むときに確かめているので、読めないのは起きないはず
        let peer: SocketAddr = pair
            .peer
            .parse()
            .map_err(|_| Refusal::BadProfile { problems: 1 })?;
        let bind: IpAddr = match peer.ip() {
            IpAddr::V4(v4) if v4.is_loopback() => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(v6) if v6.is_loopback() => IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        let socket = UdpSocket::bind((bind, pair.port)).map_err(|e| {
            log(format_args!(
                "could not open the pair port {}: {e}",
                pair.port
            ));
            Refusal::PairPortBusy
        })?;
        socket
            .set_nonblocking(true)
            .map_err(|_| Refusal::PairPortBusy)?;
        log(format_args!(
            "pair: listening on {} for {}",
            pair.port, peer
        ));
        Ok(Self {
            socket,
            peer,
            passphrase,
            role,
            clock: Clock::new(),
            watch: Watch::new(role, pair),
            last_sent: None,
        })
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// 届いている知らせを読む。`now_ms` はこの PC の単調な時計。記録に残すことを返す。
    pub fn receive(&mut self, now_ms: u64) -> Vec<Heard> {
        let mut heard = Vec::new();
        let mut buf = vec![0u8; MAX_LEN + 1];
        for _ in 0..READ_AT_MOST {
            match self.socket.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if from.ip() != self.peer.ip() {
                        continue;
                    }
                    match self.watch.heard(now_ms, &buf[..n], &self.passphrase) {
                        Ok(Some(h)) => heard.push(h),
                        Ok(None) => {}
                        Err(why) => log(format_args!("pair: dropped a notice ({why:?})")),
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // Windows は、相手のポートが閉じていると次の受け取りで「接続がリセットされた」を返す。相手が見えないだけなので続ける
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    log(format_args!("pair: could not read a notice: {e}"));
                    break;
                }
            }
        }
        heard
    }

    /// 前に送ってから [`SEND_EVERY`] 経っていれば知らせを送る。
    pub fn send_due(
        &mut self,
        now: Duration,
        wall_ms: u64,
        sending: bool,
        took_over: bool,
        outputs: Vec<OutNotice>,
    ) {
        if self
            .last_sent
            .is_some_and(|t| now.saturating_sub(t) < SEND_EVERY)
        {
            return;
        }
        self.send(now, wall_ms, sending, took_over, outputs);
    }

    /// すぐに知らせを送る。
    pub fn send(
        &mut self,
        now: Duration,
        wall_ms: u64,
        sending: bool,
        took_over: bool,
        outputs: Vec<OutNotice>,
    ) {
        self.last_sent = Some(now);
        let notice = Notice {
            format: pair::FORMAT,
            from: self.role,
            at_ms: self.clock.next(wall_ms),
            sending,
            took_over,
            outputs,
        };
        let bytes = pair::seal(&notice, &self.passphrase);
        match self.socket.send_to(&bytes, self.peer) {
            Ok(_) => {}
            // 相手が見えないのは知らせが届かないことで分かる。送れないことは記録に残すだけ
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => log(format_args!("pair: could not send a notice: {e}")),
        }
    }
}

fn log(message: impl std::fmt::Display) {
    eprintln!("livecarrier-sender: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use livecarrier_core::pair::{OutState, View};
    use livecarrier_core::profile::WithoutReturn;

    fn free_port() -> u16 {
        UdpSocket::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn pair(port: u16, peer_port: u16) -> Pair {
        Pair {
            peer: format!("127.0.0.1:{peer_port}"),
            port,
            lost_sec: 3,
            failing_sec: 5,
            without_return: WithoutReturn::TakeOver,
        }
    }

    const WORDS: &str = "fictional-pair-words-0001";

    fn sending() -> Vec<OutNotice> {
        vec![OutNotice {
            id: "main".into(),
            state: OutState::Sending,
            growing: true,
        }]
    }

    fn wait_for(link: &mut Link, now_ms: u64, ok: impl Fn(&View) -> bool) -> View {
        for _ in 0..100 {
            link.receive(now_ms);
            let v = link.watch.view(now_ms);
            if ok(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        link.watch.view(now_ms)
    }

    #[test]
    fn two_links_on_one_pc_see_each_other_and_take_over_when_the_main_goes_quiet() {
        let (pm, pb) = (free_port(), free_port());
        let mut main = Link::open(&pair(pm, pb), Role::Main, WORDS.into()).unwrap();
        let mut backup = Link::open(&pair(pb, pm), Role::BackupStandby, WORDS.into()).unwrap();
        main.send(Duration::ZERO, 1_000, true, false, sending());
        let v = wait_for(&mut backup, 0, |v| matches!(v, View::Seen { .. }));
        assert_eq!(
            v,
            View::Seen {
                sending: true,
                failing_sec: None
            }
        );
        backup.send(Duration::ZERO, 1_000, false, false, Vec::new());
        let v = wait_for(&mut main, 0, |v| matches!(v, View::Seen { .. }));
        assert!(matches!(v, View::Seen { sending: false, .. }));
        // 送出の間隔より前は送らない
        backup.send_due(Duration::from_millis(500), 1_500, false, false, Vec::new());
        main.receive(0);
        assert_eq!(main.watch.last().map(|n| n.at_ms), Some(1_000));
        // メインの知らせが 3 秒届かない：引き継ぐ
        let t = backup
            .watch
            .tick(3_000, pair::ReturnSeen::NotSet)
            .expect("takes over");
        assert_eq!(t.why, pair::Why::Lost);
    }

    #[test]
    fn notices_with_other_words_or_from_another_address_are_not_taken() {
        let (pm, pb) = (free_port(), free_port());
        let mut main =
            Link::open(&pair(pm, pb), Role::Main, "other-pair-words-0002".into()).unwrap();
        let mut backup = Link::open(&pair(pb, pm), Role::BackupStandby, WORDS.into()).unwrap();
        main.send(Duration::ZERO, 1_000, true, false, sending());
        let v = wait_for(&mut backup, 0, |v| {
            matches!(v, View::Unseen { rejected: Some(_) })
        });
        assert_eq!(
            v,
            View::Unseen {
                rejected: Some(pair::Reject::BadMac)
            }
        );
        // 相手のアドレスではないところから（127.0.0.2）。Linux と Windows はループバックの 127.0.0.2 から送れる
        if let Ok(stranger) = UdpSocket::bind(("127.0.0.2", 0)) {
            let n = Notice {
                format: pair::FORMAT,
                from: Role::Main,
                at_ms: 5_000,
                sending: true,
                took_over: false,
                outputs: sending(),
            };
            if stranger
                .send_to(&pair::seal(&n, WORDS), ("127.0.0.1", pb))
                .is_ok()
            {
                std::thread::sleep(Duration::from_millis(100));
                backup.receive(0);
                assert!(backup.watch.last().is_none());
            }
        }
    }

    #[test]
    fn a_used_port_is_refused() {
        let held = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let r = Link::open(&pair(port, free_port()), Role::Main, WORDS.into());
        assert!(matches!(r, Err(Refusal::PairPortBusy)));
    }
}
