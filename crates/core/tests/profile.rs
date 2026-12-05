//! 現場ファイルの読み書き（イシュー #5 の「できた判定」）。
//!
//! - 設計書 6章の見本を、設計書から取り出してそのまま読む
//! - 壊した見本が、それぞれ正しい理由（どの項目が、なぜ）で拒否される
//! - 読んで書いた結果が、元と同じ意味になる

use livecarrier_core::profile::{
    self, Expected, Fps, Input, Problem, ProblemKind, Protocol, Role, Slot,
};
use serde_json::{json, Value};
use std::path::Path;

/// 設計書 6章の最初の ```json の囲みを、手を加えずに取り出す。
fn design_sample() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design.ja.md");
    let doc = std::fs::read_to_string(&path).expect("設計書を読めない");
    let chapter = doc
        .split_once("## 6. 現場ファイル")
        .expect("設計書に 6章がない")
        .1;
    let block = chapter
        .split_once("```json\n")
        .expect("6章に JSON の見本がない")
        .1;
    block
        .split_once("```")
        .expect("見本の囲みが閉じていない")
        .0
        .to_owned()
}

fn sample_value() -> Value {
    serde_json::from_str(&design_sample()).unwrap()
}

fn problem(path: &str, kind: ProblemKind) -> Problem {
    Problem {
        path: path.to_owned(),
        kind,
    }
}

/// 見本を `edit` で壊して読み、出た理由の一覧を返す。
fn problems_after(edit: impl FnOnce(&mut Value)) -> Vec<Problem> {
    let mut v = sample_value();
    edit(&mut v);
    profile::read(&v.to_string()).expect_err("壊した見本が読めてしまった")
}

#[test]
fn design_sample_reads_as_is() {
    let p = profile::read(&design_sample()).expect("設計書の見本が読めない");
    assert_eq!(p.name, "サンプル会場A 定例配信");
    assert_eq!(p.role, Role::Main);
    assert_eq!(
        p.input,
        Input::Device {
            video: "Delta Capture 4K".into(),
            audio: "Nimbus Audio 8".into()
        }
    );
    assert_eq!(
        p.video.fps,
        Fps {
            num: 60000,
            den: 1001
        }
    );
    assert_eq!((p.video.width, p.video.height), (1920, 1080));
    assert_eq!(p.video.bitrate_kbps, 6000);
    assert_eq!(p.video.keyframe_sec, 2);
    assert_eq!(
        (p.audio.bitrate_kbps, p.audio.sample_rate, p.audio.channels),
        (160, 48000, 2)
    );
    assert_eq!(p.outputs.len(), 2);
    let main = &p.outputs[0];
    assert_eq!(main.id, "main");
    assert_eq!(main.slot, Slot::Main);
    assert_eq!(main.protocol, Protocol::Srt);
    assert_eq!(main.key_ref, "main");
    assert!(main.enabled);
    assert_eq!(
        main.return_url.as_deref(),
        Some("https://cdn.example.invalid/live/a.m3u8")
    );
    let backup = &p.outputs[1];
    assert_eq!(backup.slot, Slot::Backup);
    assert_eq!(backup.protocol, Protocol::Rtmps);
    assert_eq!(backup.return_url, None);
    assert_eq!(p.monitor.audio_target_lufs, -24.0);
    assert!(p.monitor.alarm_sound);
}

#[test]
fn write_then_read_gives_the_same_meaning() {
    let original = profile::read(&design_sample()).unwrap();
    let written = profile::write(&original);
    // 型として同じ
    assert_eq!(profile::read(&written).unwrap(), original);
    // JSON として同じ（項目の並びは問わない。数は -24 のまま、fps は分数のまま）
    let written_value: Value = serde_json::from_str(&written).unwrap();
    assert_eq!(written_value, sample_value());
    // 書いたものをもう一度書いても変わらない
    assert_eq!(profile::write(&profile::read(&written).unwrap()), written);
}

#[test]
fn written_file_starts_with_the_format() {
    let written = profile::write(&profile::read(&design_sample()).unwrap());
    assert!(written.starts_with("{\n  \"format\": 1,\n"), "{written}");
    assert!(written.ends_with("}\n"));
}

#[test]
fn test_signal_input_reads_and_writes() {
    let mut v = sample_value();
    v["input"] = json!({ "kind": "test" });
    let p = profile::read(&v.to_string()).unwrap();
    assert_eq!(p.input, Input::Test);
    let back: Value = serde_json::from_str(&profile::write(&p)).unwrap();
    assert_eq!(back, v);
}

#[test]
fn no_outputs_is_still_a_file() {
    // 配信先がまだ1つもない現場も、推測なしで読める
    let p = profile::read(
        &{
            let mut v = sample_value();
            v["outputs"] = json!([]);
            v
        }
        .to_string(),
    )
    .unwrap();
    assert!(p.outputs.is_empty());
}

// ---------------------------------------------------------------------------
// 壊した見本。どれも「その理由だけ」で拒否されることを確かめる。

#[test]
fn unknown_format_is_not_read_at_all() {
    // ほかの項目が壊れていても、format が違えばそれだけを返す
    assert_eq!(
        problems_after(|v| {
            v["format"] = json!(2);
            v["role"] = json!("sub");
        }),
        vec![problem("format", ProblemKind::UnknownFormat)]
    );
    assert_eq!(
        problems_after(|v| {
            v.as_object_mut().unwrap().remove("format");
        }),
        vec![problem("format", ProblemKind::Missing)]
    );
    assert_eq!(
        problems_after(|v| v["format"] = json!("1")),
        vec![problem(
            "format",
            ProblemKind::WrongType {
                expected: Expected::Integer
            }
        )]
    );
}

#[test]
fn duplicate_output_id() {
    assert_eq!(
        problems_after(|v| v["outputs"][1]["id"] = json!("main")),
        vec![problem("outputs[1].id", ProblemKind::DuplicateId)]
    );
}

#[test]
fn url_disagrees_with_protocol() {
    assert_eq!(
        problems_after(|v| v["outputs"][0]["protocol"] = json!("rtmp")),
        vec![problem(
            "outputs[0].url",
            ProblemKind::SchemeMismatch { expected: "rtmp" }
        )]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][1]["url"] = json!("srt://backup.example.invalid:9000")),
        vec![problem(
            "outputs[1].url",
            ProblemKind::SchemeMismatch { expected: "rtmps" }
        )]
    );
}

#[test]
fn url_shape() {
    assert_eq!(
        problems_after(|v| v["outputs"][0]["url"] = json!("ingest.example.invalid:9000")),
        vec![problem("outputs[0].url", ProblemKind::BadUrl)]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][0]["url"] = json!("srt://ingest.example.invalid")),
        vec![problem("outputs[0].url", ProblemKind::PortRequired)]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][0]["url"] = json!("srt://ingest.example.invalid:99999")),
        vec![problem("outputs[0].url", ProblemKind::BadPort)]
    );
}

#[test]
fn fps_must_be_a_fraction() {
    for bad in [json!("59.94"), json!("60000/0"), json!("")] {
        assert_eq!(
            problems_after(|v| v["video"]["fps"] = bad.clone()),
            vec![problem("video.fps", ProblemKind::BadFps)],
            "{bad}"
        );
    }
    assert_eq!(
        problems_after(|v| v["video"]["fps"] = json!(30)),
        vec![problem(
            "video.fps",
            ProblemKind::WrongType {
                expected: Expected::String
            }
        )]
    );
}

#[test]
fn role_must_be_one_of_three() {
    assert_eq!(
        problems_after(|v| v["role"] = json!("backup")),
        vec![problem(
            "role",
            ProblemKind::NotOneOf {
                allowed: &["main", "backup-hot", "backup-standby"]
            }
        )]
    );
}

#[test]
fn backup_roles_read() {
    for (name, role) in [
        ("backup-hot", Role::BackupHot),
        ("backup-standby", Role::BackupStandby),
    ] {
        let mut v = sample_value();
        v["role"] = json!(name);
        // 待機のバックアップには相手が要る（#18）
        v["pair"] = json!({ "peer": "192.168.10.20:47100", "port": 47100, "lost_sec": 5, "failing_sec": 10, "without_return": "stay" });
        assert_eq!(profile::read(&v.to_string()).unwrap().role, role);
    }
}

#[test]
fn pair_is_checked_like_any_section() {
    // 中身の決まりは tests/pair.rs。ここでは、足りない項目を既定値で埋めないことだけ見る
    let problems = problems_after(|v| v["pair"] = json!({ "peer": "192.168.10.20:47100" }));
    let paths: Vec<&str> = problems.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "pair.port",
            "pair.lost_sec",
            "pair.failing_sec",
            "pair.without_return"
        ]
    );
    assert!(problems.iter().all(|p| p.kind == ProblemKind::Missing));
}

#[test]
fn slot_and_protocol_must_be_known() {
    assert_eq!(
        problems_after(|v| v["outputs"][0]["slot"] = json!("sub")),
        vec![problem(
            "outputs[0].slot",
            ProblemKind::NotOneOf {
                allowed: &["main", "backup", "extra"]
            }
        )]
    );
    // 方式が読めないときは、URL の頭との食い違いは言わない（どちらが違うか決められない）
    assert_eq!(
        problems_after(|v| v["outputs"][0]["protocol"] = json!("rist")),
        vec![problem(
            "outputs[0].protocol",
            ProblemKind::NotOneOf {
                allowed: &["srt", "rtmps", "rtmp"]
            }
        )]
    );
}

#[test]
fn missing_fields_are_not_filled_in() {
    assert_eq!(
        problems_after(|v| {
            v["video"].as_object_mut().unwrap().remove("width");
        }),
        vec![problem("video.width", ProblemKind::Missing)]
    );
    assert_eq!(
        problems_after(|v| {
            v["outputs"][1]
                .as_object_mut()
                .unwrap()
                .remove("return_url");
        }),
        vec![problem("outputs[1].return_url", ProblemKind::Missing)]
    );
    assert_eq!(
        problems_after(|v| {
            v.as_object_mut().unwrap().remove("monitor");
        }),
        vec![problem("monitor", ProblemKind::Missing)]
    );
    assert_eq!(
        problems_after(|v| {
            v["input"].as_object_mut().unwrap().remove("audio");
        }),
        vec![problem("input.audio", ProblemKind::Missing)]
    );
}

#[test]
fn unknown_fields_are_refused() {
    assert_eq!(
        problems_after(|v| v["video"]["codec"] = json!("h264")),
        vec![problem("video.codec", ProblemKind::Unknown)]
    );
    // テスト信号には機器の名前を書かない。
    // 理由はファイルに書かれた順に並ぶ（serde_json::Value から作った見本は項目が名前順）
    assert_eq!(
        problems_after(|v| v["input"]["kind"] = json!("test")),
        vec![
            problem("input.audio", ProblemKind::Unknown),
            problem("input.video", ProblemKind::Unknown),
        ]
    );
    assert_eq!(
        problems_after(|v| v["input"]["kind"] = json!("ndi")),
        vec![
            problem("input.audio", ProblemKind::Unknown),
            problem("input.video", ProblemKind::Unknown),
            problem(
                "input.kind",
                ProblemKind::NotOneOf {
                    allowed: &["device", "test"]
                }
            ),
        ]
    );
}

#[test]
fn no_place_for_a_stream_key() {
    for (edit, path) in [
        (
            Box::new(|v: &mut Value| v["outputs"][0]["key"] = json!("abcd-1234"))
                as Box<dyn Fn(&mut Value)>,
            "outputs[0].key",
        ),
        (
            Box::new(|v: &mut Value| v["outputs"][1]["stream_key"] = json!("abcd-1234")),
            "outputs[1].stream_key",
        ),
        (
            Box::new(|v: &mut Value| v["passphrase"] = json!("abcd-1234")),
            "passphrase",
        ),
    ] {
        assert_eq!(
            problems_after(edit),
            vec![problem(path, ProblemKind::SecretNotAllowed)]
        );
    }
    assert_eq!(
        problems_after(|v| v["outputs"][0]["url"] =
            json!("srt://ingest.example.invalid:9000?streamid=abcd-1234")),
        vec![problem("outputs[0].url", ProblemKind::SecretInUrl)]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][1]["url"] =
            json!("rtmps://live:abcd-1234@backup.example.invalid/live")),
        vec![problem("outputs[1].url", ProblemKind::SecretInUrl)]
    );
}

#[test]
fn reasons_never_carry_the_values() {
    // 理由の一覧に、ファイルに書かれた値（キーが紛れているかもしれない）を入れない
    let secret = "abcd-1234-very-secret";
    let problems = problems_after(|v| {
        v["outputs"][0]["url"] = json!(format!(
            "srt://ingest.example.invalid:9000?streamid={secret}"
        ));
        v["outputs"][1]["url"] =
            json!(format!("rtmps://live:{secret}@backup.example.invalid/live"));
        v["outputs"][1]["key"] = json!(secret);
        v["name"] = json!(7);
    });
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert!(!format!("{problems:?}").contains(secret));
}

#[test]
fn numbers_must_be_positive_integers() {
    let cases = [
        (json!(0), ProblemKind::NotPositive),
        (json!(-1), ProblemKind::NotPositive),
        (
            json!(1.5),
            ProblemKind::WrongType {
                expected: Expected::Integer,
            },
        ),
        (
            json!(6000.0),
            ProblemKind::WrongType {
                expected: Expected::Integer,
            },
        ),
        (json!(1u64 << 40), ProblemKind::TooLarge),
        (
            json!("6000"),
            ProblemKind::WrongType {
                expected: Expected::Integer,
            },
        ),
    ];
    for (value, kind) in cases {
        assert_eq!(
            problems_after(|v| v["video"]["bitrate_kbps"] = value.clone()),
            vec![problem("video.bitrate_kbps", kind)],
            "{value}"
        );
    }
}

#[test]
fn wrong_kinds_of_values() {
    assert_eq!(
        problems_after(|v| v["name"] = json!("  ")),
        vec![problem("name", ProblemKind::Empty)]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][0]["enabled"] = json!("yes")),
        vec![problem(
            "outputs[0].enabled",
            ProblemKind::WrongType {
                expected: Expected::Bool
            }
        )]
    );
    assert_eq!(
        problems_after(|v| v["outputs"][0]["return_url"] = json!(3)),
        vec![problem(
            "outputs[0].return_url",
            ProblemKind::WrongType {
                expected: Expected::StringOrNull
            }
        )]
    );
    assert_eq!(
        problems_after(
            |v| v["outputs"][0]["return_url"] = json!("ftp://cdn.example.invalid/a.m3u8")
        ),
        vec![problem(
            "outputs[0].return_url",
            ProblemKind::ReturnSchemeNotAllowed
        )]
    );
    assert_eq!(
        problems_after(|v| v["outputs"] = json!({})),
        vec![problem(
            "outputs",
            ProblemKind::WrongType {
                expected: Expected::Array
            }
        )]
    );
    assert_eq!(
        problems_after(|v| v["monitor"]["audio_target_lufs"] = json!("-24")),
        vec![problem(
            "monitor.audio_target_lufs",
            ProblemKind::WrongType {
                expected: Expected::Number
            }
        )]
    );
}

#[test]
fn the_same_field_twice() {
    // JSON の読み取りの部品は後ろの値を黙って残すので、どちらが正しいか決められないものとして拒否する
    let text = design_sample().replacen(
        "\"name\": \"サンプル会場A 定例配信\",",
        "\"name\": \"サンプル会場A 定例配信\", \"name\": \"別の名前\",",
        1,
    );
    assert_eq!(
        profile::read(&text).unwrap_err(),
        vec![problem("name", ProblemKind::Duplicate)]
    );
    let text = design_sample().replacen("\"format\": 1,", "\"format\": 1, \"format\": 1,", 1);
    assert_eq!(
        profile::read(&text).unwrap_err(),
        vec![problem("format", ProblemKind::Duplicate)]
    );
}

#[test]
fn not_a_profile_at_all() {
    assert_eq!(
        profile::read("{ \"format\": 1,"),
        Err(vec![problem(
            "",
            ProblemKind::NotJson {
                line: 1,
                column: 14
            }
        )])
    );
    assert_eq!(
        profile::read("[1]"),
        Err(vec![problem(
            "",
            ProblemKind::WrongType {
                expected: Expected::Object
            }
        )])
    );
}

#[test]
fn every_problem_is_listed_not_just_the_first() {
    let problems = problems_after(|v| {
        v["role"] = json!("sub");
        v["video"]["fps"] = json!("59.94");
        v["outputs"][1]["id"] = json!("main");
        v["outputs"][1]["protocol"] = json!("srt");
        v["monitor"]["black_sec"] = json!(0);
    });
    assert_eq!(
        problems,
        vec![
            problem(
                "role",
                ProblemKind::NotOneOf {
                    allowed: &["main", "backup-hot", "backup-standby"]
                }
            ),
            problem("video.fps", ProblemKind::BadFps),
            problem("outputs[1].id", ProblemKind::DuplicateId),
            problem(
                "outputs[1].url",
                ProblemKind::SchemeMismatch { expected: "srt" }
            ),
            problem("outputs[1].url", ProblemKind::PortRequired),
            problem("monitor.black_sec", ProblemKind::NotPositive),
        ]
    );
}

/// 戻りを見る配信先（#16）。書かなくてよく、書くなら書いてある配信先の id。
#[test]
fn the_output_to_watch() {
    // 書いていない見本は今までどおり読め、書き戻しても増えない
    let p = profile::read(&design_sample()).unwrap();
    assert_eq!(p.monitor.watch, None);
    let written: Value = serde_json::from_str(&profile::write(&p)).unwrap();
    assert!(written["monitor"].get("watch").is_none());

    // 書いてある配信先なら読め、書き戻しても同じ
    let mut v = sample_value();
    v["monitor"]["watch"] = json!("backup");
    let p = profile::read(&v.to_string()).unwrap();
    assert_eq!(p.monitor.watch.as_deref(), Some("backup"));
    assert_eq!(profile::read(&profile::write(&p)).unwrap(), p);

    // null は書いていないのと同じ
    let mut v = sample_value();
    v["monitor"]["watch"] = Value::Null;
    assert_eq!(profile::read(&v.to_string()).unwrap().monitor.watch, None);

    assert_eq!(
        problems_after(|v| v["monitor"]["watch"] = json!("nowhere")),
        vec![problem("monitor.watch", ProblemKind::NoSuchOutput)]
    );
    assert_eq!(
        problems_after(|v| v["monitor"]["watch"] = json!(" ")),
        vec![problem("monitor.watch", ProblemKind::Empty)]
    );
    assert_eq!(
        problems_after(|v| v["monitor"]["watch"] = json!(1)),
        vec![problem(
            "monitor.watch",
            ProblemKind::WrongType {
                expected: Expected::StringOrNull
            }
        )]
    );
}

#[test]
fn the_pair_passphrase_name_cannot_be_a_key_ref() {
    // #18：合言葉は鍵の保管場所に `@pair` の名前で置くので、配信先のキーと取り違えない
    assert_eq!(
        problems_after(|v| v["outputs"][0]["key_ref"] = json!("@pair")),
        vec![problem("outputs[0].key_ref", ProblemKind::ReservedKeyRef)]
    );
}
