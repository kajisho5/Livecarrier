//! 記録に書く時刻（日本時間）。

use std::time::{SystemTime, UNIX_EPOCH};

/// 日本時間の `2026-12-04T17:05:09.123+09:00` の形。日本には夏時間がないので、いつも +9 時間。
pub fn jst(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() + 9 * 3600;
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (y, m, day) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}.{:03}+09:00",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        d.subsec_millis()
    )
}

/// 画面に出す日本時間の時と分（`9:41`、`21:05`）。`ms` は 1970 年からのミリ秒。
pub fn jst_hm(ms: u64) -> String {
    let rest = (ms / 1000 + 9 * 3600) % 86_400;
    format!("{}:{:02}", rest / 3600, rest % 3600 / 60)
}

/// 日本時間の日付（`2026-12-04`）。`ms` は 1970 年からのミリ秒。記録のファイルを日ごとに分けるのに使う。
pub fn jst_date(ms: u64) -> String {
    let (days, _) = jst_days(ms);
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 画面の記録の一覧に出す日本時間の時・分・秒（`9:41:07`）。
pub fn jst_hms(ms: u64) -> String {
    let (_, rest) = jst_days(ms);
    format!("{}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// 書き出す CSV の日本時間（`2026-12-04 09:41:07`）。Excel が日時として読める形。
pub fn jst_csv(ms: u64) -> String {
    let (days, rest) = jst_days(ms);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// 日本時間での 1970-01-01 からの日数と、その日の 0 時からの秒数。
fn jst_days(ms: u64) -> (u64, u64) {
    let secs = ms / 1000 + 9 * 3600;
    (secs / 86_400, secs % 86_400)
}

/// 年・月・日を 1970-01-01 からの日数にする（グレゴリオ暦）。[`civil_from_days`] の逆。
/// http://howardhinnant.github.io/date_algorithms.html の days_from_civil。
pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 1970-01-01 からの日数を、年・月・日にする（グレゴリオ暦）。
/// http://howardhinnant.github.io/date_algorithms.html の civil_from_days。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(secs: u64, millis: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(millis)
    }

    #[test]
    fn known_times() {
        assert_eq!(jst(at(0, 0)), "1970-01-01T09:00:00.000+09:00");
        // 2026-12-04T08:17:40Z
        assert_eq!(jst(at(1_796_372_260, 5)), "2026-12-04T17:17:40.005+09:00");
        // 日付が変わる：2024-02-28T15:00:00Z は日本時間で 2024-02-29 0時（うるう年）
        assert_eq!(jst(at(1_709_132_400, 0)), "2024-02-29T00:00:00.000+09:00");
        // 2026-12-31T15:30:00Z は日本時間で 2027-01-01
        assert_eq!(jst(at(1_798_731_000, 0)), "2027-01-01T00:30:00.000+09:00");
    }

    #[test]
    fn hours_and_minutes_are_japan_time() {
        // 2026-12-04T00:41:00Z は日本時間の 9:41
        assert_eq!(jst_hm(1_796_344_860_000), "9:41");
        // 2026-12-04T12:05:30Z は 21:05
        assert_eq!(jst_hm(1_796_385_930_000), "21:05");
    }

    #[test]
    fn days_round_trip() {
        for z in [-800_000i64, -1, 0, 1, 19_000, 20_791, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
    }

    #[test]
    fn dates_and_seconds_are_japan_time() {
        // 2026-12-04T00:41:07Z は日本時間の 2026-12-04 9:41:07
        assert_eq!(jst_hms(1_796_344_867_000), "9:41:07");
        assert_eq!(jst_csv(1_796_344_867_000), "2026-12-04 09:41:07");
        assert_eq!(jst_date(1_796_344_867_000), "2026-12-04");
        // 2026-12-31T15:30:00Z は日本時間で 2027-01-01
        assert_eq!(jst_date(1_798_731_000_000), "2027-01-01");
        assert_eq!(jst_csv(1_798_731_000_000), "2027-01-01 00:30:00");
    }
}
