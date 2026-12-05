//! 送出役が使う場所：同梱の実行ファイル、窓とつなぐ口、置き場（#43）。

use std::io;
use std::path::{Path, PathBuf};

/// アプリの識別子（`src-tauri/tauri.conf.json` の `identifier` と同じ）。
pub const APP_ID: &str = "com.seventhwell.livecarrier";

/// 送出役の実行ファイルの名前（同梱したあと。Tauri は名前の末尾のターゲット名を外す）。
pub const SENDER_EXE: &str = if cfg!(windows) {
    "livecarrier-sender.exe"
} else {
    "livecarrier-sender"
};

/// 同梱の FFmpeg の実行ファイルの名前。
pub const FFMPEG_EXE: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};

/// いま動いている実行ファイルと同じフォルダにある、`name` のファイル。
/// 同梱したファイルは、アプリの本体と同じフォルダに置かれる（Tauri の `externalBin`）。
pub fn beside_this_exe(name: &str) -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("the executable has no folder"))?;
    Ok(dir.join(name))
}

/// macOS などの置き場の名前（`$TMPDIR` の中）。
///
/// アプリの識別子そのもの（`$TMPDIR/com.seventhwell.livecarrier`）は使わない。Mac のアプリとして起動すると、
/// 送出役が用意する前に、その名前のフォルダがほかの人も読める権限で作られていた（#20 の署名したアプリの確認で分かった）。
#[cfg(unix)]
pub const RUNTIME_DIR_NAME: &str = "com.seventhwell.livecarrier.sender";

/// 送出役の置き場（記録、FFmpeg の番号の控え、macOS のソケット）。いまの利用者だけが使える場所にする。
///
/// - Windows：`%LOCALAPPDATA%\com.seventhwell.livecarrier\run`（利用者ごとのフォルダ）
/// - macOS：`$TMPDIR/com.seventhwell.livecarrier.sender`（`$TMPDIR` は利用者ごと、名前は [`RUNTIME_DIR_NAME`]）。
///   持ち主がいまの利用者で、ほかの人が読み書きできないことを確かめる。違えば使わない
pub fn runtime_dir() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
        let dir = PathBuf::from(base).join(APP_ID).join("run");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
    #[cfg(unix)]
    {
        let dir = std::env::temp_dir().join(RUNTIME_DIR_NAME);
        private_dir(&dir)?;
        Ok(dir)
    }
}

/// 本番の記録の置き場（#13）。出来事のファイル、FFmpeg の出力のファイル、記録の設定を置く。
/// 送出役が書き、窓が読む・消す。いまの利用者だけが使える場所にする。
///
/// - Windows：`%LOCALAPPDATA%\com.seventhwell.livecarrier\records`
/// - macOS：`~/Library/Application Support/com.seventhwell.livecarrier/records`
/// - そのほかの Unix（試すときだけ）：`~/.local/share/com.seventhwell.livecarrier/records`
pub fn records_dir() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
        let dir = PathBuf::from(base).join(APP_ID).join("records");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
    #[cfg(unix)]
    {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or_else(|| io::Error::other("HOME is not set"))?;
        let base = if cfg!(target_os = "macos") {
            PathBuf::from(home).join("Library/Application Support")
        } else {
            PathBuf::from(home).join(".local/share")
        };
        let app = base.join(APP_ID);
        std::fs::create_dir_all(&base)?;
        private_dir(&app)?;
        let dir = app.join("records");
        private_dir(&dir)?;
        Ok(dir)
    }
}

/// いまの利用者だけが使えるフォルダを用意する。すでにあれば、持ち主と権限を確かめる。
#[cfg(unix)]
fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    // SAFETY: geteuid は引数を取らず、失敗しない
    let me = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} is not a private folder of this user; remove it and start again",
                dir.display()
            ),
        ));
    }
    Ok(())
}

/// 窓とつなぐ Unix ドメインソケット。
#[cfg(unix)]
pub fn socket_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("sender.sock")
}

/// 窓とつなぐ名前付きパイプの名前。いまの利用者の SID を入れて、利用者ごとに分ける。
#[cfg(windows)]
pub fn pipe_name() -> io::Result<String> {
    let name = format!(
        r"\\.\pipe\{APP_ID}.sender.{}",
        crate::win::current_user_sid()?
    );
    Ok(name + &test_instance())
}

/// 自動確認だけで使う：同じ PC で送出役を2つ動かすとき（#18 の二重化の確認）、環境変数 `LIVECARRIER_TEST_INSTANCE`
/// （英数字だけ）をパイプの名前の後ろに付けて分ける。アプリ（test-keys を付けない組み立て）は読まない。
#[cfg(windows)]
fn test_instance() -> String {
    #[cfg(feature = "test-keys")]
    if let Ok(v) = std::env::var("LIVECARRIER_TEST_INSTANCE") {
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric()) {
            return format!(".{v}");
        }
    }
    String::new()
}

/// 送出役の記録のファイル。
pub fn sender_log(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("sender.log")
}
