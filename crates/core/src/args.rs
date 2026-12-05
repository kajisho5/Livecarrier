//! FFmpeg に渡す行の組み立て（イシュー #6、設計書 7.1・7.2）。
//!
//! 方式X：取り込み・圧縮の処理が、配信先ごとに PC の中の UDP（127.0.0.1）へ MPEG-TS を書き、
//! 送り出しの処理が配信先ごとにそれを読んで、再圧縮せずに配信先へ送る。
//!
//! - 行は引数の並びで持つ（シェルを通さない）。返すのは [`CommandLine`] で、記録に出すときは伏せる
//! - 行に入れる設定は、M0 の検証（`docs/verification/2026-12-send-method.md`、`scripts/verify/`）で
//!   動いたものと、公式の文書に書かれたものだけ。根拠は設計書 7.8 に書く
//! - 送っている映像の監視の行は [`crate::monitor`]（#14）。取り込み・圧縮の行は監視の口にも書く（[`capture_with_monitor`]）
//! - 決められないときは行を作らず、理由を返す

use crate::check::Picked;
use crate::devices::DeviceId;
use crate::profile::{Input, Output, Profile, Protocol, Rotate};
use crate::redact::{percent_encode, CommandLine, StreamKey};
use serde::{Deserialize, Serialize};

/// 受け渡しの UDP の宛先。PC の外へは出さない。
pub const HANDOFF_HOST: &str = "127.0.0.1";
/// 受け渡しの1つのパケットの大きさ（MPEG-TS の 188 バイト × 7）。検証と同じ値。
pub const HANDOFF_PACKET: u32 = 1316;
/// 映像の画素の並び。検証で全部の圧縮の部品が受け取れた値。
pub const PIX_FMT: &str = "nv12";
/// テスト信号の音の高さ（Hz）。検証と同じ値。
pub const TEST_TONE_HZ: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
}

impl Os {
    /// このプログラムを組み立てた OS。Windows と macOS のほかは `None`。
    pub fn current() -> Option<Self> {
        if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else {
            None
        }
    }
}

/// 映像の圧縮の部品（設計書 5.3）。どれを使うかは開始前の点検で決める（#12）。
/// やりとりと記録では [`VideoEncoder::id`] と同じ名前で書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoEncoder {
    #[serde(rename = "h264_nvenc")]
    Nvenc,
    #[serde(rename = "h264_qsv")]
    Qsv,
    #[serde(rename = "h264_amf")]
    Amf,
    #[serde(rename = "h264_mf")]
    MediaFoundation,
    #[serde(rename = "h264_videotoolbox")]
    VideoToolbox,
    /// macOS の VideoToolbox を、ハードウェアを使わずに（CPU で）動かすもの。予備の方式だけに使う（#44）。
    #[serde(rename = "h264_videotoolbox_sw")]
    VideoToolboxSoftware,
}

impl VideoEncoder {
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
            Self::MediaFoundation => "h264_mf",
            Self::VideoToolbox | Self::VideoToolboxSoftware => "h264_videotoolbox",
        }
    }

    /// 窓と送出役のやりとりと記録で使う名前。FFmpeg での名前と同じだが、
    /// 同じ部品を CPU で動かすもの（[`Self::VideoToolboxSoftware`]）は見分けられる名前にする。
    pub fn id(self) -> &'static str {
        match self {
            Self::VideoToolboxSoftware => "h264_videotoolbox_sw",
            other => other.ffmpeg_name(),
        }
    }

    /// 全部の部品。
    pub const ALL: [VideoEncoder; 6] = [
        Self::Nvenc,
        Self::Qsv,
        Self::Amf,
        Self::MediaFoundation,
        Self::VideoToolbox,
        Self::VideoToolboxSoftware,
    ];

    /// 圧縮が失敗し続けたときに切り替える予備の方式（#44、設計書 7.7）。CPU で圧縮するもの。
    /// - NVENC・Quick Sync・AMF → Media Foundation（FFmpeg の `h264_mf` は `hw_encoding` が既定で 0 のとき、
    ///   ソフトウェアの部品だけを探す。FFmpeg 8.1.4 の `libavcodec/mf_utils.c` の `MFT_ENUM_FLAG_SYNCMFT`）
    /// - VideoToolbox → 同じ部品を `-require_sw 1` で（`libavcodec/videotoolboxenc.c` は、これでハードウェアを使わない）
    /// - Media Foundation と CPU の VideoToolbox は、すでに CPU で圧縮しているので予備はない
    pub fn fallback(self) -> Option<Self> {
        match self {
            Self::Nvenc | Self::Qsv | Self::Amf => Some(Self::MediaFoundation),
            Self::VideoToolbox => Some(Self::VideoToolboxSoftware),
            Self::MediaFoundation | Self::VideoToolboxSoftware => None,
        }
    }

    /// 部品に足す設定（`-c:v` のあとに置く）。
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::VideoToolboxSoftware => &["-require_sw", "1"],
            _ => &[],
        }
    }

    /// 試す順番（設計書 5.3）。上から試し、最初に使えたものを使う。
    pub fn order(os: Os) -> &'static [VideoEncoder] {
        match os {
            Os::Windows => &[Self::Nvenc, Self::Qsv, Self::Amf, Self::MediaFoundation],
            Os::MacOs => &[Self::VideoToolbox],
        }
    }

    /// 画面に出す名前。
    pub fn label(self) -> &'static str {
        match self {
            Self::Nvenc => "NVENC",
            Self::Qsv => "Quick Sync",
            Self::Amf => "AMF",
            Self::MediaFoundation => "Media Foundation",
            Self::VideoToolbox => "VideoToolbox",
            Self::VideoToolboxSoftware => "VideoToolbox (CPU)",
        }
    }

    /// [`Self::id`] の名前から部品を引く。知らない名前なら `None`。
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    pub fn os(self) -> Os {
        match self {
            Self::VideoToolbox | Self::VideoToolboxSoftware => Os::MacOs,
            _ => Os::Windows,
        }
    }
}

/// 行を作れなかった理由。値（機器の名前や URL）は入れない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsProblem {
    /// この OS では使えない圧縮の部品。
    EncoderNotForOs,
    /// 受け渡しの口が1つもない（送る配信先がない）。
    NoHandoff,
    /// 受け渡しの口の番号が 0。
    ZeroPort,
    /// 受け渡しの口の番号が重なっている。
    DuplicatePort,
    /// 機器を使う現場なのに、FFmpeg に渡す機器の識別がない（開始前の点検で決める。#57）。
    DeviceNotPicked,
    /// 機器の識別が、この OS のものではない。
    DeviceIdNotForOs,
    /// 機器の識別に `:` がある。FFmpeg の書き方では区切りと見分けられない（Windows の FFmpeg は一覧に出すときに `_` に直す）。
    DeviceIdHasColon,
    /// RTMP の URL に `?` か `#` があり、キーをどこに足すか決められない。
    RtmpUrlHasQuery,
    /// SRT の URL に `#` があり、`streamid` をどこに足すか決められない。
    SrtUrlHasFragment,
}

fn s(v: &str) -> String {
    v.to_owned()
}

/// どの行にも付ける頭。進み具合は標準出力に出させる（#7 で読む）。
///
/// 標準入力は読ませる（`-nostdin` を付けない）。止めるときに `q` を送って穏やかに終わらせるため（#8）。
/// 標準入力は送出役がつないだパイプで、`q` のほかは書かない。
fn head() -> Vec<String> {
    ["-hide_banner", "-nostats", "-progress", "pipe:1"]
        .map(s)
        .to_vec()
}

/// FFmpeg に穏やかに終わってもらうために、標準入力へ書くもの（#8）。
/// FFmpeg 8.1.4 の `fftools/ffmpeg.c` は、標準入力から `q` を受けると出力を閉じて終わる。
pub const QUIT: &[u8] = b"q";

/// 圧縮の部品を試すときに圧縮するコマ数（#11）。
pub const ENCODER_TRY_FRAMES: u32 = 30;

/// 圧縮の部品が使えるかを試す行（#11、設計書 5.3）。テスト信号を [`ENCODER_TRY_FRAMES`] コマだけ圧縮し、出力は捨てる。
/// 送出と同じ画素の形式で圧縮する。FFmpeg が 0 で終われば使えるとみなす。
/// 現場の画質で実時間に間に合うかは、開始前の試し圧縮（#36）で確かめる。
pub fn encoder_try(encoder: VideoEncoder) -> Vec<String> {
    let mut args = ["-hide_banner", "-nostdin", "-f", "lavfi", "-i"]
        .map(s)
        .to_vec();
    args.push(s("testsrc2=size=1280x720:rate=30"));
    args.extend([
        s("-frames:v"),
        ENCODER_TRY_FRAMES.to_string(),
        s("-c:v"),
        s(encoder.ffmpeg_name()),
    ]);
    args.extend(encoder.options().iter().map(|o| s(o)));
    args.extend([s("-pix_fmt"), s(PIX_FMT), s("-f"), s("null"), s("-")]);
    args
}

/// キーフレームの間隔（コマ数）。コマの速さ × 秒 を四捨五入する（59.94 コマ × 2 秒 → 120）。
pub fn gop_frames(profile: &Profile) -> u64 {
    let v = &profile.video;
    let num = u64::from(v.fps.num) * u64::from(v.keyframe_sec);
    let den = u64::from(v.fps.den);
    ((num * 2 + den) / (den * 2)).max(1)
}

/// 取り込み・圧縮の行。`handoff_ports` は送る配信先ごとの受け渡しの口（並びは送り出しの行と合わせる）。
/// `picked` は機器を使うときに FFmpeg に渡す識別（開始前の点検で、名前がちょうど同じ機器から決めたもの。#57）。
/// 名前は渡さない。FFmpeg は名前を頭だけで比べる（macOS）、同じ名前の先のほうを開く（Windows）ため。
pub fn capture(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
    handoff_ports: &[u16],
) -> Result<CommandLine, ArgsProblem> {
    capture_line(profile, os, encoder, picked, handoff_ports, None)
}

/// 取り込み・圧縮の行に、送っている映像の監視の口（#14、設計書 8.1）への出力を足したもの。送出役はこれを使う。
/// 監視の口へは配信先の口と同じ MPEG-TS を書き、書けなくても配信先の口へは書き続ける（`onfail=ignore`）。
pub fn capture_with_monitor(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
    handoff_ports: &[u16],
    monitor_port: u16,
) -> Result<CommandLine, ArgsProblem> {
    capture_line(
        profile,
        os,
        encoder,
        picked,
        handoff_ports,
        Some(monitor_port),
    )
}

fn capture_line(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
    handoff_ports: &[u16],
    monitor_port: Option<u16>,
) -> Result<CommandLine, ArgsProblem> {
    if encoder.os() != os {
        return Err(ArgsProblem::EncoderNotForOs);
    }
    check_ports(handoff_ports)?;
    if let Some(m) = monitor_port {
        if m == 0 {
            return Err(ArgsProblem::ZeroPort);
        }
        if handoff_ports.contains(&m) {
            return Err(ArgsProblem::DuplicatePort);
        }
    }
    let mut args = input_and_encode(profile, os, encoder, picked)?;
    let slaves: Vec<String> = handoff_ports
        .iter()
        .map(|p| {
            format!("[f=mpegts:onfail=ignore]udp://{HANDOFF_HOST}:{p}?pkt_size={HANDOFF_PACKET}")
        })
        .chain(monitor_port.map(crate::monitor::tee_slave))
        .collect();
    args.extend([s("-f"), s("tee"), slaves.join("|")]);
    Ok(CommandLine::new(args, Vec::new()))
}

/// 開始前の試し圧縮で圧縮する秒数（#36）。設計書 7.5 の検証で決めた値。
pub const TRIAL_SECONDS: u32 = 7;

/// 開始前の試し圧縮の行（#36、設計書 7.5）。取り込み・圧縮の行と同じ入力・部品・大きさ・コマ数・ビットレートで
/// [`TRIAL_SECONDS`] 秒だけ圧縮し、出力は捨てる。受け渡しの口には何も送らない。
/// 出力を捨てる `null` はコマを足したり落としたりしない（そのまま通す）ので、数えたコマは圧縮できたコマになる。
pub fn trial(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> Result<CommandLine, ArgsProblem> {
    if encoder.os() != os {
        return Err(ArgsProblem::EncoderNotForOs);
    }
    let mut args = input_and_encode(profile, os, encoder, picked)?;
    args.extend([
        s("-t"),
        TRIAL_SECONDS.to_string(),
        s("-f"),
        s("null"),
        s("-"),
    ]);
    Ok(CommandLine::new(args, Vec::new()))
}

/// 頭、入力、圧縮の設定まで（取り込み・圧縮の行と試し圧縮の行で同じもの）。
/// 入力の向きに合わせて渡す映像のフィルター。回さないときは `None`。
fn rotate_filter(rotate: Rotate) -> Option<&'static str> {
    match rotate {
        Rotate::None => None,
        Rotate::Clockwise => Some("transpose=clock"),
        Rotate::Counterclockwise => Some("transpose=cclock"),
    }
}

fn input_and_encode(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> Result<Vec<String>, ArgsProblem> {
    let v = &profile.video;
    let a = &profile.audio;
    let size = format!("{}x{}", v.width, v.height);
    let rate = v.fps.to_string();

    let mut args = head();
    match &profile.input {
        Input::Test => {
            args.extend(["-re", "-f", "lavfi", "-i"].map(s));
            args.push(format!("testsrc2=size={size}:rate={rate}"));
            args.extend(["-re", "-f", "lavfi", "-i"].map(s));
            args.push(format!(
                "sine=frequency={TEST_TONE_HZ}:sample_rate={}",
                a.sample_rate
            ));
            args.extend(["-map", "0:v", "-map", "1:a"].map(s));
        }
        Input::Device { .. } => {
            let picked = picked.ok_or(ArgsProblem::DeviceNotPicked)?;
            let (format, input) = match (os, &picked.video, &picked.audio) {
                (
                    Os::Windows,
                    DeviceId::Dshow {
                        alternative_name: video,
                    },
                    DeviceId::Dshow {
                        alternative_name: audio,
                    },
                ) => {
                    if video.contains(':') || audio.contains(':') {
                        return Err(ArgsProblem::DeviceIdHasColon);
                    }
                    ("dshow", format!("video={video}:audio={audio}"))
                }
                (
                    Os::MacOs,
                    DeviceId::Avfoundation { index: video },
                    DeviceId::Avfoundation { index: audio },
                ) => ("avfoundation", format!("{video}:{audio}")),
                _ => return Err(ArgsProblem::DeviceIdNotForOs),
            };
            // 機器に現場ファイルの大きさと速さを頼む。合わない機器なら FFmpeg が始まらない（推測で縮めない）
            args.extend([
                s("-f"),
                s(format),
                s("-video_size"),
                size,
                s("-framerate"),
                rate,
            ]);
            args.push(s("-i"));
            args.push(input);
            args.extend(["-map", "0:v", "-map", "0:a"].map(s));
        }
    }
    // 縦型（#40）：圧縮の前に 90° 回す。transpose の clock は時計回り、cclock は反時計回り
    // （FFmpeg 8.1.4 の doc/filters.texi の transpose）。送る大きさは入力の縦横を入れ替えたものになる
    if let Some(dir) = rotate_filter(v.rotate) {
        args.extend([s("-vf"), s(dir)]);
    }
    args.extend([s("-c:v"), s(encoder.ffmpeg_name())]);
    args.extend(encoder.options().iter().map(|o| s(o)));
    args.extend([
        s("-pix_fmt"),
        s(PIX_FMT),
        s("-b:v"),
        format!("{}k", v.bitrate_kbps),
        s("-g"),
        gop_frames(profile).to_string(),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        format!("{}k", a.bitrate_kbps),
        s("-ar"),
        a.sample_rate.to_string(),
        s("-ac"),
        a.channels.to_string(),
    ]);
    Ok(args)
}

fn check_ports(ports: &[u16]) -> Result<(), ArgsProblem> {
    if ports.is_empty() {
        return Err(ArgsProblem::NoHandoff);
    }
    if ports.contains(&0) {
        return Err(ArgsProblem::ZeroPort);
    }
    for (i, p) in ports.iter().enumerate() {
        if ports[..i].contains(p) {
            return Err(ArgsProblem::DuplicatePort);
        }
    }
    Ok(())
}

/// 送り出しの行。受け渡しの口から読み、再圧縮せずに配信先へ送る。
pub fn forward(
    output: &Output,
    key: &StreamKey,
    handoff_port: u16,
) -> Result<CommandLine, ArgsProblem> {
    if handoff_port == 0 {
        return Err(ArgsProblem::ZeroPort);
    }
    let (format, url) = match output.protocol {
        Protocol::Rtmp | Protocol::Rtmps => {
            if output.url.contains(['?', '#']) {
                return Err(ArgsProblem::RtmpUrlHasQuery);
            }
            // RTMP は「URL/キー」。キーはそのまま足す（キーに ? があれば、そのまま問い合わせになる）
            (
                "flv",
                format!("{}/{}", output.url.trim_end_matches('/'), key.expose()),
            )
        }
        Protocol::Srt => {
            if output.url.contains('#') {
                return Err(ArgsProblem::SrtUrlHasFragment);
            }
            // SRT は streamid に入れる。値はパーセントエンコードする（公式の文書に書かれた書き方）
            let joint = if output.url.contains('?') { '&' } else { '?' };
            (
                "mpegts",
                format!(
                    "{}{joint}streamid={}",
                    output.url,
                    percent_encode(key.expose())
                ),
            )
        }
    };
    let mut args = head();
    args.extend([
        s("-i"),
        format!("udp://{HANDOFF_HOST}:{handoff_port}?overrun_nonfatal=1"),
        s("-map"),
        s("0"),
        s("-c"),
        s("copy"),
        s("-f"),
        s(format),
        url,
    ]);
    Ok(CommandLine::new(args, vec![key.clone()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Audio, Fps, Monitor, Role, Video};

    fn profile(num: u32, den: u32, sec: u32) -> Profile {
        Profile {
            name: "サンプル会場A".into(),
            role: Role::Main,
            input: Input::Test,
            video: Video {
                width: 1280,
                height: 720,
                fps: Fps { num, den },
                bitrate_kbps: 3000,
                keyframe_sec: sec,
                rotate: crate::profile::Rotate::None,
            },
            audio: Audio {
                bitrate_kbps: 128,
                sample_rate: 48000,
                channels: 2,
            },
            outputs: Vec::new(),
            monitor: Monitor {
                silence_sec: 10,
                freeze_sec: 10,
                black_sec: 10,
                audio_target_lufs: -24.0,
                alarm_sound: true,
                watch: None,
            },
            pair: None,
        }
    }

    #[test]
    fn gop_is_rounded() {
        assert_eq!(gop_frames(&profile(60000, 1001, 2)), 120);
        assert_eq!(gop_frames(&profile(30000, 1001, 2)), 60);
        assert_eq!(gop_frames(&profile(30, 1, 1)), 30);
        assert_eq!(gop_frames(&profile(25, 1, 2)), 50);
        assert_eq!(gop_frames(&profile(24000, 1001, 4)), 96);
    }

    #[test]
    fn the_monitor_port_is_one_more_output_that_may_fail() {
        let p = profile(30, 1, 2);
        let enc = VideoEncoder::Nvenc;
        let line =
            capture_with_monitor(&p, Os::Windows, enc, None, &[40000, 40001], 40002).unwrap();
        let a = line.args_for_spawn();
        assert_eq!(
            a.last().unwrap(),
            "[f=mpegts:onfail=ignore]udp://127.0.0.1:40000?pkt_size=1316|\
             [f=mpegts:onfail=ignore]udp://127.0.0.1:40001?pkt_size=1316|\
             [f=mpegts:onfail=ignore]udp://127.0.0.1:40002?pkt_size=1316"
        );
        // 監視の口のほかは、監視の口のない行と同じ
        let plain = capture(&p, Os::Windows, enc, None, &[40000, 40001]).unwrap();
        let b = plain.args_for_spawn();
        assert_eq!(a[..a.len() - 1], b[..b.len() - 1]);
        assert_eq!(
            capture_with_monitor(&p, Os::Windows, enc, None, &[40000], 40000),
            Err(ArgsProblem::DuplicatePort)
        );
        assert_eq!(
            capture_with_monitor(&p, Os::Windows, enc, None, &[40000], 0),
            Err(ArgsProblem::ZeroPort)
        );
    }

    #[test]
    fn ports_are_checked() {
        let p = profile(30, 1, 2);
        let enc = VideoEncoder::Nvenc;
        assert_eq!(
            capture(&p, Os::Windows, enc, None, &[]),
            Err(ArgsProblem::NoHandoff)
        );
        assert_eq!(
            capture(&p, Os::Windows, enc, None, &[0]),
            Err(ArgsProblem::ZeroPort)
        );
        assert_eq!(
            capture(&p, Os::Windows, enc, None, &[40000, 40001, 40000]),
            Err(ArgsProblem::DuplicatePort)
        );
        assert_eq!(
            capture(&p, Os::MacOs, enc, None, &[40000]),
            Err(ArgsProblem::EncoderNotForOs)
        );
    }

    #[test]
    fn an_encoder_is_tried_on_a_short_test_signal() {
        assert_eq!(
            encoder_try(VideoEncoder::MediaFoundation).join(" "),
            "-hide_banner -nostdin -f lavfi -i testsrc2=size=1280x720:rate=30 -frames:v 30 -c:v h264_mf -pix_fmt nv12 -f null -"
        );
        assert_eq!(
            VideoEncoder::order(Os::Windows),
            [
                VideoEncoder::Nvenc,
                VideoEncoder::Qsv,
                VideoEncoder::Amf,
                VideoEncoder::MediaFoundation
            ]
        );
        assert_eq!(VideoEncoder::order(Os::MacOs), [VideoEncoder::VideoToolbox]);
        for os in [Os::Windows, Os::MacOs] {
            assert!(VideoEncoder::order(os).iter().all(|e| e.os() == os));
        }
    }
}
