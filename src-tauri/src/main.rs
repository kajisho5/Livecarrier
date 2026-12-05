// 中核（livecarrier-core）を呼ぶだけの窓。判断は中核に置く（設計書 10章）。
// 送出は窓とは別の処理（送出役、crates/sender）が受け持つ。窓は送出役につなぎ、落ちたら立ち上げ直す（#43）。
// 画面に出すもの（#11）は中核が決め（`livecarrier_core::screen`）、窓は集めて渡すだけ。開始・停止は送出役の見張りのスレッドに頼む。
// 機器の一覧（#9）と圧縮の部品を試すこと（#11）は窓が行う。送出役が何も送っていないときだけ、一度に1つだけ行う。
// 現場ファイル（#11、見本 L9・L10・L6）は、開く・新しく作る・直すを窓が受ける。使えるかは中核の `profile::read` で確かめる。
// 直した中身は、そのたびに現場ファイルへ保存する（#47、`livecarrier_sender::save`）。途中で落ちても前の中身か新しい中身のどちらかが残る。
// 送っている映像の監視（#14）は窓のスレッドで動かす（`monitor`）。送出役は監視の口を知らせるだけで、監視が落ちても送出には触れない。
// 戻りの映像の監視（#15）も窓のスレッドで動かす（`return_monitor`）。送出役には何も頼まない。
// 配信キー（#10）は送出役が鍵の保管場所に保存する。窓は保存するときだけキーを送出役に渡し、自分では書かない・覚えない・記録しない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod canary_file;
mod monitor;
mod records;
mod return_monitor;

use livecarrier_core::args::VideoEncoder;
use livecarrier_core::check::{pre_start, Fingerprint, Picked};
use livecarrier_core::clock::jst;
use livecarrier_core::devices::{may_list, Devices, Listed, Why};
use livecarrier_core::edit::{self, InputEdit, KeyChanges};
use livecarrier_core::ipc::{KeyProblem, Moved, Refusal, Request, Response, Status};
use livecarrier_core::pinned;
use livecarrier_core::plan::enabled_ids;
use livecarrier_core::profile::{self, Input, Problem, Profile, Video};
use livecarrier_core::redact::StreamKey;
use livecarrier_core::screen::{self, Facts, Key, Pick, Screen};
use livecarrier_core::trial;
use livecarrier_core::{APP_NAME, VERSION};
use livecarrier_sender::client::{ask_once, Notice, Supervisor};
use livecarrier_sender::hash::check_pinned;
use livecarrier_sender::paths::{beside_this_exe, FFMPEG_EXE, SENDER_EXE};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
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
    /// 送っている映像の監視（#14）。監視のスレッドが書き、画面が読む。
    monitor: Arc<Mutex<monitor::Latest>>,
    /// 戻りの映像の監視（#15）。監視のスレッドが書き、画面が読む。
    return_monitor: Arc<Mutex<return_monitor::Latest>>,
    /// 機器の一覧を取る・圧縮の部品を試す最中か。一度に1つだけ行い、行っているあいだは送出を始めない。
    listing: Mutex<()>,
    /// アプリの記録のファイル。
    log: Option<PathBuf>,
    /// 開いている現場ファイルの中身。
    venue: Mutex<Option<Profile>>,
    /// 開いている現場ファイルの場所。`venue` と一緒に変える（[`use_venue`]）。
    venue_file: Mutex<Option<PathBuf>>,
    /// `key_ref` ごとのキーの有無（送出役に聞いた結果）。
    keys: Mutex<HashMap<String, Key>>,
    /// このPCで使う圧縮の部品を試した結果。
    pick: Mutex<Pick>,
    /// 送出役の見張りのスレッドへの頼み。
    orders: Mutex<Option<mpsc::Sender<Asked>>>,
    /// 最後に取った機器の一覧。まだ取っていなければ `None`。
    devices: Mutex<Option<Devices>>,
    /// 同梱の FFmpeg の指紋を確かめた結果（開始前の点検、#12）。
    ffmpeg: Mutex<Fingerprint>,
    /// 送出中に閉じるときに確かめる文（画面の言葉。画面が描けたら受け取る）。
    close_words: Mutex<Option<CloseWords>>,
    /// 閉じてよいと確かめた（もう一度は聞かない）。
    may_close: AtomicBool,
    /// 本番の記録の置き場（#13）。用意できなければ `None`。
    records: Option<PathBuf>,
    /// 開始前の試し圧縮の結果（#36）と、試したときの入力と画質。現場の入力か画質が変わったら出さない。
    trial: Mutex<Option<Tried>>,
}

/// 試し圧縮をしたときの入力・画質と、その結果。
struct Tried {
    input: Input,
    video: Video,
    state: trial::State,
    /// 予備の方式の試し圧縮（#44）。試していなければ `None`。
    fallback: Option<(VideoEncoder, trial::State)>,
}

/// 送出中に窓を閉じる・終了するときに確かめる文（#12）。
#[derive(Debug, Clone, serde::Deserialize)]
struct CloseWords {
    title: String,
    message: String,
    close: String,
    keep: String,
}

/// 閉じる・終了する前に確かめるか。送っていないと確かめられたときだけ聞かない（分からないときも聞く）。
fn must_ask_before_closing(shared: &Shared) -> bool {
    !shared.may_close.load(Ordering::SeqCst) && idle(shared).is_err()
}

/// 確かめる窓を出し、閉じてよいと言われたら `then` を呼ぶ。
fn ask_before_closing(
    app: &tauri::AppHandle,
    shared: &Arc<Shared>,
    then: impl FnOnce() + Send + 'static,
) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let words = lock(&shared.close_words).clone().unwrap_or(CloseWords {
        // 画面が描ける前は画面の言葉を受け取っていない
        title: "Livecarrier may be sending".into(),
        message: "Closing this window does not stop sending.".into(),
        close: "Close the window".into(),
        keep: "Keep it open".into(),
    });
    let shared = Arc::clone(shared);
    app.dialog()
        .message(words.message)
        .title(words.title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            words.close,
            words.keep,
        ))
        .show(move |close| {
            record(
                &shared.log,
                &format!("asked before closing while sending: close={close}"),
            );
            if close {
                shared.may_close.store(true, Ordering::SeqCst);
                then();
            }
        });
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
    /// 送出を始める。開始前の点検を通ったあとに頼む（`devices` は点検で決めた機器の識別）。
    Start {
        outputs: Vec<String>,
        devices: Option<Picked>,
        /// 試し圧縮に通った予備の方式（#44）。
        fallback: Option<VideoEncoder>,
    },
    /// 待機のバックアップとして待つ（#18）。中身は `Start` と同じ（点検を通ったあとに頼む）。
    Standby {
        outputs: Vec<String>,
        devices: Option<Picked>,
        fallback: Option<VideoEncoder>,
    },
    /// 引き継いだバックアップを、メインへ戻す（#18。画面では長押し）。
    HandBack,
    /// 送出の最中に、配信先を1つ始める。
    StartOutput(String),
    StopOutput(String),
    /// 送出を止める。待っていれば待機もやめる（#18）。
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
    /// 開始前の点検を通らなかった。どの項目かは画面の点検に出る（#12）。
    NotReady,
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
fn window_ready(
    shared: tauri::State<'_, Arc<Shared>>,
    name: String,
    version: String,
    close: CloseWords,
) -> Result<(), String> {
    *lock(&shared.close_words) = Some(close);
    if name != APP_NAME || version != VERSION {
        let message =
            format!("the window shows {name} {version}, but this is {APP_NAME} {VERSION}");
        eprintln!("livecarrier: {message}");
        return Err(message);
    }
    println!("livecarrier: window ready ({name} {version})");
    Ok(())
}

/// アプリの記録に1行足す（日本時間の時刻を付ける）。本番の記録（出来事と書き出し）は [`records`] と送出役が受け持つ（#13）。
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
        list_now(&shared)
    })
    .await
    .map_err(|e| format!("listing the devices stopped: {e}"))
}

/// 機器の一覧を取り、覚える。呼ぶ側が `listing` を持っていること。送っていないと確かめられたときだけ取る。
fn list_now(shared: &Shared) -> Devices {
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
    *lock(&shared.devices) = Some(devices.clone());
    devices
}

/// 同梱の FFmpeg の指紋を確かめ、覚える（開始前の点検、#12）。送出役も起動する前に同じことを確かめる。
fn check_ffmpeg(shared: &Shared) {
    let result = match (pinned::ffmpeg_for_this_build(), beside_this_exe(FFMPEG_EXE)) {
        (None, _) => Fingerprint::Refused(Refusal::FfmpegNotPinned),
        (Some(_), Err(_)) => Fingerprint::Refused(Refusal::FfmpegMissing),
        (Some(pin), Ok(path)) => match check_pinned(&path, &pin) {
            Ok(()) => Fingerprint::Matched,
            Err(refusal) => Fingerprint::Refused(refusal),
        },
    };
    record(&shared.log, &format!("FFmpeg fingerprint: {result:?}"));
    *lock(&shared.ffmpeg) = result;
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
/// 二重化の合言葉（`@pair`）も同じ頼みで保存する。
#[tauri::command]
async fn save_key(
    shared: tauri::State<'_, Arc<Shared>>,
    profile_name: String,
    key_ref: String,
    key: String,
) -> Result<KeyAnswer, String> {
    // 二重化の合言葉は 12 文字以上（送出役は短い合言葉では待たない。保存する前に断る）
    if key_ref == livecarrier_core::pair::PASSPHRASE_REF
        && !livecarrier_core::pair::passphrase_ok(&key)
    {
        return Err("the passphrase is shorter than 12 characters".to_owned());
    }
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

/// 現場ファイルを直せない理由（#11）。画面が言葉に直す。値（URL やキー）は入れない。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EditError {
    /// 中身に使えない点がある。
    Problems { problems: Vec<Problem> },
    /// 送っている最中、または送っているかどうか分からない。
    NotIdle { why: Why },
    /// 新しい名前の下に、ほかの現場の配信キーがある。
    NameHasKeys,
    /// 配信キーを移す・消すことができなかった。名前と配信先は前のまま。
    Keys { problem: Option<KeyProblem> },
    /// 送出役を見つけられない、または答えがない。
    NoSender,
    /// 現場ファイルに保存できなかった。ファイルも配信キーも前のまま。
    NotSaved,
    /// 開いている現場ファイルがない。
    NoVenue,
}

/// 新しい現場を作った結果。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Made {
    Made,
    /// 保存する場所を選ばずに閉じた。
    Cancelled,
}

/// 開いた・作った現場を使う。中身と場所を一緒に変える。
fn use_venue(shared: &Shared, venue: Profile, file: PathBuf) {
    *lock(&shared.venue) = Some(venue);
    *lock(&shared.venue_file) = Some(file);
    refresh_keys(shared);
}

/// 現場ファイルに保存する。記録には失敗の種類だけを書く（場所や中身は書かない）。
fn save_venue(shared: &Shared, file: &Path, venue: &Profile) -> Result<(), EditError> {
    livecarrier_sender::save::save(file, venue).map_err(|e| {
        record(
            &shared.log,
            &format!("could not save the venue file: {:?}", e.kind()),
        );
        EditError::NotSaved
    })
}

/// 開いている現場の中身。開いていなければ `None`。
#[tauri::command]
fn venue(shared: tauri::State<'_, Arc<Shared>>) -> Option<Profile> {
    lock(&shared.venue).clone()
}

/// 現場ファイルを開いた結果。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum OpenResult {
    Opened,
    /// 選ばずに閉じた。
    Cancelled,
    /// 中身に使えない点がある（すべて）。
    Problems {
        problems: Vec<Problem>,
    },
    /// 大きすぎる（[`MAX_VENUE_BYTES`] まで）。
    TooLarge,
    /// 文字（UTF-8）として読めない。
    NotText,
    /// ファイルを読めなかった。
    Unreadable,
    /// 送っている最中、または送っているかどうか分からない。
    NotIdle {
        why: Why,
    },
}

/// 開く現場ファイルの大きさの上限。配信先が数十あっても 1 MiB には届かない。
const MAX_VENUE_BYTES: u64 = 1024 * 1024;

/// 送っていないと確かめられたときだけ現場を変える（送っている最中に配信キーを動かさないため）。
fn idle(shared: &Shared) -> Result<(), Why> {
    may_list(lock(&shared.status).as_ref())
}

/// 現場ファイルを選んで開く（L9）。ファイルを選ぶ窓は OS のもの。
#[tauri::command]
async fn open_venue(
    app: tauri::AppHandle,
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<OpenResult, String> {
    use tauri_plugin_dialog::DialogExt;
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(why) = idle(&shared) {
            return OpenResult::NotIdle { why };
        }
        let Some(picked) = app
            .dialog()
            .file()
            .add_filter("Venue file", &["json"])
            .blocking_pick_file()
        else {
            return OpenResult::Cancelled;
        };
        let Ok(path) = picked.into_path() else {
            return OpenResult::Unreadable;
        };
        let opened = match read_venue(&path) {
            Ok(text) => match profile::read(&text) {
                Ok(venue) => {
                    let _one = lock(&shared.listing);
                    if let Err(why) = idle(&shared) {
                        return OpenResult::NotIdle { why };
                    }
                    use_venue(&shared, venue, path);
                    OpenResult::Opened
                }
                Err(problems) => OpenResult::Problems { problems },
            },
            Err(e) => e,
        };
        record(
            &shared.log,
            &format!("opened a venue file: {}", kind_of(&opened)),
        );
        opened
    })
    .await
    .map_err(|e| format!("opening the venue file stopped: {e}"))
}

/// 記録に書く結果の種類（中身の値は書かない）。
fn kind_of(o: &OpenResult) -> String {
    match o {
        OpenResult::Problems { problems } => format!("{} problems", problems.len()),
        other => format!("{other:?}"),
    }
}

fn read_venue(path: &std::path::Path) -> Result<String, OpenResult> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|_| OpenResult::Unreadable)?;
    let mut bytes = Vec::new();
    file.take(MAX_VENUE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OpenResult::Unreadable)?;
    if bytes.len() as u64 > MAX_VENUE_BYTES {
        return Err(OpenResult::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| OpenResult::NotText)
}

/// 新しい現場を作る（L9 の「新しく作る」）。中身は中核の `edit::starter`。
/// 先に OS の保存の窓で場所を選び、そこへ保存してから使う。
#[tauri::command]
async fn new_venue(
    app: tauri::AppHandle,
    shared: tauri::State<'_, Arc<Shared>>,
    name: String,
) -> Result<Made, EditError> {
    use tauri_plugin_dialog::DialogExt;
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        idle(&shared).map_err(|why| EditError::NotIdle { why })?;
        let venue = edit::starter(&name);
        // 名前は利用者が書いたものなので、ファイルとして読めるかを同じ決まりで確かめる
        profile::read(&profile::write(&venue))
            .map_err(|problems| EditError::Problems { problems })?;
        let Some(picked) = app
            .dialog()
            .file()
            .add_filter("Venue file", &["json"])
            .set_file_name(edit::file_name(&name))
            .blocking_save_file()
        else {
            return Ok(Made::Cancelled);
        };
        let file = picked.into_path().map_err(|_| EditError::NotSaved)?;
        // 保存の窓を開いているあいだに送り始めていないかを、もう一度確かめる
        let _one = lock(&shared.listing);
        idle(&shared).map_err(|why| EditError::NotIdle { why })?;
        save_venue(&shared, &file, &venue)?;
        use_venue(&shared, venue, file);
        record(&shared.log, "made a new venue");
        Ok(Made::Made)
    })
    .await
    .map_err(|_| EditError::NoSender)?
}

/// 本番の記録（L7、#13）。送出の最中と確かめられたときだけ、線の右端をいまにする。
#[tauri::command]
async fn record_view(
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<records::RecordReply, records::RecordError> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let dir = shared
            .records
            .clone()
            .ok_or(records::RecordError::NoFolder)?;
        let live = lock(&shared.status)
            .as_ref()
            .is_some_and(|s| s.session.is_some());
        records::reply(&dir, live)
    })
    .await
    .map_err(|_| records::RecordError::Io)?
}

/// 書き出しの結果。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Exported {
    Saved,
    Cancelled,
}

/// アプリと一緒に配る部品のライセンスの文（#20）。`scripts/release/notices.py` が作り、組み立てのときにアプリへ埋め込む。
#[tauri::command]
fn notices() -> &'static str {
    include_str!("../THIRD-PARTY-NOTICES.txt")
}

/// 記録を CSV に書き出す。表の見出しと文は画面の言葉で受け取る。場所は OS の保存の窓で選ぶ。
#[tauri::command]
async fn save_record_csv(
    app: tauri::AppHandle,
    table: livecarrier_core::log::CsvTable,
) -> Result<Exported, records::RecordError> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .add_filter("CSV", &["csv"])
            .set_file_name(records::csv_name(&table))
            .blocking_save_file()
        else {
            return Ok(Exported::Cancelled);
        };
        let path = picked.into_path().map_err(|_| records::RecordError::Io)?;
        records::write_csv(&path, &table).map_err(|_| records::RecordError::Io)?;
        Ok(Exported::Saved)
    })
    .await
    .map_err(|_| records::RecordError::Io)?
}

/// 記録を保存する日数を変え、過ぎたものを消す。
#[tauri::command]
fn set_keep_days(
    shared: tauri::State<'_, Arc<Shared>>,
    days: u32,
) -> Result<(), records::RecordError> {
    if !livecarrier_core::log::keep_days_ok(days) {
        return Err(records::RecordError::OutOfRange);
    }
    let dir = shared
        .records
        .as_ref()
        .ok_or(records::RecordError::NoFolder)?;
    records::set_settings(dir, &livecarrier_core::log::Settings { keep_days: days })
        .map_err(|_| records::RecordError::Io)?;
    record(&shared.log, &format!("records are kept for {days} days"));
    if let Err(e) = records::prune(dir) {
        record(&shared.log, &format!("could not remove old records: {e}"));
    }
    Ok(())
}

/// 足す配信先の `id`。`used` は画面で直している中身の配信先の `id` と `key_ref`。
#[tauri::command]
fn fresh_output_id(used: Vec<String>) -> String {
    edit::fresh_output_id(used.iter().map(String::as_str))
}

/// 入力の欄（L10）に出すもの。
#[tauri::command]
fn input_edit(shared: tauri::State<'_, Arc<Shared>>) -> Option<InputEdit> {
    let venue = lock(&shared.venue).clone()?;
    let devices = lock(&shared.devices).clone();
    let pick = *lock(&shared.pick);
    Some(edit::input_edit(&venue, devices.as_ref(), pick))
}

/// 直した現場の中身（現場ファイルの形の文）を現場ファイルに保存して使う（L10・L6）。
/// 名前を変えたら配信キーを新しい名前の下へ移し、消した配信先の配信キーは消す。
/// 順番は、キーを移す → 保存する → キーを消す。保存できなければ移したキーを戻し、何も変えない。
/// 消したキーは戻せないので、保存できてから消す。
/// 送っている最中、または送っているかどうか分からないときは受けない。
#[tauri::command]
async fn set_venue(shared: tauri::State<'_, Arc<Shared>>, text: String) -> Result<(), EditError> {
    let new = profile::read(&text).map_err(|problems| EditError::Problems { problems })?;
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        // 機器の一覧を取る・圧縮の部品を試す・送出を始める、と同時に行わない
        let _one = lock(&shared.listing);
        idle(&shared).map_err(|why| EditError::NotIdle { why })?;
        let (Some(old), Some(file)) = (
            lock(&shared.venue).clone(),
            lock(&shared.venue_file).clone(),
        ) else {
            return Err(EditError::NoVenue);
        };
        let changes = edit::key_changes(&old, &new);
        let sender = if changes.is_empty() {
            None
        } else {
            Some(beside_this_exe(SENDER_EXE).map_err(|_| EditError::NoSender)?)
        };
        let moved = match &sender {
            Some(sender) => move_keys(&shared, sender, &old, &new, &changes)?,
            None => Vec::new(),
        };
        if let Err(e) = save_venue(&shared, &file, &new) {
            if let Some(sender) = &sender {
                move_back(&shared, sender, &old, &new, &moved);
            }
            return Err(e);
        }
        if let Some(sender) = &sender {
            delete_keys(&shared, sender, &old, &changes);
        }
        *lock(&shared.venue) = Some(new);
        refresh_keys(&shared);
        Ok(())
    })
    .await
    .map_err(|_| EditError::NoSender)?
}

/// 配信キーを新しい名前の下へ移し、移したものを返す。途中で失敗したら、移したものを元の名前へ戻す。
fn move_keys(
    shared: &Shared,
    sender: &Path,
    old: &Profile,
    new: &Profile,
    changes: &KeyChanges,
) -> Result<Vec<String>, EditError> {
    let ask = |request: Request| ask_once(sender, request).map_err(|_| EditError::NoSender);
    // 先に、新しい名前の下にほかの現場のキーがないことを確かめる
    for key_ref in &changes.moves {
        match ask(Request::KeyState {
            profile_name: new.name.clone(),
            key_ref: key_ref.clone(),
        })? {
            Response::KeyState { present: false } => {}
            Response::KeyState { present: true } => return Err(EditError::NameHasKeys),
            Response::KeyFailed { problem } => {
                return Err(EditError::Keys {
                    problem: Some(problem),
                })
            }
            _ => return Err(EditError::Keys { problem: None }),
        }
    }
    let mut moved: Vec<String> = Vec::new();
    for key_ref in &changes.moves {
        let failure = match ask(Request::MoveKey {
            from_profile: old.name.clone(),
            to_profile: new.name.clone(),
            key_ref: key_ref.clone(),
        }) {
            Ok(Response::KeyMoved {
                result: Moved::Moved,
            }) => {
                moved.push(key_ref.clone());
                continue;
            }
            Ok(Response::KeyMoved {
                result: Moved::NoKey,
            }) => continue,
            Ok(Response::KeyMoved {
                result: Moved::AlreadyThere,
            }) => EditError::NameHasKeys,
            Ok(Response::KeyFailed { problem }) => EditError::Keys {
                problem: Some(problem),
            },
            Ok(_) => EditError::Keys { problem: None },
            Err(e) => e,
        };
        move_back(shared, sender, old, new, &moved);
        return Err(failure);
    }
    Ok(moved)
}

/// 移した配信キーを元の名前へ戻す。戻せたかは記録に書く（キーの値は書かない）。
fn move_back(shared: &Shared, sender: &Path, old: &Profile, new: &Profile, moved: &[String]) {
    for key_ref in moved {
        let back = ask_once(
            sender,
            Request::MoveKey {
                from_profile: new.name.clone(),
                to_profile: old.name.clone(),
                key_ref: key_ref.clone(),
            },
        );
        record(
            &shared.log,
            &format!("moved the stream key {key_ref} back: {back:?}"),
        );
    }
}

/// 消した配信先の配信キーを消す。消せたかは記録に書く。
fn delete_keys(shared: &Shared, sender: &Path, old: &Profile, changes: &KeyChanges) {
    for key_ref in &changes.deletes {
        let answer = ask_once(
            sender,
            Request::DeleteKey {
                profile_name: old.name.clone(),
                key_ref: key_ref.clone(),
            },
        );
        record(
            &shared.log,
            &format!("deleted the stream key {key_ref} of a removed destination: {answer:?}"),
        );
    }
}

/// 送っている映像の監視の様子（#14）。画面は 0.5 秒ごとに受け取る。
#[tauri::command]
fn monitor_view(shared: tauri::State<'_, Arc<Shared>>) -> monitor::View {
    let wanted = monitor::port_of(lock(&shared.status).as_ref()).is_some();
    lock(&shared.monitor).view(wanted)
}

/// 送っている映像の監視の画像（JPEG）。出していなければ空。画面は画像の番号が変わったときだけ受け取る。
#[tauri::command]
fn monitor_image(shared: tauri::State<'_, Arc<Shared>>) -> tauri::ipc::Response {
    let wanted = monitor::port_of(lock(&shared.status).as_ref()).is_some();
    let jpeg = lock(&shared.monitor).jpeg(wanted);
    tauri::ipc::Response::new(jpeg.map(|j| j.as_ref().clone()).unwrap_or_default())
}

/// 戻りの映像の監視の様子（#15）。画面は 0.5 秒ごとに受け取る。
#[tauri::command]
fn return_view(shared: tauri::State<'_, Arc<Shared>>) -> return_monitor::View {
    let wanted = return_monitor::wanted(lock(&shared.status).as_ref());
    lock(&shared.return_monitor).view(wanted)
}

/// 戻りの映像の画像（JPEG）。出していなければ空。画面は画像の番号が変わったときだけ受け取る。
#[tauri::command]
fn return_image(shared: tauri::State<'_, Arc<Shared>>) -> tauri::ipc::Response {
    let wanted = return_monitor::wanted(lock(&shared.status).as_ref());
    let jpeg = lock(&shared.return_monitor).jpeg(wanted);
    tauri::ipc::Response::new(jpeg.map(|j| j.as_ref().clone()).unwrap_or_default())
}

/// 戻りの映像の警報を「確認しました」（#16）。
#[tauri::command]
fn acknowledge_alarm(shared: tauri::State<'_, Arc<Shared>>) {
    lock(&shared.return_monitor).acknowledge();
    record(&shared.log, "the return alarm was acknowledged");
}

/// 画面に出すもの（#11）。中核が決めたものをそのまま渡す。
#[tauri::command]
fn screen(shared: tauri::State<'_, Arc<Shared>>) -> Screen {
    let status = lock(&shared.status).clone();
    let venue = lock(&shared.venue).clone();
    let keys = lock(&shared.keys).clone();
    let pick = *lock(&shared.pick);
    let devices = lock(&shared.devices).clone();
    let ffmpeg = lock(&shared.ffmpeg).clone();
    // Livecanary の結果は、送っていないと分かっていて現場を開いているときだけ読む（点検の画面でだけ出す、#22）
    let canary = status
        .as_ref()
        .is_some_and(|s| s.destinations.is_empty() && venue.is_some())
        .then(|| {
            livecarrier_core::canary::judge(
                &canary_file::read(),
                livecarrier_sender::record::now_ms(),
            )
        })
        .flatten();
    // 試し圧縮の行は、いまの現場の入力と画質で試したものだけを出す
    let trial: Vec<edit::Check> = venue
        .as_ref()
        .and_then(|v| {
            lock(&shared.trial)
                .as_ref()
                .filter(|t| t.input == v.input && t.video == v.video)
                .map(|t| {
                    std::iter::once(trial::check(t.state, &v.video))
                        .chain(
                            t.fallback
                                .and_then(|(e, s)| trial::fallback_check(e, s, &v.video)),
                        )
                        .collect()
                })
        })
        .unwrap_or_default();
    screen::decide(&Facts {
        sender: status.as_ref(),
        venue: venue.as_ref(),
        keys: &keys,
        encoder: pick,
        devices: devices.as_ref(),
        ffmpeg: &ffmpeg,
        canary: canary.as_ref(),
        trial: &trial,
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

/// 「使う」配信先をすべて始める。開始前の点検を通ったときだけ始める（#12）。
#[tauri::command]
async fn start_all(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    let shared = Arc::clone(&shared);
    let (outputs, devices, fallback) = prepare(&shared, None).await?;
    order(
        &shared,
        Order::Start {
            outputs,
            devices,
            fallback,
        },
    )
    .await
}

/// 待機のバックアップとして待つ（#18）。「すべて始める」と同じ点検（試し圧縮も）を通ったときだけ待つ。
#[tauri::command]
async fn standby(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    let shared = Arc::clone(&shared);
    let (outputs, devices, fallback) = prepare(&shared, None).await?;
    order(
        &shared,
        Order::Standby {
            outputs,
            devices,
            fallback,
        },
    )
    .await
}

/// 待機をやめる（#18）。待っていて、送っていないときだけ（引き継いで送っているあいだは、配信先ごとの長押しで止める）。
#[tauri::command]
async fn stop_standby(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    let waiting = lock(&shared.status).as_ref().is_some_and(|st| {
        st.session.is_none() && st.pair.as_ref().is_some_and(|p| p.standby.is_some())
    });
    if !waiting {
        return Err(OrderError::Refused {
            reason: Refusal::NotStandby,
        });
    }
    order(&shared, Order::StopAll).await
}

/// 引き継いだバックアップを、メインへ戻す（#18。画面では長押し）。
#[tauri::command]
async fn hand_back(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), OrderError> {
    order(&shared, Order::HandBack).await
}

/// 配信先を1つ始める。送っていなければ、開始前の点検を通ったときだけ、その配信先だけで送出を始める。
#[tauri::command]
async fn start_output(
    shared: tauri::State<'_, Arc<Shared>>,
    output_id: String,
) -> Result<(), OrderError> {
    let shared = Arc::clone(&shared);
    let sending = lock(&shared.status)
        .as_ref()
        .is_some_and(|st| st.session.is_some());
    if sending {
        return order(&shared, Order::StartOutput(output_id)).await;
    }
    let (outputs, devices, fallback) = prepare(&shared, Some(output_id)).await?;
    order(
        &shared,
        Order::Start {
            outputs,
            devices,
            fallback,
        },
    )
    .await
}

/// 開始前の点検（#12）。機器の一覧を取り直し、FFmpeg の指紋を確かめ直してから、中核の `check::pre_start` で決める。
/// 通れば、始める配信先と、FFmpeg に渡す機器の識別を返す。
async fn prepare(
    shared: &Arc<Shared>,
    only: Option<String>,
) -> Result<(Vec<String>, Option<Picked>, Option<VideoEncoder>), OrderError> {
    let shared = Arc::clone(shared);
    tauri::async_runtime::spawn_blocking(move || {
        let _one = shared.listing.try_lock().map_err(|_| OrderError::Busy)?;
        match idle(&shared) {
            Ok(()) => {}
            Err(Why::Sending) => {
                return Err(OrderError::Refused {
                    reason: Refusal::AlreadySending,
                })
            }
            Err(_) => return Err(OrderError::NoSender),
        }
        let venue = lock(&shared.venue).clone().ok_or(OrderError::NoVenue)?;
        check_ffmpeg(&shared);
        if matches!(venue.input, Input::Device { .. }) {
            list_now(&shared);
        }
        let devices = lock(&shared.devices).clone();
        let keys = lock(&shared.keys).clone();
        let pick = *lock(&shared.pick);
        let ffmpeg = lock(&shared.ffmpeg).clone();
        let pre = pre_start(&venue, devices.as_ref(), &keys, pick, &ffmpeg);
        let (passed, outputs) = match &only {
            None => (pre.passed(), enabled_ids(&venue)),
            Some(id) => (pre.passes_for(&venue, &keys, id), vec![id.clone()]),
        };
        let marks: Vec<String> = pre.checks.iter().map(|c| format!("{:?}", c.mark)).collect();
        record(
            &shared.log,
            &format!("checked before starting: {}", marks.join(", ")),
        );
        if !passed {
            return Err(OrderError::NotReady);
        }
        // 開始前の試し圧縮（#36）。送出役が何も送っていないことは上で確かめた。終わってから送出を始める
        let Pick::Chosen(encoder) = pick else {
            return Err(OrderError::NoEncoder);
        };
        if !try_encoding(&shared, &venue, encoder, pre.picked.as_ref()) {
            return Err(OrderError::NotReady);
        }
        // 予備の方式も試す（#44）。間に合うと確かめたときだけ送出役に渡す。通らなくても送出は始める
        let fallback = encoder
            .fallback()
            .filter(|&f| try_fallback(&shared, &venue, f, pre.picked.as_ref()));
        Ok((outputs, pre.picked, fallback))
    })
    .await
    .map_err(|_| OrderError::NoSender)?
}

/// 開始前の試し圧縮をして、結果を画面の点検に出す（#36、設計書 7.5）。実時間で圧縮できたときだけ `true`。
/// 機器の一覧を取る・部品を試すのと同じく、`listing` を持っているあいだに呼ぶ。
fn try_encoding(
    shared: &Shared,
    venue: &Profile,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> bool {
    let set = |state| {
        *lock(&shared.trial) = Some(Tried {
            input: venue.input.clone(),
            video: venue.video.clone(),
            state,
            fallback: None,
        });
    };
    set(trial::State::Running);
    let outcome = run_trial(shared, venue, encoder, picked);
    set(trial::State::Done(outcome));
    matches!(outcome, trial::Outcome::Kept { .. })
}

/// 予備の方式の試し圧縮をして、結果を画面の点検に出す（#44）。実時間で圧縮できたときだけ `true`。
fn try_fallback(
    shared: &Shared,
    venue: &Profile,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> bool {
    let set = |state| {
        if let Some(t) = lock(&shared.trial).as_mut() {
            t.fallback = Some((encoder, state));
        }
    };
    set(trial::State::Running);
    let outcome = run_trial(shared, venue, encoder, picked);
    set(trial::State::Done(outcome));
    matches!(outcome, trial::Outcome::Kept { .. })
}

/// 同梱の FFmpeg で試し圧縮をして、記録に残す。
fn run_trial(
    shared: &Shared,
    venue: &Profile,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
) -> trial::Outcome {
    let outcome = match beside_this_exe(FFMPEG_EXE) {
        Ok(ffmpeg) => {
            let tried = livecarrier_sender::trial::run(&ffmpeg, venue, encoder, picked);
            for l in &tried.stderr_tail {
                record(&shared.log, &format!("trial encode: {l}"));
            }
            tried.outcome
        }
        Err(e) => {
            record(&shared.log, &format!("cannot find FFmpeg: {e}"));
            trial::Outcome::Unknown {
                why: trial::Why::NotRun,
            }
        }
    };
    record(
        &shared.log,
        &format!(
            "tried encoding {} with {}: {outcome:?}",
            trial::quality(&venue.video),
            encoder.id()
        ),
    );
    outcome
}

/// 送出の最中に、配信先を1つ止める（画面では 1 秒の長押し）。
#[tauri::command]
async fn stop_output(
    shared: tauri::State<'_, Arc<Shared>>,
    output_id: String,
) -> Result<(), OrderError> {
    // 送っている最後の配信先なら、取り込み・圧縮も止めて送出を終える（送出中は「すべて停止」を置かないため。#12）
    let all = lock(&shared.status)
        .as_ref()
        .is_some_and(|st| screen::stop_what(st, &output_id) == screen::StopWhat::All);
    if all {
        return order(&shared, Order::StopAll).await;
    }
    order(&shared, Order::StopOutput(output_id)).await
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
        Order::HandBack => supervisor.hand_back(),
        Order::Standby {
            outputs,
            devices,
            fallback,
        } => {
            let _idle = shared.listing.try_lock().map_err(|_| OrderError::Busy)?;
            let venue = lock(&shared.venue).clone().ok_or(OrderError::NoVenue)?;
            let Pick::Chosen(encoder) = *lock(&shared.pick) else {
                return Err(OrderError::NoEncoder);
            };
            supervisor.standby(
                profile::write(&venue),
                encoder_name(encoder),
                *fallback,
                devices.clone(),
                outputs.clone(),
            )
        }
        Order::StopOutput(id) => supervisor.stop_output(id.clone()),
        Order::StartOutput(id) => supervisor.start_output(id.clone()),
        Order::Start { .. } if sending => {
            return Err(OrderError::Refused {
                reason: Refusal::AlreadySending,
            })
        }
        Order::Start {
            outputs,
            devices,
            fallback,
        } => {
            // 機器の一覧を取っている・圧縮の部品を試しているあいだは始めない（設計書 10.2）
            let _idle = shared.listing.try_lock().map_err(|_| OrderError::Busy)?;
            let venue = lock(&shared.venue).clone().ok_or(OrderError::NoVenue)?;
            let Pick::Chosen(encoder) = *lock(&shared.pick) else {
                return Err(OrderError::NoEncoder);
            };
            supervisor.start(
                profile::write(&venue),
                encoder_name(encoder),
                *fallback,
                devices.clone(),
                outputs.clone(),
            )
        }
    };
    match answer {
        Ok(Response::Refused { reason }) => Err(OrderError::Refused { reason }),
        Ok(_) => Ok(()),
        Err(_) => Err(OrderError::NoSender),
    }
}

fn encoder_name(e: VideoEncoder) -> String {
    e.id().to_owned()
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
    let mut return_target = return_monitor::TargetOf::default();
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
                Notice::Gap { since, seconds } => {
                    record(
                        log,
                        &format!(
                            "sending was interrupted from {} for {seconds:.1} s (the sender stopped)",
                            jst(since)
                        ),
                    );
                    if let Some(dir) = &shared.records {
                        if let Err(e) = records::add_gap(dir, since, seconds) {
                            record(log, &format!("could not add the gap to the record: {e}"));
                        }
                    }
                }
                Notice::Status(status) => set_status(&shared, Some(*status)),
            }
        }
        // 二重化（#18）：戻りの映像の監視が確かめたことを送出役へ渡す（待機のバックアップが引き継ぐかを決めるのに使う）
        forward_return_seen(&shared, &supervisor, &mut return_target);
        // 送っていないと分かったら、圧縮の部品を1回だけ試す（試せなかったときは、次に送っていないときにもう一度）。
        // 機器を使う現場を開いていて、まだ機器の一覧を取っていなければ取る（開始前の点検に出すため。#12）
        let want_pick = *lock(&shared.pick) == Pick::Checking;
        let want_devices = lock(&shared.devices).is_none()
            && lock(&shared.venue)
                .as_ref()
                .is_some_and(|v| matches!(v.input, Input::Device { .. }));
        if (want_pick || want_devices)
            && may_list(lock(&shared.status).as_ref()).is_ok()
            && !picking.swap(true, Ordering::SeqCst)
        {
            let shared = Arc::clone(&shared);
            let picking = Arc::clone(&picking);
            std::thread::spawn(move || {
                if want_pick {
                    pick_encoder(&shared);
                }
                if want_devices {
                    let _one = lock(&shared.listing);
                    list_now(&shared);
                }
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

/// 戻りの映像の様子を送出役へ渡す（#18）。二重化のつながりを開いているときだけ。送出役は 3 秒より古いものを「分からない」にする。
fn forward_return_seen(
    shared: &Shared,
    supervisor: &Supervisor,
    target: &mut return_monitor::TargetOf,
) {
    let status = lock(&shared.status).clone();
    let Some(status) = status.filter(|s| s.pair.is_some()) else {
        return;
    };
    let wanted = target.get(Some(&status)).is_some();
    let view = lock(&shared.return_monitor).view(wanted);
    let seen = livecarrier_core::pair::return_seen_of(wanted, view.state, &view.findings);
    if let Err(e) = supervisor.return_seen(seen) {
        record(
            &shared.log,
            &format!("could not tell the sender about the return: {e}"),
        );
    }
}

/// 送っている映像（#14）と戻りの映像（#15）の監視のスレッドを起動する。用意できなければ記録に残し、起動しない
/// （画面は、送っていれば「監視が止まっています」と出す）。
fn start_monitor(shared: &Arc<Shared>) {
    let found = (|| {
        Ok::<_, std::io::Error>((
            beside_this_exe(FFMPEG_EXE)?,
            beside_this_exe(SENDER_EXE)?,
            livecarrier_sender::paths::runtime_dir()?,
        ))
    })();
    let (ffmpeg, sender, dir) = match found {
        Ok(f) => f,
        Err(e) => return record(&shared.log, &format!("cannot start the monitor: {e}")),
    };
    let reading = Arc::clone(shared);
    let latest = Arc::clone(&shared.monitor);
    {
        let (ffmpeg, sender, dir) = (ffmpeg.clone(), sender.clone(), dir.clone());
        std::thread::spawn(move || {
            monitor::run(
                ffmpeg,
                sender,
                dir,
                move || monitor::port_of(lock(&reading.status).as_ref()),
                latest,
            )
        });
    }
    // 戻りの映像の監視（#15）も同じ FFmpeg と置き場を使う
    let reading = Arc::clone(shared);
    let latest = Arc::clone(&shared.return_monitor);
    std::thread::spawn(move || {
        let mut target = return_monitor::TargetOf::default();
        return_monitor::run(
            ffmpeg,
            sender,
            dir,
            move || target.get(lock(&reading.status).as_ref()),
            latest,
        )
    });
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app_info,
            notices,
            window_ready,
            list_devices,
            save_key,
            delete_key,
            key_state,
            screen,
            monitor_view,
            monitor_image,
            return_view,
            return_image,
            acknowledge_alarm,
            start_all,
            standby,
            stop_standby,
            hand_back,
            start_output,
            stop_output,
            venue,
            open_venue,
            new_venue,
            fresh_output_id,
            input_edit,
            set_venue,
            record_view,
            save_record_csv,
            set_keep_days
        ])
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let log = app.path().app_log_dir().ok().and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                Some(dir.join("livecarrier.log"))
            });
            let records = records::dir();
            if records.is_none() {
                record(&log, "no folder for records");
            }
            let shared = Arc::new(Shared {
                log,
                records,
                ..Shared::default()
            });
            if let Some(dir) = shared.records.clone() {
                let log = shared.log.clone();
                std::thread::spawn(move || match records::prune(&dir) {
                    Ok(0) => {}
                    Ok(n) => record(&log, &format!("removed {n} old record files")),
                    Err(e) => record(&log, &format!("could not remove old records: {e}")),
                });
            }
            app.manage(Arc::clone(&shared));
            let checking = Arc::clone(&shared);
            std::thread::spawn(move || check_ffmpeg(&checking));
            start_monitor(&shared);
            std::thread::spawn(move || watch_sender(shared));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let shared = Arc::clone(&window.state::<Arc<Shared>>());
                if must_ask_before_closing(&shared) {
                    api.prevent_close();
                    let w = window.clone();
                    ask_before_closing(window.app_handle(), &shared, move || {
                        let _ = w.close();
                    });
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("Livecarrier could not start its window")
        .run(|app, event| {
            // macOS の「終了」など、窓を閉じずにアプリを終えるとき
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                let shared = Arc::clone(&app.state::<Arc<Shared>>());
                if code.is_none() && must_ask_before_closing(&shared) {
                    api.prevent_exit();
                    let a = app.clone();
                    ask_before_closing(app, &shared, move || a.exit(0));
                }
            }
        });
}
