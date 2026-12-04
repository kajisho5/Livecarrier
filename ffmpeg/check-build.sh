#!/usr/bin/env bash
# 組み立てた FFmpeg を実際に動かして、決まりどおりかを確かめる。
# 使い方: ffmpeg/check-build.sh <windows-x86_64|macos-arm64> <出力先のフォルダ>
#   出力先のフォルダにある実行ファイルを動かし、同じフォルダの reports/ に出力を残す。
#   1つでも合わなければ、全部の結果を出してから失敗で終わる。
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=versions.env
. "$here/versions.env"
# shellcheck source=sha256.sh
. "$here/sha256.sh"

target="${1:?対象（windows-x86_64 か macos-arm64）を指定してください}"
out="$(cd "${2:?出力先のフォルダを指定してください}" && pwd)"

case "$target" in
  windows-x86_64)
    exe="$out/ffmpeg.exe"
    encoders="h264_nvenc h264_qsv h264_amf h264_mf aac"
    devices="dshow lavfi"
    ;;
  macos-arm64)
    exe="$out/ffmpeg"
    encoders="h264_videotoolbox aac"
    devices="avfoundation lavfi"
    ;;
  *) echo "失敗: 対象は windows-x86_64 か macos-arm64 です（指定: ${target}）" >&2; exit 1 ;;
esac
protocols="rtmp rtmps srt https tls file"
muxers="flv hls mpegts"
demuxers="hls flv"
filters="testsrc2 sine blackdetect freezedetect silencedetect"
# GPL の部品が紛れ込んでいないこと
forbidden_encoders="libx264 libx264rgb libx265 libxvid"

rep="$out/reports"
mkdir -p "$rep"
bad=0
ok() { echo "OK    $*"; }
ng() { echo "NG    $*"; bad=1; }

# 実行して出力を残す。動かなければその場で終わる（以降の確認ができないため）
run() {
  local name="$1"
  shift
  if ! "$exe" -hide_banner "$@" >"$rep/$name.txt" 2>"$rep/$name.stderr.txt"; then
    echo "失敗: ffmpeg $* を実行できません" >&2
    cat "$rep/$name.stderr.txt" >&2
    exit 1
  fi
  # 空の stderr は残さない
  [ -s "$rep/$name.stderr.txt" ] || rm -f "$rep/$name.stderr.txt"
}

run version -version
run buildconf -buildconf
run encoders -encoders
run protocols -protocols
run muxers -muxers
run demuxers -demuxers
run devices -devices
run filters -filters
run license -L

# 一覧の中に、その名前が1つの語として載っているか
# -encoders、-muxers、-devices、-filters は「印 名前 説明」の形。印の次の語を見る
listed() { awk -v n="$2" '$2 == n { found = 1 } END { exit !found }' "$rep/$1.txt"; }
# -protocols は、Input: と Output: の下に名前だけが並ぶ
proto_listed() {
  awk -v n="$2" -v sec="$1" '
    /^Input:/ { cur = "in"; next }
    /^Output:/ { cur = "out"; next }
    cur == sec && $1 == n { found = 1 }
    END { exit !found }' "$rep/protocols.txt"
}

# ---- バージョン ----
if head -n 1 "$rep/version.txt" | grep -q "^ffmpeg version $FFMPEG_VERSION "; then
  ok "バージョンは $FFMPEG_VERSION"
else
  ng "バージョンが $FFMPEG_VERSION ではない: $(head -n 1 "$rep/version.txt")"
fi

# ---- ライセンス ----
for flag in --enable-gpl --enable-nonfree --enable-version3; do
  if grep -q -- "$flag" "$rep/version.txt" "$rep/buildconf.txt"; then
    ng "組み立ての設定に $flag がある"
  else
    ok "組み立ての設定に $flag がない"
  fi
done
if grep -q "GNU Lesser General Public" "$rep/license.txt" && grep -q "version 2.1 of the License" "$rep/license.txt"; then
  ok "ffmpeg -L の表示は LGPL 2.1 以降"
else
  ng "ffmpeg -L の表示が LGPL 2.1 以降ではない"
fi
for e in $forbidden_encoders; do
  if listed encoders "$e"; then ng "入れてはいけない部品 $e がある"; else ok "$e は入っていない"; fi
done

# ---- 入っているはずのもの ----
for e in $encoders; do
  if listed encoders "$e"; then ok "圧縮の部品 $e"; else ng "圧縮の部品 $e がない"; fi
done
for p in $protocols; do
  if proto_listed out "$p"; then ok "送る方式 $p"; else ng "送る方式 $p がない"; fi
done
for p in srt rtmp https; do
  if proto_listed in "$p"; then ok "受ける方式 $p"; else ng "受ける方式 $p がない"; fi
done
for m in $muxers; do
  if listed muxers "$m"; then ok "出力の形式 $m"; else ng "出力の形式 $m がない"; fi
done
for d in $demuxers; do
  # 1つの行に複数の名前が「,」で並ぶことがある
  if awk -v n="$d" '{ k = split($2, a, ","); for (i = 1; i <= k; i++) if (a[i] == n) f = 1 } END { exit !f }' "$rep/demuxers.txt"; then
    ok "入力の形式 $d"
  else
    ng "入力の形式 $d がない"
  fi
done
for d in $devices; do
  if listed devices "$d"; then ok "入力の機器 $d"; else ng "入力の機器 $d がない"; fi
done
for f in $filters; do
  if listed filters "$f"; then ok "テスト信号・判定の部品 $f"; else ng "テスト信号・判定の部品 $f がない"; fi
done

# ---- ほかのファイルに頼らず動くか（どのPCでも同じものが動くため） ----
case "$target" in
  windows-x86_64)
    objdump -p "$exe" | awk '/DLL Name:/ { print $3 }' | sort -f >"$rep/linked-libraries.txt"
    # Windows に最初から入っているものだけを許す
    allowed='^(advapi32|avicap32|bcrypt|crypt32|gdi32|kernel32|mf|mfplat|mfuuid|ncrypt|ole32|oleaut32|psapi|secur32|shell32|shlwapi|user32|ws2_32|wsock32|api-ms-win-crt-[a-z0-9-]+)\.dll$'
    extra="$(grep -Eiv "$allowed" "$rep/linked-libraries.txt" || true)"
    ;;
  macos-arm64)
    otool -L "$exe" | tail -n +2 | awk '{ print $1 }' | sort >"$rep/linked-libraries.txt"
    # macOS に最初から入っているものだけを許す
    extra="$(grep -Ev '^(/usr/lib/|/System/Library/Frameworks/)' "$rep/linked-libraries.txt" || true)"
    arch="$(lipo -archs "$exe")"
    if [ "$arch" = arm64 ]; then ok "実行ファイルは arm64"; else ng "実行ファイルが arm64 ではない: $arch"; fi
    otool -l "$exe" | awk '/LC_BUILD_VERSION/ { f = 1 } f && /minos/ { print $2; exit }' >"$rep/macos-min.txt"
    if [ "$(cat "$rep/macos-min.txt")" = "$MACOS_MIN" ]; then
      ok "動かせる一番古い macOS は $MACOS_MIN"
    else
      ng "動かせる一番古い macOS が $MACOS_MIN ではない: $(cat "$rep/macos-min.txt")"
    fi
    ;;
esac
if [ -z "$extra" ]; then
  ok "OS に最初から入っているものだけに頼っている"
else
  ng "OS に最初から入っていないものに頼っている: $(echo "$extra" | tr '\n' ' ')"
fi

# ---- 指紋 ----
# 書き方をOSに依らず「値  ファイル名」に揃える
(cd "$out" && sha256 "$(basename "$exe")" | awk -v n="$(basename "$exe")" '{ print $1 "  " n }') >"$out/SHA256SUMS.txt"
echo "SHA-256: $(cat "$out/SHA256SUMS.txt")"

if [ "$bad" -ne 0 ]; then
  echo "失敗: 上の NG を直してください" >&2
  exit 1
fi
echo "すべて確認できました"
