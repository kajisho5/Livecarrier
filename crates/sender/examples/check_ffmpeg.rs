//! 自動確認で使う（#53）。FFmpeg の実行ファイルが、固定したものと同じかを送出役と同じ方法で確かめる。
//!
//! 使い方：`check_ffmpeg <FFmpeg の実行ファイル> <windows-x86_64|macos-arm64>`
//! 同じなら終了コード 0、違えば 1。ファイル全体の値と、macOS では署名を除いた中身の値も書く。

use livecarrier_core::macho;
use livecarrier_core::pinned::FFMPEG;
use livecarrier_sender::hash::{check_pinned, sha256_file};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(path), Some(target)) = (args.next().map(PathBuf::from), args.next()) else {
        eprintln!("usage: check_ffmpeg <ffmpeg> <windows-x86_64|macos-arm64>");
        return ExitCode::from(2);
    };
    let Some(pinned) = FFMPEG.iter().find(|p| p.target == target) else {
        eprintln!("unknown target {target}");
        return ExitCode::from(2);
    };
    match sha256_file(&path) {
        Ok(h) => println!("whole file:        {h}"),
        Err(e) => println!("whole file:        cannot read ({e})"),
    }
    if pinned.without_signature.is_some() {
        match std::fs::read(&path).map(|b| macho::without_signature(&b)) {
            Ok(Ok(code)) => {
                let h: String = Sha256::digest(&code)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                println!("without signature: {h}");
            }
            Ok(Err(p)) => println!("without signature: not readable ({p:?})"),
            Err(e) => println!("without signature: cannot read ({e})"),
        }
    }
    match check_pinned(&path, pinned) {
        Ok(()) => {
            println!("same as the pinned FFmpeg for {target}");
            ExitCode::SUCCESS
        }
        Err(r) => {
            println!("NOT the pinned FFmpeg for {target}: {r:?}");
            ExitCode::from(1)
        }
    }
}
