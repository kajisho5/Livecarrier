#!/usr/bin/env bash
# アプリのリリースに並べる、同梱の FFmpeg のソース・組み立ての設定・ライセンスの文を集める（#20）。
# 使い方: scripts/release/ffmpeg_sources.sh <置くフォルダ>
# - FFmpeg のソースと署名は、このリポジトリのリリース（ffmpeg/PINNED.md の「長く置く場所」）から取り、
#   その SHA256SUMS.txt と ffmpeg/versions.env の値で照らす
# - 組み立ての設定（configure の行）とライセンスの文は、同じリリースの zip から取り出す
# - libsrt（MPL-2.0）のソースは、ffmpeg/versions.env に固定したコミットのものを GitHub から取る
# どれかが取れない・合わないときは失敗で終わる。鍵は要らない（公開のダウンロードの URL から取る）。
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../../ffmpeg/versions.env
. "$root/ffmpeg/versions.env"
# shellcheck source=../../ffmpeg/sha256.sh
. "$root/ffmpeg/sha256.sh"

out="${1:?置くフォルダを指定してください}"
# 下で別のフォルダへ移ってから書くので、絶対パスにしておく
mkdir -p "$out"
out="$(cd "$out" && pwd)"
row="$(grep -E '^\| 長く置く場所 \|' "$root/ffmpeg/PINNED.md")"
tag="$(printf '%s' "$row" | grep -oE 'ffmpeg-[0-9][0-9.]*[0-9]' | head -1)"
base="$(printf '%s' "$row" | grep -oE 'https://github\.com/[^/ ]+/[^/ ]+/releases/tag/' | head -1)"
[ "$tag" = "ffmpeg-$FFMPEG_VERSION" ] || { echo "失敗: PINNED.md の札（$tag）と versions.env（$FFMPEG_VERSION）が違います" >&2; exit 1; }
dl="${base%tag/}download/$tag"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

get() { curl -fsSL --retry 3 -o "$work/$1" "$dl/$1"; }
get SHA256SUMS.txt
for f in "$FFMPEG_TARBALL" "$FFMPEG_TARBALL.asc" ffmpeg-devel.asc \
         "ffmpeg-$FFMPEG_VERSION-windows-x86_64.zip" "ffmpeg-$FFMPEG_VERSION-macos-arm64.zip"; do
  get "$f"
  want="$(awk -v f="$f" '$2 == f {print $1}' "$work/SHA256SUMS.txt")"
  have="$(cd "$work" && sha256 "$f" | cut -d' ' -f1)"
  [ -n "$want" ] && [ "$want" = "$have" ] || { echo "失敗: $f の SHA-256 がリリースの SHA256SUMS.txt と合いません" >&2; exit 1; }
done
# ソースは versions.env に固定した値とも照らす
[ "$(cd "$work" && sha256 "$FFMPEG_TARBALL" | cut -d' ' -f1)" = "$FFMPEG_SHA256" ] || { echo "失敗: FFmpeg のソースが versions.env の値と合いません" >&2; exit 1; }
cp "$work/$FFMPEG_TARBALL" "$work/$FFMPEG_TARBALL.asc" "$work/ffmpeg-devel.asc" "$out/"

# 組み立ての設定とライセンスの文（実行ファイルは入れない。アプリの中にあるため）
py=python3; command -v python3 >/dev/null 2>&1 || py=python
info="$work/ffmpeg-$FFMPEG_VERSION-build-info"
for target in windows-x86_64 macos-arm64; do
  mkdir -p "$work/x-$target" "$info/$target"
  "$py" -m zipfile -e "$work/ffmpeg-$FFMPEG_VERSION-$target.zip" "$work/x-$target"
  cp "$work/x-$target/configure-line.txt" "$info/$target/"
  cp -R "$work/x-$target/licenses" "$info/$target/"
done
(cd "$work" && "$py" -m zipfile -c "$out/ffmpeg-$FFMPEG_VERSION-build-info.zip" "ffmpeg-$FFMPEG_VERSION-build-info")

# libsrt のソース（MPL-2.0 は、配る人がソースを手に入れられるようにすることを求める）
srt="srt-${SRT_TAG#v}-${SRT_COMMIT:0:12}.tar.gz"
curl -fsSL --retry 3 -o "$out/$srt" "${SRT_REPO%.git}/archive/$SRT_COMMIT.tar.gz"
# 中身が固定したコミットのものか（GitHub の tar.gz の先頭のフォルダ名にコミットが入る）
first="$(tar -tzf "$out/$srt" | awk 'NR == 1')"
[ "$first" = "srt-$SRT_COMMIT/" ] || { echo "失敗: libsrt のソースが固定したコミットのものではありません" >&2; exit 1; }

(cd "$out" && sha256 "$FFMPEG_TARBALL" "$FFMPEG_TARBALL.asc" ffmpeg-devel.asc "ffmpeg-$FFMPEG_VERSION-build-info.zip" "$srt" > THIRD-PARTY-SHA256SUMS.txt)
ls -la "$out"
