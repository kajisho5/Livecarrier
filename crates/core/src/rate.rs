//! 配信先ごとの実測の速度（#11、設計書 9.2）。
//!
//! FFmpeg の進み具合の `total_size`（送った量のバイト数）の増え方から測る。推測で埋めない。
//!
//! - 速度は直近 [`WINDOW`] のあいだに増えた量から出す。測れる長さ（[`MIN_SPAN`]）に届かなければ「分からない」
//! - 画面の細い線のために、1 秒ごとの速度を直近 [`HISTORY`] 個まで残す
//! - 送り出しの処理を立ち上げ直したら `total_size` は 0 から数え直すので、測り直す

use std::collections::VecDeque;
use std::time::Duration;

/// 速度を出すのに使う長さ。
pub const WINDOW: Duration = Duration::from_secs(3);
/// 速度を出すのに要る、いちばん短い長さ。
pub const MIN_SPAN: Duration = Duration::from_millis(900);
/// 残す速度の数（1 秒ごと）。
pub const HISTORY: usize = 60;

/// 1つの送り出しの処理の速度。
#[derive(Debug, Clone, Default)]
pub struct Rate {
    /// （時刻, 送った量）。古い順。
    samples: VecDeque<(Duration, u64)>,
    /// 1 秒ごとの速度（kbps）。古い順。
    history: VecDeque<u32>,
    /// 最後に速度を残した時刻。
    last_history: Option<Duration>,
}

impl Rate {
    pub fn new() -> Self {
        Self::default()
    }

    /// 処理を立ち上げ直した。送った量は数え直しになる。並びは残す（画面の線を途切れさせない）。
    pub fn restart(&mut self) {
        self.samples.clear();
    }

    /// 送るのをやめた（利用者が止めた）。並びも消す。
    pub fn clear(&mut self) {
        self.samples.clear();
        self.history.clear();
        self.last_history = None;
    }

    /// 送った量を受け取った。前より減っていたら、別の処理の数え直しとみなして測り直す。
    pub fn sample(&mut self, size: u64, now: Duration) {
        if self.samples.back().is_some_and(|&(_, last)| size < last) {
            self.samples.clear();
        }
        self.samples.push_back((now, size));
        while self
            .samples
            .front()
            .is_some_and(|&(t, _)| now.saturating_sub(t) > WINDOW)
        {
            self.samples.pop_front();
        }
    }

    /// いまの速度（kbps）。測れる長さに届かなければ `None`。
    ///
    /// 最後に量を受け取ってから時間がたっていれば、その時間も入れて割る（増えていないのに速く見せない）。
    pub fn kbps(&self, now: Duration) -> Option<u32> {
        let &(t0, s0) = self.samples.front()?;
        let &(_, s1) = self.samples.back()?;
        let span = now.saturating_sub(t0);
        if span < MIN_SPAN {
            return None;
        }
        let bits = (s1 - s0) as f64 * 8.0;
        Some((bits / span.as_secs_f64() / 1000.0).round() as u32)
    }

    /// 時間が進んだ。1 秒ごとに速度を並びに足す。
    /// `running` は送り出しの処理が動いているか。動いていなければ 0 を足す（送っていないと分かっている）。
    pub fn tick(&mut self, now: Duration, running: bool) {
        if self
            .last_history
            .is_some_and(|t| now.saturating_sub(t) < Duration::from_secs(1))
        {
            return;
        }
        let value = if running { self.kbps(now) } else { Some(0) };
        // 測れないあいだ（起動した直後）は足さない
        let Some(v) = value else { return };
        self.history.push_back(v);
        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
        self.last_history = Some(now);
    }

    /// 1 秒ごとの速度（kbps）。古い順。
    pub fn history(&self) -> Vec<u32> {
        self.history.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn measures_from_growth() {
        let mut r = Rate::new();
        r.sample(0, ms(0));
        assert_eq!(r.kbps(ms(500)), None);
        // 1 秒で 750,000 バイト = 6,000 kbps
        r.sample(375_000, ms(500));
        r.sample(750_000, ms(1000));
        assert_eq!(r.kbps(ms(1000)), Some(6000));
    }

    #[test]
    fn stalls_bring_the_rate_down() {
        let mut r = Rate::new();
        r.sample(0, ms(0));
        r.sample(750_000, ms(1000));
        // 増えないまま 2 秒たてば、3 秒で 750,000 バイト
        assert_eq!(r.kbps(ms(3000)), Some(2000));
        // 3 秒より前の量は使わない。増えていなければ 0
        r.sample(750_000, ms(4000));
        r.sample(750_000, ms(5000));
        assert_eq!(r.kbps(ms(5000)), Some(0));
    }

    #[test]
    fn a_smaller_size_means_a_new_process() {
        let mut r = Rate::new();
        r.sample(10_000_000, ms(0));
        r.sample(10_750_000, ms(1000));
        r.sample(1_000, ms(1500));
        assert_eq!(r.kbps(ms(1500)), None);
    }

    #[test]
    fn history_is_one_value_a_second_and_bounded() {
        let mut r = Rate::new();
        let mut size = 0;
        for i in 0..200u64 {
            let now = ms(i * 500);
            size += 375_000;
            r.sample(size, now);
            r.tick(now, true);
        }
        let h = r.history();
        assert_eq!(h.len(), HISTORY);
        assert!(h.iter().all(|&v| v == 6000), "{h:?}");
        r.tick(ms(200 * 500), false);
        assert_eq!(r.history().last(), Some(&0));
        r.clear();
        assert!(r.history().is_empty());
    }
}
