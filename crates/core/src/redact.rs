//! 配信キーの伏せ字（イシュー #6）。
//!
//! 記録・エラー・画面に FFmpeg に渡す行や FFmpeg の出力を出すときは、必ず [`Redacted`] を通す。
//! [`Redacted`] はこのモジュールの関数でしか作れないので、伏せていない文を渡すとコンパイルできない。
//! 呼び出し側が「忘れずに伏せる」作りにはしない。
//!
//! 伏せるもの：
//! - 分かっている配信キー（[`StreamKey`]）。そのままの形と、パーセントエンコードした形
//! - URL の中の `user:password@`
//! - URL の `streamid`・`passphrase` など、キーを入れる名前の値
//! - RTMP・RTMPS の URL の、アプリ名より後ろ（末尾のキー）
//!
//! 伏せていない文は作れない、を示す例（どれもコンパイルできない）：
//!
//! ```compile_fail
//! // 外から文字列を包んで作れない
//! let _ = livecarrier_core::redact::Redacted(String::from("rtmp://example.invalid/live/abcd"));
//! ```
//!
//! ```compile_fail
//! // String から変える道もない
//! let _: livecarrier_core::redact::Redacted = String::from("abcd").into();
//! ```
//!
//! ```compile_fail
//! // FFmpeg に渡す行は、そのまま記録の関数に渡せない
//! fn record(_line: &livecarrier_core::redact::Redacted) {}
//! fn log_it(line: &livecarrier_core::redact::CommandLine) {
//!     record(line);
//! }
//! ```
//!
//! ```compile_fail
//! // FFmpeg に渡す行は、文字にして画面に出せない（Display を持たない）
//! fn show(line: &livecarrier_core::redact::CommandLine) -> String {
//!     format!("{line}")
//! }
//! ```
//!
//! 正しい使い方はコンパイルできる：
//!
//! ```
//! fn record(_line: &livecarrier_core::redact::Redacted) {}
//! fn log_it(line: &livecarrier_core::redact::CommandLine) {
//!     record(&line.redacted());
//! }
//! fn log_output(stderr_line: &str, keys: &[&livecarrier_core::redact::StreamKey]) {
//!     record(&livecarrier_core::redact::redact(stderr_line, keys));
//! }
//! ```

use std::fmt;

/// 伏せた所に入れる文字。
pub const MASK: &str = "****";

/// 配信キー。中身は `Debug` にも出さない。鍵の保管場所から読んだ値を包む（#10）。
#[derive(Clone, PartialEq, Eq)]
pub struct StreamKey(String);

impl StreamKey {
    /// 空、または空白・制御文字を含むキーは作らない（FFmpeg に渡すと意味が変わるため）。
    pub fn new(key: String) -> Option<Self> {
        if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            None
        } else {
            Some(Self(key))
        }
    }

    /// 行を組み立てるときだけ使う。
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    /// 鍵の保管場所に書くときだけ使う（送出役の `keys`、#10）。記録・エラー・画面には出さない。
    pub fn for_key_store(&self) -> &str {
        &self.0
    }
}

/// 窓から送出役へ、保存するときだけ渡す（#10）。送出役から窓へは返さない。
impl serde::Serialize for StreamKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// 読むときも [`StreamKey::new`] と同じ決まりで確かめる。断るときの文にキーは入れない。
impl<'de> serde::Deserialize<'de> for StreamKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::new(text).ok_or_else(|| serde::de::Error::custom("not a usable stream key"))
    }
}

impl fmt::Debug for StreamKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StreamKey({MASK})")
    }
}

/// 伏せ字を通した文。記録・エラー・画面に出してよいのはこれだけ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted(String);

impl Redacted {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// FFmpeg に渡す引数の並び（実行ファイルの名前は含まない）。シェルを通さずに渡す。
///
/// `Display` を持たず、`Debug` は伏せた形を出す。記録に出すときは [`CommandLine::redacted`] を使う。
#[derive(Clone, PartialEq, Eq)]
pub struct CommandLine {
    args: Vec<String>,
    keys: Vec<StreamKey>,
}

impl CommandLine {
    pub(crate) fn new(args: Vec<String>, keys: Vec<StreamKey>) -> Self {
        Self { args, keys }
    }

    /// FFmpeg を起動するときに渡す引数。記録・エラー・画面には出さない。
    pub fn args_for_spawn(&self) -> &[String] {
        &self.args
    }

    /// 記録・エラー・画面に出すための、伏せた1行。空白を含む引数は `"` で囲む。
    pub fn redacted(&self) -> Redacted {
        let keys: Vec<&StreamKey> = self.keys.iter().collect();
        let mut out: Vec<String> = Vec::with_capacity(self.args.len());
        let mut previous: Option<&str> = None;
        for arg in &self.args {
            let masked = if previous.is_some_and(is_secret_option) {
                MASK.to_owned()
            } else {
                redact(arg, &keys).0
            };
            if masked.is_empty() || masked.contains(char::is_whitespace) {
                out.push(format!("\"{masked}\""));
            } else {
                out.push(masked);
            }
            previous = Some(arg);
        }
        Redacted(out.join(" "))
    }
}

impl fmt::Debug for CommandLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CommandLine({})", self.redacted())
    }
}

/// 値にキーや合言葉を取るコマンドの引数（`-passphrase 値` など）。
fn is_secret_option(arg: &str) -> bool {
    arg.strip_prefix('-').is_some_and(is_secret_name)
}

/// キーや合言葉を入れる名前か（URL の問い合わせの名前、コマンドの引数の名前）。
fn is_secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "streamid",
        "passphrase",
        "password",
        "passwd",
        "pwd",
        "key",
        "token",
        "secret",
        "auth",
        "sig",
    ]
    .iter()
    .any(|w| n.contains(w))
        && !n.contains("keyframe")
}

/// 文を伏せる。分かっているキーと、URL の中のキーらしい所を `****` にする。
pub fn redact(text: &str, keys: &[&StreamKey]) -> Redacted {
    let mut s = text.to_owned();
    // 長いキーから先に伏せる（短いキーが長いキーの一部のとき、長い方が残らないように）
    let mut known: Vec<String> = keys
        .iter()
        .flat_map(|k| [k.expose().to_owned(), percent_encode(k.expose())])
        .collect();
    known.sort_by_key(|k| std::cmp::Reverse(k.len()));
    known.dedup();
    for k in &known {
        if !k.is_empty() {
            s = s.replace(k.as_str(), MASK);
        }
    }
    Redacted(redact_urls(&s))
}

/// 文の中の URL を見つけて、1つずつ伏せる。
fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        // 「://」の前の、URL の頭（英数字と + - .）までさかのぼる
        let head = &rest[..i];
        let scheme_start = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .last()
            .map_or(i, |(j, _)| j);
        let after = &rest[i + 3..];
        let len = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
            .unwrap_or(after.len());
        let url_end = i + 3 + len;
        out.push_str(&rest[..scheme_start]);
        out.push_str(&mask_url(&rest[scheme_start..i], &rest[i + 3..url_end]));
        rest = &rest[url_end..];
    }
    out.push_str(rest);
    out
}

/// `scheme://rest` の rest を伏せて、URL 全体を返す。
fn mask_url(scheme: &str, rest: &str) -> String {
    let (before_fragment, fragment) = match rest.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let (before_query, query) = match before_fragment.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (before_fragment, None),
    };
    let (authority, path) = match before_query.find('/') {
        Some(j) => (&before_query[..j], &before_query[j..]),
        None => (before_query, ""),
    };
    let authority = match authority.rsplit_once('@') {
        Some((_, host)) => format!("{MASK}@{host}"),
        None => authority.to_owned(),
    };
    // RTMP は「/アプリ名/キー」。アプリ名より後ろはキーとして伏せる
    let path = if scheme.to_ascii_lowercase().starts_with("rtmp") {
        let segments: Vec<&str> = path.split('/').collect(); // 先頭は空
        if segments.len() > 2 {
            let app = segments[1];
            let tail_is_empty = segments[2..].iter().all(|s| s.is_empty());
            if tail_is_empty {
                path.to_owned()
            } else {
                format!("/{app}/{MASK}")
            }
        } else {
            path.to_owned()
        }
    } else {
        path.to_owned()
    };
    let mut url = format!("{scheme}://{authority}{path}");
    if let Some(q) = query {
        let masked: Vec<String> = q
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((name, _)) if is_secret_name(name) => format!("{name}={MASK}"),
                _ => pair.to_owned(),
            })
            .collect();
        url.push('?');
        url.push_str(&masked.join("&"));
    }
    if let Some(f) = fragment {
        url.push('#');
        url.push_str(if f.is_empty() { "" } else { MASK });
    }
    url
}

/// URL の問い合わせの値として安全な形にする（英数字と `-._~` のほかはすべて %XX）。
pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_never_shows_in_debug() {
        let k = StreamKey::new("abcd-1234".into()).unwrap();
        assert_eq!(format!("{k:?}"), "StreamKey(****)");
    }

    #[test]
    fn a_refused_key_does_not_show_in_the_error() {
        let err = serde_json::from_str::<StreamKey>(r#""abc def""#).unwrap_err();
        assert!(!err.to_string().contains("abc"), "{err}");
        let ok: StreamKey = serde_json::from_str(r#""abcd-1234""#).unwrap();
        assert_eq!(ok.for_key_store(), "abcd-1234");
        assert_eq!(serde_json::to_string(&ok).unwrap(), r#""abcd-1234""#);
    }

    #[test]
    fn keys_with_spaces_are_refused() {
        assert!(StreamKey::new(String::new()).is_none());
        assert!(StreamKey::new("ab cd".into()).is_none());
        assert!(StreamKey::new("ab\ncd".into()).is_none());
    }

    #[test]
    fn percent_encoding() {
        assert_eq!(percent_encode("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(
            percent_encode("#!::r=x,m=publish"),
            "%23%21%3A%3Ar%3Dx%2Cm%3Dpublish"
        );
        assert_eq!(percent_encode("é"), "%C3%A9");
    }

    #[test]
    fn urls_without_secrets_stay() {
        for s in [
            "srt://ingest.example.invalid:9000",
            "rtmps://backup.example.invalid/live",
            "rtmp://live.example.invalid/live/",
            "udp://127.0.0.1:40000?overrun_nonfatal=1",
            "https://cdn.example.invalid/live/a.m3u8",
            "testsrc2=size=1920x1080:rate=60000/1001",
        ] {
            assert_eq!(redact(s, &[]).as_str(), s);
        }
    }

    #[test]
    fn rtmp_tail_is_masked() {
        assert_eq!(
            redact("rtmp://live.example.invalid/live/abcd", &[]).as_str(),
            "rtmp://live.example.invalid/live/****"
        );
        assert_eq!(
            redact("rtmps://live.example.invalid:443/app/a/b", &[]).as_str(),
            "rtmps://live.example.invalid:443/app/****"
        );
    }
}
