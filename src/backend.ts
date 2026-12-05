// アプリ（src-tauri）との受け渡し。画面は受け取って描くだけで、判断しない（設計書 10章）。
// 型は中核の `crates/core/src/screen.rs` と窓の `src-tauri/src/main.rs` に合わせる。
import { invoke } from "@tauri-apps/api/core";

export type AppInfo = {
  name: string;
  version: string;
};

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** 画面に描いた名前と、アプリから受け取ったバージョンをアプリに知らせる。 */
/** 送出中に窓を閉じる・終了するときに確かめる文（#12）。窓（Rust）が OS の確かめる窓に出す。 */
export type CloseWords = { title: string; message: string; close: string; keep: string };

export function windowReady(shownName: string, version: string, close: CloseWords): Promise<void> {
  return invoke<void>("window_ready", { name: shownName, version, close });
}

export type Mark = "ok" | "look" | "retrying" | "stopped" | "not_yet";
export type Line = "flowing" | "retrying" | "stopped" | "idle";
export type Button = "start" | "stop";
export type Key = "saved" | "missing" | "unknown";
export type Slot = "main" | "backup" | "extra";
export type Protocol = "srt" | "rtmps" | "rtmp";
export type Trail = "quiet" | "sent" | "retrying" | "stopped";

export type Top =
  | { kind: "unknown" }
  | { kind: "no_venue" }
  | { kind: "not_ready" }
  | { kind: "ready" }
  | { kind: "on_air"; seconds: number }
  | { kind: "stopping" }
  | { kind: "standing_by" };

export type Detail =
  | { kind: "about"; key: Key | null }
  | { kind: "connecting" }
  | { kind: "dropped"; at: string | null; next_try_sec: number | null }
  | { kind: "congested"; since: string }
  | { kind: "key_rejected" }
  | { kind: "could_not_start" }
  | { kind: "not_started" };

export type Row = {
  id: string;
  label: string;
  slot: Slot | null;
  protocol: Protocol | null;
  mark: Mark;
  line: Line;
  reach: Line;
  detail: Detail;
  kbps: number | null;
  history: number[];
  trail: { kind: Trail; seconds: number }[];
  button: Button | null;
};

export type Compress =
  | { kind: "checking" }
  | { kind: "chosen"; label: string }
  | { kind: "none_works" }
  | { kind: "unknown" };

/** 映像の圧縮の方式の id（中核の `VideoEncoder` の serde 名）。 */
export type EncoderId =
  | "h264_nvenc"
  | "h264_qsv"
  | "h264_amf"
  | "h264_mf"
  | "h264_videotoolbox"
  | "h264_videotoolbox_sw";

/** 送っているあいだの圧縮の様子（#44、中核の `fallback::Compressing`）。 */
/** 方式の id を画面に出す名前にする（中核の `VideoEncoder::label` と同じ）。 */
export const ENCODER_LABEL: Record<EncoderId, string> = {
  h264_nvenc: "NVENC",
  h264_qsv: "Quick Sync",
  h264_amf: "AMF",
  h264_mf: "Media Foundation",
  h264_videotoolbox: "VideoToolbox",
  h264_videotoolbox_sw: "VideoToolbox (CPU)",
};

export type Compressing =
  | { kind: "as_started" }
  | { kind: "switched"; from: EncoderId; to: EncoderId; at_ms: number }
  | { kind: "failing_no_fallback"; encoder: EncoderId };

export type InputView = {
  video_device: string | null;
  audio_device: string | null;
  width: number;
  height: number;
  fps: string;
  bitrate_kbps: number;
  /** 入力の向き（#40）。width・height は回す前の入力の大きさ。 */
  rotate: Rotate;
};

/** 入力の向き（#40、中核の `profile::Rotate`）。 */
export type Rotate = "none" | "clockwise" | "counterclockwise";

export type ReturnView = { kind: "not_set" } | { kind: "from"; label: string };

/** 二重化（#18、中核の `screen::PairBar`）。 */
export type PairWhy = "lost" | "main_failing";
export type PairLine =
  | { kind: "unseen"; rejected: "malformed" | "bad_mac" | "unreadable" | "wrong_role" | "old" | null }
  | { kind: "seen"; peer_sending: boolean; failing_sec: number | null }
  | { kind: "held"; why: PairWhy }
  | { kind: "took_over"; at: string; why: PairWhy; silent_sec: number | null }
  | { kind: "peer_took_over" };
export type PairBar = { role: "main" | "backup-hot" | "backup-standby"; line: PairLine };

export type Screen = {
  venue: string | null;
  top: Top;
  action: "start_all" | "locked" | "standby" | "stop_standby" | "hand_back" | null;
  input: InputView | null;
  compress: Compress;
  return_video: ReturnView | null;
  trunk: Line;
  rows: Row[];
  /** スリープを防げているか（#12）。送っているあいだだけ off 以外。 */
  awake: "off" | "held" | "failed";
  /** 圧縮の方式を切り替えたか・失敗し続けているか（#44）。送っていないときは as_started。 */
  compressing: Compressing;
  /** 取り込み・圧縮の処理の実測（#14）。送っていて、測れたときだけ値が入る。 */
  out: OutMeter;
  /** 開始前の点検（#12、見本 L3 の左下）。送っていないときで、現場ファイルを開いているときだけ入る。 */
  checks: Check[];
  /** 二重化（#18、見本 L4）。送出役が二重化のつながりを開いているときだけ入る。 */
  pair: PairBar | null;
};

export function screen(): Promise<Screen> {
  return invoke<Screen>("screen");
}

/** 取り込み・圧縮の処理の実測（#14、中核の `screen::OutMeter`）。速さは 100 倍した値。 */
export type OutMeter = { speed_hundredths: number | null; dropped_frames: number | null };

/** 送っている映像の監視の状態（#14、中核の `monitor::State`）。 */
export type MonitorState = "off" | "starting" | "live" | "stopped";

/** 送っている映像の監視の様子（窓の `monitor::View`）。`image` は出している画像の番号。 */
export type MonitorView = { state: MonitorState; image: number | null; left_db: number | null; right_db: number | null };

export function monitorView(): Promise<MonitorView> {
  return invoke<MonitorView>("monitor_view");
}

/** 出している監視の画像（JPEG）。出していなければ空。 */
export function monitorImage(): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("monitor_image");
}

/** 画面に描く監視の絵。`url` は画像（出さないときは null）。 */
export type OutPicture = { state: MonitorState; url: string | null; left_db: number | null; right_db: number | null };

/** 戻りの映像の枠の様子（中核の `detect::State`、#15）。 */
export type ReturnState = "off" | "starting" | "watching" | "stopped";

/** 戻りの映像の判定の1つ（中核の `detect::Finding`）。`seconds` は続いている秒数。 */
export type Finding =
  | { kind: "not_receiving"; seconds: number }
  | { kind: "frozen"; seconds: number }
  | { kind: "black"; seconds: number }
  | { kind: "silent"; seconds: number }
  | { kind: "one_side_silent"; side: "left" | "right"; seconds: number };

/** 戻りの映像の警報（中核の `alarm::Raised`、#16）。`since_ms` はこの PC の時計（1970 年からのミリ秒）。 */
export type Raised = (
  | { kind: "not_receiving" }
  | { kind: "frozen" }
  | { kind: "black" }
  | { kind: "silent" }
  | { kind: "one_side_silent"; side: "left" | "right" }
) & { label: string; since_ms: number; seconds: number; ongoing: boolean };

/** 戻りの映像の監視の様子（窓の `return_monitor::View`）。`image` は出している画像の番号。 */
export type ReturnMonitorView = { state: ReturnState; image: number | null; findings: Finding[]; alarm: Raised | null; sound: boolean };

export function returnView(): Promise<ReturnMonitorView> {
  return invoke<ReturnMonitorView>("return_view");
}

/** 出している戻りの画像（JPEG）。出していなければ空。 */
export function returnImage(): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("return_image");
}

/** 戻りの映像の警報を「確認しました」（#16）。 */
export function acknowledgeAlarm(): Promise<void> {
  return invoke<void>("acknowledge_alarm");
}

/** 画面に描く戻りの絵と警報。`url` は画像（出さないときは null）。 */
export type ReturnPicture = { state: ReturnState; url: string | null; findings: Finding[]; alarm: Raised | null; sound: boolean };

/** 操作を受けなかった理由。`refused` の `reason.kind` は中核の `Refusal`。 */
export type OrderError =
  | { kind: "refused"; reason: { kind: string } }
  | { kind: "no_sender" }
  | { kind: "no_venue" }
  | { kind: "no_encoder" }
  | { kind: "busy" }
  | { kind: "not_ready" };

export function startAll(): Promise<void> {
  return invoke<void>("start_all");
}

/** 待機のバックアップとして待つ（#18）。 */
export function standby(): Promise<void> {
  return invoke<void>("standby");
}

/** 待機をやめる（#18）。 */
export function stopStandby(): Promise<void> {
  return invoke<void>("stop_standby");
}

/** 引き継いだバックアップを、メインへ戻す（#18。長押し）。 */
export function handBack(): Promise<void> {
  return invoke<void>("hand_back");
}

export function startOutput(outputId: string): Promise<void> {
  return invoke<void>("start_output", { outputId });
}

export function stopOutput(outputId: string): Promise<void> {
  return invoke<void>("stop_output", { outputId });
}

// ---------------------------------------------------------------------------
// 現場ファイルを開く・作る・直す（#11、見本 L9・L10・L6）。型は中核の `profile.rs`・`edit.rs` と窓に合わせる。

/** 現場ファイルの中身（`profile::write` の形）。画面で直している途中の数の欄は、打った文字のまま持つ。 */
export type VenueFile = {
  format?: number;
  name: string;
  role: string;
  input: { kind: "device"; video: string; audio: string } | { kind: "test" };
  video: { width: number; height: number; fps: string; bitrate_kbps: number | string; keyframe_sec: number | string; rotate?: Rotate };
  audio: { bitrate_kbps: number | string; sample_rate: number | string; channels: number | string };
  outputs: VenueOutput[];
  monitor: VenueMonitor;
  /** 二重化（#17・#18、設計書 7.6）。合言葉は書かない（鍵の保管場所に `@pair` の名前で置く）。 */
  pair?: VenuePair | null;
};

export type VenuePair = {
  peer: string;
  port: number | string;
  lost_sec: number | string;
  failing_sec: number | string;
  without_return: "take_over" | "stay";
};

/** 二重化の合言葉を置く名前（中核の `pair::PASSPHRASE_REF`）。 */
export const PASSPHRASE_REF = "@pair";

/** アプリと一緒に配る部品のライセンスの文（#20）。 */
export function notices(): Promise<string> {
  return invoke<string>("notices");
}

/** 監視の設定（#16、設計書 8.4）。`watch` は戻りを見る配信先の id（なければ戻りの URL がある最初の配信先）。 */
export type VenueMonitor = {
  silence_sec: number | string;
  freeze_sec: number | string;
  black_sec: number | string;
  audio_target_lufs: number | string;
  alarm_sound: boolean;
  watch?: string | null;
};

export type VenueOutput = {
  id: string;
  slot: Slot;
  label: string;
  protocol: Protocol;
  url: string;
  key_ref: string;
  enabled: boolean;
  return_url: string | null;
};

/** 現場ファイルの使えない点の1つ。`path` は項目の場所（`outputs[1].url`）。値は入らない。 */
export type Problem = { path: string; kind: { kind: string; [k: string]: unknown } };

export type OpenResult =
  | { kind: "opened" }
  | { kind: "cancelled" }
  | { kind: "problems"; problems: Problem[] }
  | { kind: "too_large" }
  | { kind: "not_text" }
  | { kind: "unreadable" }
  | { kind: "not_idle"; why: { kind: string } };

export type EditError =
  | { kind: "problems"; problems: Problem[] }
  | { kind: "not_idle"; why: { kind: string } }
  | { kind: "name_has_keys" }
  | { kind: "keys"; problem: string | null }
  | { kind: "no_sender" }
  | { kind: "not_saved" }
  | { kind: "no_venue" };

/** 新しい現場を作った結果。保存する場所を選ばずに閉じたら cancelled。 */
export type Made = { kind: "made" } | { kind: "cancelled" };

export type Choices = { state: "checking" } | { state: "known"; names: string[] } | { state: "unknown"; names: string[] };

export type Picture = { width: number; height: number; fps: string; fps_label: string };

export type Say =
  | { kind: "video_offers"; name: string; width: number; height: number; fps: string }
  | { kind: "video_does_not_offer"; name: string; width: number; height: number; fps: string }
  | { kind: "video_modes_unknown"; name: string }
  | { kind: "video_missing"; name: string }
  | { kind: "audio_found"; name: string }
  | { kind: "audio_missing"; name: string }
  | { kind: "unclear"; name: string }
  | { kind: "devices_checking" }
  | { kind: "devices_unknown" }
  | { kind: "test_signal" }
  | { kind: "compressor"; compress: Compress }
  | { kind: "video_same_name"; name: string; count: number }
  | { kind: "audio_same_name"; name: string; count: number }
  | { kind: "capture_found"; video: string; audio: string }
  | { kind: "keys_saved" }
  | { kind: "key_missing"; label: string }
  | { kind: "key_unknown"; label: string }
  | { kind: "no_outputs" }
  | { kind: "ffmpeg_verified"; version: string }
  | { kind: "ffmpeg_checking" }
  | { kind: "ffmpeg_problem"; refusal: { kind: string } }
  | { kind: "canary_clear" }
  | { kind: "canary_findings"; count: number; first: { en: string; ja: string } | null }
  | { kind: "canary_unknown"; why: CanaryWhy }
  | { kind: "trial_running"; quality: string }
  | { kind: "trial_kept"; quality: string; hundredths: number }
  | { kind: "trial_too_slow"; quality: string; hundredths: number }
  | { kind: "trial_unknown"; quality: string; why: TrialWhy }
  | { kind: "fallback_trial_running"; label: string; quality: string }
  | { kind: "fallback_too_slow"; label: string; quality: string; hundredths: number }
  | { kind: "fallback_unknown"; label: string; quality: string; why: TrialWhy };

/** 試し圧縮で確かめられなかった理由（#36、`crates/core/src/trial.rs`）。 */
export type TrialWhy = "not_run" | "failed" | "too_short";

/** Livecanary の結果が分からない理由（#22、`crates/core/src/canary.rs`）。 */
export type CanaryWhy =
  | { kind: "not_judged" }
  | { kind: "format"; format: number }
  | { kind: "broken" }
  | { kind: "unreadable" }
  | { kind: "old"; minutes: number }
  | { kind: "ahead" };

export type Check = { mark: "ok" | "look" | "unknown" | "alert"; say: Say };

export type InputEdit = { video_choices: Choices; audio_choices: Choices; pictures: Picture[]; checks: Check[] };

/** 配信キーの頼みの結果。キーそのものは入らない。 */
export type KeyAnswer =
  | { result: "saved" }
  | { result: "deleted"; existed: boolean }
  | { result: "state"; present: boolean }
  | { result: "failed"; problem: string };

export function venue(): Promise<VenueFile | null> {
  return invoke<VenueFile | null>("venue");
}

export function openVenue(): Promise<OpenResult> {
  return invoke<OpenResult>("open_venue");
}

export function newVenue(name: string): Promise<Made> {
  return invoke<Made>("new_venue", { name });
}

export function setVenue(text: string): Promise<void> {
  return invoke<void>("set_venue", { text });
}

export function freshOutputId(used: string[]): Promise<string> {
  return invoke<string>("fresh_output_id", { used });
}

export function inputEdit(): Promise<InputEdit | null> {
  return invoke<InputEdit | null>("input_edit");
}

/** 機器の一覧を取り直す（結果はアプリが覚え、`inputEdit` に出る）。 */
export function listDevices(): Promise<unknown> {
  return invoke<unknown>("list_devices");
}

export function saveKey(profileName: string, keyRef: string, key: string): Promise<KeyAnswer> {
  return invoke<KeyAnswer>("save_key", { profileName, keyRef, key });
}

export function deleteKey(profileName: string, keyRef: string): Promise<KeyAnswer> {
  return invoke<KeyAnswer>("delete_key", { profileName, keyRef });
}

export function keyState(profileName: string, keyRef: string): Promise<KeyAnswer> {
  return invoke<KeyAnswer>("key_state", { profileName, keyRef });
}

/** 画面の編集が使う頼み。撮影用の見本（preview）では作り物に差し替える。 */
export type EditApi = {
  venue: typeof venue;
  setVenue: typeof setVenue;
  freshOutputId: typeof freshOutputId;
  inputEdit: typeof inputEdit;
  listDevices: typeof listDevices;
  saveKey: typeof saveKey;
  deleteKey: typeof deleteKey;
  keyState: typeof keyState;
};

export const EDIT_API: EditApi = { venue, setVenue, freshOutputId, inputEdit, listDevices, saveKey, deleteKey, keyState };

// ---- 本番の記録（L7、#13）。型は中核の `crates/core/src/log.rs` と窓の `src-tauri/src/records.rs` に合わせる。

export type Named = { id: string; label: string };

export type What =
  | { kind: "session_started"; profile_name: string; outputs: Named[] }
  | { kind: "session_stopped" }
  | { kind: "started" }
  | { kind: "not_connected" }
  | { kind: "dropped"; others_sending: boolean }
  | { kind: "back"; tries: number }
  | { kind: "stopped" }
  | { kind: "failed_auth" }
  | { kind: "failed_start" }
  | { kind: "capture_restarting" }
  | { kind: "capture_back" }
  | { kind: "capture_failed" }
  | { kind: "sender_gap" }
  | { kind: "encoder_switched"; from: EncoderId; to: EncoderId }
  | { kind: "encoder_failing"; encoder: EncoderId }
  | { kind: "congested" }
  | { kind: "uncongested" }
  | { kind: "standby_started"; profile_name: string }
  | { kind: "standby_stopped" }
  | { kind: "took_over"; why: "lost" | "main_failing"; return_seen: "not_set" | "receiving" | "not_receiving" | "unknown" }
  | { kind: "peer_took_over" }
  | { kind: "handed_back" };

export type Tone = "done" | "attention" | "retrying" | "failed";

export type RecordItem = { time: string; at_ms: number; output: string | null; what: What; seconds: number | null; tone: Tone };

export type RecordRow = {
  label: string;
  idle: boolean;
  segments: { from: number; to: number; kind: "sending" | "retrying" | "idle" }[];
  marks: { x: number; tone: Tone }[];
};

export type RecordView = {
  profile_name: string | null;
  started_ms: number | null;
  live: boolean;
  ticks: { x: number; label: string }[];
  rows: RecordRow[];
  items: RecordItem[];
  unreadable: number;
};

export type SettingsProblem = "unreadable" | "out_of_range";

export type RecordReply = { view: RecordView; keep_days: { Ok: number } | { Err: SettingsProblem } };

export type RecordError = { kind: "no_folder" } | { kind: "io" } | { kind: "out_of_range" };

export type CsvTable = {
  headers: [string, string, string, string];
  rows: { at_ms: number; output: string; text: string; seconds: number | null }[];
};

export type Exported = { kind: "saved" } | { kind: "cancelled" };

export function recordView(): Promise<RecordReply> {
  return invoke<RecordReply>("record_view");
}

export function saveRecordCsv(table: CsvTable): Promise<Exported> {
  return invoke<Exported>("save_record_csv", { table });
}

export function setKeepDays(days: number): Promise<void> {
  return invoke<void>("set_keep_days", { days });
}

/** 記録の画面が使う頼み。撮影用の見本（preview）では作り物に差し替える。 */
export type RecordApi = { recordView: typeof recordView; saveRecordCsv: typeof saveRecordCsv; setKeepDays: typeof setKeepDays };

export const RECORD_API: RecordApi = { recordView, saveRecordCsv, setKeepDays };
