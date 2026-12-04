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
  ["no_compressor", "ja"], ["no_return", "ja"], ["test_signal", "en"], ["stopping", "en"], ["unknown", "ja"],
  ["no_venue", "en"], ["worst", "en"], ["worst", "ja"], ["L3", "ja"],
];

mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 760 }, deviceScaleFactor: 1 });
let problems = 0;
for (const [scene, lang] of SHOTS) {
  await page.goto(`${base}?scene=${scene}&lang=${lang}`);
  await page.evaluate(() => document.fonts.ready);
  const found = await page.evaluate(() => {
    const els = [...document.querySelectorAll("#root *")].filter((e) => e.children.length === 0 && e.textContent.trim() !== "");
    const spill = els
      .filter((e) => getComputedStyle(e).textOverflow !== "ellipsis" && (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1))
      .filter((e) => getComputedStyle(e).display !== "inline")
      .map((e) => `spill: ${e.textContent.slice(0, 40)}`);
    const boxes = els.map((e) => ({ t: e.textContent.slice(0, 30), r: e.getBoundingClientRect() })).filter((b) => b.r.width > 0);
    const overlap = [];
    for (let i = 0; i < boxes.length; i++)
      for (let j = i + 1; j < boxes.length; j++) {
        const a = boxes[i].r, b = boxes[j].r;
        if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1)
          overlap.push(`overlap: ${boxes[i].t} / ${boxes[j].t}`);
      }
    const outside = boxes.filter((b) => b.r.right > 1200 || b.r.bottom > 760 || b.r.left < 0).map((b) => `outside: ${b.t}`);
    return [...spill, ...overlap, ...outside];
  });
  problems += found.length;
  const file = join(out, `${scene}-${lang}.png`);
  await page.screenshot({ path: file });
  console.log(`${file}${found.length ? "\n  " + found.join("\n  ") : ""}`);
}
await browser.close();
console.log(problems === 0 ? "no spilled or overlapping text" : `${problems} problem(s)`);
process.exit(problems === 0 ? 0 : 1);
