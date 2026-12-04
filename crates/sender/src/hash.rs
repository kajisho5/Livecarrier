//! 同梱の FFmpeg の指紋を確かめる（#8、#53）。

use livecarrier_core::ipc::Refusal;
use livecarrier_core::macho;
use livecarrier_core::pinned::Pinned;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::Path;

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// `path` の FFmpeg が、固定したもの（`pinned`）と同じか。
/// macOS は署名の部分を除いた中身で比べる（署名を付け直すとファイル全体の値は変わるため）。
pub fn check_pinned(path: &Path, pinned: &Pinned) -> Result<(), Refusal> {
    if !path.is_file() {
        return Err(Refusal::FfmpegMissing);
    }
    let same = match pinned.without_signature {
        Some(want) => {
            let bytes = std::fs::read(path).map_err(|_| Refusal::FfmpegMissing)?;
            match macho::without_signature(&bytes) {
                Ok(code) => hex(&Sha256::digest(&code)) == want,
                Err(_) => false,
            }
        }
        None => sha256_file(path).map_err(|_| Refusal::FfmpegMissing)? == pinned.sha256,
    };
    if same {
        Ok(())
    } else {
        Err(Refusal::FfmpegMismatch)
    }
}

/// ファイルの SHA-256（16進の小文字）。
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_digest() {
        let dir = std::env::temp_dir().join(format!("livecarrier-hash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("abc");
        std::fs::write(&f, b"abc").unwrap();
        assert_eq!(
            sha256_file(&f).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
