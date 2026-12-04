//! 自動確認（GitHub Actions）で、スリープを防ぐ頼みが OS に届き、取り下げると消え、
//! 処理を強制終了しても残らないことを確かめる（#12）。
//!
//! 使い方：`hold_awake`。頼めたら `held <この処理の番号>` を書く。標準入力から1行読んだら取り下げて
//! `released` を書き、そのあと 10 分待つ（強制終了される場面を作るため）。

use std::io::{BufRead, Write};

fn main() {
    let awake = match livecarrier_sender::awake::hold() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("could not keep the PC awake: {e}");
            std::process::exit(1);
        }
    };
    println!("held {}", std::process::id());
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).unwrap();
    awake.release();
    println!("released");
    std::io::stdout().flush().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(600));
}
