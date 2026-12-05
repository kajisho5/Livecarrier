//! 戻りの映像の警報（イシュー #16、設計書 8.2・9.2）。
//!
//! 戻りの判定（[`crate::detect::Finding`]）が出たら警報を上げ、上の帯に1文で出す（見本 L5）。
//! - 警報は自動で消さない。判定が消えても、「確認しました」を押すまで帯に残す（終わったことと、続いた秒数を出す）
//! - 確認した判定は、続いているあいだは上げ直さない。消えてからまた出たら上げ直す
//! - 上げているあいだに、まだ確認していない、より重い判定が出たら、そちらに替える
//! - 判定の重さは [`crate::detect::Detector::findings`] の順（受け取れない、静止、真っ黒、無音、片側だけ無音）

use crate::detect::{Finding, Side};
use serde::{Deserialize, Serialize};

/// 判定の種類（秒数を除いたもの）。重い順に並べる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    NotReceiving,
    Frozen,
    Black,
    Silent,
    OneSideSilent { side: Side },
}

impl Kind {
    pub fn of(f: &Finding) -> (Self, u64) {
        match *f {
            Finding::NotReceiving { seconds } => (Self::NotReceiving, seconds),
            Finding::Frozen { seconds } => (Self::Frozen, seconds),
            Finding::Black { seconds } => (Self::Black, seconds),
            Finding::Silent { seconds } => (Self::Silent, seconds),
            Finding::OneSideSilent { side, seconds } => (Self::OneSideSilent { side }, seconds),
        }
    }
}

/// 上げている警報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Raised {
    #[serde(flatten)]
    pub kind: Kind,
    /// 戻りを受け取る配信先の名前。
    pub label: String,
    /// 判定が始まった時刻（1970 年からのミリ秒、この PC の時計）。
    pub since_ms: u64,
    /// 続いた秒数（いまも続いていれば、いままでの秒数）。
    pub seconds: u64,
    /// いまも続いているか。
    pub ongoing: bool,
}

/// 警報の移り変わり。窓が 0.25 秒ごとに判定を渡す。
#[derive(Debug, Clone, Default)]
pub struct Alarm {
    raised: Option<Raised>,
    /// 確認した判定のうち、まだ続いているもの。
    seen: Vec<Kind>,
}

impl Alarm {
    pub fn new() -> Self {
        Self::default()
    }

    /// いまの判定（重い順）を渡す。見ていないときは空を渡す（上げている警報は残る）。
    pub fn update(&mut self, label: &str, findings: &[Finding], now_ms: u64) {
        let now: Vec<(Kind, u64)> = findings.iter().map(Kind::of).collect();
        // 消えた判定は、また出たら上げ直す
        self.seen.retain(|k| now.iter().any(|(n, _)| n == k));
        if let Some(r) = self.raised.as_mut() {
            match now.iter().find(|(k, _)| *k == r.kind) {
                Some((_, secs)) if r.ongoing => r.seconds = *secs,
                Some(_) => {}
                None => r.ongoing = false,
            }
        }
        let Some((kind, secs)) = now.iter().copied().find(|(k, _)| !self.seen.contains(k)) else {
            return;
        };
        let replace = match &self.raised {
            None => true,
            // 終わった警報は、新しい判定に替える。続いている警報は、より重い判定にだけ替える
            Some(r) => kind != r.kind && (!r.ongoing || kind < r.kind),
        };
        if replace {
            self.raised = Some(Raised {
                kind,
                label: label.to_owned(),
                since_ms: now_ms.saturating_sub(secs.saturating_mul(1000)),
                seconds: secs,
                ongoing: true,
            });
        }
    }

    /// 「確認しました」。帯を消し、いま出ている判定は続いているあいだ上げ直さない。
    pub fn acknowledge(&mut self, findings: &[Finding]) {
        self.raised = None;
        for (k, _) in findings.iter().map(Kind::of) {
            if !self.seen.contains(&k) {
                self.seen.push(k);
            }
        }
    }

    /// 帯に出す警報。
    pub fn raised(&self) -> Option<&Raised> {
        self.raised.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_764_900_000_000;

    fn ms(s: u64) -> u64 {
        T0 + s * 1000
    }

    #[test]
    fn a_finding_raises_the_alarm_and_it_stays_after_the_finding_ends() {
        let mut a = Alarm::new();
        a.update("Example Live", &[], ms(0));
        assert_eq!(a.raised(), None);
        a.update("Example Live", &[Finding::Frozen { seconds: 10 }], ms(20));
        let r = a.raised().expect("raised").clone();
        assert_eq!(r.kind, Kind::Frozen);
        assert_eq!(r.label, "Example Live");
        assert_eq!(r.since_ms, ms(10));
        assert!(r.ongoing);
        a.update("Example Live", &[Finding::Frozen { seconds: 12 }], ms(22));
        assert_eq!(a.raised().map(|r| r.seconds), Some(12));
        // 判定が消えても、確認するまで残す。続いた秒数は最後の値のまま
        a.update("Example Live", &[], ms(23));
        let r = a.raised().expect("still raised");
        assert!(!r.ongoing);
        assert_eq!(r.seconds, 12);
        a.update("Example Live", &[], ms(600));
        assert!(a.raised().is_some());
    }

    #[test]
    fn acknowledging_clears_it_until_the_finding_comes_back() {
        let mut a = Alarm::new();
        let frozen = [Finding::Frozen { seconds: 10 }];
        a.update("Example Live", &frozen, ms(10));
        a.acknowledge(&frozen);
        assert_eq!(a.raised(), None);
        // 続いているあいだは上げ直さない
        a.update("Example Live", &[Finding::Frozen { seconds: 30 }], ms(30));
        assert_eq!(a.raised(), None);
        // 消えてからまた出たら上げ直す
        a.update("Example Live", &[], ms(31));
        a.update("Example Live", &[Finding::Frozen { seconds: 10 }], ms(45));
        assert_eq!(a.raised().map(|r| r.kind), Some(Kind::Frozen));
    }

    #[test]
    fn a_heavier_finding_takes_over_but_a_lighter_one_does_not() {
        let mut a = Alarm::new();
        a.update("Example Live", &[Finding::Silent { seconds: 10 }], ms(10));
        a.update(
            "Example Live",
            &[
                Finding::Frozen { seconds: 10 },
                Finding::Silent { seconds: 12 },
            ],
            ms(12),
        );
        assert_eq!(a.raised().map(|r| r.kind), Some(Kind::Frozen));
        a.update(
            "Example Live",
            &[
                Finding::Frozen { seconds: 11 },
                Finding::Black { seconds: 10 },
            ],
            ms(13),
        );
        assert_eq!(a.raised().map(|r| r.kind), Some(Kind::Frozen));
    }

    #[test]
    fn an_ended_alarm_is_replaced_by_a_new_finding() {
        let mut a = Alarm::new();
        a.update(
            "Example Live",
            &[Finding::NotReceiving { seconds: 30 }],
            ms(30),
        );
        a.update("Example Live", &[], ms(40));
        a.update(
            "Example Live",
            &[Finding::OneSideSilent {
                side: Side::Right,
                seconds: 10,
            }],
            ms(60),
        );
        let r = a.raised().expect("raised");
        assert_eq!(r.kind, Kind::OneSideSilent { side: Side::Right });
        assert!(r.ongoing);
    }

    #[test]
    fn acknowledging_covers_every_finding_shown_at_that_time() {
        let mut a = Alarm::new();
        let both = [
            Finding::Frozen { seconds: 10 },
            Finding::Silent { seconds: 10 },
        ];
        a.update("Example Live", &both, ms(10));
        a.acknowledge(&both);
        a.update("Example Live", &[Finding::Silent { seconds: 20 }], ms(20));
        assert_eq!(a.raised(), None);
        a.update(
            "Example Live",
            &[
                Finding::Black { seconds: 10 },
                Finding::Silent { seconds: 21 },
            ],
            ms(21),
        );
        assert_eq!(a.raised().map(|r| r.kind), Some(Kind::Black));
    }

    #[test]
    fn it_is_written_for_the_screen_with_the_kind_flattened() {
        let mut a = Alarm::new();
        a.update(
            "Example Live",
            &[Finding::OneSideSilent {
                side: Side::Left,
                seconds: 10,
            }],
            ms(10),
        );
        let v = serde_json::to_value(a.raised().unwrap()).unwrap();
        assert_eq!(v["kind"], "one_side_silent");
        assert_eq!(v["side"], "left");
        assert_eq!(v["seconds"], 10);
        assert_eq!(v["ongoing"], true);
    }
}
