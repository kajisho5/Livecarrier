//! 窓が動かす監視の FFmpeg（送っている映像 #14、戻りの映像 #15）に共通のこと。
//!
//! - 窓が消えても監視の FFmpeg を残さない。送出役と同じしくみを使う
//!   - Windows：閉じると中の処理を止めるジョブに、監視の FFmpeg だけを入れる。窓が消えると OS が閉じる
//!   - macOS：送出役の実行ファイルを見張り役（`--guard`）としてはさむ。窓が消えて標準入力が閉じると、見張り役が FFmpeg を止める。
//!     見張り役の控えは、監視ごとに送出役の置き場とは別のフォルダに置く（送出役が立ち上がるときに監視を止めないため。
//!     控えから監視の FFmpeg の番号を読むため）
//! - 同梱の FFmpeg の指紋は、最初に起動するときに一度だけ確かめる。合わなければ起動しない

use crate::hash::check_pinned;
use livecarrier_core::pinned;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

/// 監視の FFmpeg を起動するのに使うもの。
pub(crate) struct Launcher {
    ffmpeg: PathBuf,
    /// 見張り役に使う送出役の実行ファイル（macOS）。
    sender: PathBuf,
    /// 見張り役の控えの置き場（macOS）。
    dir: PathBuf,
    /// 指紋を確かめた結果（最初に起動するときに一度だけ確かめる）。
    pinned_ok: Option<bool>,
}

impl Launcher {
    /// `folder` は置き場の中の、この監視の控えのフォルダの名前。前の窓のときに見張り役ごと消えて残った監視の FFmpeg を止める。
    pub(crate) fn new(ffmpeg: PathBuf, sender: PathBuf, runtime_dir: &Path, folder: &str) -> Self {
        let dir = runtime_dir.join(folder);
        #[cfg(unix)]
        {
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
        }
    }

    /// 同梱の FFmpeg の指紋が合うか（最初の1回だけ確かめる）。
    pub(crate) fn pinned(&mut self) -> bool {
        let ffmpeg = &self.ffmpeg;
        *self.pinned_ok.get_or_insert_with(|| {
            pinned::ffmpeg_for_this_build().is_some_and(|pin| check_pinned(ffmpeg, &pin).is_ok())
        })
    }

    /// 指紋が合わず、起動しないと決めたか。
    pub(crate) fn not_pinned(&self) -> bool {
        self.pinned_ok == Some(false)
    }

    /// 監視の FFmpeg を起動する。標準出力と標準エラーは呼び出し側が読む。
    pub(crate) fn spawn(
        &self,
        args: &[String],
    ) -> std::io::Result<(Proc, ChildStdout, ChildStderr)> {
        let mut command = command(&self.ffmpeg, &self.sender, &self.dir, args);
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
        Ok((
            Proc {
                child: Some(child),
                stdin,
                #[cfg(windows)]
                _job: job,
                started: Instant::now(),
            },
            stdout,
            stderr,
        ))
    }

    /// 監視の FFmpeg の番号（自動確認で強制終了するため）。Windows では直接起動した処理、macOS では見張り役の控えから読む。
    #[cfg(windows)]
    pub(crate) fn ffmpeg_pid(&self, p: &Proc) -> Option<u32> {
        p.child.as_ref().map(Child::id)
    }

    #[cfg(unix)]
    pub(crate) fn ffmpeg_pid(&self, _p: &Proc) -> Option<u32> {
        // 控えは動いている監視の FFmpeg の分だけ（終わると見張り役が消す）。いちばん新しいものを読む
        std::fs::read_dir(&self.dir)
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
}

/// 監視の処理1つ（macOS では見張り役ごと）。落とすと止める。
pub(crate) struct Proc {
    /// 片付けるときに取り出す（macOS では終わりを別のスレッドで待つため）。
    child: Option<Child>,
    /// 見張り役の標準入力（macOS）。閉じると見張り役が FFmpeg に `q` を送って止める。
    stdin: Option<ChildStdin>,
    #[cfg(windows)]
    _job: crate::win::Job,
    pub(crate) started: Instant,
}

impl Proc {
    /// 終わったか（終わりを確かめられないときも終わったとみなす）。
    pub(crate) fn ended(&mut self) -> bool {
        let child = self
            .child
            .as_mut()
            .expect("the child is taken only when dropped");
        matches!(child.try_wait(), Ok(Some(_)) | Err(_))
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

/// 標準エラーを1行ずつ読む。FFmpeg は行を \r で区切ることもあるので、\n までを読み、\r でも分ける。文字でない所は置き換える。
pub(crate) fn each_line(err: impl std::io::Read, mut f: impl FnMut(&str)) {
    use std::io::BufRead;
    let mut r = std::io::BufReader::new(err);
    let mut buf = Vec::new();
    while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
        for line in String::from_utf8_lossy(&buf).split('\r') {
            f(line);
        }
        buf.clear();
    }
}

/// 標準出力から JPEG を1枚ずつ取り出す。
pub(crate) fn each_jpeg(mut out: impl std::io::Read, mut f: impl FnMut(Vec<u8>)) {
    let mut splitter = livecarrier_core::monitor::JpegSplitter::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let read = match out.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(r) => r,
        };
        for image in splitter.push(&buf[..read]) {
            f(image);
        }
    }
}
