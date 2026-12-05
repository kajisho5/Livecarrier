//! 機器の一覧の読み取り（#9）。
//!
//! 見本は、固定した FFmpeg 8.1.4 のソースの文（`libavdevice/dshow.c`、`libavdevice/avfoundation.m`、
//! `fftools/ffmpeg_opt.c`、`fftools/ffmpeg_demux.c`）と `-loglevel repeat+level+info` の行の形から組み立てた。
//! GitHub Actions で実際に動かした出力は `docs/verification/2026-12-devices.md` にある。機器名は架空の名前。

use livecarrier_core::devices::*;
use livecarrier_core::ipc::{
    Awake, CaptureView, DestinationView, Refusal, Session, StateView, Status,
};

const DSHOW_LIST: &str = r#"[dshow @ 000001d2c3a4b5c0] [info] "Delta Capture 4K" (video, audio)
[dshow @ 000001d2c3a4b5c0] [info]   Alternative name "@device_pnp_\\?\usb#vid_0000&pid_0001&mi_00#7&1a2b3c4d&0&0000#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\global"
[dshow @ 000001d2c3a4b5c0] [info] "Delta Capture 4K" (video)
[dshow @ 000001d2c3a4b5c0] [info]   Alternative name "@device_pnp_\\?\usb#vid_0000&pid_0001&mi_00#7&5e6f7a8b&0&0000#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\global"
[dshow @ 000001d2c3a4b5c0] [info] "Nimbus Audio 8" (audio)
[dshow @ 000001d2c3a4b5c0] [info]   Alternative name "@device_cm_{33D9A762-90C8-11D0-BD43-00A0C911CE86}\wave_{00000000-1111-2222-3333-444444444444}"
[dshow @ 000001d2c3a4b5c0] [info] "Example Live Virtual" (none)
[dshow @ 000001d2c3a4b5c0] [info]   Alternative name "@device_sw_{860BB310-5D01-11D0-BD3B-00A0C911CE86}\{55555555-6666-7777-8888-999999999999}"
[error] Error opening input file dummy.
"#;

fn alt(name: &str) -> DeviceId {
    DeviceId::Dshow {
        alternative_name: name.into(),
    }
}

#[test]
fn dshow_list_is_read() {
    let l = parse_dshow_list(DSHOW_LIST);
    let Listed::Known(video) = &l.video else {
        panic!("{l:?}")
    };
    assert_eq!(video.len(), 2);
    assert_eq!(video[0].name, "Delta Capture 4K");
    assert!(video[0].video && video[0].audio);
    assert!(video[1].video && !video[1].audio);
    // 同じ名前の機器も、Alternative name で見分けられる
    assert_ne!(video[0].id, video[1].id);
    assert!(
        matches!(&video[1].id, DeviceId::Dshow { alternative_name } if alternative_name.contains("5e6f7a8b"))
    );

    let Listed::Known(audio) = &l.audio else {
        panic!("{l:?}")
    };
    let names: Vec<&str> = audio.iter().map(|f| f.name.as_str()).collect();
    // 映像の機器が持つ音声も、音声として選べる
    assert_eq!(names, ["Delta Capture 4K", "Nimbus Audio 8"]);
    assert_eq!(
        audio[1].id,
        alt(
            r"@device_cm_{33D9A762-90C8-11D0-BD43-00A0C911CE86}\wave_{00000000-1111-2222-3333-444444444444}"
        )
    );

    // 種類を読めなかった機器は、どちらの一覧にも入れず、別に返す
    assert_eq!(l.unclear.len(), 1);
    assert_eq!(l.unclear[0].name, "Example Live Virtual");
}

#[test]
fn dshow_none_found_is_not_no_devices() {
    let out =
        "[dshow @ 000001d2c3a4b5c0] [error] Could not enumerate video devices (or none found).\n\
[dshow @ 000001d2c3a4b5c0] [info] \"Nimbus Audio 8\" (audio)\n\
[dshow @ 000001d2c3a4b5c0] [info]   Alternative name \"@device_cm_{0}\\wave_{1}\"\n\
[error] Error opening input file dummy.\n";
    let l = parse_dshow_list(out);
    assert_eq!(l.video, Listed::Unknown(Why::NotEnumerated));
    // 映像の機器が持つ音声が抜けているかもしれないので、音声も分からないとする
    assert_eq!(l.audio, Listed::Unknown(Why::NotEnumerated));

    let both =
        "[dshow @ 000001d2c3a4b5c0] [error] Could not enumerate video devices (or none found).\n\
[dshow @ 000001d2c3a4b5c0] [error] Could not enumerate audio only devices (or none found).\n\
[error] Error opening input file dummy.\n";
    let l = parse_dshow_list(both);
    assert_eq!(l.video, Listed::Unknown(Why::NotEnumerated));
    assert_eq!(l.audio, Listed::Unknown(Why::NotEnumerated));
}

#[test]
fn dshow_cut_short_is_unknown() {
    let cut: String = DSHOW_LIST
        .lines()
        .take(4)
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(parse_dshow_list(&cut), Listing::unknown(Why::Incomplete));
    assert_eq!(parse_dshow_list(""), Listing::unknown(Why::Incomplete));
}

#[test]
fn dshow_device_without_alternative_name_is_unreadable() {
    let out = "[dshow @ 01] [info] \"Delta Capture 4K\" (video)\n\
[dshow @ 01] [info] \"Nimbus Audio 8\" (audio)\n\
[dshow @ 01] [info]   Alternative name \"@device_cm_x\"\n\
[error] Error opening input file dummy.\n";
    assert!(matches!(
        parse_dshow_list(out).video,
        Listed::Unknown(Why::Unreadable { .. })
    ));
}

#[test]
fn windows_line_ends_are_read() {
    let crlf = DSHOW_LIST.replace('\n', "\r\n");
    assert_eq!(parse_dshow_list(&crlf), parse_dshow_list(DSHOW_LIST));
}

const DSHOW_MODES: &str = r#"[dshow @ 000001d2c3a4b5c0] [info] DirectShow video device options (from video devices)
[dshow @ 000001d2c3a4b5c0] [info]  Pin "Capture" (alternative pin name "0")
[dshow @ 000001d2c3a4b5c0] [info]   pixel_format=yuyv422  min s=1920x1080 fps=5 max s=1920x1080 fps=60 (tv, bt709/bt709/bt709)
[dshow @ 000001d2c3a4b5c0] [info]   pixel_format=nv12  min s=3840x2160 fps=23.976 max s=3840x2160 fps=29.97
[dshow @ 000001d2c3a4b5c0] [info]   vcodec=mjpeg  min s=1280x720 fps=10 max s=1280x720 fps=59.9401(left)
[dshow @ 000001d2c3a4b5c0] [info]   unknown compression type 0x30313050  min s=1920x1080 fps=59.9401 max s=1920x1080 fps=59.9401
[error] Error opening input file video=@device_pnp_x.
"#;

#[test]
fn dshow_modes_are_read() {
    let Listed::Known(m) = parse_dshow_modes(DSHOW_MODES) else {
        panic!()
    };
    assert_eq!(m.len(), 4);
    assert_eq!(m[0].format, Format::PixelFormat("yuyv422".into()));
    assert_eq!(m[0].pin.as_deref(), Some("Capture"));
    assert_eq!((m[0].min_width, m[0].min_height), (1920, 1080));
    assert_eq!((m[0].max_width, m[0].max_height), (1920, 1080));
    assert_eq!((m[0].min_fps, m[0].max_fps), (5.0, 60.0));
    assert_eq!((m[1].max_width, m[1].max_height), (3840, 2160));
    assert_eq!((m[1].min_fps, m[1].max_fps), (23.976, 29.97));
    assert_eq!(m[2].format, Format::Codec("mjpeg".into()));
    assert_eq!(m[2].max_fps, 59.9401);
    assert_eq!(m[3].format, Format::UnknownCompression("0x30313050".into()));
}

#[test]
fn dshow_modes_of_a_missing_device_say_why() {
    let out = "[dshow @ 01] [error] Could not find video device with name [@device_pnp_x] among source devices of type video.\n\
[in#0 @ 02] [error] Error opening input: I/O error\n\
[error] Error opening input file video=@device_pnp_x.\n\
[fatal] Error opening input files: I/O error\n";
    assert_eq!(
        parse_dshow_modes(out),
        Listed::Unknown(Why::DeviceError {
            line: "Could not find video device with name [@device_pnp_x] among source devices of type video.".into()
        })
    );
}

#[test]
fn dshow_modes_without_any_mode_are_unknown() {
    let out = "[dshow @ 01] [info] DirectShow video device options (from video devices)\n\
[error] Error opening input file video=@device_pnp_x.\n";
    assert_eq!(parse_dshow_modes(out), Listed::Unknown(Why::NoModes));
    let cut: String = DSHOW_MODES
        .lines()
        .take(3)
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(parse_dshow_modes(&cut), Listed::Unknown(Why::Incomplete));
}

#[test]
fn dshow_broken_mode_line_is_unreadable() {
    let out = "[dshow @ 01] [info] DirectShow video device options (from video devices)\n\
[dshow @ 01] [info]   pixel_format=yuyv422  min s=1920 fps=5 max s=1920x1080 fps=60\n\
[error] Error opening input file video=@device_pnp_x.\n";
    assert!(matches!(
        parse_dshow_modes(out),
        Listed::Unknown(Why::Unreadable { .. })
    ));
}

const AVF_LIST: &str = "[AVFoundation indev @ 0x7f8b5c004a00] [info] AVFoundation video devices:
[AVFoundation indev @ 0x7f8b5c004a00] [info] [0] Delta Capture 4K
[AVFoundation indev @ 0x7f8b5c004a00] [info] [1] [Studio] Delta Capture 4K
[AVFoundation indev @ 0x7f8b5c004a00] [info] [2] Capture screen 0
[AVFoundation indev @ 0x7f8b5c004a00] [info] AVFoundation audio devices:
[AVFoundation indev @ 0x7f8b5c004a00] [info] [0] Nimbus Audio 8
[in#0 @ 0x600001a2c000] [error] Error opening input: Input/output error
[error] Error opening input file .
[fatal] Error opening input files: Input/output error
";

#[test]
fn avf_list_is_read() {
    let l = parse_avf_list(AVF_LIST);
    let Listed::Known(video) = &l.video else {
        panic!("{l:?}")
    };
    let names: Vec<&str> = video.iter().map(|f| f.name.as_str()).collect();
    // 名前が [ で始まっていても、番号の [ ] と取り違えない
    assert_eq!(
        names,
        [
            "Delta Capture 4K",
            "[Studio] Delta Capture 4K",
            "Capture screen 0"
        ]
    );
    assert_eq!(video[1].id, DeviceId::Avfoundation { index: 1 });
    assert!(!video[0].screen && video[2].screen);
    let Listed::Known(audio) = &l.audio else {
        panic!("{l:?}")
    };
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].name, "Nimbus Audio 8");
    assert_eq!(audio[0].id, DeviceId::Avfoundation { index: 0 });
}

#[test]
fn avf_empty_list_that_reached_the_end_is_known() {
    let out = "[AVFoundation indev @ 0x1] [info] AVFoundation video devices:
[AVFoundation indev @ 0x1] [info] AVFoundation audio devices:
[in#0 @ 0x2] [error] Error opening input: Input/output error
[error] Error opening input file .
";
    let l = parse_avf_list(out);
    assert_eq!(l.video, Listed::Known(vec![]));
    assert_eq!(l.audio, Listed::Known(vec![]));
}

#[test]
fn avf_cut_short_is_unknown() {
    let cut: String = AVF_LIST.lines().take(5).map(|l| format!("{l}\n")).collect();
    assert_eq!(parse_avf_list(&cut), Listing::unknown(Why::Incomplete));
    // 見出しがない
    assert_eq!(
        parse_avf_list("[error] Error opening input file .\n"),
        Listing::unknown(Why::Incomplete)
    );
}

const AVF_MODES: &str = "[AVFoundation indev @ 0x1] [info] Delta Capture 4K
[avfoundation @ 0x2] [error] Selected video size (1x1) is not supported by the device.
[avfoundation @ 0x2] [error] Supported modes:
[avfoundation @ 0x2] [error]   1920x1080@[1.000000 30.000000]fps
[avfoundation @ 0x2] [error]   1920x1080@[1.000000 60.000000]fps
[avfoundation @ 0x2] [error]   3840x2160@[29.970030 29.970030]fps
[in#0 @ 0x3] [error] Error opening input: Invalid argument
[error] Error opening input file 0:none.
[fatal] Error opening input files: Invalid argument
";

#[test]
fn avf_modes_are_read() {
    let Listed::Known(m) = parse_avf_modes(AVF_MODES) else {
        panic!()
    };
    assert_eq!(m.len(), 3);
    assert_eq!(m[0].format, Format::NotShown);
    assert_eq!((m[0].min_width, m[0].min_height), (1920, 1080));
    assert_eq!((m[0].max_width, m[0].max_height), (1920, 1080));
    assert_eq!((m[1].min_fps, m[1].max_fps), (1.0, 60.0));
    assert_eq!((m[2].max_width, m[2].max_height), (3840, 2160));
    assert_eq!(m[2].max_fps, 29.97003);
}

#[test]
fn avf_modes_when_the_device_did_not_open_say_why() {
    let out = "[avfoundation @ 0x2] [error] Failed to create AV capture input device: Cannot use Delta Capture 4K
[in#0 @ 0x3] [error] Error opening input: Input/output error
[error] Error opening input file 0:none.
";
    assert_eq!(
        parse_avf_modes(out),
        Listed::Unknown(Why::DeviceError {
            line: "Failed to create AV capture input device: Cannot use Delta Capture 4K".into()
        })
    );
    let cut: String = AVF_MODES
        .lines()
        .take(4)
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(parse_avf_modes(&cut), Listed::Unknown(Why::Incomplete));
}

#[test]
fn avf_modes_header_without_modes_is_unknown() {
    let out =
        "[avfoundation @ 0x2] [error] Selected video size (1x1) is not supported by the device.
[avfoundation @ 0x2] [error] Supported modes:
[in#0 @ 0x3] [error] Error opening input: Invalid argument
[error] Error opening input file 0:none.
";
    assert_eq!(parse_avf_modes(out), Listed::Unknown(Why::NoModes));
}

#[test]
fn the_lines_ask_ffmpeg_for_lists_only() {
    let head = ["-hide_banner", "-nostdin", "-loglevel", "repeat+level+info"];
    let d = dshow_list_args();
    assert_eq!(&d[..4], head);
    assert_eq!(
        &d[4..],
        ["-f", "dshow", "-list_devices", "true", "-i", "dummy"]
    );
    let m = dshow_modes_args("@device_pnp_x");
    assert_eq!(
        &m[4..],
        [
            "-f",
            "dshow",
            "-list_options",
            "true",
            "-i",
            "video=@device_pnp_x"
        ]
    );
    assert_eq!(
        &avf_list_args()[4..],
        ["-f", "avfoundation", "-list_devices", "true", "-i", ""]
    );
    assert_eq!(
        &avf_modes_args(2)[4..],
        ["-f", "avfoundation", "-video_size", "1x1", "-i", "2:none"]
    );
}

fn status(session: bool, state: StateView) -> Status {
    Status {
        session: session.then(|| Session {
            profile_name: "サンプル会場A".into(),
            profile: "{}".into(),
            encoder: "libx264".into(),
            fallback: None,
            devices: None,
            outputs: vec!["main".into()],
        }),
        on_air_sec: session.then_some(1),
        capture: CaptureView::Stopped,
        destinations: vec![DestinationView {
            id: "main".into(),
            label: "Example Live".into(),
            state,
            kbps: None,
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

#[test]
fn listing_waits_until_nothing_is_sent() {
    assert_eq!(may_list(None), Err(Why::SenderUnknown));
    assert_eq!(may_list(Some(&status(false, StateView::Stopped))), Ok(()));
    assert_eq!(
        may_list(Some(&status(true, StateView::Sending))),
        Err(Why::Sending)
    );
    assert_eq!(
        may_list(Some(&status(false, StateView::Reconnecting))),
        Err(Why::Sending)
    );
    let mut capturing = status(false, StateView::Stopped);
    capturing.capture = CaptureView::Running;
    assert_eq!(may_list(Some(&capturing)), Err(Why::Sending));
}

#[test]
fn modes_are_asked_for_capture_devices_only() {
    let l = parse_avf_list(AVF_LIST);
    let mut asked = Vec::new();
    let d = l.with_modes(|f| {
        asked.push(f.name.clone());
        Listed::Unknown(Why::NoModes)
    });
    assert_eq!(asked, ["Delta Capture 4K", "[Studio] Delta Capture 4K"]);
    let Listed::Known(video) = &d.video else {
        panic!()
    };
    assert_eq!(video[2].modes, Listed::Unknown(Why::Screen));
}

#[test]
fn a_list_that_changed_while_asking_is_unknown() {
    let before = parse_avf_list(AVF_LIST);
    let after = parse_avf_list(&AVF_LIST.replace("[1] [Studio]", "[1] [Hall]"));
    let d = before.with_modes(|_| Listed::Unknown(Why::NoModes));
    assert_eq!(settle(d.clone(), &before, &before), d);
    assert_eq!(settle(d, &before, &after), Devices::unknown(Why::Changed));
}

#[test]
fn the_window_gets_this_shape() {
    let d = parse_dshow_list(DSHOW_LIST).with_modes(|_| parse_dshow_modes(DSHOW_MODES));
    let v: serde_json::Value = serde_json::to_value(&d).unwrap();
    assert_eq!(v["video"]["state"], "known");
    assert_eq!(v["video"]["value"][0]["name"], "Delta Capture 4K");
    assert_eq!(v["video"]["value"][0]["id"]["via"], "dshow");
    assert_eq!(
        v["video"]["value"][0]["modes"]["value"][0]["format"]["kind"],
        "pixel_format"
    );
    assert_eq!(v["video"]["value"][0]["modes"]["value"][0]["max_fps"], 60.0);
    let u = serde_json::to_value(Devices::unknown(Why::Ffmpeg {
        refusal: Refusal::FfmpegMismatch,
    }))
    .unwrap();
    assert_eq!(u["video"]["state"], "unknown");
    assert_eq!(u["video"]["value"]["kind"], "ffmpeg");
    assert_eq!(u["video"]["value"]["refusal"]["kind"], "ffmpeg_mismatch");
}
