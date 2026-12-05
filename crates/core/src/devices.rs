//! 入力に使える機器の一覧（#9）。同梱の FFmpeg に一覧を出させ、その出力を読む。
//!
//! - Windows（dshow）：`-list_devices` で機器を、機器ごとの `-list_options` で解像度とコマ数を出させる
//! - macOS（avfoundation）：`-list_devices` で機器を出させる。解像度とコマ数は、どの機器にもない大きさ（1x1）を
//!   頼み、FFmpeg が断るときに出す「対応している形」を読む。avfoundation には形を一覧にする設定がないため
//!
//! 読み方は固定した FFmpeg 8.1.4 のソースの文に合わせた（`libavdevice/dshow.c`、`libavdevice/avfoundation.m`、
//! `libavutil/log.c`、`fftools/ffmpeg_opt.c`）。
//!
//! 「分からない」と「ない」を分ける。FFmpeg が一覧を最後まで出したと確かめられないとき、
//! または FFmpeg が「数えられなかった」と言ったときは、空の一覧ではなく [`Listed::Unknown`] と理由を返す。
//! Windows の FFmpeg は、機器が1つもないときも「数えられなかった（または見つからなかった）」と同じ文を出すので、
//! このときも「ない」とは決めない。

use crate::ipc::{CaptureView, Refusal, StateView, Status};
use serde::{Deserialize, Serialize};

/// 一覧を取るときの FFmpeg の行の頭。ログの各行に重さ（`[info]` など）を付け、同じ行をまとめないようにする。
const HEAD: [&str; 4] = ["-hide_banner", "-nostdin", "-loglevel", "repeat+level+info"];

/// macOS で解像度とコマ数を出させるために頼む大きさ。どの機器にもない大きさにする。
pub const AVF_PROBE_SIZE: &str = "1x1";

/// 取れた一覧か、分からなかった理由。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum Listed<T> {
    Known(T),
    Unknown(Why),
}

/// 分からなかった理由。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Why {
    /// 送出の最中。一覧のために機器を開くと、送っている映像を乱すおそれがあるので取らない。
    Sending,
    /// 送出役の状態が分からない（つながっていない）。送っていないと確かめられないので取らない。
    SenderUnknown,
    /// 同梱の FFmpeg を使えない（ない、または指紋が合わない）。
    Ffmpeg { refusal: Refusal },
    /// FFmpeg を動かせなかった、または時間内に終わらなかった。
    NotRun { detail: String },
    /// この OS では一覧を取れない（Windows と macOS のほか）。
    UnsupportedOs,
    /// FFmpeg の出力が終わりまで届かなかった。
    Incomplete,
    /// FFmpeg が「数えられなかった（または見つからなかった）」と言った。機器がないときも同じ文が出る。
    NotEnumerated,
    /// 読めない行があった。
    Unreadable { line: String },
    /// FFmpeg が機器を開けなかった。`line` は FFmpeg の文。
    DeviceError { line: String },
    /// 一覧を取っているあいだに機器が変わった。
    Changed,
    /// 画面の取り込み。キャプチャ機器ではないので、解像度とコマ数を聞いていない。
    Screen,
    /// 対応する形が1つも出なかった。
    NoModes,
}

/// FFmpeg で機器を選ぶときの名前。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "via", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceId {
    /// Windows：FFmpeg の「Alternative name」。同じ名前の機器が2つあっても見分けられる。
    Dshow { alternative_name: String },
    /// macOS：FFmpeg の一覧の番号。
    Avfoundation { index: u32 },
}

/// 一覧に出た機器1つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// 画面に出す名前（Windows は FriendlyName、macOS は localizedName）。
    pub name: String,
    pub id: DeviceId,
    pub video: bool,
    pub audio: bool,
    /// macOS の画面の取り込み（`Capture screen N`）。
    pub screen: bool,
}

/// 機器の一覧（解像度とコマ数を聞く前）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listing {
    pub video: Listed<Vec<Found>>,
    pub audio: Listed<Vec<Found>>,
    /// FFmpeg が種類を読めなかった機器（Windows で `(none)` と出たもの）。使っている最中の機器もここに入りうる。
    pub unclear: Vec<Found>,
}

/// 機器が出せる形1つ。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mode {
    pub format: Format,
    /// Windows：形を出した出口（ピン）の名前。
    pub pin: Option<String>,
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: u32,
    pub max_height: u32,
    /// コマ数（1秒あたり）。FFmpeg の出した値のまま。
    /// macOS の FFmpeg は、頼んだコマ数を `max_fps` とだけ比べる（差が 0.01 未満なら合う）。
    pub min_fps: f64,
    pub max_fps: f64,
}

/// 形の中身の種類。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum Format {
    /// 圧縮していない映像の並び（`yuyv422` など）。
    PixelFormat(String),
    /// 圧縮した映像（`mjpeg` など）。
    Codec(String),
    /// FFmpeg が知らない圧縮（FFmpeg の出した 16 進の値）。
    UnknownCompression(String),
    /// FFmpeg が出さない（macOS）。
    NotShown,
}

/// 映像の機器と、その形。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VideoDevice {
    pub name: String,
    pub id: DeviceId,
    /// 同じ機器から音声も取れる（Windows で `(video, audio)` と出たもの）。
    pub also_audio: bool,
    pub screen: bool,
    pub modes: Listed<Vec<Mode>>,
}

/// 音声の機器。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AudioDevice {
    pub name: String,
    pub id: DeviceId,
}

/// 窓に渡す一覧。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Devices {
    pub video: Listed<Vec<VideoDevice>>,
    pub audio: Listed<Vec<AudioDevice>>,
    pub unclear: Vec<AudioDevice>,
}

impl Devices {
    /// どちらも分からない。
    pub fn unknown(why: Why) -> Self {
        Self {
            video: Listed::Unknown(why.clone()),
            audio: Listed::Unknown(why),
            unclear: Vec::new(),
        }
    }
}

/// 一覧を取ってよいか。送出役が「何も送っていない」と答えたときだけ取る。
/// 一覧のために機器を開くと、送っている映像を乱すおそれがあるため。`status` は送出役の最新の答え（なければ `None`）。
/// 待機のバックアップとして待っているあいだ（#18）も取らない（いつ引き継いで機器を開くか分からないため）。
/// 窓が現場を変える・試し圧縮をするかもこれで決めるので、待っているあいだは現場も変えない。
pub fn may_list(status: Option<&Status>) -> Result<(), Why> {
    let status = status.ok_or(Why::SenderUnknown)?;
    let idle = status.session.is_none()
        && status.pair.is_none()
        && status.capture == CaptureView::Stopped
        && status
            .destinations
            .iter()
            .all(|d| d.state == StateView::Stopped);
    if idle {
        Ok(())
    } else {
        Err(Why::Sending)
    }
}

fn line_with_head(tail: &[&str]) -> Vec<String> {
    HEAD.iter().chain(tail).map(|s| s.to_string()).collect()
}

/// Windows：機器の一覧を出させる行（FFmpeg に渡す引数。FFmpeg の名前は含まない）。
pub fn dshow_list_args() -> Vec<String> {
    line_with_head(&["-f", "dshow", "-list_devices", "true", "-i", "dummy"])
}

/// Windows：映像の機器1つの形を出させる行。
pub fn dshow_modes_args(alternative_name: &str) -> Vec<String> {
    let input = format!("video={alternative_name}");
    line_with_head(&["-f", "dshow", "-list_options", "true", "-i", &input])
}

/// macOS：機器の一覧を出させる行。
pub fn avf_list_args() -> Vec<String> {
    line_with_head(&["-f", "avfoundation", "-list_devices", "true", "-i", ""])
}

/// macOS：映像の機器1つの形を出させる行。どの機器にもない大きさを頼み、断られたときの一覧を読む。
/// 出力のファイルを書かないので、もし頼んだ大きさが通っても、FFmpeg は機器を開いたあとすぐに終わる。
pub fn avf_modes_args(index: u32) -> Vec<String> {
    let input = format!("{index}:none");
    line_with_head(&[
        "-f",
        "avfoundation",
        "-video_size",
        AVF_PROBE_SIZE,
        "-i",
        &input,
    ])
}

/// FFmpeg のログの重さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Info,
    Warning,
    Error,
    Other,
}

/// ログの1行から、`[dshow @ 0x…] ` のような頭と重さ（`[info] `）を外す。重さの付いていない行は読まない。
fn split(raw: &str) -> Option<(Level, &str)> {
    let mut rest = raw.trim_end_matches(['\r', '\n']);
    // 部品の名前の頭（`[名前 @ 番地] `）は0個から2個
    while let Some(inner) = rest.strip_prefix('[') {
        let end = inner.find("] ")?;
        let tag = &inner[..end];
        let after = &inner[end + 2..];
        if tag.contains(" @ ") {
            rest = after;
            continue;
        }
        let level = match tag {
            "info" => Level::Info,
            "warning" => Level::Warning,
            "error" | "fatal" | "panic" => Level::Error,
            "verbose" | "debug" | "trace" => Level::Other,
            _ => return None,
        };
        return Some((level, after));
    }
    None
}

/// FFmpeg が入力を開こうとして終わったことを示す行（`fftools/ffmpeg_opt.c`）。これが出るまでを読み終えた印にする。
fn is_end(level: Level, text: &str) -> bool {
    level == Level::Error && text.starts_with("Error opening input file ")
}

/// Windows：`-list_devices` の出力を読む。
pub fn parse_dshow_list(output: &str) -> Listing {
    let mut devices: Vec<(String, Vec<String>, Option<String>)> = Vec::new();
    let mut video_failed = false;
    let mut audio_failed = false;
    let mut system_failed = false;
    let mut ended = false;
    let mut unreadable: Option<String> = None;

    for raw in output.lines() {
        let Some((level, text)) = split(raw) else {
            continue;
        };
        match level {
            Level::Info => {
                if let Some(alt) = text
                    .strip_prefix("  Alternative name \"")
                    .and_then(|t| t.strip_suffix('"'))
                {
                    match devices.last_mut() {
                        Some((_, _, slot @ None)) => *slot = Some(alt.to_owned()),
                        _ => {
                            unreadable.get_or_insert_with(|| text.to_owned());
                        }
                    }
                } else if text.starts_with('"') {
                    match dshow_device_line(text) {
                        Some((name, types)) => {
                            if matches!(devices.last(), Some((_, _, None))) {
                                unreadable.get_or_insert_with(|| text.to_owned());
                            }
                            devices.push((name, types, None));
                        }
                        None => {
                            unreadable.get_or_insert_with(|| text.to_owned());
                        }
                    }
                }
            }
            Level::Error => {
                if is_end(level, text) {
                    ended = true;
                } else if text == "Could not enumerate video devices (or none found)." {
                    video_failed = true;
                } else if text == "Could not enumerate audio only devices (or none found)." {
                    audio_failed = true;
                } else if text == "Could not enumerate system devices." {
                    system_failed = true;
                }
            }
            Level::Warning | Level::Other => {}
        }
    }

    if !ended {
        return Listing::unknown(Why::Incomplete);
    }
    if let Some(line) = unreadable {
        return Listing::unknown(Why::Unreadable { line });
    }
    if system_failed {
        return Listing::unknown(Why::NotEnumerated);
    }
    let mut found = Vec::new();
    for (name, types, alt) in devices {
        let Some(alternative_name) = alt else {
            return Listing::unknown(Why::Unreadable { line: name });
        };
        found.push(Found {
            name,
            id: DeviceId::Dshow { alternative_name },
            video: types.iter().any(|t| t == "video"),
            audio: types.iter().any(|t| t == "audio"),
            screen: false,
        });
    }
    let pick = |want: fn(&Found) -> bool| found.iter().filter(|f| want(f)).cloned().collect();
    Listing {
        video: if video_failed {
            Listed::Unknown(Why::NotEnumerated)
        } else {
            Listed::Known(pick(|f| f.video))
        },
        // 音声は、音声の機器のほかに、映像の機器が持つ音声からも選べる（FFmpeg は両方を探す）。
        // どちらかを数えられなかったときは、抜けがありうるので分からないとする
        audio: if video_failed || audio_failed {
            Listed::Unknown(Why::NotEnumerated)
        } else {
            Listed::Known(pick(|f| f.audio))
        },
        unclear: pick(|f| !f.video && !f.audio),
    }
}

/// `"名前" (video, audio)` を名前と種類に分ける。種類が `none` なら空。
fn dshow_device_line(text: &str) -> Option<(String, Vec<String>)> {
    let at = text.rfind("\" (")?;
    let name = text.get(1..at)?;
    let types = text.get(at + 3..)?.strip_suffix(')')?;
    if name.is_empty() {
        return None;
    }
    let types = if types == "none" {
        Vec::new()
    } else {
        types.split(", ").map(str::to_owned).collect()
    };
    Some((name.to_owned(), types))
}

/// Windows：`-list_options` の出力を読む。
pub fn parse_dshow_modes(output: &str) -> Listed<Vec<Mode>> {
    let mut header = false;
    let mut ended = false;
    let mut pin: Option<String> = None;
    let mut modes = Vec::new();
    let mut first_problem: Option<String> = None;

    for raw in output.lines() {
        let Some((level, text)) = split(raw) else {
            continue;
        };
        match level {
            Level::Info => {
                if text == "DirectShow video device options (from video devices)" {
                    header = true;
                } else if let Some(rest) = text.strip_prefix(" Pin \"") {
                    match rest.find("\" (alternative pin name \"") {
                        Some(at) => pin = Some(rest[..at].to_owned()),
                        None => return Listed::Unknown(Why::Unreadable { line: text.into() }),
                    }
                } else if header
                    && (text.starts_with("  pixel_format=")
                        || text.starts_with("  vcodec=")
                        || text.starts_with("  unknown compression type "))
                {
                    match dshow_mode_line(text, pin.clone()) {
                        Some(m) => modes.push(m),
                        None => return Listed::Unknown(Why::Unreadable { line: text.into() }),
                    }
                }
            }
            Level::Error => {
                if is_end(level, text) {
                    ended = true;
                } else {
                    first_problem.get_or_insert_with(|| text.to_owned());
                }
            }
            Level::Warning | Level::Other => {}
        }
    }

    if !ended {
        return Listed::Unknown(Why::Incomplete);
    }
    if !header {
        return Listed::Unknown(match first_problem {
            Some(line) => Why::DeviceError { line },
            None => Why::Incomplete,
        });
    }
    if modes.is_empty() {
        return Listed::Unknown(Why::NoModes);
    }
    Listed::Known(modes)
}

/// `  pixel_format=yuyv422  min s=1920x1080 fps=5 max s=1920x1080 fps=60 (…)` を読む。
fn dshow_mode_line(text: &str, pin: Option<String>) -> Option<Mode> {
    let at = text.find("  min s=")?;
    let head = text[..at].trim_start();
    let format = if let Some(v) = head.strip_prefix("pixel_format=") {
        Format::PixelFormat(v.to_owned())
    } else if let Some(v) = head.strip_prefix("vcodec=") {
        Format::Codec(v.to_owned())
    } else {
        Format::UnknownCompression(head.strip_prefix("unknown compression type ")?.to_owned())
    };
    let mut words = text[at + "  min s=".len()..].split(' ');
    let (min_width, min_height) = size(words.next()?)?;
    let min_fps = fps(words.next()?.strip_prefix("fps=")?)?;
    if words.next()? != "max" {
        return None;
    }
    let (max_width, max_height) = size(words.next()?.strip_prefix("s=")?)?;
    // 色の情報が続くことがある（` (tv, …)`、または間を空けずに `(left)`）
    let last = words.next()?.strip_prefix("fps=")?;
    let max_fps = fps(last.split('(').next()?)?;
    Some(Mode {
        format,
        pin,
        min_width,
        min_height,
        max_width,
        max_height,
        min_fps,
        max_fps,
    })
}

fn size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn fps(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// macOS：`-list_devices` の出力を読む。macOS の FFmpeg は数えられないときの文を持たないので、
/// 見出しが2つとも出て、最後まで届いたときの空の一覧は「ない」とする。
pub fn parse_avf_list(output: &str) -> Listing {
    #[derive(PartialEq)]
    enum Section {
        None,
        Video,
        Audio,
    }
    let mut section = Section::None;
    let mut video = Vec::new();
    let mut audio = Vec::new();
    let mut saw_video = false;
    let mut saw_audio = false;
    let mut ended = false;

    for raw in output.lines() {
        let Some((level, text)) = split(raw) else {
            continue;
        };
        match level {
            Level::Info => {
                if text == "AVFoundation video devices:" && !saw_video && !saw_audio {
                    saw_video = true;
                    section = Section::Video;
                } else if text == "AVFoundation audio devices:" && saw_video && !saw_audio {
                    saw_audio = true;
                    section = Section::Audio;
                } else if section != Section::None && text.starts_with('[') {
                    let Some((index, name)) = avf_device_line(text) else {
                        return Listing::unknown(Why::Unreadable { line: text.into() });
                    };
                    let id = DeviceId::Avfoundation { index };
                    if section == Section::Video {
                        let screen = name.strip_prefix("Capture screen ").is_some_and(|n| {
                            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                        });
                        video.push(Found {
                            name,
                            id,
                            video: true,
                            audio: false,
                            screen,
                        });
                    } else {
                        audio.push(Found {
                            name,
                            id,
                            video: false,
                            audio: true,
                            screen: false,
                        });
                    }
                }
            }
            Level::Error => {
                if is_end(level, text) {
                    ended = true;
                    section = Section::None;
                }
            }
            Level::Warning | Level::Other => {}
        }
    }
    if !ended || !saw_video || !saw_audio {
        return Listing::unknown(Why::Incomplete);
    }
    Listing {
        video: Listed::Known(video),
        audio: Listed::Known(audio),
        unclear: Vec::new(),
    }
}

/// `[0] 名前` を番号と名前に分ける。
fn avf_device_line(text: &str) -> Option<(u32, String)> {
    let (n, name) = text.strip_prefix('[')?.split_once("] ")?;
    if name.is_empty() {
        return None;
    }
    Some((n.parse().ok()?, name.to_owned()))
}

/// macOS：どの機器にもない大きさを頼んだときの出力から、対応している形を読む。
pub fn parse_avf_modes(output: &str) -> Listed<Vec<Mode>> {
    let mut in_modes = false;
    let mut ended = false;
    let mut modes = Vec::new();
    let mut first_problem: Option<String> = None;
    let refused_size = format!(
        "Selected video size ({}) is not supported by the device.",
        AVF_PROBE_SIZE
    );

    for raw in output.lines() {
        let Some((level, text)) = split(raw) else {
            continue;
        };
        if level != Level::Error {
            continue;
        }
        if is_end(level, text) {
            ended = true;
            in_modes = false;
        } else if text == "Supported modes:" && first_problem.as_deref() == Some(&refused_size) {
            in_modes = true;
        } else if in_modes && text.starts_with("  ") {
            match avf_mode_line(text) {
                Some(m) => modes.push(m),
                None => return Listed::Unknown(Why::Unreadable { line: text.into() }),
            }
        } else {
            in_modes = false;
            first_problem.get_or_insert_with(|| text.to_owned());
        }
    }

    if !ended {
        return Listed::Unknown(Why::Incomplete);
    }
    match first_problem {
        Some(line) if line != refused_size => Listed::Unknown(Why::DeviceError { line }),
        None => Listed::Unknown(Why::Incomplete),
        Some(_) if modes.is_empty() => Listed::Unknown(Why::NoModes),
        Some(_) => Listed::Known(modes),
    }
}

/// `  1920x1080@[1.000000 30.000000]fps` を読む。
fn avf_mode_line(text: &str) -> Option<Mode> {
    let (dims, rest) = text.trim_start().split_once("@[")?;
    let (width, height) = size(dims)?;
    let (lo, hi) = rest.strip_suffix("]fps")?.split_once(' ')?;
    Some(Mode {
        format: Format::NotShown,
        pin: None,
        min_width: width,
        min_height: height,
        max_width: width,
        max_height: height,
        min_fps: fps(lo)?,
        max_fps: fps(hi)?,
    })
}

impl Listing {
    /// どちらも分からない。
    pub fn unknown(why: Why) -> Self {
        Self {
            video: Listed::Unknown(why.clone()),
            audio: Listed::Unknown(why),
            unclear: Vec::new(),
        }
    }

    /// 映像の機器ごとに形を聞いて、窓に渡す一覧にする。画面の取り込みには聞かない。
    pub fn with_modes(&self, mut modes: impl FnMut(&Found) -> Listed<Vec<Mode>>) -> Devices {
        let audio_device = |f: &Found| AudioDevice {
            name: f.name.clone(),
            id: f.id.clone(),
        };
        Devices {
            video: match &self.video {
                Listed::Known(list) => Listed::Known(
                    list.iter()
                        .map(|f| VideoDevice {
                            name: f.name.clone(),
                            id: f.id.clone(),
                            also_audio: f.audio,
                            screen: f.screen,
                            modes: if f.screen {
                                Listed::Unknown(Why::Screen)
                            } else {
                                modes(f)
                            },
                        })
                        .collect(),
                ),
                Listed::Unknown(why) => Listed::Unknown(why.clone()),
            },
            audio: match &self.audio {
                Listed::Known(list) => Listed::Known(list.iter().map(audio_device).collect()),
                Listed::Unknown(why) => Listed::Unknown(why.clone()),
            },
            unclear: self.unclear.iter().map(audio_device).collect(),
        }
    }
}

/// macOS では機器を番号で開くので、形を聞く前と後の一覧が同じときだけ、その一覧を使う。
pub fn settle(devices: Devices, before: &Listing, after: &Listing) -> Devices {
    if before == after {
        devices
    } else {
        Devices::unknown(Why::Changed)
    }
}
