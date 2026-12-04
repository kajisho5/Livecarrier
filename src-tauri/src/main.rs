// 中核（livecarrier-core）を呼ぶだけの窓。判断は中核に置く（設計書 10章）。
// 送出は窓とは別の処理（送出役、crates/sender）が受け持つ。窓は送出役につなぎ、落ちたら立ち上げ直す（#43）。
// 送出の操作の画面は #11 で作る。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use livecarrier_core::clock::jst;
use livecarrier_core::{APP_NAME, VERSION};
use livecarrier_sender::client::{Notice, Supervisor};
use livecarrier_sender::paths::{beside_this_exe, SENDER_EXE};
use serde::Serialize;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use tauri::Manager;

#[derive(Serialize)]
struct AppInfo {
    name: &'static str,
    version: &'static str,
}

/// 窓に出す名前とバージョン。どちらも中核が持つ値をそのまま渡す。
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: APP_NAME,
        version: VERSION,
    }
}

/// 窓が名前とバージョンを描き終えたときに、描いた文字を添えて呼ぶ。
/// 標準出力に1行書く。GitHub Actions の起動の確認は、この行で「窓が描けて、アプリまで届いた」ことを見る。
#[tauri::command]
fn window_ready(name: String, version: String) -> Result<(), String> {
    if name != APP_NAME || version != VERSION {
        let message =
            format!("the window shows {name} {version}, but this is {APP_NAME} {VERSION}");
        eprintln!("livecarrier: {message}");
        return Err(message);
    }
    println!("livecarrier: window ready ({name} {version})");
    Ok(())
}

/// アプリの記録に1行足す（日本時間の時刻を付ける）。記録の形と書き出しは #13 で決める。
fn record(log: &Option<PathBuf>, line: &str) {
    eprintln!("livecarrier: {line}");
    let Some(path) = log else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{} {line}", jst(SystemTime::now()));
    }
}

/// 送出役につなぎ、なければ起動し、落ちたら立ち上げ直して送り直す（#43）。窓とは別のスレッドで動く。
fn watch_sender(log: Option<PathBuf>) {
    let sender = match beside_this_exe(SENDER_EXE) {
        Ok(p) => p,
        Err(e) => return record(&log, &format!("cannot find the sender: {e}")),
    };
    let mut supervisor = match Supervisor::new(sender) {
        Ok(s) => s,
        Err(e) => return record(&log, &format!("cannot prepare the sender: {e}")),
    };
    let mut announced = false;
    loop {
        for notice in supervisor.poll() {
            match notice {
                Notice::Connected { pid } => {
                    record(&log, &format!("sender connected (pid {pid})"));
                    if !announced {
                        // GitHub Actions の起動の確認は、この行で「送出役につながった」ことを見る
                        println!("livecarrier: sender connected");
                        announced = true;
                    }
                }
                Notice::Spawned { pid } => record(&log, &format!("sender started (pid {pid})")),
                Notice::Lost(why) => record(&log, &format!("sender lost: {why}")),
                Notice::Unavailable(why) => record(&log, &format!("sender unavailable: {why}")),
                Notice::Resent(r) => record(
                    &log,
                    &format!("asked the restarted sender to send again: {r:?}"),
                ),
                Notice::Gap { since, seconds } => record(
                    &log,
                    &format!(
                        "sending was interrupted from {} for {seconds:.1} s (the sender stopped)",
                        jst(since)
                    ),
                ),
                // 状態を描くのは #11
                Notice::Status(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_info, window_ready])
        .setup(|app| {
            let log = app.path().app_log_dir().ok().and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                Some(dir.join("livecarrier.log"))
            });
            std::thread::spawn(move || watch_sender(log));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Livecarrier could not start its window");
}
