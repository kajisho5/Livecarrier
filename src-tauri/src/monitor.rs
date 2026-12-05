//! 送っている映像の監視（#14、設計書 8.1・8.5）。窓のスレッドで動かし、送出役には何も頼まない。
//!
//! - 送出役の状態にある監視の口を、取り込み・圧縮の処理が動いているときだけ読む
//! - 監視の FFmpeg の起動・起動し直し・止めることと、画像と音量の読み取りは `livecarrier_sender::monitor`
//! - 画面は 0.5 秒ごとに [`View`] を受け取り、画像が新しくなったときだけ JPEG を受け取る

use livecarrier_core::ipc::{CaptureView, Status};
use livecarrier_core::monitor::State;
use livecarrier_sender::monitor::{Snapshot, Watcher};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 監視を見直す間隔。
const TICK: Duration = Duration::from_millis(250);
/// 監視のスレッドがこれより長く書いていなければ、動いていないとみなす。
const THREAD_STALE: Duration = Duration::from_secs(2);

/// 画面に渡す監視の様子。
#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub state: State,
    /// 出している画像が何枚目か（画像を出さないときは `None`）。画面は変わったときだけ画像を受け取る。
    pub image: Option<u64>,
    /// 左右の音量（dBFS）。新しい値がない側は `None`。
    pub left_db: Option<f32>,
    pub right_db: Option<f32>,
}

impl View {
    pub fn off() -> Self {
        Self {
            state: State::Off,
            image: None,
            left_db: None,
            right_db: None,
        }
    }
}

/// 監視のスレッドと画面が分け合うもの。
#[derive(Default)]
pub struct Latest {
    view: Option<View>,
    jpeg: Option<Arc<Vec<u8>>>,
    /// 監視のスレッドが最後に書いた時刻。スレッドが動いていなければ `None` か古い時刻。
    at: Option<Instant>,
}

impl Latest {
    /// 画面に渡す様子。監視のスレッドが動いていない（起動できなかった・落ちた）ときは、
    /// 送っていれば「止まっています」、送っていなければ「送っていない」にする。古い画像は出さない。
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

/// 監視の口：送出の最中で、取り込み・圧縮の処理が動いているときだけ。
pub fn port_of(status: Option<&Status>) -> Option<u16> {
    status
        .filter(|s| s.session.is_some() && s.capture == CaptureView::Running)
        .and_then(|s| s.out.monitor_port)
}

/// 監視のスレッド。`status` で送出役の最新の状態を読み、`latest` に出すものを書く。
pub fn run(
    ffmpeg: PathBuf,
    sender: PathBuf,
    runtime_dir: PathBuf,
    status: impl Fn() -> Option<u16>,
    latest: Arc<Mutex<Latest>>,
) {
    let mut watcher = Watcher::new(ffmpeg, sender, &runtime_dir);
    loop {
        watcher.want(status());
        watcher.tick();
        let snap: Snapshot = watcher.snapshot();
        {
            let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
            l.at = Some(Instant::now());
            l.view = Some(View {
                state: snap.shown.state,
                image: snap.image.as_ref().map(|(n, _)| *n),
                left_db: snap.levels[0],
                right_db: snap.levels[1],
            });
            l.jpeg = snap.image.map(|(_, bytes)| bytes);
        }
        std::thread::sleep(TICK);
    }
}
