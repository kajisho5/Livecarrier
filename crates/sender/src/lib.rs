//! Livecarrier の送出役（#43、設計書 7.7・10章）。
//!
//! 窓とは別の処理として動き、同梱の FFmpeg の起動・停止・見張りと、つなぎ直しを受け持つ。
//! 窓が落ちても送り続ける。窓は [`client`] で送出役につなぎ、状態を受け取って描き、操作を送るだけ。
//!
//! - 判断はすべて中核（`livecarrier-core`）を呼ぶ
//! - 窓なしで操作する手段（コマンドなど）は持たない。頼みは窓からの同じ PC の中の通信だけで受ける
//! - 配信キーの保存・読み出し・削除は送出役だけが行う（[`keys`]、#10）。窓は保存するときだけキーを渡し、送出役は窓へ返さない
//! - 現場ファイルの保存（[`save`]、#47）は窓が使う。途中で落ちても前の中身か新しい中身のどちらかが残る
//! - 本番の記録（[`record`]、#13）は送出役が書く。書けなくても送出は止めない
//! - 機器の一覧（[`devices`]）と圧縮の部品を選ぶこと（[`encoders`]）は窓が使う。送出役の処理の中では動かさない（#9・#11）
//! - 送っている映像の監視（[`monitor`]、#14）と戻りの映像の監視（[`return_watch`]、#15）も窓が使う。送出役は監視の口を知らせるだけで、監視の処理には触れない

pub mod awake;
pub mod client;
pub mod devices;
pub mod encoders;
pub mod monitor;
pub mod paths;
pub mod return_watch;
pub mod save;
pub mod transport;
pub mod trial;

mod child;
mod engine;
pub mod hash;
pub mod keys;
mod once;
mod pair_link;
pub mod record;
mod watch;

#[cfg(unix)]
pub mod guard;
#[cfg(windows)]
mod win;

use engine::{Engine, Event};
use livecarrier_core::ipc::{decode, encode, Request, Response};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use transport::{Conn, Listener};

/// 窓がつながっていなくて、送ってもいないとき、この長さで送出役を終える。
pub const IDLE_EXIT: Duration = Duration::from_secs(10);

/// 時間を進める間隔。
const TICK: Duration = Duration::from_millis(250);

/// 終わる前に、窓への答えを書き終えるのを待つ長さ。
const ANSWER_FLUSH: Duration = Duration::from_secs(1);

fn log(message: impl std::fmt::Display) {
    eprintln!("livecarrier-sender: {message}");
}

/// 送出役として動く。
pub fn run() -> ExitCode {
    let runtime_dir = match paths::runtime_dir() {
        Ok(d) => d,
        Err(e) => {
            log(format_args!("no private folder to work in: {e}"));
            return ExitCode::from(2);
        }
    };

    // 送出役が消えたら FFmpeg も止まるようにしてから、何かを起動する
    #[cfg(windows)]
    if let Err(e) = win::kill_children_with_me() {
        log(format_args!(
            "could not make FFmpeg stop together with the sender: {e}"
        ));
        return ExitCode::from(2);
    }

    let mut listener = match Listener::bind(&runtime_dir) {
        Ok(Ok(l)) => l,
        Ok(Err(transport::AlreadyRunning)) => {
            log("another sender is already running");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            log(format_args!("could not open the window connection: {e}"));
            return ExitCode::from(2);
        }
    };

    #[cfg(unix)]
    match guard::clean_leftovers(&runtime_dir) {
        Ok(0) => {}
        Ok(n) => log(format_args!("stopped {n} FFmpeg left by an earlier sender")),
        Err(e) => log(format_args!("could not look for FFmpeg left behind: {e}")),
    }

    let ffmpeg = paths::beside_this_exe(paths::FFMPEG_EXE)
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .unwrap_or_default();
    let key_source = keys::source();
    let (tx, rx) = mpsc::channel::<Event>();
    {
        let tx = tx.clone();
        let key_source = key_source.clone();
        std::thread::spawn(move || loop {
            match listener.accept() {
                Ok(conn) => {
                    let tx = tx.clone();
                    let key_source = key_source.clone();
                    std::thread::spawn(move || serve(conn, tx, &*key_source));
                }
                Err(e) => {
                    log(format_args!("a window could not connect: {e}"));
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        });
    }
    log(format_args!("ready (pid {})", std::process::id()));

    // 記録の置き場がなくても送る（記録の失敗で送出を止めない、#13）
    let records = record::records_dir();
    let ffmpeg_log = std::sync::Arc::new(record::FfmpegLog::new(records.clone()));
    let mut recorder = record::Recorder::new(records);
    let mut engine = Engine::new(ffmpeg, runtime_dir, key_source, tx, ffmpeg_log);
    let mut clients = 0usize;
    let mut alone_since = Some(Instant::now());
    // 答えたが、まだ窓へ書き終えていない数
    let mut unwritten = 0usize;
    loop {
        match rx.recv_timeout(TICK) {
            Ok(Event::Request { request, reply }) => {
                if reply.send(engine.handle(request)).is_ok() {
                    unwritten += 1;
                }
            }
            Ok(Event::Answered) => unwritten = unwritten.saturating_sub(1),
            Ok(Event::Progress { unit, gen, block }) => engine.progress(unit, gen, block),
            Ok(Event::CaptureProgress { gen, block }) => engine.capture_progress(gen, block),
            Ok(Event::Overrun { unit, gen }) => engine.overrun(unit, gen),
            Ok(Event::ClientConnected) => {
                clients += 1;
                alone_since = None;
            }
            Ok(Event::ClientGone) => {
                clients = clients.saturating_sub(1);
                if clients == 0 {
                    alone_since = Some(Instant::now());
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        engine.tick();
        recorder.observe(&engine.status());
        if engine.done() {
            log("quitting as the window asked");
            // 「終わる」という答えを窓へ書き終えてから終わる
            let deadline = Instant::now() + ANSWER_FLUSH;
            while unwritten > 0 {
                let left = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(left) {
                    Ok(Event::Answered) => unwritten -= 1,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            break;
        }
        if !engine.busy() && alone_since.is_some_and(|t| t.elapsed() >= IDLE_EXIT) {
            log("no window and nothing to send; quitting");
            break;
        }
    }
    ExitCode::SUCCESS
}

/// 1つの窓とのつながり。頼みを1つ読み、答えを1つ書く。
fn serve(mut conn: Conn, events: mpsc::Sender<Event>, key_source: &dyn keys::KeySource) {
    let _ = events.send(Event::ClientConnected);
    while let Ok(Some(line)) = conn.read_line() {
        let Some(request) = decode::<Request>(&line) else {
            if conn.write_line(&encode(&Response::BadRequest {})).is_err() {
                break;
            }
            continue;
        };
        // 鍵の保管場所への頼みは、ここで答える（FFmpeg の見張りを待たせない）
        let request = match keys::answer(key_source, request) {
            Ok(response) => {
                if conn.write_line(&encode(&response)).is_err() {
                    break;
                }
                continue;
            }
            Err(other) => *other,
        };
        let (reply, answer) = mpsc::channel();
        if events.send(Event::Request { request, reply }).is_err() {
            break;
        }
        let Ok(response) = answer.recv() else { break };
        let written = conn.write_line(&encode(&response));
        if events.send(Event::Answered).is_err() || written.is_err() {
            break;
        }
    }
    let _ = events.send(Event::ClientGone);
}
