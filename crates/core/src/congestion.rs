//! 回線が詰まって送りきれない配信先を見分ける（#45、設計書 7.7）。
//!
//! 送り出しの処理（`-c copy`）は、PCの中の受け渡し（UDP）を読み、配信先へ書く。配信先への書き込みが
//! 遅れると、読むのも遅れる。見分ける印は次の2つ。どちらかがあれば「詰まっている」とする。
//!
//! - 遅れ：送り出しの進み具合の出力した時刻（`out_time`）が、実際に経った時間ほど進まない。
//!   [`WINDOW`] のあいだで [`BEHIND_PERCENT`] % を下回ったら遅れているとする
//! - 捨てた：受け渡しを読む UDP の部品（FFmpeg の `libavformat/udp.c`）が、読み切れずにためておく所があふれ、
//!   届いた分を捨てた（[`OVERRUN_SIGN`] の行を標準エラーに書く。`overrun_nonfatal=1` なので処理は続く）
//!
//! 詰まりが消えたとするのは、遅れも捨てたこともない状態が [`CLEAR_AFTER`] 続いたとき。
//! 画質は下げない。ほかの配信先と圧縮には触れない（見分けて知らせるだけ）。

use crate::progress::Block;
use std::collections::VecDeque;
use std::time::Duration;

/// 受け渡しを読む UDP の部品があふれて捨てたときに FFmpeg 8.1.4 が書く文の頭（`libavformat/udp.c`）。
pub const OVERRUN_SIGN: &str = "Circular buffer overrun";
/// 遅れを測る長さ。
pub const WINDOW: Duration = Duration::from_secs(5);
/// 出力した時刻の進みが、経った時間のこの割合（%）を下回ったら遅れているとする。
pub const BEHIND_PERCENT: u64 = 90;
/// 遅れも捨てたこともない状態がこれだけ続いたら、詰まりが消えたとする。
pub const CLEAR_AFTER: Duration = Duration::from_secs(10);

/// 標準エラーの1行が、受け渡しを読む UDP の部品があふれて捨てたことを示すか。
pub fn is_overrun(line: &str) -> bool {
    line.contains(OVERRUN_SIGN)
}

/// 配信先1つの詰まり。送り出しの処理を起動するたびに [`Congestion::reset`] する。
#[derive(Debug, Clone, Default)]
pub struct Congestion {
    /// （受け取った時刻、出力した時刻）。古い順、[`WINDOW`] より少し長い分だけ持つ。
    samples: VecDeque<(Duration, i64)>,
    /// 詰まり始めた時刻。
    since: Option<Duration>,
    /// 最後に遅れか捨てたことを見た時刻。
    last_sign: Option<Duration>,
}

impl Congestion {
    pub fn new() -> Self {
        Self::default()
    }

    /// 新しい処理を起動した、または止めた。前の処理の分は捨てる。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 送り出しの進み具合を受け取る。
    pub fn progress(&mut self, block: &Block, now: Duration) {
        let Some(out) = block.out_time_us else {
            return;
        };
        if let Some(&(_, last)) = self.samples.back() {
            if out < last {
                // 時刻が戻った（流れの始まりが変わった）。比べられないので測り直す
                self.samples.clear();
            }
        }
        self.samples.push_back((now, out));
        while self
            .samples
            .front()
            .is_some_and(|&(at, _)| now.saturating_sub(at) > WINDOW + Duration::from_secs(2))
        {
            self.samples.pop_front();
        }
        if self.behind(now) {
            self.sign(now);
        }
    }

    /// 受け渡しを読む UDP の部品があふれて捨てた（[`is_overrun`] の行を読んだ）。
    pub fn overrun(&mut self, now: Duration) {
        self.sign(now);
    }

    fn sign(&mut self, now: Duration) {
        self.since.get_or_insert(now);
        self.last_sign = Some(now);
    }

    /// [`WINDOW`] 以上前のまとまりからいままでで、出力した時刻の進みが足りないか。
    /// 測れる長さに届かなければ `false`（遅れていると決めない）。
    fn behind(&self, now: Duration) -> bool {
        let Some(&(now_at, now_out)) = self.samples.back() else {
            return false;
        };
        let Some(&(then_at, then_out)) = self
            .samples
            .iter()
            .rev()
            .find(|&&(at, _)| now.saturating_sub(at) >= WINDOW)
        else {
            return false;
        };
        let wall_us = now_at.saturating_sub(then_at).as_micros() as u64;
        let out_us = now_out.saturating_sub(then_out).max(0) as u64;
        out_us * 100 < wall_us * BEHIND_PERCENT
    }

    /// 時間が進んだ。印がないまま [`CLEAR_AFTER`] 経ったら詰まりを消す。
    pub fn tick(&mut self, now: Duration) {
        if self
            .last_sign
            .is_some_and(|t| now.saturating_sub(t) >= CLEAR_AFTER)
        {
            self.since = None;
            self.last_sign = None;
        }
    }

    /// 詰まり始めた時刻。詰まっていなければ `None`。
    pub fn since(&self) -> Option<Duration> {
        self.since
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(out_ms: i64) -> Block {
        Block {
            out_time_us: Some(out_ms * 1000),
            ..Block::default()
        }
    }

    const MS: Duration = Duration::from_millis(1);

    /// `wall_ms` ごとに受け取り、出力した時刻は `out_ms` ずつ進む。
    fn feed(
        c: &mut Congestion,
        from_ms: u64,
        to_ms: u64,
        wall_ms: u64,
        out_ms: i64,
        out_from: i64,
    ) -> i64 {
        let mut out = out_from;
        let mut t = from_ms;
        while t <= to_ms {
            c.progress(&block(out), MS * t as u32);
            c.tick(MS * t as u32);
            out += out_ms;
            t += wall_ms;
        }
        out
    }

    #[test]
    fn keeping_up_is_not_congested() {
        let mut c = Congestion::new();
        feed(&mut c, 0, 60_000, 500, 500, 0);
        assert_eq!(c.since(), None);
        // 少しの揺れ（0.95 倍）では詰まりとしない
        let mut c = Congestion::new();
        feed(&mut c, 0, 60_000, 500, 475, 0);
        assert_eq!(c.since(), None);
    }

    #[test]
    fn falling_behind_is_congested_and_clears_after_keeping_up() {
        let mut c = Congestion::new();
        let out = feed(&mut c, 0, 10_000, 500, 500, 0);
        // 実時間の半分しか進まない
        let out = feed(&mut c, 10_500, 20_000, 500, 250, out);
        // 遅れ始めて 2 秒ほどで、直近 5 秒の進みが 0.9 倍を下回る
        let since = c.since().expect("congested");
        assert!(since >= MS * 11_000 && since <= MS * 13_000, "{since:?}");
        // 追いついて進む（たまった分を出すので一時は 1 倍より速い）。印が消えてから 10 秒で消える
        let out = feed(&mut c, 20_500, 26_000, 500, 600, out);
        assert!(c.since().is_some());
        feed(&mut c, 26_500, 45_000, 500, 500, out);
        assert_eq!(c.since(), None);
    }

    #[test]
    fn an_overrun_alone_is_congestion() {
        let mut c = Congestion::new();
        let out = feed(&mut c, 0, 10_000, 500, 500, 0);
        c.overrun(MS * 10_200);
        assert_eq!(c.since(), Some(MS * 10_200));
        let out = feed(&mut c, 10_500, 19_000, 500, 500, out);
        c.overrun(MS * 19_100);
        feed(&mut c, 19_500, 28_000, 500, 500, out);
        // 最後に捨ててから 10 秒たっていない
        assert_eq!(c.since(), Some(MS * 10_200));
        c.tick(MS * 29_100);
        assert_eq!(c.since(), None);
    }

    #[test]
    fn too_short_or_restarted_streams_are_not_judged() {
        let mut c = Congestion::new();
        // 4 秒分しかない
        feed(&mut c, 0, 4_000, 500, 100, 0);
        assert_eq!(c.since(), None);
        // 時刻が戻ったら測り直す
        let mut c = Congestion::new();
        feed(&mut c, 0, 4_500, 500, 500, 90_000);
        feed(&mut c, 5_000, 9_500, 500, 500, 0);
        assert_eq!(c.since(), None);
        // 時刻のないまとまりは使わない
        c.progress(&Block::default(), MS * 10_000);
        assert_eq!(c.since(), None);
        c.overrun(MS * 11_000);
        c.reset();
        assert_eq!(c.since(), None);
    }

    #[test]
    fn the_overrun_line_of_ffmpeg_is_recognized() {
        assert!(is_overrun(
            "[udp @ 000001e2] Circular buffer overrun. Surviving due to overrun_nonfatal option"
        ));
        assert!(!is_overrun(
            "[flv @ 000001e3] Failed to update header with correct duration."
        ));
    }
}
