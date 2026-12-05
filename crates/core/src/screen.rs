//! 画面に出すもの（#11、設計書 9章）。
//!
//! 送出役の状態、開いている現場ファイル、キーの有無、このPCで使う圧縮の部品から、
//! 上の帯の言葉、配信先ごとの印・線・文・ボタンを決める。画面はこれを受け取って描くだけで、判断しない。
//!
//! - 分からないものを「正常」にしない。送出役の答えがなければ、上の帯は「分からない」にする
//! - 正常なときは色の付く印・線を出さない（`DESIGN.md`）。色の付くものは、人が動く必要があるときだけ
//! - 文は言葉を持たない。画面が英語・日本語に直す（設計書 9.4）

use crate::args::VideoEncoder;
use crate::check::{pre_start, Fingerprint};
use crate::clock::jst_hm;
use crate::devices::Devices;
use crate::edit::Check;
use crate::ipc::{Awake, CaptureView, DestinationView, StateView, Status};
use crate::plan::enabled_outputs;
use crate::profile::{self, Input, Output, Profile, Protocol, Slot};
use serde::Serialize;
use std::collections::HashMap;

/// 画面に出すもの全部。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Screen {
    /// 現場の名前。現場ファイルを開いていなければ `None`。
    pub venue: Option<String>,
    pub top: Top,
    /// 上の帯のいちばん大事な操作。
    pub action: Option<ScreenAction>,
    /// 入力。現場ファイルを開いていなければ `None`。
    pub input: Option<InputView>,
    /// 映像の圧縮。
    pub compress: Compress,
    /// 戻りの映像。現場ファイルを開いていなければ `None`。
    pub return_video: Option<ReturnView>,
    /// 入力の映像から配信先への幹の線。
    pub trunk: Line,
    /// 配信先。1つにつき1行。現場ファイルの順。
    pub rows: Vec<Row>,
    /// スリープを防げているか（#12）。送っているあいだだけ `Off` 以外になる。
    pub awake: Awake,
    /// 圧縮を予備の方式に切り替えたか、失敗し続けているか（#44）。送っていないときは「始めたまま」。
    pub compressing: crate::fallback::Compressing,
    /// 取り込み・圧縮の処理の実測（#14、設計書 8.1）。送っていて、処理が動いていて、測れたときだけ値がある。
    pub out: OutMeter,
    /// 開始前の点検（#12。見本 L3 の左下）。送っていないときで、現場ファイルを開いているときだけ出す。
    /// 同じPCに Livecanary の結果があれば最後に1行足す（#22）。その行は「始められる」に使わない。
    pub checks: Vec<Check>,
    /// 二重化（#18、設計書 7.6。見本 L4）。送出役が二重化のつながりを開いているときだけ出す。
    pub pair: Option<PairBar>,
}

/// 上の帯に出す二重化の様子（#18）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairBar {
    /// この PC の役割。
    pub role: crate::profile::Role,
    pub line: PairLine,
}

/// 二重化の様子の文（#18）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PairLine {
    /// 相手が見えない（「待機中」とは出さない）。最後に捨てた知らせの理由（合言葉が違う、など）があれば添える。
    Unseen {
        rejected: Option<crate::pair::Reject>,
    },
    /// 相手が見える。相手が送出の最中か、相手のどの配信先も送れていない秒数（送れていれば `None`）。
    Seen {
        peer_sending: bool,
        failing_sec: Option<u64>,
    },
    /// 引き継ぐ理由はあるが、戻りの映像が届いているので引き継がない。
    Held { why: crate::pair::Why },
    /// この PC が引き継いだ。時刻は日本時間の「時:分」。メインの知らせが最後に届いてからの秒数を添える。
    TookOver {
        at: String,
        why: crate::pair::Why,
        silent_sec: Option<u64>,
    },
    /// 相手（待機のバックアップ）が引き継いだと知らせてきている（メインの PC）。
    PeerTookOver,
}

/// 送っている映像の欄に出す、取り込み・圧縮の処理の実測（#14）。分からない値は `None`。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OutMeter {
    /// 実時間の何倍で進んでいるか（100 倍した値）。
    pub speed_hundredths: Option<u32>,
    /// 処理を起動してから落としたコマの数。
    pub dropped_frames: Option<u64>,
}

/// 上の帯の、いまの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Top {
    /// 送出役の答えがない。送っているかどうか分からない。
    Unknown,
    /// 現場ファイルを開いていない。
    NoVenue,
    /// 送っていない。始めるのに足りないものがある（行に理由を出す）。
    NotReady,
    /// 送っていない。始められる。
    Ready,
    /// 送出中。始めてからの秒数。
    OnAir { seconds: u64 },
    /// 止めている途中。
    Stopping,
    /// 送っていない。待機のバックアップとして待っている（#18）。
    StandingBy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenAction {
    StartAll,
    /// 送出中の本番ロック（見本 L1・L2）。設定と入力を変えられない。止めるのは配信先ごとの長押し（#12）。
    Locked,
    /// 待機のバックアップとして待つ（#18。現場ファイルの役割が「待機」のとき、「すべて始める」の代わり）。
    Standby,
    /// 待機をやめる（#18）。
    StopStandby,
    /// 引き継いだバックアップを、長押しでメインへ戻す（#18、見本 L4）。本番ロックも兼ねる。
    HandBack,
}

/// 印（`DESIGN.md` 6章）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// 確かめて、問題なし。
    Ok,
    /// 見てほしい。
    Look,
    /// つなぎ直し中。
    Retrying,
    /// 止まった。
    Stopped,
    /// 始まっていない、または分からない。
    NotYet,
}

/// 線（`DESIGN.md` 5章）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Flowing,
    Retrying,
    Stopped,
    Idle,
}

/// 行の右のボタン。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Start,
    Stop,
}

/// 鍵の保管場所にキーが入っているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Saved,
    Missing,
    /// 確かめられていない（送出役に聞けなかった、保管場所を使えなかった）。
    Unknown,
}

/// 行の名前の下の文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Detail {
    /// 役目と送り方（「Main, SRT」）。送っていないときはキーの有無も添える。
    About { key: Option<Key> },
    /// つないでいる。まだ送れたと確かめていない。
    Connecting,
    /// 切れた。`at` は日本時間の時と分、`next_try_sec` は次に試すまでの秒数（試している最中なら `None`）。
    Dropped {
        at: Option<String>,
        next_try_sec: Option<u64>,
    },
    /// 送れているが、回線が詰まって送りきれていない（#45）。`since` は詰まり始めた日本時間の時と分。
    Congested { since: String },
    /// 配信先がキーを断った。
    KeyRejected,
    /// 送り出しを始められなかった。
    CouldNotStart,
    /// 始めていない。
    NotStarted,
}

/// 配信先の1行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub id: String,
    pub label: String,
    /// 役目と送り方。現場ファイルを読めなければ `None`。
    pub slot: Option<Slot>,
    pub protocol: Option<Protocol>,
    pub mark: Mark,
    /// 幹からこの行への枝の線。
    pub line: Line,
    /// 幹の縦の線のうち、1つ上の行からこの行までの部分。
    pub reach: Line,
    pub detail: Detail,
    /// 実測の速度。送っていない配信先は `None`。
    pub kbps: Option<u32>,
    /// 1 秒ごとの速度（古い順、最大 60 個）。
    pub history: Vec<u32>,
    /// 名前の下の線。直近 60 秒のうち、送れた時間と送れなかった時間（古い順、同じものはまとめる）。
    pub trail: Vec<Span>,
    pub button: Option<Button>,
}

/// 名前の下の線のひとつながり。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Span {
    pub kind: Trail,
    pub seconds: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trail {
    /// 送れなかった、または測っていない。
    Quiet,
    /// 送れた。
    Sent,
    /// 切れて、つなぎ直している（いまも続いている）。
    Retrying,
    /// 止まった（いまも続いている）。
    Stopped,
}

/// 線に出す秒数。
const TRAIL_SECONDS: usize = 60;

/// 名前の下の線を作る。終わりの「送れなかった」は、いまの印に合わせて色を付ける。
fn trail(history: &[u32], mark: Mark) -> Vec<Span> {
    let recent = &history[history.len().saturating_sub(TRAIL_SECONDS)..];
    let mut kinds = vec![Trail::Quiet; TRAIL_SECONDS - recent.len()];
    kinds.extend(
        recent
            .iter()
            .map(|&k| if k > 0 { Trail::Sent } else { Trail::Quiet }),
    );
    let now = match mark {
        Mark::Retrying => Some(Trail::Retrying),
        Mark::Stopped => Some(Trail::Stopped),
        _ => None,
    };
    if let Some(now) = now {
        // 測った時間の中だけに色を付ける（測っていない時間は分からないので付けない）
        for k in kinds.iter_mut().rev().take(recent.len()) {
            if *k != Trail::Quiet {
                break;
            }
            *k = now;
        }
    }
    let mut spans: Vec<Span> = Vec::new();
    for k in kinds {
        match spans.last_mut() {
            Some(last) if last.kind == k => last.seconds += 1,
            _ => spans.push(Span {
                kind: k,
                seconds: 1,
            }),
        }
    }
    spans
}

/// 入力。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InputView {
    /// キャプチャ機器の名前。テスト信号なら `None`。
    pub video_device: Option<String>,
    pub audio_device: Option<String>,
    pub width: u32,
    pub height: u32,
    /// コマの速さ（`59.94`、`30`）。
    pub fps: String,
    pub bitrate_kbps: u32,
    /// 入力の向き（#40）。`width`・`height` は入力の大きさ（回す前）。
    pub rotate: crate::profile::Rotate,
}

/// このPCで使う圧縮の部品を試した結果（窓が試す。設計書 5.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pick {
    /// まだ試していない、または試している最中。
    #[default]
    Checking,
    Chosen(VideoEncoder),
    /// 順に全部試して、どれも使えなかった。
    NoneWorks,
    /// 試せなかった（同梱の FFmpeg の指紋が合わない、など）。
    Unknown,
}

/// 映像の圧縮の、画面に出す形。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Compress {
    Checking,
    Chosen {
        label: &'static str,
    },
    /// このPCでは映像を圧縮できない（人が動く必要がある）。
    NoneWorks,
    Unknown,
}

impl From<Pick> for Compress {
    fn from(p: Pick) -> Self {
        match p {
            Pick::Checking => Self::Checking,
            Pick::Chosen(e) => Self::Chosen { label: e.label() },
            Pick::NoneWorks => Self::NoneWorks,
            Pick::Unknown => Self::Unknown,
        }
    }
}

/// 戻りの映像。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReturnView {
    /// どの配信先にも戻りの URL がない。
    NotSet,
    /// この配信先から受け取る（「使う」配信先のうち、戻りの URL がある最初のもの）。
    From { label: String },
}

/// 画面を決めるのに使うこと。
pub struct Facts<'a> {
    /// 送出役のいまの状態。答えがなければ `None`。
    pub sender: Option<&'a Status>,
    /// 窓で開いている現場ファイル。
    pub venue: Option<&'a Profile>,
    /// `key_ref` ごとのキーの有無。ないものは「分からない」。
    pub keys: &'a HashMap<String, Key>,
    /// このPCで使う圧縮の部品を試した結果。
    pub encoder: Pick,
    /// 最後に取った機器の一覧。まだ取っていなければ `None`。
    pub devices: Option<&'a Devices>,
    /// 同梱の FFmpeg の指紋を確かめた結果。
    pub ffmpeg: &'a Fingerprint,
    /// 同じPCの Livecanary の結果の1行（#22）。入っていなければ `None`。点検に出すだけで、「始められる」には使わない。
    pub canary: Option<&'a Check>,
    /// 開始前の試し圧縮の行（#36）と、予備の方式の試し圧縮の行（#44）。いまの現場の入力と画質でまだ試していなければ空。
    /// 試すのは「始める」を押したとき（窓が行う）。ここでは並びに出すだけ。
    pub trial: &'a [Check],
}

/// 画面に出すものを決める。
pub fn decide(f: &Facts) -> Screen {
    let Some(status) = f.sender else {
        return idle(f, Top::Unknown, false);
    };
    let mut screen = decide_with(status, f);
    screen.pair = pair_bar(status);
    screen
}

fn decide_with(status: &Status, f: &Facts) -> Screen {
    if status.destinations.is_empty() {
        if status.pair.as_ref().is_some_and(|p| p.standby.is_some()) {
            return idle(f, Top::StandingBy, true);
        }
        let top = match f.venue {
            None => Top::NoVenue,
            Some(p) if pre_start(p, f.devices, f.keys, f.encoder, f.ffmpeg).passed() => Top::Ready,
            Some(_) => Top::NotReady,
        };
        return idle(f, top, true);
    }
    sending(status, f)
}

/// 配信先の停止で何を止めるか（#12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopWhat {
    /// その配信先だけ。
    Output,
    /// 取り込み・圧縮も含めてすべて。送っている配信先がこれだけのとき。
    All,
}

/// 送出中は上の帯に「すべて停止」を置かない（見本 L1・L2 は本番ロックの印だけ）。
/// そのかわり、送っている最後の配信先を止めたら、取り込み・圧縮も止めて送出を終える。
pub fn stop_what(status: &Status, output_id: &str) -> StopWhat {
    match &status.session {
        Some(s) if s.outputs.iter().all(|id| id == output_id) => StopWhat::All,
        _ => StopWhat::Output,
    }
}

fn key_of(f: &Facts, o: &Output) -> Key {
    f.keys.get(&o.key_ref).copied().unwrap_or(Key::Unknown)
}

/// 送っていないとき（または送出役の答えがないとき）。行は開いている現場ファイルから作る。
/// 二重化の様子（#18）。
fn pair_bar(status: &Status) -> Option<PairBar> {
    use crate::pair::View;
    let p = status.pair.as_ref()?;
    let line = match p.view {
        View::TookOver(t) => PairLine::TookOver {
            at: jst_hm(t.at_ms),
            why: t.why,
            silent_sec: p.peer_silent_sec,
        },
        _ if p.peer_took_over => PairLine::PeerTookOver,
        View::Held { why } => PairLine::Held { why },
        View::Seen {
            sending,
            failing_sec,
        } => PairLine::Seen {
            peer_sending: sending,
            failing_sec,
        },
        View::Unseen { rejected } => PairLine::Unseen { rejected },
    };
    Some(PairBar { role: p.role, line })
}

fn idle(f: &Facts, top: Top, sender_known: bool) -> Screen {
    // 役割が「待機」の現場ファイルは、始める代わりに待つ（#18）。配信先を1つずつ始めることもしない
    let standby_role = f
        .venue
        .is_some_and(|p| p.role == crate::profile::Role::BackupStandby);
    let action = match top {
        Top::Ready if standby_role => Some(ScreenAction::Standby),
        Top::Ready => Some(ScreenAction::StartAll),
        Top::StandingBy => Some(ScreenAction::StopStandby),
        _ => None,
    };
    let pre = f
        .venue
        .map(|p| pre_start(p, f.devices, f.keys, f.encoder, f.ffmpeg));
    let rows = f
        .venue
        .map(|p| {
            enabled_outputs(p)
                .into_iter()
                .map(|o| {
                    let key = key_of(f, o);
                    // 配信先を1つだけ始めるときも、取り込み・圧縮の部品・FFmpeg の点検は通っていること
                    let can_start = sender_known
                        && !standby_role
                        && pre.as_ref().is_some_and(|r| r.passes_for(p, f.keys, &o.id));
                    Row {
                        id: o.id.clone(),
                        label: o.label.clone(),
                        slot: Some(o.slot),
                        protocol: Some(o.protocol),
                        // キーが入っていないと分かったときだけ「見てほしい」。分からないときは「まだ」
                        mark: if key == Key::Missing {
                            Mark::Look
                        } else {
                            Mark::NotYet
                        },
                        line: Line::Idle,
                        reach: Line::Idle,
                        detail: Detail::About { key: Some(key) },
                        kbps: None,
                        history: Vec::new(),
                        trail: trail(&[], Mark::NotYet),
                        button: can_start.then_some(Button::Start),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Screen {
        venue: f.venue.map(|p| p.name.clone()),
        top,
        action,
        input: f.venue.map(input_view),
        compress: f.encoder.into(),
        return_video: f.venue.map(return_view),
        trunk: Line::Idle,
        rows,
        awake: Awake::Off,
        compressing: crate::fallback::Compressing::AsStarted,
        out: Default::default(),
        checks: pre
            .map(|r| {
                r.checks
                    .into_iter()
                    .chain(f.trial.iter().cloned())
                    .chain(f.canary.cloned())
                    .collect()
            })
            .unwrap_or_default(),
        pair: None,
    }
}

/// 送っているとき（止めている途中も含む）。送出役が持っている現場ファイルを正とする。
fn sending(status: &Status, f: &Facts) -> Screen {
    let session = status.session.as_ref();
    let profile = session.and_then(|s| profile::read(&s.profile).ok());
    let encoder = session
        .and_then(|s| VideoEncoder::from_id(&s.encoder))
        .map_or(f.encoder, Pick::Chosen);
    let top = match (session, status.on_air_sec) {
        (Some(_), Some(seconds)) => Top::OnAir { seconds },
        _ => Top::Stopping,
    };
    let trunk = match status.capture {
        CaptureView::Running => Line::Flowing,
        CaptureView::Restarting => Line::Retrying,
        CaptureView::Failed => Line::Stopped,
        CaptureView::Stopped => Line::Idle,
    };
    let stopping = top == Top::Stopping;
    let mut rows: Vec<Row> = status
        .destinations
        .iter()
        .map(|d| {
            let output = profile
                .as_ref()
                .and_then(|p| p.outputs.iter().find(|o| o.id == d.id));
            row(d, output, stopping)
        })
        .collect();
    // 幹の縦の線：この行か、その下に動いている行があれば幹と同じ線、なければ動いていない線
    let mut below_active = false;
    for r in rows.iter_mut().rev() {
        below_active |= r.line != Line::Idle;
        r.reach = if below_active { trunk } else { Line::Idle };
    }
    Screen {
        venue: session.map(|s| s.profile_name.clone()),
        top,
        // 引き継いだバックアップは、本番ロックの代わりに「長押しでメインへ戻す」（#18）
        action: (!stopping).then_some(
            if status
                .pair
                .as_ref()
                .is_some_and(|p| matches!(p.view, crate::pair::View::TookOver(_)))
            {
                ScreenAction::HandBack
            } else {
                ScreenAction::Locked
            },
        ),
        input: profile.as_ref().map(input_view),
        compress: encoder.into(),
        return_video: profile.as_ref().map(return_view),
        trunk,
        rows,
        awake: status.awake,
        compressing: status.compressing,
        // 止めている途中と、処理が動いていないときは出さない（古い値を出さない）
        out: if !stopping && status.capture == CaptureView::Running {
            OutMeter {
                speed_hundredths: status.out.speed_hundredths,
                dropped_frames: status.out.dropped_frames,
            }
        } else {
            OutMeter::default()
        },
        checks: Vec::new(),
        pair: None,
    }
}

fn row(d: &DestinationView, output: Option<&Output>, stopping: bool) -> Row {
    let (mark, line, detail, button) = match d.state {
        StateView::Stopped => (Mark::NotYet, Line::Idle, Detail::NotStarted, Button::Start),
        StateView::Connecting => (Mark::NotYet, Line::Idle, Detail::Connecting, Button::Stop),
        // 詰まっていても流れてはいるので、線は流れているまま。印と文で知らせる（#45）
        StateView::Sending => match d.congested_since_ms {
            Some(at) => (
                Mark::Look,
                Line::Flowing,
                Detail::Congested { since: jst_hm(at) },
                Button::Stop,
            ),
            None => (
                Mark::Ok,
                Line::Flowing,
                Detail::About { key: None },
                Button::Stop,
            ),
        },
        StateView::Reconnecting => (
            Mark::Retrying,
            Line::Retrying,
            Detail::Dropped {
                at: d.dropped_at_ms.map(jst_hm),
                next_try_sec: d.next_try_sec,
            },
            Button::Stop,
        ),
        StateView::FailedAuth => (
            Mark::Stopped,
            Line::Stopped,
            Detail::KeyRejected,
            Button::Start,
        ),
        StateView::FailedStart => (
            Mark::Stopped,
            Line::Stopped,
            Detail::CouldNotStart,
            Button::Start,
        ),
    };
    Row {
        id: d.id.clone(),
        label: d.label.clone(),
        slot: output.map(|o| o.slot),
        protocol: output.map(|o| o.protocol),
        mark,
        line,
        reach: Line::Idle,
        detail,
        kbps: d.kbps,
        history: d.rate_history.clone(),
        trail: trail(&d.rate_history, mark),
        // 止めている途中は押せるものを出さない
        button: (!stopping).then_some(button),
    }
}

fn input_view(p: &Profile) -> InputView {
    let (video_device, audio_device) = match &p.input {
        Input::Device { video, audio } => (Some(video.clone()), Some(audio.clone())),
        Input::Test => (None, None),
    };
    InputView {
        video_device,
        audio_device,
        width: p.video.width,
        height: p.video.height,
        fps: fps_text(p.video.fps.num, p.video.fps.den),
        bitrate_kbps: p.video.bitrate_kbps,
        rotate: p.video.rotate,
    }
}

fn return_view(p: &Profile) -> ReturnView {
    crate::detect::target(p).map_or(ReturnView::NotSet, |t| ReturnView::From { label: t.label })
}

/// コマの速さを、小数第2位までの短い形にする（`60000/1001` → `59.94`、`30` → `30`）。
pub(crate) fn fps_text(num: u32, den: u32) -> String {
    let hundredths = (u64::from(num) * 100 + u64::from(den) / 2) / u64::from(den);
    let (whole, frac) = (hundredths / 100, hundredths % 100);
    match frac {
        0 => whole.to_string(),
        f if f % 10 == 0 => format!("{whole}.{}", f / 10),
        f => format!("{whole}.{f:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{AudioDevice, DeviceId, Format, Listed, Mode, VideoDevice};
    use crate::ipc::Session;
    use std::sync::LazyLock;

    /// 現場ファイルの機器が1つずつ見つかった一覧（Windows）。
    static FOUND: LazyLock<Devices> = LazyLock::new(|| Devices {
        video: Listed::Known(vec![VideoDevice {
            name: "Delta Capture 4K".into(),
            id: DeviceId::Dshow {
                alternative_name: "@device_pnp_a".into(),
            },
            also_audio: false,
            screen: false,
            modes: Listed::Known(vec![Mode {
                format: Format::PixelFormat("yuyv422".into()),
                pin: None,
                min_width: 1920,
                min_height: 1080,
                max_width: 1920,
                max_height: 1080,
                min_fps: 59.94,
                max_fps: 59.94,
            }]),
        }]),
        audio: Listed::Known(vec![AudioDevice {
            name: "Nimbus Audio 8".into(),
            id: DeviceId::Dshow {
                alternative_name: "@device_cm_b".into(),
            },
        }]),
        unclear: Vec::new(),
    });

    const PROFILE: &str = r#"{
      "format": 1,
      "name": "サンプル会場A",
      "role": "main",
      "input": { "kind": "device", "video": "Delta Capture 4K", "audio": "Nimbus Audio 8" },
      "video": { "width": 1920, "height": 1080, "fps": "60000/1001", "bitrate_kbps": 6000, "keyframe_sec": 2 },
      "audio": { "bitrate_kbps": 160, "sample_rate": 48000, "channels": 2 },
      "outputs": [
        { "id": "a", "slot": "main", "label": "Example Live", "protocol": "srt", "url": "srt://ingest.example.invalid:9000", "key_ref": "a", "enabled": true, "return_url": null },
        { "id": "b", "slot": "backup", "label": "Example Live B", "protocol": "rtmps", "url": "rtmps://backup.example.invalid/live", "key_ref": "b", "enabled": true, "return_url": "https://cdn.example.invalid/live/b.m3u8" },
        { "id": "c", "slot": "extra", "label": "Demo Stream", "protocol": "rtmp", "url": "rtmp://demo.example.invalid/live", "key_ref": "c", "enabled": true, "return_url": null },
        { "id": "d", "slot": "extra", "label": "使わない配信先", "protocol": "rtmp", "url": "rtmp://off.example.invalid/live", "key_ref": "d", "enabled": false, "return_url": null }
      ],
      "monitor": { "silence_sec": 10, "freeze_sec": 10, "black_sec": 10, "audio_target_lufs": -24, "alarm_sound": true }
    }"#;

    fn profile() -> Profile {
        profile::read(PROFILE).expect("the sample profile is valid")
    }

    fn keys(all: Key) -> HashMap<String, Key> {
        ["a", "b", "c"]
            .iter()
            .map(|k| (k.to_string(), all))
            .collect()
    }

    fn idle_status() -> Status {
        Status {
            session: None,
            on_air_sec: None,
            capture: CaptureView::Stopped,
            destinations: Vec::new(),
            awake: Awake::Off,
            compressing: crate::fallback::Compressing::AsStarted,
            out: Default::default(),
            pair: None,
        }
    }

    fn dest(id: &str, state: StateView) -> DestinationView {
        DestinationView {
            id: id.into(),
            label: format!("label {id}"),
            state,
            kbps: None,
            rate_history: Vec::new(),
            dropped_at_ms: None,
            next_try_sec: None,
            tries: 0,
            congested_since_ms: None,
        }
    }

    fn on_air(dests: Vec<DestinationView>) -> Status {
        Status {
            session: Some(Session {
                profile_name: "サンプル会場A".into(),
                profile: PROFILE.into(),
                encoder: "h264_nvenc".into(),
                fallback: None,
                devices: None,
                outputs: vec!["a".into(), "b".into(), "c".into()],
            }),
            on_air_sec: Some(4368),
            capture: CaptureView::Running,
            destinations: dests,
            awake: Awake::Held,
            compressing: crate::fallback::Compressing::AsStarted,
            out: Default::default(),
            pair: None,
        }
    }

    #[test]
    fn the_measured_speed_is_shown_only_while_the_capture_runs() {
        let p = profile();
        let k = keys(Key::Saved);
        let measured = crate::ipc::OutView {
            monitor_port: Some(40300),
            speed_hundredths: Some(99),
            dropped_frames: Some(3),
        };
        let shown = |st: &Status| {
            decide(&Facts {
                sender: Some(st),
                venue: Some(&p),
                keys: &k,
                encoder: Pick::Chosen(VideoEncoder::Nvenc),
                devices: Some(&FOUND),
                ffmpeg: &Fingerprint::Matched,
                canary: None,
                trial: &[],
            })
            .out
        };
        let mut st = on_air(vec![dest("a", StateView::Sending)]);
        st.out = measured.clone();
        assert_eq!(
            shown(&st),
            OutMeter {
                speed_hundredths: Some(99),
                dropped_frames: Some(3)
            }
        );
        // 取り込み・圧縮の処理を立ち上げ直しているあいだは、前の値を出さない
        st.capture = CaptureView::Restarting;
        assert_eq!(shown(&st), OutMeter::default());
        // 止めている途中も出さない
        let mut stopping = on_air(vec![dest("a", StateView::Sending)]);
        stopping.out = measured;
        stopping.on_air_sec = None;
        assert_eq!(shown(&stopping), OutMeter::default());
        // 送っていないときは何もない
        assert_eq!(shown(&idle_status()), OutMeter::default());
    }

    #[test]
    fn no_answer_from_the_sender_is_unknown_not_ready() {
        let p = profile();
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: None,
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::Unknown);
        assert_eq!(s.action, None);
        assert!(s.rows.iter().all(|r| r.button.is_none()));
    }

    #[test]
    fn a_livecanary_alert_is_shown_last_but_does_not_stop_the_start() {
        use crate::edit::{Check, CheckMark, Say};
        let p = profile();
        let st = idle_status();
        let k = keys(Key::Saved);
        let alert = Check {
            mark: CheckMark::Alert,
            say: Say::CanaryFindings {
                count: 1,
                first: None,
            },
        };
        let facts = |canary| Facts {
            sender: Some(&st),
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary,
            trial: &[],
        };
        let without = decide(&facts(None));
        let with = decide(&facts(Some(&alert)));
        assert_eq!(with.top, Top::Ready);
        assert_eq!(with.action, without.action);
        assert_eq!(with.checks.len(), without.checks.len() + 1);
        assert_eq!(with.checks.last(), Some(&alert));
        assert_eq!(with.rows, without.rows);
    }

    #[test]
    fn the_trial_comes_after_the_four_checks_and_before_livecanary() {
        use crate::edit::{Check, CheckMark, Say};
        let p = profile();
        let st = idle_status();
        let k = keys(Key::Saved);
        let canary = Check {
            mark: CheckMark::Ok,
            say: Say::CanaryClear,
        };
        let slow = crate::trial::check(
            crate::trial::State::Done(crate::trial::Outcome::TooSlow { hundredths: 82 }),
            &p.video,
        );
        let s = decide(&Facts {
            sender: Some(&st),
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: Some(&canary),
            trial: std::slice::from_ref(&slow),
        });
        assert_eq!(s.checks.len(), 6);
        assert_eq!(s.checks[4], slow);
        assert_eq!(s.checks[5], canary);
    }

    #[test]
    fn without_a_venue_file_nothing_can_start() {
        let st = idle_status();
        let k = HashMap::new();
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::NoVenue);
        assert_eq!(s.action, None);
        assert!(s.rows.is_empty());
        assert_eq!(s.return_video, None);
    }

    #[test]
    fn ready_needs_every_key_and_an_encoder() {
        let p = profile();
        let st = idle_status();
        let saved = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: Some(&p),
            keys: &saved,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::Ready);
        assert_eq!(s.action, Some(ScreenAction::StartAll));
        // 「使う」配信先だけ、現場ファイルの順
        let ids: Vec<&str> = s.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(s.rows.iter().all(|r| r.mark == Mark::NotYet
            && r.line == Line::Idle
            && r.button == Some(Button::Start)));
        assert_eq!(s.compress, Compress::Chosen { label: "NVENC" });
        assert_eq!(
            s.return_video,
            Some(ReturnView::From {
                label: "Example Live B".into()
            })
        );

        // 圧縮の部品が決まっていなければ始められない
        for pick in [Pick::Checking, Pick::NoneWorks, Pick::Unknown] {
            let s = decide(&Facts {
                sender: Some(&st),
                venue: Some(&p),
                keys: &saved,
                encoder: pick,
                devices: Some(&FOUND),
                ffmpeg: &Fingerprint::Matched,
                canary: None,
                trial: &[],
            });
            assert_eq!(s.top, Top::NotReady);
            assert_eq!(s.compress, pick.into());
            assert!(s.rows.iter().all(|r| r.button.is_none()));
        }
    }

    #[test]
    fn a_missing_key_asks_for_a_look_and_an_unknown_key_does_not_pass() {
        let p = profile();
        let st = idle_status();
        let mut k = keys(Key::Saved);
        k.insert("b".into(), Key::Missing);
        k.remove("c");
        let s = decide(&Facts {
            sender: Some(&st),
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::Nvenc),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::NotReady);
        assert_eq!(s.action, None);
        assert_eq!(s.rows[0].button, Some(Button::Start));
        assert_eq!(s.rows[1].mark, Mark::Look);
        assert_eq!(
            s.rows[1].detail,
            Detail::About {
                key: Some(Key::Missing)
            }
        );
        assert_eq!(s.rows[1].button, None);
        // 分からないものは「見てほしい」にも「正常」にもしない
        assert_eq!(s.rows[2].mark, Mark::NotYet);
        assert_eq!(
            s.rows[2].detail,
            Detail::About {
                key: Some(Key::Unknown)
            }
        );
        assert_eq!(s.rows[2].button, None);
    }

    #[test]
    fn only_the_congested_destination_is_marked() {
        let mut b = dest("b", StateView::Sending);
        // 2026-12-04 09:41（日本時間）
        b.congested_since_ms = Some(1_796_344_860_000);
        let st = on_air(vec![dest("a", StateView::Sending), b]);
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(
            (s.rows[0].mark, &s.rows[0].detail),
            (Mark::Ok, &Detail::About { key: None })
        );
        assert_eq!(s.rows[1].mark, Mark::Look);
        assert_eq!(s.rows[1].line, Line::Flowing);
        assert_eq!(
            s.rows[1].detail,
            Detail::Congested {
                since: "9:41".into()
            }
        );
        assert_eq!(s.trunk, Line::Flowing);
    }

    #[test]
    fn calm_sending_has_no_colored_marks_or_lines() {
        let mut a = dest("a", StateView::Sending);
        a.kbps = Some(6012);
        a.rate_history = vec![6000, 6012];
        let st = on_air(vec![
            a,
            dest("b", StateView::Sending),
            dest("c", StateView::Sending),
        ]);
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::OnAir { seconds: 4368 });
        assert_eq!(s.action, Some(ScreenAction::Locked));
        assert_eq!(s.venue.as_deref(), Some("サンプル会場A"));
        assert_eq!(s.compress, Compress::Chosen { label: "NVENC" });
        assert_eq!(s.trunk, Line::Flowing);
        for r in &s.rows {
            assert_eq!(
                (r.mark, r.line, r.reach),
                (Mark::Ok, Line::Flowing, Line::Flowing)
            );
            assert_eq!(r.button, Some(Button::Stop));
        }
        assert_eq!(s.rows[0].kbps, Some(6012));
        assert_eq!(s.rows[0].history, vec![6000, 6012]);
        assert_eq!(s.rows[1].slot, Some(Slot::Backup));
        assert_eq!(s.rows[1].protocol, Some(Protocol::Rtmps));
    }

    #[test]
    fn trouble_shows_on_its_own_row_only() {
        let mut b = dest("b", StateView::Reconnecting);
        b.kbps = Some(0);
        b.dropped_at_ms = Some(1_796_344_860_000);
        b.next_try_sec = Some(4);
        let st = on_air(vec![
            dest("a", StateView::Sending),
            b,
            dest("c", StateView::Stopped),
        ]);
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.rows[0].mark, Mark::Ok);
        assert_eq!(s.rows[1].mark, Mark::Retrying);
        assert_eq!(s.rows[1].line, Line::Retrying);
        assert_eq!(
            s.rows[1].detail,
            Detail::Dropped {
                at: Some("9:41".into()),
                next_try_sec: Some(4)
            }
        );
        assert_eq!(s.rows[1].kbps, Some(0));
        assert_eq!(s.rows[2].mark, Mark::NotYet);
        assert_eq!(s.rows[2].detail, Detail::NotStarted);
        assert_eq!(s.rows[2].button, Some(Button::Start));
        // 幹の縦の線は、動いている最後の行まで流れ、その下は動いていない線
        let reach: Vec<Line> = s.rows.iter().map(|r| r.reach).collect();
        assert_eq!(reach, [Line::Flowing, Line::Flowing, Line::Idle]);
    }

    #[test]
    fn failures_are_stopped_and_can_be_started_again() {
        let st = on_air(vec![
            dest("a", StateView::FailedAuth),
            dest("b", StateView::FailedStart),
            dest("c", StateView::Connecting),
        ]);
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.rows[0].detail, Detail::KeyRejected);
        assert_eq!(s.rows[1].detail, Detail::CouldNotStart);
        for r in &s.rows[..2] {
            assert_eq!(
                (r.mark, r.line, r.button),
                (Mark::Stopped, Line::Stopped, Some(Button::Start))
            );
        }
        // つないでいる最中は、まだ確かめていないので「まだ」
        assert_eq!(s.rows[2].mark, Mark::NotYet);
        assert_eq!(s.rows[2].detail, Detail::Connecting);
        assert_eq!(s.rows[2].button, Some(Button::Stop));
    }

    #[test]
    fn the_capture_restarting_shows_on_the_trunk() {
        let mut st = on_air(vec![dest("a", StateView::Reconnecting)]);
        st.capture = CaptureView::Restarting;
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.trunk, Line::Retrying);
        assert_eq!(s.rows[0].reach, Line::Retrying);
    }

    #[test]
    fn stopping_offers_no_buttons() {
        let mut st = on_air(vec![dest("a", StateView::Sending)]);
        st.session = None;
        st.on_air_sec = None;
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: None,
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(s.top, Top::Stopping);
        assert_eq!(s.action, None);
        assert_eq!(s.rows[0].button, None);
        // 現場ファイルが分からないので、役目と送り方は「分からない」
        assert_eq!(s.rows[0].slot, None);
    }

    #[test]
    fn the_sleep_mark_shows_only_what_the_sender_said_while_sending() {
        let k = keys(Key::Saved);
        let p = profile();
        let idle = decide(&Facts {
            sender: Some(&idle_status()),
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Checking,
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        assert_eq!(idle.awake, Awake::Off);
        for said in [Awake::Held, Awake::Failed] {
            let mut st = on_air(vec![dest("a", StateView::Sending)]);
            st.awake = said;
            let s = decide(&Facts {
                sender: Some(&st),
                venue: None,
                keys: &k,
                encoder: Pick::Checking,
                devices: Some(&FOUND),
                ffmpeg: &Fingerprint::Matched,
                canary: None,
                trial: &[],
            });
            assert_eq!(s.awake, said);
        }
    }

    #[test]
    fn stopping_the_last_destination_stops_everything() {
        let mut st = on_air(vec![
            dest("a", StateView::Sending),
            dest("b", StateView::Sending),
        ]);
        st.session.as_mut().unwrap().outputs = vec!["a".into(), "b".into()];
        assert_eq!(stop_what(&st, "a"), StopWhat::Output);
        st.session.as_mut().unwrap().outputs = vec!["b".into()];
        assert_eq!(stop_what(&st, "b"), StopWhat::All);
        // 送っていない配信先を止めるよう言われても、送っているものは止めない
        assert_eq!(stop_what(&st, "a"), StopWhat::Output);
        st.session = None;
        assert_eq!(stop_what(&st, "a"), StopWhat::Output);
    }

    #[test]
    fn frame_rates_read_like_people_write_them() {
        assert_eq!(fps_text(60000, 1001), "59.94");
        assert_eq!(fps_text(30000, 1001), "29.97");
        assert_eq!(fps_text(24000, 1001), "23.98");
        assert_eq!(fps_text(30, 1), "30");
        assert_eq!(fps_text(25, 2), "12.5");
    }

    #[test]
    fn the_screen_is_plain_json() {
        let p = profile();
        let st = idle_status();
        let k = keys(Key::Saved);
        let s = decide(&Facts {
            sender: Some(&st),
            venue: Some(&p),
            keys: &k,
            encoder: Pick::Chosen(VideoEncoder::MediaFoundation),
            devices: Some(&FOUND),
            ffmpeg: &Fingerprint::Matched,
            canary: None,
            trial: &[],
        });
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["top"]["kind"], "ready");
        assert_eq!(v["rows"][0]["detail"]["kind"], "about");
        assert_eq!(v["rows"][0]["detail"]["key"], "saved");
        assert_eq!(v["rows"][0]["slot"], "main");
        assert_eq!(v["input"]["fps"], "59.94");
        assert_eq!(v["compress"]["kind"], "chosen");
        assert_eq!(v["compress"]["label"], "Media Foundation");
    }

    #[test]
    fn the_trail_shows_sent_time_and_colors_only_the_trouble_now() {
        let span = |kind, seconds| Span { kind, seconds };
        assert_eq!(trail(&[], Mark::NotYet), [span(Trail::Quiet, 60)]);
        let mut h = vec![6000; 40];
        h.extend([0, 0]);
        h.extend(vec![6000; 13]);
        h.extend([0; 5]);
        assert_eq!(
            trail(&h, Mark::Retrying),
            [
                span(Trail::Sent, 40),
                span(Trail::Quiet, 2),
                span(Trail::Sent, 13),
                span(Trail::Retrying, 5)
            ]
        );
        // 送れているいまは、前の途切れに色を付けない
        h.extend([6000; 3]);
        assert_eq!(
            trail(&h, Mark::Ok),
            [
                span(Trail::Sent, 37),
                span(Trail::Quiet, 2),
                span(Trail::Sent, 13),
                span(Trail::Quiet, 5),
                span(Trail::Sent, 3)
            ]
        );
        // 始めたばかり：まだ測っていない時間は「送れなかった」と同じ線
        assert_eq!(
            trail(&[0, 0], Mark::Stopped),
            [span(Trail::Quiet, 58), span(Trail::Stopped, 2)]
        );
    }
}
