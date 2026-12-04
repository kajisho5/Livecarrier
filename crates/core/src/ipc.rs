//! 窓と送出役のあいだのやりとり（#43、設計書 10章）。
//!
//! 同じ PC の中の通信（Windows は名前付きパイプ、macOS は Unix ドメインソケット）で、1行に1つの JSON を送る。
//! 窓が1つ頼み（[`Request`]）を書き、送出役が1つ答え（[`Response`]）を書く。送出役から先には書かない。
//!
//! - 配信キーは、利用者が保存するときだけ窓から送出役へ載せる（[`Request::SaveKey`]、#10）。
//!   送出役から窓へは載せない。答えは「入っている・入っていない」だけ。現場ファイルはキーを持たない（#5）
//! - 1行の長さには上限（[`MAX_LINE`]）を設ける

use crate::redact::StreamKey;
use crate::state::{CaptureState, Failure, State};
use serde::{Deserialize, Serialize};

/// やりとりの決まりのバージョン。窓と送出役で違えば、窓は送出役を使わない。
pub const PROTOCOL: u32 = 2;

/// 1行の長さの上限（バイト）。現場ファイルが入る大きさにする。
pub const MAX_LINE: usize = 1 << 20;

/// 窓から送出役への頼み。中身のない頼みも `{}` の形にする（知らない項目を断るため）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// つないだら最初に送る。
    Hello { protocol: u32, version: String },
    /// 送出を始める。`profile` は現場ファイルの中身、`encoder` は FFmpeg での圧縮の部品の名前。
    Start { profile: String, encoder: String },
    /// 送出を止める。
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
    /// 始めなかった。
    Refused { reason: Refusal },
    /// 止めている。
    Stopping {},
    /// いまの状態。
    Status { status: Status },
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
    /// 鍵の保管場所を使えなかった。
    KeyFailed { problem: KeyProblem },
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
}

/// 送出役のいまの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// 送出の最中なら、その中身（始めてから、止めると言われるまで）。
    /// 窓を開き直したときや、送出役を立ち上げ直したときに、窓はこれで送り直す。
    pub session: Option<Session>,
    pub capture: CaptureView,
    pub destinations: Vec<DestinationView>,
}

/// 送出の中身。キーは入らない（現場ファイルはキーを持たない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub profile_name: String,
    /// 現場ファイルの中身。
    pub profile: String,
    /// FFmpeg での圧縮の部品の名前。
    pub encoder: String,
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
