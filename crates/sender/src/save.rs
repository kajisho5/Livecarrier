//! 現場ファイルを安全に保存する（#47、設計書 6章）。
//!
//! 保存の途中で PC やアプリが落ちても、元の名前のファイルは「前の中身」か「新しい中身」のどちらかで、
//! 書きかけにはならないようにする。
//!
//! 1. 同じフォルダの一時ファイルに新しい中身を書き、ディスクまで書き出す（`File::sync_all`）
//! 2. 元のファイルがあれば、その中身を `<名前>.previous.<拡張子>` に同じやり方で残す（1つ前だけ）
//! 3. 一時ファイルを元の名前に置き換える（`std::fs::rename`。1回の呼び出しで置き換える）
//!
//! 根拠（2026-12-04 に確かめた）
//! - Windows：Microsoft は、文書のようなファイルを丸ごと書き直すときは「新しいファイルに書いてから元と置き換える」
//!   やり方を勧めている（https://learn.microsoft.com/windows/win32/fileio/deprecation-of-txf ）。
//!   Rust の `rename` は Windows では `MoveFileExW` に `MOVEFILE_REPLACE_EXISTING` を渡して1回で置き換える
//!   （https://doc.rust-lang.org/std/fs/fn.rename.html 、標準ライブラリの `library/std/src/sys/fs/windows.rs`）。
//!   ただし、置き換えが途中で止まらないことを Microsoft の文書は言い切っていない。保存を途中で止める試験を
//!   Windows でも動かして確かめる
//! - macOS：`rename(2)` は「途中でシステムが落ちても、新しい名前のファイルは必ず存在する」と保証している
//!   （https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/rename.2.html ）。
//!   Rust の `sync_all` は Apple の OS では `fcntl(F_FULLFSYNC)` を使い、ディスクの中の一時置き場まで書き出す
//!   （標準ライブラリの `library/std/src/sys/fs/unix.rs`）
//! - フォルダそのものはディスクへ書き出さない。電源が切れた直後には、前の中身に戻っていることがある（推測。書きかけにはならない見込み）

use livecarrier_core::profile::{self, Profile};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// 保存の途中の区切り。試験で、ここで処理を止める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// 一時ファイルに半分まで書いた。
    TempHalfWritten,
    /// 一時ファイルに書き終え、ディスクまで書き出した。
    TempWritten,
    /// 1つ前の中身を残し終えた。
    PreviousKept,
    /// 元の名前に置き換えた。
    Replaced,
}

/// 現場ファイルを保存する。書く中身は `profile::write` の結果だけ（配信キーは型にないので入らない）。
pub fn save(path: &Path, venue: &Profile) -> io::Result<()> {
    save_with(path, &profile::write(venue), |_| {})
}

/// 1つ前の中身を残すファイルの名前（`サンプル会場A.json` なら `サンプル会場A.previous.json`）。
pub fn previous_path(path: &Path) -> PathBuf {
    let mut name = path.file_stem().map(OsString::from).unwrap_or_default();
    name.push(".previous");
    if let Some(ext) = path.extension() {
        name.push(".");
        name.push(ext);
    }
    path.with_file_name(name)
}

/// 同じフォルダの一時ファイルの名前。前に落ちて残っていても、次の保存で上書きする。
fn temp_path(path: &Path, what: &str) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".livecarrier-{what}"));
    path.with_file_name(name)
}

/// 書いて、ディスクまで書き出す。`at` は半分まで書いたところで呼ぶ。
fn write_synced(path: &Path, bytes: &[u8], mut at: impl FnMut()) -> io::Result<()> {
    let mut f = File::create(path)?;
    let (first, rest) = bytes.split_at(bytes.len() / 2);
    f.write_all(first)?;
    f.flush()?;
    at();
    f.write_all(rest)?;
    f.sync_all()
}

pub(crate) fn save_with(path: &Path, text: &str, mut at: impl FnMut(Step)) -> io::Result<()> {
    let new = temp_path(path, "new");
    let result = (|| {
        write_synced(&new, text.as_bytes(), || at(Step::TempHalfWritten))?;
        at(Step::TempWritten);
        match fs::read(path) {
            Ok(old) => {
                let kept = temp_path(path, "previous");
                write_synced(&kept, &old, || {})?;
                fs::rename(&kept, previous_path(path))?;
                at(Step::PreviousKept);
            }
            // 初めて保存するとき
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        fs::rename(&new, path)?;
        at(Step::Replaced);
        Ok(())
    })();
    if result.is_err() {
        // 置き換えられなかった一時ファイルは片付ける。片付けられなくても、元のファイルには触れていない
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use livecarrier_core::edit::starter;
    use std::process::Command;

    const CHILD_DIR: &str = "LIVECARRIER_SAVE_TEST_DIR";
    const CHILD_STOP: &str = "LIVECARRIER_SAVE_TEST_STOP";

    fn old() -> String {
        profile::write(&starter("サンプル会場A"))
    }

    fn new() -> String {
        let mut p = starter("サンプル会場A 夜の部");
        p.video.bitrate_kbps = 4500;
        profile::write(&p)
    }

    fn file(dir: &Path) -> PathBuf {
        dir.join("サンプル会場A.json")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("livecarrier-save-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 親の試験が別の処理として起動する。決めた区切りで処理を止める（後片付けをせずに落ちる）。
    #[test]
    fn child_that_saves_and_stops() {
        let (Ok(dir), Ok(stop)) = (std::env::var(CHILD_DIR), std::env::var(CHILD_STOP)) else {
            return; // ふつうの試験としては何もしない
        };
        let path = file(Path::new(&dir));
        let _ = save_with(&path, &new(), |step| {
            if format!("{step:?}") == stop {
                std::process::abort();
            }
        });
        // 止める区切りまで来なかった
        std::process::exit(3);
    }

    #[test]
    fn a_save_stopped_at_any_point_leaves_a_readable_venue_file() {
        let steps = [
            (Step::TempHalfWritten, false),
            (Step::TempWritten, false),
            (Step::PreviousKept, false),
            (Step::Replaced, true),
        ];
        for (step, done) in steps {
            for first_save in [true, false] {
                if first_save && step == Step::PreviousKept {
                    continue; // 初めての保存では、残す中身がない
                }
                let dir = temp_dir(&format!("{step:?}-{first_save}"));
                let path = file(&dir);
                if !first_save {
                    fs::write(&path, old()).unwrap();
                }
                let status = Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "save::tests::child_that_saves_and_stops",
                        "--test-threads=1",
                    ])
                    .env(CHILD_DIR, &dir)
                    .env(CHILD_STOP, format!("{step:?}"))
                    .output()
                    .unwrap()
                    .status;
                assert!(!status.success(), "{step:?}: the child was not stopped");
                assert_ne!(
                    status.code(),
                    Some(3),
                    "{step:?}: the child never reached the step"
                );

                let now = fs::read_to_string(&path);
                match (done, first_save) {
                    (true, _) => assert_eq!(now.as_deref().ok(), Some(new().as_str()), "{step:?}"),
                    (false, true) => assert!(now.is_err(), "{step:?}: a half file appeared"),
                    (false, false) => {
                        assert_eq!(now.as_deref().ok(), Some(old().as_str()), "{step:?}")
                    }
                }
                if let Ok(text) = &now {
                    assert!(
                        profile::read(text).is_ok(),
                        "{step:?}: the venue file cannot be read"
                    );
                }
                // 次の保存は、残った一時ファイルがあっても通る
                save_with(&path, &new(), |_| {}).unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), new());
                fs::remove_dir_all(&dir).unwrap();
            }
        }
    }

    #[test]
    fn the_one_before_is_kept_and_only_one() {
        let dir = temp_dir("previous");
        let path = file(&dir);
        save(&path, &starter("サンプル会場A")).unwrap();
        assert!(!previous_path(&path).exists());
        save_with(&path, &new(), |_| {}).unwrap();
        assert_eq!(fs::read_to_string(previous_path(&path)).unwrap(), old());
        let mut third = starter("サンプル会場B");
        third.audio.channels = 1;
        save(&path, &third).unwrap();
        // 1つ前（2回目の中身）だけが残る
        assert_eq!(fs::read_to_string(previous_path(&path)).unwrap(), new());
        assert_eq!(
            profile::read(&fs::read_to_string(&path).unwrap()),
            Ok(third)
        );
        // 一時ファイルは残らない
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_stay_in_the_same_folder() {
        let p = Path::new("venues").join("サンプル会場A.json");
        assert_eq!(
            previous_path(&p),
            Path::new("venues").join("サンプル会場A.previous.json")
        );
        assert_eq!(
            temp_path(&p, "new"),
            Path::new("venues").join(".サンプル会場A.json.livecarrier-new")
        );
        assert_eq!(
            previous_path(Path::new("venue")),
            Path::new("venue.previous")
        );
    }
}
