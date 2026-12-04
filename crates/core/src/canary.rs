//! 同じPCの Livecanary の結果を、開始前の点検に1行で出す（#22、設計書 8.6）。
//!
//! 読むのは Livecanary が自分のフォルダに書く `status.json` だけ。形の決まりは
//! kajisho5/Livecanary の `docs/status-file.md`（形の番号 1）。窓がファイルを読み、ここで判断する。
//!
//! - ファイルがない → 行を出さない
//! - 読めて `clear` → 正常の印
//! - `look`・`alert` → 見てほしい・異常の印と、件数と1つめの文
//! - `unknown`、知らない形の番号、壊れている、古い（[`TOO_OLD`] より前に書かれた）→ 「分からない」の印と理由
//!
//! 結果で送出の開始は止めない（[`crate::check::PreStart`] には入れない）。

use crate::clock::days_from_civil;
use crate::edit::{Check, CheckMark, Say};
use serde::{Deserialize, Serialize};

/// これより前に書かれた結果は「古い」として「分からない」にする。設定にはしない（#22）。
pub const TOO_OLD_MS: u64 = 10 * 60 * 1000;
/// 読む大きさの上限。これより大きいファイルは壊れているものとして扱う。
pub const MAX_BYTES: u64 = 64 * 1024;

/// 窓がファイルを読んだ結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// ファイルがない（Livecanary が入っていない、まだ書いていない）。
    Absent,
    /// あるが読めなかった（権限、大きすぎる、文字でないなど）。
    Unreadable,
    /// 読めた中身。
    Text(String),
}

/// 規則の文（英語と日本語）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub en: String,
    pub ja: String,
}

/// 「分からない」の理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Why {
    /// Livecanary が `unknown` と書いた（判断できない規則があった）。
    NotJudged,
    /// 知らない形の番号。
    Format { format: u64 },
    /// 形が決まりと違う、または壊れている。
    Broken,
    /// ファイルを読めなかった。
    Unreadable,
    /// 書かれてから時間がたっている（Livecanary が止まっているかもしれない）。
    Old { minutes: u64 },
    /// 書かれた時刻がこのPCの時刻より先（時計が合っていない）。
    Ahead,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Level {
    Clear,
    Look,
    Alert,
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum FindingLevel {
    Info,
    Look,
    Alert,
}

#[derive(Deserialize)]
struct Finding {
    #[allow(dead_code)]
    id: String,
    level: FindingLevel,
    text: Text,
}

/// 形の番号 1。項目が足されることはある（番号を上げずに足してよい決まり）ので、知らない項目は無視する。
#[derive(Deserialize)]
struct V1 {
    #[allow(dead_code)]
    format: u64,
    #[allow(dead_code)]
    app_version: String,
    written_at: String,
    #[allow(dead_code)]
    checked_at: String,
    level: Level,
    findings: Vec<Finding>,
}

/// 点検に出す1行を決める。ファイルがなければ `None`（行を出さない）。`now_ms` は 1970 年からのミリ秒。
pub fn judge(read: &Read, now_ms: u64) -> Option<Check> {
    let unknown = |why| {
        Some(Check {
            mark: CheckMark::Unknown,
            say: Say::CanaryUnknown { why },
        })
    };
    let text = match read {
        Read::Absent => return None,
        Read::Unreadable => return unknown(Why::Unreadable),
        Read::Text(t) => t,
    };
    // 形の番号を先に見る。知らない番号は「読めない」で、正常とは出さない
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return unknown(Why::Broken);
    };
    match value.get("format").and_then(serde_json::Value::as_u64) {
        Some(1) => {}
        Some(other) => return unknown(Why::Format { format: other }),
        None => return unknown(Why::Broken),
    }
    let Ok(v) = serde_json::from_value::<V1>(value) else {
        return unknown(Why::Broken);
    };
    let Some(written) = rfc3339_ms(&v.written_at) else {
        return unknown(Why::Broken);
    };
    if written > now_ms.saturating_add(TOO_OLD_MS) {
        return unknown(Why::Ahead);
    }
    let age = now_ms.saturating_sub(written);
    if age > TOO_OLD_MS {
        return unknown(Why::Old {
            minutes: age / 60_000,
        });
    }
    let mark = match v.level {
        Level::Clear => {
            return Some(Check {
                mark: CheckMark::Ok,
                say: Say::CanaryClear,
            })
        }
        Level::Unknown => return unknown(Why::NotJudged),
        Level::Look => CheckMark::Look,
        Level::Alert => CheckMark::Alert,
    };
    let mut noted = v
        .findings
        .into_iter()
        .filter(|f| matches!(f.level, FindingLevel::Look | FindingLevel::Alert));
    let first = noted.next();
    let count = first.is_some() as usize + noted.count();
    Some(Check {
        mark,
        say: Say::CanaryFindings {
            count,
            first: first.map(|f| f.text),
        },
    })
}

/// RFC 3339 の時刻（`2026-12-04T19:30:05+09:00`、小数の秒と `Z` も受ける）を、1970 年からのミリ秒にする。
fn rfc3339_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<u32> {
        let part = s.get(from..from + len)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (h, mi, se) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut i = 19;
    let mut millis = 0u64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
        let frac = &s[start..i.min(start + 3)];
        millis = frac.parse::<u64>().ok()? * 10u64.pow(3 - frac.len() as u32);
    }
    let offset_min: i64 = match &s[i..] {
        "Z" | "z" => 0,
        rest if rest.len() == 6
            && matches!(rest.as_bytes()[0], b'+' | b'-')
            && rest.as_bytes()[3] == b':' =>
        {
            let oh = i64::from(num(i + 1, 2)?);
            let om = i64::from(num(i + 4, 2)?);
            if oh > 23 || om > 59 {
                return None;
            }
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            sign * (oh * 60 + om)
        }
        _ => return None,
    };
    let days = days_from_civil(i64::from(y), mo, d);
    let secs = days * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(se.min(59))
        - offset_min * 60;
    u64::try_from(secs).ok().map(|s| s * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-04T10:30:05Z（日本時間 19:30:05）。
    const NOW: u64 = 1_796_380_205_000;

    fn file(level: &str, findings: &str, written_at: &str) -> Read {
        Read::Text(format!(
            r#"{{"format":1,"app_version":"1.0.3","written_at":"{written_at}","checked_at":"{written_at}","level":"{level}","findings":[{findings}]}}"#
        ))
    }

    const USB: &str = r#"{"id":"win-usb-selective-suspend","level":"look","text":{"en":"USB power saving is on","ja":"USBの省電力が有効です"}}"#;
    const INFO: &str =
        r#"{"id":"some-info","level":"info","text":{"en":"Just so you know","ja":"お知らせです"}}"#;
    const GPU: &str = r#"{"id":"gpu-driver-old","level":"alert","text":{"en":"The GPU driver is old","ja":"GPUのドライバーが古いです"}}"#;

    fn say(c: &Option<Check>) -> (CheckMark, Say) {
        let c = c.as_ref().expect("a line");
        (c.mark, c.say.clone())
    }

    #[test]
    fn times_are_read_with_their_offset() {
        assert_eq!(rfc3339_ms("2026-12-04T19:30:05+09:00"), Some(NOW));
        assert_eq!(rfc3339_ms("2026-12-04T10:30:05Z"), Some(NOW));
        assert_eq!(rfc3339_ms("2026-12-04T10:30:05.25Z"), Some(NOW + 250));
        assert_eq!(rfc3339_ms("2026-12-04T05:30:05-05:00"), Some(NOW));
        assert_eq!(rfc3339_ms("2026-12-04 19:30:05+09:00"), None);
        assert_eq!(rfc3339_ms("2026-12-04T19:30:05"), None);
        assert_eq!(rfc3339_ms("2026-13-04T19:30:05Z"), None);
        assert_eq!(rfc3339_ms("2026-12-04T19:30:05+0900"), None);
    }

    #[test]
    fn no_file_no_line() {
        assert_eq!(judge(&Read::Absent, NOW), None);
    }

    #[test]
    fn clear_is_ok() {
        let r = judge(&file("clear", INFO, "2026-12-04T19:30:05+09:00"), NOW);
        assert_eq!(say(&r), (CheckMark::Ok, Say::CanaryClear));
    }

    #[test]
    fn look_names_the_count_and_the_first_sentence() {
        let r = judge(
            &file(
                "look",
                &format!("{INFO},{USB},{USB}"),
                "2026-12-04T19:29:00+09:00",
            ),
            NOW,
        );
        assert_eq!(
            say(&r),
            (
                CheckMark::Look,
                Say::CanaryFindings {
                    count: 2,
                    first: Some(Text {
                        en: "USB power saving is on".into(),
                        ja: "USBの省電力が有効です".into()
                    })
                }
            )
        );
    }

    #[test]
    fn alert_is_shown_as_alert() {
        let r = judge(
            &file(
                "alert",
                &format!("{GPU},{USB}"),
                "2026-12-04T19:30:05+09:00",
            ),
            NOW,
        );
        let (mark, s) = say(&r);
        assert_eq!(mark, CheckMark::Alert);
        assert!(
            matches!(s, Say::CanaryFindings { count: 2, first: Some(t) } if t.en == "The GPU driver is old")
        );
    }

    #[test]
    fn a_raised_level_without_rule_findings_still_says_look() {
        let r = judge(&file("look", "", "2026-12-04T19:30:05+09:00"), NOW);
        assert_eq!(
            say(&r),
            (
                CheckMark::Look,
                Say::CanaryFindings {
                    count: 0,
                    first: None
                }
            )
        );
    }

    #[test]
    fn unknown_is_not_clear() {
        let r = judge(&file("unknown", "", "2026-12-04T19:30:05+09:00"), NOW);
        assert_eq!(
            say(&r),
            (
                CheckMark::Unknown,
                Say::CanaryUnknown {
                    why: Why::NotJudged
                }
            )
        );
    }

    #[test]
    fn an_unknown_format_is_not_read() {
        let r = judge(&Read::Text(r#"{"format":2,"level":"clear"}"#.into()), NOW);
        assert_eq!(
            say(&r),
            (
                CheckMark::Unknown,
                Say::CanaryUnknown {
                    why: Why::Format { format: 2 }
                }
            )
        );
    }

    #[test]
    fn broken_files_are_unknown() {
        for text in [
            "",
            "{",
            r#"{"level":"clear"}"#,
            r#"{"format":"1","level":"clear"}"#,
            r#"{"format":1,"level":"clear"}"#,
            r#"{"format":1,"app_version":"1","written_at":"yesterday","checked_at":"x","level":"clear","findings":[]}"#,
            r#"{"format":1,"app_version":"1","written_at":"2026-12-04T19:30:05+09:00","checked_at":"x","level":"fine","findings":[]}"#,
        ] {
            let r = judge(&Read::Text(text.into()), NOW);
            assert_eq!(
                say(&r),
                (CheckMark::Unknown, Say::CanaryUnknown { why: Why::Broken }),
                "{text}"
            );
        }
        assert_eq!(
            say(&judge(&Read::Unreadable, NOW)),
            (
                CheckMark::Unknown,
                Say::CanaryUnknown {
                    why: Why::Unreadable
                }
            )
        );
    }

    #[test]
    fn an_old_result_is_unknown_even_when_clear() {
        // ちょうど 10 分前はまだ使う。それより前は古い
        let r = judge(&file("clear", "", "2026-12-04T19:20:05+09:00"), NOW);
        assert_eq!(say(&r), (CheckMark::Ok, Say::CanaryClear));
        let r = judge(&file("clear", "", "2026-12-04T19:16:04+09:00"), NOW);
        assert_eq!(
            say(&r),
            (
                CheckMark::Unknown,
                Say::CanaryUnknown {
                    why: Why::Old { minutes: 14 }
                }
            )
        );
        let r = judge(&file("clear", "", "2026-12-04T19:50:05+09:00"), NOW);
        assert_eq!(
            say(&r),
            (CheckMark::Unknown, Say::CanaryUnknown { why: Why::Ahead })
        );
    }

    #[test]
    fn fields_added_later_do_not_break_reading() {
        let text = r#"{"format":1,"app_version":"1.1.0","written_at":"2026-12-04T19:30:05+09:00","checked_at":"2026-12-04T19:30:05+09:00","level":"clear","findings":[],"new_field":true}"#;
        assert_eq!(
            say(&judge(&Read::Text(text.into()), NOW)),
            (CheckMark::Ok, Say::CanaryClear)
        );
    }
}
