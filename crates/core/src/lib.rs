//! Livecarrier の判断のすべて（設計書 10章）。OS に依らず、機材も窓もなしでテストできる。
//!
//! いまはアプリの名前とバージョン、現場ファイル（#5）、FFmpeg に渡す行と伏せ字（#6）、
//! 進み具合の読み取り、配信先ごとの状態、つなぎ直しの待ち時間（#7）、
//! 送出の行のまとめ、同梱の FFmpeg の指紋（#8）、窓と送出役のやりとり（#43）、機器の一覧の読み取り（#9）、配信キーの保管の名前（#10）、配信先ごとの実測の速度と画面に出すもの（#11）、送っている映像の監視（#14）、送られた映像の判定（#15）を持つ。

pub mod alarm;
pub mod args;
pub mod canary;
pub mod check;
pub mod clock;
pub mod congestion;
pub mod detect;
pub mod devices;
pub mod edit;
pub mod fallback;
pub mod ipc;
pub mod keys;
pub mod link;
pub mod log;
pub mod macho;
pub mod monitor;
pub mod pair;
pub mod pinned;
pub mod plan;
pub mod profile;
pub mod progress;
pub mod rate;
pub mod redact;
pub mod retry;
pub mod screen;
pub mod state;
pub mod trial;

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
