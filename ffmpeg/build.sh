#!/usr/bin/env bash
# 同梱する FFmpeg を組み立てる。
# 使い方: ffmpeg/build.sh <windows-x86_64|macos-arm64> <ソースのフォルダ> <作業フォルダ> <出力先のフォルダ>
#   ソースのフォルダ: fetch-source.sh が署名を確かめて置いた場所
#   作業フォルダ:     空のフォルダ。部品と FFmpeg をここで組み立てる
#   出力先のフォルダ: 実行ファイル、組み立ての設定、ライセンスを置く
#
# 決まり（CLAUDE.md、docs/design.ja.md 5章）:
#   - --enable-gpl と --enable-nonfree は付けない
#   - 自動で見つけて入れる動きを切り（--disable-autodetect）、入れるものを1つずつ指定する。
#     指定した部品が入れられないときは configure が失敗で止まる（黙って外れない）
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=versions.env
. "$here/versions.env"
# shellcheck source=sha256.sh
. "$here/sha256.sh"

target="${1:?組み立てる対象（windows-x86_64 か macos-arm64）を指定してください}"
src_dir="$(cd "${2:?ソースのフォルダを指定してください}" && pwd)"
mkdir -p "${3:?作業フォルダを指定してください}" "${4:?出力先のフォルダを指定してください}"
work="$(cd "$3" && pwd)"
out="$(cd "$4" && pwd)"

case "$target" in
  windows-x86_64) exe=ffmpeg.exe ;;
  macos-arm64) exe=ffmpeg ;;
  *) echo "失敗: 対象は windows-x86_64 か macos-arm64 です（指定: ${target}）" >&2; exit 1 ;;
esac

if [ -n "$(ls -A "$work")" ]; then
  echo "失敗: 作業フォルダが空ではありません: $work" >&2
  exit 1
fi

# 組み立てた時刻を実行ファイルに入れない（毎回同じものができるようにする）
export SOURCE_DATE_EPOCH

jobs="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"
deps="$work/deps"
mkdir -p "$deps/include" "$deps/lib/pkgconfig" "$out/licenses"

# cmake に渡すフォルダの書き方。Windows の cmake は D:/... の形で受け取る
native_path() {
  if [ "$target" = windows-x86_64 ]; then cygpath -m "$1"; else printf '%s\n' "$1"; fi
}

# 固定したタグを取り、中身が固定したコミットと同じことを確かめる
fetch_pinned() {
  local name="$1" repo="$2" tag="$3" commit="$4"
  shift 4
  git clone --quiet --depth 1 --branch "$tag" "$@" "$repo" "$work/$name"
  local got
  got="$(git -C "$work/$name" rev-parse HEAD)"
  if [ "$got" != "$commit" ]; then
    echo "失敗: $name の $tag が固定したコミットと違います（固定: ${commit}、取得: ${got}）" >&2
    exit 1
  fi
  echo "$name: ${tag}（${commit}）"
}

cmake_common=(-DCMAKE_BUILD_TYPE=Release "-DCMAKE_INSTALL_PREFIX=$(native_path "$deps")" -DCMAKE_INSTALL_LIBDIR=lib)
if [ "$target" = macos-arm64 ]; then
  cmake_common+=(-DCMAKE_OSX_ARCHITECTURES=arm64 "-DCMAKE_OSX_DEPLOYMENT_TARGET=$MACOS_MIN")
fi

# ---- FFmpeg のソース（もう一度 SHA-256 を確かめてから開く） ----
(cd "$src_dir" && echo "$FFMPEG_SHA256  $FFMPEG_TARBALL" | sha256 -c -)
tar -xf "$src_dir/$FFMPEG_TARBALL" -C "$work"
ff="$work/ffmpeg-$FFMPEG_VERSION"
if [ "$(cat "$ff/RELEASE")" != "$FFMPEG_VERSION" ]; then
  echo "失敗: ソースのバージョンが $FFMPEG_VERSION ではありません（$(cat "$ff/RELEASE")）" >&2
  exit 1
fi

# ---- libsrt（SRT） ----
# 暗号の部品は入れない（ENABLE_ENCRYPTION=OFF）。理由は ffmpeg/PINNED.md の「SRT の暗号」。
fetch_pinned srt "$SRT_REPO" "$SRT_TAG" "$SRT_COMMIT"
srt_args=(-DENABLE_SHARED=OFF -DENABLE_STATIC=ON -DENABLE_APPS=OFF -DENABLE_ENCRYPTION=OFF -DENABLE_STDCXX_SYNC=ON)
if [ "$target" = windows-x86_64 ]; then
  # libsrt は C++ の実行時の部品（libstdc++ など）の名前を srt.pc に書き出す。その中の libgcc_s は
  # 「別のファイルに頼る」形のもので、1つにまとめる（-static）ときにぶつかる。
  # 書き出しを止め、C++ の実行時の部品は FFmpeg の側で --extra-libs=-lstdc++ として渡す
  srt_args+=(-DENABLE_CXX_DEPS=OFF)
fi
cmake -S "$work/srt" -B "$work/srt-build" "${cmake_common[@]}" "${srt_args[@]}"
cmake --build "$work/srt-build" --parallel "$jobs"
cmake --install "$work/srt-build"
cp "$work/srt/LICENSE" "$out/licenses/libsrt-LICENSE.txt"

if [ "$target" = windows-x86_64 ]; then
  # ---- libvpl（h264_qsv） ----
  fetch_pinned libvpl "$VPL_REPO" "$VPL_TAG" "$VPL_COMMIT"
  # MinGW で組み立てられるようにする手直し（理由は ffmpeg/PINNED.md の「手直し」）
  git -C "$work/libvpl" apply "$here/patches/libvpl-mingw-wcscpy_s.patch"
  cmake -S "$work/libvpl" -B "$work/libvpl-build" "${cmake_common[@]}" \
    -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTS=OFF -DBUILD_EXAMPLES=OFF -DINSTALL_EXAMPLES=OFF
  cmake --build "$work/libvpl-build" --parallel "$jobs"
  cmake --install "$work/libvpl-build"
  cp "$work/libvpl/LICENSE" "$out/licenses/libvpl-LICENSE.txt"

  # ---- nv-codec-headers（h264_nvenc。ヘッダーだけ） ----
  fetch_pinned nv-codec-headers "$NVH_REPO" "$NVH_TAG" "$NVH_COMMIT"
  make -C "$work/nv-codec-headers" install "PREFIX=$deps"
  # ライセンスは各ヘッダーの先頭に書かれている（MIT）。その部分を写して残す
  sed -n '1,/\*\//p' "$work/nv-codec-headers/include/ffnvcodec/nvEncodeAPI.h" \
    >"$out/licenses/nv-codec-headers-LICENSE.txt"

  # ---- AMF（h264_amf。ヘッダーだけ） ----
  fetch_pinned amf "$AMF_REPO" "$AMF_TAG" "$AMF_COMMIT" --filter=blob:none --sparse
  git -C "$work/amf" sparse-checkout set amf/public/include
  mkdir -p "$deps/include/AMF"
  cp -R "$work/amf/amf/public/include/." "$deps/include/AMF/"
  cp "$work/amf/LICENSE.txt" "$out/licenses/AMF-LICENSE.txt"
fi

# ---- FFmpeg ----
# 両方のOSで同じもの
configure_args=(
  --disable-autodetect
  --disable-iconv
  --disable-debug
  --disable-doc
  --disable-ffplay
  --disable-ffprobe
  --disable-shared
  --enable-static
  --pkg-config-flags=--static
  --enable-libsrt
)
case "$target" in
  windows-x86_64)
    configure_args+=(
      --arch=x86_64
      --target-os=mingw32
      --enable-schannel
      --enable-mediafoundation
      --enable-d3d11va
      --enable-dxva2
      --enable-ffnvcodec
      --enable-nvenc
      --enable-amf
      --enable-libvpl
      --extra-cflags=-I../deps/include
      "--extra-ldflags=-static -Wl,--no-insert-timestamp"
      --extra-libs=-lstdc++
    )
    ;;
  macos-arm64)
    configure_args+=(
      --arch=arm64
      --enable-securetransport
      --enable-avfoundation
      --enable-videotoolbox
      "--extra-cflags=-mmacosx-version-min=$MACOS_MIN"
      "--extra-objcflags=-mmacosx-version-min=$MACOS_MIN"
      "--extra-ldflags=-mmacosx-version-min=$MACOS_MIN"
    )
    ;;
esac

export PKG_CONFIG_PATH="$deps/lib/pkgconfig"
cd "$ff"
if ! ./configure "${configure_args[@]}"; then
  echo "---- ffbuild/config.log の終わり ----" >&2
  tail -n 80 ffbuild/config.log >&2
  echo "失敗: configure が止まりました。指定した部品のどれかを入れられません" >&2
  exit 1
fi
make -j "$jobs"

# ---- 出力 ----
cp "$ff/$exe" "$out/$exe"
printf './configure' >"$out/configure-line.txt"
printf ' %q' "${configure_args[@]}" >>"$out/configure-line.txt"
printf '\n' >>"$out/configure-line.txt"
cp "$ff/LICENSE.md" "$out/licenses/FFmpeg-LICENSE.md"
cp "$ff/COPYING.LGPLv2.1" "$out/licenses/FFmpeg-COPYING.LGPLv2.1.txt"

echo "できたもの: $out/$exe"
