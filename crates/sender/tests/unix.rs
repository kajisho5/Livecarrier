//! 送出役の、OS の部品を使うところのテスト（Linux と macOS）。#43
//!
//! FFmpeg を実際に送るところは、同梱の FFmpeg を使う Windows・macOS の自動確認で確かめる
//! （`scripts/verify/sender_e2e.py`）。ここでは、窓とのやりとり、見張り役、残った処理の片付けを確かめる。
#![cfg(unix)]

use livecarrier_core::ipc::{KeyProblem, Refusal, Request, Response, PROTOCOL};
use livecarrier_core::redact::StreamKey;
use livecarrier_sender::client::Client;
use livecarrier_sender::paths::RUNTIME_DIR_NAME;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SENDER: &str = env!("CARGO_BIN_EXE_livecarrier-sender");

/// テストごとの置き場（`TMPDIR` を分ける）。
struct Place {
    tmp: PathBuf,
}

impl Place {
    fn new(name: &str) -> Self {
        let tmp =
            std::env::temp_dir().join(format!("livecarrier-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        Self { tmp }
    }

    fn runtime_dir(&self) -> PathBuf {
        self.tmp.join(RUNTIME_DIR_NAME)
    }

    fn sender(&self) -> Child {
        Command::new(SENDER)
            .env("TMPDIR", &self.tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn connect(&self) -> Client {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match Client::connect(&self.runtime_dir(), Path::new(SENDER)) {
                Ok((c, _)) => return c,
                Err(e) if Instant::now() > deadline => panic!("could not connect: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

fn wait_exit(child: &mut Child, within: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if let Some(s) = child.try_wait().unwrap() {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

fn alive(pid: u32) -> bool {
    // ゾンビ（終わったが片付けられていない）は動いていないとみなす
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => !s
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
        Err(_) => false,
    }
}

#[test]
fn talks_to_the_window_and_quits_when_asked() {
    let place = Place::new("talk");
    let mut sender = place.sender();
    let client = place.connect();

    // 置き場とソケットは、いまの利用者だけが使える
    let dir_mode = std::fs::metadata(place.runtime_dir())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(dir_mode & 0o777, 0o700);
    let sock = place.runtime_dir().join("sender.sock");
    assert_eq!(
        std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
        0o600
    );

    match client
        .request(Request::Hello {
            protocol: PROTOCOL,
            version: "test".into(),
        })
        .unwrap()
    {
        Response::Hello { protocol, pid, .. } => {
            assert_eq!(protocol, PROTOCOL);
            assert_eq!(pid, sender.id());
        }
        other => panic!("{other:?}"),
    }
    match client.request(Request::Status {}).unwrap() {
        Response::Status { status } => {
            assert_eq!(status.session, None);
            assert!(status.destinations.is_empty());
        }
        other => panic!("{other:?}"),
    }
    // Linux には使える鍵の保管場所がない。保存したふりをせず、そう答える（#10）
    assert_eq!(
        client
            .request(Request::SaveKey {
                profile_name: "サンプル会場A".into(),
                key_ref: "main".into(),
                key: StreamKey::new("example-key-0001".into()).unwrap(),
            })
            .unwrap(),
        Response::KeyFailed {
            problem: KeyProblem::NoStore
        }
    );
    // 送出を始めていなければ、配信先ごとの開始は断る（#11）
    assert_eq!(
        client
            .request(Request::StartOutput {
                output_id: "main".into()
            })
            .unwrap(),
        Response::Refused {
            reason: Refusal::NotSending
        }
    );
    // Linux は送出役の対象ではない（同梱の FFmpeg がない）。推測で動かさずに断る
    assert_eq!(
        client
            .request(Request::Start {
                profile: "{}".into(),
                encoder: "h264_mf".into(),
                devices: None,
                fallback: None,
                outputs: vec!["main".into()],
            })
            .unwrap(),
        Response::Refused {
            reason: Refusal::UnsupportedOs
        }
    );
    assert_eq!(client.request(Request::Quit {}).unwrap(), Response::Bye {});
    let status = wait_exit(&mut sender, Duration::from_secs(5)).expect("the sender quits");
    assert!(status.success());
}

#[test]
fn broken_and_long_lines_are_answered_or_cut() {
    let place = Place::new("lines");
    let mut sender = place.sender();
    let _ = place.connect();
    let sock = place.runtime_dir().join("sender.sock");
    let mut raw = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    raw.write_all(b"{\"type\":\"format_disk\"}\n").unwrap();
    let mut answer = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&raw), &mut answer).unwrap();
    assert_eq!(answer, "{\"type\":\"bad_request\"}\n");
    // 上限より長い行はつながりごと切る。送出役は動き続ける
    let long = vec![b'x'; livecarrier_core::ipc::MAX_LINE + 10];
    let _ = raw.write_all(&long);
    let _ = raw.write_all(b"\n");
    let mut rest = String::new();
    let n = std::io::Read::read_to_string(&mut raw, &mut rest).unwrap_or(0);
    assert_eq!(n, 0, "{rest}");
    let client = place.connect();
    assert!(matches!(
        client.request(Request::Status {}),
        Ok(Response::Status { .. })
    ));
    assert_eq!(client.request(Request::Quit {}).unwrap(), Response::Bye {});
    assert!(wait_exit(&mut sender, Duration::from_secs(5)).is_some());
}

#[test]
fn only_one_sender_runs() {
    let place = Place::new("one");
    let mut first = place.sender();
    let client = place.connect();
    let mut second = place.sender();
    let status = wait_exit(&mut second, Duration::from_secs(5)).expect("the second one leaves");
    assert!(status.success());
    let mut err = String::new();
    std::io::Read::read_to_string(second.stderr.as_mut().unwrap(), &mut err).unwrap();
    assert!(err.contains("already running"), "{err}");
    assert_eq!(client.request(Request::Quit {}).unwrap(), Response::Bye {});
    assert!(wait_exit(&mut first, Duration::from_secs(5)).is_some());
}

#[test]
fn a_stale_socket_is_replaced() {
    let place = Place::new("stale");
    let mut first = place.sender();
    let _ = place.connect();
    // 送出役が強制終了され、ソケットのファイルだけが残った
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(place.runtime_dir().join("sender.sock").exists());
    let mut second = place.sender();
    let client = place.connect();
    assert_eq!(client.request(Request::Quit {}).unwrap(), Response::Bye {});
    assert!(wait_exit(&mut second, Duration::from_secs(5)).is_some());
}

#[test]
fn a_folder_other_people_can_open_is_refused() {
    let place = Place::new("perm");
    std::fs::create_dir_all(place.runtime_dir()).unwrap();
    std::fs::set_permissions(place.runtime_dir(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut sender = place.sender();
    let status = wait_exit(&mut sender, Duration::from_secs(5)).expect("it refuses to start");
    assert!(!status.success());
    let mut err = String::new();
    std::io::Read::read_to_string(sender.stderr.as_mut().unwrap(), &mut err).unwrap();
    assert!(err.contains("not a private folder"), "{err}");
}

/// 見張り役を、`program args...` を見張るように起動する。
fn guard(place: &Place, program: &str, args: &[&str]) -> Child {
    std::fs::create_dir_all(place.runtime_dir()).unwrap();
    std::fs::set_permissions(place.runtime_dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    Command::new(SENDER)
        .arg("--guard")
        .arg(place.runtime_dir())
        .arg(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn which(program: &str) -> PathBuf {
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {program}"))
        .output()
        .unwrap();
    let p = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim());
    std::fs::canonicalize(p).unwrap()
}

/// 見張り役が控えた、見張っている処理の番号。
fn watched_pid(place: &Place) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let found = std::fs::read_dir(place.runtime_dir())
            .unwrap()
            .find_map(|e| {
                let name = e.unwrap().file_name().into_string().unwrap();
                name.strip_prefix("ffmpeg-")?
                    .strip_suffix(".pid")?
                    .parse()
                    .ok()
            });
        if let Some(pid) = found {
            return pid;
        }
        assert!(Instant::now() < deadline, "the guard recorded nothing");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn guard_stops_a_program_that_ignores_q_when_the_sender_vanishes() {
    let place = Place::new("guard-kill");
    let sleep = which("sleep");
    let mut g = guard(&place, sleep.to_str().unwrap(), &["60"]);
    let pid = watched_pid(&place);
    assert!(alive(pid));
    // 送出役が消えた = 見張り役の標準入力が閉じた
    let started = Instant::now();
    drop(g.stdin.take());
    assert!(
        wait_exit(&mut g, Duration::from_secs(6)).is_some(),
        "the guard ends"
    );
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(2900),
        "it waits for q first: {took:?}"
    );
    assert!(!alive(pid), "the watched program is gone");
    assert!(
        std::fs::read_dir(place.runtime_dir())
            .unwrap()
            .next()
            .is_none(),
        "the record is removed"
    );
}

#[test]
fn guard_passes_what_the_sender_writes() {
    // 1バイト読んだら終わるプログラムで、見張り役が送出役の書いたもの（FFmpeg なら `q`）を渡すことを確かめる。
    // FFmpeg が `q` で終わることは、同梱の FFmpeg を使う自動確認で確かめる
    let place = Place::new("guard-q");
    let head = which("head");
    let mut g = guard(&place, head.to_str().unwrap(), &["-c", "1"]);
    let pid = watched_pid(&place);
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(pid));
    let started = Instant::now();
    g.stdin.as_mut().unwrap().write_all(b"q").unwrap();
    g.stdin.as_mut().unwrap().flush().unwrap();
    let status = wait_exit(&mut g, Duration::from_secs(3)).expect("the program ends");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(status.success(), "{status:?}");
    assert!(!alive(pid));
}

#[test]
fn guard_ends_with_the_program() {
    let place = Place::new("guard-exit");
    let sh = which("sh");
    let mut g = guard(&place, sh.to_str().unwrap(), &["-c", "exit 3"]);
    let status = wait_exit(&mut g, Duration::from_secs(5)).expect("the guard ends");
    assert_eq!(status.code(), Some(3));
}

#[test]
fn leftovers_are_stopped_only_when_the_program_matches() {
    let place = Place::new("leftovers");
    let dir = place.runtime_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let sleep = which("sleep");
    let mut ours = Command::new(&sleep).arg("60").spawn().unwrap();
    let mut other = Command::new(&sleep).arg("60").spawn().unwrap();
    std::fs::write(
        dir.join(format!("ffmpeg-{}.pid", ours.id())),
        sleep.as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    // 番号が使い回され、別のプログラムになっていた
    std::fs::write(
        dir.join(format!("ffmpeg-{}.pid", other.id())),
        b"/somewhere/else/ffmpeg",
    )
    .unwrap();
    assert_eq!(livecarrier_sender::guard::clean_leftovers(&dir).unwrap(), 1);
    assert!(
        wait_exit(&mut ours, Duration::from_secs(2)).is_some(),
        "ours is stopped"
    );
    assert!(
        other.try_wait().unwrap().is_none(),
        "the other one is left alone"
    );
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(
        std::fs::read_dir(&dir).unwrap().next().is_none(),
        "the records are removed"
    );
}
