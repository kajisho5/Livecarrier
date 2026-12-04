#!/usr/bin/env bash
# FFmpeg の実行ファイルそのものの指紋（SHA-256）が、ffmpeg/PINNED.md に固定した値と同じかを確かめる（#52）。
# 使い方: ffmpeg/check-file.sh <windows-x86_64|macos-arm64> <実行ファイル>
# 「実行ファイルの指紋（SHA-256）」の表と比べる。違っていたら失敗で終わる。
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
target="${1:?対象（windows-x86_64 か macos-arm64）を指定してください}"
file="${2:?実行ファイルを指定してください}"

row="$(awk '/^### /{on = ($0 == "### 実行ファイルの指紋（SHA-256）")} on' "$here/PINNED.md" | grep -E "^\| *$target *\|" || true)"
pinned="$(grep -oE '[0-9a-f]{64}' <<<"$row" || true)"
if [ "$(wc -l <<<"$pinned")" -ne 1 ] || [ -z "$pinned" ]; then
  echo "失敗: ffmpeg/PINNED.md に $target の SHA-256 が1つだけ書かれている必要があります" >&2
  exit 1
fi
if command -v sha256sum >/dev/null; then
  got="$(sha256sum "$file" | awk '{ print $1 }')"
else
  got="$(shasum -a 256 "$file" | awk '{ print $1 }')"
fi

echo "$target 固定した値: $pinned"
echo "$target このファイル: $got"
if [ "$pinned" != "$got" ]; then
  echo "失敗: $file は、固定した FFmpeg と同じではありません" >&2
  exit 1
fi
echo "一致しました"
