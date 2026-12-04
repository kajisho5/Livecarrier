//! 中核の指紋の写しが `ffmpeg/PINNED.md` と同じか（#8、#53）。

use livecarrier_core::pinned::{FFMPEG, FFMPEG_VERSION};

/// `heading` の見出しの下にある「| 対象 | ファイル | 値 |」の表の行。
fn table(md: &str, heading: &str) -> Vec<(String, String, String)> {
    md.lines()
        .skip_while(|l| l.trim() != heading)
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let cells: Vec<&str> = l
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if cells.len() != 3 {
                return None;
            }
            let sha = cells[2].trim_matches('`');
            if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some((cells[0].to_owned(), cells[1].to_owned(), sha.to_owned()))
            } else {
                None
            }
        })
        .collect()
}

const MD: &str = include_str!("../../../ffmpeg/PINNED.md");

#[test]
fn copy_matches_pinned_md() {
    let rows = table(MD, "### 実行ファイルの指紋（SHA-256）");
    assert_eq!(rows.len(), FFMPEG.len(), "{rows:?}");
    for p in FFMPEG {
        assert!(
            rows.iter()
                .any(|(t, f, h)| t == p.target && f == p.file && h == p.sha256),
            "{p:?} is not in PINNED.md"
        );
    }
}

#[test]
fn without_signature_matches_pinned_md() {
    let rows = table(MD, "### 署名を除いた中身の指紋（macOS、#53）");
    let ours: Vec<_> = FFMPEG
        .iter()
        .filter_map(|p| p.without_signature.map(|h| (p.target, p.file, h)))
        .collect();
    assert_eq!(rows.len(), ours.len(), "{rows:?}");
    for (target, file, sha) in ours {
        assert!(
            rows.iter()
                .any(|(t, f, h)| t == target && f == file && h == sha),
            "{target} is not in PINNED.md"
        );
    }
    // macOS は署名を除いた値で照らす
    assert!(FFMPEG
        .iter()
        .find(|p| p.target == "macos-arm64")
        .unwrap()
        .without_signature
        .is_some());
}

#[test]
fn version_matches_versions_env() {
    let env = include_str!("../../../ffmpeg/versions.env");
    assert!(
        env.lines()
            .any(|l| l == format!("FFMPEG_VERSION={FFMPEG_VERSION}")),
        "versions.env does not pin {FFMPEG_VERSION}"
    );
}
