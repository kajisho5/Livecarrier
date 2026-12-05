//! 送っている映像の監視の処理を動かす（#14、設計書 8.1・8.5）。窓が使う。送出役の処理の中では動かさない。
//!
//! - 送出役が知らせる監視の口（[`livecarrier_core::ipc::OutView::monitor_port`]）を、同梱の FFmpeg で読む
//! - 行は中核の [`livecarrier_core::monitor::line`]。画像は標準出力、音量は標準エラーから読む
//! - 送出役には何も頼まない。監視の処理が落ちても、[`livecarrier_core::monitor::RESTART_AFTER`] 待って起動し直すだけ
//! - 同梱の FFmpeg の指紋が合わなければ起動しない（「監視が止まっています」のまま）
//! - 窓が消えても監視の FFmpeg を残さない。送出役と同じしくみを使う
//!   - Windows：閉じると中の処理を止めるジョブに、監視の FFmpeg だけを入れる。窓が消えると OS が閉じる
//!   - macOS：送出役の実行ファイルを見張り役（`--guard`）としてはさむ。窓が消えて標準入力が閉じると、見張り役が FFmpeg を止める。
//!     見張り役の控えは、送出役の置き場とは別の `monitor` フォルダに置く（送出役が立ち上がるときに監視を止めないため）
//! - 自動確認で、窓の代わりを強制終了したあとに監視の FFmpeg が残らないことを確かめる（`scripts/verify/monitor_e2e.py`）

use crate::hash::check_pinned;
use livecarrier_core::monitor::{self, Facts, JpegSplitter, Shown, RESTART_AFTER};
use livecarrier_core::pinned;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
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

/// 監視の処理1つ（macOS では見張り役ごと）。
struct Proc {
    /// 片付けるときに取り出す（macOS では終わりを別のスレッドで待つため）。
    child: Option<Child>,
    /// 見張り役の標準入力（macOS）。閉じると見張り役が FFmpeg に `q` を送って止める。
    stdin: Option<ChildStdin>,
    #[cfg(windows)]
    _job: crate::win::Job,
    started: Instant,
    latest: Arc<Mutex<Latest>>,
}

impl Proc {
    fn child(&mut self) -> &mut Child {
        self.child
            .as_mut()
            .expect("the child is taken only when dropped")
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if cfg!(windows) {
            // ジョブを閉じても止まるが、ここで止めて終わりを待つ
            let _ = child.kill();
            let _ = child.wait();
        } else {
            // 見張り役を強制終了すると FFmpeg が残る。標準入力を閉じて見張り役に止めさせ、終わりは別のスレッドで待つ
            self.stdin = None;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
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
    ffmpeg: PathBuf,
    /// 見張り役に使う送出役の実行ファイル（macOS）。
    sender: PathBuf,
    /// 見張り役の控えの置き場（macOS）。
    dir: PathBuf,
    /// 指紋を確かめた結果（最初に起動するときに一度だけ確かめる）。
    pinned_ok: Option<bool>,
    port: Option<u16>,
    proc: Option<Proc>,
    /// 終わった処理を起動し直す時刻。
    restart_at: Option<Instant>,
    /// 起動した回数（自動確認で、起動し直したことを見るため）。
    starts: u32,
}

impl Watcher {
    /// `sender` は送出役の実行ファイル、`runtime_dir` は送出役と同じ置き場（macOS で見張り役に使う。Windows では使わない）。
    pub fn new(ffmpeg: PathBuf, sender: PathBuf, runtime_dir: &Path) -> Self {
        let dir = runtime_dir.join("monitor");
        #[cfg(unix)]
        {
            // 前の窓のときに、見張り役ごと消えて残った監視の FFmpeg を止める
            if std::fs::create_dir_all(&dir).is_ok() {
                if let Err(e) = crate::guard::clean_leftovers(&dir) {
                    eprintln!("livecarrier: could not clean up an earlier monitor: {e}");
                }
            }
        }
        Self {
            ffmpeg,
            sender,
            dir,
            pinned_ok: None,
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
        if let Some(p) = self.proc.as_mut() {
            if matches!(p.child().try_wait(), Ok(Some(_)) | Err(_)) {
                self.proc = None;
                self.restart_at = Some(Instant::now() + RESTART_AFTER);
            }
            return;
        }
        if self.restart_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.restart_at = None;
        let ok = *self.pinned_ok.get_or_insert_with(|| {
            pinned::ffmpeg_for_this_build()
                .is_some_and(|pin| check_pinned(&self.ffmpeg, &pin).is_ok())
        });
        if !ok {
            return;
        }
        match spawn(&self.ffmpeg, &self.sender, &self.dir, port) {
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
        self.pinned_ok == Some(false)
    }

    /// 起動した回数。
    pub fn starts(&self) -> u32 {
        self.starts
    }

    /// いま出すもの。古い画像・古い音量は出さない（中核の [`monitor::view`]）。
    pub fn snapshot(&self) -> Snapshot {
        let now = Instant::now();
        let (latest, started, pid) = match &self.proc {
            Some(p) => {
                let l = p.latest.lock().unwrap_or_else(|e| e.into_inner());
                (
                    Some((l.image.clone(), l.levels)),
                    Some(p.started),
                    ffmpeg_pid(p, &self.dir),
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

/// 監視の FFmpeg の番号。Windows では直接起動した処理、macOS では見張り役の控えから読む。
#[cfg(windows)]
fn ffmpeg_pid(p: &Proc, _dir: &Path) -> Option<u32> {
    p.child.as_ref().map(Child::id)
}

#[cfg(unix)]
fn ffmpeg_pid(_p: &Proc, dir: &Path) -> Option<u32> {
    // 控えは動いている監視の FFmpeg の分だけ（終わると見張り役が消す）。いちばん新しいものを読む
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let pid = e
                .file_name()
                .to_str()?
                .strip_prefix("ffmpeg-")?
                .strip_suffix(".pid")?
                .parse::<u32>()
                .ok()?;
            Some((e.metadata().ok()?.modified().ok()?, pid))
        })
        .max()
        .map(|(_, pid)| pid)
}

#[cfg(windows)]
fn command(ffmpeg: &Path, _sender: &Path, _dir: &Path, args: &[String]) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(ffmpeg);
    c.args(args).creation_flags(crate::win::CREATE_NO_WINDOW);
    c
}

#[cfg(unix)]
fn command(ffmpeg: &Path, sender: &Path, dir: &Path, args: &[String]) -> Command {
    let mut c = Command::new(sender);
    c.arg("--guard").arg(dir).arg(ffmpeg).args(args);
    c
}

fn spawn(ffmpeg: &Path, sender: &Path, dir: &Path, port: u16) -> std::io::Result<Proc> {
    let line = monitor::line(port);
    let mut command = command(ffmpeg, sender, dir, line.args_for_spawn());
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    #[cfg(windows)]
    let job = match crate::win::Job::holding(&child) {
        Ok(j) => j,
        Err(e) => {
            // 窓が落ちたときに止められない処理は残さない
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let latest = Arc::new(Mutex::new(Latest::default()));
    {
        let latest = Arc::clone(&latest);
        std::thread::spawn(move || read_images(stdout, &latest));
    }
    {
        let latest = Arc::clone(&latest);
        std::thread::spawn(move || read_levels(stderr, &latest));
    }
    Ok(Proc {
        child: Some(child),
        stdin,
        #[cfg(windows)]
        _job: job,
        started: Instant::now(),
        latest,
    })
}

fn read_images(mut out: impl Read, latest: &Mutex<Latest>) {
    let mut splitter = JpegSplitter::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = 0u64;
    loop {
        let read = match out.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(r) => r,
        };
        for image in splitter.push(&buf[..read]) {
            n += 1;
            let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
            l.image = Some((Instant::now(), n, Arc::new(image)));
        }
    }
}

fn read_levels(err: impl Read, latest: &Mutex<Latest>) {
    let mut r = BufReader::new(err);
    let mut buf = Vec::new();
    // FFmpeg は行を \r で区切ることもあるので、\n までを読み、文字でない所は置き換える
    while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
        for line in String::from_utf8_lossy(&buf).split('\r') {
            if let Some((channel, db)) = monitor::level_of(line) {
                let mut l = latest.lock().unwrap_or_else(|e| e.into_inner());
                l.levels[usize::from(channel - 1)] = Some((Instant::now(), db));
            }
        }
        buf.clear();
    }
}
