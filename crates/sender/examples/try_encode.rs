//! 自動確認（GitHub Actions）で、開始前の試し圧縮を同梱の FFmpeg とテスト信号で動かし、結果を書く（#36）。
//!
//! 使い方：`try_encode <ffmpeg> <圧縮の部品> <幅>x<高さ> <コマ数> <ビットレート（kbps）> [向き]`
//! （例：`try_encode ffmpeg.exe h264_mf 1920x1080 60000/1001 6000 clockwise`）。
//! 向きは `none`・`clockwise`・`counterclockwise`（#40）。書かなければ `none`。
//! 最後に `trial: ` に続けて、結果と実測の値を1行の JSON で書く。確かめられなかったときは 1 で終わる。

use livecarrier_core::args::VideoEncoder;
use livecarrier_core::ipc::encode;
use livecarrier_core::profile::{Audio, Fps, Input, Monitor, Profile, Role, Rotate, Video};
use livecarrier_core::trial::Outcome;
use livecarrier_sender::trial::run;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!(
        "usage: try_encode <ffmpeg> <encoder> <width>x<height> <fps> <bitrate_kbps> [rotate]"
    );
    std::process::exit(2);
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (ffmpeg, encoder, size, fps, bitrate, rotate) = match a.as_slice() {
        [f, e, s, r, b] => (f, e, s, r, b, Rotate::None),
        [f, e, s, r, b, o] => match Rotate::parse(o) {
            Some(o) => (f, e, s, r, b, o),
            None => usage(),
        },
        _ => usage(),
    };
    let Some(encoder) = VideoEncoder::from_id(encoder) else {
        usage()
    };
    let Some((width, height)) = size.split_once('x') else {
        usage()
    };
    let (Ok(width), Ok(height), Some(fps), Ok(bitrate_kbps)) = (
        width.parse(),
        height.parse(),
        Fps::parse(fps),
        bitrate.parse(),
    ) else {
        usage()
    };
    let profile = Profile {
        name: "サンプル会場A 試し圧縮".into(),
        role: Role::Main,
        input: Input::Test,
        video: Video {
            width,
            height,
            fps,
            bitrate_kbps,
            keyframe_sec: 2,
            rotate,
        },
        audio: Audio {
            bitrate_kbps: 160,
            sample_rate: 48000,
            channels: 2,
        },
        outputs: Vec::new(),
        monitor: Monitor {
            silence_sec: 10,
            freeze_sec: 10,
            black_sec: 10,
            audio_target_lufs: -24.0,
            alarm_sound: true,
            watch: None,
        },
        pair: None,
    };
    let tried = run(&PathBuf::from(ffmpeg), &profile, encoder, None);
    for s in &tried.samples {
        println!(
            "{:>6} ms  frame={:?} dup={:?} drop={:?} speed={:?} {:?}",
            s.at_ms,
            s.block.frame,
            s.block.dup_frames,
            s.block.drop_frames,
            s.block.speed,
            s.block.mark
        );
    }
    for l in &tried.stderr_tail {
        println!("stderr: {l}");
    }
    let last_speed = tried
        .samples
        .iter()
        .rev()
        .find_map(|s| s.block.speed)
        .map_or("null".to_owned(), |v| v.to_string());
    println!(
        "trial: {{\"encoder\":\"{}\",\"size\":\"{size}\",\"fps\":\"{}\",\"bitrate_kbps\":{bitrate_kbps},\"rotate\":\"{}\",\"outcome\":{},\"ffmpeg_speed\":{last_speed}}}",
        encoder.id(),
        a[3],
        rotate.name(),
        encode(&tried.outcome).trim_end()
    );
    if matches!(tried.outcome, Outcome::Unknown { .. }) {
        std::process::exit(1);
    }
}
