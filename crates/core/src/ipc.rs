//! 窓と送出役のあいだのやりとり（#43、設計書 10章）。
//!
//! 同じ PC の中の通信（Windows は名前付きパイプ、macOS は Unix ドメインソケット）で、1行に1つの JSON を送る。
//! 窓が1つ頼み（[`Request`]）を書き、送出役が1つ答え（[`Response`]）を書く。送出役から先には書かない。
//!
//! - 配信キーは、利用者が保存するときだけ窓から送出役へ載せる（[`Request::SaveKey`]、#10）。
//!   送出役から窓へは載せない。答えは「入っている・入っていない」だけ。現場ファイルはキーを持たない（#5）
//! - 1行の長さには上限（[`MAX_LINE`]）を設ける

use crate::args::VideoEncoder;
use crate::check::Picked;
pub use crate::fallback::Compressing;
use crate::redact::StreamKey;
use crate::state::{CaptureState, Failure, State};
use serde::{Deserialize, Serialize};

/// やりとりの決まりのバージョン。窓と送出役で違えば、窓は送出役を使わない。
pub const PROTOCOL: u32 = 11;

/// 1行の長さの上限（バイト）。現場ファイルが入る大きさにする。
pub const MAX_LINE: usize = 1 << 20;

/// 窓から送出役への頼み。中身のない頼みも `{}` の形にする（知らない項目を断るため）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// つないだら最初に送る。
    Hello { protocol: u32, version: String },
    /// 送出を始める。`profile` は現場ファイルの中身、`encoder` は FFmpeg での圧縮の部品の名前。
    /// `devices` は機器を使うときに FFmpeg に渡す識別（窓が開始前の点検で決めたもの。#57）。テスト信号なら `None`。
    /// `outputs` は始める配信先の `id`（「使う」になっているもの）。空なら取り込み・圧縮だけを始める。
    /// `fallback` は、圧縮が失敗し続けたときに切り替えてよい予備の方式（窓が開始前の試し圧縮で間に合うと確かめたもの。#44）。
    /// 名前は [`crate::args::VideoEncoder::id`]。なければ `None`（切り替えずに警報を出す）。
    Start {
        profile: String,
        encoder: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        outputs: Vec<String>,
    },
    /// 待機のバックアップとして待つ（#18、設計書 7.6）。中身は [`Request::Start`] と同じで、引き継ぐときにこのとおり始める。
    /// 現場ファイルの役割が `backup-standby` のときだけ受ける。待つあいだは送らず、相手の知らせを見張る。
    Standby {
        profile: String,
        encoder: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        outputs: Vec<String>,
        /// 前の送出役が引き継いでいた（窓が送出役を立ち上げ直して待ち直すとき）。あれば、引き継いだまま始める。
        #[serde(default)]
        took_over: Option<crate::pair::TakeOver>,
    },
    /// 窓の戻りの映像の監視が確かめたこと（#18）。窓は 0.25 秒ごとに送る。送出役は 3 秒より古いものを「分からない」とする。
    ReturnSeen { seen: crate::pair::ReturnSeen },
    /// 引き継いだバックアップが、メインへ戻す（人が長押ししたとき。#18）。送出を止めて、また待機する。
    /// メインが送れているといま確かめられるときだけ受ける。
    HandBack {},
    /// 送出の最中に、配信先を1つ始める（#11）。
    StartOutput { output_id: String },
    /// 送出の最中に、配信先を1つ止める。取り込み・圧縮とほかの配信先は止めない（#11）。
    StopOutput { output_id: String },
    /// 送出を止める（取り込み・圧縮と、すべての配信先）。
    Stop {},
    /// いまの状態を知らせてほしい。
    Status {},
    /// 送出を止めて、送出役を終える（窓を閉じると利用者が決めたとき）。
    Quit {},
    /// 配信キーを鍵の保管場所に保存する（同じ名前があれば置き換える）。送出の最中でも受ける。
    SaveKey {
        profile_name: String,
        key_ref: String,
        key: StreamKey,
    },
    /// 配信キーを鍵の保管場所から消す。
    DeleteKey {
        profile_name: String,
        key_ref: String,
    },
    /// 配信キーが鍵の保管場所に入っているか。キーそのものは返さない。
    KeyState {
        profile_name: String,
        key_ref: String,
    },
    /// 現場の名前を変えたので、配信キーを新しい名前の下へ移す（#11）。キーは窓を通らない。
    MoveKey {
        from_profile: String,
        to_profile: String,
        key_ref: String,
    },
}

/// 送出役から窓への答え。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    Hello {
        protocol: u32,
        version: String,
        pid: u32,
    },
    /// 始めた。
    Started {},
    /// 待機のバックアップとして待ち始めた（#18）。
    StandingBy {},
    /// 受け取った（[`Request::ReturnSeen`]）。
    Noted {},
    /// 始めなかった。
    Refused { reason: Refusal },
    /// 止めている。
    Stopping {},
    /// いまの状態。
    Status { status: Box<Status> },
    /// 終える。
    Bye {},
    /// 頼みを読めなかった。
    BadRequest {},
    /// 配信キーを保存した。
    KeySaved {},
    /// 配信キーを消した。`existed` は、消す前に入っていたか。
    KeyDeleted { existed: bool },
    /// 配信キーが入っているか。
    KeyState { present: bool },
    /// 配信キーを移す頼みの結果。
    KeyMoved { result: Moved },
    /// 鍵の保管場所を使えなかった。
    KeyFailed { problem: KeyProblem },
}

/// 配信キーを移した結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moved {
    /// 移した。
    Moved,
    /// 古い名前の下に入っていなかったので、何もしていない。
    NoKey,
    /// 新しい名前の下にもう入っていたので、何もしていない（ほかの現場のキーを上書きしない）。
    AlreadyThere,
}

/// 鍵の保管場所を使えなかった理由。OS の文や値（キー）は入れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyProblem {
    /// 鍵の保管場所に入れなかった（鍵がかかっている、断られた）。
    NoAccess,
    /// 入っている値を読めなかった（文字として読めない、形が違う）。
    Unreadable,
    /// 名前が長すぎる、または使えない文字がある。
    NameRejected,
    /// キーが長すぎて、鍵の保管場所に入らない。
    KeyTooLong,
    /// この OS（または自動確認用の組み立て）には、使える鍵の保管場所がない。
    NoStore,
    /// そのほかの理由で、鍵の保管場所が失敗した。
    StoreFailed,
}

/// 始めなかった理由。値（キーや URL）は入れない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Refusal {
    /// もう送っている。
    AlreadySending,
    /// 送出を始めていない（配信先ごとの開始・停止は、送出の最中だけ）。
    NotSending,
    /// 現場ファイルで「使う」になっている配信先に、この `id` がない。
    UnknownOutput { output_id: String },
    /// 現場ファイルに問題がある（問題の数）。
    BadProfile { problems: usize },
    /// 知らない圧縮の部品。
    UnknownEncoder,
    /// この OS では使えない圧縮の部品。
    EncoderNotForOs,
    /// この OS では送出役を使えない（Windows と macOS のほか）。
    UnsupportedOs,
    /// 「使う」になっている配信先がない。
    NoOutputs,
    /// この配信先のキーが入っていない。
    KeyMissing { output_id: String },
    /// この配信先のキーを、鍵の保管場所から読めなかった。
    KeyUnavailable {
        output_id: String,
        problem: KeyProblem,
    },
    /// この配信先の送り出しの行を作れない。
    BadOutput { output_id: String },
    /// 取り込み・圧縮の行を作れない。
    BadCapture,
    /// 同梱の FFmpeg が見つからない。
    FfmpegMissing,
    /// 同梱の FFmpeg の指紋が、固定した値と合わない。
    FfmpegMismatch,
    /// この組み立てに合う、固定した FFmpeg がない。
    FfmpegNotPinned,
    /// 受け渡しの口を用意できない。
    NoHandoffPort,
    /// 待機のバックアップの現場ファイルは [`Request::Standby`] で待つ（#18）。
    UseStandby,
    /// 待機のバックアップの現場ファイルではない（#18）。
    NotStandby,
    /// 二重化の合言葉が鍵の保管場所に入っていない（#18）。
    PassphraseMissing,
    /// 二重化の合言葉を鍵の保管場所から読めなかった（#18）。
    PassphraseUnavailable { problem: KeyProblem },
    /// 二重化の合言葉が短い（[`crate::pair::MIN_PASSPHRASE_CHARS`] 文字より少ない）。
    PassphraseTooShort,
    /// 二重化の知らせを受け取るポートを開けない（ほかの処理が使っている、など）。
    PairPortBusy,
    /// メインへ戻せない：引き継いでいない、またはメインが送れているといま確かめられない（#18）。
    CannotHandBack,
}

/// 送出役のいまの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// 送出の最中なら、その中身（始めてから、止めると言われるまで）。
    /// 窓を開き直したときや、送出役を立ち上げ直したときに、窓はこれで送り直す。
    pub session: Option<Session>,
    /// 送出を始めてからの秒数（送出の最中だけ）。
    pub on_air_sec: Option<u64>,
    pub capture: CaptureView,
    pub destinations: Vec<DestinationView>,
    /// PC をスリープさせないようにできているか（#12、設計書 7.5）。
    pub awake: Awake,
    /// 圧縮の様子：予備の方式に切り替えたか、失敗し続けているか（#44）。送っていないときは「始めたまま」。
    pub compressing: Compressing,
    /// 送っている映像（#14、設計書 8.1）：監視の口と、取り込み・圧縮の処理の実測。
    pub out: OutView,
    /// 二重化（#18、設計書 7.6）。現場ファイルに `pair` があり、送出の最中か待機のあいだだけ。
    pub pair: Option<PairStatus>,
}

/// 二重化の様子（#18）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairStatus {
    /// この PC の役割。
    pub role: crate::profile::Role,
    /// 待機のバックアップとして待っている中身（[`Request::Standby`]）。引き継いだあとも、メインへ戻すまで持つ。
    /// 窓を開き直したときや、送出役を立ち上げ直したときに、窓はこれで待ち直す。
    pub standby: Option<Session>,
    /// 相手の様子と、引き継いだか。
    pub view: crate::pair::View,
    /// 相手（待機のバックアップ）が引き継いだと知らせてきているか（メインで使う）。
    pub peer_took_over: bool,
    /// 送出役が使っている戻りの映像の様子（窓から受け取ったもの。古ければ「分からない」）。
    pub return_seen: crate::pair::ReturnSeen,
    /// 相手の知らせが最後に届いてからの秒数。一度も届いていなければ `None`。
    pub peer_silent_sec: Option<u64>,
}

/// 送っている映像の監視に使うもの（#14）。分からない値は `None`（推測で埋めない）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutView {
    /// 取り込み・圧縮の処理が同じ映像を書いている、監視の口（127.0.0.1 の UDP）。送出の最中だけ。
    /// 窓の監視の処理はここを読む。送出役は監視の処理に触れない。
    pub monitor_port: Option<u16>,
    /// 取り込み・圧縮の処理が、実時間の何倍で進んでいるか（100 倍した値。1.00 倍なら 100）。
    /// 動いていて、最後の進み具合が新しいときだけ。
    pub speed_hundredths: Option<u32>,
    /// 取り込み・圧縮の処理を起動してから落としたコマの数（FFmpeg の `drop_frames`）。条件は速さと同じ。
    pub dropped_frames: Option<u64>,
}

/// スリープを防ぐ頼みの様子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Awake {
    /// 送っていないので頼んでいない。
    Off,
    /// OS に頼めた。
    Held,
    /// OS に頼めなかった。送出は続ける（止めると配信が途切れるため）。
    Failed,
}

/// 送出の中身。キーは入らない（現場ファイルはキーを持たない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub profile_name: String,
    /// 現場ファイルの中身。
    pub profile: String,
    /// いま使っている圧縮の部品の名前（[`crate::args::VideoEncoder::id`]）。予備の方式に切り替えたあとは予備の名前。
    pub encoder: String,
    /// まだ切り替えていない予備の方式（[`Request::Start`] の `fallback`）。切り替えたあとは `None`。
    pub fallback: Option<VideoEncoder>,
    /// FFmpeg に渡す機器の識別（[`Request::Start`] の `devices`）。送出役が立ち上げ直したときに、同じ機器で送り直すため。
    pub devices: Option<Picked>,
    /// 送っていたい配信先の `id`（利用者が始めて、まだ止めていないもの）。
    pub outputs: Vec<String>,
}

impl Status {
    /// 1つでも「送出中」の配信先があるか。
    pub fn any_sending(&self) -> bool {
        self.destinations
            .iter()
            .any(|d| d.state == StateView::Sending)
    }
}

/// 配信先1つの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestinationView {
    pub id: String,
    pub label: String,
    pub state: StateView,
    /// 実測の速度（kbps）。始めていない、または起動した直後で測れなければ `None`。
    pub kbps: Option<u32>,
    /// 1 秒ごとの実測の速度（kbps）。古い順、最大 60 個。
    pub rate_history: Vec<u32>,
    /// 切れた時刻（1970 年からのミリ秒）。「送出中」から外れて、まだ戻っていないときだけ。
    pub dropped_at_ms: Option<u64>,
    /// 次に試すまでの秒数（切り上げ）。待っているときだけ。
    pub next_try_sec: Option<u64>,
    /// 始めてから、または最後に切れてから、FFmpeg を起動した回数（#13）。
    pub tries: u32,
    /// 回線が詰まり始めた時刻（1970 年からのミリ秒。#45）。送れていて、詰まっているときだけ。
    pub congested_since_ms: Option<u64>,
}

/// 設計書 7.3 の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateView {
    Stopped,
    Connecting,
    Sending,
    Reconnecting,
    FailedAuth,
    FailedStart,
}

impl From<State> for StateView {
    fn from(s: State) -> Self {
        match s {
            State::Stopped => Self::Stopped,
            State::Connecting => Self::Connecting,
            State::Sending => Self::Sending,
            State::Reconnecting => Self::Reconnecting,
            State::Failed(Failure::AuthRejected) => Self::FailedAuth,
            State::Failed(Failure::CouldNotStart) => Self::FailedStart,
        }
    }
}

/// 取り込み・圧縮の処理の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureView {
    Stopped,
    Running,
    Restarting,
    Failed,
}

impl From<CaptureState> for CaptureView {
    fn from(s: CaptureState) -> Self {
        match s {
            CaptureState::Stopped => Self::Stopped,
            CaptureState::Running => Self::Running,
            CaptureState::Restarting => Self::Restarting,
            CaptureState::Failed => Self::Failed,
        }
    }
}

/// 1つを1行にする（終わりに `\n` を付ける）。
pub fn encode<T: Serialize>(message: &T) -> String {
    let mut line = serde_json::to_string(message).expect("the messages are plain data");
    line.push('\n');
    line
}

/// 1行を読む。読めなければ `None`。
pub fn decode<'a, T: Deserialize<'a>>(line: &'a str) -> Option<T> {
    serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()
}
