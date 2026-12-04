#!/usr/bin/env bash
# 同梱する FFmpeg を取り、指紋を ffmpeg/PINNED.md と照らす（#52）。GitHub Actions で使う。
# 使い方: ffmpeg/fetch-pinned.sh <windows-x86_64|macos-arm64> <置くフォルダ> [workflow「FFmpeg」の実行番号]
# - 実行番号がなければ、このリポジトリのリリース（PINNED.md の「長く置く場所」）から取る
# - 実行番号があれば、その実行の成果物から取る（固定し直す前の検証のため。成果物は 90 日で消える）
# どちらも、取った実行ファイルの指紋が PINNED.md と違えば失敗で終わる。
# リリースは公開のダウンロードの URL から取る（鍵は要らない。kajisho5/runway の共通ワークフローの中でも動く）。
# 成果物から取るときだけ、環境変数 GH_TOKEN が要る。
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
target="${1:?対象（windows-x86_64 か macos-arm64）を指定してください}"
dest="${2:?置くフォルダを指定してください}"
run="${3:-}"
exe=ffmpeg; [ "$target" = windows-x86_64 ] && exe=ffmpeg.exe

# 「長く置く場所」の行に書いた札（例：ffmpeg-8.1.4）
row="$(grep -E '^\| 長く置く場所 \|' "$here/PINNED.md")"
tag="$(printf '%s' "$row" | grep -oE 'ffmpeg-[0-9][0-9.]*[0-9]' | head -1)"
[ -n "$tag" ] || { echo "失敗: ffmpeg/PINNED.md に「長く置く場所」の札が見つかりません" >&2; exit 1; }
# 同じ行に書いたリリースのページの URL（https://github.com/<持ち主>/<リポジトリ>/releases/tag/<札>）
base="$(printf '%s' "$row" | grep -oE 'https://github\.com/[^/ ]+/[^/ ]+/releases/tag/' | head -1)"
[ -n "$base" ] || { echo "失敗: ffmpeg/PINNED.md の「長く置く場所」にリリースの URL が見つかりません" >&2; exit 1; }

mkdir -p "$dest"
if [ -n "$run" ]; then
  echo "workflow「FFmpeg」の実行 $run の成果物から取ります"
  gh run download "$run" --name "ffmpeg-$target" --dir "$dest"
else
  zip="ffmpeg-${tag#ffmpeg-}-$target.zip"
  echo "リリース $tag の $zip から取ります"
  tmp="$(mktemp -d)"
  curl -fsSL --retry 3 -o "$tmp/$zip" "${base%tag/}download/$tag/$zip"
  py=python3; command -v python3 >/dev/null && python3 -c '' 2>/dev/null || py=python
  "$py" -m zipfile -e "$tmp/$zip" "$dest"
  rm -rf "$tmp"
fi
chmod +x "$dest/$exe"
"$here/check-file.sh" "$target" "$dest/$exe"
