# 同梱する FFmpeg の固定

Livecarrier に同梱する FFmpeg の記録。ここに書いたものだけを同梱する。
変えるのは、検証を通した専用の変更だけ（`CLAUDE.md`、`docs/design.ja.md` 5章）。

確認日：2026-12-04

## 固定したもの

| 項目 | 値 |
|---|---|
| FFmpeg のバージョン | 8.1.4 |
| ライセンス | LGPL 2.1 以降（`--enable-gpl`、`--enable-nonfree`、`--enable-version3` は付けていない） |
| 組み立てた場所 | GitHub Actions の workflow「FFmpeg」（`.github/workflows/ffmpeg.yml`） |
| 長く置く場所 | このリポジトリのリリース `ffmpeg-8.1.4`（https://github.com/kajisho5/Livecarrier/releases/tag/ffmpeg-8.1.4 ）。workflow「FFmpeg release」（`.github/workflows/ffmpeg-release.yml`）が、固定した実行の成果物を写して作る。実行ファイル、ソース、組み立ての設定、ライセンスの文を置く。中身は差し替えない（#52） |
| 固定した実行 | 実行番号 47262321195（https://github.com/kajisho5/Livecarrier/actions/runs/47262321195 ） |
| そのときのコミット | `7f940bf65402ad88050ea23ecd5a745b2ba7a0ca` |

### 実行ファイルの指紋（SHA-256）

| 対象 | ファイル | SHA-256 |
|---|---|---|
| windows-x86_64 | ffmpeg.exe | `c4dd2ce577d013320643e9134244ebd2be4e447fdc8711141574f7abf7c8e830` |
| macos-arm64 | ffmpeg | `42dfdcf4467ae20e63d2e88ccffcd149796264d3e04d8274f890b2fe0a7b9e40` |

上の値は、固定した実行の成果物（`ffmpeg-windows-x86_64`、`ffmpeg-macos-arm64`）に入っている実行ファイルの値。
workflow は組み立てるたびに、できた実行ファイルの値をこの表と比べる。違っていたら失敗で止まる（`ffmpeg/check-pinned.sh`）。

### 署名を除いた中身の指紋（macOS、#53）

| 対象 | ファイル | 署名を除いた SHA-256 |
|---|---|---|
| macos-arm64 | ffmpeg | `0d71e9201db71aee2ba04828e0be5a08ade12912895a9fc64f8e76d77b1470ee` |

macOS では、アプリを組み立てるとき（Tauri）と配るとき（kajisho5/runway）に署名が付け直され、ファイル全体の値が変わる。
そのため送出役は、署名の部分を除いた中身の値で照らす。除くのは、署名そのもの、署名の大きさの欄、署名を含む `__LINKEDIT` の大きさの欄だけ（`crates/core/src/macho.rs`）。
上の値は、上の表の実行ファイル（全体の値 `42dfdcf4…`）から求めた。署名を付け直しても同じ値になることは、GitHub Actions の macOS で確かめる（`.github/workflows/build.yml`）。

### 同じものをもう一度作れるか

別々の実行で、同じ値の実行ファイルができることを確かめた（2026-12-04）。

| 対象 | 同じ値になった実行 |
|---|---|
| windows-x86_64 | 47262321195、47264575186（2回） |
| macos-arm64 | 47260307038、47262321195、47264575186（3回） |

- 同じ値になるのは、道具（コンパイラーなど）のバージョンが同じあいだだけ。Windows の道具（MSYS2）は、組み立てのたびに最新のものを取っている。Mac の道具は GitHub Actions の `macos-15` に入っているもの。どちらもバージョンを固定していない
- 道具が新しくなると、できる実行ファイルの値が変わり、workflow は「固定した値と違う」で止まる。そのときは、検証を通した専用の変更で固定をやり直す
- 上の実行で使った道具：Windows は GCC 16.2.0（MSYS2 の Rev7）、Mac は Apple clang 17.0.0（clang-1700.0.13.5）。全部の一覧は成果物の `reports/toolchain.txt`
- Windows では、組み立てた時刻が実行ファイルに入らないようにしている（`SOURCE_DATE_EPOCH` と `-Wl,--no-insert-timestamp`）。これを入れる前の実行（47260307038）では、同じ設定でも値が毎回変わった

## ソース

| 項目 | 値 |
|---|---|
| 取得元 | https://ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz |
| 署名 | https://ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz.asc |
| ソースの SHA-256 | `8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac` |
| 署名鍵 | https://ffmpeg.org/ffmpeg-devel.asc |
| 署名鍵の指紋 | `FCF986EA15E6E293A5644F10B4322F04D67658D8` |

- 8.1.4 が公式の一覧にあることを https://ffmpeg.org/download.html で確かめた（2026-12-04）。この日の一覧は、9.1（2026-11-20）、9.0.3、8.1.4（2026-11-30）、8.0.4、7.1.6、6.1.7、5.1.10、4.4.9。
- 署名鍵の指紋は、同じページに載っている値と同じ。
- workflow は組み立てのたびに、公式サイトからソースと署名を取り、次の2つを確かめる（`ffmpeg/fetch-source.sh`）。どちらかが合わなければ止まる。
  - 署名が正しく、署名した鍵の指紋が上の値と同じ
  - ソースの SHA-256 が上の値と同じ

## 組み立ての設定

入れるものを1つずつ指定している。自動で見つけて入れる動きは切ってある（`--disable-autodetect`）。指定した部品が入れられないときは、黙って外れずに失敗で止まる。

### Windows（x86_64）

```
./configure --disable-autodetect --disable-iconv --disable-debug --disable-doc --disable-ffplay --disable-ffprobe --disable-shared --enable-static --pkg-config-flags=--static --enable-libsrt --arch=x86_64 --target-os=mingw32 --enable-schannel --enable-mediafoundation --enable-d3d11va --enable-dxva2 --enable-ffnvcodec --enable-nvenc --enable-amf --enable-libvpl --extra-cflags=-I../deps/include --extra-ldflags=-static\ -Wl\,--no-insert-timestamp --extra-libs=-lstdc++
```

- 道具：MSYS2 の UCRT64（GCC）。バージョンは成果物の `reports/toolchain.txt` に残している
- `-static`：ほかのファイルに頼らず動くようにする。頼っているのは Windows に最初から入っているものだけ（成果物の `reports/linked-libraries.txt`）
- `--enable-d3d11va`、`--enable-dxva2`：h264_qsv と h264_amf が映像を GPU に渡すときに使う Windows の機能
- `-Wl,--no-insert-timestamp`：実行ファイルに組み立てた時刻を入れない

### macOS（arm64）

```
./configure --disable-autodetect --disable-iconv --disable-debug --disable-doc --disable-ffplay --disable-ffprobe --disable-shared --enable-static --pkg-config-flags=--static --enable-libsrt --arch=arm64 --enable-securetransport --enable-avfoundation --enable-videotoolbox --extra-cflags=-mmacosx-version-min=11.0 --extra-objcflags=-mmacosx-version-min=11.0 --extra-ldflags=-mmacosx-version-min=11.0
```

- 道具：GitHub Actions の `macos-15` に入っている Xcode（Apple clang）。バージョンは成果物の `reports/toolchain.txt` に残している
- 動かせる一番古い macOS：11.0
- 頼っているのは macOS に最初から入っているものだけ（成果物の `reports/linked-libraries.txt`）

## 入っているもの

workflow が実行ファイルを実際に動かして確かめている（`ffmpeg/check-build.sh`）。1つでも欠けると失敗で止まる。

| 種類 | Windows | macOS |
|---|---|---|
| 映像の圧縮 | h264_nvenc、h264_qsv、h264_amf、h264_mf | h264_videotoolbox |
| 音声の圧縮 | aac（FFmpeg 内蔵） | aac（FFmpeg 内蔵） |
| 入力の機器 | dshow、lavfi | avfoundation、lavfi |
| 送る方式 | rtmp、rtmps、srt、https、tls | rtmp、rtmps、srt、https、tls |
| RTMPS・HTTPS の暗号（TLS） | Windows 標準（schannel） | macOS 標準（securetransport） |
| 出力の形式 | flv、hls、mpegts | flv、hls、mpegts |
| 入力の形式（戻りの映像） | hls、flv | hls、flv |
| テスト信号・判定の部品 | testsrc2、sine、blackdetect、freezedetect、silencedetect | 同じ |

入れていないもの：x264、x265 など GPL の部品。ffplay、ffprobe。説明書。

ここで確かめたのは「部品が入っていること」まで。そのPCで実際に圧縮できるかは、GPU とドライバーによる（イシュー #3、#19）。

## 一緒に組み立てた部品

どれも公式の置き場から、固定したタグを取っている。取ったあとで、中身が固定したコミットと同じことを確かめる（`ffmpeg/build.sh`）。固定の値は `ffmpeg/versions.env`。

| 部品 | 使い道 | タグ | コミット | ライセンス | 対象 |
|---|---|---|---|---|---|
| libsrt | SRT | v1.5.7 | `899348d8318eb9a3c5a5b6ec43c4a1114288773a` | MPL-2.0 | 両方 |
| libvpl | h264_qsv | v2.17.0 | `d77f9195cf495b937631607333288fd917ae8939` | MIT | Windows |
| nv-codec-headers | h264_nvenc（ヘッダーだけ） | n12.1.14.0 | `1889e62e2d35ff7aa9baca2bceb14f053785e6f1` | MIT | Windows |
| AMF | h264_amf（ヘッダーだけ） | v1.5.0 | `afed28d37aca1938da2eedc50599bb3535a987ec` | MIT | Windows |

- 置き場：https://github.com/Haivision/srt 、https://github.com/intel/libvpl 、https://github.com/FFmpeg/nv-codec-headers 、https://github.com/GPUOpen-LibrariesAndSDKs/AMF
- ライセンスの文は、成果物の `licenses/` に入れている
- nv-codec-headers を n12.1.14.0 にした理由：ヘッダーが新しいほど、新しい NVIDIA のドライバーが必要になる。FFmpeg 8.1.4 の `configure` が最初に探す範囲（12.1.14.0 以上）のうち、一番古いものを選んだ。このタグの README には、Windows のドライバーは 531.61 以降が必要と書かれている
- AMF を v1.5.0 にした理由：FFmpeg 8.1.4 の `configure` が求めるのは 1.4.36 以上。ただし v1.4.36 のヘッダー（`components/DisplayCapture.h`）は C として読めず、FFmpeg 8.1.4 の組み立てが止まる（実際に止まった）。組み立てが通る一番古いタグが v1.5.0
- Windows の実行ファイルには、GCC と MinGW-w64 の土台（libstdc++、libgcc、winpthreads、MinGW-w64 の実行時の部品）も一緒にまとめてある。libvpl と libsrt が C++ で書かれているため

### 手直し

- `ffmpeg/patches/libvpl-mingw-wcscpy_s.patch`（libvpl、1行）：古い Visual C++ 向けの置き換え（`wcscpy_s` を別の関数に読み替える）が、Visual C++ ではない GCC でも働いてしまい、MinGW-w64 のヘッダーとぶつかって組み立てが止まる。Visual C++ のときだけ働くように条件を直した。動きは変えていない

## libsrt（SRT）を LGPL のビルドに入れてよいか

結論：libsrt そのものは入れてよい。根拠は次のとおり。

- FFmpeg の公式の法務ページ（https://ffmpeg.org/legal.html ）には、libsrt についての記載がない（2026-12-04 に確認）。このページが求めているのは、`--enable-gpl` と `--enable-nonfree` を付けないことと、GPL の部品（例として libx264）を使わないこと
- FFmpeg 8.1.4 のソースに入っている `LICENSE.md`（https://github.com/FFmpeg/FFmpeg/blob/n8.1.4/LICENSE.md ）は、GPL が必要な部品、LGPL 3 への切り替えが必要な部品、配れなくなる部品を挙げている。libsrt はどれにも入っていない
- 同じソースの `configure` でも、libsrt は GPL・nonfree・version3 のどの一覧にも入っていない（ふつうの外部の部品の一覧にある）。`--enable-libsrt` だけで組み立てた実行ファイルの `-L` の表示は LGPL 2.1 以降のまま（成果物の `reports/license.txt`）
- libsrt のライセンスは MPL-2.0（https://github.com/Haivision/srt/blob/v1.5.7/LICENSE ）。「二次ライセンスと両立しない」という但し書き（Exhibit B）は付いていない
- MPL-2.0 の本文（https://www.mozilla.org/en-US/MPL/2.0/ ）は、1.12 で LGPL 2.1 以降を二次ライセンスに挙げ、3.3 で二次ライセンスの作品と1つにまとめて配ることを認めている。Mozilla の説明（https://www.mozilla.org/en-US/MPL/2.0/FAQ/ ）の Q14 も、(L)GPL の作品と組み合わせられると書いている

守ること：MPL-2.0 は、libsrt のソースを入手できるようにすることを求める。配るときに、上のタグのソースの場所を示す（イシュー #20）。

### SRT の暗号（合言葉つきの SRT）は入っていない

libsrt は、合言葉つきの SRT（暗号化）のために暗号の部品を別に必要とする。選べるのは OpenSSL、GnuTLS、mbedTLS、Botan。

- OpenSSL 3 と mbedTLS は Apache License 2.0。FFmpeg の `LICENSE.md` は、Apache License 2.0 は LGPL 2.1 と両立せず、組み合わせるには `--enable-version3`（LGPL 3 への切り替え）が必要と書いている
- 設計書（5.2）は LGPL 2.1 以降のまま使うと決めている。合言葉つきの SRT を使うかどうかは設計書に書かれていない

そのため、暗号の部品を入れずに libsrt を組み立てた（`ENABLE_ENCRYPTION=OFF`）。SRT で送ること・受けることはできる。合言葉（passphrase）を付けた SRT はできない。
合言葉つきの SRT が必要かどうか、必要ならどの方法にするかは、イシュー #1 に質問として書いた（まだ決まっていない）。

## 分かっていること・まだ決めていないこと

- 成果物の保存は 90 日まで（GitHub Actions の上限）。そのため、アプリの組み立て（`.github/workflows/build.yml`）と検証の workflow は、上の「長く置く場所」のリリースから取り、指紋をこの表と照らしてから使う（`ffmpeg/fetch-pinned.sh`、#52）。リリースは main での実行 47269242248 の成果物（2027-03-04 13:48（日本時間）に消える）を写して作った
- macOS の実行ファイルに署名を付け直すと、SHA-256 は変わる。配るときの署名（kajisho5/runway）のあとで、そのため、起動時の照合には署名を除いた中身の値を使う（上の「署名を除いた中身の指紋」、イシュー #53）。Mac のアプリを組み立てるとき、Tauri も署名を付け直している（PR #51 で確認）
- macOS の TLS（securetransport）は、Apple が「非推奨」としている機能を使っている。組み立てのときに警告が出る。macOS 15 の環境では組み立てられ、一覧にも出ている
- 配るときに必要なもの（FFmpeg のソース、この設定の文書、ライセンスの表示）のうち、ソースは成果物 `ffmpeg-source`、設定は成果物の `configure-line.txt`、ライセンスの文は成果物の `licenses/` にある。配布物への入れ方はイシュー #20
- 実際の配信先へ送れるか、GPU で圧縮できるかは、ここでは確かめていない（イシュー #2、#3、#19）
