//! 配信キーの読み出し（#43）。キーは送出役が読み、窓とのあいだでは渡さない。

use livecarrier_core::redact::StreamKey;

/// 配信キーの在りか。
pub trait KeySource: Send {
    /// 現場ファイルの `key_ref` に対応するキー。入っていなければ `None`。
    fn key(&self, key_ref: &str) -> Option<StreamKey>;
}

/// OS の鍵の保管場所（Windows の資格情報マネージャー、macOS のキーチェーン）。
///
/// 読み書きは #10 で作る。それまでは何も読めないので、どの配信先も「キーが入っていない」として始めない。
/// 自動確認用の組み立て（test-keys）には入れない。
#[cfg(not(feature = "test-keys"))]
pub struct Keychain;

#[cfg(not(feature = "test-keys"))]
impl KeySource for Keychain {
    fn key(&self, _key_ref: &str) -> Option<StreamKey> {
        None
    }
}

/// 自動確認だけで使う在りか。環境変数 `LIVECARRIER_TEST_KEY` の値を、どの配信先にも使う。
#[cfg(feature = "test-keys")]
pub struct TestKeys;

#[cfg(feature = "test-keys")]
impl KeySource for TestKeys {
    fn key(&self, _key_ref: &str) -> Option<StreamKey> {
        StreamKey::new(std::env::var("LIVECARRIER_TEST_KEY").ok()?)
    }
}

/// この組み立てで使う在りか。
pub fn source() -> Box<dyn KeySource> {
    #[cfg(feature = "test-keys")]
    {
        Box::new(TestKeys)
    }
    #[cfg(not(feature = "test-keys"))]
    {
        Box::new(Keychain)
    }
}
