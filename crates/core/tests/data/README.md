# 見本の出所

どれも、同梱する FFmpeg 8.1.4（指紋は `ffmpeg/PINNED.md` と一致）が GitHub Actions の実行 47272867720 で実際に書いた `-progress` の出力を写したもの。

| ファイル | 出所 |
|---|---|
| `progress-h264_mf-windows.txt` | 成果物 `encoders-windows-x86_64` の `h264_mf/progress.txt`。Windows で 300 コマを圧縮して成功した。全部そのまま |
| `progress-h264_nvenc-failed-windows.txt` | 同じ成果物の `h264_nvenc/progress.txt`。GPU がなく、圧縮を始められずに終わった。全部そのまま |
| `progress-h264_videotoolbox-macos.txt` | 成果物 `encoders-macos-arm64` の `h264_videotoolbox/progress.txt`。Mac で成功した。全部そのまま |
| `progress-h264_mf-null-windows-head.txt` | 成果物 `encoders-soak-h264_mf` の `progress.txt` の先頭 60 行（5 つのまとまり）。出力を捨てる（`-f null`）ので `total_size` が `N/A` |

検証の記録：`docs/verification/2026-12-encoders.md`

## 戻りの映像の判定（`return/`）

同梱の FFmpeg ではなく、作業した機械の FFmpeg 6.1.1（Ubuntu 24.04 の `ffmpeg` パッケージ）が書いた標準エラー。手元に SRT の受け口を立て、`detect::line` の行で受け取った。行の書き方は同梱の 8.1.4 でも同じかを、GitHub Actions の確かめ（`scripts/verify/return_e2e.py`）で同梱の FFmpeg を使って確かめる。`@ 0x…` の番地は `@ 0x0` に書き換えた。ほかはそのまま。

| ファイル | 送ったもの |
|---|---|
| `normal.txt` | 動く模様と、左右とも 1 kHz の音 |
| `black_silent.txt` | 黒い画面と、音のない音声 |
| `frozen_left_only.txt` | 灰色の止まった画面と、左だけの音（右は無音） |
