# 見本の出所

どれも、同梱する FFmpeg 8.1.4（指紋は `ffmpeg/PINNED.md` と一致）が GitHub Actions の実行 47272867720 で実際に書いた `-progress` の出力を写したもの。

| ファイル | 出所 |
|---|---|
| `progress-h264_mf-windows.txt` | 成果物 `encoders-windows-x86_64` の `h264_mf/progress.txt`。Windows で 300 コマを圧縮して成功した。全部そのまま |
| `progress-h264_nvenc-failed-windows.txt` | 同じ成果物の `h264_nvenc/progress.txt`。GPU がなく、圧縮を始められずに終わった。全部そのまま |
| `progress-h264_videotoolbox-macos.txt` | 成果物 `encoders-macos-arm64` の `h264_videotoolbox/progress.txt`。Mac で成功した。全部そのまま |
| `progress-h264_mf-null-windows-head.txt` | 成果物 `encoders-soak-h264_mf` の `progress.txt` の先頭 60 行（5 つのまとまり）。出力を捨てる（`-f null`）ので `total_size` が `N/A` |

検証の記録：`docs/verification/2026-12-encoders.md`
