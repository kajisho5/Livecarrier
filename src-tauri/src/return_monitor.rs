//! 戻りの映像の監視（#15、設計書 8.2・8.5）。窓のスレッドで動かし、送出役には何も頼まない。
//!
//! - 送出の最中だけ、送っている現場ファイルの「戻り」（[`detect::target`]）を読む。画面の「戻り」の見出しと同じ配信先
//! - 監視の FFmpeg の起動・起動し直し・止めることと、画像と判定は `livecarrier_sender::return_watch`
//! - 画面は 0.5 秒ごとに [`View`] を受け取り、画像が新しくなったときだけ JPEG を受け取る
//! - 戻りの URL は記録に出さない（キーや合言葉が入ることがある）

use livecarrier_core::detect::{self, Finding, State, Target};
use livecarrier_core::ipc::Status;
use livecarrier_core::profile;
use livecarrier_sender::return_watch::ReturnWatcher;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
}

impl View {
    fn off() -> Self {
        Self {
            state: State::Off,
            image: None,
            findings: Vec::new(),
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
}

impl Latest {
    /// 画面に渡す様子。監視のスレッドが動いていない（起動できなかった・落ちた）ときは、
    /// 見るべきなら「止まっています」、そうでなければ「見ていない」にする。古い画像も判定も出さない。
    pub fn view(&self, wanted: bool) -> View {
        match (&self.view, self.at) {
            (Some(v), Some(at)) if at.elapsed() <= THREAD_STALE => v.clone(),
            _ => View {
                state: if wanted { State::Stopped } else { State::Off },
                ..View::off()
            },
        }
    }

    /// 出している画像（JPEG）。出していなければ `None`。
    pub fn jpeg(&self, wanted: bool) -> Option<Arc<Vec<u8>>> {
        self.view(wanted).image.and(self.jpeg.clone())
    }
}

/// 見る戻り：送出の最中で、送っている現場ファイルに戻りの URL があるとき。
/// 送出役の状態にある現場ファイルの中身を読み直さずに済むよう、前の中身と同じなら前の答えを返す。
#[derive(Default)]
pub struct TargetOf {
    last: Option<(String, Option<Target>)>,
}

impl TargetOf {
    pub fn get(&mut self, status: Option<&Status>) -> Option<Target> {
        let text = &status?.session.as_ref()?.profile;
        match &self.last {
            Some((t, target)) if t == text => target.clone(),
            _ => {
                let target = profile::read(text).ok().as_ref().and_then(detect::target);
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
    mut target: impl FnMut() -> Option<Target>,
    latest: Arc<Mutex<Latest>>,
) {
    let mut watcher = ReturnWatcher::new(ffmpeg, sender, &runtime_dir);
    loop {
        watcher.want(target());
        watcher.tick();
        let snap = watcher.snapshot();
        {
            let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
            l.at = Some(Instant::now());
            l.view = Some(View {
                state: snap.state,
                image: snap.image.as_ref().map(|(n, _)| *n),
                findings: snap.findings,
            });
            l.jpeg = snap.image.map(|(_, bytes)| bytes);
        }
        std::thread::sleep(TICK);
    }
}
