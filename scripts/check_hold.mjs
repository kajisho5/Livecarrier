// 停止は 1 秒押し続けたときだけ効くことを、見本の画面で確かめる（#12）。Playwright はリポジトリの外のものを使う。
// 使い方：別の端末で `npx vite` を動かしてから `node scripts/check_hold.mjs`。
import { createRequire } from "node:module";
import { execSync } from "node:child_process";
import { join } from "node:path";

const require = createRequire(join(execSync("npm root -g").toString().trim(), "_"));
const { chromium } = require("playwright");
const base = process.env.PREVIEW_URL ?? "http://localhost:1420/preview/index.html";

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 760 } });
await page.goto(`${base}?scene=L2&lang=en`);
const button = page.getByRole("button", { name: "Hold to stop Example Live", exact: true });
const stopped = () => page.evaluate(() => window.stopped.slice());
const problems = [];
const expect = (what, ok) => {
  console.log(`${ok ? "ok" : "NG"}: ${what}`);
  if (!ok) problems.push(what);
};

await button.click();
expect("a click does not stop", (await stopped()).length === 0);

const box = await button.boundingBox();
await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
await page.mouse.down();
await page.waitForTimeout(600);
await page.mouse.up();
await page.waitForTimeout(600);
expect("letting go after 0.6 s does not stop", (await stopped()).length === 0);

await page.mouse.down();
await page.waitForTimeout(1150);
expect("holding for 1 s stops", JSON.stringify(await stopped()) === '["a"]');
await page.mouse.up();

await button.focus();
await page.keyboard.down("Space");
await page.waitForTimeout(400);
await page.keyboard.up("Space");
await page.waitForTimeout(800);
expect("a short Space does not stop", (await stopped()).length === 1);
await page.keyboard.down("Space");
await page.waitForTimeout(1150);
await page.keyboard.up("Space");
expect("holding Space for 1 s stops", (await stopped()).length === 2);

await browser.close();
if (problems.length > 0) process.exit(1);
