// 現場ファイルを開く・作る・直す画面の言葉（見本 L9・L10・L6）。英語は見本の文言のまま。
// 状態の判断はしない（中核が決めたものを言葉に直すだけ）。値（URL やキー）は文に入れない。
import type { CanaryWhy, Check, TrialWhy, EditError, KeyAnswer, OpenResult, Problem, Slot } from "./backend";
import type { Lang } from "./text";

export type EditWords = {
  // L9
  openTitle: string;
  openAbout: string;
  openButton: string;
  newButton: string;
  keysNote: string;
  /** ライセンスの文を見る（#20）。 */
  licenses: string;
  licensesBack: string;
  licensesLoading: string;
  licensesFailed: string;
  noInputYet: string;
  newVenueName: string;
  opened(r: OpenResult): string | null;
  // 上の帯
  editing: string;
  editVenue: string;
  finishEditing: string;
  // 左の一覧
  input: string;
  testSignal: string;
  captureDevice: string;
  slot: Record<Slot, string>;
  addDestination: string;
  newDestination: string;
  // L10
  venueName: string;
  source: string;
  video: string;
  sound: string;
  picture: string;
  bitrate: string;
  keyframe: string;
  /** 入力の向き（#40）。 */
  rotate: string;
  rotateOptions: Record<"none" | "clockwise" | "counterclockwise", string>;
  soundBitrate: string;
  sampleRate: string;
  channels: string;
  seconds: string;
  sameForAll: string;
  checking: string;
  chooseDevice: string;
  check(c: Check): string;
  // L6
  name: string;
  role: string;
  protocol: string;
  address: string;
  key: string;
  returnAddress: string;
  returnNotSet: string;
  holdToShow: string;
  usedForEvery: string;
  remove: string;
  keySaved: string;
  keyMissing: string;
  keyUnknown: string;
  keyAnswer(a: KeyAnswer): string | null;
  keyRejected: string;
  // 使えない点
  problem(p: Problem): string;
  problemsElsewhere: string;
  wholeFile: string;
  edit(e: EditError): string;
  notUsedYet: string;
  /** 編集の右上。直した中身は、そのたびに現場ファイルへ保存する（#47）。 */
  savesAsYouType: string;
  // 監視の設定（#16、設計書 8.4）
  monitor: string;
  silenceAfter: string;
  freezeAfter: string;
  blackAfter: string;
  audioTarget: string;
  audioTargetNote: string;
  alarmSound: string;
  alarmOn: string;
  alarmOff: string;
  watchOutput: string;
  watchFirst: string;
  watchFirstShort: string;
  watchCannot(label: string): string;
  watchCannotNote: string;
  monitorNote: string;
  // 二重化の設定（#18、設計書 7.6）
  pair: string;
  pairOff: string;
  pairUse: string;
  pairUseOn: string;
  pairUseOff: string;
  thisPc: string;
  roleMain: string;
  roleStandby: string;
  roleHot: string;
  /** 役割を3つから選ぶときの短い言葉（欄の幅に収めるため）。 */
  roleStandbyShort: string;
  roleHotShort: string;
  peer: string;
  pairPort: string;
  lostAfter: string;
  failingAfter: string;
  withoutReturn: string;
  withoutReturnTakeOver: string;
  withoutReturnStay: string;
  passphrase: string;
  passphraseRejected: string;
  pairNote: string;
  pairOffNote: string;
};

/** 同梱の FFmpeg を使えない理由（中核の `Refusal` のうち FFmpeg のもの）。 */
const FFMPEG_PROBLEM_EN: Record<string, string> = {
  ffmpeg_missing: "FFmpeg is missing. Reinstall Livecarrier.",
  ffmpeg_mismatch: "FFmpeg does not match this version. Reinstall Livecarrier.",
  ffmpeg_not_pinned: "FFmpeg is not set up for this build.",
};

const FFMPEG_PROBLEM_JA: Record<string, string> = {
  ffmpeg_missing: "FFmpeg が見つかりません。Livecarrier を入れ直してください。",
  ffmpeg_mismatch: "FFmpeg がこのバージョンのものと違います。Livecarrier を入れ直してください。",
  ffmpeg_not_pinned: "この組み立てには FFmpeg が用意されていません。",
};

const PROBLEM_EN: Record<string, string> = {
  unknown_format: "This venue file is in a form this version cannot read.",
  missing: "Missing.",
  duplicate: "Written twice.",
  unknown: "Livecarrier does not know this item.",
  secret_not_allowed: "Keys cannot be written in a venue file.",
  empty: "Cannot be empty.",
  not_positive: "Enter a number above 0.",
  too_large: "Too large.",
  not_one_of: "Not one of the allowed values.",
  bad_fps: "The frame rate cannot be read.",
  duplicate_id: "Another destination has the same id.",
  bad_url: "This is not an address.",
  return_scheme_not_allowed: "Use an http, https, srt or rtmp address.",
  port_required: "Add a port, like srt://host:9000.",
  bad_port: "The port must be 1 to 65535.",
  secret_in_url: "Put the key in the Key field, not in the address.",
  no_such_output: "No destination has this id.",
  bad_peer: "Write an IP address and a port, as address:port.",
  not_lan: "Use an IP address inside this LAN.",
  reserved_key_ref: "@pair is kept for the pair passphrase. Use another name.",
};

const PROBLEM_JA: Record<string, string> = {
  unknown_format: "このバージョンでは読めない形の現場ファイルです。",
  missing: "入っていません。",
  duplicate: "2回書かれています。",
  unknown: "Livecarrier の知らない項目です。",
  secret_not_allowed: "キーは現場ファイルに書けません。",
  empty: "空にはできません。",
  not_positive: "1 以上の数にしてください。",
  too_large: "大きすぎます。",
  not_one_of: "決まった値のどれでもありません。",
  bad_fps: "コマの速さを読めません。",
  duplicate_id: "ほかの配信先と id が同じです。",
  bad_url: "宛先の形になっていません。",
  return_scheme_not_allowed: "http、https、srt、rtmp のどれかで始めてください。",
  port_required: "srt://host:9000 のようにポートの番号を付けてください。",
  bad_port: "ポートは 1〜65535 の数にしてください。",
  secret_in_url: "キーは宛先に書かず、キーの欄に入れてください。",
  no_such_output: "この id の配信先がありません。",
  bad_peer: "「アドレス:ポート」の形で書いてください。",
  not_lan: "LAN の中の IP アドレスにしてください。",
  reserved_key_ref: "@pair は二重化の合言葉に使う名前です。ほかの名前にしてください。",
};

const KEY_PROBLEM_EN: Record<string, string> = {
  no_access: "Could not open this PC's keychain.",
  unreadable: "The saved key could not be read.",
  name_rejected: "The keychain did not accept the name.",
  key_too_long: "The key is too long for the keychain.",
  no_store: "This PC has no keychain Livecarrier can use.",
  store_failed: "The keychain failed.",
};

const KEY_PROBLEM_JA: Record<string, string> = {
  no_access: "このPCの鍵の保管場所を開けませんでした。",
  unreadable: "保存されたキーを読めませんでした。",
  name_rejected: "鍵の保管場所が名前を受け付けませんでした。",
  key_too_long: "キーが長すぎて、鍵の保管場所に入りません。",
  no_store: "このPCには、Livecarrier が使える鍵の保管場所がありません。",
  store_failed: "鍵の保管場所が失敗しました。",
};

const NOT_IDLE_EN = "The venue can be changed only when Livecarrier is not sending or standing by, and the sender answers.";
const NOT_IDLE_JA = "現場を変えられるのは、送っていなくて待機もしておらず、送出役が応答するときだけです。";

const EN: EditWords = {
  openTitle: "Open a venue file",
  openAbout: "A venue file holds the input and the destinations for one place. Keys are not in it.",
  openButton: "Open a venue file",
  newButton: "Make a new one",
  keysNote: "Keys stay in this PC's keychain. A saved venue file never contains them unless you choose to include them.",
  licenses: "Licenses",
  licensesBack: "Back",
  licensesLoading: "Loading the licenses.",
  licensesFailed: "The licenses could not be read.",
  noInputYet: "No input yet",
  newVenueName: "New venue",
  opened: (r) => {
    switch (r.kind) {
      case "opened":
      case "cancelled":
        return null;
      case "problems":
        return "This venue file cannot be used:";
      case "too_large":
        return "This file is too large to be a venue file.";
      case "not_text":
        return "This file is not text. Choose a venue file.";
      case "unreadable":
        return "Could not read this file.";
      case "not_idle":
        return NOT_IDLE_EN;
    }
  },
  editing: "Editing",
  editVenue: "Edit the venue",
  finishEditing: "Finish editing",
  input: "Input",
  testSignal: "Test signal",
  captureDevice: "Capture device",
  slot: { main: "Main", backup: "Backup", extra: "Extra" },
  addDestination: "Add a destination",
  newDestination: "New destination",
  venueName: "Venue name",
  source: "Source",
  video: "Video",
  sound: "Sound",
  picture: "Picture",
  bitrate: "Bitrate",
  keyframe: "Keyframe every",
  rotate: "Orientation",
  rotateOptions: {
    none: "As it comes (landscape)",
    clockwise: "Turn 90° clockwise (vertical)",
    counterclockwise: "Turn 90° counterclockwise (vertical)",
  },
  soundBitrate: "Sound bitrate",
  sampleRate: "Sample rate",
  channels: "Channels",
  seconds: "seconds",
  sameForAll: "Every destination gets this same picture and sound.",
  checking: "Checking",
  chooseDevice: "Choose a device",
  check: (c) => {
    const s = c.say;
    switch (s.kind) {
      case "video_offers":
        return `${s.name} found. It offers ${s.width} × ${s.height} at ${s.fps}.`;
      case "video_does_not_offer":
        return `${s.name} found, but it does not list ${s.width} × ${s.height} at ${s.fps}.`;
      case "video_modes_unknown":
        return `${s.name} found. Could not check what it offers.`;
      case "video_missing":
        return `${s.name} not found.`;
      case "audio_found":
        return `${s.name} found`;
      case "audio_missing":
        return `${s.name} not found.`;
      case "unclear":
        return `${s.name} is listed, but its kind could not be read.`;
      case "devices_checking":
        return "Checking the devices.";
      case "devices_unknown":
        return "Could not list the devices.";
      case "test_signal":
        return "Sending a test signal. No device is used.";
      case "video_same_name":
        return `${String(s.count)} video devices share the name ${s.name}.`;
      case "audio_same_name":
        return `${String(s.count)} sound devices share the name ${s.name}.`;
      case "capture_found":
        return `${s.video} and ${s.audio} found.`;
      case "keys_saved":
        return "Keys saved.";
      case "key_missing":
        return `No key saved for ${s.label}.`;
      case "key_unknown":
        return `Could not check the key for ${s.label}.`;
      case "no_outputs":
        return "No destination is turned on.";
      case "ffmpeg_verified":
        return `FFmpeg ${s.version} verified.`;
      case "ffmpeg_checking":
        return "Checking FFmpeg.";
      case "canary_clear":
        return "Livecanary: nothing to look at";
      case "canary_findings": {
        const what = c.mark === "alert" ? (s.count === 1 ? "1 problem" : `${s.count} problems`) : `${s.count} to look at`;
        if (s.first === null) return c.mark === "alert" ? "Livecanary: a problem. See Livecanary" : "Livecanary: something to look at. See Livecanary";
        return `Livecanary: ${what}. ${s.first.en}`;
      }
      case "canary_unknown":
        return `Livecanary: can't tell. ${CANARY_WHY_EN(s.why)}`;
      case "trial_running":
        return `Test encode: checking that ${s.quality} keeps up in real time`;
      case "trial_kept":
        return `Test encode: ${s.quality} keeps up in real time (measured ${times(s.hundredths)}×)`;
      case "trial_too_slow":
        return `This PC can't encode ${s.quality} in real time (measured ${times(s.hundredths)}×)`;
      case "trial_unknown":
        return `Test encode: can't tell if ${s.quality} keeps up. ${TRIAL_WHY_EN[s.why]}`;
      case "fallback_trial_running":
        return `Checking that the backup encoder ${s.label} keeps up`;
      case "fallback_too_slow":
        return `Won't switch to backup ${s.label}: too slow (measured ${times(s.hundredths)}×)`;
      case "fallback_unknown":
        return `Won't switch to backup ${s.label}: can't tell if it keeps up. ${TRIAL_WHY_EN[s.why]}`;
      case "ffmpeg_problem":
        return FFMPEG_PROBLEM_EN[s.refusal.kind] ?? "FFmpeg cannot be used.";
      case "compressor":
        switch (s.compress.kind) {
          case "chosen":
            return `This PC compresses with ${s.compress.label}`;
          case "checking":
            return "Checking how this PC compresses.";
          case "none_works":
            return "This PC cannot compress video.";
          case "unknown":
            return "Could not check how this PC compresses.";
        }
    }
  },
  name: "Name",
  role: "Role",
  protocol: "Protocol",
  address: "Address",
  key: "Key",
  returnAddress: "Return address",
  returnNotSet: "Not set",
  holdToShow: "Hold to show",
  usedForEvery: "Used for every destination.",
  remove: "Remove",
  keySaved: "Saved. Type a new key to replace it.",
  keyMissing: "No key saved.",
  keyUnknown: "Could not check the key.",
  keyAnswer: (a) => (a.result === "failed" ? (KEY_PROBLEM_EN[a.problem] ?? "The keychain failed.") : null),
  keyRejected: "A key cannot be empty or contain spaces.",
  problem: (p) => {
    const k = p.kind;
    switch (k.kind) {
      case "not_json":
        return `This is not a venue file. It cannot be read as JSON (line ${String(k.line)}).`;
      case "wrong_type":
        return k.expected === "integer" ? "Enter a whole number." : k.expected === "string" ? "Enter text." : k.expected === "number" ? "Enter a number." : "Wrong kind of value.";
      case "scheme_mismatch":
        return `Start the address with ${String(k.expected)}://.`;
      default:
        return PROBLEM_EN[k.kind] ?? "This value cannot be used.";
    }
  },
  problemsElsewhere: "The venue file has other problems:",
  wholeFile: "Whole file:",
  edit: (e) => {
    switch (e.kind) {
      case "problems":
        return "Changes with problems are not used yet.";
      case "not_idle":
        return NOT_IDLE_EN;
      case "name_has_keys":
        return "Another venue on this PC already has keys under this name. Choose another name.";
      case "keys": {
        const why = e.problem === null ? "" : ` ${KEY_PROBLEM_EN[e.problem] ?? ""}`;
        return `Could not move the keys, so the name and destinations did not change.${why}`;
      }
      case "no_sender":
        return "The sender is not answering.";
      case "not_saved":
        return "Could not save the venue file, so nothing changed.";
      case "no_venue":
        return "No venue file is open.";
    }
  },
  notUsedYet: "Some changes had problems and were not used.",
  savesAsYouType: "Changes save as you type",
  monitor: "Monitoring",
  silenceAfter: "Silent after",
  freezeAfter: "Frozen after",
  blackAfter: "Black after",
  audioTarget: "Loudness target",
  audioTargetNote: "The loudness target is not used for any check yet.",
  alarmSound: "Alarm sound",
  alarmOn: "On",
  alarmOff: "Off",
  watchOutput: "Watch the return of",
  watchFirst: "First destination with a return address",
  watchFirstShort: "First return address",
  watchCannot: (label) => `${label} (not used, or no return address)`,
  watchCannotNote: "Not used or no return address. The return shows Not set.",
  monitorNote: "These settings change only what is watched. What is sent stays the same.",
  pair: "Pair",
  pairOff: "Not used",
  pairUse: "Pair with another PC",
  pairUseOn: "Use",
  pairUseOff: "Don't use",
  thisPc: "This PC",
  roleMain: "Main",
  roleStandby: "Standby backup",
  roleHot: "Always-on backup",
  roleStandbyShort: "Standby",
  roleHotShort: "Always-on",
  peer: "Other PC (address:port)",
  pairPort: "Listen on port",
  lostAfter: "Take over when unseen for",
  failingAfter: "Take over when failing for",
  withoutReturn: "When the return cannot tell",
  withoutReturnTakeOver: "Take over",
  withoutReturnStay: "Wait for a person",
  passphrase: "Passphrase",
  passphraseRejected: "Use 12 characters or more, with no spaces.",
  pairNote: "Put the same passphrase on both PCs. The two PCs send notices to each other on the LAN only.",
  pairOffNote: "Turning this off also deletes the saved passphrase.",
};

const JA: EditWords = {
  openTitle: "現場ファイルを開く",
  openAbout: "現場ファイルには、1つの場所の入力と配信先を書きます。キーは入りません。",
  openButton: "現場ファイルを開く",
  newButton: "新しく作る",
  keysNote: "キーはこのPCの鍵の保管場所に置きます。保存した現場ファイルには含めると選んだときのほかは入りません。",
  licenses: "ライセンス",
  licensesBack: "戻る",
  licensesLoading: "ライセンスを読み込んでいます。",
  licensesFailed: "ライセンスを読み込めませんでした。",
  noInputYet: "まだ入力がありません",
  newVenueName: "新しい現場",
  opened: (r) => {
    switch (r.kind) {
      case "opened":
      case "cancelled":
        return null;
      case "problems":
        return "この現場ファイルは使えません。";
      case "too_large":
        return "現場ファイルにしては大きすぎるファイルです。";
      case "not_text":
        return "文字のファイルではありません。現場ファイルを選んでください。";
      case "unreadable":
        return "このファイルを読めませんでした。";
      case "not_idle":
        return NOT_IDLE_JA;
    }
  },
  editing: "編集中",
  editVenue: "現場を編集",
  finishEditing: "編集を終える",
  input: "入力",
  testSignal: "テスト信号",
  captureDevice: "キャプチャ機器",
  slot: { main: "メイン", backup: "バックアップ", extra: "ほか" },
  addDestination: "配信先を足す",
  newDestination: "新しい配信先",
  venueName: "現場の名前",
  source: "入力元",
  video: "映像",
  sound: "音声",
  picture: "解像度とコマの速さ",
  bitrate: "ビットレート",
  keyframe: "キーフレームの間隔",
  rotate: "向き",
  rotateOptions: {
    none: "回さない（横長）",
    clockwise: "時計回りに 90° 回す（縦長）",
    counterclockwise: "反時計回りに 90° 回す（縦長）",
  },
  soundBitrate: "音声のビットレート",
  sampleRate: "サンプリング周波数",
  channels: "チャンネル数",
  seconds: "秒",
  sameForAll: "どの配信先にも同じ映像と音声を送ります。",
  checking: "確かめています",
  chooseDevice: "機器を選んでください",
  check: (c) => {
    const s = c.say;
    switch (s.kind) {
      case "video_offers":
        return `${s.name} が見つかりました。${s.width} × ${s.height}、${s.fps} を出せます。`;
      case "video_does_not_offer":
        return `${s.name} は見つかりましたが、${s.width} × ${s.height}、${s.fps} は一覧にありません。`;
      case "video_modes_unknown":
        return `${s.name} が見つかりました。出せる形は確かめられません。`;
      case "video_missing":
        return `${s.name} が見つかりません。`;
      case "audio_found":
        return `${s.name} が見つかりました`;
      case "audio_missing":
        return `${s.name} が見つかりません。`;
      case "unclear":
        return `${s.name} は一覧にありますが、種類を読めません。`;
      case "devices_checking":
        return "機器を確かめています。";
      case "devices_unknown":
        return "機器の一覧を取れませんでした。";
      case "test_signal":
        return "テスト信号を送ります。機器は使いません。";
      case "video_same_name":
        return `${s.name} という名前の映像の機器が ${String(s.count)} 個あります。`;
      case "audio_same_name":
        return `${s.name} という名前の音声の機器が ${String(s.count)} 個あります。`;
      case "capture_found":
        return `${s.video} と ${s.audio} が見つかりました。`;
      case "keys_saved":
        return "キーは保存済みです。";
      case "key_missing":
        return `${s.label} のキーが入っていません。`;
      case "key_unknown":
        return `${s.label} のキーを確かめられません。`;
      case "no_outputs":
        return "使う配信先がありません。";
      case "ffmpeg_verified":
        return `FFmpeg ${s.version} を確かめました。`;
      case "ffmpeg_checking":
        return "FFmpeg を確かめています。";
      case "canary_clear":
        return "Livecanary：見てほしい点なし";
      case "canary_findings": {
        const what = c.mark === "alert" ? "異常" : "見てほしい点";
        if (s.first === null) return `Livecanary：${what}あり。詳しくは Livecanary で`;
        return `Livecanary：${what} ${s.count} 件。${s.first.ja}`;
      }
      case "canary_unknown":
        return `Livecanary：分からない（${CANARY_WHY_JA(s.why)}）`;
      case "trial_running":
        return `試し圧縮：${s.quality} を実時間で圧縮できるか確かめています`;
      case "trial_kept":
        return `試し圧縮：${s.quality} を実時間で圧縮できました（実測 ${times(s.hundredths)} 倍）`;
      case "trial_too_slow":
        return `このPCでは ${s.quality} を実時間で圧縮できません（実測 ${times(s.hundredths)} 倍）`;
      case "trial_unknown":
        return `試し圧縮：${s.quality} を実時間で圧縮できるか分かりません（${TRIAL_WHY_JA[s.why]}）`;
      case "fallback_trial_running":
        return `予備の ${s.label} が間に合うか確かめています`;
      case "fallback_too_slow":
        return `予備の ${s.label} は間に合わないので切り替えません（実測 ${times(s.hundredths)} 倍）`;
      case "fallback_unknown":
        return `予備の ${s.label} は間に合うか分からないので切り替えません（${TRIAL_WHY_JA[s.why]}）`;
      case "ffmpeg_problem":
        return FFMPEG_PROBLEM_JA[s.refusal.kind] ?? "FFmpeg を使えません。";
      case "compressor":
        switch (s.compress.kind) {
          case "chosen":
            return `このPCは ${s.compress.label} で圧縮します`;
          case "checking":
            return "このPCの圧縮の部品を確かめています。";
          case "none_works":
            return "このPCでは映像を圧縮できません。";
          case "unknown":
            return "このPCの圧縮の部品を確かめられませんでした。";
        }
    }
  },
  name: "名前",
  role: "役目",
  protocol: "送り方",
  address: "宛先",
  key: "キー",
  returnAddress: "戻りの宛先",
  returnNotSet: "未設定",
  holdToShow: "押すと表示",
  usedForEvery: "すべての配信先で同じ値です。",
  remove: "外す",
  keySaved: "保存済み。入れ直すと置き換えます。",
  keyMissing: "キーが入っていません。",
  keyUnknown: "キーを確かめられません。",
  keyAnswer: (a) => (a.result === "failed" ? (KEY_PROBLEM_JA[a.problem] ?? "鍵の保管場所が失敗しました。") : null),
  keyRejected: "キーは空にできず、空白も入れられません。",
  problem: (p) => {
    const k = p.kind;
    switch (k.kind) {
      case "not_json":
        return `現場ファイルではありません。JSON として読めません（${String(k.line)} 行目）。`;
      case "wrong_type":
        return k.expected === "integer" ? "整数で入れてください。" : k.expected === "string" ? "文字で入れてください。" : k.expected === "number" ? "数で入れてください。" : "値の種類が違います。";
      case "scheme_mismatch":
        return `宛先は ${String(k.expected)}:// で始めてください。`;
      default:
        return PROBLEM_JA[k.kind] ?? "この値は使えません。";
    }
  },
  problemsElsewhere: "現場ファイルにほかの問題があります。",
  wholeFile: "ファイル全体：",
  edit: (e) => {
    switch (e.kind) {
      case "problems":
        return "問題のある変更は、まだ使っていません。";
      case "not_idle":
        return NOT_IDLE_JA;
      case "name_has_keys":
        return "このPCには、この名前でキーを置いたほかの現場があります。別の名前にしてください。";
      case "keys": {
        const why = e.problem === null ? "" : KEY_PROBLEM_JA[e.problem] ?? "";
        return `キーを移せなかったので、名前と配信先は変えていません。${why}`;
      }
      case "no_sender":
        return "送出役が応答しません。";
      case "not_saved":
        return "現場ファイルに保存できなかったので、何も変えていません。";
      case "no_venue":
        return "現場ファイルを開いていません。";
    }
  },
  notUsedYet: "問題のあった変更は使っていません。",
  savesAsYouType: "直すとすぐ保存します",
  monitor: "監視",
  silenceAfter: "無音と判定するまで",
  freezeAfter: "静止と判定するまで",
  blackAfter: "真っ黒と判定するまで",
  audioTarget: "音量の目標",
  audioTargetNote: "音量の目標はまだどの判定にも使っていません。",
  alarmSound: "警報音",
  alarmOn: "鳴らす",
  alarmOff: "鳴らさない",
  watchOutput: "戻りを見る配信先",
  watchFirst: "戻りのURLがある最初の配信先",
  watchFirstShort: "最初の戻りのURL",
  watchCannot: (label) => `${label}（使わない、または戻りのURLがない）`,
  watchCannotNote: "使わないか戻りのURLがないので、戻りは「未設定」と出ます。",
  monitorNote: "ここで変わるのは監視だけです。送る中身は変わりません。",
  pair: "二重化",
  pairOff: "使わない",
  pairUse: "もう1台の PC と組む",
  pairUseOn: "使う",
  pairUseOff: "使わない",
  thisPc: "この PC",
  roleMain: "メイン",
  roleStandby: "待機のバックアップ",
  roleHot: "常時送出のバックアップ",
  roleStandbyShort: "待機",
  roleHotShort: "常時送出",
  peer: "相手の PC（アドレス:ポート）",
  pairPort: "受け取るポート",
  lostAfter: "見えなくなってから引き継ぐまで",
  failingAfter: "送れない状態から引き継ぐまで",
  withoutReturn: "戻りの映像で確かめられないとき",
  withoutReturnTakeOver: "引き継ぐ",
  withoutReturnStay: "人が始める",
  passphrase: "合言葉",
  passphraseRejected: "12 文字以上で、空白を入れずに書いてください。",
  pairNote: "両方の PC に同じ合言葉を入れます。2台は LAN の中だけで知らせを送り合います。",
  pairOffNote: "使わないにすると、保存した合言葉も消します。",
};

export const EDIT_WORDS: Record<Lang, EditWords> = { en: EN, ja: JA };

/** 実時間の何倍か（百分の一の単位）を「0.82」の形にする（#36）。 */
function times(hundredths: number): string {
  return (hundredths / 100).toFixed(2);
}

/** 試し圧縮で確かめられなかった理由（#36）。 */
const TRIAL_WHY_EN: Record<TrialWhy, string> = {
  not_run: "FFmpeg could not be run",
  failed: "FFmpeg stopped before the end",
  too_short: "the speed could not be measured",
};
const TRIAL_WHY_JA: Record<TrialWhy, string> = {
  not_run: "FFmpeg を動かせませんでした",
  failed: "FFmpeg が途中で止まりました",
  too_short: "速さを測れませんでした",
};

/** Livecanary の結果が分からない理由（#22）。 */
function CANARY_WHY_EN(w: CanaryWhy): string {
  switch (w.kind) {
    case "not_judged":
      return "Some checks could not be judged";
    case "format":
      return `Result format ${w.format} is not known`;
    case "broken":
      return "The result file is broken";
    case "unreadable":
      return "The result file could not be read";
    case "old":
      return `The result is ${w.minutes} min old`;
    case "ahead":
      return "The result is dated ahead of this PC's clock";
  }
}

function CANARY_WHY_JA(w: CanaryWhy): string {
  switch (w.kind) {
    case "not_judged":
      return "判断できない項目があります";
    case "format":
      return `結果の形 ${w.format} を読めません`;
    case "broken":
      return "結果のファイルが壊れています";
    case "unreadable":
      return "結果のファイルを読めません";
    case "old":
      return `結果が ${w.minutes} 分前のものです`;
    case "ahead":
      return "結果の時刻がこの PC の時計より先です";
  }
}
