//! 開始前の試し圧縮の判定（#36、設計書 7.5）。
//!
//! 窓が [`crate::args::trial`] の行で同梱の FFmpeg を動かし、`-progress` のまとまりを受け取った時刻と一緒に渡す。
//! ここで、このPCが現場の画質を実時間で圧縮し続けられるかを決める。
//!
//! - 入力は実時間でしか来ない（機器、または `-re` のテスト信号）。間に合っていれば、圧縮できたコマは
//!   「コマ数 × 経った秒数」と同じだけ増える。間に合わなければ少なくなる（機器は取りこぼし、テスト信号は遅れる）
//! - 始まってすぐ（機器を開く、部品を用意する、`-re` の初めの一気読み）は数えない。[`WARMUP_MS`] を過ぎてから、
//!   終わりのまとまり（`progress=end`）の前までで比べる
//! - 重ねたコマ（`dup_frames`）は圧縮できたコマから引く（出力を捨てる `null` では重ねないが、念のため）
//! - 比べられるあいだが [`MIN_WINDOW_MS`] より短い、FFmpeg が 0 で終わらなかった、数を読めなかった → 「分からない」。
//!   試していないのに「間に合う」とは言わない

use crate::args::VideoEncoder;
use crate::edit::{Check, CheckMark, Say};
use crate::profile::Video;
use crate::progress::{Block, Mark};
use crate::screen::fps_text;
use serde::Serialize;

/// 最初のまとまりからこれだけ経つまでは数えない。
pub const WARMUP_MS: u64 = 2000;
/// 比べるあいだがこれより短ければ「分からない」。
pub const MIN_WINDOW_MS: u64 = 3000;
/// 合格の境目（実時間の何倍か、百分の一の単位）。この値以上なら「間に合う」。設計書 7.5 の検証で決めた。
pub const PASS_HUNDREDTHS: u32 = 97;

/// 受け取ったまとまり1つと、受け取った時刻（窓の時計のミリ秒。始めからの差だけを使う）。
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub at_ms: u64,
    pub block: Block,
}

/// 試し圧縮の結果。倍率は実時間の何倍か（百分の一の単位で四捨五入。合否もこの値で決める）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// 実時間で圧縮できた。
    Kept { hundredths: u32 },
    /// 実時間に間に合わなかった。
    TooSlow { hundredths: u32 },
    /// 確かめられなかった。
    Unknown { why: Why },
}

/// 確かめられなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// FFmpeg を動かせなかった、または待ちきれなかった。
    NotRun,
    /// FFmpeg が 0 で終わらなかった（機器を開けなかったなど）。
    Failed,
    /// 比べられるだけの進み具合が届かなかった、または数を読めなかった。
    TooShort,
}

/// 進み具合から結果を決める。`exited_ok` は FFmpeg が 0 で終わったか。`fps` はコマ数（分子と分母）。
pub fn judge(samples: &[Sample], exited_ok: bool, fps_num: u32, fps_den: u32) -> Outcome {
    if !exited_ok {
        return Outcome::Unknown { why: Why::Failed };
    }
    let running: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.block.mark == Mark::Continue)
        .collect();
    let Some(first) = running.first() else {
        return too_short();
    };
    let Some(from) = running.iter().find(|s| s.at_ms >= first.at_ms + WARMUP_MS) else {
        return too_short();
    };
    let Some(to) = running.last() else {
        return too_short();
    };
    let window_ms = to.at_ms.saturating_sub(from.at_ms);
    if window_ms < MIN_WINDOW_MS || fps_den == 0 {
        return too_short();
    }
    let (Some(made), Some(made_before)) = (kept_frames(&to.block), kept_frames(&from.block)) else {
        return too_short();
    };
    let Some(made) = made.checked_sub(made_before) else {
        return too_short();
    };
    // 間に合っていれば作れたはずのコマ数：fps × 秒 = num × ms / (den × 1000)
    let expected = u128::from(fps_num) * u128::from(window_ms);
    let actual = u128::from(made) * u128::from(fps_den) * 1000;
    // 百分の一の単位で四捨五入する
    let hundredths = ((actual * 100 * 2 + expected) / (expected * 2)).min(u128::from(u32::MAX));
    let hundredths = hundredths as u32;
    if hundredths >= PASS_HUNDREDTHS {
        Outcome::Kept { hundredths }
    } else {
        Outcome::TooSlow { hundredths }
    }
}

fn too_short() -> Outcome {
    Outcome::Unknown { why: Why::TooShort }
}

/// 圧縮できたコマ（重ねたコマを除く）。読めなければ `None`。
fn kept_frames(b: &Block) -> Option<u64> {
    b.frame?.checked_sub(b.dup_frames.unwrap_or(0))
}

/// 試し圧縮の状態（窓が持つ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 試している最中。
    Running,
    /// 試し終えた。
    Done(Outcome),
}

/// 画面に出す画質の名前（「1080p 59.94」）。縦長に回すときは送る大きさで書く（「1080 × 1920 59.94」）。
pub fn quality(v: &Video) -> String {
    let fps = fps_text(v.fps.num, v.fps.den);
    if v.rotate == crate::profile::Rotate::None {
        format!("{}p {fps}", v.height)
    } else {
        let (w, h) = v.sent_size();
        format!("{w} × {h} {fps}")
    }
}

/// 点検の並びに出す1行。
pub fn check(state: State, v: &Video) -> Check {
    let quality = quality(v);
    match state {
        State::Running => Check {
            mark: CheckMark::Unknown,
            say: Say::TrialRunning { quality },
        },
        State::Done(Outcome::Kept { hundredths }) => Check {
            mark: CheckMark::Ok,
            say: Say::TrialKept {
                quality,
                hundredths,
            },
        },
        State::Done(Outcome::TooSlow { hundredths }) => Check {
            mark: CheckMark::Look,
            say: Say::TrialTooSlow {
                quality,
                hundredths,
            },
        },
        State::Done(Outcome::Unknown { why }) => Check {
            mark: CheckMark::Unknown,
            say: Say::TrialUnknown { quality, why },
        },
    }
}

/// 予備の方式の試し圧縮の1行（#44）。予備の方式が間に合うと確かめられたときは出さない（`None`）。
/// 予備の方式が使えなくても送出は始める。圧縮が失敗し続けたときに切り替えないことを知らせる。
pub fn fallback_check(encoder: VideoEncoder, state: State, v: &Video) -> Option<Check> {
    let label = encoder.label();
    let quality = quality(v);
    let (mark, say) = match state {
        State::Running => (
            CheckMark::Unknown,
            Say::FallbackTrialRunning { label, quality },
        ),
        State::Done(Outcome::Kept { .. }) => return None,
        State::Done(Outcome::TooSlow { hundredths }) => (
            CheckMark::Look,
            Say::FallbackTooSlow {
                label,
                quality,
                hundredths,
            },
        ),
        State::Done(Outcome::Unknown { why }) => (
            CheckMark::Look,
            Say::FallbackUnknown {
                label,
                quality,
                why,
            },
        ),
    };
    Some(Check { mark, say })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::Reader;

    /// `ms` ごとに、`per_second` コマずつ増えるまとまりを作る（最後は `progress=end`）。
    fn run(every_ms: u64, count: u64, frames_per_ms: f64) -> Vec<Sample> {
        let mut v: Vec<Sample> = (1..=count)
            .map(|i| {
                let at_ms = 300 + i * every_ms;
                Sample {
                    at_ms,
                    block: Block {
                        frame: Some((frames_per_ms * (i * every_ms) as f64) as u64),
                        dup_frames: Some(0),
                        drop_frames: Some(0),
                        mark: Mark::Continue,
                        ..Block::default()
                    },
                }
            })
            .collect();
        if let Some(last) = v.last().cloned() {
            v.push(Sample {
                at_ms: last.at_ms + 50,
                block: Block {
                    // 終わりに溜まったコマを一気に吐き出しても、数えない
                    frame: last.block.frame.map(|f| f + 500),
                    mark: Mark::End,
                    ..last.block
                },
            });
        }
        v
    }

    #[test]
    fn the_trial_is_long_enough_when_progress_comes_slowly() {
        // GitHub Actions の macOS（ソフトウェアの VideoToolbox、1080p 59.94、9000 kbps）で、進み具合は
        // 0.6〜0.65 秒ごとに届き、最初は 0.65 秒、終わりは試す秒数より 0.3〜0.5 秒早かった（`-re` の一気読み）。
        // 7 秒では比べるあいだが 2.985 秒になり「分からない」になった。試す秒数は、0.65 秒ごとで、最初が 0.65 秒のときでも比べられる長さにする
        let every_ms = 650;
        let end_ms = u64::from(crate::args::TRIAL_SECONDS) * 1000 - 500;
        let fpm = 60000.0 / 1001.0 / 1000.0;
        let mut s: Vec<Sample> = (1..)
            .map(|i| i * every_ms)
            .take_while(|&at| at < end_ms)
            .map(|at_ms| Sample {
                at_ms,
                block: Block {
                    frame: Some((fpm * at_ms as f64) as u64),
                    dup_frames: Some(0),
                    mark: Mark::Continue,
                    ..Block::default()
                },
            })
            .collect();
        s.push(Sample {
            at_ms: end_ms,
            block: Block {
                frame: Some((fpm * end_ms as f64) as u64),
                mark: Mark::End,
                ..Block::default()
            },
        });
        assert!(matches!(judge(&s, true, 60000, 1001), Outcome::Kept { .. }));
    }

    #[test]
    fn a_pc_that_keeps_up_passes() {
        // 59.94 コマで 7 秒
        let s = run(500, 14, 60000.0 / 1001.0 / 1000.0);
        assert_eq!(
            judge(&s, true, 60000, 1001),
            Outcome::Kept { hundredths: 100 }
        );
    }

    #[test]
    fn a_slow_pc_is_refused_with_the_measured_speed() {
        let s = run(500, 14, 0.82 * 60000.0 / 1001.0 / 1000.0);
        assert_eq!(
            judge(&s, true, 60000, 1001),
            Outcome::TooSlow { hundredths: 82 }
        );
        let c = check(
            State::Done(judge(&s, true, 60000, 1001)),
            &crate::profile::Video {
                width: 1920,
                height: 1080,
                fps: crate::profile::Fps {
                    num: 60000,
                    den: 1001,
                },
                bitrate_kbps: 6000,
                keyframe_sec: 2,
                rotate: crate::profile::Rotate::None,
            },
        );
        assert_eq!(c.mark, CheckMark::Look);
        assert_eq!(
            c.say,
            Say::TrialTooSlow {
                quality: "1080p 59.94".into(),
                hundredths: 82
            }
        );
    }

    #[test]
    fn the_border_is_compared_after_rounding() {
        let fps = 30.0 / 1000.0;
        assert_eq!(
            judge(&run(500, 14, 0.97 * fps), true, 30, 1),
            Outcome::Kept { hundredths: 97 }
        );
        assert_eq!(
            judge(&run(500, 14, 0.96 * fps), true, 30, 1),
            Outcome::TooSlow { hundredths: 96 }
        );
    }

    #[test]
    fn the_start_is_not_counted() {
        // 初めの 2 秒は一気に読んで速く見えても、遅いあとの部分で決める
        let mut s = run(500, 14, 0.5 * 30.0 / 1000.0);
        for x in s.iter_mut().take(3) {
            x.block.frame = Some(1000);
        }
        // 3 つめ（1 秒）までが一気読み。4 つめから 2 秒を過ぎるまで待ってから数え始める
        let from = s
            .iter()
            .position(|x| x.at_ms >= s[0].at_ms + WARMUP_MS)
            .unwrap();
        assert!(from >= 3);
        assert_eq!(judge(&s, true, 30, 1), Outcome::TooSlow { hundredths: 50 });
    }

    #[test]
    fn duplicated_frames_are_not_counted_as_compressed() {
        let mut s = run(500, 14, 30.0 / 1000.0);
        for (i, x) in s.iter_mut().enumerate() {
            x.block.dup_frames = Some(i as u64 * 3);
        }
        // 0.5 秒ごとに 15 コマのうち 3 コマが重ねたもの → 0.8 倍
        assert_eq!(judge(&s, true, 30, 1), Outcome::TooSlow { hundredths: 80 });
    }

    #[test]
    fn what_could_not_be_measured_is_unknown() {
        let s = run(500, 14, 30.0 / 1000.0);
        let failed = Outcome::Unknown { why: Why::Failed };
        let short = Outcome::Unknown { why: Why::TooShort };
        assert_eq!(judge(&s, false, 30, 1), failed);
        assert_eq!(judge(&[], true, 30, 1), short);
        // 4 秒分しか届かない（2 秒を除くと 2 秒しか比べられない）
        assert_eq!(judge(&run(500, 8, 30.0 / 1000.0), true, 30, 1), short);
        // コマ数を読めない
        let mut blind = s.clone();
        for x in &mut blind {
            x.block.frame = None;
        }
        assert_eq!(judge(&blind, true, 30, 1), short);
        // コマ数が減った（読み違い）
        let mut back = s.clone();
        let n = back.len() - 2;
        back[n].block.frame = Some(0);
        assert_eq!(judge(&back, true, 30, 1), short);
        // 終わりのまとまりしかない
        let end_only: Vec<Sample> = s
            .into_iter()
            .filter(|x| x.block.mark == Mark::End)
            .collect();
        assert_eq!(judge(&end_only, true, 30, 1), short);
    }

    #[test]
    fn a_vertical_quality_is_named_by_the_sent_size() {
        let mut v = crate::profile::Video {
            width: 1920,
            height: 1080,
            fps: crate::profile::Fps {
                num: 60000,
                den: 1001,
            },
            bitrate_kbps: 6000,
            keyframe_sec: 2,
            rotate: crate::profile::Rotate::None,
        };
        assert_eq!(quality(&v), "1080p 59.94");
        v.rotate = crate::profile::Rotate::Clockwise;
        assert_eq!(quality(&v), "1080 × 1920 59.94");
        v.rotate = crate::profile::Rotate::Counterclockwise;
        assert_eq!(quality(&v), "1080 × 1920 59.94");
    }

    #[test]
    fn a_usable_fallback_is_not_shown() {
        let v = crate::profile::Video {
            width: 1920,
            height: 1080,
            fps: crate::profile::Fps {
                num: 60000,
                den: 1001,
            },
            bitrate_kbps: 6000,
            keyframe_sec: 2,
            rotate: crate::profile::Rotate::None,
        };
        let mf = VideoEncoder::MediaFoundation;
        assert_eq!(
            fallback_check(mf, State::Done(Outcome::Kept { hundredths: 100 }), &v),
            None
        );
        let slow =
            fallback_check(mf, State::Done(Outcome::TooSlow { hundredths: 62 }), &v).unwrap();
        assert_eq!(slow.mark, CheckMark::Look);
        assert_eq!(
            slow.say,
            Say::FallbackTooSlow {
                label: "Media Foundation",
                quality: "1080p 59.94".into(),
                hundredths: 62
            }
        );
        assert_eq!(
            fallback_check(mf, State::Running, &v).map(|c| c.mark),
            Some(CheckMark::Unknown)
        );
    }

    #[test]
    fn the_real_progress_output_can_be_read() {
        // 同梱の FFmpeg が書いた `-progress` の見本から、コマ数を読めること
        let text = include_str!("../tests/data/progress-h264_mf-windows.txt");
        let mut r = Reader::new();
        let blocks: Vec<Block> = text.lines().filter_map(|l| r.push_line(l)).collect();
        assert!(blocks.iter().any(|b| b.frame.is_some()));
    }
}
