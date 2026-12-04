//! 中核の指紋の写しが `ffmpeg/PINNED.md` と同じか（#8）。

use livecarrier_core::pinned::FFMPEG;

#[test]
fn copy_matches_pinned_md() {
    let md = include_str!("../../../ffmpeg/PINNED.md");
    // 「| 対象 | ファイル | SHA-256 |」の表の行を読む
    let rows: Vec<(String, String, String)> = md
        .lines()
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
        .collect();
    assert_eq!(rows.len(), FFMPEG.len(), "{rows:?}");
    for p in FFMPEG {
        assert!(
            rows.iter()
                .any(|(t, f, h)| t == p.target && f == p.file && h == p.sha256),
            "{p:?} is not in PINNED.md"
        );
    }
}
