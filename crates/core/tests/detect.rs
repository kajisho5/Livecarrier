//! 戻りの映像の判定（#15）。見本は FFmpeg が戻りの監視の行で実際に書いた標準エラー（tests/data/README.md）。

use std::time::Duration;

use livecarrier_core::detect::{signal_of, Detector, Finding, Settings, Side, Signal};

fn settings() -> Settings {
    let two = Duration::from_secs(2);
    Settings {
        silence: two,
        freeze: two,
        black: two,
    }
}

/// 見本を流し込む。音の値は 0.1 秒ごとに左右の順で書かれるので、左の値ごとに 0.1 秒進める。
/// 画像は 1 秒に 1 枚なので、1 秒ごとに届いたことにする。
fn replay(text: &str) -> (Detector, Duration, Vec<Signal>) {
    let mut d = Detector::new(settings(), Duration::ZERO);
    let mut now = Duration::ZERO;
    let mut seen = Vec::new();
    for line in text.lines() {
        let Some(s) = signal_of(line) else { continue };
        if let Signal::Level { channel: 1, .. } = s {
            now += Duration::from_millis(100);
            if now.as_millis().is_multiple_of(1000) {
                d.image(now);
            }
        }
        d.signal(s, now);
        seen.push(s);
    }
    (d, now, seen)
}

fn levels(seen: &[Signal], channel: u8) -> Vec<f32> {
    seen.iter()
        .filter_map(|s| match *s {
            Signal::Level { channel: c, db } if c == channel => Some(db),
            _ => None,
        })
        .collect()
}

#[test]
fn a_normal_return_has_no_findings() {
    let (d, now, seen) = replay(include_str!("data/return/normal.txt"));
    assert!(now >= Duration::from_secs(4), "見本が短すぎる: {now:?}");
    // 1 kHz の -20 dBFS 前後の音が左右とも届いている
    for ch in [1, 2] {
        let l = levels(&seen, ch);
        assert!(!l.is_empty());
        assert!(
            l.iter().all(|db| (-30.0..-10.0).contains(db)),
            "{ch}: {l:?}"
        );
    }
    assert!(!seen
        .iter()
        .any(|s| matches!(s, Signal::BlackStart | Signal::FreezeStart)));
    assert_eq!(d.findings(now), Vec::new());
}

#[test]
fn a_black_silent_return_is_frozen_black_and_silent() {
    let (d, now, seen) = replay(include_str!("data/return/black_silent.txt"));
    assert!(seen.contains(&Signal::BlackStart));
    assert!(seen.contains(&Signal::FreezeStart));
    // 最後にまとめて書かれる `black_start:0 black_end:4.6` の行は読まない
    assert!(!seen.contains(&Signal::BlackEnd));
    // 無音は -inf と書かれ、いちばん小さい値として読む
    assert!(levels(&seen, 1).iter().all(|db| *db <= -60.0));
    let f = d.findings(now);
    assert!(
        matches!(
            f.as_slice(),
            [
                Finding::Frozen { .. },
                Finding::Black { .. },
                Finding::Silent { .. }
            ]
        ),
        "{f:?}"
    );
}

#[test]
fn a_frozen_gray_return_with_the_right_side_silent() {
    let (d, now, seen) = replay(include_str!("data/return/frozen_left_only.txt"));
    assert!(seen.contains(&Signal::FreezeStart));
    assert!(!seen.contains(&Signal::BlackStart));
    assert!(levels(&seen, 1)
        .iter()
        .all(|db| (-30.0..-10.0).contains(db)));
    assert!(levels(&seen, 2).iter().all(|db| *db <= -60.0));
    let f = d.findings(now);
    assert!(
        matches!(
            f.as_slice(),
            [
                Finding::Frozen { .. },
                Finding::OneSideSilent {
                    side: Side::Right,
                    ..
                }
            ]
        ),
        "{f:?}"
    );
}
