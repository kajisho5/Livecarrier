//! 自動確認で窓の代わりに使う（#43 の「できた判定」）。窓と同じ [`Supervisor`] で送出役につなぐ。
//!
//! 使い方：`window_standin <送出役の実行ファイル> [<現場ファイル> <圧縮の部品> [<予備の方式>]]`
//! 予備の方式（#44）は、試し圧縮に通ったものとして送出役に渡す。
//! 現場ファイルを渡すと、つないだあとに送出を始める（送出役がもう送っていれば始めない）。
//! 0.5 秒ごとに状態を1行ずつ標準出力に書く（回線が詰まっている配信先は `congested=` に並べる）。止めるまで動き続ける。
//! 標準入力に `stop_output <id>`・`start_output <id>` と1行書くと、その配信先だけを止める・始める（#11）。
//! 環境変数 `LIVECARRIER_STANDIN_MONITOR` に同梱の FFmpeg を渡すと、窓と同じく送っている映像を監視し（#14）、
//! 状態の行に `monitor=` を足す（状態、何枚目の画像か、画像のバイト数、左右の音量、起動した回数、監視の FFmpeg の番号）。
//! `LIVECARRIER_STANDIN_MONITOR_SAVE` にファイルを渡すと、出している画像をそこに書く（自動確認で大きさを見るため）。
//! 二重化（#18）：`LIVECARRIER_STANDIN_STANDBY=1` なら、始める代わりに待機のバックアップとして待たせる。
//! `LIVECARRIER_STANDIN_RETURN` に戻りの映像の様子（`not_set` など）を渡すと、窓と同じく 0.5 秒ごとに送出役へ渡す。
//! 状態の行に `pair=`（相手の様子）、`standby=`、`peer_took_over=` を足す。
//! 標準入力に `stop`・`start`・`hand_back` と書くと、止める・始め直す・メインへ戻す。

use livecarrier_core::args::VideoEncoder;
use livecarrier_core::ipc::StateView;
use livecarrier_sender::client::{Notice, Supervisor};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    let mut args = std::env::args().skip(1);
    let sender = PathBuf::from(args.next().expect("the sender executable"));
    let start = match (args.next(), args.next()) {
        (Some(profile), Some(encoder)) => Some((
            std::fs::read_to_string(profile).expect("the profile"),
            encoder,
        )),
        _ => None,
    };
    let fallback = args
        .next()
        .map(|f| VideoEncoder::from_id(&f).expect("a known fallback encoder"));
    let mut watcher = std::env::var_os("LIVECARRIER_STANDIN_MONITOR").map(|ffmpeg| {
        let dir = livecarrier_sender::paths::runtime_dir().expect("a private folder");
        livecarrier_sender::monitor::Watcher::new(PathBuf::from(ffmpeg), sender.clone(), &dir)
    });
    let mut supervisor = Supervisor::new(sender).expect("a private folder");
    let mut started = start.is_none();
    let standby = std::env::var_os("LIVECARRIER_STANDIN_STANDBY").is_some_and(|v| v == "1");
    let return_seen = std::env::var("LIVECARRIER_STANDIN_RETURN").ok().map(|v| {
        livecarrier_core::ipc::decode::<livecarrier_core::pair::ReturnSeen>(&format!("\"{v}\""))
            .expect("a return state like not_set")
    });
    let (commands, typed) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            let Ok(line) = line else { break };
            if commands.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        while let Ok(line) = typed.try_recv() {
            let mut words = line.split_whitespace();
            let r = match (words.next(), words.next()) {
                (Some("stop_output"), Some(id)) => supervisor.stop_output(id.to_owned()),
                (Some("start_output"), Some(id)) => supervisor.start_output(id.to_owned()),
                (Some("stop"), None) => supervisor.stop(),
                (Some("hand_back"), None) => supervisor.hand_back(),
                (Some("start"), None) => {
                    started = false;
                    println!("standin: start again");
                    continue;
                }
                _ => {
                    println!("standin: unknown command {line:?}");
                    continue;
                }
            };
            println!("standin: {line} -> {r:?}");
        }
        for notice in supervisor.poll() {
            let line = match &notice {
                Notice::Status(s) => {
                    // 窓と同じく、取り込み・圧縮の処理が動いているときだけ監視の口を読む
                    let port = s
                        .out
                        .monitor_port
                        .filter(|_| s.capture == livecarrier_core::ipc::CaptureView::Running);
                    let monitor = match watcher.as_mut() {
                        Some(w) => {
                            w.want(port);
                            w.tick();
                            let m = w.snapshot();
                            if let (Some(path), Some((_, bytes))) = (
                                std::env::var_os("LIVECARRIER_STANDIN_MONITOR_SAVE"),
                                m.image.as_ref(),
                            ) {
                                let _ = std::fs::write(path, bytes.as_slice());
                            }
                            let db =
                                |v: Option<f32>| v.map_or("-".to_owned(), |d| format!("{d:.1}"));
                            format!(
                                " monitor={:?} image={} bytes={} l={} r={} starts={} pid={} speed={} dropped={}",
                                m.shown.state,
                                m.image.as_ref().map_or(0, |(n, _)| *n),
                                m.image.as_ref().map_or(0, |(_, b)| b.len()),
                                db(m.levels[0]),
                                db(m.levels[1]),
                                w.starts(),
                                m.pid.map_or("-".to_owned(), |p| p.to_string()),
                                s.out.speed_hundredths.map_or("-".to_owned(), |v| v.to_string()),
                                s.out.dropped_frames.map_or("-".to_owned(), |v| v.to_string()),
                            )
                        }
                        None => String::new(),
                    };
                    let states: Vec<String> = s
                        .destinations
                        .iter()
                        .map(|d| format!("{}={}", d.id, name(d.state)))
                        .collect();
                    if let Some(seen) = return_seen {
                        if let Err(e) = supervisor.return_seen(seen) {
                            println!("standin: return_seen -> {e}");
                        }
                    }
                    if !started {
                        if s.session.is_none() && s.pair.is_none() {
                            let (profile, encoder) = start.clone().unwrap();
                            // 「使う」になっている配信先をすべて始める（画面の「すべて始める」と同じ）
                            let outputs = livecarrier_core::profile::read(&profile)
                                .map(|p| livecarrier_core::plan::enabled_ids(&p))
                                .unwrap_or_default();
                            let r = if standby {
                                supervisor.standby(profile, encoder, fallback, None, outputs)
                            } else {
                                supervisor.start(profile, encoder, fallback, None, outputs)
                            };
                            println!(
                                "standin: {} -> {r:?}",
                                if standby { "standby" } else { "start" }
                            );
                        }
                        started = true;
                    }
                    let pair = match &s.pair {
                        Some(p) => format!(
                            " pair={} standby={} peer_took_over={}",
                            livecarrier_core::ipc::encode(&p.view).trim_end(),
                            p.standby.is_some(),
                            p.peer_took_over
                        ),
                        None => " pair=-".to_owned(),
                    };
                    let rates: Vec<String> = s
                        .destinations
                        .iter()
                        .filter_map(|d| d.kbps.map(|k| format!("{}:{k}kbps", d.id)))
                        .collect();
                    // 回線が詰まっている配信先（#45）。なければ「-」
                    let congested: Vec<&str> = s
                        .destinations
                        .iter()
                        .filter(|d| d.congested_since_ms.is_some())
                        .map(|d| d.id.as_str())
                        .collect();
                    format!(
                        "status active={} capture={:?} compressing={} congested={}{} {} | {}{}",
                        s.session.is_some(),
                        s.capture,
                        livecarrier_core::ipc::encode(&s.compressing).trim_end(),
                        if congested.is_empty() {
                            "-".to_owned()
                        } else {
                            congested.join(",")
                        },
                        pair,
                        states.join(" "),
                        rates.join(" "),
                        monitor
                    )
                }
                Notice::Gap { since, seconds } => format!(
                    "gap since={:.3} seconds={seconds:.1}",
                    since
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64()
                ),
                other => format!("{other:?}"),
            };
            let t = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            println!("{t:.3} {line}");
        }
        let _ = std::io::stdout().flush();
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn name(s: StateView) -> &'static str {
    match s {
        StateView::Stopped => "stopped",
        StateView::Connecting => "connecting",
        StateView::Sending => "sending",
        StateView::Reconnecting => "reconnecting",
        StateView::FailedAuth => "failed_auth",
        StateView::FailedStart => "failed_start",
    }
}
