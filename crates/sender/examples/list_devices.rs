//! 自動確認（GitHub Actions）で、同梱の FFmpeg に機器の一覧を出させ、FFmpeg の出力と読み取った一覧を書く（#9）。
//!
//! 使い方：`list_devices <ffmpeg>`。読み取った一覧は最後に `devices: ` に続けて1行の JSON で書く。

use livecarrier_core::ipc::encode;
use livecarrier_sender::devices::list;
use std::path::PathBuf;

fn main() {
    let Some(ffmpeg) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: list_devices <ffmpeg>");
        std::process::exit(2);
    };
    let devices = list(&ffmpeg, |args, out| {
        println!("$ ffmpeg {}", args.join(" "));
        print!("{out}");
        println!("---");
    });
    print!("devices: {}", encode(&devices));
}
