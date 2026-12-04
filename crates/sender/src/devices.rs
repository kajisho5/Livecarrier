//! 同梱の FFmpeg に機器の一覧を出させる（#9）。読み取りと判断は `livecarrier_core::devices` が持つ。
//!
//! - 一覧を取るたびに FFmpeg を起動し、出し終えたら終わらせる。機器を開いたままにしない
//! - 1回の起動は [`TIMEOUT`] で打ち切る
//! - 起動する前に、同梱の FFmpeg の指紋を確かめる（送出と同じ）

use crate::hash::check_pinned;
use crate::once;
use livecarrier_core::devices::{Devices, Why};
use livecarrier_core::ipc::Refusal;
use livecarrier_core::pinned;
use std::path::Path;
use std::time::Duration;

/// FFmpeg 1回の起動を打ち切るまでの時間。
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// 機器の一覧を取る。`seen` には、FFmpeg に渡した行と標準エラーをそのまま渡す（自動確認で記録に残すため）。
pub fn list(ffmpeg: &Path, mut seen: impl FnMut(&[String], &str)) -> Devices {
    let Some(pin) = pinned::ffmpeg_for_this_build() else {
        return Devices::unknown(Why::Ffmpeg {
            refusal: Refusal::FfmpegNotPinned,
        });
    };
    if let Err(refusal) = check_pinned(ffmpeg, &pin) {
        return Devices::unknown(Why::Ffmpeg { refusal });
    }
    let mut ask = |args: Vec<String>| -> Result<String, Why> {
        let out = run(ffmpeg, &args)?;
        seen(&args, &out);
        Ok(out)
    };
    list_with(&mut ask)
}

#[cfg(windows)]
fn list_with(ask: &mut dyn FnMut(Vec<String>) -> Result<String, Why>) -> Devices {
    use livecarrier_core::devices::{
        dshow_list_args, dshow_modes_args, parse_dshow_list, parse_dshow_modes, DeviceId, Listed,
    };
    let listing = match ask(dshow_list_args()) {
        Ok(out) => parse_dshow_list(&out),
        Err(why) => return Devices::unknown(why),
    };
    listing.with_modes(|found| match &found.id {
        DeviceId::Dshow { alternative_name } => match ask(dshow_modes_args(alternative_name)) {
            Ok(out) => parse_dshow_modes(&out),
            Err(why) => Listed::Unknown(why),
        },
        DeviceId::Avfoundation { .. } => Listed::Unknown(Why::UnsupportedOs),
    })
}

#[cfg(target_os = "macos")]
fn list_with(ask: &mut dyn FnMut(Vec<String>) -> Result<String, Why>) -> Devices {
    use livecarrier_core::devices::{
        avf_list_args, avf_modes_args, parse_avf_list, parse_avf_modes, settle, DeviceId, Listed,
    };
    let before = match ask(avf_list_args()) {
        Ok(out) => parse_avf_list(&out),
        Err(why) => return Devices::unknown(why),
    };
    let devices = before.with_modes(|found| match &found.id {
        DeviceId::Avfoundation { index } => match ask(avf_modes_args(*index)) {
            Ok(out) => parse_avf_modes(&out),
            Err(why) => Listed::Unknown(why),
        },
        DeviceId::Dshow { .. } => Listed::Unknown(Why::UnsupportedOs),
    });
    // 機器を番号で開いたので、そのあいだに機器が変わっていないかを確かめる
    let after = match ask(avf_list_args()) {
        Ok(out) => parse_avf_list(&out),
        Err(why) => return Devices::unknown(why),
    };
    settle(devices, &before, &after)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn list_with(_ask: &mut dyn FnMut(Vec<String>) -> Result<String, Why>) -> Devices {
    Devices::unknown(Why::UnsupportedOs)
}

/// FFmpeg を1回動かし、標準エラーを返す。一覧を出すときの FFmpeg は失敗の終わり方をするので、終わり方は見ない。
fn run(ffmpeg: &Path, args: &[String]) -> Result<String, Why> {
    once::run(ffmpeg, args, TIMEOUT)
        .map(|(_, stderr)| stderr)
        .map_err(|detail| Why::NotRun { detail })
}
