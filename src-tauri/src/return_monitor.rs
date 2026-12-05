//! 戻りの映像の監視（#15、設計書 8.2・8.5）。窓のスレッドで動かし、送出役には何も頼まない。
//!
//! - 送出の最中と待機のあいだ（#18）だけ、その現場ファイルの「戻り」（[`detect::target`]）を読む。画面の「戻り」の見出しと同じ配信先
//! - 監視の FFmpeg の起動・起動し直し・止めることと、画像と判定は `livecarrier_sender::return_watch`
//! - 画面は 0.5 秒ごとに [`View`] を受け取り、画像が新しくなったときだけ JPEG を受け取る
//! - 戻りの URL は記録に出さない（キーや合言葉が入ることがある）
//! - 判定から警報（#16、中核の [`Alarm`]）を上げ、画面の上の帯に出す。「確認しました」（[`Latest::acknowledge`]）を押すまで残す

use livecarrier_core::alarm::{Alarm, Raised};
use livecarrier_core::detect::{self, Finding, State, Target};
use livecarrier_core::ipc::Status;
use livecarrier_core::profile;
use livecarrier_sender::return_watch::ReturnWatcher;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 監視を見直す間隔。
const TICK: Duration = Duration::from_millis(250);
/// 監視のスレッドがこれより長く書いていなければ、動いていないとみなす。
const THREAD_STALE: Duration = Duration::from_secs(2);

/// 画面に渡す戻りの様子。
#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub state: State,
    /// 出している画像が何枚目か（画像を出さないときは `None`）。
    pub image: Option<u64>,
    /// 判定（重い順）。見ていないときは空。
    pub findings: Vec<Finding>,
    /// 上の帯に出す警報（#16）。確認するまで残る。
    pub alarm: Option<Raised>,
    /// 警報音を鳴らすか（現場ファイルの `monitor.alarm_sound`。送っていないときは前の値）。
    pub sound: bool,
}

impl View {
    fn off() -> Self {
        Self {
            state: State::Off,
            image: None,
            findings: Vec::new(),
            alarm: None,
            sound: false,
        }
    }
}

/// 監視のスレッドと画面が分け合うもの。
#[derive(Default)]
pub struct Latest {
    view: Option<View>,
    jpeg: Option<Arc<Vec<u8>>>,
    /// 監視のスレッドが最後に書いた時刻。
    at: Option<Instant>,
    alarm: Alarm,
    sound: bool,
}

impl Latest {
    /// 画面に渡す様子。監視のスレッドが動いていない（起動できなかった・落ちた）ときは、
    /// 見るべきなら「止まっています」、そうでなければ「見ていない」にする。古い画像も判定も出さない。
    /// 警報は、スレッドが動いていなくても出す（自動で消さない）。
    pub fn view(&self, wanted: bool) -> View {
        let mut v = match (&self.view, self.at) {
            (Some(v), Some(at)) if at.elapsed() <= THREAD_STALE => v.clone(),
            _ => View {
                state: if wanted { State::Stopped } else { State::Off },
                ..View::off()
            },
        };
        v.alarm = self.alarm.raised().cloned();
        v.sound = self.sound;
        v
    }

    /// 「確認しました」。いま出ている判定は、続いているあいだ上げ直さない。
    pub fn acknowledge(&mut self) {
        let findings = self
            .view
            .as_ref()
            .map(|v| v.findings.clone())
            .unwrap_or_default();
        self.alarm.acknowledge(&findings);
    }

    /// 出している画像（JPEG）。出していなければ `None`。
    pub fn jpeg(&self, wanted: bool) -> Option<Arc<Vec<u8>>> {
        self.view(wanted).image.and(self.jpeg.clone())
    }
}

/// 見る戻りと、警報音を鳴らすか：送出の最中か待機のバックアップとして待っているあいだで（#18）、その現場ファイルに戻りの URL があるとき。
/// 送出役の状態にある現場ファイルの中身を読み直さずに済むよう、前の中身と同じなら前の答えを返す。
#[derive(Default)]
pub struct TargetOf {
    last: Option<(String, Option<(Target, bool)>)>,
}

impl TargetOf {
    pub fn get(&mut self, status: Option<&Status>) -> Option<(Target, bool)> {
        // 待機のバックアップとして待っているあいだも、待っている現場ファイルの戻りを見る（#18。引き継ぐかを決めるのに使う）
        let status = status?;
        let text = &status
            .session
            .as_ref()
            .or_else(|| status.pair.as_ref().and_then(|p| p.standby.as_ref()))?
            .profile;
        match &self.last {
            Some((t, target)) if t == text => target.clone(),
            _ => {
                let target = profile::read(text)
                    .ok()
                    .and_then(|p| detect::target(&p).map(|t| (t, p.monitor.alarm_sound)));
                self.last = Some((text.clone(), target.clone()));
                target
            }
        }
    }
}

/// 見るべきか（画面が受け取るときに使う）。
pub fn wanted(status: Option<&Status>) -> bool {
    TargetOf::default().get(status).is_some()
}

/// 監視のスレッド。`target` で見る戻りを読み、`latest` に出すものを書く。
pub fn run(
    ffmpeg: PathBuf,
    sender: PathBuf,
    runtime_dir: PathBuf,
    mut target: impl FnMut() -> Option<(Target, bool)>,
    latest: Arc<Mutex<Latest>>,
) {
    let mut watcher = ReturnWatcher::new(ffmpeg, sender, &runtime_dir);
    loop {
        let wanted = target();
        let label = wanted
            .as_ref()
            .map(|(t, _)| t.label.clone())
            .unwrap_or_default();
        let sound = wanted.as_ref().map(|(_, s)| *s);
        watcher.want(wanted.map(|(t, _)| t));
        watcher.tick();
        let snap = watcher.snapshot();
        {
            let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
            l.at = Some(Instant::now());
            l.alarm.update(&label, &snap.findings, now_ms());
            if let Some(s) = sound {
                l.sound = s;
            }
            l.view = Some(View {
                state: snap.state,
                image: snap.image.as_ref().map(|(n, _)| *n),
                findings: snap.findings,
                alarm: None,
                sound: false,
            });
            l.jpeg = snap.image.map(|(_, bytes)| bytes);
        }
        std::thread::sleep(TICK);
    }
}

/// この PC の時計（1970 年からのミリ秒）。時計が 1970 年より前なら 0。
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watching(findings: Vec<Finding>) -> View {
        View {
            state: State::Watching,
            image: Some(1),
            findings,
            alarm: None,
            sound: false,
        }
    }

    /// 判定が出て警報が上がり、判定が消えても残り、「確認しました」で消える（#16）。
    #[test]
    fn the_alarm_stays_until_it_is_acknowledged() {
        let mut l = Latest::default();
        let frozen = vec![Finding::Frozen { seconds: 10 }];
        l.alarm.update("Example Live", &frozen, 1_000_000);
        l.view = Some(watching(frozen));
        l.at = Some(Instant::now());
        l.sound = true;
        let v = l.view(true);
        assert_eq!(
            v.alarm.as_ref().map(|a| a.label.as_str()),
            Some("Example Live")
        );
        assert!(v.sound);

        // 判定が消えても残る
        l.alarm.update("Example Live", &[], 1_002_000);
        l.view = Some(watching(Vec::new()));
        assert!(l.view(true).alarm.is_some_and(|a| !a.ongoing));

        l.acknowledge();
        assert!(l.view(true).alarm.is_none());
    }

    /// 監視のスレッドが止まっていても、上げた警報は消さない。
    #[test]
    fn a_stopped_monitor_thread_does_not_clear_the_alarm() {
        let mut l = Latest::default();
        l.alarm
            .update("Example Live", &[Finding::Black { seconds: 10 }], 1_000_000);
        let v = l.view(true);
        assert_eq!(v.state, State::Stopped);
        assert!(v.alarm.is_some());
    }

    /// 確認したときに出ていた判定は、続いているあいだ上げ直さない。
    #[test]
    fn acknowledging_uses_the_findings_shown_at_that_time() {
        let mut l = Latest::default();
        let silent = vec![Finding::Silent { seconds: 10 }];
        l.alarm.update("Example Live", &silent, 1_000_000);
        l.view = Some(watching(silent));
        l.at = Some(Instant::now());
        l.acknowledge();
        l.alarm.update(
            "Example Live",
            &[Finding::Silent { seconds: 11 }],
            1_001_000,
        );
        assert!(l.view(true).alarm.is_none());
    }
}
