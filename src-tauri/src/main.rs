// 中核（livecarrier-core）を呼ぶだけの窓。判断は中核に置く（設計書 10章）。
// 送出は窓とは別の処理（送出役、crates/sender）が受け持つ。窓は送出役につなぎ、落ちたら立ち上げ直す（#43）。
// 画面に出すもの（#11）は中核が決め（`livecarrier_core::screen`）、窓は集めて渡すだけ。開始・停止は送出役の見張りのスレッドに頼む。
// 機器の一覧（#9）と圧縮の部品を試すこと（#11）は窓が行う。送出役が何も送っていないときだけ、一度に1つだけ行う。
// 配信キー（#10）は送出役が鍵の保管場所に保存する。窓は保存するときだけキーを送出役に渡し、自分では書かない・覚えない・記録しない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use livecarrier_core::args::VideoEncoder;
use livecarrier_core::clock::jst;
use livecarrier_core::devices::{may_list, Devices, Listed, Why};
use livecarrier_core::ipc::{KeyProblem, Refusal, Request, Response, Status};
use livecarrier_core::plan::enabled_ids;
use livecarrier_core::profile::{self, Profile};
use livecarrier_core::redact::StreamKey;
use livecarrier_core::screen::{self, Facts, Key, Pick, Screen};
use livecarrier_core::{APP_NAME, VERSION};
use livecarrier_sender::client::{ask_once, Notice, Supervisor};
use livecarrier_sender::paths::{beside_this_exe, FFMPEG_EXE, SENDER_EXE};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};
use tauri::Manager;

/// 窓のスレッドどうしで分け合うもの。
#[derive(Default)]
struct Shared {
    /// 送出役の最新の状態。つながっていなければ `None`（送っているかどうか分からない）。
    status: Mutex<Option<Status>>,
    /// 機器の一覧を取る・圧縮の部品を試す最中か。一度に1つだけ行い、行っているあいだは送出を始めない。
    listing: Mutex<()>,
    /// アプリの記録のファイル。
    log: Option<PathBuf>,
    /// 開いている現場ファイル。
    venue: Mutex<Option<Profile>>,
    /// `key_ref` ごとのキーの有無（送出役に聞いた結果）。
    keys: Mutex<HashMap<String, Key>>,
    /// このPCで使う圧縮の部品を試した結果。
    pick: Mutex<Pick>,
    /// 送出役の見張りのスレッドへの頼み。
    orders: Mutex<Option<mpsc::Sender<Asked>>>,
}

/// 鍵をかけたものを取る。ほかのスレッドが途中で落ちていても、中身はそのまま使う（値を足し引きするだけのため）。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 見張りのスレッドへの頼みと、結果を返す先。
type Asked = (Order, mpsc::Sender<Result<(), OrderError>>);

/// 利用者の操作（#11）。
#[derive(Debug)]
enum Order {
    StartAll,
    StartOutput(String),
    StopOutput(String),
    StopAll,
}

/// 操作を受けなかった理由。画面が言葉に直す。キーや URL は入れない。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum OrderError {
    /// 送出役が断った。
    Refused { reason: Refusal },
    /// 送出役につながっていない、または答えがない。
    NoSender,
    /// 現場ファイルを開いていない。
    NoVenue,
    /// 圧縮の部品が決まっていない。
    NoEncoder,
    /// 機器の一覧を取っている、または圧縮の部品を試している最中。
    Busy,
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

/// 窓が画面を描き終えたときに、描いた名前と、受け取ったバージョンを添えて呼ぶ。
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
    *lock(&shared.status) = status;
}

/// 入力に使える機器の一覧（#9）。送出役が何も送っていないと答えたときだけ、同梱の FFmpeg に出させる。
/// FFmpeg を何回か起動するので、窓の描画を止めないよう別のスレッドで取る。
#[tauri::command]
async fn list_devices(shared: tauri::State<'_, Arc<Shared>>) -> Result<Devices, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let _one = lock(&shared.listing);
        let allowed = may_list(lock(&shared.status).as_ref());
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
        match &answer {
            KeyAnswer::Failed { problem } => {
                record(&shared.log, &format!("could not {what}: {problem:?}"))
            }
            // 画面の「キーが入っているか」を新しくする
            KeyAnswer::Saved | KeyAnswer::Deleted { .. } => refresh_keys(&shared),
            KeyAnswer::State { .. } => {}
        }
        Ok(answer)
    })
    .await
    .map_err(|e| format!("asking the sender stopped: {e}"))?
}

/// 開いている現場ファイルの「使う」配信先について、キーが入っているかを送出役に聞き直す。
/// 聞けなかったものは「分からない」にする（入っているとも、入っていないとも決めない）。
fn refresh_keys(shared: &Shared) {
    let Some(venue) = lock(&shared.venue).clone() else {
        lock(&shared.keys).clear();
        return;
    };
    let sender = beside_this_exe(SENDER_EXE).ok();
    let mut keys = HashMap::new();
    for o in venue.outputs.iter().filter(|o| o.enabled) {
        let request = Request::KeyState {
            profile_name: venue.name.clone(),
            key_ref: o.key_ref.clone(),
        };
        let key = match sender.as_ref().map(|s| ask_once(s, request)) {
            Some(Ok(Response::KeyState { present: true })) => Key::Saved,
            Some(Ok(Response::KeyState { present: false })) => Key::Missing,
            Some(Ok(Response::KeyFailed { problem })) => {
                record(
                    &shared.log,
                    &format!("could not check a stream key: {problem:?}"),
                );
                Key::Unknown
            }
            _ => Key::Unknown,
        };
        keys.insert(o.key_ref.clone(), key);
    }
    *lock(&shared.keys) = keys;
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

/// 画面に出すもの（#11）。中核が決めたものをそのまま渡す。
#[tauri::command]
fn screen(shared: tauri::State<'_, Arc<Shared>>) -> Screen {
    let status = lock(&shared.status).clone();
    let venue = lock(&shared.venue).clone();
    let keys = lock(&shared.keys).clone();
    let pick = *lock(&shared.pick);
    screen::decide(&Facts {
        sender: status.as_ref(),
        venue: venue.as_ref(),
        keys: &keys,
        encoder: pick,
    })
}

/// 操作を送出役の見張りのスレッドに頼み、結果を待つ。窓を止めないよう、別のスレッドで待つ。
async fn order(shared: &Arc<Shared>, order: Order) -> Result<(), OrderError> {
    let tx = lock(&shared.orders).clone().ok_or(OrderError::NoSender)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (reply, answer) = mpsc::channel();
        tx.send((order, reply)).map_err(|_| OrderError::NoSender)?;
        answer.recv().map_err(|_| OrderError::NoSender)?
    })
    .await
    .map_err(|_| OrderError::NoSender)?
}

/// 「使う」配信先をすべて始める。
#[tauri::command]
async fn start_all(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    order(&shared, Order::StartAll).await
}

/// 配信先を1つ始める。送っていなければ、その配信先だけで送出を始める。
#[tauri::command]
async fn start_output(
    shared: tauri::State<'_, Arc<Shared>>,
    output_id: String,
) -> Result<(), OrderError> {
    order(&shared, Order::StartOutput(output_id)).await
}

/// 送出の最中に、配信先を1つ止める。
#[tauri::command]
async fn stop_output(
    shared: tauri::State<'_, Arc<Shared>>,
    output_id: String,
) -> Result<(), OrderError> {
    order(&shared, Order::StopOutput(output_id)).await
}

/// すべて止める。
#[tauri::command]
async fn stop_all(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    order(&shared, Order::StopAll).await
}

/// 頼みを送出役に送る（見張りのスレッドの中で呼ぶ）。
fn carry_out(
    shared: &Shared,
    supervisor: &mut Supervisor,
    order: &Order,
) -> Result<(), OrderError> {
    let sending = lock(&shared.status)
        .as_ref()
        .ok_or(OrderError::NoSender)?
        .session
        .is_some();
    let answer = match order {
        Order::StopAll => supervisor.stop(),
        Order::StopOutput(id) => supervisor.stop_output(id.clone()),
        Order::StartOutput(id) if sending => supervisor.start_output(id.clone()),
        Order::StartAll | Order::StartOutput(_) => {
            // 機器の一覧を取っている・圧縮の部品を試しているあいだは始めない（設計書 10.2）
            let _idle = shared.listing.try_lock().map_err(|_| OrderError::Busy)?;
            let venue = lock(&shared.venue).clone().ok_or(OrderError::NoVenue)?;
            let Pick::Chosen(encoder) = *lock(&shared.pick) else {
                return Err(OrderError::NoEncoder);
            };
            let outputs = match order {
                Order::StartOutput(id) => vec![id.clone()],
                _ => enabled_ids(&venue),
            };
            supervisor.start(profile::write(&venue), encoder_name(encoder), outputs)
        }
    };
    match answer {
        Ok(Response::Refused { reason }) => Err(OrderError::Refused { reason }),
        Ok(_) => Ok(()),
        Err(_) => Err(OrderError::NoSender),
    }
}

fn encoder_name(e: VideoEncoder) -> String {
    e.ffmpeg_name().to_owned()
}

/// このPCで使う圧縮の部品を試して選ぶ（設計書 5.3）。送出役が何も送っていないと答えたときだけ、1回だけ試す。
fn pick_encoder(shared: &Shared) {
    let _one = lock(&shared.listing);
    if may_list(lock(&shared.status).as_ref()).is_err() {
        return; // 送っている最中か、分からない。あとでもう一度試す
    }
    let picked = match beside_this_exe(FFMPEG_EXE) {
        Ok(ffmpeg) => livecarrier_sender::encoders::pick(&ffmpeg, |t| {
            record(
                &shared.log,
                &format!(
                    "tried {}: {}",
                    t.encoder.ffmpeg_name(),
                    match &t.result {
                        Ok(true) => "usable".to_owned(),
                        Ok(false) => "not usable".to_owned(),
                        Err(why) => format!("could not try ({why})"),
                    }
                ),
            )
        }),
        Err(e) => {
            record(&shared.log, &format!("cannot find FFmpeg: {e}"));
            Pick::Unknown
        }
    };
    record(&shared.log, &format!("compressing with: {picked:?}"));
    *lock(&shared.pick) = picked;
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
    let (tx, orders) = mpsc::channel();
    *lock(&shared.orders) = Some(tx);
    let mut announced = false;
    let picking = Arc::new(AtomicBool::new(false));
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
                Notice::Status(status) => set_status(&shared, Some(status)),
            }
        }
        // 送っていないと分かったら、圧縮の部品を1回だけ試す（試せなかったときは、次に送っていないときにもう一度）
        if *lock(&shared.pick) == Pick::Checking
            && may_list(lock(&shared.status).as_ref()).is_ok()
            && !picking.swap(true, Ordering::SeqCst)
        {
            let shared = Arc::clone(&shared);
            let picking = Arc::clone(&picking);
            std::thread::spawn(move || {
                pick_encoder(&shared);
                picking.store(false, Ordering::SeqCst);
            });
        }
        // 頼みを待ちながら、0.5 秒ごとに状態を聞く
        if let Ok((o, reply)) = orders.recv_timeout(Duration::from_millis(500)) {
            let result = carry_out(&shared, &mut supervisor, &o);
            record(log, &format!("{o:?}: {result:?}"));
            let _ = reply.send(result);
        }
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
            key_state,
            screen,
            start_all,
            start_output,
            stop_output,
            stop_all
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
