//! 戻りの映像の監視を、窓と同じ部品（`livecarrier_sender::return_watch`）で動かす（#15 の自動確認、`scripts/verify/return_e2e.py`）。
//!
//! 使い方：`return_standin <同梱の FFmpeg> <送出役> <無音の秒> <静止の秒> <黒の秒>`。
//! 戻りの URL は環境変数 `LIVECARRIER_STANDIN_RETURN_URL` で渡す（コマンドの引数に出さない）。
//! 0.25 秒ごとに `return=状態 image=何枚目 bytes=画像のバイト数 findings=判定 starts=起動した回数 pid=監視の FFmpeg の番号` を書く。
//! 判定は `種類:秒` をカンマで並べる（片側だけ無音は `one_side_silent_left:秒` のように左右を付ける）。ないときは `-`。
//! `LIVECARRIER_STANDIN_RETURN_SAVE` にファイルを渡すと、出している画像をそこに書く。

use livecarrier_core::detect::{Finding, Settings, Side, Target};
use livecarrier_sender::return_watch::ReturnWatcher;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn finding(f: &Finding) -> String {
    match f {
        Finding::NotReceiving { seconds } => format!("not_receiving:{seconds}"),
        Finding::Frozen { seconds } => format!("frozen:{seconds}"),
        Finding::Black { seconds } => format!("black:{seconds}"),
        Finding::Silent { seconds } => format!("silent:{seconds}"),
        Finding::OneSideSilent { side, seconds } => {
            let side = match side {
                Side::Left => "left",
                Side::Right => "right",
            };
            format!("one_side_silent_{side}:{seconds}")
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [ffmpeg, sender, silence, freeze, black] = args.as_slice() else {
        eprintln!("usage: return_standin <ffmpeg> <sender> <silence sec> <freeze sec> <black sec>");
        std::process::exit(2);
    };
    let secs = |s: &String| Duration::from_secs(s.parse().expect("seconds are whole numbers"));
    let url = std::env::var("LIVECARRIER_STANDIN_RETURN_URL")
        .expect("LIVECARRIER_STANDIN_RETURN_URL is set");
    let save = std::env::var_os("LIVECARRIER_STANDIN_RETURN_SAVE").map(PathBuf::from);
    let dir = livecarrier_sender::paths::runtime_dir().expect("the runtime folder is ready");
    let mut watcher = ReturnWatcher::new(PathBuf::from(ffmpeg), PathBuf::from(sender), &dir);
    watcher.want(Some(Target {
        url,
        label: "Example Live".into(),
        settings: Settings {
            silence: secs(silence),
            freeze: secs(freeze),
            black: secs(black),
        },
    }));
    let t0 = Instant::now();
    let mut saved = 0;
    loop {
        watcher.tick();
        let s = watcher.snapshot();
        if let (Some(path), Some((n, bytes))) = (save.as_ref(), s.image.as_ref()) {
            if *n != saved && std::fs::write(path, bytes.as_slice()).is_ok() {
                saved = *n;
            }
        }
        let findings = if s.findings.is_empty() {
            "-".to_owned()
        } else {
            s.findings.iter().map(finding).collect::<Vec<_>>().join(",")
        };
        println!(
            "{:.3} return={:?} image={} bytes={} findings={} starts={} pid={} not_pinned={}",
            t0.elapsed().as_secs_f64(),
            s.state,
            s.image.as_ref().map_or(0, |(n, _)| *n),
            s.image.as_ref().map_or(0, |(_, b)| b.len()),
            findings,
            watcher.starts(),
            s.pid.map_or("-".to_owned(), |p| p.to_string()),
            watcher.not_pinned(),
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}
