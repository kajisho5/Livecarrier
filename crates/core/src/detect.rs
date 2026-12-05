//! 送られた映像（戻りの映像）の監視と判定（イシュー #15、設計書 8.2）。
//!
//! 窓が同梱の FFmpeg で戻りの URL を読み、1 秒に 1 枚の画像を標準出力に、判定に使う値を標準エラーに書く。
//! ここでは、その行の組み立て（[`line`]）、標準エラーの行の読み取り（[`signal_of`]）、
//! 時間に沿った判定（[`Detector`]）を受け持つ。秒数は現場ファイルの `monitor` から取る。
//!
//! - 受け取れない：最初の画像が [`START_WAIT`] のあいだに届かない、または最後の画像から [`RECEIVE_GAP`] より長く届かない
//! - 静止：`freezedetect`（1 秒で検出）が静止を知らせてから、現場ファイルの `freeze_sec` 続いた
//! - 真っ黒：`blackdetect` が黒の始まりを知らせてから、`black_sec` 続いた
//! - 無音：左右とも [`SILENCE_DB`] 以下の音（`-inf` を含む）が `silence_sec` 続いた。音の値が `silence_sec` 届かないときも無音とする
//! - 片側だけ無音：片方だけが `silence_sec` 小さいまま（音が 2 チャンネルのときだけ判定する）
//!
//! 受け取れないあいだは、ほかの判定を出さない（古い値で判定しない）。画像が [`AUDIO_NEEDS_PICTURE`] より長く届いていないあいだは、音の判定もしない。
//! 根拠：FFmpeg 8.1.4 の `libavfilter/vf_freezedetect.c`（静止の始まりと終わりを `lavfi.freezedetect.freeze_start: 秒` の形で
//! 情報の段に書く）、`vf_blackdetect.c`（黒の始まりと終わりをコマの付帯情報 `lavfi.black_start`・`lavfi.black_end` に入れる。
//! `metadata=mode=print` で `キー=値` の形で書き出す）、`doc/filters.texi`（astats、ametadata、metadata、fps、scale、split）。

use crate::monitor::{level_of, IMAGE_STALE, IMAGE_WIDTH, LEVEL_SAMPLES};
use crate::plan::enabled_outputs;
use crate::profile::{Monitor, Profile};
use crate::redact::CommandLine;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 監視を始めてから、最初の画像を待つ長さ。HLS は最初の区切りが届くまで時間がかかるため長めにとる。
pub const START_WAIT: Duration = Duration::from_secs(30);
/// 最後の画像からこれより長く届かなければ「受け取れない」。
pub const RECEIVE_GAP: Duration = Duration::from_secs(15);
/// 最後の画像からこれより長く届いていなければ、音の判定をしない（届くのが止まっただけの音の途切れを無音と言わない）。
pub const AUDIO_NEEDS_PICTURE: Duration = Duration::from_secs(3);
/// この値以下の音（ピーク、dBFS）を無音とみなす。音のない `-inf` は [`level_of`] がこの値に読む。FFmpeg の silencedetect の既定（-60 dB）と同じ。
pub const SILENCE_DB: f32 = -60.0;
/// `freezedetect` に渡す長さ（秒）。知らせが来た時点で、この長さだけ前から静止している。
pub const FREEZE_NOTICE_SEC: u32 = 1;
/// 判定に使うコマの速さ（静止・黒）。小さくしてから見る。
const DETECT_FPS: u32 = 5;

/// 判定に使う秒数（現場ファイルの `monitor`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub silence: Duration,
    pub freeze: Duration,
    pub black: Duration,
}

impl From<&Monitor> for Settings {
    fn from(m: &Monitor) -> Self {
        Self {
            silence: Duration::from_secs(u64::from(m.silence_sec)),
            freeze: Duration::from_secs(u64::from(m.freeze_sec)),
            black: Duration::from_secs(u64::from(m.black_sec)),
        }
    }
}

/// 戻りの映像を読む行。画像は標準出力に JPEG（幅 480 px、1 秒に 1 枚）、判定に使う値は標準エラーに書く。
/// HLS（`http`・`https`）は区切りごとにまとめて届くので、`-re` で実時間に合わせて読む（届いた時刻で判定するため）。
/// URL にはキーや合言葉が入ることがあるので、記録に出すときは伏せる（`CommandLine::redacted`）。
pub fn line(url: &str) -> CommandLine {
    let s = str::to_owned;
    let mut args = vec![
        s("-hide_banner"),
        s("-nostats"),
        s("-nostdin"),
        // freezedetect と metadata・ametadata の print は情報の段で書く
        s("-loglevel"),
        s("info"),
    ];
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        args.push(s("-re"));
    }
    let levels = [1, 2]
        .iter()
        .map(|ch| format!("ametadata=mode=print:key=lavfi.astats.{ch}.Peak_level"))
        .collect::<Vec<_>>()
        .join(",");
    args.extend([
        s("-i"),
        url.to_owned(),
        s("-filter_complex"),
        format!(
            "[0:v:0]fps={DETECT_FPS},scale={IMAGE_WIDTH}:-2,split=2[s][d];[s]fps=1[img];\
             [d]blackdetect=d=0,freezedetect=n=-60dB:d={FREEZE_NOTICE_SEC},\
             metadata=mode=print:key=lavfi.black_start,metadata=mode=print:key=lavfi.black_end[det]"
        ),
        s("-map"),
        s("[img]"),
        s("-c:v"),
        s("mjpeg"),
        s("-q:v"),
        s("5"),
        s("-f"),
        s("image2pipe"),
        s("pipe:1"),
        s("-map"),
        s("[det]"),
        s("-f"),
        s("null"),
        s("-"),
        // 音のない戻りでも止まらないよう、音は「あれば」使う（ないときは無音と判定する）
        s("-map"),
        s("0:a:0?"),
        s("-af"),
        format!("asetnsamples=n={LEVEL_SAMPLES},astats=metadata=1:reset=1,{levels}"),
        s("-f"),
        s("null"),
        s("-"),
    ]);
    CommandLine::new(args, Vec::new())
}

/// 標準エラーの1行から読み取ったもの。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Signal {
    /// 左右の音量（チャンネルは 1 が左、2 が右）。
    Level {
        channel: u8,
        db: f32,
    },
    BlackStart,
    BlackEnd,
    FreezeStart,
    FreezeEnd,
}

/// 標準エラーの1行を読む。判定に使わない行は `None`。
pub fn signal_of(line: &str) -> Option<Signal> {
    if let Some((channel, db)) = level_of(line) {
        return Some(Signal::Level { channel, db });
    }
    // metadata の print（`lavfi.black_start=1.2`）。blackdetect が最後に書くまとめの行（`black_start:0 black_end:...`）は読まない
    if line.contains("lavfi.black_start=") {
        return Some(Signal::BlackStart);
    }
    if line.contains("lavfi.black_end=") {
        return Some(Signal::BlackEnd);
    }
    // freezedetect の知らせ（`lavfi.freezedetect.freeze_start: 1.2`）
    if line.contains("lavfi.freezedetect.freeze_start:") {
        return Some(Signal::FreezeStart);
    }
    if line.contains("lavfi.freezedetect.freeze_end:") {
        return Some(Signal::FreezeEnd);
    }
    None
}

/// 判定の1つ。`seconds` は続いている秒数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Finding {
    /// 受け取れない。
    NotReceiving { seconds: u64 },
    /// 映像が止まっている。
    Frozen { seconds: u64 },
    /// 真っ黒。
    Black { seconds: u64 },
    /// 無音（左右とも、または音が届かない）。
    Silent { seconds: u64 },
    /// 片側だけ無音。
    OneSideSilent { side: Side, seconds: u64 },
}

/// 左右。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// 時間に沿って判定する。時刻は呼び出し側の時計（窓が始めてからの長さなど）で渡す。
/// 監視の処理を起動し直しても、同じ戻りを見ているあいだは作り直さない（届かない時間を数え続けるため）。
#[derive(Debug, Clone)]
pub struct Detector {
    settings: Settings,
    started: Duration,
    last_image: Option<Duration>,
    black_since: Option<Duration>,
    frozen_since: Option<Duration>,
    /// チャンネルごとに、小さい音が始まった時刻。
    quiet_since: [Option<Duration>; 2],
    /// チャンネルごとの、最後に音の値が届いた時刻。
    level_at: [Option<Duration>; 2],
    /// 音の値が最後に届いた時刻（どちらのチャンネルでも）。音が届かない無音を数えるため。
    any_level_at: Option<Duration>,
}

impl Detector {
    pub fn new(settings: Settings, now: Duration) -> Self {
        Self {
            settings,
            started: now,
            last_image: None,
            black_since: None,
            frozen_since: None,
            quiet_since: [None; 2],
            level_at: [None; 2],
            any_level_at: None,
        }
    }

    /// 画像が届いた。
    pub fn image(&mut self, now: Duration) {
        self.last_image = Some(now);
    }

    /// 監視の処理を起動し直した。静止・黒の続きは新しい処理では分からないので、始めから数え直す。
    /// 届かない時間と音の時間は数え続ける。
    pub fn restarted(&mut self) {
        self.black_since = None;
        self.frozen_since = None;
    }

    /// 標準エラーから読んだ値。
    pub fn signal(&mut self, s: Signal, now: Duration) {
        match s {
            Signal::Level { channel, db } => {
                let i = usize::from(channel.clamp(1, 2) - 1);
                self.level_at[i] = Some(now);
                self.any_level_at = Some(now);
                if db <= SILENCE_DB {
                    self.quiet_since[i].get_or_insert(now);
                } else {
                    self.quiet_since[i] = None;
                }
            }
            Signal::BlackStart => {
                self.black_since.get_or_insert(now);
            }
            Signal::BlackEnd => self.black_since = None,
            Signal::FreezeStart => {
                self.frozen_since.get_or_insert(
                    now.saturating_sub(Duration::from_secs(u64::from(FREEZE_NOTICE_SEC))),
                );
            }
            Signal::FreezeEnd => self.frozen_since = None,
        }
    }

    /// 画像がまだなく、待っている途中か（「受け取りを始めています」）。
    pub fn starting(&self, now: Duration) -> bool {
        self.last_image.is_none() && now.saturating_sub(self.started) < START_WAIT
    }

    /// いまの判定。重い順（受け取れない、静止、真っ黒、無音、片側だけ無音）に並べる。何もなければ空。
    pub fn findings(&self, now: Duration) -> Vec<Finding> {
        let secs = |since: Duration| now.saturating_sub(since).as_secs();
        let lasted = |since: Option<Duration>, limit: Duration| {
            since.filter(|s| now.saturating_sub(*s) >= limit)
        };
        // 受け取れない
        match self.last_image {
            None if !self.starting(now) => {
                return vec![Finding::NotReceiving {
                    seconds: secs(self.started),
                }]
            }
            None => return Vec::new(),
            Some(at) if now.saturating_sub(at) > RECEIVE_GAP => {
                return vec![Finding::NotReceiving { seconds: secs(at) }]
            }
            Some(_) => {}
        }
        let mut out = Vec::new();
        if let Some(s) = lasted(self.frozen_since, self.settings.freeze) {
            out.push(Finding::Frozen { seconds: secs(s) });
        }
        if let Some(s) = lasted(self.black_since, self.settings.black) {
            out.push(Finding::Black { seconds: secs(s) });
        }
        if self
            .last_image
            .is_some_and(|at| now.saturating_sub(at) <= AUDIO_NEEDS_PICTURE)
        {
            out.extend(self.audio(now));
        }
        out
    }

    fn audio(&self, now: Duration) -> Option<Finding> {
        let limit = self.settings.silence;
        let secs = |since: Duration| now.saturating_sub(since).as_secs();
        // 音の値が届かない（音のない戻り、または止まった）
        let audio_from = self.any_level_at.unwrap_or(self.started);
        if now.saturating_sub(audio_from) >= limit {
            return Some(Finding::Silent {
                seconds: secs(audio_from),
            });
        }
        let quiet = |i: usize| {
            self.quiet_since[i]
                .filter(|s| now.saturating_sub(*s) >= limit)
                .map(secs)
        };
        // 右の値が届いていなければ 1 チャンネルの音。片側の判定はしない
        let stereo = self.level_at[1].is_some_and(|at| now.saturating_sub(at) < limit);
        match (quiet(0), stereo.then(|| quiet(1)).flatten()) {
            (Some(l), Some(r)) => Some(Finding::Silent { seconds: l.min(r) }),
            (Some(l), None) if !stereo => Some(Finding::Silent { seconds: l }),
            (Some(l), None) => Some(Finding::OneSideSilent {
                side: Side::Left,
                seconds: l,
            }),
            (None, Some(r)) => Some(Finding::OneSideSilent {
                side: Side::Right,
                seconds: r,
            }),
            (None, None) => None,
        }
    }
}

/// 戻りを見る配信先（画面の「戻り」の見出しと同じ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: String,
    pub label: String,
    pub settings: Settings,
}

/// 戻りを見る配信先。
/// - `monitor.watch` があれば、その配信先。使わない配信先か、戻りの URL がなければ `None`（ほかの配信先に替えない）
/// - なければ、「使う」配信先のうち戻りの URL がある最初のもの。どれにもなければ `None`
///
/// `None` のとき、画面は「未設定」と出す。
pub fn target(p: &Profile) -> Option<Target> {
    let outputs = enabled_outputs(p);
    let chosen = match &p.monitor.watch {
        Some(id) => outputs.into_iter().find(|o| &o.id == id)?,
        None => outputs.into_iter().find(|o| o.return_url.is_some())?,
    };
    chosen.return_url.as_ref().map(|url| Target {
        url: url.clone(),
        label: chosen.label.clone(),
        settings: Settings::from(&p.monitor),
    })
}

/// 戻りの映像の枠に出すもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// 見ていない（送っていない、または戻りの URL がない）。
    Off,
    /// 受け取りを始めたところで、まだ画像がない（[`START_WAIT`] まで）。
    Starting,
    /// 見ている。判定（[`Detector::findings`]）を出す。
    Watching,
    /// 監視の処理を起動できない（同梱の FFmpeg の指紋が合わない、起動に失敗している）。何も確かめられない。
    Stopped,
}

/// 枠に出すものを決めるのに使うこと。
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    /// 見るべきか（送出の最中で、戻りの URL がある）。
    pub wanted: bool,
    /// 監視の処理を起動できているか（指紋が合い、起動に失敗していない）。
    /// 戻りが届かずに FFmpeg が終わって起動し直しているあいだは、起動できていると数える（判定が「受け取れない」を出す）。
    pub can_run: bool,
    /// 最初の画像を待っているところか（[`Detector::starting`]）。
    pub starting: bool,
    /// 最後の画像からの長さ。まだなければ `None`。
    pub image_age: Option<Duration>,
}

/// 枠に出すもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub state: State,
    /// 画像を出すか。[`IMAGE_STALE`] より古い画像は出さない。
    pub image: bool,
}

/// 枠に出すものを決める。
pub fn view(f: Facts) -> Shown {
    let state = if !f.wanted {
        State::Off
    } else if !f.can_run {
        State::Stopped
    } else if f.starting {
        State::Starting
    } else {
        State::Watching
    };
    Shown {
        state,
        image: state == State::Watching && f.image_age.is_some_and(|a| a <= IMAGE_STALE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn settings() -> Settings {
        Settings {
            silence: at(10),
            freeze: at(10),
            black: at(10),
        }
    }

    /// 0 秒に始め、`until` 秒まで 1 秒ごとに画像と左右の音（`left`・`right` dB）が届く。
    fn fed(until: u64, left: f32, right: f32) -> Detector {
        let mut d = Detector::new(settings(), at(0));
        for t in 1..=until {
            d.image(at(t));
            d.signal(
                Signal::Level {
                    channel: 1,
                    db: left,
                },
                at(t),
            );
            d.signal(
                Signal::Level {
                    channel: 2,
                    db: right,
                },
                at(t),
            );
        }
        d
    }

    #[test]
    fn the_line_reads_the_return_and_waits_for_hls() {
        let hls = line("https://cdn.example.invalid/live/a.m3u8");
        let a = hls.args_for_spawn();
        assert!(a.contains(&"-re".to_owned()));
        assert!(a.contains(&"0:a:0?".to_owned()));
        assert!(a.iter().any(|x| x.contains("freezedetect=n=-60dB:d=1")));
        assert!(a.iter().any(|x| x.contains("blackdetect=d=0")));
        let srt = line("srt://return.example.invalid:9000");
        assert!(!srt.args_for_spawn().contains(&"-re".to_owned()));
        // URL の合言葉は記録に出さない
        let secret = line("srt://return.example.invalid:9000?passphrase=fictional-pass-1234");
        assert!(!secret.redacted().as_str().contains("fictional-pass-1234"));
    }

    #[test]
    fn lines_from_ffmpeg_are_read() {
        assert_eq!(
            signal_of("[Parsed_metadata_6 @ 0x0] lavfi.black_start=0"),
            Some(Signal::BlackStart)
        );
        assert_eq!(
            signal_of("[Parsed_metadata_7 @ 0x0] lavfi.black_end=5.6"),
            Some(Signal::BlackEnd)
        );
        assert_eq!(
            signal_of("[freezedetect @ 0x0] lavfi.freezedetect.freeze_start: 0"),
            Some(Signal::FreezeStart)
        );
        assert_eq!(
            signal_of("[freezedetect @ 0x0] lavfi.freezedetect.freeze_end: 12.4"),
            Some(Signal::FreezeEnd)
        );
        assert_eq!(
            signal_of("[Parsed_ametadata_3 @ 0x0] lavfi.astats.2.Peak_level=-inf"),
            Some(Signal::Level {
                channel: 2,
                db: crate::monitor::LEVEL_FLOOR_DB
            })
        );
        // まとめの行と、ほかの値は読まない
        assert_eq!(
            signal_of("[blackdetect @ 0x0] black_start:0 black_end:5.6 black_duration:5.6"),
            None
        );
        assert_eq!(
            signal_of("[freezedetect @ 0x0] lavfi.freezedetect.freeze_duration: 3"),
            None
        );
        assert_eq!(signal_of("frame:3    pts:3    pts_time:0.6"), None);
    }

    #[test]
    fn nothing_is_judged_while_waiting_for_the_first_picture() {
        let d = Detector::new(settings(), at(0));
        assert!(d.starting(at(29)));
        assert_eq!(d.findings(at(29)), vec![]);
        assert!(!d.starting(at(30)));
        assert_eq!(
            d.findings(at(30)),
            vec![Finding::NotReceiving { seconds: 30 }]
        );
    }

    #[test]
    fn pictures_that_stop_coming_are_not_received() {
        let d = fed(20, -18.0, -18.0);
        assert_eq!(d.findings(at(20)), vec![]);
        // 届くのが止まっただけで、無音とは言わない
        assert_eq!(d.findings(at(35)), vec![]);
        // 受け取れないあいだは、音が届かないことを無音とは言わない
        assert_eq!(
            d.findings(at(36)),
            vec![Finding::NotReceiving { seconds: 16 }]
        );
    }

    #[test]
    fn a_frozen_picture_counts_from_one_second_before_the_notice() {
        let mut d = fed(30, -18.0, -18.0);
        d.signal(Signal::FreezeStart, at(20));
        assert_eq!(d.findings(at(28)), vec![]);
        assert_eq!(d.findings(at(29)), vec![Finding::Frozen { seconds: 10 }]);
        d.signal(Signal::FreezeEnd, at(30));
        assert_eq!(d.findings(at(30)), vec![]);
    }

    #[test]
    fn black_counts_from_its_start() {
        let mut d = fed(30, -18.0, -18.0);
        d.signal(Signal::BlackStart, at(15));
        assert_eq!(d.findings(at(24)), vec![]);
        assert_eq!(d.findings(at(25)), vec![Finding::Black { seconds: 10 }]);
        d.signal(Signal::BlackEnd, at(26));
        assert_eq!(d.findings(at(26)), vec![]);
    }

    #[test]
    fn quiet_on_both_sides_is_silent() {
        let d = fed(30, -80.0, -70.0);
        assert_eq!(d.findings(at(30)), vec![Finding::Silent { seconds: 29 }]);
        let short = fed(10, -80.0, -80.0);
        assert_eq!(short.findings(at(10)), vec![]);
    }

    #[test]
    fn quiet_on_one_side_is_named() {
        let left = fed(30, -18.0, -90.0);
        assert_eq!(
            left.findings(at(30)),
            vec![Finding::OneSideSilent {
                side: Side::Right,
                seconds: 29
            }]
        );
        let right = fed(30, -90.0, -18.0);
        assert_eq!(
            right.findings(at(30)),
            vec![Finding::OneSideSilent {
                side: Side::Left,
                seconds: 29
            }]
        );
    }

    #[test]
    fn a_return_without_sound_is_silent() {
        let mut d = Detector::new(settings(), at(0));
        for t in 1..=12 {
            d.image(at(t));
        }
        assert_eq!(d.findings(at(12)), vec![Finding::Silent { seconds: 12 }]);
    }

    #[test]
    fn one_channel_sound_is_not_judged_by_side() {
        let mut d = Detector::new(settings(), at(0));
        for t in 1..=20 {
            d.image(at(t));
            d.signal(
                Signal::Level {
                    channel: 1,
                    db: -18.0,
                },
                at(t),
            );
        }
        assert_eq!(d.findings(at(20)), vec![]);
        for t in 21..=32 {
            d.image(at(t));
            d.signal(
                Signal::Level {
                    channel: 1,
                    db: -90.0,
                },
                at(t),
            );
        }
        assert_eq!(d.findings(at(32)), vec![Finding::Silent { seconds: 11 }]);
    }

    #[test]
    fn several_findings_are_listed_heaviest_first() {
        let mut d = fed(40, -90.0, -90.0);
        d.signal(Signal::BlackStart, at(20));
        d.signal(Signal::FreezeStart, at(20));
        assert_eq!(
            d.findings(at(40)),
            vec![
                Finding::Frozen { seconds: 21 },
                Finding::Black { seconds: 20 },
                Finding::Silent { seconds: 39 }
            ]
        );
    }

    #[test]
    fn a_restart_forgets_freeze_and_black_but_not_the_gap() {
        let mut d = fed(20, -18.0, -18.0);
        d.signal(Signal::FreezeStart, at(5));
        d.restarted();
        assert_eq!(d.findings(at(20)), vec![]);
        assert_eq!(
            d.findings(at(40)),
            vec![Finding::NotReceiving { seconds: 20 }]
        );
    }

    const PROFILE: &str = r#"{
      "format": 1,
      "name": "サンプル会場A",
      "role": "main",
      "input": { "kind": "device", "video": "Delta Capture 4K", "audio": "Nimbus Audio 8" },
      "video": { "width": 1920, "height": 1080, "fps": "60000/1001", "bitrate_kbps": 6000, "keyframe_sec": 2 },
      "audio": { "bitrate_kbps": 160, "sample_rate": 48000, "channels": 2 },
      "outputs": [
        { "id": "a", "slot": "main", "label": "Example Live", "protocol": "srt", "url": "srt://ingest.example.invalid:9000", "key_ref": "a", "enabled": true, "return_url": null },
        { "id": "b", "slot": "backup", "label": "Example Live B", "protocol": "rtmps", "url": "rtmps://backup.example.invalid/live", "key_ref": "b", "enabled": true, "return_url": null },
        { "id": "c", "slot": "extra", "label": "Demo Stream", "protocol": "rtmp", "url": "rtmp://demo.example.invalid/live", "key_ref": "c", "enabled": true, "return_url": null }
      ],
      "monitor": { "silence_sec": 12, "freeze_sec": 8, "black_sec": 6, "audio_target_lufs": -24, "alarm_sound": true }
    }"#;

    fn facts(wanted: bool, can_run: bool, starting: bool, image_age: Option<u64>) -> Facts {
        Facts {
            wanted,
            can_run,
            starting,
            image_age: image_age.map(at),
        }
    }

    #[test]
    fn the_frame_says_off_stopped_starting_or_watching() {
        let v = |f| view(f);
        assert_eq!(
            v(facts(false, true, false, Some(0))),
            Shown {
                state: State::Off,
                image: false
            }
        );
        assert_eq!(
            v(facts(true, false, false, Some(0))),
            Shown {
                state: State::Stopped,
                image: false
            }
        );
        assert_eq!(
            v(facts(true, true, true, None)),
            Shown {
                state: State::Starting,
                image: false
            }
        );
        assert_eq!(
            v(facts(true, true, false, Some(1))),
            Shown {
                state: State::Watching,
                image: true
            }
        );
        // 古い画像は出さない（判定は出す）
        assert_eq!(
            v(facts(true, true, false, Some(4))),
            Shown {
                state: State::Watching,
                image: false
            }
        );
        assert_eq!(
            v(facts(true, true, false, None)),
            Shown {
                state: State::Watching,
                image: false
            }
        );
    }

    #[test]
    fn the_target_is_the_first_enabled_output_with_a_return_url() {
        let mut p = crate::profile::read(PROFILE).expect("the sample profile is valid");
        assert_eq!(target(&p), None);
        p.outputs[1].return_url = Some("https://cdn.example.invalid/live/b.m3u8".into());
        p.outputs[2].return_url = Some("srt://return.example.invalid:9000".into());
        let t = target(&p).expect("a return url is set");
        assert_eq!(t.url, "https://cdn.example.invalid/live/b.m3u8");
        assert_eq!(t.label, p.outputs[1].label);
        assert_eq!(t.settings, Settings::from(&p.monitor));
        p.outputs[1].enabled = false;
        assert_eq!(
            target(&p).map(|t| t.url),
            Some("srt://return.example.invalid:9000".into())
        );
    }

    /// 見る配信先を選んだら、その配信先だけを見る。見られないときはほかに替えない（#16）。
    #[test]
    fn a_chosen_output_is_watched_and_never_swapped_for_another() {
        let mut p = crate::profile::read(PROFILE).expect("the sample profile is valid");
        p.outputs[1].return_url = Some("https://cdn.example.invalid/live/b.m3u8".into());
        p.outputs[2].return_url = Some("srt://return.example.invalid:9000".into());
        p.monitor.watch = Some("c".into());
        assert_eq!(target(&p).map(|t| t.label), Some("Demo Stream".into()));
        // 選んだ配信先に戻りの URL がない
        p.monitor.watch = Some("a".into());
        assert_eq!(target(&p), None);
        // 選んだ配信先を使わない
        p.monitor.watch = Some("c".into());
        p.outputs[2].enabled = false;
        assert_eq!(target(&p), None);
    }
}
