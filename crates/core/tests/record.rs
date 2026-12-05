//! 本番の記録（#13）。配信先の状態の移り変わり（`state`）を実際に動かし、
//! 送出役と同じ形の状態から記録を作って、送出→切断→復帰→停止の流れで期待どおりの出来事が出るかを確かめる。
//! 最後に CSV に書き出し、読み直して中身を確かめる。

use livecarrier_core::ipc::{Awake, CaptureView, DestinationView, Session, Status};
use livecarrier_core::log::{
    encode_line, read_csv, read_events, to_csv, view, CsvRow, CsvTable, Event, Named, SegmentKind,
    Tone, Tracker, What,
};
use livecarrier_core::progress::{Block, Exit, Mark};
use livecarrier_core::state::{Action, Destination};
use std::time::Duration;

/// 日本時間 2026-12-04 8:30:00 を 0 秒とする。
const BASE_MS: u64 = 1_796_340_600_000;

fn sec(v: u64) -> Duration {
    Duration::from_secs(v)
}

fn wall(t: Duration) -> u64 {
    BASE_MS + t.as_millis() as u64
}

fn size(v: u64) -> Block {
    Block {
        total_size: Some(v),
        mark: Mark::Continue,
        ..Block::default()
    }
}

/// 送出役の代わり。2 つの配信先を持ち、送出役と同じ形の状態を作る。
struct Sim {
    dests: Vec<(&'static str, &'static str, Destination, u64)>,
    live: bool,
    began: Duration,
}

impl Sim {
    fn new() -> Self {
        Self {
            dests: vec![
                ("main", "Example Live", Destination::new(), 0),
                ("tube", "Sample Tube", Destination::new(), 0),
            ],
            live: false,
            began: Duration::ZERO,
        }
    }

    fn start_all(&mut self, now: Duration) {
        self.live = true;
        self.began = now;
        for d in &mut self.dests {
            assert_eq!(d.2.start(now), Some(Action::Spawn));
        }
    }

    /// `i` 番目の配信先の FFmpeg が送った量を増やす。
    fn sends(&mut self, i: usize, now: Duration) {
        let d = &mut self.dests[i];
        d.3 += 1000;
        d.2.progress(&size(d.3), now);
    }

    fn tick(&mut self, now: Duration) -> Vec<Option<Action>> {
        self.dests.iter_mut().map(|d| d.2.tick(now)).collect()
    }

    fn stop_all(&mut self, now: Duration) {
        self.live = false;
        for d in &mut self.dests {
            d.2.stop(now);
            d.2.exited(Exit::Other, now);
        }
    }

    fn status(&self, now: Duration) -> Status {
        Status {
            session: self.live.then(|| Session {
                profile_name: "サンプル会場A 定例配信".into(),
                profile: String::new(),
                encoder: "libx264".into(),
                fallback: None,
                devices: None,
                outputs: vec!["main".into(), "tube".into()],
            }),
            on_air_sec: self.live.then(|| now.saturating_sub(self.began).as_secs()),
            capture: if self.live {
                CaptureView::Running
            } else {
                CaptureView::Stopped
            },
            destinations: self
                .dests
                .iter()
                .map(|(id, label, d, _)| DestinationView {
                    id: (*id).into(),
                    label: (*label).into(),
                    state: d.state().into(),
                    kbps: None,
                    rate_history: Vec::new(),
                    dropped_at_ms: d.dropped_at().map(wall),
                    next_try_sec: None,
                    tries: d.tries(),
                    congested_since_ms: None,
                })
                .collect(),
            awake: Awake::Held,
            compressing: livecarrier_core::fallback::Compressing::AsStarted,
            out: Default::default(),
            pair: None,
        }
    }
}

fn named(id: &str, label: &str) -> Option<Named> {
    Some(Named {
        id: id.into(),
        label: label.into(),
    })
}

/// 送出→切断→復帰→停止。
fn run_the_show() -> Vec<Event> {
    let mut sim = Sim::new();
    let mut tracker = Tracker::new();
    let mut events = Vec::new();
    let mut observe =
        |sim: &Sim, t: Duration| events.extend(tracker.observe(&sim.status(t), wall(t)));

    observe(&sim, sec(0));
    sim.start_all(sec(0));
    observe(&sim, sec(0));
    // 1 秒後に両方とも送れ始める
    sim.sends(0, sec(1));
    sim.sends(1, sec(1));
    observe(&sim, sec(1));
    // 60 秒まで送り続ける
    for s in 2..=60 {
        sim.sends(0, sec(s));
        sim.sends(1, sec(s));
        sim.tick(sec(s));
        observe(&sim, sec(s));
    }
    // 61 秒：Sample Tube の FFmpeg が終わる（回線が切れた）。1 秒後に起動し直す
    sim.dests[1].2.exited(Exit::Other, sec(61));
    sim.sends(0, sec(61));
    observe(&sim, sec(61));
    assert_eq!(sim.tick(sec(62))[1], Some(Action::Spawn));
    sim.sends(0, sec(62));
    observe(&sim, sec(62));
    // 1 回目の起動はまた切れる。2 秒後に起動し直す
    sim.dests[1].2.exited(Exit::Other, sec(63));
    sim.sends(0, sec(63));
    observe(&sim, sec(63));
    sim.sends(0, sec(64));
    sim.tick(sec(64));
    observe(&sim, sec(64));
    sim.sends(0, sec(65));
    assert_eq!(sim.tick(sec(65))[1], Some(Action::Spawn));
    observe(&sim, sec(65));
    // 2 回目の起動で戻る（切れてから 5 秒）
    sim.sends(1, sec(66));
    sim.sends(0, sec(66));
    observe(&sim, sec(66));
    for s in 67..=120 {
        sim.sends(0, sec(s));
        sim.sends(1, sec(s));
        sim.tick(sec(s));
        observe(&sim, sec(s));
    }
    // 121 秒：利用者が止める
    sim.stop_all(sec(121));
    observe(&sim, sec(121));
    observe(&sim, sec(122));
    events
}

#[test]
fn send_drop_back_stop_gives_the_expected_record() {
    let events = run_the_show();
    let main = || named("main", "Example Live");
    let tube = || named("tube", "Sample Tube");
    let expected = vec![
        Event {
            at_ms: wall(sec(0)),
            output: None,
            what: What::SessionStarted {
                profile_name: "サンプル会場A 定例配信".into(),
                outputs: vec![
                    Named {
                        id: "main".into(),
                        label: "Example Live".into(),
                    },
                    Named {
                        id: "tube".into(),
                        label: "Sample Tube".into(),
                    },
                ],
            },
            seconds: None,
        },
        Event {
            at_ms: wall(sec(1)),
            output: main(),
            what: What::Started,
            seconds: None,
        },
        Event {
            at_ms: wall(sec(1)),
            output: tube(),
            what: What::Started,
            seconds: None,
        },
        Event {
            at_ms: wall(sec(61)),
            output: tube(),
            what: What::Dropped {
                others_sending: true,
            },
            seconds: None,
        },
        Event {
            at_ms: wall(sec(66)),
            output: tube(),
            what: What::Back { tries: 2 },
            seconds: Some(5),
        },
        Event {
            at_ms: wall(sec(121)),
            output: main(),
            what: What::Stopped,
            seconds: Some(121),
        },
        Event {
            at_ms: wall(sec(121)),
            output: tube(),
            what: What::Stopped,
            seconds: Some(121),
        },
        Event {
            at_ms: wall(sec(121)),
            output: None,
            what: What::SessionStopped,
            seconds: Some(120),
        },
    ];
    assert_eq!(events, expected);

    // ファイルに書いて読み直しても同じ
    let text: String = events.iter().map(encode_line).collect();
    let read = read_events(&text);
    assert_eq!(read.events, expected);
    assert_eq!(read.unreadable, 0);
}

#[test]
fn the_screen_shows_the_gap_and_the_events_newest_first() {
    let events = run_the_show();
    let v = view(&events, 0, None);
    assert_eq!(v.profile_name.as_deref(), Some("サンプル会場A 定例配信"));
    assert!(!v.live);
    assert_eq!(v.rows.len(), 2);
    // Example Live は途切れずに送れた
    assert_eq!(v.rows[0].segments.len(), 1);
    assert!(v.rows[0].marks.is_empty());
    // Sample Tube は 61 秒で切れ、66 秒で戻った
    let tube = &v.rows[1];
    assert_eq!(tube.segments.len(), 2);
    assert!(tube.segments.iter().all(|s| s.kind == SegmentKind::Sending));
    assert!(tube.segments[0].to < tube.segments[1].from);
    assert_eq!(tube.marks.len(), 1);
    assert_eq!(tube.marks[0].tone, Tone::Attention);
    // 一覧は新しい順
    assert_eq!(v.items[0].what, What::SessionStopped);
    assert_eq!(v.items.last().unwrap().time, "8:30:00");
}

#[test]
fn an_outage_that_is_still_going_is_drawn_as_retrying() {
    let events = run_the_show();
    // 切れた直後までの記録で、送出の最中として見る
    let until = events
        .iter()
        .position(|e| matches!(e.what, What::Dropped { .. }))
        .unwrap();
    let v = view(&events[..=until], 0, Some(wall(sec(64))));
    assert!(v.live);
    let tube = &v.rows[1];
    assert_eq!(tube.marks[0].tone, Tone::Retrying);
    assert_eq!(tube.segments.last().unwrap().kind, SegmentKind::Retrying);
    assert_eq!(v.items[0].tone, Tone::Retrying);
}

#[test]
fn the_exported_csv_reads_back() {
    let events = run_the_show();
    let text = |e: &Event| match &e.what {
        What::SessionStarted { .. } => "Sending began.".to_owned(),
        What::Started => "Started.".to_owned(),
        What::Dropped { .. } => "Connection dropped. Other outputs kept sending.".to_owned(),
        What::Back { tries } => format!("Back after {} s, \"try {tries}\".", e.seconds.unwrap()),
        What::Stopped => "Stopped.".to_owned(),
        What::SessionStopped => "Sending stopped.".to_owned(),
        other => panic!("not in this show: {other:?}"),
    };
    let table = CsvTable {
        headers: [
            "時刻".into(),
            "配信先".into(),
            "何が起きたか".into(),
            "続いた秒数".into(),
        ],
        rows: events
            .iter()
            .map(|e| CsvRow {
                at_ms: e.at_ms,
                output: e
                    .output
                    .as_ref()
                    .map(|o| o.label.clone())
                    .unwrap_or_default(),
                text: text(e),
                seconds: e.seconds,
            })
            .collect(),
    };
    let csv = to_csv(&table);
    assert!(
        csv.starts_with('\u{feff}'),
        "Excel が UTF-8 と分かるように BOM を付ける"
    );
    assert!(!csv.replace("\r\n", "").contains('\n'), "行の区切りは CRLF");
    let rows = read_csv(&csv).unwrap();
    assert_eq!(rows.len(), events.len() + 1);
    assert_eq!(rows[0], ["時刻", "配信先", "何が起きたか", "続いた秒数"]);
    assert_eq!(rows[1], ["2026-12-04 08:30:00", "", "Sending began.", ""]);
    assert_eq!(
        rows[5],
        [
            "2026-12-04 08:31:06",
            "Sample Tube",
            "Back after 5 s, \"try 2\".",
            "5"
        ]
    );
    assert_eq!(
        rows[8],
        ["2026-12-04 08:32:01", "", "Sending stopped.", "120"]
    );
}

/// 状態を手で作って、ほかの出来事を確かめる。
fn status_with(
    state: livecarrier_core::ipc::StateView,
    capture: CaptureView,
    live: bool,
) -> Status {
    let mut sim = Sim::new();
    sim.live = live;
    let mut s = sim.status(sec(0));
    s.destinations.truncate(1);
    s.destinations[0].state = state;
    s.capture = capture;
    s
}

#[test]
fn first_failure_key_refusal_and_capture_are_recorded() {
    use livecarrier_core::ipc::StateView as S;
    let mut t = Tracker::new();
    let mut whats = Vec::new();
    let steps = [
        (S::Connecting, CaptureView::Running, 0),
        (S::Reconnecting, CaptureView::Running, 1),
        (S::Connecting, CaptureView::Running, 2),
        (S::Reconnecting, CaptureView::Running, 3),
        (S::Connecting, CaptureView::Restarting, 4),
        (S::FailedAuth, CaptureView::Running, 9),
    ];
    for (state, capture, at) in steps {
        whats.extend(
            t.observe(&status_with(state, capture, true), wall(sec(at)))
                .into_iter()
                .map(|e| (e.what, e.seconds)),
        );
    }
    assert!(matches!(whats[0].0, What::SessionStarted { .. }));
    assert_eq!(
        whats[1..],
        [
            // 一度も送れないうちの失敗は 1 回だけ記録する
            (What::NotConnected, None),
            (What::CaptureRestarting, None),
            (What::FailedAuth, None),
            (What::CaptureBack, Some(5)),
        ]
    );
}

#[test]
fn switching_to_the_fallback_and_failing_without_one_are_recorded_once() {
    // #44：予備の方式に切り替えた・切り替えられなかったことを、変わったときに1回だけ記録する
    use livecarrier_core::args::VideoEncoder;
    use livecarrier_core::fallback::Compressing;
    use livecarrier_core::ipc::StateView as S;
    let mut t = Tracker::new();
    let mut whats = Vec::new();
    let switched = Compressing::Switched {
        from: VideoEncoder::Nvenc,
        to: VideoEncoder::MediaFoundation,
        at_ms: wall(sec(5)),
    };
    let failing = Compressing::FailingNoFallback {
        encoder: VideoEncoder::MediaFoundation,
    };
    let steps = [
        (Compressing::AsStarted, 0),
        (switched, 5),
        (switched, 6),
        (failing, 20),
        (failing, 21),
        (switched, 60),
    ];
    for (compressing, at) in steps {
        let mut s = status_with(S::Sending, CaptureView::Running, true);
        s.compressing = compressing;
        whats.extend(
            t.observe(&s, wall(sec(at)))
                .into_iter()
                .map(|e| (e.what, e.at_ms)),
        );
    }
    assert!(matches!(whats[0].0, What::SessionStarted { .. }));
    let switched = What::EncoderSwitched {
        from: VideoEncoder::Nvenc,
        to: VideoEncoder::MediaFoundation,
    };
    assert_eq!(
        whats[2..],
        [
            (switched.clone(), wall(sec(5))),
            (
                What::EncoderFailing {
                    encoder: VideoEncoder::MediaFoundation
                },
                wall(sec(20))
            ),
            // 30 秒動けて警報が消えたら、切り替えたあとの様子に戻る（もう一度書くのは記録を読む人のため）
            (switched, wall(sec(60))),
        ]
    );
    // 記録の1行に書いて読み戻せる
    let line = livecarrier_core::log::encode_line(&Event {
        at_ms: wall(sec(5)),
        output: None,
        what: whats[2].0.clone(),
        seconds: None,
    });
    assert!(line.contains("\"h264_nvenc\"") && line.contains("\"h264_mf\""));
    assert_eq!(read_events(&line).events.len(), 1);
}

#[test]
fn congestion_of_one_destination_is_recorded_with_its_length() {
    // #45：詰まり始めた時刻と、消えたときに詰まっていた長さを書く。切れたら詰まりの終わりは書かない
    use livecarrier_core::ipc::StateView as S;
    let mut t = Tracker::new();
    let mut whats = Vec::new();
    let steps = [
        (S::Sending, None, 0),
        (S::Sending, Some(sec(10)), 12),
        (S::Sending, Some(sec(10)), 20),
        (S::Sending, None, 50),
        (S::Sending, Some(sec(60)), 61),
        (S::Reconnecting, None, 70),
        (S::Sending, None, 80),
    ];
    for (state, since, at) in steps {
        let mut s = status_with(state, CaptureView::Running, true);
        s.destinations[0].congested_since_ms = since.map(wall);
        whats.extend(
            t.observe(&s, wall(sec(at)))
                .into_iter()
                .map(|e| (e.what, e.at_ms, e.seconds)),
        );
    }
    let ours: Vec<_> = whats
        .iter()
        .filter(|(w, _, _)| matches!(w, What::Congested | What::Uncongested))
        .cloned()
        .collect();
    assert_eq!(
        ours,
        [
            (What::Congested, wall(sec(10)), None),
            (What::Uncongested, wall(sec(50)), Some(40)),
            (What::Congested, wall(sec(60)), None),
        ]
    );
    assert!(whats
        .iter()
        .any(|(w, at, _)| matches!(w, What::Dropped { .. }) && *at == wall(sec(70))));
}

#[test]
fn standing_by_taking_over_and_handing_back_are_recorded_once() {
    // #18：待機を始めた、引き継いだ、メインへ戻した、待機をやめた、を変わったときに1回だけ記録する
    use livecarrier_core::ipc::PairStatus;
    use livecarrier_core::pair::{ReturnSeen, TakeOver, View, Why};
    use livecarrier_core::profile::Role;
    let plan = Session {
        profile_name: "サンプル会場A 定例配信".into(),
        profile: String::new(),
        encoder: "libx264".into(),
        fallback: None,
        devices: None,
        outputs: vec!["main".into()],
    };
    let waiting = |view: View| {
        let mut s = Sim::new().status(sec(0));
        s.session = None;
        s.on_air_sec = None;
        s.destinations.clear();
        s.capture = CaptureView::Stopped;
        s.pair = Some(PairStatus {
            role: Role::BackupStandby,
            standby: Some(plan.clone()),
            view,
            peer_took_over: false,
            return_seen: ReturnSeen::NotSet,
            peer_silent_sec: Some(0),
        });
        s
    };
    let took = TakeOver {
        why: Why::Lost,
        at_ms: 0,
        return_seen: ReturnSeen::NotSet,
    };
    let mut sending = waiting(View::TookOver(took));
    {
        let mut sim = Sim::new();
        sim.live = true;
        let live = sim.status(sec(0));
        sending.session = live.session;
        sending.on_air_sec = live.on_air_sec;
        sending.capture = live.capture;
    }
    let seen = View::Seen {
        sending: true,
        failing_sec: None,
    };
    let mut stopped = waiting(seen);
    stopped.pair = None;
    let mut t = Tracker::new();
    let mut whats = Vec::new();
    for (i, s) in [
        waiting(View::Unseen { rejected: None }),
        waiting(seen),
        sending.clone(),
        sending,
        waiting(seen),
        waiting(seen),
        stopped,
    ]
    .iter()
    .enumerate()
    {
        whats.extend(
            t.observe(s, wall(sec(i as u64)))
                .into_iter()
                .map(|e| e.what),
        );
    }
    let pair_only: Vec<What> = whats
        .into_iter()
        .filter(|w| {
            !matches!(
                w,
                What::SessionStarted { .. } | What::Stopped | What::Back { .. }
            )
        })
        .collect();
    assert_eq!(
        pair_only,
        [
            What::StandbyStarted {
                profile_name: "サンプル会場A 定例配信".into()
            },
            What::TookOver {
                why: Why::Lost,
                return_seen: ReturnSeen::NotSet
            },
            // メインへ戻したことは、送出を止めた出来事の前に書く
            What::HandedBack,
            What::SessionStopped,
            What::StandbyStopped,
        ]
    );
}

#[test]
fn the_main_records_that_the_backup_took_over_once() {
    use livecarrier_core::ipc::PairStatus;
    use livecarrier_core::pair::{ReturnSeen, View};
    use livecarrier_core::profile::Role;
    let mut sim = Sim::new();
    sim.live = true;
    let with = |peer: bool| {
        let mut s = sim.status(sec(0));
        s.pair = Some(PairStatus {
            role: Role::Main,
            standby: None,
            view: View::Seen {
                sending: true,
                failing_sec: None,
            },
            peer_took_over: peer,
            return_seen: ReturnSeen::Receiving,
            peer_silent_sec: Some(0),
        });
        s
    };
    let mut t = Tracker::new();
    let mut n = 0;
    for (i, peer) in [false, true, true, false, true].into_iter().enumerate() {
        n += t
            .observe(&with(peer), wall(sec(i as u64)))
            .iter()
            .filter(|e| e.what == What::PeerTookOver)
            .count();
    }
    // 知らせてきた 2 回（いったん取り下げたあと、また知らせてきた）
    assert_eq!(n, 2);
}
