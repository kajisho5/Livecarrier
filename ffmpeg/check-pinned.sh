#!/usr/bin/env bash
# 組み立てた実行ファイルの指紋（SHA-256）が、ffmpeg/PINNED.md に固定した値と同じかを確かめる。
# 使い方: ffmpeg/check-pinned.sh <windows-x86_64|macos-arm64> <出力先のフォルダ>
# 違っていたら失敗で終わる。固定した値を書き換えるのは、検証を通した専用の変更だけ。
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
target="${1:?対象（windows-x86_64 か macos-arm64）を指定してください}"
out="${2:?出力先のフォルダを指定してください}"

# PINNED.md の「実行ファイルの指紋（SHA-256）」の表の「| windows-x86_64 | ffmpeg.exe | `<64桁>` |」の行から読む
# （「署名を除いた中身の指紋」の表は、組み立てたものとは比べない）
row="$(awk '/^### /{on = ($0 == "### 実行ファイルの指紋（SHA-256）")} on' "$here/PINNED.md" | grep -E "^\| *$target *\|" || true)"
pinned="$(grep -oE '[0-9a-f]{64}' <<<"$row" || true)"
if [ "$(wc -l <<<"$pinned")" -ne 1 ] || [ -z "$pinned" ]; then
  echo "失敗: ffmpeg/PINNED.md に $target の SHA-256 が1つだけ書かれている必要があります" >&2
  exit 1
fi
built="$(awk '{ print $1 }' "$out/SHA256SUMS.txt")"

echo "固定した値: $pinned"
echo "今回の値:   $built"
if [ "$pinned" != "$built" ]; then
  echo "失敗: 今回組み立てたものは、固定したものと同じではありません" >&2
  exit 1
fi
echo "一致しました"
