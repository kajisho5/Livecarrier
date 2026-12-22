# Livecarrier

配信の「送出だけ」をするソフト。検証済みの FFmpeg を同梱し、入力を配信先へ送る。送っている映像と、配信先から受け取り直した映像を並べて見られる。

設計書とデザインは承認済みで、実装は 2026-12-04 に始まっている。**`ROADMAP.md` の順に進める。** いまどこかも `ROADMAP.md` で確かめる。

## 最初に読むもの

1. `docs/design.ja.md`（設計書。迷ったらここが正）
2. `DESIGN.md`（見た目の決まり）と `docs/design/screens/`（画面の見本。見た目はここが正）
3. `ROADMAP.md`（順番と、いまどこか）
4. 取り組むイシューの本文（「やらないこと」まで読む）

## 守ること

- **送出以外の機能を入れない。** 切り替え、合成、テロップ、編集、録画の編集、プラグイン、コメント表示は作らない。頼まれていない機能・他サービス連携も足さない
- **同梱の FFmpeg を勝手に変えない。** バージョン・組み立て方・ファイルの指紋は `ffmpeg/PINNED.md` に固定する。変えるのは検証を通した専用の変更だけ
- **配信キーを漏らさない。** 設定ファイル・記録・画面・エラー文・テストの出力に平文で出さない。FFmpeg に渡す行を記録するときは必ず伏せ字にする（`core` の伏せ字関数を通す）
- **推測で埋めない。** 状態は「確認できた」か「分からない」。分からないものを「正常」と出さない。戻りの映像が未設定なら「未設定」と出す
- **監視は送出を止めない。** 監視の処理が落ちても、送出の処理には触れない
- **通信は、利用者が設定した配信先、戻りのURL、二重化の相手（LANの中）だけ。** 利用状況の送信、自動更新の確認はしない
- **ごまかさない。** テストを通すためだけのエラーの握りつぶし、雑な代用品、型のごまかしは禁止。原因を直す
- 設計書にない判断が必要になったら、作り進めずにイシューへ質問を書いて止まる
- サンプル・テストデータは架空の名前（Delta Capture 4K、Nimbus Audio 8、Example Live、サンプル会場A）
- 文章では「版」を使わず「バージョン」と書く
- 日本語の文（画面の文言、説明書、設計書）を書いたり直したりしたら、yomiyasu（https://github.com/nanaism/yomiyasu ）の手順で見直す。意味・条件・言い切りの強さは変えない
- git のコミットの作者メールは `info@seventh-well.com`

## 見た目の仕上げ

`.claude/skills/` に、画面と LP の動き・崩れ・ずれを見直すスキルを入れてある（emilkowalski/skills の写し。元とライセンスは `.claude/skills/README.md`）。

- 窓の中身（`src`）や LP を作ったり直したりしたら、出す前に次で見直す
  - 動きがあれば `review-animations`。要らない動きは `remove-animations` で減らす
  - いちばん悪いデータで崩れないかを `break-ui` で試す（架空の名前を使う）
  - LP は `fix-layout-shift` で読み込み中のずれを、`mobile-native` で iPhone での見え方を確かめる
- スキルの助言と `DESIGN.md`・画面の見本が食い違ったら、`DESIGN.md` と見本に従う。たとえば飾りの影は付けず、正常なときは色を出さない
- `DESIGN.md` は Livecanary・Livenest と同じ内容にしている。`learn-taste` などで決まりを足すときは、3つのリポジトリをそろえて直す
- `pick-ui-library` や `animate` が勧める部品集を足すのも、ほかの依存と同じ扱いにする。設計書に書いてから足す
- `fix-layout-shift` の測定の道具（playwright-core）は `package.json` に足さない。リポジトリの外で動かす

## つくり

- `crates/core`：現場ファイル、FFmpeg に渡す行の組み立て、進み具合の読み取り、状態の移り変わり、つなぎ直しの決まり、伏せ字。OSに依らずテストできる。判断はすべてここ
- `src-tauri`：窓と、FFmpeg の起動・停止・見張り。中核を呼ぶだけ
- `src`：窓の中身（React）
- `ffmpeg`：同梱する FFmpeg の組み立て方と固定の記録
- `docs`：設計書、画面の見本、検証の記録
- `assets/logo`：ロゴとアプリのアイコン

## 確かめ方

- `cargo test -p livecarrier-core`、`cargo clippy -p livecarrier-core --all-targets -- -D warnings`
- `npm run build`
- アプリ本体の組み立てと起動の確認は GitHub Actions（`.github/workflows/build.yml`、Windows・macOS）で行う。実機の確認は人が行い、`docs/verification/` に残す
- 画面を変えたら実際に開いて撮影して確認する

## リリース

`Cargo.toml` と `package.json` のバージョンを揃えて上げ、`docs/release-notes/<バージョン>.md` を書く。main に入ると、そのバージョンの札（タグ）がまだ無いときだけ自動でリリースされる。メジャーバージョンは自動では上げない。
