// 撮影用の見本データ（製品には入らない）。名前はすべて架空のもの。
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import type { Compress, Detail, InputView, Line, Mark, Protocol, Row, Screen, Slot, Top } from "../src/backend";
import { WORDS, type Lang } from "../src/text";
import { Board } from "../src/view/Board";
import "../src/index.css";

type Kind = "ok" | "retrying" | "idle" | "ready" | "missing" | "unknown_key" | "connecting" | "key_rejected" | "could_not_start";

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

const INPUT: InputView = { video_device: "Delta Capture 4K", audio_device: "Nimbus Audio 8", width: 1920, height: 1080, fps: "59.94", bitrate_kbps: 6000 };
const NVENC: Compress = { kind: "chosen", label: "NVENC" };

function screen(top: Top, rows: Row[], o: Partial<Screen> = {}): Screen {
  const onAir = top.kind === "on_air" || top.kind === "stopping";
  const trunk: Line = o.trunk ?? (onAir ? "flowing" : "idle");
  return {
    venue: "Sample Venue A",
    top,
    action: top.kind === "on_air" ? "stop_all" : top.kind === "ready" ? "start_all" : null,
    input: INPUT,
    compress: NVENC,
    return_video: { kind: "from", label: "Example Live" },
    trunk,
    rows: reach(rows, trunk),
    ...o,
    ...(o.rows ? { rows: reach(o.rows, trunk) } : {}),
  };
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
    screen({ kind: "not_ready" }, FOUR(["ready", "missing", "unknown_key", "ready"]), { compress: { kind: "checking" } }),
  no_compressor: () => screen({ kind: "not_ready" }, FOUR(["ready", "ready", "ready", "ready"]), { compress: { kind: "none_works" } }),
  no_return: () => screen(ON_AIR, FOUR(["ok", "ok", "ok", "ok"]), { return_video: { kind: "not_set" } }),
  test_signal: () =>
    screen({ kind: "ready" }, FOUR(["ready", "ready", "ready", "ready"]), {
      input: { ...INPUT, video_device: null, audio_device: null, width: 1280, height: 720, fps: "30", bitrate_kbps: 3000 },
    }),
  stopping: () => screen({ kind: "stopping" }, FOUR(["ok", "ok", "ok", "ok"]).map((r) => ({ ...r, button: null })), { action: null }),
  unknown: () => screen({ kind: "unknown" }, FOUR(["unknown_key", "unknown_key", "unknown_key", "unknown_key"])),
  no_venue: () =>
    screen({ kind: "no_venue" }, [], { venue: null, input: null, return_video: null }),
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

const q = new URLSearchParams(location.search);
const lang = (q.get("lang") === "ja" ? "ja" : "en") as Lang;
const make = SCENES[q.get("scene") ?? "L1"] ?? SCENES.L1;
const s = make();
if (lang === "ja" && s.venue === "Sample Venue A") s.venue = "サンプル会場A";
const notice = q.get("notice") === "1" ? WORDS[lang].order({ kind: "refused", reason: { kind: "key_missing" } }) : null;
const noop = () => {};

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Board s={s} lang={lang} words={WORDS[lang]} notice={notice} on={{ startAll: noop, stopAll: noop, start: noop, stop: noop }} />
  </StrictMode>,
);
