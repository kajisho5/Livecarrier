//! 圧縮が失敗し続けたときに、予備の方式へ切り替えるかを決める（#44、設計書 7.7）。
//!
//! - 数えるのは、取り込み・圧縮の処理が「映像の圧縮の部品が失敗した」と分かる出力を残して終わったときだけ
//!   （[`crate::progress::encoder_failed`]）。機器が抜けたなど、ほかの理由で終わったときは数え直す
//! - [`SWITCH_AFTER`] 回続けて失敗したら切り替える。あいだに [`crate::retry::RESET_AFTER`] 続けて動けたら数え直す
//! - 切り替えるのは、窓が開始前の試し圧縮（#36）で実時間に間に合うと確かめた予備の方式だけ。
//!   予備がない・確かめていないときは切り替えず、立ち上げ直しを続けて警報を出す
//! - 切り替えは1回だけ。元の方式へは自動で戻さない（戻すのは人の操作）

use crate::args::VideoEncoder;
use crate::retry::RESET_AFTER;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 圧縮の部品の失敗がこの回数続いたら、予備の方式へ切り替える（または警報を出す）。
/// 立ち上げ直しの待ち時間（1 秒 → 2 秒 → 4 秒）と合わせ、最初の失敗から数秒で決まる。
pub const SWITCH_AFTER: u32 = 3;

/// 処理が終わったあとにすること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// いまの方式のまま立ち上げ直す。
    KeepTrying,
    /// この方式に切り替えて立ち上げ直す。
    Switch(VideoEncoder),
}

/// 圧縮の様子（窓に出すもの）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Compressing {
    /// 始めたときの方式で圧縮している。
    #[default]
    AsStarted,
    /// 予備の方式に切り替えた。`at_ms` は切り替えた時刻。
    Switched {
        from: VideoEncoder,
        to: VideoEncoder,
        at_ms: u64,
    },
    /// 圧縮の部品が失敗し続けているが、切り替えられる予備の方式がない（試し圧縮に通っていない）。
    FailingNoFallback { encoder: VideoEncoder },
}

/// 取り込み・圧縮の処理の終わりを数える。
#[derive(Debug, Clone)]
pub struct Watch {
    now: VideoEncoder,
    fallback: Option<VideoEncoder>,
    failures: u32,
    switched: Option<(VideoEncoder, Duration)>,
}

impl Watch {
    /// `fallback` は、窓が試し圧縮で間に合うと確かめた予備の方式。なければ `None`。
    /// 予備に選べない方式（[`VideoEncoder::fallback`] と違うもの）は受け取らない。
    pub fn new(encoder: VideoEncoder, fallback: Option<VideoEncoder>) -> Self {
        Self {
            now: encoder,
            fallback: fallback.filter(|f| encoder.fallback() == Some(*f)),
            failures: 0,
            switched: None,
        }
    }

    /// いま使っている方式。
    pub fn encoder(&self) -> VideoEncoder {
        self.now
    }

    /// 処理が終わった。`ran` は起動してから終わるまでの長さ、`encoder_failed` は圧縮の部品の失敗と分かるか。
    pub fn exited(&mut self, ran: Duration, encoder_failed: bool, now: Duration) -> Verdict {
        if !encoder_failed {
            self.failures = 0;
            return Verdict::KeepTrying;
        }
        if ran >= RESET_AFTER {
            self.failures = 0;
        }
        self.failures += 1;
        if self.failures < SWITCH_AFTER {
            return Verdict::KeepTrying;
        }
        match self.fallback.take() {
            Some(to) => {
                self.switched = Some((self.now, now));
                self.now = to;
                self.failures = 0;
                Verdict::Switch(to)
            }
            None => Verdict::KeepTrying,
        }
    }

    /// 処理が続けて動いている長さを受け取る。[`RESET_AFTER`] 続けば数え直す（警報も消える）。
    pub fn running_for(&mut self, d: Duration) {
        if d >= RESET_AFTER {
            self.failures = 0;
        }
    }

    /// 窓に出す圧縮の様子。`wall_ms` は送出役の中の時刻を 1970 年からのミリ秒にするもの。
    pub fn view(&self, wall_ms: impl Fn(Duration) -> u64) -> Compressing {
        if self.failures >= SWITCH_AFTER {
            return Compressing::FailingNoFallback { encoder: self.now };
        }
        match self.switched {
            Some((from, at)) => Compressing::Switched {
                from,
                to: self.now,
                at_ms: wall_ms(at),
            },
            None => Compressing::AsStarted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn three_encoder_failures_in_a_row_switch_once() {
        let mut w = Watch::new(VideoEncoder::Nvenc, Some(VideoEncoder::MediaFoundation));
        assert_eq!(w.exited(S, true, 10 * S), Verdict::KeepTrying);
        assert_eq!(w.exited(S, true, 12 * S), Verdict::KeepTrying);
        assert_eq!(w.view(|t| t.as_millis() as u64), Compressing::AsStarted);
        assert_eq!(
            w.exited(S, true, 16 * S),
            Verdict::Switch(VideoEncoder::MediaFoundation)
        );
        assert_eq!(w.encoder(), VideoEncoder::MediaFoundation);
        assert_eq!(
            w.view(|t| t.as_millis() as u64),
            Compressing::Switched {
                from: VideoEncoder::Nvenc,
                to: VideoEncoder::MediaFoundation,
                at_ms: 16_000
            }
        );
        // 予備も失敗し続けても、もう切り替えない（元にも戻さない）。警報を出す
        for _ in 0..5 {
            assert_eq!(w.exited(S, true, 20 * S), Verdict::KeepTrying);
        }
        assert_eq!(w.encoder(), VideoEncoder::MediaFoundation);
        assert_eq!(
            w.view(|_| 0),
            Compressing::FailingNoFallback {
                encoder: VideoEncoder::MediaFoundation
            }
        );
    }

    #[test]
    fn other_endings_and_long_runs_start_the_count_again() {
        let mut w = Watch::new(VideoEncoder::Nvenc, Some(VideoEncoder::MediaFoundation));
        w.exited(S, true, S);
        w.exited(S, true, S);
        // 機器が抜けた
        assert_eq!(w.exited(S, false, S), Verdict::KeepTrying);
        w.exited(S, true, S);
        w.exited(S, true, S);
        // 30 秒動いてから失敗した
        assert_eq!(w.exited(RESET_AFTER, true, S), Verdict::KeepTrying);
        assert_eq!(w.exited(S, true, S), Verdict::KeepTrying);
        assert_eq!(
            w.exited(S, true, S),
            Verdict::Switch(VideoEncoder::MediaFoundation)
        );
    }

    #[test]
    fn without_a_tried_fallback_it_does_not_switch_and_alarms() {
        let mut w = Watch::new(VideoEncoder::Nvenc, None);
        for _ in 0..4 {
            assert_eq!(w.exited(S, true, S), Verdict::KeepTrying);
        }
        assert_eq!(w.encoder(), VideoEncoder::Nvenc);
        assert_eq!(
            w.view(|_| 0),
            Compressing::FailingNoFallback {
                encoder: VideoEncoder::Nvenc
            }
        );
        // 30 秒続けて動けたら警報を消す
        w.running_for(RESET_AFTER);
        assert_eq!(w.view(|_| 0), Compressing::AsStarted);
    }

    #[test]
    fn a_fallback_that_is_not_the_planned_one_is_not_used() {
        // 予備の方式の決まり（NVENC → Media Foundation）と違うものは受け取らない
        let mut w = Watch::new(VideoEncoder::Nvenc, Some(VideoEncoder::Qsv));
        for _ in 0..3 {
            assert_eq!(w.exited(S, true, S), Verdict::KeepTrying);
        }
        let mut w = Watch::new(
            VideoEncoder::MediaFoundation,
            Some(VideoEncoder::MediaFoundation),
        );
        for _ in 0..3 {
            assert_eq!(w.exited(S, true, S), Verdict::KeepTrying);
        }
    }

    #[test]
    fn each_encoder_has_its_planned_fallback() {
        assert_eq!(
            VideoEncoder::Qsv.fallback(),
            Some(VideoEncoder::MediaFoundation)
        );
        assert_eq!(
            VideoEncoder::Amf.fallback(),
            Some(VideoEncoder::MediaFoundation)
        );
        assert_eq!(
            VideoEncoder::VideoToolbox.fallback(),
            Some(VideoEncoder::VideoToolboxSoftware)
        );
        assert_eq!(VideoEncoder::MediaFoundation.fallback(), None);
        assert_eq!(VideoEncoder::VideoToolboxSoftware.fallback(), None);
        for e in VideoEncoder::ALL {
            if let Some(f) = e.fallback() {
                assert_eq!(f.os(), e.os());
            }
        }
    }
}
