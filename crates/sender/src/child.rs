//! FFmpeg の起動・停止・見張り（#8）。
//!
//! - 標準出力の進み具合は1まとまりずつ読み、呼び出し側へ渡す
//! - 標準エラーは終わり方を見分けるために最後の行だけ覚える。そのままは記録に出さない（キーを含みうる）。
//!   行ごとに `on_stderr` へ渡す。受け取った側が伏せ字を通して FFmpeg の出力のファイルに書く（#13）
//! - 止めるときはまず `q` を送り、3 秒で終わらなければ強制終了する
//!   - Windows：送出役が強制終了する
//!   - macOS：見張り役（[`crate::guard`]）が、標準入力が閉じてから 3 秒で強制終了する

use livecarrier_core::args::QUIT;
use livecarrier_core::progress::{Block, Reader};
use livecarrier_core::redact::CommandLine;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 止めると言ってから、強制終了するまでの秒数（#8）。
pub const GRACE: Duration = Duration::from_secs(3);

/// 覚えておく標準エラーの行の数。
const STDERR_TAIL: usize = 40;

/// 動いている FFmpeg（macOS では見張り役ごと）。
pub struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    stderr_done: Arc<AtomicBool>,
    kill_at: Option<Instant>,
}

/// FFmpeg を起動する。`on_block` は進み具合のまとまりごとに、`on_stderr` は標準エラーの 1 行ごとに、
/// 読み取りのスレッドから呼ばれる。`on_stderr` が受け取る行はキーを含みうるので、伏せ字を通さずに残さない。
pub fn spawn(
    ffmpeg: &Path,
    line: &CommandLine,
    runtime_dir: &Path,
    on_block: impl Fn(Block) + Send + 'static,
    on_stderr: impl Fn(&str) + Send + 'static,
) -> std::io::Result<Proc> {
    let mut command = command(ffmpeg, line, runtime_dir)?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    std::thread::spawn(move || {
        let mut reader = Reader::new();
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Some(block) = reader.push_line(&line) {
                on_block(block);
            }
        }
    });
    let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL)));
    let stderr_done = Arc::new(AtomicBool::new(false));
    {
        let tail = Arc::clone(&stderr_tail);
        let done = Arc::clone(&stderr_done);
        std::thread::spawn(move || {
            let mut r = BufReader::new(stderr);
            let mut buf = Vec::new();
            // FFmpeg は進み具合の行を \r で区切ることがあるので、\n までを1行として扱い、文字でない所は置き換える
            while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                let text = String::from_utf8_lossy(&buf).trim_end().to_owned();
                buf.clear();
                if text.is_empty() {
                    continue;
                }
                on_stderr(&text);
                let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                if t.len() == STDERR_TAIL {
                    t.pop_front();
                }
                t.push_back(text);
            }
            done.store(true, Ordering::SeqCst);
        });
    }
    let stdin = child.stdin.take();
    Ok(Proc {
        child,
        stdin,
        stderr_tail,
        stderr_done,
        kill_at: None,
    })
}

#[cfg(windows)]
fn command(ffmpeg: &Path, line: &CommandLine, _runtime_dir: &Path) -> std::io::Result<Command> {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(ffmpeg);
    c.args(line.args_for_spawn())
        .creation_flags(crate::win::CREATE_NO_WINDOW);
    Ok(c)
}

#[cfg(unix)]
fn command(ffmpeg: &Path, line: &CommandLine, runtime_dir: &Path) -> std::io::Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--guard")
        .arg(runtime_dir)
        .arg(ffmpeg)
        .args(line.args_for_spawn());
    Ok(c)
}

impl Proc {
    /// 穏やかに止める：`q` を送って標準入力を閉じる。[`GRACE`] のあとも動いていれば、[`Proc::poll`] が強制終了する。
    pub fn stop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(QUIT).and_then(|_| stdin.flush());
        }
        self.kill_at.get_or_insert_with(|| Instant::now() + GRACE);
    }

    /// 終わったかを見る。終わっていれば、終わり方と標準エラーの最後の行を返す。
    pub fn poll(&mut self) -> Option<(Option<ExitStatus>, Vec<String>)> {
        let status = match self.child.try_wait() {
            Ok(Some(s)) => Some(s),
            Ok(None) => {
                if self.kill_at.is_some_and(|t| Instant::now() >= t) {
                    // macOS では見張り役を通して止めている。見張り役が止まらないときだけ、見張り役を止める
                    let overdue =
                        cfg!(windows) || self.kill_at.is_some_and(|t| Instant::now() >= t + GRACE);
                    if overdue {
                        let _ = self.child.kill();
                    }
                }
                return None;
            }
            Err(_) => None,
        };
        // 標準エラーの最後の行を読み終えるのを、少しだけ待つ
        let wait_until = Instant::now() + Duration::from_millis(300);
        while !self.stderr_done.load(Ordering::SeqCst) && Instant::now() < wait_until {
            std::thread::sleep(Duration::from_millis(10));
        }
        let tail = self
            .stderr_tail
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect();
        Some((status, tail))
    }
}
