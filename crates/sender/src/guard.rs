//! macOS の見張り役（#43）。送出役が消えたら、FFmpeg を残さない。
//!
//! macOS には「親が消えたら子も止める」しくみがない。FFmpeg 8.1.4 は親が消えても動き続ける
//! （`SIGPIPE` を無視する。`fftools/ffmpeg.c`）。そこで送出役は FFmpeg を直接は起動せず、
//! 見張り役（送出役と同じ実行ファイルを `--guard` で起動したもの）をはさむ。
//!
//! - 見張り役の標準入力は送出役につながっている。送出役が書いたものは FFmpeg の標準入力へ渡す
//! - 標準入力が閉じたら（送出役が止めた、または送出役が消えた）、FFmpeg に `q` を送り、
//!   3 秒で終わらなければ強制終了する
//! - FFmpeg の標準出力と標準エラーは、そのまま送出役へ届く（見張り役を通らない）
//! - FFmpeg の番号を置き場に控え、終わったら消す。見張り役ごと消えたときに残った FFmpeg は、
//!   次に送出役が立ち上がるときに [`clean_leftovers`] が止める

use livecarrier_core::args::QUIT;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 送出役が止めてから（標準入力が閉じてから）、強制終了するまでの秒数（#8）。
pub const GRACE: Duration = Duration::from_secs(3);

const PID_PREFIX: &str = "ffmpeg-";
const PID_SUFFIX: &str = ".pid";

fn pid_file(runtime_dir: &Path, pid: u32) -> PathBuf {
    runtime_dir.join(format!("{PID_PREFIX}{pid}{PID_SUFFIX}"))
}

/// 見張り役として動く。`args` は `--guard` のあとの引数：置き場、FFmpeg、FFmpeg に渡す引数。
pub fn run(mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let (Some(runtime_dir), Some(ffmpeg)) = (args.next(), args.next()) else {
        eprintln!("livecarrier-sender: the guard needs a folder and a program");
        return ExitCode::from(2);
    };
    let runtime_dir = PathBuf::from(runtime_dir);
    let ffmpeg = PathBuf::from(ffmpeg);
    let mut child = match Command::new(&ffmpeg)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("livecarrier-sender: the guard could not start FFmpeg: {e}");
            return ExitCode::from(2);
        }
    };
    let pid = child.id();
    let record = pid_file(&runtime_dir, pid);
    if let Err(e) = std::fs::write(&record, ffmpeg.as_os_str().as_encoded_bytes()) {
        // 控えを残せなければ、見張り役ごと消えたときに片付けられない。始めない
        eprintln!("livecarrier-sender: the guard could not record FFmpeg: {e}");
        let _ = child.kill();
        let _ = child.wait();
        return ExitCode::from(2);
    }

    let closed = Arc::new(AtomicBool::new(false));
    let mut to_ffmpeg = child.stdin.take();
    {
        let closed = Arc::clone(&closed);
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            let mut stdin = io::stdin().lock();
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(w) = to_ffmpeg.as_mut() {
                            let _ = w.write_all(&buf[..n]).and_then(|_| w.flush());
                        }
                    }
                }
            }
            // 送出役が止めた、または消えた
            if let Some(w) = to_ffmpeg.as_mut() {
                let _ = w.write_all(QUIT).and_then(|_| w.flush());
            }
            closed.store(true, Ordering::SeqCst);
        });
    }

    let mut deadline: Option<Instant> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if closed.load(Ordering::SeqCst) {
            let d = *deadline.get_or_insert_with(|| Instant::now() + GRACE);
            if Instant::now() >= d {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = std::fs::remove_file(&record);
    match status.and_then(|s| s.code()) {
        Some(code) => ExitCode::from(code.clamp(0, 255) as u8),
        None => ExitCode::from(1),
    }
}

/// 前の送出役のときに残った FFmpeg を止める。控えにある番号の処理が、控えにある FFmpeg のときだけ止める
/// （番号が別の処理に使い回されていたら止めない）。止めた数を返す。
pub fn clean_leftovers(runtime_dir: &Path) -> io::Result<usize> {
    let mut stopped = 0;
    for entry in std::fs::read_dir(runtime_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(PID_PREFIX))
            .and_then(|n| n.strip_suffix(PID_SUFFIX))
            .and_then(|n| n.parse::<i32>().ok())
            .filter(|&p| p > 1)
        else {
            continue;
        };
        let recorded = std::fs::read(entry.path())?;
        if let Some(path) = program_of(pid) {
            if path.as_os_str().as_encoded_bytes() == recorded.as_slice() {
                // SAFETY: kill は番号と合図を受け取るだけ
                if unsafe { libc::kill(pid, libc::SIGKILL) } == 0 {
                    stopped += 1;
                }
            }
        }
        std::fs::remove_file(entry.path())?;
    }
    Ok(stopped)
}

/// 番号 `pid` の処理の実行ファイル。処理がなければ `None`。
fn program_of(pid: i32) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: buf の大きさを渡す
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }
}
