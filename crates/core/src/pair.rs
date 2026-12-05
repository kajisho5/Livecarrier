//! PC2台の二重化：知らせの形と引き継ぎの判断（イシュー #17、設計書 7.6）。通信はしない（LAN で送り合うのは #18）。
//!
//! - 知らせ（[`Notice`]）は 1 秒ごとに相手へ送る。中身は送り主の役割、時刻、送出の最中か、配信先ごとの状態と送った量が増えているか
//! - 知らせには合言葉から作った印（HMAC-SHA256）を付ける（[`seal`]）。印が合わないものは捨てる（[`open`]）。合言葉そのものは入れない
//! - 時刻は送り主の時計。送り主は前に送った時刻より必ず大きくする（[`Clock`]）。受け手は前に受け取った時刻以下のもの（古い知らせ、送り直された知らせ）を捨てる
//! - 待機のバックアップ（[`Watch`]）は次のときに引き継ぐ。秒数は現場ファイルの `pair`
//!   - 知らせが `lost_sec` 届かない
//!   - 知らせは届くが、メインのどの配信先も送れていない（「失敗」か「つなぎ直し中」、または送った量が増えていない）状態が `failing_sec` 続く
//!   - どちらの場合も、戻りの映像が「届いていない」と確かめられたときだけ引き継ぐ。戻りの映像が届いているあいだは引き継がない。
//!     戻りの URL がない、または戻りの映像が分からないときは、現場ファイルの `without_return` に従う（「届いていない」と見なさない）
//! - メインが送っているのを一度も確かめていないあいだ（つないだばかり、合言葉が違う、メインが送出を止めた）は引き継がない
//! - 一度引き継いだら、メインが戻っても自動では戻さない

use crate::profile::{Pair, Role, WithoutReturn};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// 知らせの形の番号。
pub const FORMAT: u64 = 1;
/// 知らせの大きさの上限（バイト）。これより大きいものは読まずに捨てる。
pub const MAX_LEN: usize = 8 * 1024;
/// 合言葉の最短の文字数。LAN で知らせを拾われても、印から合言葉を当てにくくするため。
pub const MIN_PASSPHRASE_CHARS: usize = 12;
/// 合言葉を鍵の保管場所に置く名前（現場ファイルの名前の下の `key_ref` の代わり。#18）。配信先の `key_ref` には使えない。
pub const PASSPHRASE_REF: &str = "@pair";
/// 印（HMAC-SHA256）の16進の文字数。
const MAC_HEX: usize = 64;

/// 合言葉に使えるか。前後の空白を除いて [`MIN_PASSPHRASE_CHARS`] 文字以上。
pub fn passphrase_ok(passphrase: &str) -> bool {
    passphrase.trim().chars().count() >= MIN_PASSPHRASE_CHARS
}

/// 知らせの中の配信先の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutState {
    Stopped,
    Connecting,
    Sending,
    Reconnecting,
    Failed,
}

/// 知らせの中の1つの配信先。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutNotice {
    pub id: String,
    pub state: OutState,
    /// 送った量が、前の知らせから増えているか。
    pub growing: bool,
}

/// 知らせ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub format: u64,
    /// 送り主の役割。
    pub from: Role,
    /// 送り主の時計（ミリ秒）。送り主は前に送ったものより必ず大きくする。
    pub at_ms: u64,
    /// 送出の最中か（人が「開始」してから「停止」するまで）。
    pub sending: bool,
    /// 送り主（待機のバックアップ）が引き継いで送っているか（#18）。メインはこれを記録に残す。
    pub took_over: bool,
    pub outputs: Vec<OutNotice>,
}

impl Notice {
    /// どの配信先も送れていないか：配信先があり、どれも「失敗」か「つなぎ直し中」、または送った量が増えていない「送出中」。
    /// 「つなぎに行っている」配信先が1つでもあれば、まだ送れていないとは言わない（始めたばかりのため）。
    pub fn nothing_gets_through(&self) -> bool {
        !self.outputs.is_empty()
            && self.outputs.iter().all(|o| match o.state {
                OutState::Failed | OutState::Reconnecting => true,
                OutState::Sending => !o.growing,
                OutState::Stopped | OutState::Connecting => false,
            })
    }

    /// 送れている配信先が1つでもあるか。
    pub fn something_gets_through(&self) -> bool {
        self.outputs
            .iter()
            .any(|o| o.state == OutState::Sending && o.growing)
    }
}

/// 知らせを捨てた理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reject {
    /// 大きすぎる、または形が違う（印の前に読めない）。
    Malformed,
    /// 印が合わない（合言葉が違う、または書き換えられた）。
    BadMac,
    /// 印は合うが、中身が読めない、または形の番号が違う。
    Unreadable,
    /// 送り主の役割が、この PC の相手ではない（メイン同士、バックアップ同士）。
    WrongRole,
    /// 前に受け取った時刻以下（古い知らせ、送り直された知らせ）。
    Old,
}

type HmacSha256 = Hmac<Sha256>;

fn mac_of(passphrase: &str, body: &[u8]) -> HmacSha256 {
    // HMAC はどの長さの鍵でも受け付ける
    let mut mac =
        HmacSha256::new_from_slice(passphrase.as_bytes()).expect("HMAC takes any key length");
    mac.update(body);
    mac
}

/// 知らせに印を付けて、送るバイト列にする：中身の JSON、改行、印（16進 64 文字）。
pub fn seal(notice: &Notice, passphrase: &str) -> Vec<u8> {
    let mut out = serde_json::to_vec(notice).expect("a notice always serializes");
    let tag = mac_of(passphrase, &out).finalize().into_bytes();
    out.push(b'\n');
    for b in tag.iter() {
        out.extend_from_slice(format!("{b:02x}").as_bytes());
    }
    out
}

/// 受け取ったバイト列の印を確かめて、知らせを読む。印は中身を読む前に確かめる。
pub fn open(bytes: &[u8], passphrase: &str) -> Result<Notice, Reject> {
    if bytes.len() > MAX_LEN {
        return Err(Reject::Malformed);
    }
    let split = bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or(Reject::Malformed)?;
    let (body, hex) = (&bytes[..split], &bytes[split + 1..]);
    let tag = unhex(hex).ok_or(Reject::Malformed)?;
    // 比べる時間が中身で変わらない比べ方（hmac の verify_slice）
    mac_of(passphrase, body)
        .verify_slice(&tag)
        .map_err(|_| Reject::BadMac)?;
    let notice: Notice = serde_json::from_slice(body).map_err(|_| Reject::Unreadable)?;
    if notice.format != FORMAT {
        return Err(Reject::Unreadable);
    }
    Ok(notice)
}

fn unhex(hex: &[u8]) -> Option<Vec<u8>> {
    if hex.len() != MAC_HEX {
        return None;
    }
    hex.chunks(2)
        .map(|p| {
            let s = std::str::from_utf8(p).ok()?;
            if !s
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return None;
            }
            u8::from_str_radix(s, 16).ok()
        })
        .collect()
}

/// 送り主の時刻。この PC の時計が戻っても、前に送った時刻より必ず大きくする。
#[derive(Debug, Clone, Default)]
pub struct Clock {
    last: Option<u64>,
}

impl Clock {
    pub fn new() -> Self {
        Self::default()
    }

    /// 知らせに書く時刻。`wall_ms` はこの PC の時計（1970 年からのミリ秒）。
    pub fn next(&mut self, wall_ms: u64) -> u64 {
        let at = match self.last {
            Some(last) if wall_ms <= last => last.saturating_add(1),
            _ => wall_ms,
        };
        self.last = Some(at);
        at
    }
}

/// 戻りの映像について確かめられたこと（この PC の戻りの監視から）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReturnSeen {
    /// 戻りの URL がない。
    NotSet,
    /// 届いている（画像が来ていて、「受け取れない」の判定がない）。
    Receiving,
    /// 届いていない（「受け取れない」の判定が出ている）。
    NotReceiving,
    /// 分からない（監視が止まっている、受け取り始めたばかり）。
    Unknown,
}

/// 窓の戻りの映像の監視から、確かめられたことを決める（#18）。
/// `target` は見る戻りがあるか（現場ファイルに戻りの URL がある）。画像が来ていて「受け取れない」の判定がなければ「届いている」。
/// 監視が止まっている、受け取り始めたばかり、のときは「分からない」。
pub fn return_seen_of(
    target: bool,
    state: crate::detect::State,
    findings: &[crate::detect::Finding],
) -> ReturnSeen {
    use crate::detect::{Finding, State};
    if !target {
        return ReturnSeen::NotSet;
    }
    match state {
        State::Watching
            if findings
                .iter()
                .any(|f| matches!(f, Finding::NotReceiving { .. })) =>
        {
            ReturnSeen::NotReceiving
        }
        State::Watching => ReturnSeen::Receiving,
        State::Off | State::Starting | State::Stopped => ReturnSeen::Unknown,
    }
}

/// 引き継ぐ理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// 知らせが `lost_sec` 届かない。
    Lost,
    /// メインのどの配信先も送れていない状態が `failing_sec` 続いた。
    MainFailing,
}

/// 引き継いだこと（両方の PC の記録に残す）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeOver {
    pub why: Why,
    /// 引き継いだ時刻（[`Watch::tick_at`] に渡した時計、ミリ秒。送出役は 1970 年からのミリ秒を渡す）。
    pub at_ms: u64,
    /// そのときの戻りの映像。
    pub return_seen: ReturnSeen,
}

/// 画面に出す相手の様子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum View {
    /// 相手の知らせが届いていない（一度も届いていない、または `lost_sec` 届かない）。「待機中」とは出さない。
    Unseen {
        /// 最後に捨てた知らせの理由（合言葉が違う、など）。
        rejected: Option<Reject>,
    },
    /// 相手の知らせが届いている。
    Seen {
        /// 相手が送出の最中か。
        sending: bool,
        /// 相手のどの配信先も送れていない状態が続いている秒数（送れていれば `None`）。
        failing_sec: Option<u64>,
    },
    /// 引き継ぐ理由はあるが、戻りの映像が届いているので引き継がない。
    Held { why: Why },
    /// 引き継いだ。自動では戻さない。
    TookOver(TakeOver),
}

/// 相手の知らせを見張り、待機のバックアップなら引き継ぐかを決める。時刻はこの PC の単調な時計（ミリ秒）を渡す。
#[derive(Debug, Clone)]
pub struct Watch {
    role: Role,
    lost_ms: u64,
    failing_ms: u64,
    without_return: WithoutReturn,
    /// 最後に受け取った知らせの、送り主の時刻。
    last_at: Option<u64>,
    /// 最後に知らせを受け取った時刻（この PC の時計）。
    last_heard: Option<u64>,
    last: Option<Notice>,
    last_reject: Option<Reject>,
    /// メインが送っているのを確かめてから、メインが送出を止めたと知らせるまで。
    armed: bool,
    /// メインのどの配信先も送れていない状態が始まった時刻（この PC の時計）。
    failing_since: Option<u64>,
    held: Option<Why>,
    took_over: Option<TakeOver>,
    /// 相手が引き継いだと知らせてきたか（メインが記録に残すため）。
    peer_took_over: bool,
}

/// 相手のことで、記録に残すこと（#18）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// 相手（待機のバックアップ）が引き継いだと初めて知らせてきた。
    PeerTookOver,
}

impl Watch {
    pub fn new(role: Role, pair: &Pair) -> Self {
        Self {
            role,
            lost_ms: u64::from(pair.lost_sec) * 1000,
            failing_ms: u64::from(pair.failing_sec) * 1000,
            without_return: pair.without_return,
            last_at: None,
            last_heard: None,
            last: None,
            last_reject: None,
            armed: false,
            failing_since: None,
            held: None,
            took_over: None,
            peer_took_over: false,
        }
    }

    /// 相手から受け取ったバイト列。捨てたときは理由を返す。受け取ったときは、記録に残すことがあれば返す。
    pub fn heard(
        &mut self,
        now_ms: u64,
        bytes: &[u8],
        passphrase: &str,
    ) -> Result<Option<Heard>, Reject> {
        let r = self.accept(now_ms, bytes, passphrase);
        if let Err(e) = r {
            self.last_reject = Some(e);
        }
        r
    }

    fn accept(
        &mut self,
        now_ms: u64,
        bytes: &[u8],
        passphrase: &str,
    ) -> Result<Option<Heard>, Reject> {
        let n = open(bytes, passphrase)?;
        let from_peer = match self.role {
            Role::Main => n.from != Role::Main,
            Role::BackupHot | Role::BackupStandby => n.from == Role::Main,
        };
        if !from_peer {
            return Err(Reject::WrongRole);
        }
        if self.last_at.is_some_and(|last| n.at_ms <= last) {
            return Err(Reject::Old);
        }
        self.last_at = Some(n.at_ms);
        self.last_heard = Some(now_ms);
        self.last_reject = None;
        if !n.sending {
            // 人が止めた。止めたメインを引き継がない
            self.armed = false;
            self.failing_since = None;
        } else {
            if n.something_gets_through() {
                self.armed = true;
            }
            if n.nothing_gets_through() {
                self.failing_since.get_or_insert(now_ms);
            } else {
                self.failing_since = None;
            }
        }
        let newly = n.took_over && !self.peer_took_over;
        self.peer_took_over = n.took_over;
        self.last = Some(n);
        Ok(newly.then_some(Heard::PeerTookOver))
    }

    /// 引き継いだか（引き継いだ時刻と理由）。
    pub fn took_over(&self) -> Option<TakeOver> {
        self.took_over
    }

    /// 送出役を立ち上げ直したときに、前の送出役が引き継いでいたことを引き継ぐ（#18）。自動では戻さないので、引き継いだままにする。
    pub fn resume(&mut self, t: TakeOver) {
        if self.role == Role::BackupStandby {
            self.took_over = Some(t);
        }
    }

    /// 相手の知らせが最後に届いてからの秒数。一度も届いていなければ `None`。
    pub fn silent_sec(&self, now_ms: u64) -> Option<u64> {
        self.last_heard.map(|t| now_ms.saturating_sub(t) / 1000)
    }

    /// 相手が引き継いでいると知らせてきているか。
    pub fn peer_took_over(&self) -> bool {
        self.peer_took_over
    }

    /// 相手（メイン）が送れていると、いま確かめられるか（知らせが届いていて、送れている配信先がある）。
    /// 人がメインへ戻すときに確かめる（#18）。
    pub fn peer_gets_through(&self, now_ms: u64) -> bool {
        !self.silent(now_ms)
            && self
                .last
                .as_ref()
                .is_some_and(|n| n.sending && n.something_gets_through())
    }

    fn silent(&self, now_ms: u64) -> bool {
        self.last_heard
            .is_none_or(|t| now_ms.saturating_sub(t) >= self.lost_ms)
    }

    /// 時間を進める。引き継ぐと決めたときだけ `Some` を返す（1回だけ）。待機のバックアップでなければ引き継がない。
    /// 引き継いだ時刻には `now_ms` を書く。
    pub fn tick(&mut self, now_ms: u64, ret: ReturnSeen) -> Option<TakeOver> {
        self.tick_at(now_ms, now_ms, ret)
    }

    /// [`Watch::tick`] と同じ。引き継いだ時刻には `at_ms`（画面と記録に出す時計）を書く。
    pub fn tick_at(&mut self, now_ms: u64, at_ms: u64, ret: ReturnSeen) -> Option<TakeOver> {
        if self.role != Role::BackupStandby || self.took_over.is_some() || !self.armed {
            self.held = None;
            return None;
        }
        let why = if self.silent(now_ms) {
            Why::Lost
        } else if self
            .failing_since
            .is_some_and(|t| now_ms.saturating_sub(t) >= self.failing_ms)
        {
            Why::MainFailing
        } else {
            self.held = None;
            return None;
        };
        let go = match ret {
            ReturnSeen::NotReceiving => true,
            ReturnSeen::Receiving => false,
            ReturnSeen::NotSet | ReturnSeen::Unknown => {
                self.without_return == WithoutReturn::TakeOver
            }
        };
        if !go {
            self.held = Some(why);
            return None;
        }
        self.held = None;
        let t = TakeOver {
            why,
            at_ms,
            return_seen: ret,
        };
        self.took_over = Some(t);
        Some(t)
    }

    /// 画面に出す相手の様子。
    pub fn view(&self, now_ms: u64) -> View {
        if let Some(t) = self.took_over {
            return View::TookOver(t);
        }
        if let Some(why) = self.held {
            return View::Held { why };
        }
        match &self.last {
            Some(n) if !self.silent(now_ms) => View::Seen {
                sending: n.sending,
                failing_sec: self.failing_since.map(|t| now_ms.saturating_sub(t) / 1000),
            },
            _ => View::Unseen {
                rejected: self.last_reject,
            },
        }
    }

    /// 最後に受け取った知らせ。
    pub fn last(&self) -> Option<&Notice> {
        self.last.as_ref()
    }
}
