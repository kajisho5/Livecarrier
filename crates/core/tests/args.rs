//! FFmpeg に渡す行と伏せ字（イシュー #6 の「できた判定」）。
//!
//! - 設計書 6章の見本から、OS ごとに期待どおりの行が出る
//! - キーを含む行 20 種類で、伏せたあとにキーの文字が残らない
//! - 伏せていない行を記録の関数に渡せないこと（`src/redact.rs` の compile_fail の例）

use livecarrier_core::args::{self, ArgsProblem, Os, VideoEncoder};
use livecarrier_core::check::Picked;
use livecarrier_core::devices::DeviceId;
use livecarrier_core::profile::{self, Input, Output, Profile, Protocol, Slot};
use livecarrier_core::redact::{redact, StreamKey, MASK};
use std::path::Path;

fn design_sample() -> Profile {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design.ja.md");
    let doc = std::fs::read_to_string(path).unwrap();
    let block = doc
        .split_once("## 6. 現場ファイル")
        .unwrap()
        .1
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    profile::read(block).unwrap()
}

/// Windows の機器の識別（FFmpeg の一覧の「Alternative name」。FFmpeg は `:` を `_` に直して出す）。架空の値。
fn windows_picked() -> Picked {
    Picked {
        video: DeviceId::Dshow {
            alternative_name: r"@device_pnp_\\?\usb#vid_0001&pid_0002#5&1a2b3c4d&0&1#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\global".into(),
        },
        audio: DeviceId::Dshow {
            alternative_name: r"@device_cm_{33D9A762-90C8-11D0-BD43-00A0C911CE86}\wave_{00000000-0000-0000-0000-000000000001}".into(),
        },
    }
}

/// macOS の機器の識別（FFmpeg の一覧の番号）。
fn macos_picked() -> Picked {
    Picked {
        video: DeviceId::Avfoundation { index: 1 },
        audio: DeviceId::Avfoundation { index: 0 },
    }
}

fn key(k: &str) -> StreamKey {
    StreamKey::new(k.to_owned()).unwrap()
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

const HEAD: [&str; 4] = ["-hide_banner", "-nostats", "-progress", "pipe:1"];

fn encode_tail(encoder: &str) -> Vec<&str> {
    vec![
        "-c:v", encoder, "-pix_fmt", "nv12", "-b:v", "6000k", "-g", "120", "-c:a", "aac", "-b:a",
        "160k", "-ar", "48000", "-ac", "2", "-f", "tee",
        "[f=mpegts:onfail=ignore]udp://127.0.0.1:40100?pkt_size=1316|[f=mpegts:onfail=ignore]udp://127.0.0.1:40101?pkt_size=1316",
    ]
}

#[test]
fn capture_line_on_windows() {
    let p = design_sample();
    let line = args::capture(
        &p,
        Os::Windows,
        VideoEncoder::Nvenc,
        Some(&windows_picked()),
        &[40100, 40101],
    )
    .unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-f",
        "dshow",
        "-video_size",
        "1920x1080",
        "-framerate",
        "60000/1001",
        "-i",
        "video=@device_pnp_\\\\?\\usb#vid_0001&pid_0002#5&1a2b3c4d&0&1#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\\global:audio=@device_cm_{33D9A762-90C8-11D0-BD43-00A0C911CE86}\\wave_{00000000-0000-0000-0000-000000000001}",
        "-map",
        "0:v",
        "-map",
        "0:a",
    ]);
    want.extend(encode_tail("h264_nvenc"));
    assert_eq!(strs(line.args_for_spawn()), want);
}

#[test]
fn capture_line_on_macos() {
    let p = design_sample();
    let line = args::capture(
        &p,
        Os::MacOs,
        VideoEncoder::VideoToolbox,
        Some(&macos_picked()),
        &[40100, 40101],
    )
    .unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-f",
        "avfoundation",
        "-video_size",
        "1920x1080",
        "-framerate",
        "60000/1001",
        "-i",
        "1:0",
        "-map",
        "0:v",
        "-map",
        "0:a",
    ]);
    want.extend(encode_tail("h264_videotoolbox"));
    assert_eq!(strs(line.args_for_spawn()), want);
}

#[test]
fn capture_line_with_test_signal() {
    let mut p = design_sample();
    p.input = Input::Test;
    for (os, enc) in [
        (Os::Windows, VideoEncoder::MediaFoundation),
        (Os::MacOs, VideoEncoder::VideoToolbox),
    ] {
        let line = args::capture(&p, os, enc, None, &[40100, 40101]).unwrap();
        let mut want: Vec<&str> = HEAD.to_vec();
        want.extend([
            "-re",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=60000/1001",
            "-re",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:sample_rate=48000",
            "-map",
            "0:v",
            "-map",
            "1:a",
        ]);
        want.extend(encode_tail(enc.ffmpeg_name()));
        assert_eq!(strs(line.args_for_spawn()), want);
    }
}

#[test]
fn every_windows_encoder_builds() {
    let p = design_sample();
    for enc in [
        VideoEncoder::Nvenc,
        VideoEncoder::Qsv,
        VideoEncoder::Amf,
        VideoEncoder::MediaFoundation,
    ] {
        let line = args::capture(&p, Os::Windows, enc, Some(&windows_picked()), &[40100]).unwrap();
        assert!(line
            .args_for_spawn()
            .contains(&enc.ffmpeg_name().to_owned()));
        assert_eq!(
            args::capture(&p, Os::MacOs, enc, Some(&windows_picked()), &[40100]),
            Err(ArgsProblem::EncoderNotForOs)
        );
    }
    assert_eq!(
        args::capture(
            &p,
            Os::Windows,
            VideoEncoder::VideoToolbox,
            Some(&windows_picked()),
            &[40100]
        ),
        Err(ArgsProblem::EncoderNotForOs)
    );
}

#[test]
fn devices_are_passed_by_their_ids_not_their_names() {
    let p = design_sample();
    // 識別がなければ行を作らない（名前で FFmpeg に頼まない。#57）
    for (os, enc) in [
        (Os::Windows, VideoEncoder::Nvenc),
        (Os::MacOs, VideoEncoder::VideoToolbox),
    ] {
        assert_eq!(
            args::capture(&p, os, enc, None, &[40100]),
            Err(ArgsProblem::DeviceNotPicked)
        );
    }
    // ほかの OS の識別は使わない
    assert_eq!(
        args::capture(
            &p,
            Os::MacOs,
            VideoEncoder::VideoToolbox,
            Some(&windows_picked()),
            &[40100]
        ),
        Err(ArgsProblem::DeviceIdNotForOs)
    );
    assert_eq!(
        args::capture(
            &p,
            Os::Windows,
            VideoEncoder::Nvenc,
            Some(&macos_picked()),
            &[40100]
        ),
        Err(ArgsProblem::DeviceIdNotForOs)
    );
    // 区切りの `:` が入った識別は使わない
    let mut colon = windows_picked();
    colon.video = DeviceId::Dshow {
        alternative_name: "@device_pnp_a:b".into(),
    };
    assert_eq!(
        args::capture(&p, Os::Windows, VideoEncoder::Nvenc, Some(&colon), &[40100]),
        Err(ArgsProblem::DeviceIdHasColon)
    );
    // 名前に `:` があっても、識別で渡すので行を作れる
    let mut named = p.clone();
    named.input = Input::Device {
        video: "Delta Capture 4K: HDMI".into(),
        audio: "Nimbus Audio 8".into(),
    };
    assert!(args::capture(
        &named,
        Os::MacOs,
        VideoEncoder::VideoToolbox,
        Some(&macos_picked()),
        &[40100]
    )
    .is_ok());
}

#[test]
fn forward_lines_for_the_design_sample() {
    let p = design_sample();
    let srt = args::forward(&p.outputs[0], &key("abcd-1234"), 40100).unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-i",
        "udp://127.0.0.1:40100?overrun_nonfatal=1",
        "-map",
        "0",
        "-c",
        "copy",
        "-f",
        "mpegts",
        "srt://ingest.example.invalid:9000?streamid=abcd-1234",
    ]);
    assert_eq!(strs(srt.args_for_spawn()), want);

    let rtmps = args::forward(&p.outputs[1], &key("wxyz-9876"), 40101).unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-i",
        "udp://127.0.0.1:40101?overrun_nonfatal=1",
        "-map",
        "0",
        "-c",
        "copy",
        "-f",
        "flv",
        "rtmps://backup.example.invalid/live/wxyz-9876",
    ]);
    assert_eq!(strs(rtmps.args_for_spawn()), want);
}

fn output(protocol: Protocol, url: &str) -> Output {
    Output {
        id: "x".into(),
        slot: Slot::Extra,
        label: "Example Live".into(),
        protocol,
        url: url.into(),
        key_ref: "x".into(),
        enabled: true,
        return_url: None,
    }
}

fn last_arg(o: &Output, k: &str) -> String {
    args::forward(o, &key(k), 40100)
        .unwrap()
        .args_for_spawn()
        .last()
        .unwrap()
        .clone()
}

#[test]
fn where_the_key_goes() {
    // RTMP：末尾の / を重ねない
    assert_eq!(
        last_arg(
            &output(Protocol::Rtmp, "rtmp://live.example.invalid/app/"),
            "k1"
        ),
        "rtmp://live.example.invalid/app/k1"
    );
    // SRT：ほかの問い合わせがあれば & でつなぐ。記号はパーセントエンコード
    assert_eq!(
        last_arg(
            &output(Protocol::Srt, "srt://ingest.example.invalid:9000?latency=2000000"),
            "#!::r=live/k1,m=publish"
        ),
        "srt://ingest.example.invalid:9000?latency=2000000&streamid=%23%21%3A%3Ar%3Dlive%2Fk1%2Cm%3Dpublish"
    );
    assert_eq!(
        args::forward(
            &output(Protocol::Rtmp, "rtmp://live.example.invalid/app?x=1"),
            &key("k1"),
            40100
        ),
        Err(ArgsProblem::RtmpUrlHasQuery)
    );
    assert_eq!(
        args::forward(
            &output(Protocol::Srt, "srt://ingest.example.invalid:9000#a"),
            &key("k1"),
            40100
        ),
        Err(ArgsProblem::SrtUrlHasFragment)
    );
    assert_eq!(
        args::forward(
            &output(Protocol::Srt, "srt://ingest.example.invalid:9000"),
            &key("k1"),
            0
        ),
        Err(ArgsProblem::ZeroPort)
    );
}

// ---------------------------------------------------------------------------
// 伏せ字：キーを含む行 20 種類

const SECRET: &str = "Zq7-SECRET-key_0042";

/// キーが残っていないか。そのままの形のほか、パーセントエンコードした形と、
/// キーの中の長い部分（8 文字以上）も探す。
fn assert_hidden(text: &str, secret: &str) {
    assert!(!text.contains(secret), "キーが残った: {text}");
    let encoded: String = secret
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    assert!(
        !text.contains(&encoded),
        "エンコードしたキーが残った: {text}"
    );
    let chars: Vec<char> = secret.chars().collect();
    for w in chars.windows(8) {
        let part: String = w.iter().collect();
        assert!(
            !text.contains(&part),
            "キーの一部（{part}）が残った: {text}"
        );
    }
}

#[test]
fn forward_lines_with_keys_are_masked() {
    let cases: Vec<(Protocol, &str, String)> = vec![
        // 1〜6：FFmpeg に渡す送り出しの行
        (
            Protocol::Rtmp,
            "rtmp://live.example.invalid/app",
            SECRET.into(),
        ),
        (
            Protocol::Rtmps,
            "rtmps://live.example.invalid:443/live2/",
            SECRET.into(),
        ),
        (
            Protocol::Rtmp,
            "rtmp://live.example.invalid/app",
            format!("{SECRET}?bandwidthtest=true"),
        ),
        (
            Protocol::Srt,
            "srt://ingest.example.invalid:9000",
            SECRET.into(),
        ),
        (
            Protocol::Srt,
            "srt://ingest.example.invalid:9000?latency=2000000",
            SECRET.into(),
        ),
        (
            Protocol::Srt,
            "srt://ingest.example.invalid:9000",
            format!("#!::r=live/{SECRET},m=publish"),
        ),
    ];
    for (protocol, url, k) in cases {
        let line = args::forward(&output(protocol, url), &key(&k), 40100).unwrap();
        let shown = line.redacted();
        assert_hidden(shown.as_str(), SECRET);
        assert!(shown.as_str().contains(MASK), "{shown}");
        // Debug でも伏せる
        assert_hidden(&format!("{line:?}"), SECRET);
    }
}

#[test]
fn ffmpeg_messages_with_keys_are_masked() {
    let k = key(SECRET);
    let keys = [&k];
    let lines = [
        // 7〜20：FFmpeg やOSの出力に紛れたキー（キーを知っている場合）
        format!("[rtmp @ 0x7f] Server error: rtmp://live.example.invalid/app/{SECRET}"),
        format!("rtmps://live.example.invalid/app/{SECRET}: I/O error"),
        format!("[srt @ 0x7f] Connection to srt://ingest.example.invalid:9000?streamid={SECRET} failed: Connection setup failure"),
        format!("Output #0, mpegts, to 'srt://ingest.example.invalid:9000?streamid={SECRET}':"),
        format!("Error opening output \"rtmp://live.example.invalid/app/{SECRET}\": Input/output error"),
        format!("stream key {SECRET} rejected by server"),
        format!("streamid=%23%21%3A%3Ar%3D{SECRET}"),
        format!("url=rtmp://live.example.invalid/app/{SECRET}?bandwidthtest=true"),
        SECRET.to_string(),
        format!("rtmp://user:{SECRET}@live.example.invalid/app"),
        format!("srt://ingest.example.invalid:9000?passphrase={SECRET}&latency=200"),
        format!("[tls @ 0x7f] rtmps://live.example.invalid:443/live2/{SECRET} handshake failed"),
        format!("[flv @ 0x7f] Failed to update header with correct duration. url={SECRET}"),
        format!("srt://ingest.example.invalid:9000?latency=200&streamid={SECRET}#x"),
    ];
    assert_eq!(lines.len(), 14);
    for l in &lines {
        let shown = redact(l, &keys);
        assert_hidden(shown.as_str(), SECRET);
    }
}

#[test]
fn urls_are_masked_even_without_the_key() {
    // キーを知らなくても、URL の形からキーの場所を伏せる（取りこぼしを減らすため）
    let cases = [
        (
            format!("rtmp://live.example.invalid/app/{SECRET}"),
            "rtmp://live.example.invalid/app/****",
        ),
        (
            format!("srt://ingest.example.invalid:9000?streamid={SECRET}&latency=200"),
            "srt://ingest.example.invalid:9000?streamid=****&latency=200",
        ),
        (
            format!("srt://ingest.example.invalid:9000?passphrase={SECRET}"),
            "srt://ingest.example.invalid:9000?passphrase=****",
        ),
        (
            format!("rtmps://live:{SECRET}@live.example.invalid/app"),
            "rtmps://****@live.example.invalid/app",
        ),
    ];
    for (input, want) in cases {
        assert_eq!(redact(&input, &[]).as_str(), want);
    }
}

#[test]
fn capture_line_has_nothing_to_hide() {
    let p = design_sample();
    let line = args::capture(
        &p,
        Os::Windows,
        VideoEncoder::Nvenc,
        Some(&windows_picked()),
        &[40100],
    )
    .unwrap();
    // 伏せても形が変わらない（キーがないので、余計に伏せていない）
    let (
        DeviceId::Dshow {
            alternative_name: v,
        },
        DeviceId::Dshow {
            alternative_name: a,
        },
    ) = (windows_picked().video, windows_picked().audio)
    else {
        unreachable!()
    };
    assert_eq!(
        line.redacted().as_str(),
        format!("-hide_banner -nostats -progress pipe:1 -f dshow -video_size 1920x1080 -framerate 60000/1001 -i video={v}:audio={a} -map 0:v -map 0:a -c:v h264_nvenc -pix_fmt nv12 -b:v 6000k -g 120 -c:a aac -b:a 160k -ar 48000 -ac 2 -f tee [f=mpegts:onfail=ignore]udp://127.0.0.1:40100?pkt_size=1316")
    );
}

#[test]
fn trial_line_is_the_capture_line_sent_nowhere() {
    // 開始前の試し圧縮（#36）：取り込み・圧縮の行と同じ入力・圧縮の設定で、決めた秒数だけ圧縮して捨てる
    let p = design_sample();
    for (os, enc, picked) in [
        (Os::Windows, VideoEncoder::MediaFoundation, windows_picked()),
        (Os::MacOs, VideoEncoder::VideoToolbox, macos_picked()),
    ] {
        let capture = args::capture(&p, os, enc, Some(&picked), &[40100, 40101]).unwrap();
        let trial = args::trial(&p, os, enc, Some(&picked)).unwrap();
        let capture = strs(capture.args_for_spawn());
        let trial = strs(trial.args_for_spawn());
        let shared = capture.len() - 3;
        assert_eq!(trial[..shared], capture[..shared]);
        let seconds = args::TRIAL_SECONDS.to_string();
        assert_eq!(trial[shared..], ["-t", seconds.as_str(), "-f", "null", "-"]);
        assert!(!trial.iter().any(|a| a.contains("udp://")));
    }
    assert_eq!(
        args::trial(&p, Os::MacOs, VideoEncoder::MediaFoundation, None),
        Err(ArgsProblem::EncoderNotForOs)
    );
    assert_eq!(
        args::trial(&p, Os::Windows, VideoEncoder::MediaFoundation, None),
        Err(ArgsProblem::DeviceNotPicked)
    );
}

#[test]
fn the_three_orientations_build_their_lines() {
    // #40：回すときだけ、圧縮の前に transpose を入れる。入力の大きさはそのまま機器に頼む
    use livecarrier_core::profile::Rotate;
    let cases = [
        (Rotate::None, None, (1920, 1080)),
        (Rotate::Clockwise, Some("transpose=clock"), (1080, 1920)),
        (
            Rotate::Counterclockwise,
            Some("transpose=cclock"),
            (1080, 1920),
        ),
    ];
    for (rotate, filter, sent) in cases {
        let mut p = design_sample();
        p.video.rotate = rotate;
        assert_eq!(p.video.sent_size(), sent);
        let line = args::capture(
            &p,
            Os::Windows,
            VideoEncoder::Nvenc,
            Some(&windows_picked()),
            &[40100],
        )
        .unwrap();
        let a = strs(line.args_for_spawn());
        let at = a.iter().position(|x| *x == "-video_size").unwrap();
        assert_eq!(a[at + 1], "1920x1080");
        let c = a.iter().position(|x| *x == "-c:v").unwrap();
        match filter {
            None => assert!(!a.contains(&"-vf")),
            Some(f) => {
                assert_eq!(a[c - 2..c], ["-vf", f]);
                assert_eq!(a.iter().filter(|x| **x == "-vf").count(), 1);
            }
        }
        // 試し圧縮も同じく回す（縦長を実時間で圧縮できるかを確かめるため）
        let t = args::trial(
            &p,
            Os::Windows,
            VideoEncoder::Nvenc,
            Some(&windows_picked()),
        )
        .unwrap();
        assert_eq!(strs(t.args_for_spawn()).contains(&"-vf"), filter.is_some());
    }
}

#[test]
fn the_orientation_is_read_written_and_defaults_to_none() {
    use livecarrier_core::profile::Rotate;
    let p = design_sample();
    assert_eq!(p.video.rotate, Rotate::None);
    for rotate in [Rotate::Clockwise, Rotate::Counterclockwise, Rotate::None] {
        let mut q = p.clone();
        q.video.rotate = rotate;
        let text = profile::write(&q);
        assert_eq!(profile::read(&text).unwrap().video.rotate, rotate);
    }
    let bad = profile::write(&p).replace("\"rotate\": \"none\"", "\"rotate\": \"upside_down\"");
    assert!(profile::read(&bad).is_err());
}
