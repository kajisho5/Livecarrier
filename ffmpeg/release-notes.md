Livecarrier に同梱する FFmpeg 8.1.4 の置き場です。アプリそのもののリリースではありません。

FFmpeg プロジェクトが配っているものではありません。Livecarrier の開発で、公式のソースから組み立てたものです。

## 入っているもの

| ファイル | 中身 |
|---|---|
| `ffmpeg-8.1.4-windows-x86_64.zip` | Windows（x86_64）の実行ファイル、組み立ての設定（`configure-line.txt`）、ライセンスの文（`licenses/`）、組み立ての記録（`reports/`） |
| `ffmpeg-8.1.4-macos-arm64.zip` | macOS（Apple のシリコン）の、同じ組み合わせ |
| `ffmpeg-8.1.4.tar.xz` | 組み立てに使った FFmpeg のソース（https://ffmpeg.org/releases/ から取ったもの） |
| `ffmpeg-8.1.4.tar.xz.asc`、`ffmpeg-devel.asc` | ソースの署名と、署名した鍵（FFmpeg の公式のもの） |
| `SHA256SUMS.txt` | 上のファイルの SHA-256 |

## ライセンス

- LGPL 2.1 以降で組み立てた（`--enable-gpl`、`--enable-nonfree`、`--enable-version3` は付けていない）
- 一緒に組み込んだ部品（libsrt など）のライセンスの文は、zip の中の `licenses/` にある。部品のソースの取得元とコミットは、リポジトリの `ffmpeg/versions.env` に書いてある
- 組み立ての手順はリポジトリの `ffmpeg/` と `.github/workflows/ffmpeg.yml` にある

## 確かめ方

- 実行ファイルの SHA-256 はリポジトリの `ffmpeg/PINNED.md` に固定してある。アプリを組み立てるときは、ここから取った実行ファイルの値を毎回照らす
- この置き場の中身は差し替えない。FFmpeg を固定し直すときは、別の札で新しく作る
