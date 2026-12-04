//! 送出役の実行ファイル。窓（Livecarrier）が起動する。利用者が直接動かすものではない。
//!
//! 操作の手段は持たない。頼みは窓からの同じ PC の中の通信だけで受ける（#43）。
//! macOS では、送出役が FFmpeg の見張り役として自分自身を `--guard` で起動する（`guard.rs`）。

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => livecarrier_sender::run(),
        #[cfg(unix)]
        Some(a) if a == "--guard" => livecarrier_sender::guard::run(args),
        Some(_) => {
            eprintln!(
                "livecarrier-sender: this program is started by Livecarrier and takes no options"
            );
            ExitCode::from(2)
        }
    }
}
