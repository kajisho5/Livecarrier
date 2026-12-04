//! Livecarrier の判断のすべて（設計書 10章）。OS に依らず、機材も窓もなしでテストできる。
//!
//! いまはアプリの名前とバージョン、現場ファイル（#5）を持つ。FFmpeg に渡す行、進み具合、
//! 状態、つなぎ直し、伏せ字は、それぞれのイシュー（#6、#7）で足す。

pub mod profile;

/// 画面と記録に出すアプリの名前。
pub const APP_NAME: &str = "Livecarrier";

/// このビルドのバージョン。作業場の `Cargo.toml` の値で、`package.json` と同じにする。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_three_numbers() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3, "{VERSION}");
        for p in parts {
            assert!(
                !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()),
                "{VERSION}"
            );
        }
    }
}
