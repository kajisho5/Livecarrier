//! つなぎ直しの待ち時間（設計書 7.4、イシュー #7）。
//!
//! 1 秒 → 2 秒 → 4 秒 → 8 秒 → 15 秒、以後 15 秒ごと。回数の上限はない。
//! 30 秒続けて送れたら 1 秒に戻す（戻すのは [`crate::state`] が決める）。

use std::time::Duration;

/// 待ち時間の並び（秒）。最後の値を以後ずっと使う。
pub const DELAYS_SEC: [u64; 5] = [1, 2, 4, 8, 15];

/// この長さ続けて送れたら、待ち時間を最初に戻す。
pub const RESET_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backoff {
    next: usize,
}

impl Backoff {
    pub fn new() -> Self {
        Self::default()
    }

    /// 次のつなぎ直しまでの待ち時間。呼ぶたびに1つ進む（最後の値で止まる）。
    pub fn next_delay(&mut self) -> Duration {
        let i = self.next.min(DELAYS_SEC.len() - 1);
        self.next = (self.next + 1).min(DELAYS_SEC.len() - 1);
        Duration::from_secs(DELAYS_SEC[i])
    }

    /// 待ち時間を最初（1 秒）に戻す。
    pub fn reset(&mut self) {
        self.next = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_grow_then_stay_at_fifteen_without_limit() {
        let mut b = Backoff::new();
        let got: Vec<u64> = (0..1000).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(&got[..7], &[1, 2, 4, 8, 15, 15, 15]);
        assert!(got[5..].iter().all(|&d| d == 15));
    }

    #[test]
    fn reset_goes_back_to_one_second() {
        let mut b = Backoff::new();
        b.next_delay();
        b.next_delay();
        b.next_delay();
        b.reset();
        assert_eq!(b.next_delay(), Duration::from_secs(1));
    }
}
