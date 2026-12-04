//! このPCで使う圧縮の部品を選ぶ（#11、設計書 5.3）。窓が使う。送出役の処理の中では動かさない。
//!
//! - 設計書 5.3 の順に、テスト信号を少しだけ圧縮して試し、最初に使えたものを選ぶ
//! - どれも使えなければ「使えない」と返し、ほかの方法へは切り替えない
//! - 試す前に、同梱の FFmpeg の指紋を確かめる（送出と同じ）。合わなければ「試せなかった」

use crate::hash::check_pinned;
use crate::once;
use livecarrier_core::args::{encoder_try, Os, VideoEncoder};
use livecarrier_core::pinned;
use livecarrier_core::screen::Pick;
use std::path::Path;
use std::time::Duration;

/// 1つの部品を試すのを打ち切るまでの時間。
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// 試した部品と、使えたか（自動確認で記録に残すため）。
pub struct Tried {
    pub encoder: VideoEncoder,
    pub args: Vec<String>,
    /// 使えたか。動かせなかったときは、その理由。
    pub result: Result<bool, String>,
    pub stderr: String,
}

/// 部品を順に試して選ぶ。`tried` には試した部品ごとの結果を渡す。
pub fn pick(ffmpeg: &Path, mut tried: impl FnMut(&Tried)) -> Pick {
    let Some(os) = Os::current() else {
        return Pick::Unknown;
    };
    let Some(pin) = pinned::ffmpeg_for_this_build() else {
        return Pick::Unknown;
    };
    if check_pinned(ffmpeg, &pin).is_err() {
        return Pick::Unknown;
    }
    let mut ran_all = true;
    for &encoder in VideoEncoder::order(os) {
        let args = encoder_try(encoder);
        let (result, stderr) = match once::run(ffmpeg, &args, TIMEOUT) {
            Ok((ok, stderr)) => (Ok(ok), stderr),
            Err(why) => (Err(why), String::new()),
        };
        let t = Tried {
            encoder,
            args,
            result,
            stderr,
        };
        tried(&t);
        match t.result {
            Ok(true) => return Pick::Chosen(encoder),
            Ok(false) => {}
            // 動かせなかった部品は「使えない」と決めない
            Err(_) => ran_all = false,
        }
    }
    if ran_all {
        Pick::NoneWorks
    } else {
        Pick::Unknown
    }
}
