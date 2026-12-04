//! 同じPCの Livecanary が書く `status.json` を読む（#22、設計書 8.6）。
//!
//! 読むだけ。書かない、消さない、Livecanary を起動しない、通信しない。判断は中核の `canary::judge`。
//! 置き場は kajisho5/Livecanary の `docs/status-file.md` のとおり。
//! Windows では開いたままにすると Livecanary の次の書き込みが失敗しうるので、開いて読んだらすぐ閉じる。

use livecarrier_core::canary::{Read, MAX_BYTES};
use std::io::{self, Read as _};
use std::path::PathBuf;

/// Livecanary の `status.json` の場所。この OS で決まっていなければ `None`。
fn path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
        Some(
            PathBuf::from(base)
                .join("com.seventhwell.livecanary")
                .join("status.json"),
        )
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
        Some(
            PathBuf::from(home)
                .join("Library/Application Support/com.seventhwell.livecanary/status.json"),
        )
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// 読む。ないときは `Absent`、読めないとき（大きすぎる・文字でない・権限など）は `Unreadable`。
pub fn read() -> Read {
    let Some(path) = path() else {
        return Read::Absent;
    };
    read_at(&path)
}

fn read_at(path: &std::path::Path) -> Read {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Absent,
        Err(_) => return Read::Unreadable,
    };
    let mut bytes = Vec::new();
    // 上限より 1 バイト多く読めたら大きすぎる
    match file.take(MAX_BYTES + 1).read_to_end(&mut bytes) {
        Ok(n) if n as u64 <= MAX_BYTES => {}
        _ => return Read::Unreadable,
    }
    match String::from_utf8(bytes) {
        Ok(t) => Read::Text(t),
        Err(_) => Read::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_large_and_binary_files() {
        let dir = std::env::temp_dir().join(format!("livecarrier-canary-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_at(&dir.join("status.json")), Read::Absent);
        let p = dir.join("big.json");
        std::fs::write(&p, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(read_at(&p), Read::Unreadable);
        std::fs::write(&p, [0xff, 0xfe]).unwrap();
        assert_eq!(read_at(&p), Read::Unreadable);
        std::fs::write(&p, "{}").unwrap();
        assert_eq!(read_at(&p), Read::Text("{}".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
