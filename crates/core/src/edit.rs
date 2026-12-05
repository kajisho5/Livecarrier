//! 現場ファイルを画面で作る・直すときの決まり（#11。見本 L9・L10・L6）。
//!
//! - 直した中身が使えるかは [`crate::profile::read`] で確かめる（画面では確かめない）
//! - 現場の名前を変えたら、配信キーを新しい名前の下へ移す。配信先を消したら、その配信キーも消す（[`key_changes`]）
//! - 入力の欄の下に出す確認（機器が見つかるか、その解像度とコマ数を出せるか、圧縮の部品）を決める（[`input_edit`]）

use crate::check::{find_audio, find_video};
use crate::devices::{Devices, Listed};
use crate::ipc::Refusal;
use crate::profile::{Audio, Fps, Input, Monitor, Profile, Role, Rotate, Video};
use crate::screen::{fps_text, Compress, Pick};
use serde::Serialize;
use std::collections::BTreeSet;

/// 新しい現場の中身（L9 の「新しく作る」）。入力はテスト信号、配信先はまだない。
/// 値は設計書 6章の例と同じ（1920×1080、59.94、6,000 kbps、キーフレーム 2 秒、音声 160 kbps・48,000 Hz・2 チャンネル）。
pub fn starter(name: &str) -> Profile {
    Profile {
        name: name.to_owned(),
        role: Role::Main,
        input: Input::Test,
        video: Video {
            width: 1920,
            height: 1080,
            fps: Fps {
                num: 60000,
                den: 1001,
            },
            bitrate_kbps: 6000,
            keyframe_sec: 2,
            rotate: Rotate::None,
        },
        audio: Audio {
            bitrate_kbps: 160,
            sample_rate: 48000,
            channels: 2,
        },
        outputs: Vec::new(),
        monitor: Monitor {
            silence_sec: 10,
            freeze_sec: 10,
            black_sec: 10,
            audio_target_lufs: -24.0,
            alarm_sound: true,
            watch: None,
        },
        pair: None,
    }
}

/// 足す配信先の `id`（`key_ref` にも同じ名前を使う）。`used`（ほかの配信先の `id`・`key_ref`）と重ならない
/// `dest-1`、`dest-2` … のうち最も小さいもの。画面で足したばかりの配信先も `used` に入れる。
pub fn fresh_output_id<'a>(used: impl IntoIterator<Item = &'a str>) -> String {
    let used: BTreeSet<&str> = used.into_iter().collect();
    (1..)
        .map(|n| format!("dest-{n}"))
        .find(|id| !used.contains(id.as_str()))
        .expect("使っている名前は有限なので、いつか空きがある")
}

/// 新しく作った現場を保存するときに、保存の窓に最初に入れておくファイルの名前（設計書 6章の `.livecarrier.json`）。
/// Windows と macOS のファイル名に使えない文字は `_` にする。利用者は保存の窓で名前を変えられる。
pub fn file_name(venue_name: &str) -> String {
    let mut stem: String = venue_name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows は名前の終わりの点と空白を落とす
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    let stem = stem.trim_start().to_string();
    let reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .map(|s| s.to_string())
        .chain((1..=9).flat_map(|n| [format!("COM{n}"), format!("LPT{n}")]))
        .any(|r| r.eq_ignore_ascii_case(&stem));
    if stem.is_empty() {
        "venue.livecarrier.json".to_string()
    } else if reserved {
        // 拡張子が付いていても使えない名前（CON など）
        format!("{stem}_.livecarrier.json")
    } else {
        format!("{stem}.livecarrier.json")
    }
}

/// 現場の中身を置き換えるときに、鍵の保管場所で行うこと。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyChanges {
    /// 古い現場の名前の下から新しい名前の下へ移す `key_ref`（名前を変えたときだけ）。
    pub moves: Vec<String>,
    /// 古い現場の名前の下から消す `key_ref`（消した配信先のもの）。
    pub deletes: Vec<String>,
}

impl KeyChanges {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.deletes.is_empty()
    }
}

/// `old` を `new` に置き換えるときに、配信キーと二重化の合言葉をどうするか。
/// 新しく足した配信先のキーはまだないので、移すのは両方にある `key_ref` だけ。
/// 二重化の合言葉（[`crate::pair::PASSPHRASE_REF`]）は配信キーと同じに扱う。`pair` を消したら合言葉も消す（#18）。
pub fn key_changes(old: &Profile, new: &Profile) -> KeyChanges {
    let refs = |p: &'_ Profile| -> BTreeSet<String> {
        let mut r: BTreeSet<String> = p.outputs.iter().map(|o| o.key_ref.clone()).collect();
        if p.pair.is_some() {
            r.insert(crate::pair::PASSPHRASE_REF.to_owned());
        }
        r
    };
    let (new_refs, old_refs) = (refs(new), refs(old));
    let moves = if old.name == new.name {
        Vec::new()
    } else {
        old_refs.intersection(&new_refs).cloned().collect()
    };
    let deletes = old_refs.difference(&new_refs).cloned().collect();
    KeyChanges { moves, deletes }
}

/// 「Picture」で選べる解像度とコマ数の1つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// 現場ファイルに書く形（`60000/1001`、`30`）。
    pub fps: String,
    /// 画面に出す形（`59.94`、`30`）。
    pub fps_label: String,
}

const SIZES: [(u32, u32); 4] = [(3840, 2160), (2560, 1440), (1920, 1080), (1280, 720)];
const RATES: [Fps; 6] = [
    Fps { num: 60, den: 1 },
    Fps {
        num: 60000,
        den: 1001,
    },
    Fps { num: 50, den: 1 },
    Fps { num: 30, den: 1 },
    Fps {
        num: 30000,
        den: 1001,
    },
    Fps { num: 25, den: 1 },
];

fn picture(width: u32, height: u32, fps: Fps) -> Picture {
    Picture {
        width,
        height,
        fps: fps.to_string(),
        fps_label: fps_text(fps.num, fps.den),
    }
}

/// 選べる解像度とコマ数。よく使う組み合わせに、いまの値がなければ先頭に足す（ファイルの値を黙って変えない）。
pub fn pictures(current: &Video) -> Vec<Picture> {
    let mut list: Vec<Picture> = SIZES
        .iter()
        .flat_map(|&(w, h)| RATES.iter().map(move |&f| picture(w, h, f)))
        .collect();
    let now = picture(current.width, current.height, current.fps);
    if !list.contains(&now) {
        list.insert(0, now);
    }
    list
}

/// 機器の選択肢。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "names", rename_all = "snake_case")]
pub enum Choices {
    /// まだ一覧を取っていない（取っている最中）。
    Checking,
    /// 一覧の名前。いまの値が一覧になくても先頭に入れる（選び直すまで変えない）。
    Known(Vec<String>),
    /// 一覧を取れなかった。いまの値だけを入れる。
    Unknown(Vec<String>),
}

/// 確認の印。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckMark {
    /// 確かめられた。
    Ok,
    /// 確かめた結果、このままでは送れない。
    Look,
    /// 確かめられない（分からない）。
    Unknown,
    /// 異常がある（Livecanary の `alert`、#22。送出の開始は止めない）。
    Alert,
}

/// 入力の欄の下に出す確認の1つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Say {
    /// 映像の機器が見つかり、この解像度とコマ数を出せる。
    VideoOffers {
        name: String,
        width: u32,
        height: u32,
        fps: String,
    },
    /// 映像の機器は見つかったが、この解像度とコマ数は一覧にない。
    VideoDoesNotOffer {
        name: String,
        width: u32,
        height: u32,
        fps: String,
    },
    /// 映像の機器は見つかったが、出せる形が分からない。
    VideoModesUnknown { name: String },
    /// 映像の機器が一覧にない。
    VideoMissing { name: String },
    /// 同じ名前の映像の機器が2つ以上ある。どれを使うか決められない（#57）。
    VideoSameName { name: String, count: usize },
    /// 音声の機器が見つかった。
    AudioFound { name: String },
    /// 音声の機器が一覧にない。
    AudioMissing { name: String },
    /// 同じ名前の音声の機器が2つ以上ある。どれを使うか決められない（#57）。
    AudioSameName { name: String, count: usize },
    /// 機器の名前は出たが、種類を FFmpeg が読めなかった。
    Unclear { name: String },
    /// 機器の一覧を取っている最中。
    DevicesChecking,
    /// 機器の一覧を取れなかった。
    DevicesUnknown,
    /// テスト信号を送る（機器は使わない）。
    TestSignal,
    /// 圧縮の部品。
    Compressor { compress: Compress },
    /// 開始前の点検：映像と音声の機器が、名前がちょうど同じもの1つずつ見つかり、映像はこの解像度とコマ数を出せる。
    CaptureFound { video: String, audio: String },
    /// 開始前の点検：「使う」配信先のキーがすべて入っている。
    KeysSaved,
    /// 開始前の点検：この配信先のキーが入っていない。
    KeyMissing { label: String },
    /// 開始前の点検：この配信先のキーが入っているか分からない。
    KeyUnknown { label: String },
    /// 開始前の点検：「使う」配信先がない。
    NoOutputs,
    /// 開始前の点検：同梱の FFmpeg の指紋が、固定した値と合った。
    FfmpegVerified { version: &'static str },
    /// 開始前の点検：同梱の FFmpeg の指紋をまだ確かめていない。
    FfmpegChecking,
    /// 開始前の点検：同梱の FFmpeg を使えない。
    FfmpegProblem { refusal: Refusal },
    /// 開始前の点検：Livecanary は何も見つけなかった（#22）。
    CanaryClear,
    /// 開始前の点検：Livecanary の見てほしい点・異常。`count` は `look`・`alert` の件数、`first` は1つめの文。
    /// `level` が上がっていても、規則でない理由（機器が抜けたなど）なら件数は 0 で `first` はない。
    CanaryFindings {
        count: usize,
        first: Option<crate::canary::Text>,
    },
    /// 開始前の点検：Livecanary の結果が分からない。
    CanaryUnknown { why: crate::canary::Why },
    /// 開始前の試し圧縮をしている最中（#36）。`quality` は「1080p 59.94」の形。
    TrialRunning { quality: String },
    /// 開始前の試し圧縮：実時間で圧縮できた。`hundredths` は実時間の何倍か（百分の一の単位）。
    TrialKept { quality: String, hundredths: u32 },
    /// 開始前の試し圧縮：実時間に間に合わなかった。
    TrialTooSlow { quality: String, hundredths: u32 },
    /// 開始前の試し圧縮：確かめられなかった。
    TrialUnknown {
        quality: String,
        why: crate::trial::Why,
    },
    /// 予備の方式（#44）の試し圧縮をしている最中。`label` は部品の名前。
    FallbackTrialRunning {
        label: &'static str,
        quality: String,
    },
    /// 予備の方式が実時間に間に合わない。圧縮が失敗し続けても切り替えない。
    FallbackTooSlow {
        label: &'static str,
        quality: String,
        hundredths: u32,
    },
    /// 予備の方式が間に合うか確かめられなかった。圧縮が失敗し続けても切り替えない。
    FallbackUnknown {
        label: &'static str,
        quality: String,
        why: crate::trial::Why,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub mark: CheckMark,
    pub say: Say,
}

/// 入力の欄（L10）に出すもの。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputEdit {
    pub video_choices: Choices,
    pub audio_choices: Choices,
    pub pictures: Vec<Picture>,
    pub checks: Vec<Check>,
}

/// 入力の欄に出すもの。`devices` はまだ一覧を取っていなければ `None`。
pub fn input_edit(profile: &Profile, devices: Option<&Devices>, pick: Pick) -> InputEdit {
    let video_names = devices.map(|d| match &d.video {
        Listed::Known(v) => Some(
            v.iter()
                .filter(|v| !v.screen)
                .map(|v| v.name.clone())
                .collect::<Vec<_>>(),
        ),
        Listed::Unknown(_) => None,
    });
    let audio_names = devices.map(|d| match &d.audio {
        Listed::Known(a) => {
            let mut names: Vec<String> = a.iter().map(|a| a.name.clone()).collect();
            // Windows で「映像と音声」と出た機器は、音声の一覧には出ない
            if let Listed::Known(v) = &d.video {
                names.extend(v.iter().filter(|v| v.also_audio).map(|v| v.name.clone()));
            }
            Some(names)
        }
        Listed::Unknown(_) => None,
    });
    let (video_now, audio_now) = match &profile.input {
        Input::Device { video, audio } => (Some(video.as_str()), Some(audio.as_str())),
        Input::Test => (None, None),
    };
    let mut checks = Vec::new();
    match (&profile.input, devices) {
        (Input::Test, _) => checks.push(Check {
            mark: CheckMark::Ok,
            say: Say::TestSignal,
        }),
        (Input::Device { .. }, None) => checks.push(Check {
            mark: CheckMark::Unknown,
            say: Say::DevicesChecking,
        }),
        (Input::Device { video, audio }, Some(d)) => {
            checks.push(find_video(video, &profile.video, d).map_or_else(|c| c, |(_, c)| c));
            checks.push(find_audio(audio, d).map_or_else(|c| c, |(_, c)| c));
        }
    }
    let compress = Compress::from(pick);
    checks.push(Check {
        mark: match compress {
            Compress::Chosen { .. } => CheckMark::Ok,
            Compress::NoneWorks => CheckMark::Look,
            Compress::Checking | Compress::Unknown => CheckMark::Unknown,
        },
        say: Say::Compressor { compress },
    });
    InputEdit {
        video_choices: choices(video_names, video_now),
        audio_choices: choices(audio_names, audio_now),
        pictures: pictures(&profile.video),
        checks,
    }
}

fn choices(listed: Option<Option<Vec<String>>>, now: Option<&str>) -> Choices {
    let with_now = |mut names: Vec<String>| {
        if let Some(now) = now {
            if !names.iter().any(|n| n == now) {
                names.insert(0, now.to_owned());
            }
        }
        names
    };
    match listed {
        None => Choices::Checking,
        Some(Some(names)) => {
            let mut seen = BTreeSet::new();
            let names = names
                .into_iter()
                .filter(|n| seen.insert(n.clone()))
                .collect();
            Choices::Known(with_now(names))
        }
        Some(None) => Choices::Unknown(with_now(Vec::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{AudioDevice, DeviceId, Format, Mode, VideoDevice, Why};
    use crate::profile::{self, Output, Protocol, Slot};
    use crate::screen::Pick;

    fn output(id: &str) -> Output {
        Output {
            id: id.into(),
            slot: Slot::Extra,
            label: "Example Live".into(),
            protocol: Protocol::Srt,
            url: "srt://ingest.example.invalid:9000".into(),
            key_ref: id.into(),
            enabled: true,
            return_url: None,
        }
    }

    #[test]
    fn a_new_venue_can_be_written_and_read_back() {
        let p = starter("サンプル会場A");
        assert_eq!(profile::read(&profile::write(&p)), Ok(p));
    }

    #[test]
    fn a_new_destination_gets_a_name_no_other_uses() {
        assert_eq!(fresh_output_id([]), "dest-1");
        assert_eq!(fresh_output_id(["dest-1", "main", "dest-2"]), "dest-3");
        assert_eq!(fresh_output_id(["dest-2"]), "dest-1");
    }

    #[test]
    fn renaming_moves_kept_keys_and_removing_deletes_them() {
        let mut old = starter("サンプル会場A");
        old.outputs = vec![output("main"), output("backup")];
        let mut new = old.clone();
        assert!(key_changes(&old, &new).is_empty());

        new.name = "サンプル会場A 夜の部".into();
        new.outputs.remove(1);
        new.outputs.push(output("dest-1"));
        assert_eq!(
            key_changes(&old, &new),
            KeyChanges {
                moves: vec!["main".into()],
                deletes: vec!["backup".into()],
            }
        );
    }

    #[test]
    fn the_pair_passphrase_moves_and_goes_with_the_pair() {
        use crate::profile::{Pair, WithoutReturn};
        let pair = Pair {
            peer: "192.0.2.20:47100".into(),
            port: 47100,
            lost_sec: 3,
            failing_sec: 5,
            without_return: WithoutReturn::Stay,
        };
        let mut old = starter("サンプル会場A");
        old.outputs = vec![output("main")];
        old.pair = Some(pair);
        let mut new = old.clone();
        new.name = "サンプル会場A 夜の部".into();
        assert_eq!(
            key_changes(&old, &new),
            KeyChanges {
                moves: vec!["@pair".into(), "main".into()],
                deletes: vec![],
            }
        );
        // 二重化をやめたら合言葉を消す
        let mut off = old.clone();
        off.pair = None;
        assert_eq!(
            key_changes(&old, &off),
            KeyChanges {
                moves: vec![],
                deletes: vec!["@pair".into()],
            }
        );
        // 二重化を始めたときは、まだ合言葉がないので何もしない
        assert!(key_changes(&off, &old).is_empty());
    }

    #[test]
    fn the_current_picture_stays_in_the_list() {
        let mut v = starter("サンプル会場A").video;
        let list = pictures(&v);
        assert_eq!(list.len(), 24);
        assert!(list
            .iter()
            .any(|p| p.width == 1920 && p.fps_label == "59.94"));
        v.width = 1440;
        let list = pictures(&v);
        assert_eq!(list.len(), 25);
        assert_eq!((list[0].width, list[0].fps.as_str()), (1440, "60000/1001"));
    }

    fn mode(w: u32, h: u32, min_fps: f64, max_fps: f64) -> Mode {
        Mode {
            format: Format::NotShown,
            pin: None,
            min_width: w,
            min_height: h,
            max_width: w,
            max_height: h,
            min_fps,
            max_fps,
        }
    }

    fn devices(modes: Listed<Vec<Mode>>, id: DeviceId) -> Devices {
        Devices {
            video: Listed::Known(vec![VideoDevice {
                name: "Delta Capture 4K".into(),
                id,
                also_audio: false,
                screen: false,
                modes,
            }]),
            audio: Listed::Known(vec![AudioDevice {
                name: "Nimbus Audio 8".into(),
                id: DeviceId::Avfoundation { index: 0 },
            }]),
            unclear: vec![],
        }
    }

    fn device_venue() -> Profile {
        let mut p = starter("サンプル会場A");
        p.input = Input::Device {
            video: "Delta Capture 4K".into(),
            audio: "Nimbus Audio 8".into(),
        };
        p
    }

    const MAC: DeviceId = DeviceId::Avfoundation { index: 0 };

    #[test]
    fn the_checks_say_what_was_found() {
        let p = device_venue();
        let d = devices(Listed::Known(vec![mode(1920, 1080, 59.94, 59.940_06)]), MAC);
        let e = input_edit(
            &p,
            Some(&d),
            Pick::Chosen(crate::args::VideoEncoder::VideoToolbox),
        );
        let marks: Vec<CheckMark> = e.checks.iter().map(|c| c.mark).collect();
        assert_eq!(marks, [CheckMark::Ok, CheckMark::Ok, CheckMark::Ok]);
        assert_eq!(
            e.checks[0].say,
            Say::VideoOffers {
                name: "Delta Capture 4K".into(),
                width: 1920,
                height: 1080,
                fps: "59.94".into()
            }
        );
        assert_eq!(
            e.video_choices,
            Choices::Known(vec!["Delta Capture 4K".into()])
        );
    }

    #[test]
    fn a_picture_the_device_does_not_list_is_marked() {
        let p = device_venue();
        // macOS は max_fps とだけ比べる：30 しか出せない機器に 59.94 は頼めない
        let d = devices(Listed::Known(vec![mode(1920, 1080, 1.0, 30.0)]), MAC);
        let e = input_edit(&p, Some(&d), Pick::Checking);
        assert_eq!(e.checks[0].mark, CheckMark::Look);
        assert_eq!(e.checks[2].mark, CheckMark::Unknown);
        // Windows は範囲で比べる
        let win = DeviceId::Dshow {
            alternative_name: "@device_pnp_example".into(),
        };
        let d = devices(Listed::Known(vec![mode(1920, 1080, 1.0, 60.0)]), win);
        let e = input_edit(&p, Some(&d), Pick::Checking);
        assert_eq!(e.checks[0].mark, CheckMark::Ok);
    }

    #[test]
    fn missing_and_unknown_devices_are_not_called_found() {
        let mut p = device_venue();
        p.input = Input::Device {
            video: "Other Capture".into(),
            audio: "Other Audio".into(),
        };
        let d = devices(Listed::Unknown(Why::NoModes), MAC);
        let e = input_edit(&p, Some(&d), Pick::NoneWorks);
        assert_eq!(
            e.checks.iter().map(|c| c.mark).collect::<Vec<_>>(),
            [CheckMark::Look, CheckMark::Look, CheckMark::Look]
        );
        // いまの値は選択肢の先頭に残す
        assert_eq!(
            e.video_choices,
            Choices::Known(vec!["Other Capture".into(), "Delta Capture 4K".into()])
        );
        // 一覧そのものが取れなければ「分からない」
        let none = Devices::unknown(Why::SenderUnknown);
        let e = input_edit(&p, Some(&none), Pick::Checking);
        assert_eq!(e.checks[0].say, Say::DevicesUnknown);
        assert_eq!(e.checks[0].mark, CheckMark::Unknown);
        assert_eq!(
            e.video_choices,
            Choices::Unknown(vec!["Other Capture".into()])
        );
        // まだ取っていなければ「確かめている」
        let e = input_edit(&p, None, Pick::Checking);
        assert_eq!(e.checks[0].say, Say::DevicesChecking);
        assert_eq!(e.audio_choices, Choices::Checking);
    }

    #[test]
    fn modes_not_known_are_not_called_offered() {
        let p = device_venue();
        let d = devices(Listed::Unknown(Why::NoModes), MAC);
        let e = input_edit(&p, Some(&d), Pick::Checking);
        assert_eq!(e.checks[0].mark, CheckMark::Unknown);
    }

    #[test]
    fn file_names_are_usable_on_both_systems() {
        assert_eq!(
            file_name("サンプル会場A 定例配信"),
            "サンプル会場A 定例配信.livecarrier.json"
        );
        assert_eq!(
            file_name("Example Live: 1/2"),
            "Example Live_ 1_2.livecarrier.json"
        );
        assert_eq!(file_name(" a?b*\\c\t. "), "a_b__c_.livecarrier.json");
        assert_eq!(file_name(""), "venue.livecarrier.json");
        assert_eq!(file_name("..."), "venue.livecarrier.json");
        assert_eq!(file_name("con"), "con_.livecarrier.json");
        assert_eq!(file_name("COM3"), "COM3_.livecarrier.json");
        assert_eq!(file_name("COM10"), "COM10.livecarrier.json");
    }
}
