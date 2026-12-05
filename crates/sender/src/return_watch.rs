//! 戻りの映像の監視の処理を動かす（#15、設計書 8.2・8.5）。窓が使う。送出役の処理の中では動かさない。
//!
//! - 戻りの URL を同梱の FFmpeg で読む。行は中核の [`detect::line`]。画像は標準出力、判定に使う値は標準エラーから読む
//! - 判定は中核の [`Detector`]。監視の FFmpeg を起動し直しても、同じ戻りを見ているあいだは作り直さない
//!   （戻りが届かずに FFmpeg が終わり、起動し直しているあいだも「受け取れない」の長さを数え続けるため）
//! - 送出役には何も頼まない。監視の処理が終わったら [`RESTART_AFTER`] 待って起動し直すだけ
//! - 窓が消えても監視の FFmpeg を残さない（[`crate::watch`]）。見張り役の控えは置き場の `return` フォルダに置く
//! - 戻りの URL にはキーや合言葉が入ることがあるので、記録・エラー文に出さない

use crate::watch::{each_jpeg, each_line, Launcher, Proc};
use livecarrier_core::detect::{self, Detector, Facts, Finding, State, Target};
use livecarrier_core::monitor::RESTART_AFTER;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 読み取りのスレッドが書き、窓が読む。見る戻りが変わったら作り直す。
struct Shared {
    /// いま動いている監視の処理の番号。起動し直す前の処理の読み残しを判定に混ぜないため。
    run: u64,
    detector: Detector,
    /// 最後の画像と、受け取った時刻、何枚目か。
    image: Option<(Instant, u64, Arc<Vec<u8>>)>,
    count: u64,
}

/// いま出すもの。
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub state: State,
    /// 画像（JPEG）と、何枚目か。出さないときは `None`。
    pub image: Option<(u64, Arc<Vec<u8>>)>,
    /// 判定（重い順）。見ていないときは空。
    pub findings: Vec<Finding>,
    /// 監視の FFmpeg の番号（自動確認で強制終了するため）。動いていなければ `None`。
    pub pid: Option<u32>,
}

/// 戻りの映像の監視の処理を、見る戻りに合わせて起動・停止・起動し直す。
pub struct ReturnWatcher {
    launcher: Launcher,
    /// 判定の時計の始まり。
    epoch: Instant,
    target: Option<Target>,
    shared: Arc<Mutex<Shared>>,
    proc: Option<Proc>,
    /// 終わった処理を起動し直す時刻。
    restart_at: Option<Instant>,
    /// 最後の起動に失敗したか。
    spawn_failed: bool,
    /// 起動した回数（自動確認で、起動し直したことを見るため）。
    starts: u32,
}

impl ReturnWatcher {
    /// `sender` は送出役の実行ファイル、`runtime_dir` は送出役と同じ置き場（macOS で見張り役に使う。Windows では使わない）。
    pub fn new(ffmpeg: PathBuf, sender: PathBuf, runtime_dir: &Path) -> Self {
        let epoch = Instant::now();
        Self {
            launcher: Launcher::new(ffmpeg, sender, runtime_dir, "return"),
            epoch,
            target: None,
            shared: Arc::new(Mutex::new(fresh(None, Duration::ZERO))),
            proc: None,
            restart_at: None,
            spawn_failed: false,
            starts: 0,
        }
    }

    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    /// 見る戻りを決める。送っていないとき・戻りの URL がないときは `None`。
    /// 変わったら、前の処理を止め、判定を始めから数え直す。
    pub fn want(&mut self, target: Option<Target>) {
        if target != self.target {
            self.proc = None;
            self.restart_at = None;
            self.spawn_failed = false;
            self.shared = Arc::new(Mutex::new(fresh(target.as_ref(), self.now())));
            self.target = target;
        }
    }

    /// 時間が進んだ。終わった処理を見つけ、待ってから起動し直す。
    pub fn tick(&mut self) {
        let Some(target) = self.target.as_ref() else {
            self.proc = None;
            return;
        };
        if let Some(p) = self.proc.as_mut() {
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
        let run = {
            let mut s = lock(&self.shared);
            s.run += 1;
            if s.run > 1 {
                // 新しい処理では、静止・黒の続きは分からない
                s.detector.restarted();
            }
            s.run
        };
        match spawn(&self.launcher, &target.url, run, &self.shared, self.epoch) {
            Ok(p) => {
                self.starts += 1;
                self.spawn_failed = false;
                self.proc = Some(p);
            }
            Err(e) => {
                // URL は出さない（キーや合言葉が入ることがある）
                eprintln!(
                    "livecarrier: could not start the return monitor: {}",
                    e.kind()
                );
                self.spawn_failed = true;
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

    /// いま出すもの。古い画像は出さない（中核の [`detect::view`]）。
    pub fn snapshot(&self) -> Snapshot {
        let now = self.now();
        let s = lock(&self.shared);
        let image_age = s.image.as_ref().map(|(at, _, _)| at.elapsed());
        let shown = detect::view(Facts {
            wanted: self.target.is_some(),
            can_run: !self.launcher.not_pinned() && !self.spawn_failed,
            starting: s.detector.starting(now),
            image_age,
        });
        Snapshot {
            state: shown.state,
            image: s
                .image
                .as_ref()
                .filter(|_| shown.image)
                .map(|(_, n, bytes)| (*n, Arc::clone(bytes))),
            findings: if shown.state == State::Watching {
                s.detector.findings(now)
            } else {
                Vec::new()
            },
            pid: self.proc.as_ref().and_then(|p| self.launcher.ffmpeg_pid(p)),
        }
    }
}

fn fresh(target: Option<&Target>, now: Duration) -> Shared {
    let settings = target.map_or(
        detect::Settings {
            silence: Duration::MAX,
            freeze: Duration::MAX,
            black: Duration::MAX,
        },
        |t| t.settings,
    );
    Shared {
        run: 0,
        detector: Detector::new(settings, now),
        image: None,
        count: 0,
    }
}

fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn(
    launcher: &Launcher,
    url: &str,
    run: u64,
    shared: &Arc<Mutex<Shared>>,
    epoch: Instant,
) -> std::io::Result<Proc> {
    let line = detect::line(url);
    let (proc, stdout, stderr) = launcher.spawn(line.args_for_spawn())?;
    {
        let shared = Arc::clone(shared);
        std::thread::spawn(move || {
            each_jpeg(stdout, |image| {
                let mut s = lock(&shared);
                if s.run != run {
                    return;
                }
                s.count += 1;
                let n = s.count;
                s.detector.image(epoch.elapsed());
                s.image = Some((Instant::now(), n, Arc::new(image)));
            });
        });
    }
    {
        let shared = Arc::clone(shared);
        std::thread::spawn(move || {
            each_line(stderr, |line| {
                if let Some(signal) = detect::signal_of(line) {
                    let mut s = lock(&shared);
                    if s.run == run {
                        s.detector.signal(signal, epoch.elapsed());
                    }
                }
            });
        });
    }
    Ok(proc)
}
