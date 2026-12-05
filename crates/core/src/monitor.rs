//! 送っている映像の監視（イシュー #14、設計書 8.1・8.5）。
//!
//! 取り込み・圧縮の処理は、配信先への受け渡しに加えて、監視の口（127.0.0.1 の UDP）にも同じ MPEG-TS を書く。
//! 監視の処理（窓が起動する FFmpeg）はそこを読み、1 秒に 1 枚の小さな画像と、左右の音量を出す。
//!
//! - 監視は送出とは別の処理。監視が落ちても、送出の処理には触れない
//! - 画像は標準出力に JPEG を続けて書く（`image2pipe`）。区切りは [`JpegSplitter`] で見つける
//! - 音量は約 0.1 秒ごとの左右のピーク（dBFS）。`astats` の値を `ametadata` が標準エラーに書く。行は [`level_of`] で読む
//! - 古い画像・古い音量は出さない（[`view`]）
//!
//! 根拠：FFmpeg 8.1.4 の `doc/filters.texi`（fps、scale、asetnsamples、astats の `metadata`・`reset`、
//! ametadata の `print`）と `doc/muxers.texi`（image2pipe、tee の `select`・`onfail`）。

use crate::args::HANDOFF_HOST;
use crate::redact::CommandLine;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 監視の画像の幅（px）。高さは縦横の比を保って決める（偶数）。
pub const IMAGE_WIDTH: u32 = 480;
/// 画像を出す間隔。
pub const IMAGE_EVERY: Duration = Duration::from_secs(1);
/// 画像がこれより古ければ出さない（「監視が止まっています」）。
pub const IMAGE_STALE: Duration = Duration::from_secs(3);
/// 音量がこれより古ければ出さない。
pub const LEVELS_STALE: Duration = Duration::from_secs(1);
/// 監視を起動してから、最初の画像を待つ長さ。過ぎても画像がなければ「止まっています」。
pub const FIRST_IMAGE_WAIT: Duration = Duration::from_secs(8);
/// 監視の処理が終わったとき、起動し直すまでの待ち。
pub const RESTART_AFTER: Duration = Duration::from_secs(2);
/// 音量を測る長さ（標本の数）。48 kHz で 0.1 秒。
pub const LEVEL_SAMPLES: u32 = 4800;
/// 音量の目盛りのいちばん下（dBFS）。これより小さい音と無音は、ここに置く。
pub const LEVEL_FLOOR_DB: f32 = -60.0;
/// JPEG を待つあいだに貯める上限。これを超えたら、たまった分を捨てて次の始まりから探し直す。
const MAX_PENDING: usize = 4 << 20;

/// 監視の行。監視の口から読み、画像を標準出力に、音量を標準エラーに書く。
/// 止めるときは処理ごと止める（出力をまとめ直す必要がないため）。標準入力は読まない（`-nostdin`）。
pub fn line(port: u16) -> CommandLine {
    let s = str::to_owned;
    let levels = [1, 2]
        .iter()
        .map(|ch| format!("ametadata=mode=print:key=lavfi.astats.{ch}.Peak_level"))
        .collect::<Vec<_>>()
        .join(",");
    CommandLine::new(
        vec![
            s("-hide_banner"),
            s("-nostats"),
            s("-nostdin"),
            // ametadata の print は情報の段で書く
            s("-loglevel"),
            s("info"),
            s("-i"),
            format!("udp://{HANDOFF_HOST}:{port}?overrun_nonfatal=1"),
            s("-map"),
            s("0:v:0"),
            s("-vf"),
            format!("fps=1,scale={IMAGE_WIDTH}:-2"),
            s("-c:v"),
            s("mjpeg"),
            s("-q:v"),
            s("5"),
            s("-f"),
            s("image2pipe"),
            s("pipe:1"),
            s("-map"),
            s("0:a:0"),
            s("-af"),
            format!("asetnsamples=n={LEVEL_SAMPLES},astats=metadata=1:reset=1,{levels}"),
            s("-f"),
            s("null"),
            s("-"),
        ],
        Vec::new(),
    )
}

/// 取り込み・圧縮の行の `tee` に足す、監視の口へ書く出力。書けなくても、ほかの出力へは書き続ける。
pub fn tee_slave(port: u16) -> String {
    format!(
        "[f=mpegts:onfail=ignore]udp://{HANDOFF_HOST}:{port}?pkt_size={}",
        crate::args::HANDOFF_PACKET
    )
}

/// 標準エラーの1行から、音量を読む。`(チャンネル, dBFS)`。チャンネルは 1 が左、2 が右。
/// 無音は `-inf` と書かれるので、目盛りのいちばん下にする。読めない行は `None`。
pub fn level_of(line: &str) -> Option<(u8, f32)> {
    let at = line.find("lavfi.astats.")?;
    let rest = &line[at + "lavfi.astats.".len()..];
    let (channel, rest) = rest.split_once('.')?;
    let value = rest.strip_prefix("Peak_level=")?.trim();
    let channel: u8 = channel.parse().ok().filter(|c| (1..=2).contains(c))?;
    let db = match value {
        "-inf" => LEVEL_FLOOR_DB,
        v => v.parse::<f32>().ok().filter(|d| d.is_finite())?,
    };
    Some((channel, db.clamp(LEVEL_FLOOR_DB, 0.0)))
}

/// 標準出力に続けて書かれた JPEG を、1枚ずつに分ける。
/// JPEG は FF D8 で始まり FF D9 で終わる。圧縮したデータの中の FF には 00 が続くので、FF D9 は終わりにだけ出る。
#[derive(Debug, Default)]
pub struct JpegSplitter {
    pending: Vec<u8>,
}

impl JpegSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 読んだバイトを足し、できあがった画像を返す。
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            let Some(start) = find(&self.pending, &[0xFF, 0xD8], 0) else {
                // 始まりがなければ、最後の 1 バイト（FF かもしれない）だけ残す
                let keep = self.pending.len().min(1);
                self.pending.drain(..self.pending.len() - keep);
                break;
            };
            if start > 0 {
                self.pending.drain(..start);
            }
            match find(&self.pending, &[0xFF, 0xD9], 2) {
                Some(end) => {
                    let image: Vec<u8> = self.pending.drain(..end + 2).collect();
                    out.push(image);
                }
                None => {
                    if self.pending.len() > MAX_PENDING {
                        // 終わりが来ない。壊れたデータとして捨て、次の始まりから探す
                        self.pending.drain(..2);
                        continue;
                    }
                    break;
                }
            }
        }
        out
    }
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// 監視の様子（窓が持つ時刻で決める）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// 送出の最中で、取り込み・圧縮の処理が動いていて、監視の口が分かっているか。
    pub wanted: bool,
    /// 監視の処理が動いているか。
    pub running: bool,
    /// 監視の処理を起動してからの長さ。動いていなければ `None`。
    pub since_start: Option<Duration>,
    /// 最後の画像を受け取ってからの長さ。受け取っていなければ `None`。
    pub image_age: Option<Duration>,
    /// 最後の音量を受け取ってからの長さ。
    pub levels_age: Option<Duration>,
}

/// 画面に出す監視の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// 送っていない（監視するものがない）。
    Off,
    /// 監視を始めたところで、まだ画像がない。
    Starting,
    /// 新しい画像がある。
    Live,
    /// 監視が動いていない、または画像が古い。「監視が止まっています」と出し、古い画像は出さない。
    Stopped,
}

/// 何を出すか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub state: State,
    /// 画像を出すか（[`State::Live`] のときだけ）。
    pub image: bool,
    /// 音量を出すか（画像を出していて、音量も新しいときだけ）。
    pub levels: bool,
}

/// 監視の様子から、何を出すかを決める。
pub fn view(f: Facts) -> Shown {
    let fresh_image = f.image_age.is_some_and(|a| a <= IMAGE_STALE);
    let state = if !f.wanted {
        State::Off
    } else if f.running && fresh_image {
        State::Live
    } else if f.running && f.since_start.is_some_and(|s| s <= FIRST_IMAGE_WAIT) && !fresh_image {
        State::Starting
    } else {
        State::Stopped
    };
    let image = state == State::Live;
    Shown {
        state,
        image,
        levels: image && f.levels_age.is_some_and(|a| a <= LEVELS_STALE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Option<Duration> {
        Some(Duration::from_secs(s))
    }

    #[test]
    fn the_line_reads_the_monitor_port_and_writes_images_and_levels() {
        let line = line(40200);
        let a = line.args_for_spawn();
        assert!(a.contains(&"udp://127.0.0.1:40200?overrun_nonfatal=1".to_owned()));
        assert!(a.contains(&"fps=1,scale=480:-2".to_owned()));
        assert!(a.contains(&"image2pipe".to_owned()));
        assert!(a.contains(&"-nostdin".to_owned()));
        let af = &a[a.iter().position(|x| x == "-af").unwrap() + 1];
        assert_eq!(
            af,
            "asetnsamples=n=4800,astats=metadata=1:reset=1,\
             ametadata=mode=print:key=lavfi.astats.1.Peak_level,\
             ametadata=mode=print:key=lavfi.astats.2.Peak_level"
        );
        // 監視の行には配信先もキーも入らない
        assert!(!line.redacted().as_str().contains("rtmp"));
        assert_eq!(line.redacted().as_str(), a.join(" "));
    }

    #[test]
    fn the_tee_output_ignores_failures() {
        assert_eq!(
            tee_slave(40201),
            "[f=mpegts:onfail=ignore]udp://127.0.0.1:40201?pkt_size=1316"
        );
    }

    #[test]
    fn levels_are_read_from_the_lines_ffmpeg_prints() {
        // 同梱の FFmpeg が書く形（`[Parsed_ametadata_2 @ 0x...] lavfi.astats.1.Peak_level=-20.150081`）
        assert_eq!(
            level_of("[Parsed_ametadata_2 @ 0x563c18d735c0] lavfi.astats.1.Peak_level=-20.150081"),
            Some((1, -20.150081))
        );
        assert_eq!(
            level_of("[Parsed_ametadata_3 @ 0x1] lavfi.astats.2.Peak_level=-inf"),
            Some((2, LEVEL_FLOOR_DB))
        );
        // 目盛りの外は端に寄せる
        assert_eq!(
            level_of("lavfi.astats.1.Peak_level=-120.5"),
            Some((1, LEVEL_FLOOR_DB))
        );
        assert_eq!(level_of("lavfi.astats.2.Peak_level=0.4"), Some((2, 0.0)));
        // ほかの値、ほかのチャンネル、壊れた行は読まない
        assert_eq!(level_of("lavfi.astats.1.RMS_level=-23.0"), None);
        assert_eq!(level_of("lavfi.astats.Overall.Peak_level=-20.0"), None);
        assert_eq!(level_of("lavfi.astats.3.Peak_level=-20.0"), None);
        assert_eq!(level_of("lavfi.astats.1.Peak_level=nan"), None);
        assert_eq!(level_of("lavfi.astats.1.Peak_level="), None);
        assert_eq!(level_of("frame:12   pts:57600   pts_time:1.2"), None);
    }

    fn jpeg(n: u8) -> Vec<u8> {
        // 中に FF 00（詰め物）を含む、小さな形だけの JPEG
        vec![0xFF, 0xD8, 0xFF, 0xE0, n, 0xFF, 0x00, n, 0xFF, 0xD9]
    }

    #[test]
    fn jpegs_are_split_even_when_they_arrive_in_pieces() {
        let mut all = Vec::new();
        all.extend(jpeg(1));
        all.extend(jpeg(2));
        all.extend(jpeg(3));
        let mut sp = JpegSplitter::new();
        let mut got = Vec::new();
        // 1 バイトずつ届いても、まとめて届いても同じ
        for b in &all {
            got.extend(sp.push(&[*b]));
        }
        assert_eq!(got, vec![jpeg(1), jpeg(2), jpeg(3)]);
        let mut sp = JpegSplitter::new();
        assert_eq!(sp.push(&all), vec![jpeg(1), jpeg(2), jpeg(3)]);
    }

    #[test]
    fn junk_before_an_image_is_dropped() {
        let mut sp = JpegSplitter::new();
        let mut bytes = vec![0x00, 0x12, 0xFF];
        bytes.extend(jpeg(7));
        assert_eq!(sp.push(&bytes), vec![jpeg(7)]);
        // 途中までの画像は、続きが来るまで出さない
        let half = &jpeg(8)[..5];
        assert!(sp.push(half).is_empty());
        assert_eq!(sp.push(&jpeg(8)[5..]), vec![jpeg(8)]);
    }

    #[test]
    fn nothing_is_shown_when_not_sending() {
        let s = view(Facts {
            wanted: false,
            running: true,
            since_start: secs(30),
            image_age: secs(0),
            levels_age: secs(0),
        });
        assert_eq!(s.state, State::Off);
        assert!(!s.image && !s.levels);
    }

    #[test]
    fn a_fresh_image_is_live_and_levels_need_to_be_fresh_too() {
        let base = Facts {
            wanted: true,
            running: true,
            since_start: secs(30),
            image_age: secs(1),
            levels_age: Some(Duration::from_millis(300)),
        };
        assert_eq!(
            view(base),
            Shown {
                state: State::Live,
                image: true,
                levels: true
            }
        );
        let old_levels = view(Facts {
            levels_age: secs(2),
            ..base
        });
        assert!(old_levels.image && !old_levels.levels);
        let no_levels = view(Facts {
            levels_age: None,
            ..base
        });
        assert!(no_levels.image && !no_levels.levels);
    }

    #[test]
    fn an_old_image_is_not_shown() {
        let s = view(Facts {
            wanted: true,
            running: true,
            since_start: secs(30),
            image_age: secs(4),
            levels_age: secs(0),
        });
        assert_eq!(s.state, State::Stopped);
        assert!(!s.image && !s.levels);
    }

    #[test]
    fn a_monitor_that_is_not_running_is_stopped_even_with_a_recent_image() {
        let s = view(Facts {
            wanted: true,
            running: false,
            since_start: None,
            image_age: secs(1),
            levels_age: secs(0),
        });
        assert_eq!(s.state, State::Stopped);
        assert!(!s.image);
    }

    #[test]
    fn a_new_monitor_waits_for_its_first_image_for_a_while() {
        let starting = Facts {
            wanted: true,
            running: true,
            since_start: secs(3),
            image_age: None,
            levels_age: None,
        };
        assert_eq!(view(starting).state, State::Starting);
        let too_long = Facts {
            since_start: secs(9),
            ..starting
        };
        assert_eq!(view(too_long).state, State::Stopped);
        // 起動し直したばかりで、前の処理の古い画像しかないときも「始めています」
        let restarted = Facts {
            image_age: secs(5),
            ..starting
        };
        assert_eq!(view(restarted).state, State::Starting);
    }
}
