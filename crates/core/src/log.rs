//! 本番の記録（#13、設計書 9章 `L7-Record.png`）。
//!
//! - 送出役の状態の移り変わりから出来事を作る（[`Tracker`]）。時刻・配信先・何が起きたか・続いた秒数を持つ
//! - 出来事は日本時間の日ごとのファイルに 1 行ずつ JSON で足していく（[`encode_line`]、[`read_events`]）
//! - 保存する日数を過ぎたファイルを選ぶ（[`expired`]）。日数は設定で変えられる（既定 30 日）
//! - 画面の記録（[`view`]）と、Excel でそのまま開ける CSV（[`to_csv`]）を作る
//! - FFmpeg の出力は伏せ字を通して別のファイルに残す（[`ffmpeg_log_line`]）。大きさの上限を超えたら古いものから消す
//!
//! 配信キーは出来事に入らない（出来事が持つのは配信先の `id` と名前だけ）。FFmpeg の出力は必ず [`crate::redact`] を通す。

use crate::args::VideoEncoder;
use crate::clock::{jst, jst_csv, jst_date, jst_hm, jst_hms};
use crate::fallback::Compressing;
use crate::ipc::{CaptureView, StateView, Status};
use crate::redact::{redact, StreamKey};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// 保存する日数の既定。
pub const KEEP_DAYS_DEFAULT: u32 = 30;
/// 保存する日数の上限（10 年）。
pub const KEEP_DAYS_MAX: u32 = 3650;

/// FFmpeg の出力のファイル1つの大きさの上限。超えたら次のファイルに移る。
pub const FFMPEG_LOG_BYTES: u64 = 10 * 1024 * 1024;
/// FFmpeg の出力のファイルを何個まで残すか（いま書いているものを含む）。合わせて最大 50 MiB。
pub const FFMPEG_LOG_FILES: usize = 5;

/// 出来事1つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// 起きた時刻（1970 年からのミリ秒）。
    pub at_ms: u64,
    /// どの配信先のことか。送出全体のことなら `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Named>,
    pub what: What,
    /// 続いた秒数（戻るまでにかかった時間、送った時間など）。決まらない出来事は `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
}

/// 配信先の `id` と、利用者が付けた名前。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub id: String,
    pub label: String,
}

/// 何が起きたか。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum What {
    /// 送出を始めた。`outputs` はこの送出で使う配信先（現場ファイルで「使う」になっているもの）。
    SessionStarted {
        profile_name: String,
        outputs: Vec<Named>,
    },
    /// 送出を止めた。秒数は送出していた長さ。
    SessionStopped,
    /// 配信先へ送れ始めた（始めてから初めて）。
    Started,
    /// 始めてから一度も送れないうちに、最初の接続が切れた。もう一度試している。
    NotConnected,
    /// 送れていたのが切れた。`others_sending` はそのとき、ほかの配信先が送れていたか。
    Dropped { others_sending: bool },
    /// 切れたあと、また送れた。秒数は切れていた長さ。`tries` は切れてから FFmpeg を起動した回数（0 は起動し直さずに戻った）。
    Back { tries: u32 },
    /// 利用者が止めた。秒数は始めてからの長さ。
    Stopped,
    /// 配信先がキーを受け付けなかった。もう試さない。
    FailedAuth,
    /// FFmpeg を起動できなかった。
    FailedStart,
    /// 入力の取り込みが止まり、起動し直している。
    CaptureRestarting,
    /// 入力の取り込みが戻った。秒数は止まっていた長さ。
    CaptureBack,
    /// 入力の取り込みを続けられなかった。
    CaptureFailed,
    /// 窓が送出役とつながらなかった。秒数はつながらなかった長さ。窓が書く（設計書 10章）。
    SenderGap,
    /// 映像の圧縮の部品が失敗し続けたので、予備の方式に切り替えた（#44）。
    EncoderSwitched {
        from: VideoEncoder,
        to: VideoEncoder,
    },
    /// 映像の圧縮の部品が失敗し続けているが、試し圧縮に通った予備の方式がないので切り替えなかった（#44）。
    EncoderFailing { encoder: VideoEncoder },
    /// 配信先への回線が詰まって、送りきれなくなった（#45）。時刻は詰まり始めた時刻。
    Congested,
    /// 回線の詰まりが消えた。秒数は詰まっていた長さ。
    Uncongested,
    /// 待機のバックアップとして待ち始めた（#18）。
    StandbyStarted { profile_name: String },
    /// 待機をやめた（人が止めた）。
    StandbyStopped,
    /// この PC（待機のバックアップ）が引き継いだ。時刻は引き継いだ時刻。
    TookOver {
        why: crate::pair::Why,
        return_seen: crate::pair::ReturnSeen,
    },
    /// 相手（待機のバックアップ）が引き継いだと知らせてきた（メインが書く）。
    PeerTookOver,
    /// 人がメインへ戻した（バックアップが書く）。
    HandedBack,
}

// ---------------------------------------------------------------------------
// 状態の移り変わりから出来事を作る

/// 送出役の状態を続けて受け取り、変わった所を出来事にする。
#[derive(Debug, Default)]
pub struct Tracker {
    session: Option<SessionMark>,
    dests: Vec<DestMark>,
    capture: Option<CaptureView>,
    capture_down_since: Option<u64>,
    compressing: Compressing,
    /// 二重化（#18）：待機していたか、引き継いでいたか、相手が引き継いだと知らせていたか。
    standing_by: bool,
    took_over: bool,
    peer_took_over: bool,
}

#[derive(Debug)]
struct SessionMark {
    on_air_sec: u64,
}

#[derive(Debug)]
struct DestMark {
    id: String,
    label: String,
    state: StateView,
    started_ms: u64,
    down_since: Option<u64>,
    sent: bool,
    not_connected: bool,
    /// 詰まり始めた時刻（#45）。
    congested_since: Option<u64>,
}

impl DestMark {
    fn active(&self) -> bool {
        matches!(
            self.state,
            StateView::Connecting | StateView::Sending | StateView::Reconnecting
        )
    }
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// いまの状態を受け取り、前と比べて起きた出来事を返す。`now_ms` は 1970 年からのミリ秒。
    pub fn observe(&mut self, status: &Status, now_ms: u64) -> Vec<Event> {
        let mut out = Vec::new();

        if let (None, Some(session)) = (&self.session, &status.session) {
            out.push(Event {
                at_ms: now_ms,
                output: None,
                what: What::SessionStarted {
                    profile_name: session.profile_name.clone(),
                    outputs: status
                        .destinations
                        .iter()
                        .map(|d| Named {
                            id: d.id.clone(),
                            label: d.label.clone(),
                        })
                        .collect(),
                },
                seconds: None,
            });
            self.session = Some(SessionMark { on_air_sec: 0 });
        }
        if let (Some(mark), Some(sec)) = (&mut self.session, status.on_air_sec) {
            mark.on_air_sec = sec;
        }

        for d in &status.destinations {
            let others_sending = status
                .destinations
                .iter()
                .any(|o| o.id != d.id && o.state == StateView::Sending);
            let i = match self.dests.iter().position(|m| m.id == d.id) {
                Some(i) => i,
                None => {
                    self.dests.push(DestMark {
                        id: d.id.clone(),
                        label: d.label.clone(),
                        state: StateView::Stopped,
                        started_ms: now_ms,
                        down_since: None,
                        sent: false,
                        not_connected: false,
                        congested_since: None,
                    });
                    self.dests.len() - 1
                }
            };
            let m = &mut self.dests[i];
            m.label.clone_from(&d.label);
            let named = Named {
                id: m.id.clone(),
                label: m.label.clone(),
            };
            let event = |what, at_ms, seconds| Event {
                at_ms,
                output: Some(named.clone()),
                what,
                seconds,
            };
            let before = m.state;
            let after = d.state;
            // 詰まり（#45）。送れているあいだだけ数える。切れた・止めたときは、そちらの出来事を書く
            let congested = d.congested_since_ms.filter(|_| after == StateView::Sending);
            match (m.congested_since, congested) {
                (None, Some(at)) => {
                    out.push(event(What::Congested, at, None));
                    m.congested_since = Some(at);
                }
                (Some(since), None) => {
                    if after == StateView::Sending {
                        out.push(event(
                            What::Uncongested,
                            now_ms,
                            Some(now_ms.saturating_sub(since) / 1000),
                        ));
                    }
                    m.congested_since = None;
                }
                _ => {}
            }
            if before == after {
                continue;
            }
            // 止まっていたものが動き出した：利用者が始めた
            if !m.active()
                && matches!(
                    after,
                    StateView::Connecting | StateView::Sending | StateView::Reconnecting
                )
            {
                m.started_ms = now_ms;
                m.down_since = None;
                m.sent = false;
                m.not_connected = false;
            }
            match after {
                StateView::Sending => {
                    if let Some(since) = m.down_since.take() {
                        out.push(event(
                            What::Back { tries: d.tries },
                            now_ms,
                            Some(now_ms.saturating_sub(since) / 1000),
                        ));
                    } else if !m.sent {
                        out.push(event(What::Started, now_ms, None));
                    }
                    m.sent = true;
                }
                StateView::Connecting | StateView::Reconnecting if before == StateView::Sending => {
                    let at = d.dropped_at_ms.unwrap_or(now_ms);
                    out.push(event(What::Dropped { others_sending }, at, None));
                    m.down_since = Some(at);
                }
                StateView::Reconnecting if !m.sent && !m.not_connected => {
                    out.push(event(What::NotConnected, now_ms, None));
                    m.not_connected = true;
                }
                StateView::Connecting | StateView::Reconnecting => {}
                StateView::FailedAuth => {
                    out.push(event(What::FailedAuth, now_ms, None));
                    m.down_since = None;
                }
                StateView::FailedStart => {
                    out.push(event(What::FailedStart, now_ms, None));
                    m.down_since = None;
                }
                StateView::Stopped => {
                    if m.active() {
                        out.push(event(
                            What::Stopped,
                            now_ms,
                            Some(now_ms.saturating_sub(m.started_ms) / 1000),
                        ));
                    }
                    m.down_since = None;
                }
            }
            m.state = after;
        }
        // 一覧から消えた配信先は、止まったものとして扱う
        let mut i = 0;
        while i < self.dests.len() {
            let m = &self.dests[i];
            if status.destinations.iter().any(|d| d.id == m.id) {
                i += 1;
                continue;
            }
            if m.active() {
                out.push(Event {
                    at_ms: now_ms,
                    output: Some(Named {
                        id: m.id.clone(),
                        label: m.label.clone(),
                    }),
                    what: What::Stopped,
                    seconds: Some(now_ms.saturating_sub(m.started_ms) / 1000),
                });
            }
            self.dests.remove(i);
        }

        let capture = status.capture;
        let before = self.capture.replace(capture);
        if before.is_some_and(|b| b != capture)
            || (before.is_none() && capture != CaptureView::Stopped)
        {
            let at = |what, seconds| Event {
                at_ms: now_ms,
                output: None,
                what,
                seconds,
            };
            match capture {
                CaptureView::Restarting => {
                    out.push(at(What::CaptureRestarting, None));
                    self.capture_down_since = Some(now_ms);
                }
                CaptureView::Running => {
                    if let Some(since) = self.capture_down_since.take() {
                        out.push(at(
                            What::CaptureBack,
                            Some(now_ms.saturating_sub(since) / 1000),
                        ));
                    }
                }
                CaptureView::Failed => {
                    out.push(at(What::CaptureFailed, None));
                    self.capture_down_since = None;
                }
                CaptureView::Stopped => self.capture_down_since = None,
            }
        }

        // 圧縮の様子（#44）。変わったときだけ書く
        let before = std::mem::replace(&mut self.compressing, status.compressing);
        if before != status.compressing {
            let what = match status.compressing {
                Compressing::Switched { from, to, .. } => Some(What::EncoderSwitched { from, to }),
                Compressing::FailingNoFallback { encoder } => {
                    Some(What::EncoderFailing { encoder })
                }
                Compressing::AsStarted => None,
            };
            if let Some(what) = what {
                out.push(Event {
                    at_ms: now_ms,
                    output: None,
                    what,
                    seconds: None,
                });
            }
        }

        // 二重化（#18）。引き継ぎは送出を始めた出来事のあと、メインへ戻したことは送出を止めた出来事の前に書く
        let at = |what| Event {
            at_ms: now_ms,
            output: None,
            what,
            seconds: None,
        };
        let pair = status.pair.as_ref();
        let standby = pair.and_then(|p| p.standby.as_ref());
        let took_over = pair.and_then(|p| match p.view {
            crate::pair::View::TookOver(t) => Some(t),
            _ => None,
        });
        if let Some(t) = took_over {
            if !self.took_over {
                out.push(at(What::TookOver {
                    why: t.why,
                    return_seen: t.return_seen,
                }));
            }
        } else if self.took_over && standby.is_some() {
            out.push(at(What::HandedBack));
        }
        self.took_over = took_over.is_some();
        match (self.standing_by, standby) {
            (false, Some(s)) if took_over.is_none() => {
                out.push(at(What::StandbyStarted {
                    profile_name: s.profile_name.clone(),
                }));
                self.standing_by = true;
            }
            (true, None) => {
                out.push(at(What::StandbyStopped));
                self.standing_by = false;
            }
            _ => {}
        }
        let peer = pair.is_some_and(|p| p.peer_took_over);
        if peer && !self.peer_took_over {
            out.push(at(What::PeerTookOver));
        }
        self.peer_took_over = peer;

        if status.session.is_none() {
            if let Some(mark) = self.session.take() {
                out.push(Event {
                    at_ms: now_ms,
                    output: None,
                    what: What::SessionStopped,
                    seconds: Some(mark.on_air_sec),
                });
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// ファイル

/// 出来事のファイルの名前（日本時間の日ごと）。
pub fn events_file_name(at_ms: u64) -> String {
    format!("events-{}.jsonl", jst_date(at_ms))
}

/// 出来事のファイルの名前から日付を取り出す。形が違えば `None`。
fn date_of_file(name: &str) -> Option<&str> {
    let date = name.strip_prefix("events-")?.strip_suffix(".jsonl")?;
    let b = date.as_bytes();
    let ok = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        });
    ok.then_some(date)
}

/// 出来事を、ファイルに足す 1 行（改行で終わる）にする。
pub fn encode_line(e: &Event) -> String {
    let mut s = serde_json::to_string(e).expect("an event always serializes");
    s.push('\n');
    s
}

/// ファイルから読んだ出来事。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub events: Vec<Event>,
    /// 読めなかった行の数（書いている途中で PC が止まったときなど）。数えて知らせ、黙って捨てない。
    pub unreadable: usize,
}

/// 出来事のファイルの中身を読む。
pub fn read_events(text: &str) -> Read {
    let mut r = Read::default();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Event>(line) {
            Ok(e) => r.events.push(e),
            Err(_) => r.unreadable += 1,
        }
    }
    r
}

/// 保存する日数を過ぎた出来事のファイルを選ぶ。今日を 1 日目として `keep_days` 日より前の日のもの。
/// 名前の形が違うファイルは選ばない（利用者が置いたものを消さない）。
pub fn expired<'a>(
    names: impl IntoIterator<Item = &'a str>,
    now_ms: u64,
    keep_days: u32,
) -> Vec<&'a str> {
    let keep = u64::from(keep_days.clamp(1, KEEP_DAYS_MAX));
    let cutoff = jst_date(now_ms.saturating_sub((keep - 1) * 86_400_000));
    names
        .into_iter()
        .filter(|n| date_of_file(n).is_some_and(|d| d < cutoff.as_str()))
        .collect()
}

/// 記録の設定（記録の置き場の `settings.json`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// 出来事のファイルを保存する日数。
    pub keep_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keep_days: KEEP_DAYS_DEFAULT,
        }
    }
}

/// 設定を読めなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsProblem {
    /// JSON として読めない、または知らない項目がある。
    Unreadable,
    /// 日数が 1〜[`KEEP_DAYS_MAX`] の外。
    OutOfRange,
}

/// 保存する日数として受け付けるか。
pub fn keep_days_ok(days: u32) -> bool {
    (1..=KEEP_DAYS_MAX).contains(&days)
}

/// 設定のファイルを読む。読めないときは理由を返す。呼び出し側は、そのときは何も消さない。
pub fn read_settings(text: &str) -> Result<Settings, SettingsProblem> {
    let s: Settings = serde_json::from_str(text).map_err(|_| SettingsProblem::Unreadable)?;
    if keep_days_ok(s.keep_days) {
        Ok(s)
    } else {
        Err(SettingsProblem::OutOfRange)
    }
}

/// 設定のファイルの中身。
pub fn write_settings(s: &Settings) -> String {
    let mut t = serde_json::to_string_pretty(s).expect("settings always serialize");
    t.push('\n');
    t
}

/// FFmpeg の出力のファイルの名前。0 がいま書いているもの、数が大きいほど古い。
pub fn ffmpeg_log_name(i: usize) -> String {
    if i == 0 {
        "ffmpeg.log".to_owned()
    } else {
        format!("ffmpeg.{i}.log")
    }
}

/// FFmpeg の出力の 1 行を、ファイルに書く形にする。`who` は配信先の `id` か `capture`。
/// 行全体を伏せ字に通すので、キー、URL の利用者名とパスワード、RTMP のアプリ名より後ろは残らない。
pub fn ffmpeg_log_line(at: SystemTime, who: &str, text: &str, keys: &[&StreamKey]) -> String {
    let line = format!("{} [{who}] {text}", jst(at));
    let mut s = redact(&line, keys).as_str().replace(['\r', '\n'], " ");
    s.push('\n');
    s
}

// ---------------------------------------------------------------------------
// 画面の記録（L7）

/// 最後の送出の出来事（最後の「送出を始めた」から後ろ）。なければ空。
pub fn last_session(events: &[Event]) -> &[Event] {
    match events
        .iter()
        .rposition(|e| matches!(e.what, What::SessionStarted { .. }))
    {
        Some(i) => &events[i..],
        None => &[],
    }
}

/// 画面の記録。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordView {
    /// 送出した現場の名前。記録がなければ `None`。
    pub profile_name: Option<String>,
    /// 送出を始めた時刻。
    pub started_ms: Option<u64>,
    /// 送出の最中か（最中なら、線の右端はいま）。
    pub live: bool,
    /// 時刻の目盛り。`x` は線の左端を 0、右端を 1 とした位置。
    pub ticks: Vec<Tick>,
    pub rows: Vec<Row>,
    /// 出来事。新しい順。
    pub items: Vec<Item>,
    /// 読めなかった行の数。
    pub unreadable: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tick {
    pub x: f64,
    pub label: String,
}

/// 配信先1つの線。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub label: String,
    /// この送出で一度も始めていない（名前を薄くし、点線を引く）。
    pub idle: bool,
    pub segments: Vec<Segment>,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Segment {
    pub from: f64,
    pub to: f64,
    pub kind: SegmentKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentKind {
    /// 送れていた（白い実線）。
    Sending,
    /// いま切れていて、つなぎ直している（境目の色の破線）。
    Retrying,
    /// 始めていない（灰色の点線）。
    Idle,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mark {
    pub x: f64,
    pub tone: Tone,
}

/// 出来事の印。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// 済んだこと（白いチェック）。
    Done,
    /// 見てほしいこと（境目の色の「!」）。
    Attention,
    /// いまつなぎ直している（境目の色の回る矢印）。
    Retrying,
    /// 止まった（赤）。
    Failed,
}

/// 一覧の1行。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// 日本時間の `9:41:07`。
    pub time: String,
    pub at_ms: u64,
    /// 配信先の名前。送出全体のことなら `None`。
    pub output: Option<String>,
    pub what: What,
    pub seconds: Option<u64>,
    pub tone: Tone,
}

/// 線の目盛りの間隔の候補（分）。
const TICK_STEPS_MIN: [u64; 12] = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440];
/// 目盛りの間の数の上限（目盛りは最大 6 本）。
const TICK_GAPS: u64 = 5;

/// 画面の記録を作る。`events` は読んだ順（古い順）、`unreadable` は読めなかった行の数。
/// `live_now` は送出の最中ならいまの時刻（線の右端）、そうでなければ `None`。
pub fn view(events: &[Event], unreadable: usize, live_now: Option<u64>) -> RecordView {
    let session = last_session(events);
    let Some(first) = session.first() else {
        return RecordView {
            profile_name: None,
            started_ms: None,
            live: false,
            ticks: Vec::new(),
            rows: Vec::new(),
            items: Vec::new(),
            unreadable,
        };
    };
    let What::SessionStarted {
        profile_name,
        outputs,
    } = &first.what
    else {
        unreachable!("last_session starts with SessionStarted");
    };
    let from = first.at_ms;
    let stopped_at = session
        .iter()
        .find(|e| e.what == What::SessionStopped)
        .map(|e| e.at_ms);
    let live = live_now.is_some() && stopped_at.is_none();
    let last_at = session.iter().map(|e| e.at_ms).max().unwrap_or(from);
    let to = match (live, live_now, stopped_at) {
        (true, Some(now), _) => now.max(last_at),
        (_, _, Some(stop)) => stop,
        _ => last_at,
    }
    .max(from + 60_000);
    let x = |ms: u64| (ms.clamp(from, to) - from) as f64 / (to - from) as f64;

    // 配信先の順は、始めたときの一覧の順。あとから出てきたものは後ろに足す
    let mut names: Vec<Named> = outputs.clone();
    for e in session {
        if let Some(o) = &e.output {
            if !names.iter().any(|n| n.id == o.id) {
                names.push(o.clone());
            }
        }
    }

    // 配信先ごとに、最後の出来事がいま切れていることを示すか
    let ongoing = |id: &str| -> Option<u64> {
        if !live {
            return None;
        }
        let last = session
            .iter()
            .rev()
            .find(|e| e.output.as_ref().is_some_and(|o| o.id == id))?;
        matches!(last.what, What::Dropped { .. } | What::NotConnected).then_some(last.at_ms)
    };

    let rows = names
        .iter()
        .map(|n| {
            let mut segments = Vec::new();
            let mut marks = Vec::new();
            let mut sending_from: Option<u64> = None;
            let mut touched = false;
            for e in session {
                let mine = e.output.as_ref().is_some_and(|o| o.id == n.id);
                if !mine && e.what != What::SessionStopped {
                    continue;
                }
                let mut close = |at: u64, segments: &mut Vec<Segment>| {
                    if let Some(f) = sending_from.take() {
                        segments.push(Segment {
                            from: x(f),
                            to: x(at),
                            kind: SegmentKind::Sending,
                        });
                    }
                };
                match &e.what {
                    What::SessionStopped => close(e.at_ms, &mut segments),
                    What::Started | What::Back { .. } => {
                        touched = true;
                        sending_from.get_or_insert(e.at_ms);
                    }
                    What::Dropped { .. } | What::NotConnected => {
                        touched = true;
                        close(e.at_ms, &mut segments);
                        marks.push(Mark {
                            x: x(e.at_ms),
                            tone: Tone::Attention,
                        });
                    }
                    What::Stopped => {
                        touched = true;
                        close(e.at_ms, &mut segments);
                    }
                    What::FailedAuth | What::FailedStart => {
                        touched = true;
                        close(e.at_ms, &mut segments);
                        marks.push(Mark {
                            x: x(e.at_ms),
                            tone: Tone::Failed,
                        });
                    }
                    _ => {}
                }
            }
            if let Some(f) = sending_from {
                segments.push(Segment {
                    from: x(f),
                    to: x(to),
                    kind: SegmentKind::Sending,
                });
            }
            if let Some(at) = ongoing(&n.id) {
                if let Some(m) = marks.last_mut() {
                    m.tone = Tone::Retrying;
                }
                segments.push(Segment {
                    from: x(at),
                    to: 1.0,
                    kind: SegmentKind::Retrying,
                });
            }
            if !touched {
                segments.push(Segment {
                    from: 0.0,
                    to: 1.0,
                    kind: SegmentKind::Idle,
                });
            }
            Row {
                label: n.label.clone(),
                idle: !touched,
                segments,
                marks,
            }
        })
        .collect();

    let capture_ongoing = live
        && session
            .iter()
            .rev()
            .find(|e| {
                matches!(
                    e.what,
                    What::CaptureRestarting | What::CaptureBack | What::CaptureFailed
                )
            })
            .is_some_and(|e| e.what == What::CaptureRestarting);
    let last_capture = session.iter().rposition(|e| {
        matches!(
            e.what,
            What::CaptureRestarting | What::CaptureBack | What::CaptureFailed
        )
    });

    let items = session
        .iter()
        .enumerate()
        .rev()
        .map(|(i, e)| {
            let tone = match &e.what {
                What::Dropped { .. } | What::NotConnected => {
                    let id = e.output.as_ref().map(|o| o.id.as_str()).unwrap_or_default();
                    if ongoing(id) == Some(e.at_ms) && is_last_of(session, i, id) {
                        Tone::Retrying
                    } else {
                        Tone::Attention
                    }
                }
                What::CaptureRestarting => {
                    if capture_ongoing && last_capture == Some(i) {
                        Tone::Retrying
                    } else {
                        Tone::Attention
                    }
                }
                What::SenderGap
                | What::EncoderSwitched { .. }
                | What::Congested
                | What::TookOver { .. }
                | What::PeerTookOver => Tone::Attention,
                What::FailedAuth
                | What::FailedStart
                | What::CaptureFailed
                | What::EncoderFailing { .. } => Tone::Failed,
                What::SessionStarted { .. }
                | What::SessionStopped
                | What::Started
                | What::Back { .. }
                | What::Stopped
                | What::CaptureBack
                | What::Uncongested
                | What::StandbyStarted { .. }
                | What::StandbyStopped
                | What::HandedBack => Tone::Done,
            };
            Item {
                time: jst_hms(e.at_ms),
                at_ms: e.at_ms,
                output: e.output.as_ref().map(|o| o.label.clone()),
                what: e.what.clone(),
                seconds: e.seconds,
                tone,
            }
        })
        .collect();

    RecordView {
        profile_name: Some(profile_name.clone()),
        started_ms: Some(from),
        live,
        ticks: ticks(from, to),
        rows,
        items,
        unreadable,
    }
}

/// `i` 番目の出来事が、その配信先の最後の出来事か。
fn is_last_of(session: &[Event], i: usize, id: &str) -> bool {
    !session[i + 1..]
        .iter()
        .any(|e| e.output.as_ref().is_some_and(|o| o.id == id))
}

/// 時刻の目盛り。日本時間のきりのよい時刻に置く。
fn ticks(from: u64, to: u64) -> Vec<Tick> {
    let span_min = (to - from).div_ceil(60_000);
    let step = TICK_STEPS_MIN
        .iter()
        .copied()
        .find(|s| span_min / s <= TICK_GAPS)
        .unwrap_or(1440);
    let step_ms = step * 60_000;
    // 日本時間で割り切れる時刻（日本時間は UTC より 9 時間進んでいる）
    let offset = 9 * 3_600_000;
    let first = (from + offset).div_ceil(step_ms) * step_ms - offset;
    let mut out = Vec::new();
    let mut t = first;
    while t <= to {
        out.push(Tick {
            x: (t - from) as f64 / (to - from) as f64,
            label: jst_hm(t),
        });
        t += step_ms;
    }
    out
}

// ---------------------------------------------------------------------------
// CSV

/// 書き出す表。見出しと文は画面の言葉（英語か日本語）で窓の中身から受け取る。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CsvTable {
    /// 時刻、配信先、何が起きたか、続いた秒数 の見出し。
    pub headers: [String; 4],
    /// 古い順。
    pub rows: Vec<CsvRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CsvRow {
    pub at_ms: u64,
    /// 配信先の名前。送出全体のことなら空。
    pub output: String,
    pub text: String,
    pub seconds: Option<u64>,
}

/// Excel でそのまま開ける CSV にする。
///
/// - 先頭に BOM を付けた UTF-8（Excel が日本語を文字化けさせない）
/// - 行の区切りは CRLF
/// - `,` `"` 改行を含む欄は `"` で囲み、`"` は 2 つ重ねる（RFC 4180）
/// - `=` `+` `-` `@` タブ CR で始まる欄の頭に `'` を付ける。Excel が式として動かさないようにする（配信先の名前は利用者が書く）
pub fn to_csv(table: &CsvTable) -> String {
    let mut s = String::from("\u{feff}");
    push_row(&mut s, table.headers.iter().map(String::as_str));
    for r in &table.rows {
        let time = jst_csv(r.at_ms);
        let secs = r.seconds.map(|v| v.to_string()).unwrap_or_default();
        push_row(
            &mut s,
            [time.as_str(), &r.output, &r.text, &secs].into_iter(),
        );
    }
    s
}

/// 書き出すファイルの既定の名前。日付は送出を始めた日。
pub fn csv_file_name(started_ms: u64) -> String {
    format!("livecarrier-record-{}.csv", jst_date(started_ms))
}

fn push_row<'a>(s: &mut String, fields: impl Iterator<Item = &'a str>) {
    for (i, f) in fields.enumerate() {
        if i > 0 {
            s.push(',');
        }
        let guarded;
        let f = if f.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            guarded = format!("'{f}");
            guarded.as_str()
        } else {
            f
        };
        if f.contains([',', '"', '\r', '\n']) {
            s.push('"');
            s.push_str(&f.replace('"', "\"\""));
            s.push('"');
        } else {
            s.push_str(f);
        }
    }
    s.push_str("\r\n");
}

/// CSV を読めなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvProblem {
    /// `"` で始めた欄が閉じていない。
    UnclosedQuote,
    /// 閉じた `"` のあとに、区切りでない文字がある。
    TextAfterQuote,
}

/// CSV を読む（RFC 4180。先頭の BOM は読み飛ばす）。書き出したものを確かめるために使う。
pub fn read_csv(text: &str) -> Result<Vec<Vec<String>>, CsvProblem> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut at_field_start = true;
    while let Some(c) = chars.next() {
        if at_field_start && c == '"' {
            at_field_start = false;
            loop {
                match chars.next() {
                    None => return Err(CsvProblem::UnclosedQuote),
                    Some('"') if chars.peek() == Some(&'"') => {
                        chars.next();
                        field.push('"');
                    }
                    Some('"') => break,
                    Some(o) => field.push(o),
                }
            }
            match chars.peek() {
                None | Some(',') | Some('\r') | Some('\n') => {}
                Some(_) => return Err(CsvProblem::TextAfterQuote),
            }
            continue;
        }
        at_field_start = false;
        match c {
            ',' => {
                row.push(std::mem::take(&mut field));
                at_field_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_field_start = true;
            }
            o => field.push(o),
        }
    }
    if !at_field_start || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_by_japan_day() {
        // 2026-12-04T15:30:00Z は日本時間で 12 月 5 日
        assert_eq!(
            events_file_name(1_796_398_200_000),
            "events-2026-12-05.jsonl"
        );
        assert_eq!(date_of_file("events-2026-12-05.jsonl"), Some("2026-12-05"));
        assert_eq!(date_of_file("events-2026-12-5.jsonl"), None);
        assert_eq!(date_of_file("notes.jsonl"), None);
        assert_eq!(date_of_file("events-2026-12-05.jsonl.bak"), None);
    }

    #[test]
    fn old_files_are_chosen_by_the_days_to_keep() {
        // いま：日本時間 2026-12-04 9:41
        let now = 1_796_344_860_000;
        let names = [
            "events-2026-12-04.jsonl",
            "events-2026-11-05.jsonl",
            "events-2026-11-04.jsonl",
            "events-2025-01-01.jsonl",
            "my-notes.txt",
            "settings.json",
        ];
        // 30 日：11 月 5 日から今日までを残す
        assert_eq!(
            expired(names, now, 30),
            ["events-2026-11-04.jsonl", "events-2025-01-01.jsonl"]
        );
        // 1 日：今日だけ
        assert_eq!(expired(names, now, 1).len(), 3);
        // 0 は 1 として扱う（今日のものは消さない）
        assert_eq!(expired(names, now, 0), expired(names, now, 1));
    }

    #[test]
    fn settings_out_of_range_or_unknown_are_refused() {
        assert_eq!(
            read_settings(r#"{"keep_days":90}"#),
            Ok(Settings { keep_days: 90 })
        );
        assert_eq!(
            read_settings(r#"{"keep_days":0}"#),
            Err(SettingsProblem::OutOfRange)
        );
        assert_eq!(
            read_settings(r#"{"keep_days":3651}"#),
            Err(SettingsProblem::OutOfRange)
        );
        assert_eq!(
            read_settings(r#"{"keep":30}"#),
            Err(SettingsProblem::Unreadable)
        );
        assert_eq!(read_settings("not json"), Err(SettingsProblem::Unreadable));
        let s = Settings { keep_days: 45 };
        assert_eq!(read_settings(&write_settings(&s)), Ok(s));
    }

    #[test]
    fn broken_lines_are_counted_not_hidden() {
        let e = Event {
            at_ms: 1,
            output: None,
            what: What::SessionStopped,
            seconds: Some(3),
        };
        let text = format!("{}{{\"at_ms\":2,\"wha", encode_line(&e));
        let r = read_events(&text);
        assert_eq!(r.events, [e]);
        assert_eq!(r.unreadable, 1);
    }

    #[test]
    fn ffmpeg_lines_are_redacted() {
        let key = StreamKey::new("abcd-efgh-ijkl-mnop".into()).unwrap();
        let line = ffmpeg_log_line(
            SystemTime::UNIX_EPOCH,
            "main",
            "[rtmp @ 0x1] Opening 'rtmp://live.example.invalid/app/abcd-efgh-ijkl-mnop' for writing\r",
            &[&key],
        );
        assert!(!line.contains("abcd-efgh-ijkl-mnop"), "{line}");
        assert!(line.starts_with("1970-01-01T09:00:00.000+09:00 [main] [rtmp @ 0x1] Opening"));
        assert!(line.ends_with('\n') && !line.trim_end().contains(['\r', '\n']));
    }

    #[test]
    fn csv_quotes_and_guards_formulas() {
        let t = CsvTable {
            headers: [
                "Time".into(),
                "Output".into(),
                "What happened".into(),
                "Seconds".into(),
            ],
            rows: vec![CsvRow {
                at_ms: 1_796_344_867_000,
                output: "=HYPERLINK(\"x\")".into(),
                text: "Back after 2 min 12 s, third try.\nok".into(),
                seconds: Some(132),
            }],
        };
        let csv = to_csv(&t);
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.ends_with("\r\n"));
        let rows = read_csv(&csv).unwrap();
        assert_eq!(rows[0], ["Time", "Output", "What happened", "Seconds"]);
        assert_eq!(
            rows[1],
            [
                "2026-12-04 09:41:07",
                "'=HYPERLINK(\"x\")",
                "Back after 2 min 12 s, third try.\nok",
                "132"
            ]
        );
    }

    #[test]
    fn broken_csv_is_refused() {
        assert_eq!(read_csv("\"abc"), Err(CsvProblem::UnclosedQuote));
        assert_eq!(read_csv("\"a\"b,c"), Err(CsvProblem::TextAfterQuote));
        assert_eq!(read_csv("a,,b\r\n").unwrap(), [["a", "", "b"]]);
    }

    #[test]
    fn ticks_are_round_japan_times() {
        // 日本時間 8:30:00 から 9:45:00
        let from = 1_796_340_600_000;
        let to = from + 75 * 60_000;
        let t = ticks(from, to);
        let labels: Vec<&str> = t.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["8:30", "8:45", "9:00", "9:15", "9:30", "9:45"]);
        assert_eq!(t[0].x, 0.0);
        assert_eq!(t[5].x, 1.0);
        // 1 分の送出でも目盛りは 6 本まで
        assert!(ticks(from + 7_000, from + 67_000).len() <= 6);
        // 2 日の送出
        assert!(ticks(from, from + 2 * 86_400_000).len() <= 6);
    }
}
