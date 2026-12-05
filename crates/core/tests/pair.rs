//! 二重化の知らせと引き継ぎの判断（イシュー #17 の「できた判定」）。
//!
//! 時間を進めて、引き継ぐ場合と引き継がない場合（LAN だけ切れた、知らせが遅れただけ、合言葉が違う）を確かめる。
//! 通信はしない。知らせは [`pair::seal`] で作ったバイト列を、そのまま [`pair::Watch::heard`] に渡す。

use livecarrier_core::pair::{
    self, Clock, Notice, OutNotice, OutState, Reject, ReturnSeen, TakeOver, View, Watch, Why,
};
use livecarrier_core::profile::{self, Pair, ProblemKind, Role, WithoutReturn};

const PASS: &str = "example-pass-0001";
const OTHER: &str = "example-pass-0002";

fn settings(without_return: WithoutReturn) -> Pair {
    Pair {
        peer: "192.168.10.20:47100".into(),
        port: 47100,
        lost_sec: 5,
        failing_sec: 10,
        without_return,
    }
}

fn out(id: &str, state: OutState, growing: bool) -> OutNotice {
    OutNotice {
        id: id.into(),
        state,
        growing,
    }
}

fn notice(at_ms: u64, sending: bool, outputs: Vec<OutNotice>) -> Notice {
    Notice {
        format: pair::FORMAT,
        from: Role::Main,
        at_ms,
        sending,
        took_over: false,
        outputs,
    }
}

fn ok_outputs() -> Vec<OutNotice> {
    vec![
        out("main", OutState::Sending, true),
        out("backup", OutState::Sending, true),
    ]
}

fn failing_outputs() -> Vec<OutNotice> {
    vec![
        out("main", OutState::Reconnecting, false),
        out("backup", OutState::Failed, false),
    ]
}

/// メインの PC の代わり：1 秒ごとに知らせを作る。時計は 1970 年からのミリ秒（待機の PC の時計とずれていてよい）。
struct Main {
    clock: Clock,
    wall_ms: u64,
    pass: &'static str,
}

impl Main {
    fn new() -> Self {
        Self {
            clock: Clock::new(),
            wall_ms: 1_764_900_000_000,
            pass: PASS,
        }
    }

    fn say(&mut self, sending: bool, outputs: Vec<OutNotice>) -> Vec<u8> {
        self.wall_ms += 1000;
        let at = self.clock.next(self.wall_ms);
        pair::seal(&notice(at, sending, outputs), self.pass)
    }
}

/// 待機の PC の時間を 1 秒ずつ進める。`heard` が `true` の秒はメインの知らせが届く。
/// 引き継いだら、その時刻（始めてからの秒）を返す。
fn run(
    w: &mut Watch,
    main: &mut Main,
    seconds: std::ops::Range<u64>,
    mut each: impl FnMut(u64) -> (Option<Vec<OutNotice>>, ReturnSeen),
) -> Option<(u64, TakeOver)> {
    let mut took = None;
    for s in seconds {
        let now = s * 1000;
        let (said, ret) = each(s);
        if let Some(outputs) = said {
            let bytes = main.say(true, outputs);
            let _ = w.heard(now, &bytes, PASS);
        }
        if let Some(t) = w.tick(now, ret) {
            assert!(took.is_none(), "引き継ぎを2回返した");
            took = Some((s, t));
        }
    }
    took
}

fn standby(without_return: WithoutReturn) -> Watch {
    Watch::new(Role::BackupStandby, &settings(without_return))
}

// ---- 知らせの形 ---------------------------------------------------------------

#[test]
fn a_sealed_notice_opens_with_the_same_passphrase_only() {
    let n = notice(1_000, true, ok_outputs());
    let bytes = pair::seal(&n, PASS);
    assert_eq!(pair::open(&bytes, PASS), Ok(n));
    assert_eq!(pair::open(&bytes, OTHER), Err(Reject::BadMac));
}

#[test]
fn the_passphrase_is_never_in_the_notice() {
    let bytes = pair::seal(&notice(1_000, true, ok_outputs()), PASS);
    let text = String::from_utf8(bytes).unwrap();
    assert!(!text.contains(PASS));
    // 中身の JSON、改行、印（16進 64 文字）
    let (body, mac) = text.rsplit_once('\n').unwrap();
    assert!(body.starts_with('{'));
    assert_eq!(mac.len(), 64);
}

#[test]
fn a_changed_notice_is_thrown_away() {
    let bytes = pair::seal(&notice(1_000, true, ok_outputs()), PASS);
    let text = String::from_utf8(bytes).unwrap();
    let forged = text.replace("\"sending\":true", "\"sending\":false");
    assert_ne!(forged, text);
    assert_eq!(pair::open(forged.as_bytes(), PASS), Err(Reject::BadMac));
}

#[test]
fn malformed_bytes_are_thrown_away_before_reading() {
    assert_eq!(pair::open(b"", PASS), Err(Reject::Malformed));
    assert_eq!(pair::open(b"{}", PASS), Err(Reject::Malformed));
    assert_eq!(pair::open(b"{}\nzz", PASS), Err(Reject::Malformed));
    let big = vec![b' '; pair::MAX_LEN + 1];
    assert_eq!(pair::open(&big, PASS), Err(Reject::Malformed));
    // 印は合うが、形の番号が違う
    let sealed = pair::seal(&notice(1, true, vec![]), PASS);
    let text = String::from_utf8(sealed).unwrap();
    let (body, _) = text.rsplit_once('\n').unwrap();
    assert!(body.contains("\"format\":1"));
    // 形の番号だけを変えた中身に、正しい印を付け直す
    let other = body.replace("\"format\":1", "\"format\":2");
    let resealed = reseal(other.as_bytes());
    assert_eq!(pair::open(&resealed, PASS), Err(Reject::Unreadable));
    // 印は合うが、知らない項目がある
    let extra = body.replacen('{', "{\"extra\":1,", 1);
    assert_eq!(
        pair::open(&reseal(extra.as_bytes()), PASS),
        Err(Reject::Unreadable)
    );
}

/// 中身をそのままにして、正しい印を付ける（[`pair::seal`] と同じ作り方を、知らせの型を通さずに行う）。
fn reseal(body: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(PASS.as_bytes()).unwrap();
    mac.update(body);
    let tag = mac.finalize().into_bytes();
    let mut out = body.to_vec();
    out.push(b'\n');
    for b in tag.iter() {
        out.extend_from_slice(format!("{b:02x}").as_bytes());
    }
    out
}

#[test]
fn the_sender_clock_never_goes_back() {
    let mut c = Clock::new();
    assert_eq!(c.next(5_000), 5_000);
    assert_eq!(c.next(6_000), 6_000);
    // この PC の時計が戻った
    assert_eq!(c.next(2_000), 6_001);
    assert_eq!(c.next(6_001), 6_002);
    assert_eq!(c.next(9_000), 9_000);
}

#[test]
fn old_and_repeated_notices_are_thrown_away() {
    let mut w = standby(WithoutReturn::Stay);
    let first = pair::seal(&notice(10_000, true, ok_outputs()), PASS);
    let second = pair::seal(&notice(11_000, true, ok_outputs()), PASS);
    assert_eq!(w.heard(0, &first, PASS), Ok(None));
    assert_eq!(w.heard(1_000, &second, PASS), Ok(None));
    assert_eq!(w.heard(2_000, &second, PASS), Err(Reject::Old));
    assert_eq!(w.heard(2_000, &first, PASS), Err(Reject::Old));
}

#[test]
fn notices_from_the_same_role_are_thrown_away() {
    let mut from_backup = notice(1_000, true, ok_outputs());
    from_backup.from = Role::BackupStandby;
    let bytes = pair::seal(&from_backup, PASS);
    let mut w = standby(WithoutReturn::Stay);
    assert_eq!(w.heard(0, &bytes, PASS), Err(Reject::WrongRole));
    // メインはバックアップの知らせを受け取る（相手が見えるかを出すため）
    let mut m = Watch::new(Role::Main, &settings(WithoutReturn::Stay));
    assert_eq!(m.heard(0, &bytes, PASS), Ok(None));
    let own = pair::seal(&notice(2_000, true, ok_outputs()), PASS);
    assert_eq!(m.heard(0, &own, PASS), Err(Reject::WrongRole));
}

// ---- 引き継ぐ場合 ---------------------------------------------------------------

/// メインの PC が止まった：知らせが来なくなり、戻りの映像も届かない。
#[test]
fn takes_over_when_the_main_pc_stops_and_the_return_is_gone() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    // 0〜19 秒は届く。20 秒から来ない。戻りは 26 秒から「受け取れない」
    let took = run(&mut w, &mut main, 0..60, |s| {
        let said = (s < 20).then(ok_outputs);
        let ret = if s >= 26 {
            ReturnSeen::NotReceiving
        } else {
            ReturnSeen::Receiving
        };
        (said, ret)
    });
    let (s, t) = took.expect("引き継いでいない");
    assert_eq!(s, 26);
    assert_eq!(t.why, Why::Lost);
    assert_eq!(t.return_seen, ReturnSeen::NotReceiving);
    assert_eq!(w.view(60_000), View::TookOver(t));
}

/// 知らせが `lost_sec` ちょうどで引き継ぐ（それより前には引き継がない）。
#[test]
fn lost_counts_from_the_last_notice() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..30, |s| {
        ((s <= 10).then(ok_outputs), ReturnSeen::NotReceiving)
    });
    // 最後の知らせは 10 秒。5 秒たった 15 秒で引き継ぐ
    assert_eq!(took.map(|(s, _)| s), Some(15));
}

/// メインは知らせを送るが、どの配信先も送れていない状態が 10 秒続いた。
#[test]
fn takes_over_when_the_main_keeps_failing() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..40, |s| {
        let outputs = if s < 5 {
            ok_outputs()
        } else {
            failing_outputs()
        };
        let ret = if s >= 5 {
            ReturnSeen::NotReceiving
        } else {
            ReturnSeen::Receiving
        };
        (Some(outputs), ret)
    });
    let (s, t) = took.expect("引き継いでいない");
    assert_eq!(s, 15);
    assert_eq!(t.why, Why::MainFailing);
}

/// 「送出中」でも送った量が増えていなければ、送れていないと数える。
#[test]
fn sending_without_growing_counts_as_failing() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..40, |s| {
        let outputs = if s < 3 {
            ok_outputs()
        } else {
            vec![
                out("main", OutState::Sending, false),
                out("backup", OutState::Sending, false),
            ]
        };
        (Some(outputs), ReturnSeen::NotReceiving)
    });
    assert_eq!(took.map(|(s, t)| (s, t.why)), Some((13, Why::MainFailing)));
}

/// 戻りの URL がない現場で、「引き継ぐ」を選んでいる。
#[test]
fn without_a_return_url_it_follows_the_venue_file() {
    for (choice, expected) in [
        (WithoutReturn::TakeOver, Some(15)),
        (WithoutReturn::Stay, None),
    ] {
        let mut w = standby(choice);
        let mut main = Main::new();
        let took = run(&mut w, &mut main, 0..40, |s| {
            ((s <= 10).then(ok_outputs), ReturnSeen::NotSet)
        });
        assert_eq!(took.map(|(s, _)| s), expected, "{choice:?}");
    }
}

/// 戻りの映像が「分からない」ときは「届いていない」と見なさず、現場ファイルの選択に従う。
#[test]
fn an_unknown_return_is_not_taken_as_gone() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..60, |s| {
        ((s <= 10).then(ok_outputs), ReturnSeen::Unknown)
    });
    assert_eq!(took, None);
    assert_eq!(w.view(60_000), View::Held { why: Why::Lost });

    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..60, |s| {
        ((s <= 10).then(ok_outputs), ReturnSeen::Unknown)
    });
    assert_eq!(
        took.map(|(s, t)| (s, t.return_seen)),
        Some((15, ReturnSeen::Unknown))
    );
}

/// 引き継いだあとでメインが戻っても、自動では戻さない。
#[test]
fn never_hands_back_by_itself() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..120, |s| {
        let said = (!(10..20).contains(&s)).then(ok_outputs);
        let ret = if (16..25).contains(&s) {
            ReturnSeen::NotReceiving
        } else {
            ReturnSeen::Receiving
        };
        (said, ret)
    });
    let (s, t) = took.expect("引き継いでいない");
    assert_eq!(s, 16);
    assert_eq!(w.view(119_000), View::TookOver(t));
}

/// 送られた古い知らせを繰り返されても、メインが生きているとは見なさない。
#[test]
fn replayed_notices_do_not_keep_a_stopped_main_alive() {
    let mut w = standby(WithoutReturn::Stay);
    let mut main = Main::new();
    let mut captured = Vec::new();
    let mut took = None;
    for s in 0..40u64 {
        let now = s * 1000;
        if s < 10 {
            let bytes = main.say(true, ok_outputs());
            let _ = w.heard(now, &bytes, PASS);
            captured.push(bytes);
        } else {
            // メインは止まったが、LAN の誰かが拾った知らせを送り直してくる
            let again = &captured[(s as usize) % captured.len()];
            assert_eq!(w.heard(now, again, PASS), Err(Reject::Old));
        }
        if let Some(t) = w.tick(now, ReturnSeen::NotReceiving) {
            took = Some((s, t.why));
        }
    }
    assert_eq!(took, Some((14, Why::Lost)));
}

// ---- 引き継がない場合 ---------------------------------------------------------------

/// LAN だけが切れた：知らせは来ないが、メインは送り続けていて戻りの映像が届いている。
#[test]
fn does_not_take_over_when_only_the_lan_is_cut() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..300, |s| {
        ((s < 20).then(ok_outputs), ReturnSeen::Receiving)
    });
    assert_eq!(took, None);
    assert_eq!(w.view(299_000), View::Held { why: Why::Lost });
}

/// 知らせが遅れただけ：4 秒ごとにまとめて届く（`lost_sec` の 5 秒より短い）。
#[test]
fn does_not_take_over_when_notices_are_only_late() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..120, |s| {
        ((s % 4 == 0).then(ok_outputs), ReturnSeen::NotReceiving)
    });
    assert_eq!(took, None);
    assert!(matches!(
        w.view(119_000),
        View::Seen {
            sending: true,
            failing_sec: None
        }
    ));
}

/// 合言葉が違う：知らせは届いても捨てる。メインが送っているのを確かめていないので引き継がない。
#[test]
fn does_not_take_over_with_a_wrong_passphrase() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    main.pass = OTHER;
    let took = run(&mut w, &mut main, 0..120, |_| {
        (Some(ok_outputs()), ReturnSeen::NotReceiving)
    });
    assert_eq!(took, None);
    assert_eq!(
        w.view(119_000),
        View::Unseen {
            rejected: Some(Reject::BadMac)
        }
    );
}

/// 戻りの映像が届いているあいだは、メインが失敗と言っていても引き継がない。
#[test]
fn does_not_take_over_while_the_return_still_arrives() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..60, |s| {
        (
            Some(if s < 5 {
                ok_outputs()
            } else {
                failing_outputs()
            }),
            ReturnSeen::Receiving,
        )
    });
    assert_eq!(took, None);
    assert_eq!(
        w.view(59_000),
        View::Held {
            why: Why::MainFailing
        }
    );
}

/// 人がメインを止めた（送出の最中でないと知らせた）あと、メインの PC を閉じた。
#[test]
fn does_not_take_over_after_the_main_was_stopped_by_hand() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let mut took = None;
    for s in 0..60u64 {
        let now = s * 1000;
        if s < 20 {
            let bytes = main.say(s < 10, ok_outputs());
            let _ = w.heard(now, &bytes, PASS);
        }
        if let Some(t) = w.tick(now, ReturnSeen::NotReceiving) {
            took = Some(t);
        }
    }
    assert_eq!(took, None);
}

/// 待機の PC を用意したとき、メインがまだ送っていない（知らせはまだ一度も届かない）。
#[test]
fn does_not_take_over_before_seeing_the_main_send() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..60, |_| {
        (None, ReturnSeen::NotReceiving)
    });
    assert_eq!(took, None);
    assert_eq!(w.view(59_000), View::Unseen { rejected: None });

    // つなぎに行っているだけの配信先は、失敗とは数えない
    let mut w = standby(WithoutReturn::TakeOver);
    let took = run(&mut w, &mut main, 0..60, |_| {
        (
            Some(vec![out("main", OutState::Connecting, false)]),
            ReturnSeen::NotReceiving,
        )
    });
    assert_eq!(took, None);
}

/// 配信先の1つでも送れていれば、メインは失敗していない。
#[test]
fn does_not_take_over_while_one_output_gets_through() {
    let mut w = standby(WithoutReturn::TakeOver);
    let mut main = Main::new();
    let took = run(&mut w, &mut main, 0..60, |_| {
        (
            Some(vec![
                out("main", OutState::Sending, true),
                out("backup", OutState::Failed, false),
            ]),
            ReturnSeen::NotReceiving,
        )
    });
    assert_eq!(took, None);
}

/// 常時送出のバックアップとメインは、引き継ぎを決めない（相手が見えるかだけを出す）。
#[test]
fn only_the_standby_backup_takes_over() {
    for role in [Role::BackupHot, Role::Main] {
        let mut w = Watch::new(role, &settings(WithoutReturn::TakeOver));
        let mut main = Main::new();
        let took = run(&mut w, &mut main, 0..60, |s| {
            ((s < 10).then(ok_outputs), ReturnSeen::NotReceiving)
        });
        assert_eq!(took, None, "{role:?}");
    }
}

// ---- 現場ファイルの pair ---------------------------------------------------------------

#[test]
fn the_pair_section_reads() {
    let p = profile::read_pair(
        r#"{ "peer": "192.168.10.20:47100", "port": 47100, "lost_sec": 5, "failing_sec": 10, "without_return": "stay" }"#,
    )
    .unwrap();
    assert_eq!(p, settings(WithoutReturn::Stay));
    for peer in [
        "10.0.0.2:9000",
        "172.20.1.5:9000",
        "169.254.3.4:9000",
        "127.0.0.1:9000",
        "[fd12::5]:9000",
        "[fe80::1]:9000",
        "[::1]:9000",
    ] {
        let text = format!(
            r#"{{ "peer": "{peer}", "port": 47100, "lost_sec": 5, "failing_sec": 10, "without_return": "take_over" }}"#
        );
        assert!(profile::read_pair(&text).is_ok(), "{peer}");
    }
}

#[test]
fn the_pair_section_refuses_what_is_not_lan_or_not_clear() {
    let kind = |peer: &str, port: &str, wr: &str| {
        let text = format!(
            r#"{{ "peer": "{peer}", "port": {port}, "lost_sec": 5, "failing_sec": 10, "without_return": "{wr}" }}"#
        );
        profile::read_pair(&text)
            .expect_err("読めてしまった")
            .into_iter()
            .map(|p| (p.path, p.kind))
            .collect::<Vec<_>>()
    };
    let at = |path: &str, k: ProblemKind| vec![(path.to_owned(), k)];
    assert_eq!(
        kind("203.0.113.5:9000", "47100", "stay"),
        at("pair.peer", ProblemKind::NotLan)
    );
    assert_eq!(
        kind("[2001:db8::1]:9000", "47100", "stay"),
        at("pair.peer", ProblemKind::NotLan)
    );
    assert_eq!(
        kind("backup-pc.local:9000", "47100", "stay"),
        at("pair.peer", ProblemKind::BadPeer)
    );
    assert_eq!(
        kind("192.168.10.20", "47100", "stay"),
        at("pair.peer", ProblemKind::BadPeer)
    );
    assert_eq!(
        kind("192.168.10.20:0", "47100", "stay"),
        at("pair.peer", ProblemKind::BadPort)
    );
    assert_eq!(
        kind("192.168.10.20:9000", "70000", "stay"),
        at("pair.port", ProblemKind::BadPort)
    );
    assert!(matches!(
        kind("192.168.10.20:9000", "47100", "maybe").as_slice(),
        [(p, ProblemKind::NotOneOf { .. })] if p == "pair.without_return"
    ));
    // 合言葉は書けない
    let problems = profile::read_pair(
        r#"{ "peer": "192.168.10.20:47100", "port": 47100, "lost_sec": 5, "failing_sec": 10, "without_return": "stay", "passphrase": "x" }"#,
    )
    .unwrap_err();
    assert_eq!(problems[0].path, "pair.passphrase");
    assert_eq!(problems[0].kind, ProblemKind::SecretNotAllowed);
}

/// 現場ファイルに `pair` を書ける。待機のバックアップには要る（#18）。
#[test]
fn a_venue_file_carries_pair_and_a_standby_needs_it() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design.ja.md");
    let doc = std::fs::read_to_string(path).unwrap();
    let sample = doc
        .split_once("## 6. 現場ファイル")
        .unwrap()
        .1
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let mut v: serde_json::Value = serde_json::from_str(sample).unwrap();
    v["pair"] = serde_json::json!({ "peer": "192.168.10.20:47100", "port": 47100, "lost_sec": 5, "failing_sec": 10, "without_return": "stay" });
    let p = profile::read(&v.to_string()).unwrap();
    assert_eq!(p.pair, Some(settings(WithoutReturn::Stay)));
    // 書き戻しても同じ
    assert_eq!(profile::read(&profile::write(&p)).unwrap(), p);

    // 相手のない待機のバックアップは読まない
    let mut v: serde_json::Value = serde_json::from_str(sample).unwrap();
    v["role"] = serde_json::json!("backup-standby");
    let problems = profile::read(&v.to_string()).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(
        (problems[0].path.as_str(), &problems[0].kind),
        ("pair", &ProblemKind::Missing)
    );
    // 相手のないメインと常時送出のバックアップは読む（1台で使う）
    for role in ["main", "backup-hot"] {
        v["role"] = serde_json::json!(role);
        assert_eq!(profile::read(&v.to_string()).unwrap().pair, None, "{role}");
    }
}

#[test]
fn passphrases_must_be_long_enough() {
    assert!(pair::passphrase_ok("example-pass-0001"));
    assert!(!pair::passphrase_ok("short"));
    assert!(!pair::passphrase_ok("   eleven-ch   "));
}
