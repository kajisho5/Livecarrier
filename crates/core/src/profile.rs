//! 現場ファイル（設計書 6章）の読み書きと検査。
//!
//! - 読むときは、だめな点を最初の1つで止めずにすべて集め、「どの項目が、なぜだめか」の一覧で返す。
//! - 足りない項目を既定値で埋めない。知らない項目があるファイルも読まない（書き直すと消えてしまい、同じ意味にならないため）。
//! - 配信キーは型に持たない。`key_ref` の名前だけを持つ。キーを書けそうな項目や URL は拒否する。
//! - 二重化（`pair`）の中身は #17 で決めた。`role` が `backup-standby` なら `pair` が要る（#18）。
//!
//! 理由の一覧には、ファイルに書かれた値を入れない。URL にキーが紛れていても、エラー文から漏れないようにするため。

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// 読める現場ファイルの形の番号。
pub const FORMAT: u64 = 1;

/// 1つの現場の設定。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    pub name: String,
    pub role: Role,
    pub input: Input,
    pub video: Video,
    pub audio: Audio,
    pub outputs: Vec<Output>,
    pub monitor: Monitor,
    /// PC2台の二重化（7.6）。使わない現場では書かない。待機のバックアップには要る。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<Pair>,
}

/// この PC の役割（設計書 6章・7.6）。二重化の知らせ（[`crate::pair::Notice`]）にも書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    #[serde(rename = "main")]
    Main,
    /// 常時送出のバックアップ。
    #[serde(rename = "backup-hot")]
    BackupHot,
    /// 待機のバックアップ。
    #[serde(rename = "backup-standby")]
    BackupStandby,
}

impl Role {
    const NAMES: &'static [&'static str] = &["main", "backup-hot", "backup-standby"];

    fn parse(s: &str) -> Option<Self> {
        match s {
            "main" => Some(Self::Main),
            "backup-hot" => Some(Self::BackupHot),
            "backup-standby" => Some(Self::BackupStandby),
            _ => None,
        }
    }
}

/// 入力（設計書 3章：キャプチャ機器、テスト信号）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Input {
    /// キャプチャ機器。映像と音声の機器の名前。
    Device { video: String, audio: String },
    /// テスト信号。
    Test,
}

impl Input {
    const KINDS: &'static [&'static str] = &["device", "test"];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    pub bitrate_kbps: u32,
    /// キーフレームの間隔（整数の秒）。
    pub keyframe_sec: u32,
    /// 入力の向き（#40）。回すと、`width`×`height` の入力を縦横を入れ替えて送る。ファイルに無ければ回さない。
    pub rotate: Rotate,
}

impl Video {
    /// 送る映像の幅と高さ。回すときは入力の幅と高さを入れ替える（1920×1080 → 1080×1920）。
    pub fn sent_size(&self) -> (u32, u32) {
        match self.rotate {
            Rotate::None => (self.width, self.height),
            Rotate::Clockwise | Rotate::Counterclockwise => (self.height, self.width),
        }
    }
}

/// 入力の向き（#40、設計書 7.8）。カメラを横に倒して撮った映像を、圧縮の前に 90° 回して縦長にする。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotate {
    /// 回さない。
    #[default]
    None,
    /// 時計回りに 90°。
    Clockwise,
    /// 反時計回りに 90°。
    Counterclockwise,
}

impl Rotate {
    const NAMES: &'static [&'static str] = &["none", "clockwise", "counterclockwise"];

    /// 現場ファイルに書く名前から読む。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "none" => Some(Self::None),
            "clockwise" => Some(Self::Clockwise),
            "counterclockwise" => Some(Self::Counterclockwise),
            _ => None,
        }
    }

    /// 現場ファイルに書く名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Clockwise => "clockwise",
            Self::Counterclockwise => "counterclockwise",
        }
    }
}

/// コマの速さ。分数のまま持つ（`60000/1001` を 59.94 に丸めない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Fps {
    /// `"60000/1001"` か `"30"` の形。分子・分母とも 1 以上の整数。
    pub fn parse(s: &str) -> Option<Self> {
        let (num, den) = match s.split_once('/') {
            Some((n, d)) => (n, d),
            None => (s, "1"),
        };
        let num = parse_positive_digits(num)?;
        let den = parse_positive_digits(den)?;
        Some(Self { num, den })
    }
}

impl fmt::Display for Fps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl Serialize for Fps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// 数字だけで書かれた 1 以上の整数（u32 に収まるもの）。
fn parse_positive_digits(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match s.parse::<u32>() {
        Ok(n) if n > 0 => Some(n),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Audio {
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub channels: u32,
}

/// 配信先。配信キーは持たない（`key_ref` は鍵の保管場所での名前）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Output {
    pub id: String,
    pub slot: Slot,
    pub label: String,
    pub protocol: Protocol,
    pub url: String,
    pub key_ref: String,
    pub enabled: bool,
    /// 戻りの映像の URL。未設定なら `None`（ファイルでは `null`）。
    pub return_url: Option<String>,
}

/// 配信先の受け口の種類（画面の見本 L6 の Main／Backup／Extra）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Main,
    Backup,
    Extra,
}

impl Slot {
    const NAMES: &'static [&'static str] = &["main", "backup", "extra"];

    fn parse(s: &str) -> Option<Self> {
        match s {
            "main" => Some(Self::Main),
            "backup" => Some(Self::Backup),
            "extra" => Some(Self::Extra),
            _ => None,
        }
    }
}

/// 送り方（設計書 3章：RTMP、RTMPS、SRT）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Srt,
    Rtmps,
    Rtmp,
}

impl Protocol {
    const NAMES: &'static [&'static str] = &["srt", "rtmps", "rtmp"];

    fn parse(s: &str) -> Option<Self> {
        match s {
            "srt" => Some(Self::Srt),
            "rtmps" => Some(Self::Rtmps),
            "rtmp" => Some(Self::Rtmp),
            _ => None,
        }
    }

    /// URL の頭に来る名前。
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Rtmps => "rtmps",
            Self::Rtmp => "rtmp",
        }
    }
}

/// 戻りの映像に使える URL の頭（設計書 8.2：HLS、SRT、RTMP）。
const RETURN_SCHEMES: &[&str] = &["http", "https", "srt", "rtmp"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Monitor {
    pub silence_sec: u32,
    pub freeze_sec: u32,
    pub black_sec: u32,
    #[serde(serialize_with = "whole_as_integer")]
    pub audio_target_lufs: f64,
    pub alarm_sound: bool,
    /// 戻りを見る配信先の `id`（#16）。書いていなければ、使う配信先のうち戻りの URL がある最初のもの。
    /// 選んだ配信先を使わない・戻りの URL がないときは、ほかの配信先に替えずに「未設定」とする（[`crate::detect::target`]）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch: Option<String>,
}

/// 二重化（設計書 7.6、#17）。合言葉は配信キーと同じく鍵の保管場所に置き、ここには書かない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pair {
    /// 相手の PC のアドレスとポート（`192.168.10.20:47100`）。LAN の中の IP アドレスだけ（名前は引かない）。
    pub peer: String,
    /// この PC が知らせを受け取るポート。
    pub port: u16,
    /// 知らせがこの秒数届かなければ、引き継ぐ理由とする。
    pub lost_sec: u32,
    /// メインのどの配信先も送れていない状態がこの秒数続けば、引き継ぐ理由とする。
    pub failing_sec: u32,
    /// 戻りの映像で確かめられないとき（戻りの URL がない、分からない）に引き継ぐか。
    pub without_return: WithoutReturn,
}

/// 戻りの映像で確かめられないときの動き（設計書 7.6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WithoutReturn {
    /// 引き継ぐ（LAN だけが切れていると、2台が同じキーへ送ることがある）。
    #[serde(rename = "take_over")]
    TakeOver,
    /// 引き継がない（人が開始する）。
    #[serde(rename = "stay")]
    Stay,
}

impl WithoutReturn {
    const NAMES: &'static [&'static str] = &["take_over", "stay"];

    fn parse(s: &str) -> Option<Self> {
        match s {
            "take_over" => Some(Self::TakeOver),
            "stay" => Some(Self::Stay),
            _ => None,
        }
    }
}

/// 小数のない数は整数で書く（`-24` を `-24.0` に書き換えない）。
fn whole_as_integer<S: Serializer>(v: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    // i32 の範囲なら f64 で正確に表せるので、整数にしても値は変わらない。
    if v.fract() == 0.0 && *v >= f64::from(i32::MIN) && *v <= f64::from(i32::MAX) {
        serializer.serialize_i64(*v as i64)
    } else {
        serializer.serialize_f64(*v)
    }
}

/// 読めなかった理由の1つ。`path` は項目の場所（例：`outputs[1].url`。ファイル全体なら空）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub kind: ProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProblemKind {
    /// JSON として読めない。位置は1から数える。
    NotJson { line: usize, column: usize },
    /// `format` が読める番号（[`FORMAT`]）ではない。ほかの項目は読まない。
    UnknownFormat,
    /// 必要な項目がない。
    Missing,
    /// 同じ項目が2回書かれている。どちらが正しいか決められない。
    Duplicate,
    /// 知らない項目。
    Unknown,
    /// 配信キーや合言葉を書けそうな項目。現場ファイルには書かない。
    SecretNotAllowed,
    /// 値の種類が違う。
    WrongType { expected: Expected },
    /// 空の文字列。
    Empty,
    /// 0 以下の数。
    NotPositive,
    /// 大きすぎて扱えない数。
    TooLarge,
    /// 決まった値のどれでもない。
    NotOneOf { allowed: &'static [&'static str] },
    /// `fps` が「整数」か「整数/整数」の形で読めない。
    BadFps,
    /// 配信先の `id` がほかの配信先と同じ。
    DuplicateId,
    /// どの配信先の `id` でもない（`monitor.watch`）。
    NoSuchOutput,
    /// 二重化の合言葉の名前（`@pair`）と同じ `key_ref`（#18）。
    ReservedKeyRef,
    /// URL の形になっていない。
    BadUrl,
    /// URL の頭が `protocol` と食い違う。
    SchemeMismatch { expected: &'static str },
    /// 戻りの URL の頭が使えるもの（http、https、srt、rtmp）ではない。
    ReturnSchemeNotAllowed,
    /// SRT の URL にポートがない。
    PortRequired,
    /// ポートが 1〜65535 の数ではない。
    BadPort,
    /// URL に配信キーや合言葉を書ける形（`user:pass@`、`streamid`、`passphrase`）がある。キーは鍵の保管場所へ。
    SecretInUrl,
    /// 二重化の相手が「IP アドレス:ポート」の形で書かれていない（名前は引かない）。
    BadPeer,
    /// 二重化の相手が LAN の中のアドレスではない。
    NotLan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Expected {
    Object,
    Array,
    String,
    StringOrNull,
    Integer,
    Number,
    Bool,
}

/// 現場ファイルを読む。だめな点があれば、すべてを一覧で返す。
pub fn read(text: &str) -> Result<Profile, Vec<Problem>> {
    let json: Json = match serde_json::from_str(text) {
        Ok(json) => json,
        Err(e) => {
            return Err(vec![Problem {
                path: String::new(),
                kind: ProblemKind::NotJson {
                    line: e.line(),
                    column: e.column(),
                },
            }])
        }
    };
    let mut r = Reader::default();
    let profile = r.profile(&json);
    match profile {
        Some(p) if r.problems.is_empty() => Ok(p),
        _ => {
            debug_assert!(!r.problems.is_empty(), "読めなかったのに理由がない");
            Err(r.problems)
        }
    }
}

/// 二重化の項目（`pair` の中身）だけを読む（#17）。理由の場所は `pair.` から始まる。
pub fn read_pair(text: &str) -> Result<Pair, Vec<Problem>> {
    let json: Json = match serde_json::from_str(text) {
        Ok(json) => json,
        Err(e) => {
            return Err(vec![Problem {
                path: String::new(),
                kind: ProblemKind::NotJson {
                    line: e.line(),
                    column: e.column(),
                },
            }])
        }
    };
    let mut r = Reader::default();
    let pair = r.pair("pair", &json);
    match pair {
        Some(p) if r.problems.is_empty() => Ok(p),
        _ => {
            debug_assert!(!r.problems.is_empty(), "読めなかったのに理由がない");
            Err(r.problems)
        }
    }
}

/// 現場ファイルとして書き出す（2つ空けの字下げ、最後に改行）。配信キーは型にないので書かれない。
pub fn write(profile: &Profile) -> String {
    #[derive(Serialize)]
    struct File<'a> {
        format: u64,
        #[serde(flatten)]
        profile: &'a Profile,
    }
    let mut text = serde_json::to_string_pretty(&File {
        format: FORMAT,
        profile,
    })
    .expect("Profile は必ず JSON にできる（数は有限、map の鍵は文字列）");
    text.push('\n');
    text
}

// ---------------------------------------------------------------------------
// 読み取り：まず JSON を「同じ項目が2回あっても残す」形で読み、それから項目ごとに検査する。
// serde_json::Value は同じ項目が2回あると後ろだけを黙って残すため、自前の形で受ける。

#[derive(Debug)]
enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Json;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON の値")
            }
            fn visit_unit<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
                Ok(Json::Bool(v))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
                Ok(Json::Number(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
                Ok(Json::Number(v.into()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Json, E> {
                serde_json::Number::from_f64(v)
                    .map(Json::Number)
                    .ok_or_else(|| E::custom("有限でない数"))
            }
            fn visit_str<E>(self, v: &str) -> Result<Json, E> {
                Ok(Json::String(v.to_owned()))
            }
            fn visit_string<E>(self, v: String) -> Result<Json, E> {
                Ok(Json::String(v))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Json::Array(items))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let mut fields = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Json>()? {
                    fields.push((k, v));
                }
                Ok(Json::Object(fields))
            }
        }
        deserializer.deserialize_any(V)
    }
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// 配信キーや合言葉を書けそうな項目の名前か。`key_ref` は名前だけ、`keyframe` はキーフレームなので除く。
fn looks_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase().replace("keyframe", "");
    n != "key_ref"
        && [
            "key",
            "passphrase",
            "password",
            "secret",
            "streamid",
            "token",
        ]
        .iter()
        .any(|w| n.contains(w))
}

/// 1つの JSON の物（object）の項目。重複と知らない項目は、作るときに一覧へ入れる。
struct Fields<'a> {
    path: String,
    fields: Vec<(&'a str, &'a Json)>,
}

impl<'a> Fields<'a> {
    fn get(&self, name: &str) -> Option<&'a Json> {
        self.fields
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| *v)
    }
}

#[derive(Default)]
struct Reader {
    problems: Vec<Problem>,
}

impl Reader {
    fn problem(&mut self, path: impl Into<String>, kind: ProblemKind) {
        self.problems.push(Problem {
            path: path.into(),
            kind,
        });
    }

    /// `json` が物で、項目が `known` の中だけなら、その項目を返す。
    fn fields<'a>(&mut self, path: &str, json: &'a Json, known: &[&str]) -> Option<Fields<'a>> {
        let Json::Object(items) = json else {
            self.problem(
                path,
                ProblemKind::WrongType {
                    expected: Expected::Object,
                },
            );
            return None;
        };
        let mut fields: Vec<(&str, &Json)> = Vec::new();
        let mut duplicated: Vec<&str> = Vec::new();
        for (k, v) in items {
            let p = join(path, k);
            if fields.iter().any(|(seen, _)| seen == k) {
                if !duplicated.contains(&k.as_str()) {
                    duplicated.push(k);
                    self.problem(p, ProblemKind::Duplicate);
                }
                continue;
            }
            if !known.contains(&k.as_str()) {
                let kind = if looks_secret(k) {
                    ProblemKind::SecretNotAllowed
                } else {
                    ProblemKind::Unknown
                };
                self.problem(p, kind);
            }
            fields.push((k, v));
        }
        Some(Fields {
            path: path.to_owned(),
            fields,
        })
    }

    fn required<'a>(&mut self, f: &Fields<'a>, name: &str) -> Option<(String, &'a Json)> {
        let path = join(&f.path, name);
        match f.get(name) {
            Some(v) => Some((path, v)),
            None => {
                self.problem(path, ProblemKind::Missing);
                None
            }
        }
    }

    fn wrong(&mut self, path: String, expected: Expected) {
        self.problem(path, ProblemKind::WrongType { expected });
    }

    /// 空でない文字列。
    fn text(&mut self, f: &Fields<'_>, name: &str) -> Option<String> {
        let (path, v) = self.required(f, name)?;
        match v {
            Json::String(s) if s.trim().is_empty() => {
                self.problem(path, ProblemKind::Empty);
                None
            }
            Json::String(s) => Some(s.clone()),
            _ => {
                self.wrong(path, Expected::String);
                None
            }
        }
    }

    fn boolean(&mut self, f: &Fields<'_>, name: &str) -> Option<bool> {
        let (path, v) = self.required(f, name)?;
        match v {
            Json::Bool(b) => Some(*b),
            _ => {
                self.wrong(path, Expected::Bool);
                None
            }
        }
    }

    /// 1 以上の整数（u32 に収まるもの）。
    fn positive(&mut self, f: &Fields<'_>, name: &str) -> Option<u32> {
        let (path, v) = self.required(f, name)?;
        let Json::Number(n) = v else {
            self.wrong(path, Expected::Integer);
            return None;
        };
        if let Some(u) = n.as_u64() {
            return match u32::try_from(u) {
                Ok(0) => {
                    self.problem(path, ProblemKind::NotPositive);
                    None
                }
                Ok(u) => Some(u),
                Err(_) => {
                    self.problem(path, ProblemKind::TooLarge);
                    None
                }
            };
        }
        if n.as_i64().is_some() {
            // u64 に入らない整数は負の数だけ。
            self.problem(path, ProblemKind::NotPositive);
        } else {
            self.wrong(path, Expected::Integer);
        }
        None
    }

    fn number(&mut self, f: &Fields<'_>, name: &str) -> Option<f64> {
        let (path, v) = self.required(f, name)?;
        match v {
            Json::Number(n) => n.as_f64(),
            _ => {
                self.wrong(path, Expected::Number);
                None
            }
        }
    }

    /// 決まった値のどれか。
    fn one_of<T>(
        &mut self,
        f: &Fields<'_>,
        name: &str,
        allowed: &'static [&'static str],
        parse: fn(&str) -> Option<T>,
    ) -> Option<T> {
        let (path, v) = self.required(f, name)?;
        let Json::String(s) = v else {
            self.wrong(path, Expected::String);
            return None;
        };
        let parsed = parse(s);
        if parsed.is_none() {
            self.problem(path, ProblemKind::NotOneOf { allowed });
        }
        parsed
    }

    fn profile(&mut self, json: &Json) -> Option<Profile> {
        // format が読めなければ、ほかの項目は見ない（知らない形のファイルを推測で読まない）。
        let Json::Object(items) = json else {
            self.wrong(String::new(), Expected::Object);
            return None;
        };
        let formats: Vec<&Json> = items
            .iter()
            .filter(|(k, _)| k == "format")
            .map(|(_, v)| v)
            .collect();
        match formats.as_slice() {
            [] => {
                self.problem("format", ProblemKind::Missing);
                return None;
            }
            [Json::Number(n)] if n.as_u64() == Some(FORMAT) => {}
            [Json::Number(_)] => {
                self.problem("format", ProblemKind::UnknownFormat);
                return None;
            }
            [_] => {
                self.wrong("format".to_owned(), Expected::Integer);
                return None;
            }
            _ => {
                self.problem("format", ProblemKind::Duplicate);
                return None;
            }
        }

        let f = self.fields(
            "",
            json,
            &[
                "format", "name", "role", "input", "video", "audio", "outputs", "monitor", "pair",
            ],
        )?;
        let name = self.text(&f, "name");
        let role = self.one_of(&f, "role", Role::NAMES, Role::parse);
        let input = self
            .required(&f, "input")
            .and_then(|(p, v)| self.input(&p, v));
        let video = self
            .required(&f, "video")
            .and_then(|(p, v)| self.video(&p, v));
        let audio = self
            .required(&f, "audio")
            .and_then(|(p, v)| self.audio(&p, v));
        let outputs = self
            .required(&f, "outputs")
            .and_then(|(p, v)| self.outputs(&p, v));
        let monitor = self
            .required(&f, "monitor")
            .and_then(|(p, v)| self.monitor(&p, v));
        let pair = match f.get("pair") {
            None => Some(None),
            Some(v) => self.pair("pair", v).map(Some),
        };
        // 待機のバックアップは相手がいないと動けない（引き継ぐ相手を知らない）
        if role == Some(Role::BackupStandby) && pair == Some(None) {
            self.problem("pair", ProblemKind::Missing);
            return None;
        }
        // 戻りを見る配信先は、書いてある配信先のどれか
        if let (
            Some(outputs),
            Some(Monitor {
                watch: Some(id), ..
            }),
        ) = (&outputs, &monitor)
        {
            if !outputs.iter().any(|o| &o.id == id) {
                self.problem("monitor.watch", ProblemKind::NoSuchOutput);
                return None;
            }
        }
        Some(Profile {
            name: name?,
            role: role?,
            input: input?,
            video: video?,
            audio: audio?,
            outputs: outputs?,
            monitor: monitor?,
            pair: pair?,
        })
    }

    fn input(&mut self, path: &str, json: &Json) -> Option<Input> {
        // 先に kind を見て、その種類で使う項目だけを知っている項目とする。
        let kind = match json {
            Json::Object(items) => {
                items
                    .iter()
                    .find(|(k, _)| k == "kind")
                    .and_then(|(_, v)| match v {
                        Json::String(s) => Some(s.as_str()),
                        _ => None,
                    })
            }
            _ => None,
        };
        let known: &[&str] = match kind {
            Some("device") => &["kind", "video", "audio"],
            _ => &["kind"],
        };
        let f = self.fields(path, json, known)?;
        let kind = self.one_of(&f, "kind", Input::KINDS, |s| match s {
            "device" | "test" => Some(s.to_owned()),
            _ => None,
        })?;
        match kind.as_str() {
            "device" => {
                let video = self.text(&f, "video");
                let audio = self.text(&f, "audio");
                Some(Input::Device {
                    video: video?,
                    audio: audio?,
                })
            }
            _ => Some(Input::Test),
        }
    }

    fn video(&mut self, path: &str, json: &Json) -> Option<Video> {
        let f = self.fields(
            path,
            json,
            &[
                "width",
                "height",
                "fps",
                "bitrate_kbps",
                "keyframe_sec",
                "rotate",
            ],
        )?;
        let width = self.positive(&f, "width");
        let height = self.positive(&f, "height");
        let fps = self.required(&f, "fps").and_then(|(p, v)| match v {
            Json::String(s) => {
                let fps = Fps::parse(s);
                if fps.is_none() {
                    self.problem(p, ProblemKind::BadFps);
                }
                fps
            }
            _ => {
                self.wrong(p, Expected::String);
                None
            }
        });
        let bitrate_kbps = self.positive(&f, "bitrate_kbps");
        let keyframe_sec = self.positive(&f, "keyframe_sec");
        // 向き（#40）は後から足した項目なので、無ければ回さない
        let rotate = match f.get("rotate") {
            Some(_) => self.one_of(&f, "rotate", Rotate::NAMES, Rotate::parse),
            None => Some(Rotate::None),
        };
        Some(Video {
            width: width?,
            height: height?,
            fps: fps?,
            bitrate_kbps: bitrate_kbps?,
            keyframe_sec: keyframe_sec?,
            rotate: rotate?,
        })
    }

    fn audio(&mut self, path: &str, json: &Json) -> Option<Audio> {
        let f = self.fields(path, json, &["bitrate_kbps", "sample_rate", "channels"])?;
        let bitrate_kbps = self.positive(&f, "bitrate_kbps");
        let sample_rate = self.positive(&f, "sample_rate");
        let channels = self.positive(&f, "channels");
        Some(Audio {
            bitrate_kbps: bitrate_kbps?,
            sample_rate: sample_rate?,
            channels: channels?,
        })
    }

    fn outputs(&mut self, path: &str, json: &Json) -> Option<Vec<Output>> {
        let Json::Array(items) = json else {
            self.wrong(path.to_owned(), Expected::Array);
            return None;
        };
        let mut outputs = Vec::with_capacity(items.len());
        let mut all_read = true;
        let mut ids: Vec<String> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let p = format!("{path}[{i}]");
            match self.output(&p, item, &mut ids) {
                Some(o) => outputs.push(o),
                None => all_read = false,
            }
        }
        all_read.then_some(outputs)
    }

    fn output(&mut self, path: &str, json: &Json, ids: &mut Vec<String>) -> Option<Output> {
        let f = self.fields(
            path,
            json,
            &[
                "id",
                "slot",
                "label",
                "protocol",
                "url",
                "key_ref",
                "enabled",
                "return_url",
            ],
        )?;
        let id = self.text(&f, "id");
        if let Some(id) = &id {
            if ids.contains(id) {
                self.problem(join(path, "id"), ProblemKind::DuplicateId);
            } else {
                ids.push(id.clone());
            }
        }
        let slot = self.one_of(&f, "slot", Slot::NAMES, Slot::parse);
        let label = self.text(&f, "label");
        let protocol = self.one_of(&f, "protocol", Protocol::NAMES, Protocol::parse);
        let url = self.text(&f, "url");
        if let Some(url) = &url {
            for kind in check_stream_url(url, protocol) {
                self.problem(join(path, "url"), kind);
            }
        }
        let key_ref = self.text(&f, "key_ref").and_then(|k| {
            if k == crate::pair::PASSPHRASE_REF {
                self.problem(join(path, "key_ref"), ProblemKind::ReservedKeyRef);
                None
            } else {
                Some(k)
            }
        });
        let enabled = self.boolean(&f, "enabled");
        let return_url = self.required(&f, "return_url").and_then(|(p, v)| match v {
            Json::Null => Some(None),
            Json::String(s) => {
                let problems = check_return_url(s);
                let ok = problems.is_empty();
                for kind in problems {
                    self.problem(p.clone(), kind);
                }
                ok.then(|| Some(s.clone()))
            }
            _ => {
                self.wrong(p, Expected::StringOrNull);
                None
            }
        });
        Some(Output {
            id: id?,
            slot: slot?,
            label: label?,
            protocol: protocol?,
            url: url?,
            key_ref: key_ref?,
            enabled: enabled?,
            return_url: return_url?,
        })
    }

    fn pair(&mut self, path: &str, json: &Json) -> Option<Pair> {
        let f = self.fields(
            path,
            json,
            &["peer", "port", "lost_sec", "failing_sec", "without_return"],
        )?;
        let peer = self.text(&f, "peer").and_then(|s| match check_peer(&s) {
            None => Some(s),
            Some(kind) => {
                self.problem(join(path, "peer"), kind);
                None
            }
        });
        let port = self
            .positive(&f, "port")
            .and_then(|n| match u16::try_from(n) {
                Ok(p) => Some(p),
                Err(_) => {
                    self.problem(join(path, "port"), ProblemKind::BadPort);
                    None
                }
            });
        let lost_sec = self.positive(&f, "lost_sec");
        let failing_sec = self.positive(&f, "failing_sec");
        let without_return = self.one_of(
            &f,
            "without_return",
            WithoutReturn::NAMES,
            WithoutReturn::parse,
        );
        Some(Pair {
            peer: peer?,
            port: port?,
            lost_sec: lost_sec?,
            failing_sec: failing_sec?,
            without_return: without_return?,
        })
    }

    fn monitor(&mut self, path: &str, json: &Json) -> Option<Monitor> {
        let f = self.fields(
            path,
            json,
            &[
                "silence_sec",
                "freeze_sec",
                "black_sec",
                "audio_target_lufs",
                "alarm_sound",
                "watch",
            ],
        )?;
        let silence_sec = self.positive(&f, "silence_sec");
        let freeze_sec = self.positive(&f, "freeze_sec");
        let black_sec = self.positive(&f, "black_sec");
        let audio_target_lufs = self.number(&f, "audio_target_lufs");
        let alarm_sound = self.boolean(&f, "alarm_sound");
        // 書いていなくてよい。書くなら空でない文字列か null
        let watch = match f.get("watch") {
            None | Some(Json::Null) => Some(None),
            Some(Json::String(s)) if !s.trim().is_empty() => Some(Some(s.clone())),
            Some(Json::String(_)) => {
                self.problem(join(path, "watch"), ProblemKind::Empty);
                None
            }
            Some(_) => {
                self.wrong(join(path, "watch"), Expected::StringOrNull);
                None
            }
        };
        Some(Monitor {
            silence_sec: silence_sec?,
            freeze_sec: freeze_sec?,
            black_sec: black_sec?,
            audio_target_lufs: audio_target_lufs?,
            alarm_sound: alarm_sound?,
            watch: watch?,
        })
    }
}

// ---------------------------------------------------------------------------
// URL の検査。外部の URL 読み取りの部品は使わず、ここで要る形だけを見る。

/// `scheme://authority/...?query#...` に分けた URL。
struct UrlParts<'a> {
    scheme: &'a str,
    authority: &'a str,
    query: Option<&'a str>,
}

fn split_url(url: &str) -> Option<UrlParts<'_>> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty()
        || !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let rest = rest.split_once('#').map_or(rest, |(r, _)| r);
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let query = rest[end..].split_once('?').map(|(_, q)| q);
    Some(UrlParts {
        scheme,
        authority,
        query,
    })
}

/// `host[:port]` を分ける。IPv6 は `[...]` で囲む。形がおかしければ `None`。
fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        return match after {
            "" => Some((host, None)),
            _ => Some((host, Some(after.strip_prefix(':')?))),
        };
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty() || host.contains(['[', ']']) {
        return None;
    }
    Some((host, port))
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && matches!(port.parse::<u16>(), Ok(p) if p > 0)
}

/// 配信先の URL。`protocol` が読めていなければ、頭の食い違いは見ない。
fn check_stream_url(url: &str, protocol: Option<Protocol>) -> Vec<ProblemKind> {
    let Some(parts) = split_url(url) else {
        return vec![ProblemKind::BadUrl];
    };
    let mut problems = Vec::new();
    if let Some(protocol) = protocol {
        if !parts.scheme.eq_ignore_ascii_case(protocol.scheme()) {
            problems.push(ProblemKind::SchemeMismatch {
                expected: protocol.scheme(),
            });
        }
    }
    let secret_in_query = parts.query.is_some_and(|q| {
        q.split('&').any(|pair| {
            let name = pair.split_once('=').map_or(pair, |(n, _)| n);
            name.eq_ignore_ascii_case("streamid") || name.eq_ignore_ascii_case("passphrase")
        })
    });
    if parts.authority.contains('@') || secret_in_query {
        problems.push(ProblemKind::SecretInUrl);
    }
    let authority = parts
        .authority
        .rsplit_once('@')
        .map_or(parts.authority, |(_, a)| a);
    match split_host_port(authority) {
        None => problems.push(ProblemKind::BadUrl),
        Some((_, Some(port))) if !valid_port(port) => problems.push(ProblemKind::BadPort),
        Some((_, None)) if protocol == Some(Protocol::Srt) => {
            problems.push(ProblemKind::PortRequired)
        }
        Some(_) => {}
    }
    problems
}

/// 戻りの映像の URL。
/// 二重化の相手のアドレス。使えなければ理由を返す。
/// IP アドレスとポートだけを受け付ける（名前を引くと LAN の外へ問い合わせることがあるため）。
/// LAN の中：IPv4 の 10/8・172.16/12・192.168/16・169.254/16、IPv6 の fc00::/7・fe80::/10。同じ PC（127/8、::1）も認める。
fn check_peer(peer: &str) -> Option<ProblemKind> {
    use std::net::{IpAddr, SocketAddr};
    let Ok(addr) = peer.parse::<SocketAddr>() else {
        return Some(ProblemKind::BadPeer);
    };
    if addr.port() == 0 {
        return Some(ProblemKind::BadPort);
    }
    let lan = match addr.ip() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback(),
    };
    (!lan).then_some(ProblemKind::NotLan)
}

fn check_return_url(url: &str) -> Vec<ProblemKind> {
    let Some(parts) = split_url(url) else {
        return vec![ProblemKind::BadUrl];
    };
    let mut problems = Vec::new();
    if !RETURN_SCHEMES
        .iter()
        .any(|s| parts.scheme.eq_ignore_ascii_case(s))
    {
        problems.push(ProblemKind::ReturnSchemeNotAllowed);
    }
    let authority = parts
        .authority
        .rsplit_once('@')
        .map_or(parts.authority, |(_, a)| a);
    match split_host_port(authority) {
        None => problems.push(ProblemKind::BadUrl),
        Some((_, Some(port))) if !valid_port(port) => problems.push(ProblemKind::BadPort),
        Some(_) => {}
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_looking_names() {
        for n in [
            "key",
            "stream_key",
            "StreamKey",
            "passphrase",
            "password",
            "secret",
            "token",
        ] {
            assert!(looks_secret(n), "{n}");
        }
        for n in ["key_ref", "keyframe_sec", "label", "codec"] {
            assert!(!looks_secret(n), "{n}");
        }
    }

    #[test]
    fn fps_reads_fractions_and_whole_numbers() {
        assert_eq!(
            Fps::parse("60000/1001"),
            Some(Fps {
                num: 60000,
                den: 1001
            })
        );
        assert_eq!(Fps::parse("30"), Some(Fps { num: 30, den: 1 }));
        for bad in [
            "", "/", "30/", "/1", "0/1", "30/0", "29.97", "+30", " 30", "30/1/1", "-30",
        ] {
            assert_eq!(Fps::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn fps_writes_back_the_same_fraction() {
        for s in ["60000/1001", "30", "50/2"] {
            assert_eq!(Fps::parse(s).unwrap().to_string(), s);
        }
    }

    #[test]
    fn stream_urls() {
        use Protocol::*;
        let ok = [
            (Srt, "srt://ingest.example.invalid:9000"),
            (Srt, "srt://[2001:db8::1]:9000"),
            (Rtmps, "rtmps://backup.example.invalid/live"),
            (Rtmp, "rtmp://live.example.invalid:1935/app"),
            (Rtmp, "RTMP://live.example.invalid/app"),
        ];
        for (p, url) in ok {
            assert_eq!(check_stream_url(url, Some(p)), vec![], "{url}");
        }
        let bad = [
            (Srt, "ingest.example.invalid:9000", ProblemKind::BadUrl),
            (
                Srt,
                "srt://ingest.example.invalid",
                ProblemKind::PortRequired,
            ),
            (Srt, "srt://ingest.example.invalid:0", ProblemKind::BadPort),
            (
                Srt,
                "srt://ingest.example.invalid:70000",
                ProblemKind::BadPort,
            ),
            (
                Rtmp,
                "rtmp://live.example.invalid:/app",
                ProblemKind::BadPort,
            ),
            (Rtmp, "rtmp:///app", ProblemKind::BadUrl),
            (
                Rtmp,
                "rtmp://live.example .invalid/app",
                ProblemKind::BadUrl,
            ),
            (
                Rtmps,
                "rtmp://live.example.invalid/app",
                ProblemKind::SchemeMismatch { expected: "rtmps" },
            ),
            (
                Srt,
                "srt://ingest.example.invalid:9000?streamid=abc",
                ProblemKind::SecretInUrl,
            ),
            (
                Srt,
                "srt://ingest.example.invalid:9000?latency=200&Passphrase=abc",
                ProblemKind::SecretInUrl,
            ),
            (
                Rtmp,
                "rtmp://user:pass@live.example.invalid/app",
                ProblemKind::SecretInUrl,
            ),
        ];
        for (p, url, kind) in bad {
            assert!(
                check_stream_url(url, Some(p)).contains(&kind),
                "{url}: {:?}",
                check_stream_url(url, Some(p))
            );
        }
    }

    #[test]
    fn return_urls() {
        for url in [
            "https://cdn.example.invalid/live/a.m3u8",
            "http://192.168.10.5:8080/a.m3u8",
            "srt://return.example.invalid:9001",
            "rtmp://return.example.invalid/live",
        ] {
            assert_eq!(check_return_url(url), vec![], "{url}");
        }
        assert_eq!(
            check_return_url("ftp://cdn.example.invalid/a.m3u8"),
            vec![ProblemKind::ReturnSchemeNotAllowed]
        );
        assert_eq!(check_return_url("a.m3u8"), vec![ProblemKind::BadUrl]);
    }
}
