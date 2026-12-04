// 中核（livecarrier-core）を呼ぶだけの窓。判断は中核に置く（設計書 10章）。
// 送出は窓とは別の処理（送出役、crates/sender）が受け持つ。窓は送出役につなぎ、落ちたら立ち上げ直す（#43）。
// 送出の操作の画面は #11 で作る。機器の一覧（#9）は窓が取る。送出役が何も送っていないときだけ取る。
// 配信キー（#10）は送出役が鍵の保管場所に保存する。窓は保存するときだけキーを送出役に渡し、自分では書かない・覚えない・記録しない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use livecarrier_core::clock::jst;
use livecarrier_core::devices::{may_list, Devices, Listed, Why};
use livecarrier_core::ipc::{KeyProblem, Request, Response, Status};
use livecarrier_core::redact::StreamKey;
use livecarrier_core::{APP_NAME, VERSION};
use livecarrier_sender::client::{ask_once, Notice, Supervisor};
use livecarrier_sender::paths::{beside_this_exe, FFMPEG_EXE, SENDER_EXE};
use serde::Serialize;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::Manager;

/// 窓のスレッドどうしで分け合うもの。
#[derive(Default)]
struct Shared {
    /// 送出役の最新の状態。つながっていなければ `None`（送っているかどうか分からない）。
    status: Mutex<Option<Status>>,
    /// 機器の一覧を取っている最中か。一度に1つだけ取る。
    listing: Mutex<()>,
    /// アプリの記録のファイル。
    log: Option<PathBuf>,
}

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

fn set_status(shared: &Shared, status: Option<Status>) {
    *shared.status.lock().unwrap_or_else(|e| e.into_inner()) = status;
}

/// 入力に使える機器の一覧（#9）。送出役が何も送っていないと答えたときだけ、同梱の FFmpeg に出させる。
/// FFmpeg を何回か起動するので、窓の描画を止めないよう別のスレッドで取る。
#[tauri::command]
async fn list_devices(shared: tauri::State<'_, Arc<Shared>>) -> Result<Devices, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let _one = shared.listing.lock().unwrap_or_else(|e| e.into_inner());
        let allowed = may_list(
            shared
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref(),
        );
        let devices = match (allowed, beside_this_exe(FFMPEG_EXE)) {
            (Err(why), _) => Devices::unknown(why),
            (Ok(()), Err(e)) => Devices::unknown(Why::NotRun {
                detail: format!("cannot find FFmpeg: {e}"),
            }),
            (Ok(()), Ok(ffmpeg)) => livecarrier_sender::devices::list(&ffmpeg, |_, _| {}),
        };
        record(
            &shared.log,
            &format!("listed devices: {}", summary(&devices)),
        );
        devices
    })
    .await
    .map_err(|e| format!("listing the devices stopped: {e}"))
}

/// 記録に書く一覧のまとめ（数か、分からなかった理由）。
fn summary(devices: &Devices) -> String {
    fn count<T>(l: &Listed<Vec<T>>) -> String {
        match l {
            Listed::Known(v) => v.len().to_string(),
            Listed::Unknown(why) => format!("unknown ({why:?})"),
        }
    }
    format!(
        "video {}, audio {}, unclear {}",
        count(&devices.video),
        count(&devices.audio),
        devices.unclear.len()
    )
}

/// 配信キーの頼みの結果（#10）。キーそのものは入らない。
#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum KeyAnswer {
    Saved,
    Deleted {
        existed: bool,
    },
    State {
        present: bool,
    },
    /// 鍵の保管場所を使えなかった。
    Failed {
        problem: KeyProblem,
    },
}

/// 送出役に配信キーの頼みを1つ送る。鍵の保管場所が待たせても窓を止めないよう、別のスレッドで送る。
/// 失敗の文には、送出役とのつながりのことだけを書く（キーは入らない）。
async fn ask_key(
    shared: &Arc<Shared>,
    request: Request,
    what: &'static str,
) -> Result<KeyAnswer, String> {
    let shared = Arc::clone(shared);
    tauri::async_runtime::spawn_blocking(move || {
        let sender =
            beside_this_exe(SENDER_EXE).map_err(|e| format!("cannot find the sender: {e}"))?;
        let answer = match ask_once(&sender, request) {
            Ok(Response::KeySaved {}) => KeyAnswer::Saved,
            Ok(Response::KeyDeleted { existed }) => KeyAnswer::Deleted { existed },
            Ok(Response::KeyState { present }) => KeyAnswer::State { present },
            Ok(Response::KeyFailed { problem }) => KeyAnswer::Failed { problem },
            Ok(other) => return Err(format!("the sender answered {what} with {other:?}")),
            Err(e) => return Err(format!("could not reach the sender to {what}: {e}")),
        };
        if let KeyAnswer::Failed { problem } = &answer {
            record(&shared.log, &format!("could not {what}: {problem:?}"));
        }
        Ok(answer)
    })
    .await
    .map_err(|e| format!("asking the sender stopped: {e}"))?
}

/// 配信キーを保存する（同じ名前があれば置き換える）。空、または空白・制御文字を含むキーは送らない。
#[tauri::command]
async fn save_key(
    shared: tauri::State<'_, Arc<Shared>>,
    profile_name: String,
    key_ref: String,
    key: String,
) -> Result<KeyAnswer, String> {
    let key = StreamKey::new(key)
        .ok_or_else(|| "the key is empty, or has spaces or control characters".to_owned())?;
    let request = Request::SaveKey {
        profile_name,
        key_ref,
        key,
    };
    ask_key(&shared, request, "save the stream key").await
}

/// 配信キーを消す。
#[tauri::command]
async fn delete_key(
    shared: tauri::State<'_, Arc<Shared>>,
    profile_name: String,
    key_ref: String,
) -> Result<KeyAnswer, String> {
    let request = Request::DeleteKey {
        profile_name,
        key_ref,
    };
    ask_key(&shared, request, "delete the stream key").await
}

/// 配信キーが入っているか。キーそのものは返さない。
#[tauri::command]
async fn key_state(
    shared: tauri::State<'_, Arc<Shared>>,
    profile_name: String,
    key_ref: String,
) -> Result<KeyAnswer, String> {
    let request = Request::KeyState {
        profile_name,
        key_ref,
    };
    ask_key(&shared, request, "check the stream key").await
}

/// 送出役につなぎ、なければ起動し、落ちたら立ち上げ直して送り直す（#43）。窓とは別のスレッドで動く。
fn watch_sender(shared: Arc<Shared>) {
    let log = &shared.log;
    let sender = match beside_this_exe(SENDER_EXE) {
        Ok(p) => p,
        Err(e) => return record(log, &format!("cannot find the sender: {e}")),
    };
    let mut supervisor = match Supervisor::new(sender) {
        Ok(s) => s,
        Err(e) => return record(log, &format!("cannot prepare the sender: {e}")),
    };
    let mut announced = false;
    loop {
        for notice in supervisor.poll() {
            match notice {
                Notice::Connected { pid } => {
                    record(log, &format!("sender connected (pid {pid})"));
                    if !announced {
                        // GitHub Actions の起動の確認は、この行で「送出役につながった」ことを見る
                        println!("livecarrier: sender connected");
                        announced = true;
                    }
                }
                Notice::Spawned { pid } => record(log, &format!("sender started (pid {pid})")),
                Notice::Lost(why) => {
                    set_status(&shared, None);
                    record(log, &format!("sender lost: {why}"))
                }
                Notice::Unavailable(why) => {
                    set_status(&shared, None);
                    record(log, &format!("sender unavailable: {why}"))
                }
                Notice::Resent(r) => record(
                    log,
                    &format!("asked the restarted sender to send again: {r:?}"),
                ),
                Notice::Gap { since, seconds } => record(
                    log,
                    &format!(
                        "sending was interrupted from {} for {seconds:.1} s (the sender stopped)",
                        jst(since)
                    ),
                ),
                // 状態を描くのは #11。ここでは機器の一覧を取ってよいかを決めるために覚える
                Notice::Status(status) => set_status(&shared, Some(status)),
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app_info,
            window_ready,
            list_devices,
            save_key,
            delete_key,
            key_state
        ])
        .setup(|app| {
            let log = app.path().app_log_dir().ok().and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                Some(dir.join("livecarrier.log"))
            });
            let shared = Arc::new(Shared {
                log,
                ..Shared::default()
            });
            app.manage(Arc::clone(&shared));
            std::thread::spawn(move || watch_sender(shared));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Livecarrier could not start its window");
}
