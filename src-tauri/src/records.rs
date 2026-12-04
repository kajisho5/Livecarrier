//! 本番の記録の画面（L7）、CSV の書き出し、保存する日数（#13）。
//!
//! 出来事のファイルは送出役が書く（`livecarrier_sender::record`）。窓は読む・古いものを消す・
//! 送出役が止まっていたあいだ（窓だけが知っている）を足すだけ。

use livecarrier_core::log::{
    self, csv_file_name, expired, read_events, read_settings, to_csv, write_settings, CsvTable,
    Event, RecordView, Settings, SettingsProblem, What,
};
use livecarrier_sender::record::{append_events, now_ms};
use serde::Serialize;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 記録の設定のファイルの名前。
const SETTINGS: &str = "settings.json";

/// 保存する日数の設定を読む。ファイルがなければ既定。
pub fn settings(dir: &Path) -> Result<Settings, SettingsProblem> {
    match std::fs::read_to_string(dir.join(SETTINGS)) {
        Ok(text) => read_settings(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(_) => Err(SettingsProblem::Unreadable),
    }
}

/// 保存する日数を変える。一時ファイルに書いてから置き換える。
pub fn set_settings(dir: &Path, s: &Settings) -> io::Result<()> {
    let tmp = dir.join(".settings.json.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(write_settings(s).as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(SETTINGS))
}

/// 出来事のファイルの名前を、新しい順に並べる。
fn event_files(dir: &Path) -> io::Result<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("events-") && n.ends_with(".jsonl"))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(names)
}

/// 保存する日数を過ぎた出来事のファイルを消す。設定を読めないときは何も消さない
/// （利用者が長く残すつもりだったものを、既定の日数で消さないため）。消した数を返す。
pub fn prune(dir: &Path) -> io::Result<usize> {
    let Ok(s) = settings(dir) else { return Ok(0) };
    let names = event_files(dir)?;
    let old = expired(names.iter().map(String::as_str), now_ms(), s.keep_days);
    for n in &old {
        std::fs::remove_file(dir.join(n))?;
    }
    Ok(old.len())
}

/// 最後の送出の出来事を読む。新しい日のファイルから読み、「送出を始めた」が見つかるまでさかのぼる。
/// 返すのは古い順の出来事と、読めなかった行の数。
pub fn last_session(dir: &Path) -> io::Result<(Vec<Event>, usize)> {
    let mut days: Vec<Vec<Event>> = Vec::new();
    let mut unreadable = 0;
    for name in event_files(dir)? {
        let text = std::fs::read_to_string(dir.join(&name))?;
        let read = read_events(&text);
        unreadable += read.unreadable;
        let found = read
            .events
            .iter()
            .any(|e| matches!(e.what, What::SessionStarted { .. }));
        days.push(read.events);
        if found {
            break;
        }
    }
    let events: Vec<Event> = days.into_iter().rev().flatten().collect();
    let session = log::last_session(&events).to_vec();
    Ok((session, unreadable))
}

/// 画面の記録に出すもの。
#[derive(Debug, Serialize)]
pub struct RecordReply {
    pub view: RecordView,
    /// 保存する日数。設定を読めなければその理由。
    pub keep_days: Result<u32, SettingsProblem>,
}

/// 記録を読めなかった理由（画面に出す。パスや OS の文は出さない）。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordError {
    /// 記録の置き場がない。
    NoFolder,
    /// 読めなかった・書けなかった。
    Io,
    /// 保存する日数が範囲の外。
    OutOfRange,
}

/// 画面の記録を作る。`live` は送出の最中と確かめられたか。
pub fn reply(dir: &Path, live: bool) -> Result<RecordReply, RecordError> {
    let (events, unreadable) = last_session(dir).map_err(|_| RecordError::Io)?;
    Ok(RecordReply {
        view: log::view(&events, unreadable, live.then(now_ms)),
        keep_days: settings(dir).map(|s| s.keep_days),
    })
}

/// 送出役が止まっていたあいだを記録に足す（窓だけが知っている、設計書 10章）。
pub fn add_gap(dir: &Path, since: SystemTime, seconds: f64) -> io::Result<()> {
    let at_ms = since
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default();
    append_events(
        dir,
        &[Event {
            at_ms,
            output: None,
            what: What::SenderGap,
            seconds: Some(seconds.round() as u64),
        }],
    )
}

/// CSV を書く。
pub fn write_csv(path: &Path, table: &CsvTable) -> io::Result<()> {
    std::fs::write(path, to_csv(table))
}

/// 書き出すファイルの既定の名前。
pub fn csv_name(table: &CsvTable) -> String {
    csv_file_name(table.rows.first().map_or_else(now_ms, |r| r.at_ms))
}

/// 記録の置き場（なければ `None`）。
pub fn dir() -> Option<PathBuf> {
    livecarrier_sender::paths::records_dir().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use livecarrier_core::log::Named;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("livecarrier-window-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn started(at_ms: u64) -> Event {
        Event {
            at_ms,
            output: None,
            what: What::SessionStarted {
                profile_name: "サンプル会場A".into(),
                outputs: vec![Named {
                    id: "main".into(),
                    label: "Example Live".into(),
                }],
            },
            seconds: None,
        }
    }

    #[test]
    fn a_show_across_midnight_is_read_from_both_days() {
        let dir = temp("midnight");
        // 日本時間 12 月 3 日の別の送出、12 月 4 日 23:00 に始めて 5 日まで続いた送出
        let day3 = 1_796_220_000_000;
        let start = 1_796_392_800_000;
        let stop = Event {
            at_ms: start + 2 * 3_600_000,
            output: None,
            what: What::SessionStopped,
            seconds: Some(7200),
        };
        append_events(&dir, &[started(day3)]).unwrap();
        append_events(&dir, &[started(start), stop.clone()]).unwrap();
        let (events, unreadable) = last_session(&dir).unwrap();
        assert_eq!(events, [started(start), stop]);
        assert_eq!(unreadable, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_setting_deletes_nothing() {
        let dir = temp("prune");
        append_events(&dir, &[started(1_000_000_000_000)]).unwrap();
        std::fs::write(dir.join(SETTINGS), "{broken").unwrap();
        assert_eq!(prune(&dir).unwrap(), 0);
        assert_eq!(event_files(&dir).unwrap().len(), 1);
        set_settings(&dir, &Settings { keep_days: 30 }).unwrap();
        assert_eq!(prune(&dir).unwrap(), 1);
        assert!(event_files(&dir).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
