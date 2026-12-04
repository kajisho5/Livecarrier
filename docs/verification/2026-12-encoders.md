# 検証：圧縮の部品の選び方（イシュー #3）

確認日：2026-12-04（日本時間）

設計書 5.3 の順番で、同梱の FFmpeg が使える部品を正しく見つけられるかを確かめた記録。

## まとめ

- 同梱の FFmpeg（8.1.4、指紋は `ffmpeg/PINNED.md` と一致）で確かめた
- Windows（GitHub Actions、GPU なし）：NVIDIA・Intel・AMD の部品は、ドライバーが見つからずに失敗した。4番目の Windows 標準（h264_mf）が選ばれた
- h264_mf は GPU がなくても Microsoft のソフトウェアの部品（`H264 Encoder MFT`）で圧縮できた
- Mac（GitHub Actions、Apple Silicon）：h264_videotoolbox が選ばれた。ソフトウェアの圧縮を許さない既定の設定のまま成功した
- h264_mf の30分の連続：止まらずに最後まで圧縮できた。落としたコマはなかった

## やり方

- スクリプト：`scripts/verify/encoders.py`（Python の標準ライブラリだけを使う）
- 動かす場所：workflow「Verify encoders」（`.github/workflows/verify-encoders.yml`）
- 同梱の FFmpeg：workflow「FFmpeg」の main での実行 47269242248 の成果物。スクリプトは始める前に指紋を `ffmpeg/PINNED.md` と照らし合わせ、違えば何もせずに止まる
- 入力：テスト信号（`testsrc2`）、1920×1080、59.94 コマ（`60000/1001`）。設計書 6章の例と同じ値
- 圧縮の設定：6000 kbps、キーフレームは 120 コマごと（2秒）、画素の形式は `nv12`。部品ごとの細かい設定は付けず、既定のまま
- 部品ごとの確認：300 コマ（約5秒）を圧縮して MPEG-TS に書き、同じ FFmpeg で最後まで読み直す。次の3つがそろったら成功とした
  - FFmpeg が 0 で終わる
  - 300 コマを圧縮できる
  - 読み直しで誤りが出ず、300 コマを読める
- 部品は設計書 5.3 の順に全部試し、最初に成功したものを「選ばれる部品」とした。使える部品がなくても、ほかの方法には切り替えない
- 30分の連続：h264_mf で、テスト信号を実時間（`-re`）で 1800 秒圧縮し続ける。1秒ごとに進み具合を読み、10秒以上コマが増えないところがないかを見る。出力は捨てる（`-f null`）

## 結果：部品ごとの確認

実行：https://github.com/kajisho5/Livecarrier/actions/runs/47272867720 （成果物 `encoders-windows-x86_64`、`encoders-macos-arm64`）

### Windows

- 環境：GitHub Actions の `windows-2025`（Windows Server 2025、10.0.26100）。CPU は AMD（AMD64 Family 25 Model 1）。GPU はない
- Python 3.12.10

| 順 | 部品 | 結果 | 圧縮できたコマ | 読み直せたコマ | 理由（FFmpeg の出力から） |
|---|---|---|---|---|---|
| 1 | h264_nvenc | 失敗 | 0 | 0 | `Cannot load nvcuda.dll`（NVIDIA のドライバーがない） |
| 2 | h264_qsv | 失敗 | 0 | 0 | `Error creating a MFX session: -9.`（Intel の部品を開けない） |
| 3 | h264_amf | 失敗 | 0 | 0 | `DLL amfrt64.dll failed to open`（AMD のドライバーがない） |
| 4 | h264_mf | 成功 | 300 | 300 | MFT name: `H264 Encoder MFT` を使った |

選ばれた部品：h264_mf

- h264_mf の 300 コマは 2.12 秒で終わった（実時間の約2.4倍の速さ）。出力ファイル全体（MPEG-TS の包みを含む）の平均は 6766 kbps と出た（指定は 6000 kbps）。5秒だけなので、ビットレートの守られ方は分からない
- 終わりの番号は、Windows では符号のない数で出る。4294967295 は -1、2981409195 は -1313558101（FFmpeg の `Unknown error occurred`）にあたる

### Mac

- 環境：GitHub Actions の `macos-15`（macOS 15.8.2、arm64）
- Python 3.15.2

| 順 | 部品 | 結果 | 圧縮できたコマ | 読み直せたコマ |
|---|---|---|---|---|
| 1 | h264_videotoolbox | 成功 | 300 | 300 |

選ばれた部品：h264_videotoolbox

- 300 コマは 2.05 秒で終わった。出力ファイル全体（MPEG-TS の包みを含む）の平均は 6266 kbps と出た
- h264_videotoolbox の `allow_sw`（ソフトウェアの圧縮を許す）は既定で「許さない」。この設定のまま成功した
- 出力に `Color range not set for nv12. Using MPEG range.` と出た。色の範囲を指定していないための知らせで、圧縮は最後まで進んだ

## 結果：h264_mf の30分の連続

実行：上と同じ 47272867720 の `Keep encoding with h264_mf on windows-x86_64`（成果物 `encoders-soak-h264_mf`）

- 環境：GitHub Actions の `windows-2025`（Windows Server 2025、10.0.26100）。CPU は AMD（AMD64 Family 26 Model 2）。GPU はない。部品ごとの確認とは別の機械
- 使った部品：`H264 Encoder MFT`（ソフトウェア）

| 項目 | 結果 |
|---|---|
| 指定した長さ | 1800 秒（実時間で入力） |
| かかった時間 | 1800.1 秒 |
| FFmpeg の終わりの番号 | 0 |
| 圧縮できたコマ | 107892（1800 秒 × 59.94 コマ ＝ 107892 と同じ） |
| 速さ（10秒ごと、180回） | 最小 1.0 倍、最大 1.05 倍 |
| 落としたコマ・重ねたコマ | どちらも 0（180回とも） |
| 10秒以上コマが増えなかったところ | なし |
| 映像の平均ビットレート | 約 5848 kbps（映像の合計 1284994 KiB を 1800 秒で割った値。指定は 6000 kbps） |

この環境では、h264_mf はソフトウェアの部品で30分のあいだ実時間に追いつき続けた。

## 部品が使えないときの FFmpeg の出力

あとで画面の文言を決めるとき（設計書 5.3「このPCでは映像を圧縮できません」）に使う。どれも FFmpeg 8.1.4（同梱のもの）の出力をそのまま写した。全文は成果物の `<部品>/encode.log`。

### h264_nvenc（NVIDIA のドライバーがない PC）

```
[h264_nvenc @ 0000028cddabdb80] Cannot load nvcuda.dll
[vost#0:0/h264_nvenc @ 0000028cddabd700] [enc:h264_nvenc @ 0000028cddabdac0] Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.
...
Conversion failed!
```

終わりの番号：-1

### h264_qsv（Intel の部品を開けない PC）

```
[h264_qsv @ 000001baec66ea80] Error creating a MFX session: -9.
[h264_qsv @ 000001baec66ea80] The current mfx implementation is not supported, try next mfx implementation.
[h264_qsv @ 000001baec66ea80] Error creating a MFX session: -9.
[vost#0:0/h264_qsv @ 000001baec66e800] [enc:h264_qsv @ 000001baec66d100] Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.
...
Conversion failed!
```

終わりの番号：-1313558101

### h264_amf（AMD のドライバーがない PC）

```
[AMF @ 00000252dc00efc0] DLL amfrt64.dll failed to open
[h264_amf @ 00000252dd950000] Failed to create  hardware device context (AMF) : Unknown error occurred
[vost#0:0/h264_amf @ 00000252dd94f900] [enc:h264_amf @ 00000252dd94fb80] Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.
...
Conversion failed!
```

終わりの番号：-1313558101

3つとも最初の行に理由（どのファイルや部品を開けなかったか）が出て、そのあとに共通の `Error while opening encoder - maybe incorrect parameters ...` が続く。2行目以降の「設定が間違っているかもしれない」は、この場合は当てはまらない。画面には最初の行の理由を使うのがよい（推測。文言はイシュー #11 で決める）。

## 分かったこと

- 設計書 5.3 の順に試せば、GPU のない Windows でも最後の h264_mf で圧縮できる。上の3つは開けないときにすぐ（0.2秒未満で）失敗するので、順に試しても待ち時間はほとんどない
- h264_mf は GPU がなくても Microsoft のソフトウェアの部品で圧縮する。FFmpeg の `hw_encoding`（ハードウェアの圧縮に限る）は既定で「限らない」。そのため、Windows の「使える部品が1つもない」状態は、この環境では起きなかった

## 未確認

- 部品が1つも使えないときの h264_mf と h264_videotoolbox の出力。この環境では、どちらも成功したため見られなかった。h264_mf が使えない Windows と、h264_videotoolbox が使えない Mac は用意できていない。Microsoft の文書には、Windows 8 の N・KN エディションには Media Foundation が入っていないとある（https://learn.microsoft.com/windows/win32/medfound/whats-new-for-media-foundation ）。Windows 10・11 の N エディションでどうなるかは、公式の文書で確かめていない
- 実際の GPU で圧縮できるか。NVIDIA・Intel・AMD の GPU がある PC では試していない（イシュー #19）
- h264_mf をソフトウェアで使ったときの CPU の重さ。測っていない。配信用の PC で、キャプチャや監視と一緒に動かしても実時間に間に合うかは分からない
- ビットレートの守られ方と画質。30分の平均は指定に近かったが、細かい揺れと画質は見ていない
- Mac の h264_videotoolbox がハードウェアで圧縮したか。「ソフトウェアを許さない」設定で成功したことまでは確かめた。GitHub Actions の Mac は仮想の環境なので、実機と同じかは分からない

## 決まったこと

設計書 5.3 は Windows の最後を「Windows 標準（h264_mf）」としている。GPU がない PC で h264_mf がソフトウェアで圧縮することを認めるかは、設計書に書かれていなかった。イシュー #3 で質問し、本人が「認める」と決めた（2026-12-04）。いまの既定のまま使い、`hw_encoding` は付けない。CPU の重さと、弱い PC で実時間に間に合うかは、イシュー #19 の実機の検証で確かめる。
