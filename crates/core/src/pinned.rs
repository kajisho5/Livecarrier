//! 同梱する FFmpeg の指紋（SHA-256）。記録は `ffmpeg/PINNED.md` で、ここはその写し（#8）。
//!
//! 送出役は FFmpeg を起動する前に、実行ファイルの指紋をこの値と比べる。合わなければ始めない。
//! macOS では、アプリを組み立てるときと配るときに署名が付け直されて、ファイル全体の値が変わる。
//! そのため、署名の部分を除いた中身の値（[`crate::macho::without_signature`]）で比べる（#53）。
//! この写しが `PINNED.md` と同じであることは `tests/pinned.rs` で確かめる。

/// 同梱する FFmpeg のバージョン（`ffmpeg/versions.env` の `FFMPEG_VERSION` の写し。`tests/pinned.rs` で確かめる）。
pub const FFMPEG_VERSION: &str = "8.1.4";

/// 同梱する FFmpeg の1つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned {
    /// `PINNED.md` の「対象」。
    pub target: &'static str,
    /// 実行ファイルの名前。
    pub file: &'static str,
    /// ファイル全体の SHA-256（16進の小文字）。
    pub sha256: &'static str,
    /// 署名の部分を除いた中身の SHA-256（macOS だけ）。あれば、照合にはこちらを使う。
    pub without_signature: Option<&'static str>,
}

pub const FFMPEG: [Pinned; 2] = [
    Pinned {
        target: "windows-x86_64",
        file: "ffmpeg.exe",
        sha256: "c4dd2ce577d013320643e9134244ebd2be4e447fdc8711141574f7abf7c8e830",
        without_signature: None,
    },
    Pinned {
        target: "macos-arm64",
        file: "ffmpeg",
        sha256: "42dfdcf4467ae20e63d2e88ccffcd149796264d3e04d8274f890b2fe0a7b9e40",
        without_signature: Some("0d71e9201db71aee2ba04828e0be5a08ade12912895a9fc64f8e76d77b1470ee"),
    },
];

/// このプログラムを組み立てた OS と CPU に合う、同梱の FFmpeg。合うものがなければ `None`。
pub fn ffmpeg_for_this_build() -> Option<Pinned> {
    let target = if cfg!(all(windows, target_arch = "x86_64")) {
        "windows-x86_64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-arm64"
    } else {
        return None;
    };
    FFMPEG.into_iter().find(|p| p.target == target)
}
