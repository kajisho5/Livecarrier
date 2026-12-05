//! 配信キーの保管（#10、設計書 10.1）。
//!
//! キーは OS の鍵の保管場所（Windows の資格情報マネージャー、macOS のキーチェーン）に置き、
//! 保存・読み出し・削除はこの送出役だけが行う。窓は保存するときだけキーを渡し、送出役はキーを窓へ返さない。
//!
//! - 名前は中核の [`keys`](livecarrier_core::keys) の決まり（サービス名と「現場ファイルの名前/key_ref」）
//! - 鍵の保管場所の失敗の文（OS の文）は、記録にも窓にも出さない。値を含みうるため。
//!   失敗は [`KeyProblem`] の種類だけにする
//! - macOS は署名したアプリの keychain（ログインのキーチェーン）を使う。
//!   書いたアプリ（送出役）だけが、確かめなしに読める

use livecarrier_core::ipc::{KeyProblem, Moved, Request, Response};
use livecarrier_core::keys::{account, SERVICE};
use livecarrier_core::redact::StreamKey;

/// 配信キーの在りか。窓とのつながりごとの処理からも使うので、`Sync` にする。
pub trait KeySource: Send + Sync {
    /// キー。入っていなければ `None`。
    fn read(&self, profile_name: &str, key_ref: &str) -> Result<Option<StreamKey>, KeyProblem>;
    /// キーを保存する。同じ名前があれば置き換える。
    fn save(&self, profile_name: &str, key_ref: &str, key: &StreamKey) -> Result<(), KeyProblem>;
    /// キーを消す。消す前に入っていたかを返す。
    fn delete(&self, profile_name: &str, key_ref: &str) -> Result<bool, KeyProblem>;
}

/// keyring-core の失敗を、種類だけにする。中身（OS の文、読めなかった値）は捨てる。
fn problem(e: keyring_core::Error) -> KeyProblem {
    use keyring_core::Error as E;
    match e {
        E::NoStorageAccess(_) => KeyProblem::NoAccess,
        E::BadEncoding(_) | E::BadDataFormat(..) => KeyProblem::Unreadable,
        E::TooLong(what, _) if what.starts_with("password") || what.starts_with("secret") => {
            KeyProblem::KeyTooLong
        }
        E::TooLong(..) | E::Invalid(..) => KeyProblem::NameRejected,
        _ => KeyProblem::StoreFailed,
    }
}

/// keyring-core の鍵の保管場所。
pub struct Store {
    store: std::sync::Arc<keyring_core::CredentialStore>,
}

impl Store {
    pub fn new(store: std::sync::Arc<keyring_core::CredentialStore>) -> Self {
        Self { store }
    }

    fn entry(&self, profile_name: &str, key_ref: &str) -> Result<keyring_core::Entry, KeyProblem> {
        keyring_core::Entry::new_in_store(&self.store, SERVICE, &account(profile_name, key_ref))
            .map_err(problem)
    }
}

impl KeySource for Store {
    fn read(&self, profile_name: &str, key_ref: &str) -> Result<Option<StreamKey>, KeyProblem> {
        match self.entry(profile_name, key_ref)?.get_password() {
            // 保存のときに確かめているので、読めないのは外から書き換えられたとき
            Ok(text) => StreamKey::new(text).map(Some).ok_or(KeyProblem::Unreadable),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(problem(e)),
        }
    }

    fn save(&self, profile_name: &str, key_ref: &str, key: &StreamKey) -> Result<(), KeyProblem> {
        self.entry(profile_name, key_ref)?
            .set_password(key.for_key_store())
            .map_err(problem)
    }

    fn delete(&self, profile_name: &str, key_ref: &str) -> Result<bool, KeyProblem> {
        match self.entry(profile_name, key_ref)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(e) => Err(problem(e)),
        }
    }
}

/// この OS の鍵の保管場所。開けなければ、その理由。
pub fn os_store() -> Result<Store, KeyProblem> {
    #[cfg(target_os = "macos")]
    {
        let s = apple_native_keyring_store::keychain::Store::new().map_err(problem)?;
        Ok(Store::new(s))
    }
    #[cfg(windows)]
    {
        let s = windows_native_keyring_store::Store::new().map_err(problem)?;
        Ok(Store::new(s))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err(KeyProblem::NoStore)
    }
}

/// 鍵の保管場所を開けなかったときの在りか。どの頼みにも、開けなかった理由を答える。
pub struct Unavailable(pub KeyProblem);

impl KeySource for Unavailable {
    fn read(&self, _: &str, _: &str) -> Result<Option<StreamKey>, KeyProblem> {
        Err(self.0)
    }
    fn save(&self, _: &str, _: &str, _: &StreamKey) -> Result<(), KeyProblem> {
        Err(self.0)
    }
    fn delete(&self, _: &str, _: &str) -> Result<bool, KeyProblem> {
        Err(self.0)
    }
}

/// 自動確認だけで使う在りか。環境変数 `LIVECARRIER_TEST_KEY` の値を、どの配信先にも使う。
/// 保存と削除はしない（鍵の保管場所に触らない）。
#[cfg(feature = "test-keys")]
pub struct TestKeys;

#[cfg(feature = "test-keys")]
impl KeySource for TestKeys {
    fn read(&self, _: &str, _: &str) -> Result<Option<StreamKey>, KeyProblem> {
        Ok(std::env::var("LIVECARRIER_TEST_KEY")
            .ok()
            .and_then(StreamKey::new))
    }
    fn save(&self, _: &str, _: &str, _: &StreamKey) -> Result<(), KeyProblem> {
        Err(KeyProblem::NoStore)
    }
    fn delete(&self, _: &str, _: &str) -> Result<bool, KeyProblem> {
        Err(KeyProblem::NoStore)
    }
}

/// 鍵の保管場所への頼みに答える。ほかの頼みは、そのまま返す（頼みは大きいので箱に入れて返す）。
///
/// 送出役の処理の流れ（FFmpeg の見張り）とは別に、窓とのつながりごとの処理で呼ぶ。
pub fn answer(source: &dyn KeySource, request: Request) -> Result<Response, Box<Request>> {
    let response = match request {
        Request::SaveKey {
            profile_name,
            key_ref,
            key,
        } => match source.save(&profile_name, &key_ref, &key) {
            Ok(()) => {
                log(format_args!("saved the stream key {key_ref}"));
                Response::KeySaved {}
            }
            Err(problem) => failed("save", &key_ref, problem),
        },
        Request::DeleteKey {
            profile_name,
            key_ref,
        } => match source.delete(&profile_name, &key_ref) {
            Ok(existed) => {
                log(format_args!("deleted the stream key {key_ref}"));
                Response::KeyDeleted { existed }
            }
            Err(problem) => failed("delete", &key_ref, problem),
        },
        Request::KeyState {
            profile_name,
            key_ref,
        } => match source.read(&profile_name, &key_ref) {
            Ok(k) => Response::KeyState {
                present: k.is_some(),
            },
            Err(problem) => failed("read", &key_ref, problem),
        },
        Request::MoveKey {
            from_profile,
            to_profile,
            key_ref,
        } => match (
            source.read(&from_profile, &key_ref),
            source.read(&to_profile, &key_ref),
        ) {
            (Ok(None), Ok(_)) => Response::KeyMoved {
                result: Moved::NoKey,
            },
            // 新しい名前の下にあるのは、ほかの現場のキー。上書きしない
            (Ok(Some(_)), Ok(Some(_))) => Response::KeyMoved {
                result: Moved::AlreadyThere,
            },
            // 新しい名前に保存できてから、古い名前のものを消す（途中で失敗してもキーを失わない）
            (Ok(Some(key)), Ok(None)) => match source.save(&to_profile, &key_ref, &key) {
                Ok(()) => match source.delete(&from_profile, &key_ref) {
                    Ok(_) => {
                        log(format_args!("moved the stream key {key_ref}"));
                        Response::KeyMoved {
                            result: Moved::Moved,
                        }
                    }
                    Err(problem) => failed("delete the old", &key_ref, problem),
                },
                Err(problem) => failed("save the moved", &key_ref, problem),
            },
            (Err(problem), _) | (_, Err(problem)) => failed("read", &key_ref, problem),
        },
        other => return Err(Box::new(other)),
    };
    Ok(response)
}

fn failed(what: &str, key_ref: &str, problem: KeyProblem) -> Response {
    log(format_args!(
        "could not {what} the stream key {key_ref}: {problem:?}"
    ));
    Response::KeyFailed { problem }
}

fn log(message: impl std::fmt::Display) {
    eprintln!("livecarrier-sender: {message}");
}

/// この組み立てで使う在りか。
pub fn source() -> std::sync::Arc<dyn KeySource> {
    #[cfg(feature = "test-keys")]
    {
        std::sync::Arc::new(TestKeys)
    }
    #[cfg(not(feature = "test-keys"))]
    {
        match os_store() {
            Ok(s) => std::sync::Arc::new(s),
            Err(p) => std::sync::Arc::new(Unavailable(p)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock() -> Store {
        Store::new(keyring_core::mock::Store::new().unwrap())
    }

    fn key(text: &str) -> StreamKey {
        StreamKey::new(text.to_owned()).unwrap()
    }

    #[test]
    fn save_read_and_delete() {
        let s = mock();
        assert_eq!(s.read("サンプル会場A", "main"), Ok(None));
        s.save("サンプル会場A", "main", &key("example-key-0001"))
            .unwrap();
        assert_eq!(
            s.read("サンプル会場A", "main"),
            Ok(Some(key("example-key-0001")))
        );
        // 置き換える
        s.save("サンプル会場A", "main", &key("example-key-0002"))
            .unwrap();
        assert_eq!(
            s.read("サンプル会場A", "main"),
            Ok(Some(key("example-key-0002")))
        );
        assert_eq!(s.delete("サンプル会場A", "main"), Ok(true));
        assert_eq!(s.read("サンプル会場A", "main"), Ok(None));
        assert_eq!(s.delete("サンプル会場A", "main"), Ok(false));
    }

    #[test]
    fn names_are_kept_apart() {
        let s = mock();
        s.save("a/b", "c", &key("example-key-ab")).unwrap();
        s.save("a", "b/c", &key("example-key-bc")).unwrap();
        assert_eq!(s.read("a/b", "c"), Ok(Some(key("example-key-ab"))));
        assert_eq!(s.read("a", "b/c"), Ok(Some(key("example-key-bc"))));
    }

    #[test]
    fn a_value_written_from_outside_that_is_not_a_key_is_unreadable() {
        let store = keyring_core::mock::Store::new().unwrap();
        let s = Store::new(store.clone());
        let raw = keyring_core::Entry::new_in_store(
            &(store as std::sync::Arc<keyring_core::CredentialStore>),
            SERVICE,
            &account("サンプル会場A", "main"),
        )
        .unwrap();
        raw.set_password("has a space").unwrap();
        assert_eq!(s.read("サンプル会場A", "main"), Err(KeyProblem::Unreadable));
    }

    #[test]
    fn store_problems_are_only_kinds() {
        use keyring_core::Error as E;
        assert_eq!(
            problem(E::BadEncoding(b"secret".to_vec())),
            KeyProblem::Unreadable
        );
        assert_eq!(
            problem(E::TooLong("user".into(), 513)),
            KeyProblem::NameRejected
        );
        assert_eq!(
            problem(E::TooLong("password encoded as UTF-16".into(), 2560)),
            KeyProblem::KeyTooLong
        );
        assert_eq!(problem(E::NoDefaultStore), KeyProblem::StoreFailed);
    }

    #[test]
    fn a_key_moves_to_the_new_venue_name_without_passing_through_the_window() {
        let s = mock();
        s.save("サンプル会場A", "main", &key("example-key-0001"))
            .unwrap();
        let mv = |from: &str, to: &str| Request::MoveKey {
            from_profile: from.into(),
            to_profile: to.into(),
            key_ref: "main".into(),
        };
        let r = answer(&s, mv("サンプル会場A", "サンプル会場A 夜の部")).unwrap();
        assert_eq!(
            r,
            Response::KeyMoved {
                result: Moved::Moved
            }
        );
        assert_eq!(s.read("サンプル会場A", "main"), Ok(None));
        assert_eq!(
            s.read("サンプル会場A 夜の部", "main"),
            Ok(Some(key("example-key-0001")))
        );
        // 入っていなければ何もしない
        let r = answer(&s, mv("サンプル会場A", "サンプル会場B")).unwrap();
        assert_eq!(
            r,
            Response::KeyMoved {
                result: Moved::NoKey
            }
        );
        assert_eq!(s.read("サンプル会場B", "main"), Ok(None));
        // 新しい名前の下にほかの現場のキーがあれば、どちらも動かさない
        s.save("サンプル会場B", "main", &key("example-key-0002"))
            .unwrap();
        let r = answer(&s, mv("サンプル会場A 夜の部", "サンプル会場B")).unwrap();
        assert_eq!(
            r,
            Response::KeyMoved {
                result: Moved::AlreadyThere
            }
        );
        assert_eq!(
            s.read("サンプル会場B", "main"),
            Ok(Some(key("example-key-0002")))
        );
        assert_eq!(
            s.read("サンプル会場A 夜の部", "main"),
            Ok(Some(key("example-key-0001")))
        );
        // キーは答えに入らない
        assert!(!format!("{r:?}").contains("example-key"));
    }
}
