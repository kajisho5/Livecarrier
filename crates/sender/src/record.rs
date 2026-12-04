//! 本番の記録を書く（#13）。
//!
//! - 出来事は [`livecarrier_core::log::Tracker`] で作り、日本時間の日ごとのファイルに足す
//! - FFmpeg の出力は伏せ字を通して `ffmpeg.log` に足す。上限の大きさを超えたら古いものから消す
//! - 書けなくても送出は止めない。書けなかったことは送出役の記録に 1 回だけ残す

use crate::paths;
use livecarrier_core::ipc::Status;
use livecarrier_core::log::{
    encode_line, events_file_name, ffmpeg_log_name, Event, Tracker, FFMPEG_LOG_BYTES,
    FFMPEG_LOG_FILES,
};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

fn log(message: impl std::fmt::Display) {
    eprintln!("livecarrier-sender: {message}");
}

/// 1970 年からのミリ秒。
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// 記録のファイルを開く（足していく）。Unix では本人だけが読み書きできるようにする。
pub fn open_append(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

/// 出来事をファイルに足す。日をまたいだ出来事は、それぞれの日のファイルに書く。
/// 1 つのファイルへは 1 回の書き込みにまとめる（窓が同じファイルに書いても行が混ざらない）。
pub fn append_events(dir: &Path, events: &[Event]) -> io::Result<()> {
    let mut i = 0;
    while i < events.len() {
        let name = events_file_name(events[i].at_ms);
        let mut text = String::new();
        while i < events.len() && events_file_name(events[i].at_ms) == name {
            text.push_str(&encode_line(&events[i]));
            i += 1;
        }
        open_append(&dir.join(name))?.write_all(text.as_bytes())?;
    }
    Ok(())
}

/// 送出役の状態から出来事を作って書く。
pub struct Recorder {
    dir: Option<PathBuf>,
    tracker: Tracker,
    warned: bool,
}

impl Recorder {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            tracker: Tracker::new(),
            warned: false,
        }
    }

    /// いまの状態を受け取る。書けなくても送出には何もしない。
    pub fn observe(&mut self, status: &Status) {
        let events = self.tracker.observe(status, now_ms());
        if events.is_empty() {
            return;
        }
        let result = match &self.dir {
            Some(dir) => append_events(dir, &events),
            None => Err(io::Error::other("there is no folder for records")),
        };
        match result {
            Ok(()) => self.warned = false,
            Err(e) if !self.warned => {
                self.warned = true;
                log(format_args!("could not write the record: {e}"));
            }
            Err(_) => {}
        }
    }
}

/// 記録の置き場。用意できなければ送出役の記録に残し、記録なしで送る。
pub fn records_dir() -> Option<PathBuf> {
    match paths::records_dir() {
        Ok(d) => Some(d),
        Err(e) => {
            log(format_args!(
                "no folder for records; sending without a record: {e}"
            ));
            None
        }
    }
}

/// FFmpeg の出力のファイル。行は伏せ字を通したものだけを受け取る。
pub struct FfmpegLog {
    dir: Option<PathBuf>,
    open: Mutex<Option<(File, u64)>>,
    warned: AtomicBool,
}

impl FfmpegLog {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            open: Mutex::new(None),
            warned: AtomicBool::new(false),
        }
    }

    /// 1 行足す。書けなければ 1 回だけ送出役の記録に残す。
    pub fn write(&self, redacted_line: &str) {
        let Some(dir) = &self.dir else { return };
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        match write_rotating(dir, &mut open, redacted_line.as_bytes()) {
            Ok(()) => self.warned.store(false, Ordering::Relaxed),
            Err(e) => {
                *open = None;
                if !self.warned.swap(true, Ordering::Relaxed) {
                    log(format_args!("could not write the FFmpeg output: {e}"));
                }
            }
        }
    }
}

/// 上限を超えるなら古いものを送ってから書く。
fn write_rotating(dir: &Path, open: &mut Option<(File, u64)>, bytes: &[u8]) -> io::Result<()> {
    if open.is_none() {
        let path = dir.join(ffmpeg_log_name(0));
        let f = open_append(&path)?;
        let size = f.metadata()?.len();
        *open = Some((f, size));
    }
    let (_, size) = open.as_ref().expect("opened above");
    if *size > 0 && size + bytes.len() as u64 > FFMPEG_LOG_BYTES {
        *open = None;
        rotate(dir)?;
        let f = open_append(&dir.join(ffmpeg_log_name(0)))?;
        *open = Some((f, 0));
    }
    let (f, size) = open.as_mut().expect("opened above");
    f.write_all(bytes)?;
    *size += bytes.len() as u64;
    Ok(())
}

/// いちばん古いものを消し、ほかを 1 つずつ古い名前にする。
fn rotate(dir: &Path) -> io::Result<()> {
    let oldest = dir.join(ffmpeg_log_name(FFMPEG_LOG_FILES - 1));
    match std::fs::remove_file(&oldest) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    for i in (0..FFMPEG_LOG_FILES - 1).rev() {
        let from = dir.join(ffmpeg_log_name(i));
        match std::fs::rename(&from, dir.join(ffmpeg_log_name(i + 1))) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use livecarrier_core::log::{read_events, What};

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("livecarrier-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn events_go_to_the_file_of_their_japan_day() {
        let dir = temp("days");
        // 日本時間 12 月 4 日 23:59:59 と 12 月 5 日 0:00:01
        let late = 1_796_396_399_000;
        let e = |at_ms| Event {
            at_ms,
            output: None,
            what: What::SessionStopped,
            seconds: None,
        };
        append_events(&dir, &[e(late), e(late + 2000)]).unwrap();
        append_events(&dir, &[e(late + 3000)]).unwrap();
        let day4 = std::fs::read_to_string(dir.join("events-2026-12-04.jsonl")).unwrap();
        let day5 = std::fs::read_to_string(dir.join("events-2026-12-05.jsonl")).unwrap();
        assert_eq!(read_events(&day4).events, [e(late)]);
        assert_eq!(read_events(&day5).events, [e(late + 2000), e(late + 3000)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_ffmpeg_output_is_capped_and_the_oldest_goes_first() {
        let dir = temp("rotate");
        let mut open = None;
        let line = vec![b'x'; (FFMPEG_LOG_BYTES / 3) as usize];
        // 3 行で 1 ファイル。5 ファイルを超えるまで書く
        for i in 0..(3 * FFMPEG_LOG_FILES + 2) {
            let mut l = line.clone();
            l[0] = b'a' + i as u8;
            write_rotating(&dir, &mut open, &l).unwrap();
        }
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "ffmpeg.1.log",
                "ffmpeg.2.log",
                "ffmpeg.3.log",
                "ffmpeg.4.log",
                "ffmpeg.log"
            ]
        );
        let total: u64 = names
            .iter()
            .map(|n| std::fs::metadata(dir.join(n)).unwrap().len())
            .sum();
        assert!(total <= FFMPEG_LOG_BYTES * FFMPEG_LOG_FILES as u64);
        // いちばん古い行（a〜c）は消え、いま書いているファイルに最後の行がある
        let newest = std::fs::read(dir.join("ffmpeg.log")).unwrap();
        assert_eq!(newest[0], b'a' + (3 * FFMPEG_LOG_FILES) as u8);
        let oldest = std::fs::read(dir.join("ffmpeg.4.log")).unwrap();
        assert_eq!(oldest[0], b'd');
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
