//! 自動確認で、本物の鍵の保管場所（Windows の資格情報マネージャー、macOS のキーチェーン）を確かめる（#10）。
//!
//! 使い方：`key_check <送出役の実行ファイル> <現場ファイル> <圧縮の部品> [<探すフォルダ>...]`
//!
//! 1. 送出役を起動してつなぐ（前の送出役が動いていれば、終わるのを待つ）
//! 2. 試しのキーを作り、保存・確かめ・送出・止める・削除を窓と同じやりとりで頼む。
//!    送出を始められれば、送出役が鍵の保管場所からキーを読めている
//! 3. 送出役を終え、送出役の置き場（記録を含む）と渡されたフォルダのファイルに、キーの文字が無いことを確かめる
//!
//! 試しのキーは毎回でたらめに作り、どこにも出さない（この確認の出力にも出さない）。
//! 送出役の記録に、FFmpeg に渡す行が伏せ字（`****`）で出ていることも確かめる。

use livecarrier_core::ipc::{Request, Response, Status};
use livecarrier_core::profile;
use livecarrier_core::redact::{StreamKey, MASK};
use livecarrier_sender::client::{spawn_sender, Client};
use livecarrier_sender::paths;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("key_check: ok");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("key_check: FAILED: {why}");
            ExitCode::FAILURE
        }
    }
}

/// でたらめな試しのキー。英数字とハイフンだけにする。
fn random_key() -> StreamKey {
    let mut parts = Vec::new();
    for i in 0..2u8 {
        let mut h = RandomState::new().build_hasher();
        h.write_u8(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        parts.push(format!("{:016x}", h.finish()));
    }
    StreamKey::new(format!("example-key-{}", parts.join("")))
        .expect("letters, digits and hyphens make a key")
}

/// 新しく起動した送出役につなぐ。前の確認の送出役（試験用のキーを読むものなど）が動いていれば、
/// 窓がつながっていない送出役は少しで終わる（`IDLE_EXIT`）ので、終わるのを待ってから起動する。
fn connect(sender: &Path, runtime_dir: &Path) -> Result<Client, String> {
    // つなぐたびに送出役の「窓がいない」時間は数え直しになるので、確かめる間は IDLE_EXIT より長く空ける
    let mut tries = 0;
    while let Ok((c, pid)) = Client::connect(runtime_dir, sender) {
        drop(c);
        tries += 1;
        if tries > 3 {
            return Err(format!("an earlier sender (pid {pid}) is still running"));
        }
        println!("key_check: waiting for an earlier sender (pid {pid}) to end");
        std::thread::sleep(livecarrier_sender::IDLE_EXIT + Duration::from_secs(5));
    }
    let pid = spawn_sender(sender, &paths::sender_log(runtime_dir))
        .map_err(|e| format!("could not start the sender: {e}"))?;
    println!("key_check: started the sender (pid {pid})");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match Client::connect(runtime_dir, sender) {
            Ok((c, _)) => return Ok(c),
            Err(e) if Instant::now() > deadline => {
                return Err(format!("could not connect to the sender: {e}"))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn ask(client: &Client, request: Request, what: &str) -> Result<Response, String> {
    let r = client
        .request(request)
        .map_err(|e| format!("{what}: {e}"))?;
    // 答えにキーは入らない（入れる項目がない）ので、そのまま出してよい
    println!("key_check: {what} -> {r:?}");
    Ok(r)
}

fn status(client: &Client) -> Result<Status, String> {
    match client.request(Request::Status {}) {
        Ok(Response::Status { status }) => Ok(*status),
        other => Err(format!("status: {other:?}")),
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "key_check <sender> <profile> <encoder> [<folder>...]";
    let sender = PathBuf::from(args.next().ok_or(usage)?);
    let profile_text = std::fs::read_to_string(args.next().ok_or(usage)?)
        .map_err(|e| format!("the profile: {e}"))?;
    let encoder = args.next().ok_or(usage)?;
    let folders: Vec<PathBuf> = args.map(PathBuf::from).collect();

    let profile = profile::read(&profile_text).map_err(|p| format!("the profile: {p:?}"))?;
    let output = profile
        .outputs
        .iter()
        .find(|o| o.enabled)
        .ok_or("the profile has no enabled output")?;
    let (name, key_ref) = (profile.name.clone(), output.key_ref.clone());
    let key = random_key();

    let runtime_dir = paths::runtime_dir().map_err(|e| format!("the sender's folder: {e}"))?;
    let client = connect(&sender, &runtime_dir)?;

    let state = |present: bool| Response::KeyState { present };
    let key_state = || Request::KeyState {
        profile_name: name.clone(),
        key_ref: key_ref.clone(),
    };
    let delete = || Request::DeleteKey {
        profile_name: name.clone(),
        key_ref: key_ref.clone(),
    };

    // 前の確認の残りがあれば消す
    ask(&client, delete(), "delete before the check")?;
    expect(
        ask(&client, key_state(), "state before saving")?,
        state(false),
    )?;
    expect(
        ask(
            &client,
            Request::SaveKey {
                profile_name: name.clone(),
                key_ref: key_ref.clone(),
                key: key.clone(),
            },
            "save",
        )?,
        Response::KeySaved {},
    )?;
    expect(
        ask(&client, key_state(), "state after saving")?,
        state(true),
    )?;

    // 送出役が鍵の保管場所からキーを読めれば、送出を始める
    expect(
        ask(
            &client,
            Request::Start {
                profile: profile_text.clone(),
                encoder,
                fallback: None,
                devices: None,
                outputs: vec![output.id.clone()],
            },
            "start",
        )?,
        Response::Started {},
    )?;
    std::thread::sleep(Duration::from_secs(5));
    let s = status(&client)?;
    println!(
        "key_check: while sending: capture={:?} {:?}",
        s.capture,
        s.destinations
            .iter()
            .map(|d| format!("{}={:?}", d.id, d.state))
            .collect::<Vec<_>>()
    );
    expect(
        ask(&client, Request::Stop {}, "stop")?,
        Response::Stopping {},
    )?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !status(&client)?.destinations.is_empty() {
        if Instant::now() > deadline {
            return Err("the sender did not stop".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    expect(
        ask(&client, delete(), "delete")?,
        Response::KeyDeleted { existed: true },
    )?;
    expect(
        ask(&client, key_state(), "state after deleting")?,
        state(false),
    )?;
    expect(ask(&client, Request::Quit {}, "quit")?, Response::Bye {})?;
    drop(client);
    // 送出役が記録を書き終えて終わるのを待つ
    std::thread::sleep(Duration::from_secs(2));

    // 送出役の記録に、FFmpeg に渡す行が伏せ字で出ている
    let log = std::fs::read_to_string(paths::sender_log(&runtime_dir))
        .map_err(|e| format!("the sender's log: {e}"))?;
    let forwarder = log
        .lines()
        .rev()
        .find(|l| l.contains(&format!("starting the forwarder for {}:", output.id)))
        .ok_or("the sender's log has no forwarder line")?;
    if !forwarder.contains(MASK) {
        return Err("the forwarder line in the sender's log has no mask".into());
    }

    // キーの文字がどのファイルにも無い
    // 別のフォルダの中にあるフォルダは、二重に数えないよう外す（Windows は送出役の置き場がアプリのフォルダの中）
    let mut places: Vec<PathBuf> = Vec::new();
    for p in std::iter::once(runtime_dir).chain(folders) {
        let p = std::fs::canonicalize(&p).unwrap_or(p);
        if !places.iter().any(|q| p.starts_with(q)) {
            places.retain(|q| !q.starts_with(&p));
            places.push(p);
        }
    }
    // そのままの形と、UTF-16（Windows の文字の形）の両方を探す
    let text = key.for_key_store();
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let needles = [text.as_bytes().to_vec(), utf16];
    let mut found = Vec::new();
    let mut files = 0usize;
    for place in &places {
        if !place.exists() {
            println!(
                "key_check: {} does not exist; nothing to look at",
                place.display()
            );
            continue;
        }
        let before = files;
        scan(place, &needles, &mut files, &mut found)?;
        println!(
            "key_check: looked at {} file(s) in {}",
            files - before,
            place.display()
        );
    }
    if !found.is_empty() {
        return Err(format!(
            "the key is written in: {}",
            found
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    println!("key_check: the key is in none of {files} file(s)");
    Ok(())
}

fn expect(got: Response, want: Response) -> Result<(), String> {
    if got == want {
        Ok(())
    } else {
        Err(format!("expected {want:?}, got {got:?}"))
    }
}

fn scan(
    dir: &Path,
    needles: &[Vec<u8>],
    files: &mut usize,
    found: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_dir() {
            scan(&path, needles, files, found)?;
        } else if kind.is_file() {
            *files += 1;
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if needles
                .iter()
                .any(|n| bytes.windows(n.len()).any(|w| w == n.as_slice()))
            {
                found.push(path);
            }
        }
    }
    Ok(())
}
