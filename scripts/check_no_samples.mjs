// 見本用のデータが製品に入っていないことを確かめる（#11）。`npm run build` のあとに動かす。
// 組み立てた窓の中身（dist）に、見本の架空の名前が1つでもあれば失敗にする。
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const SAMPLE_NAMES = [
  "Example Live",
  "Sample Venue",
  "Sample Tube",
  "Demo Stream",
  "Delta Capture",
  "Nimbus Audio",
  "サンプル会場",
  "example.invalid",
];

function files(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

const dist = process.argv[2] ?? "dist";
const found = [];
let checked = 0;
for (const path of files(dist)) {
  if (!/\.(html|js|css|json|svg|txt)$/.test(path)) continue;
  checked += 1;
  const text = readFileSync(path, "utf8");
  for (const name of SAMPLE_NAMES) {
    if (text.includes(name)) found.push(`${path}: ${name}`);
  }
}
if (checked === 0) {
  console.error(`no built files in ${dist}`);
  process.exit(1);
}
if (found.length > 0) {
  console.error("sample data is in the built window:\n" + found.join("\n"));
  process.exit(1);
}
console.log(`no sample data in ${checked} built file(s)`);
