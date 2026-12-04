//! 開始前の点検（#12、設計書 7.5）と、現場ファイルの機器の名前を FFmpeg に渡す識別に直すこと（#57）。
//!
//! - 点検は4つ：取り込み（機器）、配信キー、圧縮の部品、同梱の FFmpeg の指紋。見本 L3 の左下に、この順に出す。
//!   1つでも「確かめられた」でなければ始めない（「分からない」も通さない）。だめな項目は、何がだめかを言う
//! - 機器は、名前がちょうど同じものが1つだけのときに、その識別（Windows は Alternative name、macOS は一覧の番号）を
//!   FFmpeg に渡す。FFmpeg に名前を渡すと、macOS では名前の頭だけで比べ、頭が数字なら番号として読み、
//!   Windows では同じ名前の先に出たほうを開くため（#57。FFmpeg 8.1.4 の `libavdevice/avfoundation.m`・`dshow.c`）。
//!   0個、2つ以上、または種類を読めない同じ名前の機器があるときは始めない。近い名前を選び直さない
//! - Windows の FFmpeg は、音声をまず音声の機器から探し、なければ映像の機器（音声も出すもの）から探す
//!   （`dshow.c` の `dshow_read_header`）。ここでも同じ順で探す

use crate::devices::{DeviceId, Devices, Listed, Mode};
use crate::edit::{Check, CheckMark, Say};
use crate::ipc::Refusal;
use crate::pinned::FFMPEG_VERSION;
use crate::plan::enabled_outputs;
use crate::profile::{Input, Profile, Video};
use crate::screen::{fps_text, Compress, Key, Pick};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// FFmpeg に渡す機器の識別。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picked {
    pub video: DeviceId,
    pub audio: DeviceId,
}

/// 同梱の FFmpeg の指紋を確かめた結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Fingerprint {
    /// まだ確かめていない（確かめている最中）。
    #[default]
    Checking,
    /// 固定した値と合った。
    Matched,
    /// 使えない（ない、合わない、この組み立てに合う固定の値がない）。
    Refused(Refusal),
}

/// 開始前の点検の結果。
#[derive(Debug, Clone, PartialEq)]
pub struct PreStart {
    /// 取り込み、配信キー、圧縮の部品、FFmpeg の順。
    pub checks: Vec<Check>,
    /// 機器を使うとき、FFmpeg に渡す識別。テスト信号のとき、または機器を決められないときは `None`。
    pub picked: Option<Picked>,
}

impl PreStart {
    /// すべて「確かめられた」か。
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.mark == CheckMark::Ok)
    }

    /// 配信キーのほか（取り込み、圧縮の部品、FFmpeg）が「確かめられた」か。
    pub fn passed_but_keys(&self) -> bool {
        self.checks
            .iter()
            .filter(|c| !is_keys(&c.say))
            .all(|c| c.mark == CheckMark::Ok)
    }

    /// 配信先を1つだけ始めてよいか。配信キーのほかが通り、その配信先が「使う」で、キーが入っていると分かっている。
    pub fn passes_for(&self, p: &Profile, keys: &HashMap<String, Key>, output_id: &str) -> bool {
        self.passed_but_keys()
            && enabled_outputs(p)
                .iter()
                .any(|o| o.id == output_id && keys.get(&o.key_ref) == Some(&Key::Saved))
    }
}

fn is_keys(say: &Say) -> bool {
    matches!(
        say,
        Say::KeysSaved | Say::KeyMissing { .. } | Say::KeyUnknown { .. } | Say::NoOutputs
    )
}

/// 開始前の点検をする。`devices` はまだ一覧を取っていなければ `None`、`keys` は `key_ref` ごとのキーの有無。
pub fn pre_start(
    profile: &Profile,
    devices: Option<&Devices>,
    keys: &HashMap<String, Key>,
    pick: Pick,
    ffmpeg: &Fingerprint,
) -> PreStart {
    let (capture, picked) = capture(profile, devices);
    PreStart {
        checks: vec![
            capture,
            keys_check(profile, keys),
            encoder_check(pick),
            ffmpeg_check(ffmpeg),
        ],
        picked,
    }
}

fn ok(say: Say) -> Check {
    Check {
        mark: CheckMark::Ok,
        say,
    }
}

fn look(say: Say) -> Check {
    Check {
        mark: CheckMark::Look,
        say,
    }
}

fn unknown(say: Say) -> Check {
    Check {
        mark: CheckMark::Unknown,
        say,
    }
}

fn capture(p: &Profile, devices: Option<&Devices>) -> (Check, Option<Picked>) {
    let Input::Device { video, audio } = &p.input else {
        return (ok(Say::TestSignal), None);
    };
    let Some(d) = devices else {
        return (unknown(Say::DevicesChecking), None);
    };
    match (find_video(video, &p.video, d), find_audio(audio, d)) {
        (Ok((video_id, _)), Ok((audio_id, _))) => (
            ok(Say::CaptureFound {
                video: video.clone(),
                audio: audio.clone(),
            }),
            Some(Picked {
                video: video_id,
                audio: audio_id,
            }),
        ),
        (Err(c), _) | (_, Err(c)) => (c, None),
    }
}

/// 種類を読めなかった機器に、同じ名前のものがあるか。あれば、名前がちょうど1つとは言えない。
fn unclear(name: &str, d: &Devices) -> Option<Check> {
    d.unclear.iter().any(|u| u.name == name).then(|| {
        unknown(Say::Unclear {
            name: name.to_owned(),
        })
    })
}

/// 映像の機器を名前で探し、この解像度とコマ数を出せるかを見る。見つかれば識別と確認を返す。
pub(crate) fn find_video(
    name: &str,
    video: &Video,
    d: &Devices,
) -> Result<(DeviceId, Check), Check> {
    let Listed::Known(list) = &d.video else {
        return Err(unknown(Say::DevicesUnknown));
    };
    if let Some(c) = unclear(name, d) {
        return Err(c);
    }
    let same: Vec<_> = list
        .iter()
        .filter(|v| v.name == name && !v.screen)
        .collect();
    let found = match same.as_slice() {
        [] => {
            return Err(look(Say::VideoMissing {
                name: name.to_owned(),
            }))
        }
        [one] => one,
        many => {
            return Err(look(Say::VideoSameName {
                name: name.to_owned(),
                count: many.len(),
            }))
        }
    };
    let fps = fps_text(video.fps.num, video.fps.den);
    let name = name.to_owned();
    let (width, height) = (video.width, video.height);
    match &found.modes {
        Listed::Known(modes) => {
            let macos = matches!(found.id, DeviceId::Avfoundation { .. });
            if modes.iter().any(|m| offers(m, video, macos)) {
                Ok((
                    found.id.clone(),
                    ok(Say::VideoOffers {
                        name,
                        width,
                        height,
                        fps,
                    }),
                ))
            } else {
                Err(look(Say::VideoDoesNotOffer {
                    name,
                    width,
                    height,
                    fps,
                }))
            }
        }
        Listed::Unknown(_) => Err(unknown(Say::VideoModesUnknown { name })),
    }
}

/// 機器の形の1つが、この解像度とコマ数を出せるか。
/// macOS の FFmpeg は頼んだコマ数を `max_fps` とだけ比べる（差が 0.01 未満なら合う。`devices` の説明）。
/// Windows は `min_fps`〜`max_fps` の範囲にあれば合うとする（端は 0.01 まで許す）。
fn offers(m: &Mode, v: &Video, macos: bool) -> bool {
    let fps = f64::from(v.fps.num) / f64::from(v.fps.den);
    let size = (m.min_width..=m.max_width).contains(&v.width)
        && (m.min_height..=m.max_height).contains(&v.height);
    let rate = if macos {
        (m.max_fps - fps).abs() < 0.01
    } else {
        fps >= m.min_fps - 0.01 && fps <= m.max_fps + 0.01
    };
    size && rate
}

/// 音声の機器を名前で探す。音声の機器を先に、なければ音声も出す映像の機器を探す（FFmpeg と同じ順）。
pub(crate) fn find_audio(name: &str, d: &Devices) -> Result<(DeviceId, Check), Check> {
    let Listed::Known(list) = &d.audio else {
        return Err(unknown(Say::DevicesUnknown));
    };
    if let Some(c) = unclear(name, d) {
        return Err(c);
    }
    let mut same: Vec<&DeviceId> = list
        .iter()
        .filter(|a| a.name == name)
        .map(|a| &a.id)
        .collect();
    if same.is_empty() {
        match &d.video {
            Listed::Known(v) => same.extend(
                v.iter()
                    .filter(|v| v.also_audio && v.name == name)
                    .map(|v| &v.id),
            ),
            // 映像の機器の一覧が分からないので、「ない」とは言えない
            Listed::Unknown(_) => return Err(unknown(Say::DevicesUnknown)),
        }
    }
    let name = name.to_owned();
    match same.as_slice() {
        [] => Err(look(Say::AudioMissing { name })),
        [one] => Ok(((*one).clone(), ok(Say::AudioFound { name }))),
        many => Err(look(Say::AudioSameName {
            name,
            count: many.len(),
        })),
    }
}

fn keys_check(p: &Profile, keys: &HashMap<String, Key>) -> Check {
    let outputs = enabled_outputs(p);
    if outputs.is_empty() {
        return look(Say::NoOutputs);
    }
    let key = |o: &&crate::profile::Output| keys.get(&o.key_ref).copied().unwrap_or(Key::Unknown);
    // 入っていないと分かったものを先に言う
    if let Some(o) = outputs.iter().find(|o| key(o) == Key::Missing) {
        return look(Say::KeyMissing {
            label: o.label.clone(),
        });
    }
    if let Some(o) = outputs.iter().find(|o| key(o) != Key::Saved) {
        return unknown(Say::KeyUnknown {
            label: o.label.clone(),
        });
    }
    ok(Say::KeysSaved)
}

fn encoder_check(pick: Pick) -> Check {
    let compress = Compress::from(pick);
    let mark = match compress {
        Compress::Chosen { .. } => CheckMark::Ok,
        Compress::NoneWorks => CheckMark::Look,
        Compress::Checking | Compress::Unknown => CheckMark::Unknown,
    };
    Check {
        mark,
        say: Say::Compressor { compress },
    }
}

fn ffmpeg_check(f: &Fingerprint) -> Check {
    match f {
        Fingerprint::Checking => unknown(Say::FfmpegChecking),
        Fingerprint::Matched => ok(Say::FfmpegVerified {
            version: FFMPEG_VERSION,
        }),
        Fingerprint::Refused(refusal) => look(Say::FfmpegProblem {
            refusal: refusal.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::VideoEncoder;
    use crate::devices::{AudioDevice, Format, VideoDevice, Why};
    use crate::edit::starter;
    use crate::profile::{Output, Protocol, Slot};

    fn mode() -> Mode {
        Mode {
            format: Format::PixelFormat("yuyv422".into()),
            pin: None,
            min_width: 1920,
            min_height: 1080,
            max_width: 1920,
            max_height: 1080,
            min_fps: 59.94,
            max_fps: 59.94,
        }
    }

    fn dshow(alt: &str) -> DeviceId {
        DeviceId::Dshow {
            alternative_name: alt.into(),
        }
    }

    fn video(name: &str, id: DeviceId, also_audio: bool) -> VideoDevice {
        VideoDevice {
            name: name.into(),
            id,
            also_audio,
            screen: false,
            modes: Listed::Known(vec![mode()]),
        }
    }

    fn audio(name: &str, id: DeviceId) -> AudioDevice {
        AudioDevice {
            name: name.into(),
            id,
        }
    }

    /// Windows で、Delta Capture 4K と Nimbus Audio 8 が1つずつある。
    fn windows() -> Devices {
        Devices {
            video: Listed::Known(vec![
                video("Delta Capture", dshow("@device_pnp_a"), false),
                video("Delta Capture 4K", dshow("@device_pnp_b"), false),
            ]),
            audio: Listed::Known(vec![audio("Nimbus Audio 8", dshow("@device_cm_c"))]),
            unclear: Vec::new(),
        }
    }

    fn venue() -> Profile {
        let mut p = starter("サンプル会場A");
        p.input = Input::Device {
            video: "Delta Capture 4K".into(),
            audio: "Nimbus Audio 8".into(),
        };
        p.outputs = vec![Output {
            id: "a".into(),
            slot: Slot::Main,
            label: "Example Live".into(),
            protocol: Protocol::Srt,
            url: "srt://live.example.com:9000".into(),
            key_ref: "a".into(),
            enabled: true,
            return_url: None,
        }];
        p
    }

    fn saved() -> HashMap<String, Key> {
        HashMap::from([("a".to_owned(), Key::Saved)])
    }

    fn check(p: &Profile, d: Option<&Devices>) -> PreStart {
        pre_start(
            p,
            d,
            &saved(),
            Pick::Chosen(VideoEncoder::Nvenc),
            &Fingerprint::Matched,
        )
    }

    #[test]
    fn everything_found_passes_and_picks_the_exact_names() {
        let r = check(&venue(), Some(&windows()));
        assert!(r.passed(), "{:?}", r.checks);
        let says: Vec<_> = r.checks.iter().map(|c| c.say.clone()).collect();
        assert_eq!(
            says,
            vec![
                Say::CaptureFound {
                    video: "Delta Capture 4K".into(),
                    audio: "Nimbus Audio 8".into()
                },
                Say::KeysSaved,
                Say::Compressor {
                    compress: Compress::Chosen { label: "NVENC" }
                },
                Say::FfmpegVerified { version: "8.1.4" },
            ]
        );
        // 頭が同じ「Delta Capture」ではなく、名前がちょうど同じものの識別
        assert_eq!(
            r.picked,
            Some(Picked {
                video: dshow("@device_pnp_b"),
                audio: dshow("@device_cm_c"),
            })
        );
    }

    #[test]
    fn a_test_signal_needs_no_device() {
        let mut p = venue();
        p.input = Input::Test;
        let r = check(&p, None);
        assert!(r.passed());
        assert_eq!(r.checks[0].say, Say::TestSignal);
        assert_eq!(r.picked, None);
    }

    /// 各項目を1つずつ壊し、その項目だけが正しい理由で止まることを確かめる（#12 のできた判定）。
    #[test]
    fn each_item_broken_alone_names_itself() {
        let p = venue();
        let d = windows();
        let cases: Vec<(PreStart, usize, CheckMark, Say)> = vec![
            // 機器の一覧をまだ取っていない
            (check(&p, None), 0, CheckMark::Unknown, Say::DevicesChecking),
            // 映像の機器がない
            (
                check(
                    &p,
                    Some(&Devices {
                        video: Listed::Known(vec![video("Delta Capture", dshow("x"), false)]),
                        ..d.clone()
                    }),
                ),
                0,
                CheckMark::Look,
                Say::VideoMissing {
                    name: "Delta Capture 4K".into(),
                },
            ),
            // キーが入っていない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &HashMap::from([("a".to_owned(), Key::Missing)]),
                    Pick::Chosen(VideoEncoder::Nvenc),
                    &Fingerprint::Matched,
                ),
                1,
                CheckMark::Look,
                Say::KeyMissing {
                    label: "Example Live".into(),
                },
            ),
            // キーが入っているか分からない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &HashMap::new(),
                    Pick::Chosen(VideoEncoder::Nvenc),
                    &Fingerprint::Matched,
                ),
                1,
                CheckMark::Unknown,
                Say::KeyUnknown {
                    label: "Example Live".into(),
                },
            ),
            // 圧縮の部品がない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &saved(),
                    Pick::NoneWorks,
                    &Fingerprint::Matched,
                ),
                2,
                CheckMark::Look,
                Say::Compressor {
                    compress: Compress::NoneWorks,
                },
            ),
            // 圧縮の部品を確かめられない
            (
                pre_start(&p, Some(&d), &saved(), Pick::Unknown, &Fingerprint::Matched),
                2,
                CheckMark::Unknown,
                Say::Compressor {
                    compress: Compress::Unknown,
                },
            ),
            // FFmpeg の指紋が合わない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &saved(),
                    Pick::Chosen(VideoEncoder::Nvenc),
                    &Fingerprint::Refused(Refusal::FfmpegMismatch),
                ),
                3,
                CheckMark::Look,
                Say::FfmpegProblem {
                    refusal: Refusal::FfmpegMismatch,
                },
            ),
            // FFmpeg がない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &saved(),
                    Pick::Chosen(VideoEncoder::Nvenc),
                    &Fingerprint::Refused(Refusal::FfmpegMissing),
                ),
                3,
                CheckMark::Look,
                Say::FfmpegProblem {
                    refusal: Refusal::FfmpegMissing,
                },
            ),
            // FFmpeg をまだ確かめていない
            (
                pre_start(
                    &p,
                    Some(&d),
                    &saved(),
                    Pick::Chosen(VideoEncoder::Nvenc),
                    &Fingerprint::Checking,
                ),
                3,
                CheckMark::Unknown,
                Say::FfmpegChecking,
            ),
        ];
        for (r, at, mark, say) in cases {
            assert!(!r.passed(), "{say:?}");
            for (i, c) in r.checks.iter().enumerate() {
                if i == at {
                    assert_eq!((c.mark, &c.say), (mark, &say));
                } else {
                    assert_eq!(c.mark, CheckMark::Ok, "{say:?}: item {i} is {c:?}");
                }
            }
        }
    }

    #[test]
    fn two_devices_with_the_same_name_are_not_picked() {
        let mut d = windows();
        d.video = Listed::Known(vec![
            video("Delta Capture 4K", dshow("@device_pnp_a"), false),
            video("Delta Capture 4K", dshow("@device_pnp_b"), false),
        ]);
        let r = check(&venue(), Some(&d));
        assert!(!r.passed());
        assert_eq!(
            r.checks[0],
            look(Say::VideoSameName {
                name: "Delta Capture 4K".into(),
                count: 2
            })
        );
        assert_eq!(r.picked, None);

        let mut d = windows();
        d.audio = Listed::Known(vec![
            audio("Nimbus Audio 8", dshow("@device_cm_a")),
            audio("Nimbus Audio 8", dshow("@device_cm_b")),
        ]);
        let r = check(&venue(), Some(&d));
        assert_eq!(
            r.checks[0],
            look(Say::AudioSameName {
                name: "Nimbus Audio 8".into(),
                count: 2
            })
        );
    }

    #[test]
    fn a_same_name_whose_kind_is_unclear_is_not_called_unique() {
        let mut d = windows();
        d.unclear = vec![audio("Delta Capture 4K", dshow("@device_pnp_z"))];
        let r = check(&venue(), Some(&d));
        assert_eq!(
            r.checks[0],
            unknown(Say::Unclear {
                name: "Delta Capture 4K".into()
            })
        );
        assert_eq!(r.picked, None);
    }

    #[test]
    fn sound_from_the_capture_device_is_used_only_when_no_sound_device_has_the_name() {
        let mut p = venue();
        p.input = Input::Device {
            video: "Delta Capture 4K".into(),
            audio: "Delta Capture 4K".into(),
        };
        let mut d = windows();
        d.video = Listed::Known(vec![video(
            "Delta Capture 4K",
            dshow("@device_pnp_b"),
            true,
        )]);
        let r = check(&p, Some(&d));
        assert!(r.passed(), "{:?}", r.checks);
        assert_eq!(
            r.picked.unwrap().audio,
            dshow("@device_pnp_b"),
            "the video device that also gives sound"
        );

        // 音声の機器に同じ名前があれば、FFmpeg と同じくそちらを使う
        d.audio = Listed::Known(vec![audio("Delta Capture 4K", dshow("@device_cm_d"))]);
        let r = check(&p, Some(&d));
        assert_eq!(r.picked.unwrap().audio, dshow("@device_cm_d"));
    }

    #[test]
    fn sound_is_not_called_missing_when_the_video_list_is_unknown() {
        let mut d = windows();
        d.video = Listed::Unknown(Why::Incomplete);
        d.audio = Listed::Known(Vec::new());
        let mut p = venue();
        p.input = Input::Device {
            video: "Delta Capture 4K".into(),
            audio: "Delta Capture 4K".into(),
        };
        // 映像が先に「分からない」になる
        assert_eq!(check(&p, Some(&d)).checks[0], unknown(Say::DevicesUnknown));
        assert_eq!(
            find_audio("Delta Capture 4K", &d),
            Err(unknown(Say::DevicesUnknown))
        );
    }

    #[test]
    fn macos_picks_the_index() {
        let mut d = windows();
        d.video = Listed::Known(vec![
            video("4K Delta", DeviceId::Avfoundation { index: 0 }, false),
            video(
                "Delta Capture 4K",
                DeviceId::Avfoundation { index: 1 },
                false,
            ),
        ]);
        d.audio = Listed::Known(vec![audio(
            "Nimbus Audio 8",
            DeviceId::Avfoundation { index: 0 },
        )]);
        let r = check(&venue(), Some(&d));
        assert_eq!(
            r.picked,
            Some(Picked {
                video: DeviceId::Avfoundation { index: 1 },
                audio: DeviceId::Avfoundation { index: 0 },
            })
        );
    }

    #[test]
    fn no_destination_on_is_named() {
        let mut p = venue();
        p.outputs[0].enabled = false;
        let r = check(&p, Some(&windows()));
        assert_eq!(r.checks[1], look(Say::NoOutputs));
        assert!(!r.passed());
        assert!(r.passed_but_keys());
    }

    #[test]
    fn one_destination_needs_its_own_key_and_the_rest() {
        let p = venue();
        let r = check(&p, Some(&windows()));
        assert!(r.passes_for(&p, &saved(), "a"));
        assert!(!r.passes_for(&p, &HashMap::new(), "a"));
        assert!(!r.passes_for(&p, &saved(), "z"));
        let r = check(&p, None);
        assert!(!r.passes_for(&p, &saved(), "a"));
    }
}
