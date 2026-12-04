//! 配信キーの保管の名前（#10、設計書 10.1）。
//!
//! キーは OS の鍵の保管場所（Windows の資格情報マネージャー、macOS のキーチェーン）に置く。
//! 読み書きは送出役だけが行う（`crates/sender/src/keys.rs`）。ここでは名前の作り方だけを決める。
//!
//! - サービス名は [`SERVICE`]
//! - 名前は「現場ファイルの名前/key_ref」。どちらにも `/` が入りうるので、`%` と `/` を `%25`・`%2F` に置き換えてからつなぐ。
//!   こうすると、違う組み合わせが同じ名前になることはない
//! - 現場ファイルの名前を変えると、キーは引き継がない（入れ直す）

/// 鍵の保管場所でのサービス名。アプリの識別子と同じ。
pub const SERVICE: &str = "com.seventhwell.livecarrier";

fn escape(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for c in part.chars() {
        match c {
            '%' => out.push_str("%25"),
            '/' => out.push_str("%2F"),
            c => out.push(c),
        }
    }
    out
}

/// 鍵の保管場所での名前。
pub fn account(profile_name: &str, key_ref: &str) -> String {
    format!("{}/{}", escape(profile_name), escape(key_ref))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_the_profile_name_and_the_key_ref() {
        assert_eq!(account("サンプル会場A", "main"), "サンプル会場A/main");
    }

    #[test]
    fn slashes_and_percents_do_not_make_two_names_the_same() {
        assert_eq!(account("a/b", "c"), "a%2Fb/c");
        assert_eq!(account("a", "b/c"), "a/b%2Fc");
        assert_ne!(account("a/b", "c"), account("a", "b/c"));
        assert_eq!(account("50%", "main"), "50%25/main");
        assert_ne!(account("a%2Fb", "c"), account("a/b", "c"));
    }

    #[test]
    fn the_name_is_never_empty() {
        // macOS のキーチェーンは空の名前を受け付けない
        assert_eq!(account("", ""), "/");
    }
}
