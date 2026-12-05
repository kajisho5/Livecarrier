// 撮影用の見本データ（製品には入らない）。名前はすべて架空のもの。
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import type {
  Check,
  Compress,
  Detail,
  EditApi,
  InputEdit,
  InputView,
  Line,
  Mark,
  Picture,
  Problem,
  Protocol,
  RecordApi,
  RecordItem,
  RecordReply,
  RecordRow,
  Row,
  Screen,
  Slot,
  Top,
  OutPicture,
  ReturnPicture,
  VenueFile,
} from "../src/backend";
import { EDIT_WORDS } from "../src/editText";
import { RECORD_WORDS } from "../src/recordText";
import { WORDS, type Lang } from "../src/text";
import { Board, type Opening } from "../src/view/Board";
import { Editor, type Pane } from "../src/view/Editor";
import { Licenses } from "../src/view/Licenses";
import NOTICES from "../src-tauri/THIRD-PARTY-NOTICES.txt?raw";
import { Record } from "../src/view/Record";
import "../src/index.css";
import outSample from "./out-sample.jpg";

type Kind = "ok" | "congested" | "retrying" | "idle" | "ready" | "missing" | "unknown_key" | "connecting" | "key_rejected" | "could_not_start";

const flat = (v: number) => Array.from({ length: 60 }, (_, i) => Math.max(1, v + Math.round(Math.sin(i * 1.7) * 14)));

function trail(history: number[], now: "retrying" | "stopped" | null): Row["trail"] {
  const kinds = [...Array(60 - Math.min(60, history.length)).fill("quiet"), ...history.slice(-60).map((v) => (v > 0 ? "sent" : "quiet"))];
  if (now) {
    for (let i = kinds.length - 1; i >= 60 - history.length && kinds[i] === "quiet"; i--) kinds[i] = now;
  }
  const spans: Row["trail"] = [];
  for (const k of kinds) {
    const last = spans[spans.length - 1];
    if (last && last.kind === k) last.seconds += 1;
    else spans.push({ kind: k, seconds: 1 });
  }
  return spans;
}

function row(id: string, label: string, slot: Slot, protocol: Protocol, kind: Kind, kbps = 6010): Row {
  const base = { id, label, slot, protocol, reach: "idle" as Line };
  const idle = (mark: Mark, detail: Detail, button: Row["button"]): Row => ({
    ...base,
    mark,
    line: "idle",
    detail,
    kbps: null,
    history: [],
    trail: trail([], null),
    button,
  });
  switch (kind) {
    case "ok": {
      const h = flat(kbps);
      return { ...base, mark: "ok", line: "flowing", detail: { kind: "about", key: null }, kbps, history: h, trail: trail(h, null), button: "stop" };
    }
    case "congested": {
      // 回線が詰まり、送れる量が落ちている（#45）。送れてはいるので線は流れたまま
      const h = [...flat(kbps).slice(0, 44), ...flat(Math.round(kbps * 0.45)).slice(0, 16)];
      return { ...base, mark: "look", line: "flowing", detail: { kind: "congested", since: "9:41" }, kbps: h[h.length - 1], history: h, trail: trail(h, null), button: "stop" };
    }
    case "retrying": {
      const h = [...flat(kbps).slice(0, 40), 0, 0, ...flat(kbps).slice(0, 13), 3000, 900, 0, 0, 0];
      return {
        ...base,
        mark: "retrying",
        line: "retrying",
        detail: { kind: "dropped", at: "9:41", next_try_sec: 4 },
        kbps: 0,
        history: h,
        trail: trail(h, "retrying"),
        button: "stop",
      };
    }
    case "key_rejected":
    case "could_not_start": {
      const h = [0, 0, 0, 0, 0, 0];
      return { ...base, mark: "stopped", line: "stopped", detail: { kind: kind }, kbps: 0, history: h, trail: trail(h, "stopped"), button: "start" };
    }
    case "connecting":
      return { ...idle("not_yet", { kind: "connecting" }, "stop") };
    case "idle":
      return idle("not_yet", { kind: "not_started" }, "start");
    case "ready":
      return idle("not_yet", { kind: "about", key: "saved" }, "start");
    case "missing":
      return idle("look", { kind: "about", key: "missing" }, null);
    case "unknown_key":
      return idle("not_yet", { kind: "about", key: "unknown" }, null);
  }
}

/** 幹の縦の線（中核の決め方と同じ：この行か下に動いている行があれば幹と同じ線）。 */
function reach(rows: Row[], trunk: Line): Row[] {
  let below = false;
  return rows
    .slice()
    .reverse()
    .map((r) => {
      below ||= r.line !== "idle";
      return { ...r, reach: below ? trunk : "idle" };
    })
    .reverse();
}

const INPUT: InputView = { video_device: "Delta Capture 4K", audio_device: "Nimbus Audio 8", width: 1920, height: 1080, fps: "59.94", bitrate_kbps: 6000, rotate: "none" };
const NVENC: Compress = { kind: "chosen", label: "NVENC" };

const OK_CHECKS: Check[] = [
  { mark: "ok", say: { kind: "capture_found", video: "Delta Capture 4K", audio: "Nimbus Audio 8" } },
  { mark: "ok", say: { kind: "keys_saved" } },
  { mark: "ok", say: { kind: "compressor", compress: NVENC } },
  { mark: "ok", say: { kind: "ffmpeg_verified", version: "8.1.4" } },
];

/** 点検の1項目だけを差し替える（0 取り込み、1 キー、2 圧縮、3 FFmpeg）。 */
/** Livecanary の行（#22）。文は Livecanary の規則の題（架空の例）。 */
const CANARY: Record<string, Check> = {
  clear: { mark: "ok", say: { kind: "canary_clear" } },
  look: { mark: "look", say: { kind: "canary_findings", count: 2, first: { en: "USB power saving is on", ja: "USBの省電力が有効です" } } },
  alert: { mark: "alert", say: { kind: "canary_findings", count: 1, first: { en: "Delta Capture 4K dropped out", ja: "Delta Capture 4K が外れました" } } },
  old: { mark: "unknown", say: { kind: "canary_unknown", why: { kind: "old", minutes: 14 } } },
  long: {
    mark: "alert",
    say: {
      kind: "canary_findings",
      count: 12,
      first: { en: "The graphics driver is older than the one tested with this capture device and may drop frames", ja: "グラフィックのドライバーが、このキャプチャ機器で確かめたものより古く、コマを落とすことがあります" },
    },
  },
};

/** 開始前の試し圧縮の行（#36）。 */
const TRIAL: Record<string, Check> = {
  running: { mark: "unknown", say: { kind: "trial_running", quality: "1080p 59.94" } },
  kept: { mark: "ok", say: { kind: "trial_kept", quality: "1080p 59.94", hundredths: 100 } },
  slow: { mark: "look", say: { kind: "trial_too_slow", quality: "1080p 59.94", hundredths: 82 } },
  unknown: { mark: "unknown", say: { kind: "trial_unknown", quality: "1080p 59.94", why: "failed" } },
  wide: { mark: "look", say: { kind: "trial_too_slow", quality: "4320p 119.88", hundredths: 3 } },
};

/** 予備の方式の試し圧縮の行（#44）。 */
const FALLBACK: Record<string, Check> = {
  running: { mark: "unknown", say: { kind: "fallback_trial_running", label: "Media Foundation", quality: "1080p 59.94" } },
  slow: { mark: "look", say: { kind: "fallback_too_slow", label: "Media Foundation", quality: "1080p 59.94", hundredths: 71 } },
  unknown: { mark: "look", say: { kind: "fallback_unknown", label: "VideoToolbox (CPU)", quality: "1080p 59.94", why: "too_short" } },
};
/** 送っているあいだに予備の方式へ切り替えた時刻（架空、09:12）。 */
const SWITCHED_AT = new Date(2026, 11, 4, 9, 12, 0).getTime();

function checksWith(at: number, c: Check): Check[] {
  return OK_CHECKS.map((x, i) => (i === at ? c : x));
}

function screen(top: Top, rows: Row[], o: Partial<Screen> = {}): Screen {
  const onAir = top.kind === "on_air" || top.kind === "stopping";
  const trunk: Line = o.trunk ?? (onAir ? "flowing" : "idle");
  return {
    venue: "Sample Venue A",
    top,
    action: top.kind === "on_air" ? "locked" : top.kind === "ready" ? "start_all" : null,
    input: INPUT,
    compress: NVENC,
    return_video: { kind: "from", label: "Example Live" },
    trunk,
    rows: reach(rows, trunk),
    awake: top.kind === "on_air" ? "held" : "off",
    compressing: { kind: "as_started" },
    out: top.kind === "on_air" ? { speed_hundredths: 100, dropped_frames: 0 } : { speed_hundredths: null, dropped_frames: null },
    checks: onAir || top.kind === "no_venue" ? [] : OK_CHECKS,
    pair: null,
    ...o,
    ...(o.rows ? { rows: reach(o.rows, trunk) } : {}),
  };
}

/** 中核と同じく、キーのほかの点検が通っていなければ、配信先の「開始」を出さない。 */
function withChecks(s: Screen): Screen {
  const keyKinds = ["keys_saved", "key_missing", "key_unknown", "no_outputs"];
  // Livecanary の行（#22）は知らせるだけで、開始は止めない
  const othersOk = s.checks.filter((c) => !keyKinds.includes(c.say.kind) && !c.say.kind.startsWith("canary_") && !c.say.kind.startsWith("trial_")).every((c) => c.mark === "ok");
  return othersOk ? s : { ...s, rows: s.rows.map((r) => (r.button === "start" ? { ...r, button: null } : r)) };
}

const ON_AIR: Top = { kind: "on_air", seconds: 4368 };
const FOUR = (kinds: [Kind, Kind, Kind, Kind]) => [
  row("a", "Example Live", "main", "srt", kinds[0], 6012),
  row("b", "Example Live B", "backup", "rtmps", kinds[1], 6008),
  row("c", "Sample Tube", "extra", "rtmps", kinds[2], 6010),
  row("d", "Demo Stream", "extra", "rtmp", kinds[3], 5998),
];
const SIX = (kind: Kind) => [
  ...FOUR([kind, kind, kind, kind]),
  row("e", "Example Live C", "extra", "srt", kind, 6004),
  row("f", "Demo Stream 2", "extra", "rtmps", kind, 6001),
];

const SCENES: Record<string, () => Screen> = {
  L1: () => screen(ON_AIR, FOUR(["ok", "ok", "retrying", "idle"])),
  L2: () => screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"])),
  L3: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"])),
  one: () => screen(ON_AIR, [row("a", "Example Live", "main", "srt", "ok", 6012)]),
  three: () => screen(ON_AIR, FOUR(["ok", "retrying", "ok", "ok"]).slice(0, 3)),
  six: () => screen(ON_AIR, SIX("ok")),
  six_ready: () => screen({ kind: "ready" }, SIX("ready")),
  stopped: () => screen(ON_AIR, FOUR(["ok", "key_rejected", "could_not_start", "connecting"])),
  capture_restarting: () => screen(ON_AIR, FOUR(["retrying", "retrying", "idle", "idle"]), { trunk: "retrying" }),
  not_ready: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "missing", "unknown_key", "ready"]), {
      compress: { kind: "checking" },
      checks: [
        OK_CHECKS[0],
        { mark: "look", say: { kind: "key_missing", label: "Example Live B" } },
        { mark: "unknown", say: { kind: "compressor", compress: { kind: "checking" } } },
        OK_CHECKS[3],
      ],
    }),
  no_compressor: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      compress: { kind: "none_works" },
      checks: checksWith(2, { mark: "look", say: { kind: "compressor", compress: { kind: "none_works" } } }),
    }),
  same_name: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      checks: checksWith(0, { mark: "look", say: { kind: "video_same_name", name: "Delta Capture 4K", count: 2 } }),
    }),
  ffmpeg_mismatch: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      checks: checksWith(3, { mark: "look", say: { kind: "ffmpeg_problem", refusal: { kind: "ffmpeg_mismatch" } } }),
    }),
  canary_clear: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, CANARY.clear] }),
  canary_look: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, CANARY.look] }),
  canary_alert: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, CANARY.alert] }),
  canary_unknown: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, CANARY.old] }),
  canary_worst: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "missing", "unknown_key", "ready"]), {
      checks: [
        { mark: "look", say: { kind: "video_missing", name: "Delta Capture 4K Pro Max Ultra HDMI 2.1 (Port 3) とても長い機器の名前" } },
        { mark: "look", say: { kind: "key_missing", label: "Example Live メイン配信 長い名前の配信先 その2" } },
        { mark: "unknown", say: { kind: "compressor", compress: { kind: "unknown" } } },
        { mark: "look", say: { kind: "ffmpeg_problem", refusal: { kind: "ffmpeg_mismatch" } } },
        CANARY.long,
      ],
    }),
  trial_running: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.running, CANARY.clear] }),
  trial_kept: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.kept] }),
  trial_too_slow: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.slow, CANARY.clear] }),
  trial_unknown: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.unknown] }),
  trial_worst: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "missing", "unknown_key", "ready"]), {
      checks: [
        { mark: "look", say: { kind: "video_missing", name: "Delta Capture 4K Pro Max Ultra HDMI 2.1 (Port 3) とても長い機器の名前" } },
        { mark: "look", say: { kind: "key_missing", label: "Example Live メイン配信 長い名前の配信先 その2" } },
        { mark: "unknown", say: { kind: "compressor", compress: { kind: "unknown" } } },
        { mark: "look", say: { kind: "ffmpeg_problem", refusal: { kind: "ffmpeg_mismatch" } } },
        TRIAL.wide,
        CANARY.long,
      ],
    }),
  fallback_running: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.kept, FALLBACK.running] }),
  fallback_too_slow: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.kept, FALLBACK.slow, CANARY.clear] }),
  fallback_unknown: () => screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), { checks: [...OK_CHECKS, TRIAL.kept, FALLBACK.unknown] }),
  congested: () => screen(ON_AIR, FOUR(["ok", "ok", "congested", "ok"])),
  vertical: () => screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { input: { ...INPUT, rotate: "clockwise" } }),
  vertical_test: () =>
    screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      input: { ...INPUT, video_device: null, audio_device: null, rotate: "counterclockwise" },
      checks: [...OK_CHECKS, { mark: "ok", say: { kind: "trial_kept", quality: "1080 × 1920 59.94", hundredths: 100 } }],
    }),
  congested_six: () => screen(ON_AIR, SIX("ok").map((r, i) => (i === 4 ? row(r.id, r.label, r.slot ?? "extra", r.protocol ?? "rtmp", "congested") : r))),
  fallback_switched: () =>
    screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { compressing: { kind: "switched", from: "h264_nvenc", to: "h264_mf", at_ms: SWITCHED_AT } }),
  fallback_failing: () =>
    screen(ON_AIR, FOUR(["retrying", "retrying", "idle", "idle"]), { trunk: "retrying", compressing: { kind: "failing_no_fallback", encoder: "h264_nvenc" } }),
  checks_worst: () =>
    screen({ kind: "not_ready" }, FOUR(["ready", "missing", "unknown_key", "ready"]), {
      checks: [
        { mark: "look", say: { kind: "video_missing", name: "Delta Capture 4K Pro Max Ultra HDMI 2.1 (Port 3) とても長い機器の名前" } },
        { mark: "look", say: { kind: "key_missing", label: "Example Live メイン配信 長い名前の配信先 その2" } },
        { mark: "unknown", say: { kind: "compressor", compress: { kind: "unknown" } } },
        { mark: "look", say: { kind: "ffmpeg_problem", refusal: { kind: "ffmpeg_mismatch" } } },
      ],
    }),
  no_sleep_block: () => screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { awake: "failed" }),
  no_return: () => screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { return_video: { kind: "not_set" } }),
  test_signal: () =>
    screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      input: { ...INPUT, video_device: null, audio_device: null, width: 1280, height: 720, fps: "30", bitrate_kbps: 3000 },
      checks: checksWith(0, { mark: "ok", say: { kind: "test_signal" } }),
    }),
  stopping: () => screen({ kind: "stopping" }, FOUR(["ok", "ok", "ok", "ok"]).map((r) => ({ ...r, button: null })), { action: null }),
  unknown: () =>
    screen({ kind: "unknown" }, FOUR(["unknown_key", "unknown_key", "unknown_key", "unknown_key"]), {
      checks: checksWith(1, { mark: "unknown", say: { kind: "key_unknown", label: "Example Live" } }),
    }),
  no_venue: () =>
    screen({ kind: "no_venue" }, [], { venue: null, input: null, return_video: null }),
  // 二重化（#18、見本 L4）
  L4: () =>
    screen(ON_AIR, FOUR(["ok", "ok", "idle", "idle"]), {
      action: "hand_back",
      pair: { role: "backup-standby", line: { kind: "took_over", at: "9:52", why: "lost", silent_sec: 14 } },
    }),
  took_over_failing: () =>
    screen(ON_AIR, FOUR(["ok", "ok", "idle", "idle"]), {
      action: "hand_back",
      pair: { role: "backup-standby", line: { kind: "took_over", at: "9:52", why: "main_failing", silent_sec: 0 } },
    }),
  standby_ready: () =>
    screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]).map((r) => ({ ...r, button: null })), { action: "standby" }),
  standby_seen: () =>
    screen({ kind: "standing_by" }, FOUR(["ready", "ready", "ready", "ready"]).map((r) => ({ ...r, button: null })), {
      action: "stop_standby",
      pair: { role: "backup-standby", line: { kind: "seen", peer_sending: true, failing_sec: null } },
    }),
  standby_unseen: () =>
    screen({ kind: "standing_by" }, FOUR(["ready", "ready", "ready", "ready"]).map((r) => ({ ...r, button: null })), {
      action: "stop_standby",
      pair: { role: "backup-standby", line: { kind: "unseen", rejected: "bad_mac" } },
    }),
  standby_held: () =>
    screen({ kind: "standing_by" }, FOUR(["ready", "ready", "ready", "ready"]).map((r) => ({ ...r, button: null })), {
      action: "stop_standby",
      pair: { role: "backup-standby", line: { kind: "held", why: "main_failing" } },
    }),
  main_backup_seen: () =>
    screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { pair: { role: "main", line: { kind: "seen", peer_sending: false, failing_sec: null } } }),
  main_peer_took_over: () =>
    screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { pair: { role: "main", line: { kind: "peer_took_over" } } }),
  pair_worst: () =>
    screen(ON_AIR, FOUR(["ok", "retrying", "idle", "idle"]), {
      venue: "サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前",
      action: "hand_back",
      pair: { role: "backup-standby", line: { kind: "took_over", at: "23:59", why: "lost", silent_sec: 86399 } },
    }),
  worst: () =>
    screen(ON_AIR, [
      row("a", "Example Live メイン配信 長い名前の配信先 その2", "main", "srt", "ok", 123456),
      row("b", "W".repeat(40), "backup", "rtmps", "retrying", 6008),
      row("c", "a", "extra", "rtmp", "key_rejected"),
      row("d", "Demo Stream", "extra", "rtmp", "ok", 9),
      row("e", "サンプル会場A の予備の予備", "extra", "srt", "idle"),
      row("f", "Example Live C", "extra", "rtmps", "connecting"),
    ], {
      venue: "サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前",
      input: { ...INPUT, video_device: "Delta Capture 4K Pro Max Ultra HDMI 2.1 (Port 3) とても長い機器の名前" },
      return_video: { kind: "from", label: "Example Live メイン配信 長い名前の配信先 その2" },
    }),
};

// ---------------------------------------------------------------------------
// 現場の編集（L10・L6）の見本

const PICTURES: Picture[] = [
  { width: 1920, height: 1080, fps: "60000/1001", fps_label: "59.94" },
  { width: 1920, height: 1080, fps: "60", fps_label: "60" },
  { width: 1280, height: 720, fps: "30", fps_label: "30" },
];

function venueFile(name: string): VenueFile {
  const out = (id: string, slot: Slot, label: string, protocol: "srt" | "rtmps" | "rtmp", url: string, ret: string | null) => ({
    id,
    slot,
    label,
    protocol,
    url,
    key_ref: id,
    enabled: true,
    return_url: ret,
  });
  return {
    name,
    role: "main",
    input: { kind: "device", video: "Delta Capture 4K", audio: "Nimbus Audio 8" },
    video: { width: 1920, height: 1080, fps: "60000/1001", bitrate_kbps: 6000, keyframe_sec: 2 },
    audio: { bitrate_kbps: 160, sample_rate: 48000, channels: 2 },
    outputs: [
      out("main", "main", "Example Live", "srt", "srt://ingest.example.invalid:9000", "https://cdn.example.invalid/live/a.m3u8"),
      out("backup", "backup", "Example Live B", "rtmps", "rtmps://backup.example.invalid/live", null),
      out("tube", "extra", "Sample Tube", "rtmps", "rtmps://live.example.invalid/app", null),
      out("demo", "extra", "Demo Stream", "rtmp", "rtmp://demo.example.invalid/live", null),
    ],
    monitor: { silence_sec: 10, freeze_sec: 10, black_sec: 10, audio_target_lufs: -24, alarm_sound: true },
  };
}

const FOUND: InputEdit = {
  video_choices: { state: "known", names: ["Delta Capture 4K"] },
  audio_choices: { state: "known", names: ["Nimbus Audio 8"] },
  pictures: PICTURES,
  checks: [
    { mark: "ok", say: { kind: "video_offers", name: "Delta Capture 4K", width: 1920, height: 1080, fps: "59.94" } },
    { mark: "ok", say: { kind: "audio_found", name: "Nimbus Audio 8" } },
    { mark: "ok", say: { kind: "compressor", compress: { kind: "chosen", label: "NVENC" } } },
  ],
};

type EditScene = { v: VenueFile; input: InputEdit; first: Pane; problems?: Problem[]; key?: boolean };

const EDIT_SCENES: Record<string, () => EditScene> = {
  L10: () => ({ v: venueFile("Sample Venue A"), input: FOUND, first: { kind: "input" } }),
  L10_vertical: () => {
    const v = venueFile("Sample Venue A");
    return { v: { ...v, video: { ...v.video, rotate: "clockwise" } }, input: FOUND, first: { kind: "input" } };
  },
  L10_missing: () => ({
    v: venueFile("Sample Venue A"),
    input: {
      ...FOUND,
      checks: [
        { mark: "look", say: { kind: "video_does_not_offer", name: "Delta Capture 4K", width: 1920, height: 1080, fps: "59.94" } },
        { mark: "look", say: { kind: "audio_missing", name: "Nimbus Audio 8" } },
        { mark: "unknown", say: { kind: "compressor", compress: { kind: "checking" } } },
      ],
    },
    first: { kind: "input" },
    problems: [
      { path: "video.bitrate_kbps", kind: { kind: "wrong_type", expected: "integer" } },
      { path: "monitor.silence_sec", kind: { kind: "not_positive" } },
    ],
  }),
  L10_test: () => {
    const v = venueFile("Sample Venue A");
    v.input = { kind: "test" };
    return {
      v,
      input: { ...FOUND, checks: [{ mark: "ok", say: { kind: "test_signal" } }, FOUND.checks[2]] },
      first: { kind: "input" },
    };
  },
  L6: () => ({ v: venueFile("Sample Venue A"), input: FOUND, first: { kind: "output", id: "main" }, key: true }),
  L6_problems: () => {
    const v = venueFile("Sample Venue A");
    v.outputs[1].url = "srt://backup.example.invalid";
    return {
      v,
      input: FOUND,
      first: { kind: "output", id: "backup" },
      problems: [
        { path: "outputs[1].url", kind: { kind: "scheme_mismatch", expected: "rtmps" } },
        { path: "outputs[1].return_url", kind: { kind: "return_scheme_not_allowed" } },
      ],
    };
  },
  L6_worst: () => {
    const v = venueFile("サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前");
    for (let i = 0; i < 8; i++) {
      v.outputs.push({ ...v.outputs[3], id: `dest-${i + 1}`, key_ref: `dest-${i + 1}`, label: `Example Live メイン配信 長い名前の配信先 その${i + 2}` });
    }
    v.outputs[0].label = "W".repeat(40);
    v.outputs[0].url = "srt://ingest.example.invalid:9000?latency=2000000&maxbw=1000000000&a=very-long-option-value";
    return { v, input: FOUND, first: { kind: "output", id: "main" }, key: false };
  },
  // 監視の設定（#16、設計書 8.4）
  monitor: () => ({ v: venueFile("Sample Venue A"), input: FOUND, first: { kind: "monitor" } }),
  monitor_chosen: () => {
    const v = venueFile("Sample Venue A");
    v.outputs[2].return_url = "srt://return.example.invalid:9000";
    v.monitor = { ...v.monitor, watch: "tube", alarm_sound: false, silence_sec: 5 };
    return { v, input: FOUND, first: { kind: "monitor" } };
  },
  // 選んだ配信先に戻りのURLがない：ほかに替えず、そう出す
  monitor_cannot: () => {
    const v = venueFile("Sample Venue A");
    v.monitor = { ...v.monitor, watch: "backup" };
    return { v, input: FOUND, first: { kind: "monitor" } };
  },
  monitor_problems: () => {
    const v = venueFile("Sample Venue A");
    v.monitor = { ...v.monitor, silence_sec: 0, freeze_sec: "1.5", audio_target_lufs: "-2x" };
    return {
      v,
      input: FOUND,
      first: { kind: "monitor" },
      problems: [
        { path: "monitor.silence_sec", kind: { kind: "not_positive" } },
        { path: "monitor.freeze_sec", kind: { kind: "wrong_type", expected: "integer" } },
        { path: "monitor.audio_target_lufs", kind: { kind: "wrong_type", expected: "number" } },
      ],
    };
  },
  monitor_worst: () => {
    const v = venueFile("サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前");
    for (let i = 0; i < 8; i++) {
      v.outputs.push({ ...v.outputs[3], id: `dest-${i + 1}`, key_ref: `dest-${i + 1}`, label: `Example Live メイン配信 長い名前の配信先 その${i + 2}` });
    }
    v.outputs[1].label = "W".repeat(60);
    v.outputs[1].enabled = false;
    v.outputs[1].return_url = "srt://return.example.invalid:9000";
    v.monitor = { silence_sec: 4_294_967_295, freeze_sec: 4_294_967_295, black_sec: 4_294_967_295, audio_target_lufs: -23.5, alarm_sound: true, watch: "backup" };
    return { v, input: FOUND, first: { kind: "monitor" } };
  },
  // 二重化の欄（#18）
  edit_pair_off: () => ({ v: venueFile("Sample Venue A"), input: FOUND, first: { kind: "pair" } }),
  edit_pair_standby: () => {
    const v = venueFile("Sample Venue A");
    v.role = "backup-standby";
    v.pair = { peer: "192.168.10.20:47100", port: 47100, lost_sec: 5, failing_sec: 10, without_return: "stay" };
    return { v, input: FOUND, first: { kind: "pair" }, key: true };
  },
  edit_pair_problems: () => {
    const v = venueFile("Sample Venue A");
    v.role = "backup-standby";
    v.pair = { peer: "203.0.113.5:47100", port: 70000, lost_sec: 0, failing_sec: "1.5", without_return: "take_over" };
    return {
      v,
      input: FOUND,
      first: { kind: "pair" },
      problems: [
        { path: "pair.peer", kind: { kind: "not_lan" } },
        { path: "pair.port", kind: { kind: "bad_port" } },
        { path: "pair.lost_sec", kind: { kind: "not_positive" } },
        { path: "pair.failing_sec", kind: { kind: "wrong_type", expected: "integer" } },
      ],
    };
  },
  edit_pair_worst: () => {
    const v = venueFile("サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前");
    v.role = "backup-hot";
    v.pair = { peer: "[fe80::1234:5678:9abc:def0]:65535", port: 65535, lost_sec: 4_294_967_295, failing_sec: 4_294_967_295, without_return: "take_over" };
    return { v, input: FOUND, first: { kind: "pair" } };
  },
};

// ---- 本番の記録（L7）。日本時間 8:30:00 に始め、いまは 9:42:48（見本と同じ）。
const T0 = Date.UTC(2026, 11, 3, 23, 30, 0);
const SPAN = 75 * 60_000;
const at = (h: number, m: number, sec: number) => T0 + ((h - 8) * 3600 + (m - 30) * 60 + sec) * 1000;
const px = (ms: number) => (ms - T0) / SPAN;
const hms = (ms: number) => {
  const d = new Date(ms + 9 * 3_600_000);
  return `${d.getUTCHours()}:${String(d.getUTCMinutes()).padStart(2, "0")}:${String(d.getUTCSeconds()).padStart(2, "0")}`;
};
const item = (ms: number, output: string | null, what: RecordItem["what"], tone: RecordItem["tone"], seconds: number | null = null): RecordItem => ({
  time: hms(ms),
  at_ms: ms,
  output,
  what,
  seconds,
  tone,
});
const ticks = [0, 15, 30, 45, 60, 75].map((m) => ({ x: m / 75, label: `${8 + Math.floor((30 + m) / 60)}:${String((30 + m) % 60).padStart(2, "0")}` }));
const solid = (label: string): RecordRow => ({ label, idle: false, segments: [{ from: 0, to: 1, kind: "sending" }], marks: [] });
const idleRow = (label: string): RecordRow => ({ label, idle: true, segments: [{ from: 0, to: 1, kind: "idle" }], marks: [] });
const tubeRow = (label: string, live: boolean): RecordRow => ({
  label,
  idle: false,
  segments: [
    { from: 0, to: px(at(9, 14, 28)), kind: "sending" },
    { from: px(at(9, 16, 40)), to: px(at(9, 41, 7)), kind: "sending" },
    ...(live ? [{ from: px(at(9, 41, 7)), to: 1, kind: "retrying" as const }] : [{ from: px(at(9, 41, 7)), to: px(at(9, 41, 7)), kind: "sending" as const }]),
  ],
  marks: [
    { x: px(at(9, 14, 28)), tone: "attention" },
    { x: px(at(9, 41, 7)), tone: live ? "retrying" : "attention" },
  ],
});
const L7_ITEMS = (live: boolean): RecordItem[] => [
  item(at(9, 41, 7), "Sample Tube", { kind: "dropped", others_sending: true }, live ? "retrying" : "attention"),
  item(at(9, 33, 40), "Example Live B", { kind: "uncongested" }, "done", 95),
  item(at(9, 32, 5), "Example Live B", { kind: "congested" }, "attention"),
  item(at(9, 20, 12), null, { kind: "encoder_switched", from: "h264_nvenc", to: "h264_mf" }, "attention"),
  item(at(9, 16, 40), "Sample Tube", { kind: "back", tries: 3 }, "done", 132),
  item(at(9, 14, 28), "Sample Tube", { kind: "dropped", others_sending: false }, "attention"),
  item(at(8, 30, 2), "Example Live B", { kind: "started" }, "done"),
  item(at(8, 30, 0), "Example Live", { kind: "started" }, "done"),
  item(at(8, 30, 0), null, { kind: "session_started", profile_name: "Sample Venue A", outputs: [] }, "done"),
];
const RECORD_SCENES: Record<string, () => { reply: RecordReply; live: boolean }> = {
  L7: () => ({
    live: true,
    reply: {
      keep_days: { Ok: 30 },
      view: {
        profile_name: "Sample Venue A",
        started_ms: T0,
        live: true,
        ticks,
        rows: [solid("Example Live"), solid("Example Live B"), tubeRow("Sample Tube", true), idleRow("Demo Stream")],
        items: L7_ITEMS(true),
        unreadable: 0,
      },
    },
  }),
  L7_done: () => ({
    live: false,
    reply: {
      keep_days: { Ok: 30 },
      view: {
        profile_name: "Sample Venue A",
        started_ms: T0,
        live: false,
        ticks,
        rows: [solid("Example Live"), solid("Example Live B"), tubeRow("Sample Tube", false), idleRow("Demo Stream")],
        items: [
          item(at(9, 45, 0), null, { kind: "session_stopped" }, "done", 4500),
          item(at(9, 45, 0), "Example Live", { kind: "stopped" }, "done", 4500),
          item(at(9, 44, 50), "Sample Tube", { kind: "failed_auth" }, "failed"),
          ...L7_ITEMS(false),
        ],
        unreadable: 0,
      },
    },
  }),
  L7_empty: () => ({ live: false, reply: { keep_days: { Ok: 30 }, view: { profile_name: null, started_ms: null, live: false, ticks: [], rows: [], items: [], unreadable: 0 } } }),
  L7_worst: () => {
    const long = "Example Live メイン配信 長い名前の配信先 とても長い名前";
    const rows = Array.from({ length: 10 }, (_, i) => (i % 3 === 2 ? idleRow(`${long} ${i + 1}`) : i % 3 === 1 ? tubeRow(`${long} ${i + 1}`, true) : solid(`${long} ${i + 1}`)));
    const items: RecordItem[] = [];
    for (let i = 0; i < 30; i++) {
      items.push(item(at(9, 40 - i, 0), `${long} ${i + 1}`, { kind: "back", tries: 27 }, "done", 3600 * 2 + 59 * 60 + 59));
    }
    items.unshift(item(at(9, 41, 0), null, { kind: "sender_gap" }, "attention", 125));
    items.unshift(item(at(9, 42, 0), null, { kind: "capture_failed" }, "failed"));
    items.unshift(item(at(9, 43, 0), null, { kind: "encoder_failing", encoder: "h264_videotoolbox_sw" }, "failed"));
    return {
      live: true,
      reply: {
        keep_days: { Err: "unreadable" },
        view: { profile_name: "サンプル会場A 定例配信 2026 年 12 月 4 日 夜の部 第二部 とても長い現場の名前", started_ms: T0, live: true, ticks, rows, items, unreadable: 3 },
      },
    };
  },
};

const q = new URLSearchParams(location.search);
const lang = (q.get("lang") === "ja" ? "ja" : "en") as Lang;
const sceneName = q.get("scene") ?? "L1";
const noop = () => {};
const root = createRoot(document.getElementById("root")!);
const ew = EDIT_WORDS[lang];

if (sceneName === "licenses" || sceneName === "licenses_failed") {
  // ライセンスの文（#20）。本物の文をそのまま出す
  const load = sceneName === "licenses" ? () => Promise.resolve(NOTICES) : () => Promise.reject(new Error("unreadable"));
  root.render(
    <StrictMode>
      <Licenses lang={lang} ew={ew} venue={lang === "ja" ? "サンプル会場A" : "Sample Venue A"} small={WORDS[lang].topSmall({ kind: "ready" })} load={load} onBack={noop} />
    </StrictMode>,
  );
} else if (sceneName in RECORD_SCENES) {
  const r = RECORD_SCENES[sceneName]();
  if (lang === "ja" && r.reply.view.profile_name === "Sample Venue A") r.reply.view.profile_name = "サンプル会場A";
  const api: RecordApi = {
    recordView: () => Promise.resolve(r.reply),
    saveRecordCsv: () => Promise.resolve({ kind: "cancelled" }),
    setKeepDays: () => Promise.resolve(),
  };
  const words = WORDS[lang];
  const top: Top = { kind: "on_air", seconds: 4368 };
  root.render(
    <StrictMode>
      <Record
        lang={lang}
        rw={RECORD_WORDS[lang]}
        venue={null}
        live={r.live ? { small: words.topSmall(top), big: words.topBig(top) } : null}
        api={api}
        onBack={noop}
      />
    </StrictMode>,
  );
} else if (sceneName in EDIT_SCENES) {
  const e = EDIT_SCENES[sceneName]();
  if (lang === "ja" && e.v.name === "Sample Venue A") e.v.name = "サンプル会場A";
  const s = screen({ kind: "ready" }, []);
  const never = new Promise<never>(() => {});
  const api: EditApi = {
    venue: () => Promise.resolve(e.v),
    setVenue: () => Promise.resolve(),
    freshOutputId: () => Promise.resolve("dest-99"),
    inputEdit: () => Promise.resolve(e.input),
    listDevices: () => never,
    saveKey: () => Promise.resolve({ result: "saved" }),
    deleteKey: () => Promise.resolve({ result: "deleted", existed: true }),
    keyState: () => Promise.resolve({ result: "state", present: e.key ?? false }),
  };
  root.render(
    <StrictMode>
      <Editor s={s} initial={e.v} lang={lang} words={WORDS[lang]} ew={ew} api={api} onDone={noop} first={e.first} shownProblems={e.problems} onLicenses={noop} />
    </StrictMode>,
  );
} else {
  const make = () => withChecks((SCENES[sceneName] ?? SCENES.L1)());
  const s = make();
  if (lang === "ja" && s.venue === "Sample Venue A") s.venue = "サンプル会場A";
  // 送っている映像の監視（#14）。?monitor=starting|stopped で画像のないときを見る
  const monitor = q.get("monitor");
  const picture: OutPicture =
    s.top.kind !== "on_air" && s.top.kind !== "stopping"
      ? { state: "off", url: null, left_db: null, right_db: null }
      : monitor === "starting" || monitor === "stopped"
        ? { state: monitor, url: null, left_db: null, right_db: null }
        : { state: "live", url: outSample, left_db: -14.2, right_db: -16.8 };
  // 戻りの映像の監視（#15）。?return=frozen|worst|not_receiving|waiting|starting|stopped で判定や画像のないときを見る
  const ret = q.get("return");
  const returnPicture: ReturnPicture =
    s.top.kind !== "on_air" && s.top.kind !== "stopping"
      ? { state: "off", url: null, findings: [], alarm: null, sound: false }
      : ret === "starting" || ret === "stopped"
        ? { state: ret, url: null, findings: [], alarm: null, sound: false }
        : ret === "waiting"
          ? { state: "watching", url: null, findings: [], alarm: null, sound: false }
          : ret === "not_receiving"
            ? { state: "watching", url: null, findings: [{ kind: "not_receiving", seconds: 48 }], alarm: null, sound: false }
            : ret === "frozen"
              ? { state: "watching", url: outSample, findings: [{ kind: "frozen", seconds: 12 }], alarm: null, sound: false }
              : ret === "worst"
                ? {
                    state: "watching",
                    url: outSample,
                    findings: [
                      { kind: "frozen", seconds: 3599 },
                      { kind: "black", seconds: 3599 },
                      { kind: "one_side_silent", side: "right", seconds: 86399 },
                    ],
                    alarm: null,
                    sound: false,
                  }
                : { state: "watching", url: outSample, findings: [], alarm: null, sound: false };
  // 上の帯の警報（#16）。?alarm=frozen|ended|worst
  const alarmQ = q.get("alarm");
  const since = new Date(2026, 11, 5, 9, 41).getTime();
  if (alarmQ === "frozen") returnPicture.alarm = { kind: "frozen", label: "Example Live", since_ms: since, seconds: 12, ongoing: true };
  if (alarmQ === "ended") returnPicture.alarm = { kind: "black", label: "Example Live", since_ms: since, seconds: 37, ongoing: false };
  if (alarmQ === "worst")
    returnPicture.alarm = {
      kind: "one_side_silent",
      side: "right",
      label: "Example Live メイン配信 長い名前の配信先 その2",
      since_ms: since,
      seconds: 86399,
      ongoing: true,
    };
  const notice =
    q.get("notice") === "1"
      ? WORDS[lang].order({ kind: "refused", reason: { kind: "key_missing" } })
      : q.get("sound") === "blocked"
        ? WORDS[lang].alarmSoundBlocked
        : null;
  const opening: Opening =
    q.get("opening") === "1"
      ? {
          message: ew.opened({ kind: "problems", problems: [] }) ?? "",
          lines: [
            `outputs[0].url: ${ew.problem({ path: "outputs[0].url", kind: { kind: "secret_in_url" } })}`,
            `outputs[1]: ${ew.problem({ path: "outputs[1]", kind: { kind: "missing" } })}`,
            `video.fps: ${ew.problem({ path: "video.fps", kind: { kind: "bad_fps" } })}`,
          ],
        }
      : null;
  // 止めるが効いた配信先を残す（scripts/check_hold.mjs が読む）
  const w = window as unknown as { stopped?: string[] };
  w.stopped = [];
  const pressed = (id: string) => w.stopped?.push(id);
  root.render(
    <StrictMode>
      <Board
        s={s}
        lang={lang}
        words={WORDS[lang]}
        ew={ew}
        notice={notice}
        opening={opening}
        on={{ startAll: noop, standby: noop, stopStandby: noop, handBack: noop, locked: noop, start: noop, stop: pressed, edit: noop, open: noop, make: noop, record: noop, acknowledge: noop, licenses: noop }}
        recordLabel={RECORD_WORDS[lang].open}
        picture={picture}
        returnPicture={returnPicture}
      />
    </StrictMode>,
  );
}
