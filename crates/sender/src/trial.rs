//! 開始前の試し圧縮を動かす（#36、設計書 7.5）。窓が使う。送出役の処理の中では動かさない。
//!
//! - 同梱の FFmpeg の指紋を確かめてから、中核の [`livecarrier_core::args::trial`] の行で動かす
//! - `-progress` のまとまりを受け取った時刻と一緒に集め、判定は中核の [`livecarrier_core::trial::judge`] に任せる
//! - 送出を始める前にだけ呼ぶ（キャプチャ機器は同時に1つの処理からしか開けないことが多い。設計書 7.1）

use crate::hash::check_pinned;
use livecarrier_core::args::{self, Os, VideoEncoder, TRIAL_SECONDS};
use livecarrier_core::check::Picked;
use livecarrier_core::pinned;
use livecarrier_core::profile::Profile;
use livecarrier_core::progress::Reader;
use livecarrier_core::trial::{judge, Outcome, Sample, Why};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試し圧縮を打ち切るまでの時間（機器を開く・部品を用意する時間を含む）。
pub const TIMEOUT: Duration = Duration::from_secs(TRIAL_SECONDS as u64 + 20);
/// 読む標準エラーの上限。
const MAX_STDERR: u64 = 1 << 20;

/// 試した結果と、記録に残すもの。
pub struct Tried {
    pub outcome: Outcome,
    /// 受け取ったまとまり（自動確認で記録に残すため）。
    pub samples: Vec<Sample>,
    /// FFmpeg が書いた標準エラーの終わりの数行（キーは入らない行）。
    pub stderr_tail: Vec<String>,
}

/// 試し圧縮をする。`picked` は機器を使うときに FFmpeg に渡す識別。
pub fn run(
    ffmpeg: &Path,
    profile: &Profile,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> Tried {
    let not_run = |why: &str| Tried {
        outcome: Outcome::Unknown { why: Why::NotRun },
        samples: Vec::new(),
        stderr_tail: vec![why.to_owned()],
    };
    let Some(os) = Os::current() else {
        return not_run("this OS is not supported");
    };
    let Some(pin) = pinned::ffmpeg_for_this_build() else {
        return not_run("no pinned FFmpeg for this build");
    };
    if check_pinned(ffmpeg, &pin).is_err() {
        return not_run("the bundled FFmpeg does not match the pinned one");
    }
    let line = match args::trial(profile, os, encoder, picked) {
        Ok(l) => l,
        Err(problem) => return not_run(&format!("could not build the line: {problem:?}")),
    };
    match watch(ffmpeg, line.args_for_spawn(), TIMEOUT) {
        Ok((samples, ok, stderr)) => Tried {
            outcome: judge(&samples, ok, profile.video.fps.num, profile.video.fps.den),
            samples,
            stderr_tail: tail(&stderr, 8),
        },
        Err(why) => not_run(&why),
    }
}

fn tail(text: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| (*l).to_owned())
        .collect()
}

/// FFmpeg を動かし、進み具合を受け取った時刻と一緒に集める。終わるか `timeout` まで待ち、過ぎたら止める。
/// 返すのは、まとまり、0 で終わったか（`timeout` で止めたときは `true`）、標準エラー。
pub fn watch(
    ffmpeg: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<(Vec<Sample>, bool, String), String> {
    let mut command = Command::new(ffmpeg);
    command
        .args(args)
        // 標準入力はつないだままにする（閉じると FFmpeg が終わりの合図と取りうるため。`q` は書かない）
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW);
    }
    let began = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start FFmpeg: {e}"))?;
    let _stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let (samples_tx, samples_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = Reader::new();
        let mut samples = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Some(block) = reader.push_line(&line) {
                samples.push(Sample {
                    at_ms: began.elapsed().as_millis() as u64,
                    block,
                });
            }
        }
        let _ = samples_tx.send(samples);
    });
    let (err_tx, err_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.take(MAX_STDERR).read_to_end(&mut buf);
        let _ = err_tx.send(buf);
    });

    let deadline = began + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                // とても遅いPCでは、決めた秒数を圧縮しきる前に待ちきれなくなる。ここで止め、
                // それまでに届いた進み具合で決める（足りなければ中核が「分からない」にする）
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not watch FFmpeg: {e}"));
            }
        }
    };
    let samples = samples_rx
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| "could not read the progress to the end".to_owned())?;
    let stderr = err_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    // 自分で止めたときは、FFmpeg が失敗したのではないので「0 で終わった」と同じに扱う
    let ok = status.is_none_or(|s| s.success());
    Ok((samples, ok, String::from_utf8_lossy(&stderr).into_owned()))
}
