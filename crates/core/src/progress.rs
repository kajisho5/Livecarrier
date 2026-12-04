//! FFmpeg の `-progress` の出力の読み取りと、終わり方の見分け（イシュー #7）。
//!
//! `-progress` は `key=value` の行を並べ、`progress=continue` か `progress=end` の行で1つのまとまりを閉じる。
//! - 知らない項目は無視する
//! - 値が `N/A` のときや読めない値のときは、その項目を「分からない」（`None`）にする
//! - `=` のない壊れた行は数えておき、そのまとまりを「壊れた行を含む」とする
//!
//! 見本は `tests/data/`（同梱の FFmpeg が実際に書いた出力）。

/// 1つのまとまり（`progress=` の行で閉じる）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Block {
    /// 送った（書いた）量のバイト数。
    pub total_size: Option<u64>,
    /// 出力した時刻（マイクロ秒）。
    pub out_time_us: Option<i64>,
    pub frame: Option<u64>,
    pub drop_frames: Option<u64>,
    pub dup_frames: Option<u64>,
    /// 実時間の何倍で進んでいるか。
    pub speed: Option<f64>,
    pub mark: Mark,
    /// `=` のない行がこのまとまりにあった数。
    pub broken_lines: u32,
}

/// まとまりの閉じ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mark {
    Continue,
    End,
    /// `progress=` の値が知らないもの。
    #[default]
    Unknown,
}

/// 行を1つずつ受け取り、まとまりが閉じたら返す。
#[derive(Debug, Default)]
pub struct Reader {
    current: Block,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    /// 1行を読む。行の終わりの `\r` `\n` は無視する。まとまりが閉じたらそれを返す。
    pub fn push_line(&mut self, line: &str) -> Option<Block> {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            return None;
        }
        let Some((key, value)) = line.split_once('=') else {
            self.current.broken_lines += 1;
            return None;
        };
        let (key, value) = (key.trim(), value.trim());
        let b = &mut self.current;
        match key {
            "total_size" => b.total_size = number(value),
            "out_time_us" => b.out_time_us = number(value),
            "frame" => b.frame = number(value),
            "drop_frames" => b.drop_frames = number(value),
            "dup_frames" => b.dup_frames = number(value),
            "speed" => b.speed = value.strip_suffix('x').and_then(|v| v.trim().parse().ok()),
            "progress" => {
                b.mark = match value {
                    "continue" => Mark::Continue,
                    "end" => Mark::End,
                    _ => Mark::Unknown,
                };
                return Some(std::mem::take(&mut self.current));
            }
            _ => {}
        }
        None
    }
}

fn number<T: std::str::FromStr>(value: &str) -> Option<T> {
    if value == "N/A" {
        None
    } else {
        value.parse().ok()
    }
}

/// 処理の終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// 配信先が配信キーを受け付けなかったと、出力から確かに分かる。
    AuthRejected,
    /// それ以外（切断、接続できない、分からない）。つなぎ直す。
    Other,
}

/// 配信先がキーを受け付けなかったと確かに分かる出力の一部。
///
/// 空のまま始める（#7 で決定。2026-12-04）。M0 の記録にはキーが違うときの出力がなく、
/// 配信先によってはキーが違うと黙って接続を切るため、回線の切断と見分けられないことがある。
/// 実際の配信先でキーが違うときの出力を #19 で集め、確かに見分けられるものだけを足す。
pub const AUTH_REJECTED_SIGNS: &[&str] = &[];

/// 処理の標準エラーの行から、終わり方を見分ける。
pub fn classify_exit<'a>(stderr_lines: impl IntoIterator<Item = &'a str>) -> Exit {
    classify_with(stderr_lines, AUTH_REJECTED_SIGNS)
}

fn classify_with<'a>(stderr_lines: impl IntoIterator<Item = &'a str>, signs: &[&str]) -> Exit {
    for line in stderr_lines {
        if signs.iter().any(|s| line.contains(s)) {
            return Exit::AuthRejected;
        }
    }
    Exit::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_matched_when_listed() {
        let lines = ["[rtmp @ 0x1] Server error: Example Live rejected the stream"];
        assert_eq!(
            classify_with(lines, &["Example Live rejected"]),
            Exit::AuthRejected
        );
        assert_eq!(classify_with(lines, &[]), Exit::Other);
    }
}
