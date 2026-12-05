# 検証：圧縮が失敗し続けたら予備の方式へ切り替える（イシュー #44）

確認日：2026-12-05（日本時間）

本番中に映像の圧縮の部品が失敗し続けたとき、決めた回数で予備の方式に切り替わり、受け口に届き続けるか。予備の方式が試し圧縮に通っていないときは切り替わらず、警報が出るか。決まりは設計書 7.7「予備の方式の決まり」。

## まとめ

- Windows：NVENC で始めると、実行機に NVIDIA の GPU がないので圧縮の部品が開けずに終わる。3 回続いたところで Media Foundation に切り替わり、始めてから 9.8 秒で受け口に届いた。そのあと 15 秒、切り替えたまま送り続けた（届く間隔のいちばん長いところは 0.14 秒）
- Windows：予備を渡さないと切り替わらず、「失敗し続けていて、切り替えられる予備がない」と出し続けた
- macOS：予備の VideoToolbox (CPU) は 720p 30 から 1080p 59.94 の 9000 kbps まで、試し圧縮で 1.00〜1.04 倍の合格だった。VideoToolbox が動いているあいだ（21 秒）、予備を渡しても切り替えなかった
- どの場合も送出役を止めたあとに FFmpeg は残らず、試験用の配信キーは窓の代わりの出力と送出役の記録に平文で出なかった

## やり方

- 自動確認：workflow「build」の「Check the sender」の「Switch to the backup encoder when encoding keeps failing」（`scripts/verify/fallback_e2e.py`）
- 送出役と窓の代わり（`crates/sender/examples/window_standin.rs`）は本物と同じつなぎ方。入力はテスト信号、1280×720、30 コマ、3000 kbps。配信先は SRT の受け口1つ
- 「わざと失敗させる」代わりに、GPU のない実行機で NVENC を使う。FFmpeg は「Error while opening encoder」を `h264_nvenc` の名前の付いた行に書いて終わる
- 予備の方式の試し圧縮：「Try encoding before starting」で、macOS は VideoToolbox (CPU) も4つの画質で試す
- 実行：https://github.com/kajisho5/Livecarrier/actions/runs/47450897860

## 結果

| PC | 確かめたこと | 結果 |
|---|---|---|
| Windows（GitHub Actions、GPU なし） | NVENC → Media Foundation に切り替わり、受け口に届く | ○ 9.8 秒 |
| Windows | 切り替えたあと 15 秒、元へ戻らず送り続ける | ○ 届く間隔の最大 0.14 秒 |
| Windows | 予備がないと切り替えず、警報を出す | ○ 15.2 秒のあいだ `failing_no_fallback` のまま |
| Mac（GitHub Actions、Apple Silicon） | VideoToolbox (CPU) の試し圧縮（720p 30 3000 kbps／1080p 30 6000 kbps／1080p 59.94 6000 kbps／1080p 59.94 9000 kbps） | 合格。1.00 倍／1.04 倍／1.03 倍／1.03 倍 |
| Mac | VideoToolbox が動いているあいだ、予備に切り替えない | ○ 21 秒のあいだ `as_started` のまま |

## 分かっていないこと

- 本物の GPU が本番の途中で失敗する場合（ドライバーの更新、GPU の取り外しなど）は試していない。この試験は始めた時点で開けない場合だけ
- 予備の方式でも同じ失敗が続く場合は、中核のテスト（`crates/core/src/fallback.rs`）でだけ確かめた
