//! 窓の側：送出役につなぎ、なければ起動し、落ちたら立ち上げ直して送り直す（#43）。
//!
//! 送り直すか・途切れた秒数は中核（[`livecarrier_core::link`]）が決める。ここはつなぎ方だけを受け持つ。

use crate::paths;
use crate::transport::{self, Conn};
use livecarrier_core::args::VideoEncoder;
use livecarrier_core::check::Picked;
use livecarrier_core::ipc::{
    decode, encode, Refusal, Request, Response, Session, Status, PROTOCOL,
};
use livecarrier_core::link::{Link, LinkAction};
use livecarrier_core::VERSION;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// 答えを待つ長さ。これを過ぎたら、送出役が見えなくなったとみなす。
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// 送出役を起動してから、つながるまで待つ長さ。
const SPAWN_WAIT: Duration = Duration::from_secs(5);

type Job = (Request, mpsc::Sender<io::Result<Response>>);

/// 送出役とのつながり。読み書きは別のスレッドで行い、答えが来なければ [`ANSWER_TIMEOUT`] であきらめる。
pub struct Client {
    jobs: mpsc::Sender<Job>,
}

impl Client {
    /// 送出役につなぎ、やりとりの決まりのバージョンが同じか確かめる。
    pub fn connect(runtime_dir: &Path, sender_exe: &Path) -> io::Result<(Self, u32)> {
        let conn = transport::connect(runtime_dir, sender_exe)?;
        let (jobs, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || io_loop(conn, rx));
        let client = Self { jobs };
        match client.request(Request::Hello {
            protocol: PROTOCOL,
            version: VERSION.to_owned(),
        })? {
            Response::Hello { protocol, pid, .. } if protocol == PROTOCOL => Ok((client, pid)),
            Response::Hello { protocol, .. } => Err(io::Error::other(format!(
                "the sender speaks protocol {protocol}, the window speaks {PROTOCOL}"
            ))),
            other => Err(io::Error::other(format!(
                "the sender answered hello with {other:?}"
            ))),
        }
    }

    /// 1つ頼んで、答えを待つ。
    pub fn request(&self, request: Request) -> io::Result<Response> {
        let (tx, rx) = mpsc::channel();
        self.jobs
            .send((request, tx))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the sender is gone"))?;
        match rx.recv_timeout(ANSWER_TIMEOUT) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the sender did not answer",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the sender is gone",
            )),
        }
    }
}

fn io_loop(mut conn: Conn, jobs: mpsc::Receiver<Job>) {
    for (request, reply) in jobs {
        let result = conn
            .write_line(&encode(&request))
            .and_then(|_| match conn.read_line()? {
                Some(line) => decode::<Response>(&line)
                    .ok_or_else(|| io::Error::other("the sender answered something unreadable")),
                None => Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "the sender closed the connection",
                )),
            });
        let failed = result.is_err();
        let _ = reply.send(result);
        if failed {
            break;
        }
    }
}

/// 動いている送出役に1つだけ頼む。配信キーの保存・削除・確かめ（#10）に使う。
///
/// 送り直しの見張り（[`Supervisor`]）とは別のつながりにする。鍵の保管場所が待たせても、見張りを待たせないため。
/// 送出役を起動するのは見張りだけにする。動いていなければ、つながらないという失敗を返す。
pub fn ask_once(sender_exe: &Path, request: Request) -> io::Result<Response> {
    let (client, _pid) = Client::connect(&paths::runtime_dir()?, sender_exe)?;
    client.request(request)
}

/// 送出役を、窓とは別の処理として起動する。窓が落ちても送出役は動き続ける。
/// 送出役の記録（標準エラー）は `log` に足していく。
pub fn spawn_sender(sender_exe: &Path, log: &Path) -> io::Result<u32> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?;
    let mut command = Command::new(sender_exe);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW | crate::win::CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // 窓とは別の組にする（窓の組に届く合図で、送出役が止まらないように）
        // SAFETY: setsid は fork のあとの子で呼んでよい関数で、ほかに何もしない
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let mut child = command.spawn()?;
    let pid = child.id();
    // 送出役が終わったら、窓の側で後片付けをする（macOS で終わった処理が残らないように）
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

/// 窓に知らせること。
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// 送出役につないだ。
    Connected { pid: u32 },
    /// 送出役を起動した。
    Spawned { pid: u32 },
    /// 送出役のいまの状態。
    Status(Box<Status>),
    /// 送出役が見えなくなった。
    Lost(String),
    /// 送出役がつながらない（起動したが、つながらない）。
    Unavailable(String),
    /// 立ち上げ直した送出役に、送出を頼み直した。
    Resent(Response),
    /// 送出が途切れていた。`since` は送出役が見えなくなった時刻。
    Gap { since: SystemTime, seconds: f64 },
}

/// 窓が使う、送出役との見張り。[`Supervisor::poll`] を 0.5 秒ほどごとに呼ぶ。
pub struct Supervisor {
    sender_exe: PathBuf,
    runtime_dir: PathBuf,
    client: Option<Client>,
    link: Link,
    origin: Instant,
    origin_wall: SystemTime,
    /// 送出役を起動して、まだつながっていないなら、起動した時刻。
    last_spawn: Option<Instant>,
    /// 利用者が待機のバックアップとして待たせた中身（#18）。送出役を立ち上げ直したら待ち直す。
    standby: Option<Session>,
    /// 最後に見た状態で、送出役が引き継いでいたか。待ち直すときに渡し、引き継いだまま始めさせる（自動では戻さないため）。
    took_over: Option<livecarrier_core::pair::TakeOver>,
}

impl Supervisor {
    pub fn new(sender_exe: PathBuf) -> io::Result<Self> {
        Ok(Self {
            sender_exe,
            runtime_dir: paths::runtime_dir()?,
            client: None,
            link: Link::new(),
            origin: Instant::now(),
            origin_wall: SystemTime::now(),
            last_spawn: None,
            standby: None,
            took_over: None,
        })
    }

    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    /// つながっていなければつなぐ。送出役が動いていなければ起動する。
    fn ensure(&mut self, notices: &mut Vec<Notice>) -> bool {
        if self.client.is_some() {
            return true;
        }
        match Client::connect(&self.runtime_dir, &self.sender_exe) {
            Ok((client, pid)) => {
                self.client = Some(client);
                self.last_spawn = None;
                notices.push(Notice::Connected { pid });
                true
            }
            Err(e) => {
                // 送出役が動いていない。起動してから SPAWN_WAIT のあいだは、つながるのを待つ
                let waiting = self.last_spawn.is_some_and(|t| t.elapsed() < SPAWN_WAIT);
                if !waiting {
                    if self.last_spawn.take().is_some() {
                        // 起動したのに、つながらなかった
                        notices.push(Notice::Unavailable(e.to_string()));
                    }
                    match spawn_sender(&self.sender_exe, &paths::sender_log(&self.runtime_dir)) {
                        Ok(pid) => {
                            self.last_spawn = Some(Instant::now());
                            notices.push(Notice::Spawned { pid });
                        }
                        Err(e) => notices.push(Notice::Unavailable(format!(
                            "could not start {}: {e}",
                            self.sender_exe.display()
                        ))),
                    }
                }
                false
            }
        }
    }

    fn lose(&mut self, why: String, notices: &mut Vec<Notice>) {
        self.client = None;
        let now = self.now();
        self.link.lost(now);
        notices.push(Notice::Lost(why));
    }

    /// 状態を聞き、送り直しや途切れの記録が要るなら行う。
    pub fn poll(&mut self) -> Vec<Notice> {
        let mut notices = Vec::new();
        if !self.ensure(&mut notices) {
            return notices;
        }
        let answer = self
            .client
            .as_ref()
            .expect("connected above")
            .request(Request::Status {});
        let status = match answer {
            Ok(Response::Status { status }) => status,
            Ok(other) => {
                self.lose(format!("unexpected answer {other:?}"), &mut notices);
                return notices;
            }
            Err(e) => {
                self.lose(e.to_string(), &mut notices);
                return notices;
            }
        };
        let now = self.now();
        for action in self.link.status(&status, now) {
            match action {
                LinkAction::Resend(session) => {
                    let r = self.send_start(&session);
                    match r {
                        Ok(r) => notices.push(Notice::Resent(r)),
                        Err(e) => {
                            self.lose(e.to_string(), &mut notices);
                            return notices;
                        }
                    }
                }
                LinkAction::RecordGap { lost_at, seconds } => notices.push(Notice::Gap {
                    since: self.origin_wall + lost_at,
                    seconds,
                }),
            }
        }
        if let Some(plan) = self.standby.clone() {
            match &status.pair {
                Some(p) if p.standby.is_some() => {
                    self.took_over = match p.view {
                        livecarrier_core::pair::View::TookOver(t) => Some(t),
                        _ => None,
                    };
                }
                // 送出役を立ち上げ直した（待っていない、送ってもいない）：待ち直す
                None if status.session.is_none() => {
                    match self.ask(self.standby_request(&plan, self.took_over)) {
                        Ok(r) => notices.push(Notice::Resent(r)),
                        Err(e) => {
                            self.lose(e.to_string(), &mut notices);
                            return notices;
                        }
                    }
                }
                _ => {}
            }
        }
        notices.push(Notice::Status(status));
        notices
    }

    fn standby_request(
        &self,
        plan: &Session,
        took_over: Option<livecarrier_core::pair::TakeOver>,
    ) -> Request {
        Request::Standby {
            profile: plan.profile.clone(),
            encoder: plan.encoder.clone(),
            fallback: plan.fallback,
            devices: plan.devices.clone(),
            outputs: plan.outputs.clone(),
            took_over,
        }
    }

    fn send_start(&self, session: &Session) -> io::Result<Response> {
        self.client
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no sender"))?
            .request(Request::Start {
                profile: session.profile.clone(),
                encoder: session.encoder.clone(),
                fallback: session.fallback,
                devices: session.devices.clone(),
                outputs: session.outputs.clone(),
            })
    }

    fn ask(&self, request: Request) -> io::Result<Response> {
        self.client
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no sender"))?
            .request(request)
    }

    /// 利用者が送出の最中に配信先を1つ始めた。
    pub fn start_output(&mut self, output_id: String) -> io::Result<Response> {
        let r = self.ask(Request::StartOutput {
            output_id: output_id.clone(),
        })?;
        if r == (Response::Started {}) {
            self.link.user_started_output(&output_id);
        }
        Ok(r)
    }

    /// 利用者が送出の最中に配信先を1つ止めた。
    pub fn stop_output(&mut self, output_id: String) -> io::Result<Response> {
        self.link.user_stopped_output(&output_id);
        self.ask(Request::StopOutput { output_id })
    }

    /// 利用者が始めた。`outputs` は始める配信先の `id`。`fallback` は試し圧縮に通った予備の方式（#44）。
    pub fn start(
        &mut self,
        profile: String,
        encoder: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        outputs: Vec<String>,
    ) -> io::Result<Response> {
        let mut ignored = Vec::new();
        if !self.ensure(&mut ignored) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the sender is not running yet",
            ));
        }
        let profile_name = livecarrier_core::profile::read(&profile)
            .map(|p| p.name)
            .map_err(|p| io::Error::other(format!("the profile has {} problem(s)", p.len())))?;
        let session = Session {
            profile_name,
            profile,
            encoder,
            fallback,
            devices,
            outputs,
        };
        let r = self.send_start(&session)?;
        match &r {
            Response::Started {}
            | Response::Refused {
                reason: Refusal::AlreadySending,
            } => self.link.user_started(session),
            _ => {}
        }
        Ok(r)
    }

    /// 利用者が待機のバックアップとして待たせた（#18）。中身は [`Supervisor::start`] と同じ。
    /// 送出役を立ち上げ直したら待ち直す（引き継いでいたら、引き継いだまま）。
    pub fn standby(
        &mut self,
        profile: String,
        encoder: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        outputs: Vec<String>,
    ) -> io::Result<Response> {
        let mut ignored = Vec::new();
        if !self.ensure(&mut ignored) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the sender is not running yet",
            ));
        }
        let profile_name = livecarrier_core::profile::read(&profile)
            .map(|p| p.name)
            .map_err(|p| io::Error::other(format!("the profile has {} problem(s)", p.len())))?;
        let plan = Session {
            profile_name,
            profile,
            encoder,
            fallback,
            devices,
            outputs,
        };
        let r = self.ask(self.standby_request(&plan, None))?;
        if r == (Response::StandingBy {}) {
            self.standby = Some(plan);
            self.took_over = None;
        }
        Ok(r)
    }

    /// 戻りの映像の監視が確かめたことを送出役へ渡す（#18。0.25 秒ごと）。
    pub fn return_seen(&self, seen: livecarrier_core::pair::ReturnSeen) -> io::Result<Response> {
        self.ask(Request::ReturnSeen { seen })
    }

    /// 引き継いだバックアップを、メインへ戻す（#18。人が長押ししたとき）。
    pub fn hand_back(&self) -> io::Result<Response> {
        self.ask(Request::HandBack {})
    }

    /// 利用者が止めた。待機もやめる。
    pub fn stop(&mut self) -> io::Result<Response> {
        self.link.user_stopped();
        self.standby = None;
        self.took_over = None;
        self.client
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no sender"))?
            .request(Request::Stop {})
    }

    /// 送出を止めて、送出役を終える（窓を閉じると利用者が決めたとき）。
    pub fn quit(&mut self) -> io::Result<Response> {
        self.link.user_stopped();
        self.standby = None;
        self.took_over = None;
        let r = self
            .client
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no sender"))?
            .request(Request::Quit {});
        self.client = None;
        r
    }
}
