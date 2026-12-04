#!/usr/bin/env bash
# FFmpeg のソースを公式サイトから取り、署名（PGP）と SHA-256 を確かめる。
# 使い方: ffmpeg/fetch-source.sh <出力先のフォルダ>
# 署名か SHA-256 が合わなければ失敗で終わる。
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=versions.env
. "$here/versions.env"
# shellcheck source=sha256.sh
. "$here/sha256.sh"

out="${1:?出力先のフォルダを指定してください}"
mkdir -p "$out"
cd "$out"

curl -fsSL --retry 3 -o "$FFMPEG_TARBALL" "$FFMPEG_URL"
curl -fsSL --retry 3 -o "$FFMPEG_TARBALL.asc" "$FFMPEG_SIG_URL"
curl -fsSL --retry 3 -o ffmpeg-devel.asc "$FFMPEG_KEY_URL"

# 専用の鍵置き場を使い、もとからある鍵と混ざらないようにする
GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'rm -rf "$GNUPGHOME"' EXIT
gpg --batch --quiet --import ffmpeg-devel.asc

# 「正しい署名」かつ「固定した指紋の鍵の署名」であることを確かめる
status="$(gpg --batch --status-fd 1 --verify "$FFMPEG_TARBALL.asc" "$FFMPEG_TARBALL" 2>gpg-verify.log)" || {
  cat gpg-verify.log >&2
  echo "失敗: 署名を確かめられませんでした" >&2
  exit 1
}
cat gpg-verify.log
if ! grep -q "^\[GNUPG:\] VALIDSIG $FFMPEG_KEY_FPR " <<<"$status"; then
  echo "失敗: 署名した鍵の指紋が、固定した指紋（${FFMPEG_KEY_FPR}）と違います" >&2
  echo "$status" >&2
  exit 1
fi
echo "署名: 正しい（鍵の指紋 ${FFMPEG_KEY_FPR}）"

echo "$FFMPEG_SHA256  $FFMPEG_TARBALL" | sha256 -c -
echo "SHA-256: 固定した値と一致"
