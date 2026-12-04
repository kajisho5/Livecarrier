//! 同梱の FFmpeg を1回だけ動かし、終わるのを待つ（機器の一覧 #9、圧縮の部品を試す #11）。

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 読む標準エラーの上限。
const MAX_OUTPUT: u64 = 1 << 20;

/// FFmpeg を1回動かす。0 で終わったかと、標準エラーを返す。`timeout` で打ち切る。
/// 失敗の文には、起動できなかった・待ちきれなかったことだけを書く。
pub(crate) fn run(
    ffmpeg: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<(bool, String), String> {
    let mut command = Command::new(ffmpeg);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start FFmpeg: {e}"))?;
    let stderr = child.stderr.take().expect("stderr is piped");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.take(MAX_OUTPUT).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("FFmpeg did not finish in {} s", timeout.as_secs()));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not watch FFmpeg: {e}"));
            }
        }
    };
    // 終わったあとに残りを読み切る。読み切れなければ、出力が途中までになる
    let bytes = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok((
        status.success(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}
