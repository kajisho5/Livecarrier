//! 送っている映像の監視の処理を動かす（#14、設計書 8.1・8.5）。窓が使う。送出役の処理の中では動かさない。
//!
//! - 送出役が知らせる監視の口（[`livecarrier_core::ipc::OutView::monitor_port`]）を、同梱の FFmpeg で読む
//! - 行は中核の [`livecarrier_core::monitor::line`]。画像は標準出力、音量は標準エラーから読む
//! - 送出役には何も頼まない。監視の処理が落ちても、[`livecarrier_core::monitor::RESTART_AFTER`] 待って起動し直すだけ
//! - 同梱の FFmpeg の指紋が合わなければ起動しない（「監視が止まっています」のまま）
//! - 窓が消えても監視の FFmpeg を残さない（[`crate::watch`]）。見張り役の控えは置き場の `monitor` フォルダに置く
//! - 自動確認で、窓の代わりを強制終了したあとに監視の FFmpeg が残らないことを確かめる（`scripts/verify/monitor_e2e.py`）

use crate::watch::{each_jpeg, each_line, Launcher, Proc};
use livecarrier_core::monitor::{self, Facts, Shown, RESTART_AFTER};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// 読み取りのスレッドが書き、窓が読む。
#[derive(Default)]
struct Latest {
    /// 最後の画像と、受け取った時刻、何枚目か。
    image: Option<(Instant, u64, Arc<Vec<u8>>)>,
    /// 左右の音量（dBFS）と、受け取った時刻。
    levels: [Option<(Instant, f32)>; 2],
}

/// いま出すもの。
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub shown: Shown,
    /// 画像（JPEG）と、何枚目か。出さないときは `None`。
    pub image: Option<(u64, Arc<Vec<u8>>)>,
    /// 左右の音量（dBFS）。新しい値がない側は `None`。
    pub levels: [Option<f32>; 2],
    /// 監視の FFmpeg の番号（自動確認で強制終了するため）。動いていなければ `None`。
    pub pid: Option<u32>,
}

/// 監視の処理を、送出役が知らせる口に合わせて起動・停止・起動し直す。
pub struct Watcher {
    launcher: Launcher,
    port: Option<u16>,
    proc: Option<(Proc, Arc<Mutex<Latest>>)>,
    /// 終わった処理を起動し直す時刻。
    restart_at: Option<Instant>,
    /// 起動した回数（自動確認で、起動し直したことを見るため）。
    starts: u32,
}

impl Watcher {
    /// `sender` は送出役の実行ファイル、`runtime_dir` は送出役と同じ置き場（macOS で見張り役に使う。Windows では使わない）。
    pub fn new(ffmpeg: PathBuf, sender: PathBuf, runtime_dir: &Path) -> Self {
        Self {
            launcher: Launcher::new(ffmpeg, sender, runtime_dir, "monitor"),
            port: None,
            proc: None,
            restart_at: None,
            starts: 0,
        }
    }

    /// 読む口を決める。送っていないとき・取り込み・圧縮の処理が動いていないときは `None`。
    /// 口が変わったら、前の処理を止めて起動し直す。
    pub fn want(&mut self, port: Option<u16>) {
        if port != self.port {
            self.port = port;
            self.proc = None;
            self.restart_at = None;
        }
    }

    /// 時間が進んだ。終わった処理を見つけ、待ってから起動し直す。
    pub fn tick(&mut self) {
        let Some(port) = self.port else {
            self.proc = None;
            return;
        };
        if let Some((p, _)) = self.proc.as_mut() {
            if p.ended() {
                self.proc = None;
                self.restart_at = Some(Instant::now() + RESTART_AFTER);
            }
            return;
        }
        if self.restart_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.restart_at = None;
        if !self.launcher.pinned() {
            return;
        }
        match spawn(&self.launcher, port) {
            Ok(p) => {
                self.starts += 1;
                self.proc = Some(p);
            }
            Err(e) => {
                eprintln!("livecarrier: could not start the monitor: {e}");
                self.restart_at = Some(Instant::now() + RESTART_AFTER);
            }
        }
    }

    /// 指紋が合わず、監視を起動しないと決めたか。
    pub fn not_pinned(&self) -> bool {
        self.launcher.not_pinned()
    }

    /// 起動した回数。
    pub fn starts(&self) -> u32 {
        self.starts
    }

    /// いま出すもの。古い画像・古い音量は出さない（中核の [`monitor::view`]）。
    pub fn snapshot(&self) -> Snapshot {
        let now = Instant::now();
        let (latest, started, pid) = match &self.proc {
            Some((p, latest)) => {
                let l = latest.lock().unwrap_or_else(|e| e.into_inner());
                (
                    Some((l.image.clone(), l.levels)),
                    Some(p.started),
                    self.launcher.ffmpeg_pid(p),
                )
            }
            None => (None, None, None),
        };
        let image = latest.as_ref().and_then(|(i, _)| i.clone());
        let levels = latest.map(|(_, l)| l).unwrap_or_default();
        let newest_level = levels.iter().flatten().map(|(at, _)| *at).max();
        let shown = monitor::view(Facts {
            wanted: self.port.is_some(),
            running: self.proc.is_some(),
            since_start: started.map(|s| now.duration_since(s)),
            image_age: image.as_ref().map(|(at, _, _)| now.duration_since(*at)),
            levels_age: newest_level.map(|at| now.duration_since(at)),
        });
        Snapshot {
            shown,
            image: image
                .filter(|_| shown.image)
                .map(|(_, n, bytes)| (n, bytes)),
            levels: levels.map(|l| {
                l.filter(|(at, _)| shown.levels && now.duration_since(*at) <= monitor::LEVELS_STALE)
                    .map(|(_, db)| db)
            }),
            pid,
        }
    }
}

fn spawn(launcher: &Launcher, port: u16) -> std::io::Result<(Proc, Arc<Mutex<Latest>>)> {
    let line = monitor::line(port);
    let (proc, stdout, stderr) = launcher.spawn(line.args_for_spawn())?;
    let latest = Arc::new(Mutex::new(Latest::default()));
    {
        let latest = Arc::clone(&latest);
        std::thread::spawn(move || {
            let mut n = 0u64;
            each_jpeg(stdout, |image| {
                n += 1;
                let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
                l.image = Some((Instant::now(), n, Arc::new(image)));
            });
        });
    }
    {
        let latest = Arc::clone(&latest);
        std::thread::spawn(move || {
            each_line(stderr, |line| {
                if let Some((channel, db)) = monitor::level_of(line) {
                    let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
                    l.levels[usize::from(channel - 1)] = Some((Instant::now(), db));
                }
            });
        });
    }
    Ok((proc, latest))
}
