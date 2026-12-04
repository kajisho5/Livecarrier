# 検証：機器の一覧（イシュー #9）

確認日：2026-12-04（日本時間）

同梱の FFmpeg に機器の一覧を出させ、`crates/core/src/devices.rs` で読めるかを、GitHub Actions の Windows と Mac で確かめた記録。

## まとめ

- 同梱の FFmpeg（8.1.4、指紋は `ffmpeg/PINNED.md` と一致）で確かめた
- Windows（GitHub Actions）：キャプチャ機器も音声機器もない。FFmpeg は「数えられなかった（または見つからなかった）」と出し、一覧は映像・音とも「分からない（数えられなかった）」になった。0台とは出していない
- Mac（GitHub Actions、Apple シリコン）：映像は画面1つ（Capture screen 0）、音は2つ（Null Audio Device、Apple Virtual Sound Device）を読めた。画面は形を聞かず、形は「分からない（画面）」になった
- Mac は形を聞く前と後で一覧を2回取り、同じだったので結果を使った
- 両方とも、FFmpeg が断られること、起動できないこと、出力が途中で終わること、読めない行はなかった
- 本物のキャプチャ機器（形の一覧を含む）はランナーにないので確かめていない。実機での確認（#19）で確かめる

## やり方

- 動かす場所：workflow「build」の「Check the sender on Windows」「Check the sender on macOS」の手順「List the devices with the bundled FFmpeg」（`.github/workflows/build.yml`）
- 動かすもの：`crates/sender/examples/list_devices.rs`。送出役と同じ手順（`livecarrier_sender::devices::list`）で一覧を取り、FFmpeg に渡した行、FFmpeg の出力、読んだ結果をそのまま出す
- 同梱の FFmpeg：このリポジトリのリリース `ffmpeg-8.1.4` から取り、指紋を照らしたもの
- 次のどれかが結果に出たら、失敗とした：FFmpeg が断られた（`ffmpeg`）、起動できなかった・時間内に終わらなかった（`not_run`）、出力が途中で終わった（`incomplete`）、読めない行があった（`unreadable`）
- 実行：PR #61 の実行 47336100470（コミット `c84d413`）

## 結果：Windows

FFmpeg に渡した行と出力は次のとおり。

```
$ ffmpeg -hide_banner -nostdin -loglevel repeat+level+info -f dshow -list_devices true -i dummy
[in#0 @ 000002a615405680] [error] Could not enumerate video devices (or none found).
[in#0 @ 000002a615405680] [error] Could not enumerate audio only devices (or none found).
[error] Error opening input file dummy.
```

読んだ結果は次のとおり。

```
{"video":{"state":"unknown","value":{"kind":"not_enumerated"}},"audio":{"state":"unknown","value":{"kind":"not_enumerated"}},"unclear":[]}
```

FFmpeg の文は「数えられなかった」と「見つからなかった」を分けていない。そのため、0台とは出さず「分からない」にしている（設計書 10.2）。

## 結果：Mac

1回目の一覧（形を聞く前）は次のとおり。

```
$ ffmpeg -hide_banner -nostdin -loglevel repeat+level+info -f avfoundation -list_devices true -i 
[AVFoundation indev @ 0x135e06360] [info] AVFoundation video devices:
[AVFoundation indev @ 0x135e06360] [info] [0] Capture screen 0
[AVFoundation indev @ 0x135e06360] [info] AVFoundation audio devices:
[AVFoundation indev @ 0x135e06360] [info] [0] Null Audio Device
[AVFoundation indev @ 0x135e06360] [info] [1] Apple Virtual Sound Device
[in#0 @ 0x135e04290] [error] Error opening input: Input/output error
[error] Error opening input file .
[fatal] Error opening input files: Input/output error
```

2回目の一覧（形を聞いたあと）も、機器の番号と名前は同じだった。画面は形を聞かないので、FFmpeg の起動はこの2回だけだった。

読んだ結果は次のとおり。

```
{"video":{"state":"known","value":[{"name":"Capture screen 0","id":{"via":"avfoundation","index":0},"also_audio":false,"screen":true,"modes":{"state":"unknown","value":{"kind":"screen"}}}]},"audio":{"state":"known","value":[{"name":"Null Audio Device","id":{"via":"avfoundation","index":0}},{"name":"Apple Virtual Sound Device","id":{"via":"avfoundation","index":1}}]},"unclear":[]}
```

## 確かめていないこと

- 本物のキャプチャ機器と音声機器（Delta Capture 4K、Nimbus Audio 8 のような機器）での一覧と、形の一覧。中核の読み取りは FFmpeg 8.1.4 のソースにある書式から作った見本でテストしている（`crates/core/tests/devices.rs`）
- Mac でカメラとマイクの許可がないときの出方（#58）
- 名前で機器を開くときの食い違い（#57）
