# 画面の撮影用の見本データ

画面（`src/view`）を、見本と同じ架空のデータで描いて撮影するためのページ。製品には入らない（`npm run build` は `index.html` だけを組み立て、`scripts/check_no_samples.mjs` が確かめる）。

- 開き方：`npx vite` を動かし、`http://localhost:1420/preview/index.html?scene=L1&lang=en` を開く
- 撮影：`node scripts/shoot_screens.mjs`（Playwright はリポジトリの外のものを使う）
