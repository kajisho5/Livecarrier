//! FFmpeg に渡す行と伏せ字（イシュー #6 の「できた判定」）。
//!
//! - 設計書 6章の見本から、OS ごとに期待どおりの行が出る
//! - キーを含む行 20 種類で、伏せたあとにキーの文字が残らない
//! - 伏せていない行を記録の関数に渡せないこと（`src/redact.rs` の compile_fail の例）

use livecarrier_core::args::{self, ArgsProblem, Os, VideoEncoder};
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

fn key(k: &str) -> StreamKey {
    StreamKey::new(k.to_owned()).unwrap()
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

const HEAD: [&str; 5] = [
    "-hide_banner",
    "-nostdin",
    "-nostats",
    "-progress",
    "pipe:1",
];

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
    let line = args::capture(&p, Os::Windows, VideoEncoder::Nvenc, &[40100, 40101]).unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-f",
        "dshow",
        "-video_size",
        "1920x1080",
        "-framerate",
        "60000/1001",
        "-i",
        "video=Delta Capture 4K:audio=Nimbus Audio 8",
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
    let line = args::capture(&p, Os::MacOs, VideoEncoder::VideoToolbox, &[40100, 40101]).unwrap();
    let mut want: Vec<&str> = HEAD.to_vec();
    want.extend([
        "-f",
        "avfoundation",
        "-video_size",
        "1920x1080",
        "-framerate",
        "60000/1001",
        "-i",
        "Delta Capture 4K:Nimbus Audio 8",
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
        let line = args::capture(&p, os, enc, &[40100, 40101]).unwrap();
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
        let line = args::capture(&p, Os::Windows, enc, &[40100]).unwrap();
        assert!(line
            .args_for_spawn()
            .contains(&enc.ffmpeg_name().to_owned()));
        assert_eq!(
            args::capture(&p, Os::MacOs, enc, &[40100]),
            Err(ArgsProblem::EncoderNotForOs)
        );
    }
    assert_eq!(
        args::capture(&p, Os::Windows, VideoEncoder::VideoToolbox, &[40100]),
        Err(ArgsProblem::EncoderNotForOs)
    );
}

#[test]
fn device_names_with_colons_are_refused() {
    let mut p = design_sample();
    p.input = Input::Device {
        video: "Delta Capture 4K: HDMI".into(),
        audio: "Nimbus Audio 8".into(),
    };
    for (os, enc) in [
        (Os::Windows, VideoEncoder::Nvenc),
        (Os::MacOs, VideoEncoder::VideoToolbox),
    ] {
        assert_eq!(
            args::capture(&p, os, enc, &[40100]),
            Err(ArgsProblem::DeviceNameHasColon)
        );
    }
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
    let line = args::capture(&p, Os::Windows, VideoEncoder::Nvenc, &[40100]).unwrap();
    // 伏せても形が変わらない（キーがないので、余計に伏せていない）
    assert_eq!(
        line.redacted().as_str(),
        "-hide_banner -nostdin -nostats -progress pipe:1 -f dshow -video_size 1920x1080 -framerate 60000/1001 -i \"video=Delta Capture 4K:audio=Nimbus Audio 8\" -map 0:v -map 0:a -c:v h264_nvenc -pix_fmt nv12 -b:v 6000k -g 120 -c:a aac -b:a 160k -ar 48000 -ac 2 -f tee [f=mpegts:onfail=ignore]udp://127.0.0.1:40100?pkt_size=1316"
    );
}
