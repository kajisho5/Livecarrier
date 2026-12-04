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
export function windowReady(shownName: string, version: string): Promise<void> {
  return invoke<void>("window_ready", { name: shownName, version });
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
  | { kind: "stopping" };

export type Detail =
  | { kind: "about"; key: Key | null }
  | { kind: "connecting" }
  | { kind: "dropped"; at: string | null; next_try_sec: number | null }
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

export type InputView = {
  video_device: string | null;
  audio_device: string | null;
  width: number;
  height: number;
  fps: string;
  bitrate_kbps: number;
};

export type ReturnView = { kind: "not_set" } | { kind: "from"; label: string };

export type Screen = {
  venue: string | null;
  top: Top;
  action: "start_all" | "stop_all" | null;
  input: InputView | null;
  compress: Compress;
  return_video: ReturnView | null;
  trunk: Line;
  rows: Row[];
};

export function screen(): Promise<Screen> {
  return invoke<Screen>("screen");
}

/** 操作を受けなかった理由。`refused` の `reason.kind` は中核の `Refusal`。 */
export type OrderError =
  | { kind: "refused"; reason: { kind: string } }
  | { kind: "no_sender" }
  | { kind: "no_venue" }
  | { kind: "no_encoder" }
  | { kind: "busy" };

export function startAll(): Promise<void> {
  return invoke<void>("start_all");
}

export function stopAll(): Promise<void> {
  return invoke<void>("stop_all");
}

export function startOutput(outputId: string): Promise<void> {
  return invoke<void>("start_output", { outputId });
}

export function stopOutput(outputId: string): Promise<void> {
  return invoke<void>("stop_output", { outputId });
}
