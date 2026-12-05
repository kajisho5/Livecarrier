//! 送出のまとめ（#8）と、窓と送出役のやりとり（#43）。

use livecarrier_core::args::{Os, VideoEncoder};
use livecarrier_core::ipc::{
    decode, encode, Awake, CaptureView, DestinationView, KeyProblem, Moved, PairStatus, Refusal,
    Request, Response, Session, StateView, Status, MAX_LINE, PROTOCOL,
};
use livecarrier_core::link::{Link, LinkAction};
use livecarrier_core::plan::{plan, PlanProblem};
use livecarrier_core::profile::{self, Output, Profile};
use livecarrier_core::redact::StreamKey;
use livecarrier_core::state::{Action, Capture, CaptureState};
use std::time::Duration;

const SAMPLE: &str = r#"{
  "format": 1,
  "name": "サンプル会場A 定例配信",
  "role": "main",
  "input": { "kind": "test" },
  "video": { "width": 1280, "height": 720, "fps": "30", "bitrate_kbps": 3000, "keyframe_sec": 2 },
  "audio": { "bitrate_kbps": 128, "sample_rate": 48000, "channels": 2 },
  "outputs": [
    { "id": "main", "slot": "main", "label": "Example Live メイン", "protocol": "srt", "url": "srt://ingest.example.invalid:9000", "key_ref": "main", "enabled": true, "return_url": null },
    { "id": "off", "slot": "extra", "label": "使わない", "protocol": "rtmp", "url": "rtmp://off.example.invalid/live", "key_ref": "off", "enabled": false, "return_url": null },
    { "id": "backup", "slot": "backup", "label": "Example Live バックアップ", "protocol": "rtmps", "url": "rtmps://backup.example.invalid/live", "key_ref": "backup", "enabled": true, "return_url": null }
  ],
  "monitor": { "silence_sec": 10, "freeze_sec": 10, "black_sec": 10, "audio_target_lufs": -24, "alarm_sound": true }
}"#;

fn sample() -> Profile {
    profile::read(SAMPLE).unwrap()
}

fn key_of(o: &Output) -> Option<StreamKey> {
    StreamKey::new(format!("key-for-{}", o.key_ref))
}

fn sec(v: u64) -> Duration {
    Duration::from_secs(v)
}

#[test]
fn plan_uses_enabled_outputs_in_order() {
    let p = plan(
        &sample(),
        Os::Windows,
        VideoEncoder::MediaFoundation,
        None,
        &[40000, 40001],
        key_of,
    )
    .unwrap();
    let ids: Vec<&str> = p.forwards.iter().map(|f| f.output_id.as_str()).collect();
    assert_eq!(ids, ["main", "backup"]);
    assert!(p.forwards[0]
        .line
        .args_for_spawn()
        .iter()
        .any(|a| a == "udp://127.0.0.1:40000?overrun_nonfatal=1"));
    assert!(p.forwards[1]
        .line
        .args_for_spawn()
        .iter()
        .any(|a| a == "udp://127.0.0.1:40001?overrun_nonfatal=1"));
    let tee = p.capture.args_for_spawn().last().unwrap();
    assert!(tee.contains(":40000?") && tee.contains(":40001?"), "{tee}");
    assert!(!p.capture.redacted().as_str().contains("key-for"));
}

#[test]
fn plan_refuses_missing_key_and_port_mismatch() {
    let s = sample();
    assert_eq!(
        plan(
            &s,
            Os::Windows,
            VideoEncoder::MediaFoundation,
            None,
            &[40000],
            key_of
        ),
        Err(PlanProblem::PortCount)
    );
    let only_main = |o: &Output| (o.id == "main").then(|| key_of(o)).flatten();
    assert_eq!(
        plan(
            &s,
            Os::Windows,
            VideoEncoder::MediaFoundation,
            None,
            &[40000, 40001],
            only_main
        ),
        Err(PlanProblem::KeyMissing {
            output_id: "backup".into()
        })
    );
    let mut none = s.clone();
    none.outputs.iter_mut().for_each(|o| o.enabled = false);
    assert_eq!(
        plan(
            &none,
            Os::MacOs,
            VideoEncoder::VideoToolbox,
            None,
            &[],
            key_of
        ),
        Err(PlanProblem::NoOutputs)
    );
}

#[test]
fn plan_never_puts_keys_in_redacted_lines() {
    let p = plan(
        &sample(),
        Os::MacOs,
        VideoEncoder::VideoToolbox,
        None,
        &[40000, 40001],
        key_of,
    )
    .unwrap();
    for f in &p.forwards {
        let shown = f.line.redacted();
        assert!(!shown.as_str().contains("key-for"), "{shown}");
        assert!(f
            .line
            .args_for_spawn()
            .iter()
            .any(|a| a.contains("key-for")));
    }
}

#[test]
fn encoder_names_round_trip() {
    for e in VideoEncoder::ALL {
        assert_eq!(VideoEncoder::from_id(e.id()), Some(e));
    }
    assert_eq!(VideoEncoder::from_id("libx264"), None);
}

#[test]
fn capture_restarts_with_backoff_and_resets_after_thirty_seconds() {
    let mut c = Capture::new();
    assert_eq!(c.start(sec(0)), Some(Action::Spawn));
    assert_eq!(c.state(), CaptureState::Running);
    let mut t = sec(0);
    let mut waits = Vec::new();
    for _ in 0..6 {
        t += sec(1);
        assert_eq!(c.exited(t), None);
        assert_eq!(c.state(), CaptureState::Restarting);
        let at = c.respawn_at().unwrap();
        assert_eq!(c.tick(at - Duration::from_millis(1)), None);
        assert_eq!(c.tick(at), Some(Action::Spawn));
        waits.push((at - t).as_secs());
        t = at;
    }
    assert_eq!(waits, [1, 2, 4, 8, 15, 15]);
    // 30 秒動けてから止まったら 1 秒に戻る
    t += sec(30);
    c.exited(t);
    assert_eq!(c.respawn_at(), Some(t + sec(1)));
}

#[test]
fn switching_to_the_fallback_restarts_the_capture_at_once() {
    // #44：予備の方式に切り替えたら、前の方式の失敗の分を待たずに起動し、待ち時間を 1 秒に戻す
    let mut c = Capture::new();
    c.start(sec(0));
    let mut t = sec(0);
    for _ in 0..3 {
        t += sec(1);
        c.exited(t);
        t = c.respawn_at().unwrap();
        c.tick(t);
    }
    t += sec(1);
    c.exited(t);
    assert_eq!(c.respawn_at(), Some(t + sec(8)));
    c.switched(t);
    assert_eq!(c.tick(t), Some(Action::Spawn));
    assert_eq!(c.started_at(), t);
    t += sec(1);
    c.exited(t);
    assert_eq!(c.respawn_at(), Some(t + sec(1)));
    // 動いているあいだ・止めたあとは何もしない
    c.tick(t + sec(1));
    c.switched(t + sec(1));
    assert_eq!(c.tick(t + sec(1)), None);
    c.stop(t + sec(2));
    c.exited(t + sec(2));
    c.switched(t + sec(2));
    assert_eq!(c.tick(t + sec(60)), None);
}

#[test]
fn capture_stop_is_final() {
    let mut c = Capture::new();
    c.start(sec(0));
    assert_eq!(c.stop(sec(1)), Some(Action::Kill));
    assert_eq!(c.exited(sec(2)), None);
    assert_eq!(c.state(), CaptureState::Stopped);
    assert_eq!(c.tick(sec(60)), None);
    let mut f = Capture::new();
    f.start(sec(0));
    f.spawn_failed(sec(0));
    assert_eq!(f.state(), CaptureState::Failed);
    assert_eq!(f.tick(sec(60)), None);
}

#[test]
fn requests_and_responses_round_trip() {
    let requests = [
        Request::Hello {
            protocol: PROTOCOL,
            version: "0.0.1".into(),
        },
        Request::Start {
            profile: SAMPLE.into(),
            encoder: "h264_mf".into(),
            fallback: None,
            devices: None,
            outputs: vec!["main".into(), "backup".into()],
        },
        Request::StartOutput {
            output_id: "backup".into(),
        },
        Request::StopOutput {
            output_id: "backup".into(),
        },
        Request::Stop {},
        Request::Status {},
        Request::Quit {},
        Request::SaveKey {
            profile_name: "サンプル会場A 定例配信".into(),
            key_ref: "main".into(),
            key: StreamKey::new("example-key-0001".into()).unwrap(),
        },
        Request::DeleteKey {
            profile_name: "サンプル会場A 定例配信".into(),
            key_ref: "main".into(),
        },
        Request::KeyState {
            profile_name: "サンプル会場A 定例配信".into(),
            key_ref: "main".into(),
        },
        Request::MoveKey {
            from_profile: "サンプル会場A 定例配信".into(),
            to_profile: "サンプル会場A 夜の部".into(),
            key_ref: "main".into(),
        },
    ];
    for r in requests {
        let line = encode(&r);
        assert!(
            line.ends_with('\n') && line.matches('\n').count() == 1,
            "{line}"
        );
        assert!(line.len() < MAX_LINE);
        assert_eq!(decode::<Request>(&line), Some(r));
    }
    let status = Response::Status {
        status: Box::new(Status {
            session: Some(Session {
                profile_name: "サンプル会場A".into(),
                profile: SAMPLE.into(),
                encoder: "h264_videotoolbox".into(),
                fallback: Some(VideoEncoder::VideoToolboxSoftware),
                devices: None,
                outputs: vec!["main".into()],
            }),
            on_air_sec: Some(4368),
            capture: CaptureView::Running,
            destinations: vec![
                DestinationView {
                    id: "main".into(),
                    label: "Example Live メイン".into(),
                    state: StateView::Sending,
                    kbps: Some(6012),
                    rate_history: vec![6010, 6012],
                    dropped_at_ms: None,
                    next_try_sec: None,
                    tries: 0,
                    congested_since_ms: None,
                },
                DestinationView {
                    id: "backup".into(),
                    label: "Example Live バックアップ".into(),
                    state: StateView::Reconnecting,
                    kbps: Some(0),
                    rate_history: vec![6008, 0],
                    dropped_at_ms: Some(1_796_400_060_000),
                    next_try_sec: Some(4),
                    tries: 0,
                    congested_since_ms: None,
                },
            ],
            awake: Awake::Held,
            compressing: livecarrier_core::fallback::Compressing::AsStarted,
            out: Default::default(),
            pair: None,
        }),
    };
    assert_eq!(decode::<Response>(&encode(&status)), Some(status));
    let refused = Response::Refused {
        reason: Refusal::KeyMissing {
            output_id: "backup".into(),
        },
    };
    assert_eq!(decode::<Response>(&encode(&refused)), Some(refused));
    for r in [
        Response::KeySaved {},
        Response::KeyDeleted { existed: true },
        Response::KeyState { present: false },
        Response::KeyMoved {
            result: Moved::AlreadyThere,
        },
        Response::KeyFailed {
            problem: KeyProblem::NoAccess,
        },
        Response::Refused {
            reason: Refusal::KeyUnavailable {
                output_id: "main".into(),
                problem: KeyProblem::Unreadable,
            },
        },
    ] {
        assert_eq!(decode::<Response>(&encode(&r)), Some(r));
    }
}

#[test]
fn a_key_that_could_change_the_ffmpeg_line_is_not_read() {
    // JSON の中の書き方（\n、\u0000）で、改行や制御文字を送ってくる
    for key in ["", "abc def", r"abc\ndef", r"abc\u0000", r"abc\t"] {
        let line = format!(
            r#"{{"type":"save_key","profile_name":"サンプル会場A","key_ref":"main","key":"{key}"}}"#
        );
        assert_eq!(decode::<Request>(&line), None, "{line}");
    }
}

#[test]
fn the_debug_form_of_a_save_request_hides_the_key() {
    let r = Request::SaveKey {
        profile_name: "サンプル会場A".into(),
        key_ref: "main".into(),
        key: StreamKey::new("example-key-0001".into()).unwrap(),
    };
    let shown = format!("{r:?}");
    assert!(!shown.contains("example-key-0001"), "{shown}");
}

#[test]
fn unknown_or_broken_requests_are_not_read() {
    for line in [
        "",
        "{",
        r#"{"type":"format_disk"}"#,
        r#"{"type":"stop","now":true}"#,
        r#"{"type":"start","profile":"{}"}"#,
    ] {
        assert_eq!(decode::<Request>(line), None, "{line}");
    }
}

fn status(sending: bool, session: Option<&Session>) -> Status {
    Status {
        session: session.cloned(),
        on_air_sec: session.map(|_| 10),
        capture: CaptureView::Running,
        destinations: vec![DestinationView {
            id: "main".into(),
            label: "Example Live メイン".into(),
            state: if sending {
                StateView::Sending
            } else {
                StateView::Connecting
            },
            kbps: sending.then_some(6000),
            rate_history: Vec::new(),
            dropped_at_ms: None,
            next_try_sec: None,
            tries: 0,
            congested_since_ms: None,
        }],
        awake: Awake::Off,
        compressing: livecarrier_core::fallback::Compressing::AsStarted,
        out: Default::default(),
        pair: None,
    }
}

fn session() -> Session {
    Session {
        profile_name: "サンプル会場A".into(),
        profile: SAMPLE.into(),
        encoder: "h264_mf".into(),
        fallback: None,
        devices: None,
        outputs: vec!["main".into()],
    }
}

#[test]
fn sender_crash_is_resent_and_the_gap_is_measured() {
    let s = session();
    let mut link = Link::new();
    link.user_started(s.clone());
    assert_eq!(link.status(&status(false, Some(&s)), sec(1)), []);
    assert_eq!(link.status(&status(true, Some(&s)), sec(2)), []);
    // 送出役が落ちた
    link.lost(sec(10));
    // 立ち上げ直した送出役は何も送っていない → 送り直す
    assert_eq!(
        link.status(&status(false, None), sec(11)),
        [LinkAction::Resend(s.clone())]
    );
    assert_eq!(link.status(&status(false, Some(&s)), sec(12)), []);
    // 送れたら、途切れた秒数を残す
    assert_eq!(
        link.status(&status(true, Some(&s)), sec(14)),
        [LinkAction::RecordGap {
            lost_at: sec(10),
            seconds: 4.0
        }]
    );
    assert_eq!(link.status(&status(true, Some(&s)), sec(15)), []);
}

#[test]
fn reopened_window_learns_the_session_from_the_sender() {
    let s = session();
    let mut link = Link::new();
    assert_eq!(link.status(&status(true, Some(&s)), sec(0)), []);
    link.lost(sec(5));
    assert_eq!(
        link.status(&status(false, None), sec(6)),
        [LinkAction::Resend(s.clone())]
    );
}

#[test]
fn stopped_by_user_is_not_resent_or_counted() {
    let s = session();
    let mut link = Link::new();
    link.user_started(s.clone());
    link.status(&status(true, Some(&s)), sec(1));
    link.lost(sec(2));
    link.user_stopped();
    assert_eq!(link.status(&status(false, None), sec(3)), []);
    assert_eq!(link.status(&status(false, None), sec(4)), []);
}

#[test]
fn losing_a_sender_that_was_not_sending_is_not_a_gap() {
    let s = session();
    let mut link = Link::new();
    link.user_started(s.clone());
    link.status(&status(false, Some(&s)), sec(1));
    link.lost(sec(2));
    link.status(&status(false, None), sec(3));
    assert_eq!(link.status(&status(true, Some(&s)), sec(9)), []);
}

#[test]
fn outputs_started_or_stopped_while_sending_are_resent() {
    let mut link = Link::new();
    link.user_started(session());
    link.user_started_output("backup");
    link.user_started_output("backup");
    link.user_stopped_output("main");
    let resent = link.status(&status(false, None), sec(1));
    match resent.as_slice() {
        [LinkAction::Resend(s)] => assert_eq!(s.outputs, vec!["backup".to_owned()]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_takeover_is_not_resent_after_handing_back() {
    // 待機のバックアップが引き継いで送り、メインへ戻した（#18）。送出役は待機に戻って送っていない
    let s = session();
    let standing = |sending: bool, session: Option<&Session>| Status {
        pair: Some(PairStatus {
            role: livecarrier_core::profile::Role::BackupStandby,
            standby: Some(s.clone()),
            view: livecarrier_core::pair::View::Unseen { rejected: None },
            peer_took_over: false,
            return_seen: livecarrier_core::pair::ReturnSeen::NotSet,
            peer_silent_sec: None,
        }),
        ..status(sending, session)
    };
    let mut link = Link::new();
    assert_eq!(link.status(&standing(false, None), sec(1)), []);
    assert_eq!(link.status(&standing(true, Some(&s)), sec(2)), []);
    assert_eq!(link.status(&standing(false, None), sec(3)), []);
    assert_eq!(link.status(&standing(false, None), sec(4)), []);
    // 待機の送出役が落ち、立ち上げ直した送出役は何もしていない：送り直さない（待ち直すのは窓の待機の側）
    link.lost(sec(5));
    assert_eq!(link.status(&status(false, None), sec(6)), []);
}
