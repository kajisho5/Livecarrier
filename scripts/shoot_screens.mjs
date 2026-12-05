// 画面を見本のデータで描いて撮影する（#11）。Playwright はリポジトリの外のものを使う（package.json に足さない）。
// 使い方：別の端末で `npx vite` を動かしてから `node scripts/shoot_screens.mjs <出力先>`。
// 撮影のたびに、はみ出した文字（切りそろえていないのに枠からあふれたもの）と、重なった文字を数えて出す。
import { createRequire } from "node:module";
import { execSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(join(execSync("npm root -g").toString().trim(), "_"));
const { chromium } = require("playwright");

const out = process.argv[2] ?? "build/screens";
const base = process.env.PREVIEW_URL ?? "http://localhost:1420/preview/index.html";
const SHOTS = [
  ["L1", "en"], ["L2", "en"], ["L3", "en"], ["L1", "ja"],
  ["one", "en"], ["three", "en"], ["six", "en"], ["six_ready", "ja"],
  ["stopped", "en"], ["stopped", "ja"], ["capture_restarting", "en"], ["not_ready", "en"], ["not_ready", "ja"],
  ["no_compressor", "ja"], ["no_sleep_block", "en"], ["no_sleep_block", "ja"], ["no_return", "ja"], ["test_signal", "en"], ["stopping", "en"], ["unknown", "ja"],
  ["no_venue", "en"], ["worst", "en"], ["worst", "ja"], ["L3", "ja"],
  ["same_name", "en"], ["same_name", "ja"], ["ffmpeg_mismatch", "en"], ["checks_worst", "en"], ["checks_worst", "ja"],
  ["no_venue", "ja"], ["no_venue", "en", "opening=1"], ["no_venue", "ja", "opening=1"],
  ["L10", "en"], ["L10", "ja"], ["L10_missing", "en"], ["L10_missing", "ja"], ["L10_test", "en"],
  ["L6", "en"], ["L6", "ja"], ["L6_problems", "en"], ["L6_problems", "ja"], ["L6_worst", "en"], ["L6_worst", "ja"],
  ["canary_clear", "en"], ["canary_look", "en"], ["canary_look", "ja"], ["canary_alert", "en"], ["canary_alert", "ja"],
  ["canary_unknown", "en"], ["canary_unknown", "ja"], ["canary_worst", "en"], ["canary_worst", "ja"],
  ["trial_running", "en"], ["trial_running", "ja"], ["trial_kept", "en"], ["trial_kept", "ja"], ["trial_too_slow", "en"], ["trial_too_slow", "ja"],
  ["trial_unknown", "en"], ["trial_unknown", "ja"], ["trial_worst", "en"], ["trial_worst", "ja"], ["trial_worst", "ja", "notice=1"], ["trial_worst", "en", "notice=1"], ["trial_too_slow", "ja", "notice=1"],
  ["fallback_running", "en"], ["fallback_running", "ja"], ["fallback_too_slow", "en"], ["fallback_too_slow", "ja"], ["fallback_unknown", "ja"],
  ["L10_vertical", "en"], ["L10_vertical", "ja"], ["vertical", "en"], ["vertical", "ja"], ["vertical_test", "ja"],
  ["congested", "en"], ["congested", "ja"], ["congested_six", "ja"],
  ["fallback_switched", "en"], ["fallback_switched", "ja"], ["fallback_failing", "en"], ["fallback_failing", "ja"], ["fallback_failing", "ja", "notice=1"],
  ["L2", "ja"], ["L2", "en", "monitor=starting"], ["L2", "ja", "monitor=stopped"], ["L2", "en", "monitor=stopped"], ["vertical", "ja", "monitor=stopped"],
  ["L2", "en", "return=frozen"], ["L2", "ja", "return=frozen"], ["L2", "en", "return=worst"], ["L2", "ja", "return=worst"],
  ["L2", "en", "return=not_receiving"], ["L2", "ja", "return=not_receiving"], ["L2", "ja", "return=waiting"],
  ["L2", "en", "return=starting"], ["L2", "ja", "return=stopped"], ["no_return", "ja"],
  ["L2", "en", "return=frozen&alarm=frozen"], ["L2", "ja", "return=frozen&alarm=frozen"], ["L2", "en", "alarm=ended"], ["L2", "ja", "alarm=ended"],
  ["L2", "en", "return=worst&alarm=worst"], ["L2", "ja", "return=worst&alarm=worst&sound=blocked"],
  ["monitor", "en"], ["monitor", "ja"], ["monitor_chosen", "en"], ["monitor_chosen", "ja"], ["monitor_cannot", "en"], ["monitor_cannot", "ja"],
  ["monitor_problems", "en"], ["monitor_problems", "ja"], ["monitor_worst", "en"], ["monitor_worst", "ja"],
  ["edit_pair_off", "en"], ["edit_pair_off", "ja"], ["edit_pair_standby", "en"], ["edit_pair_standby", "ja"],
  ["edit_pair_problems", "en"], ["edit_pair_problems", "ja"], ["edit_pair_worst", "en"], ["edit_pair_worst", "ja"],
  ["licenses", "en"], ["licenses", "ja"], ["licenses_failed", "ja"],
  ["L7", "en"], ["L7", "ja"], ["L7_done", "en"], ["L7_done", "ja"], ["L7_empty", "en"], ["L7_worst", "en"], ["L7_worst", "ja"],
  ["L4", "en"], ["L4", "ja"], ["took_over_failing", "en"], ["took_over_failing", "ja"],
  ["standby_ready", "en"], ["standby_ready", "ja"], ["standby_seen", "en"], ["standby_seen", "ja"],
  ["standby_unseen", "en"], ["standby_unseen", "ja"], ["standby_held", "en"], ["standby_held", "ja"],
  ["main_backup_seen", "en"], ["main_backup_seen", "ja"], ["main_peer_took_over", "en"], ["main_peer_took_over", "ja"],
  ["pair_worst", "en"], ["pair_worst", "ja"], ["L4", "ja", "return=frozen&alarm=frozen"],
];

mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 760 }, deviceScaleFactor: 1 });
let problems = 0;
for (const [scene, lang, extra] of SHOTS) {
  await page.goto(`${base}?scene=${scene}&lang=${lang}${extra ? `&${extra}` : ""}`);
  await page.evaluate(() => document.fonts.ready);
  const found = await page.evaluate(() => {
    const els = [...document.querySelectorAll("#root *")].filter((e) => e.children.length === 0 && e.textContent.trim() !== "");
    const spill = els
      .filter((e) => getComputedStyle(e).textOverflow !== "ellipsis" && (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1))
      .filter((e) => getComputedStyle(e).display !== "inline")
      .map((e) => `spill: ${e.textContent.slice(0, 40)}`);
    // 中身をはみ出させない（スクロールする）親の外にあるものは見えないので、見える部分だけを比べる
    const visible = (e) => {
      let r = e.getBoundingClientRect();
      let box = { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
      for (let p = e.parentElement; p !== null; p = p.parentElement) {
        const st = getComputedStyle(p);
        if (st.overflowX === "visible" && st.overflowY === "visible") continue;
        const c = p.getBoundingClientRect();
        box = { left: Math.max(box.left, c.left), top: Math.max(box.top, c.top), right: Math.min(box.right, c.right), bottom: Math.min(box.bottom, c.bottom) };
      }
      return { ...box, width: box.right - box.left, height: box.bottom - box.top };
    };
    const boxes = els.map((e) => ({ t: e.textContent.slice(0, 30), r: visible(e) })).filter((b) => b.r.width > 0 && b.r.height > 0);
    const overlap = [];
    for (let i = 0; i < boxes.length; i++)
      for (let j = i + 1; j < boxes.length; j++) {
        const a = boxes[i].r, b = boxes[j].r;
        if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1)
          overlap.push(`overlap: ${boxes[i].t} / ${boxes[j].t}`);
      }
    const outside = boxes.filter((b) => b.r.right > 1200 || b.r.bottom > 760 || b.r.left < 0).map((b) => `outside: ${b.t}`);
    // 押す物の真ん中を、ほかの要素が覆っていないか（覆われていると押せない）
    const covered = [...document.querySelectorAll("#root button, #root input, #root select")]
      .map((e) => ({ e, r: visible(e) }))
      .filter(({ r }) => r.width > 0 && r.height > 0)
      .filter(({ e, r }) => {
        const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return top !== null && top !== e && !e.contains(top) && !(e.labels && [...e.labels].some((l) => l.contains(top)));
      })
      .map(({ e }) => `covered: ${(e.getAttribute("aria-label") ?? e.textContent ?? e.tagName).slice(0, 30)}`);
    return [...spill, ...overlap, ...outside, ...covered];
  });
  problems += found.length;
  const file = join(out, `${scene}-${lang}${extra ? "-" + extra.replace(/=1$/, "").replace(/=/g, "_").replace(/&/g, "-") : ""}.png`);
  await page.screenshot({ path: file });
  console.log(`${file}${found.length ? "\n  " + found.join("\n  ") : ""}`);
}
await browser.close();
console.log(problems === 0 ? "no spilled or overlapping text, no covered controls" : `${problems} problem(s)`);
process.exit(problems === 0 ? 0 : 1);
