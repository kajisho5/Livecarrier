# 検証：縦型の配信（イシュー #40）

確認日：2026-12-05（日本時間）

横に倒したカメラの映像を 90° 回して縦長で送れるか。回す向きが合っているか。設計書 5.3 の圧縮の部品が縦長（1080×1920、59.94 コマ）を実時間で圧縮できるか。決まりは設計書 7.8 の「縦型（#40）」。

## まとめ

- 同梱の FFmpeg（8.1.4）は Windows と macOS のどちらでも、時計回りで左上が右上へ、反時計回りで左下へ移った。大きさは 1080×1920 になった
- 本物の送出役で、時計回り・反時計回りは受け口に 720×1280 で、回さないときは 1280×720 で届いた（入力は 1280×720）
- 縦長 1080×1920、59.94 コマ、6000 kbps の試し圧縮は Windows の Media Foundation と macOS の VideoToolbox で 1.00 倍の合格だった
- macOS の VideoToolbox (CPU) は、縦長で 0.96 倍だった。合格の境目（0.97 倍）にわずかに届かなかった。同じ設定の横長は 1.01 倍で合格だった
- どの場合も送出役を止めたあとに FFmpeg は残らず、試験用の配信キーは窓の代わりの出力と送出役の記録に平文で出なかった

## やり方

- 自動確認：workflow「build」の「Check the sender」の次の3つ
  - 「Try encoding before starting」：横長4つに加えて、縦長（1920×1080 を時計回りに回す、59.94 コマ、6000 kbps）を試す（`crates/sender/examples/try_encode.rs`）
  - 「Turn the input to vertical」：1920×1080 の黒い画面の左上に白い四角を置き、中核が組み立てるのと同じ `transpose=clock`・`transpose=cclock` で1コマ回して、四角が移った角と大きさを見る（`scripts/verify/rotate_check.py`）
  - 「Send the input turned to vertical」：現場ファイルの `video.rotate` を変えて、本物の送出役と窓の代わりでテスト信号を送り、受け口の FFmpeg が読んだ映像の大きさを見る（`scripts/verify/vertical_e2e.py`）
- 実行：https://github.com/kajisho5/Livecarrier/actions/runs/47454411575

## 結果

| PC | 確かめたこと | 結果 |
|---|---|---|
| Windows（GitHub Actions、GPU なし） | 回る向き | ○ 時計回りは右上、反時計回りは左下。1080×1920 |
| Windows | 回して送る | ○ 時計回り・反時計回りは 720×1280、回さないときは 1280×720 で届いた |
| Windows | 縦長の試し圧縮（Media Foundation） | 合格、1.00 倍 |
| Mac（GitHub Actions、Apple Silicon） | 回る向き | ○ 時計回りは右上、反時計回りは左下。1080×1920 |
| Mac | 回して送る | ○ 時計回り・反時計回りは 720×1280、回さないときは 1280×720 で届いた |
| Mac | 縦長の試し圧縮（VideoToolbox） | 合格、1.00 倍 |
| Mac | 縦長の試し圧縮（VideoToolbox (CPU)） | 間に合わない、0.96 倍（横長の同じ設定は 1.01 倍） |

VideoToolbox (CPU) は予備の方式（設計書 7.7）。試し圧縮に通らなかった予備には切り替えない決まりなので、この実行機で縦長を送るときは、VideoToolbox が失敗し続けても予備に切り替わらず、警報が出る。

## 分かっていないこと

- キャプチャ機器で撮った縦長（実機。#19）
- 実際の配信先が縦長を受け付けるか（#37 の表で確かめる）
- 送っている映像の監視に、回したあとの映像が出ること（監視の行は #14 で足す）
- VideoToolbox (CPU) が縦長だけ遅かった理由は調べていない。回す処理の分だけ遅くなった可能性があるが、確かめていない
