#!/usr/bin/env python3
"""縦長に回した映像を圧縮して送れることを、本物の送出役と同梱の FFmpeg で確かめる（イシュー #40）。

窓の代わり（crates/sender/examples/window_standin.rs）と受け口は sender_e2e.py と同じものを使う。
入力はテスト信号 1280×720、30 コマ。現場ファイルの `video.rotate` を変えて、次を確かめる。
  1. clockwise（時計回り）：受け口に届き、受け手が読んだ映像の大きさが 720×1280
  2. counterclockwise（反時計回り）：同じく 720×1280
  3. none（回さない）：1280×720 のまま
どの場合も、終わったら FFmpeg が残らないこと、試験用の配信キーが平文で出ていないことを確かめる。
回る向き（どちらへ回ったか）は scripts/verify/rotate_check.py で、同じフィルターを同梱の FFmpeg に通して確かめる。

使い方:
  python3 scripts/verify/vertical_e2e.py --sender <送出役> --standin <窓の代わり> \
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

import sender_e2e as e2e
from sender_e2e import Failed, Receiver, Standin, guards_of, kill, pids_of, runtime_dir

# 受け手の FFmpeg が読んだ映像の行（例：「Stream #0:0[0x100]: Video: h264 (High) ..., 720x1280, ...」）
VIDEO_SIZE = re.compile(r"Stream #\d+:\d+.*?: Video: h264.*?, (\d{2,5})x(\d{2,5})")
CASES = [("clockwise", (720, 1280)), ("counterclockwise", (720, 1280)), ("none", (1280, 720))]


class Run(e2e.Run):
    def received_size(self, first: int) -> tuple[int, int] | None:
        """`first` 回目から後に立てた受け手の記録から、読んだ映像の大きさ（新しい記録から見る）。"""
        for n in range(self.receiver.starts, first - 1, -1):
            log = self.out / f"receiver-{n}.log"
            if not log.exists():
                continue
            m = VIDEO_SIZE.search(log.read_text(encoding="utf-8", errors="replace"))
            if m:
                return int(m.group(1)), int(m.group(2))
        return None

    def run(self) -> None:
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.receiver = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)
        self.done_starts = 0
        for i, (rotate, want) in enumerate(CASES, start=1):
            self.one(i, rotate, want)

    def one(self, i: int, rotate: str, want: tuple[int, int]) -> None:
        profile = self.out / f"profile-{rotate}.json"
        video = {**e2e.PROFILE["video"], "rotate": rotate}
        profile.write_text(json.dumps({**e2e.PROFILE, "video": video}, ensure_ascii=False, indent=2),
                           encoding="utf-8")
        # 受け手が次のつながりを待っている（前の送り手の記録を読まない）
        if not self.wait_for(lambda: self.receiver.starts > self.done_starts, 30):
            raise Failed("the receiver did not start listening again")
        first = self.receiver.starts
        t = self.now()
        w = Standin(Path(self.a.standin), self.sender, self.out, len(self.standins) + 1, self.t0,
                    (profile, e2e.ENCODER[self.a.target]))
        self.standins.append(w)
        sending = self.wait_for(lambda: any(e2e.SENDING.search(x) for x in w.since(t)), 60)
        arriving = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0, 30)
        size = self.wait_for(lambda: self.received_size(first), 15)
        self.step(f"{i} {rotate}: the destination receives {want[0]}x{want[1]}",
                  bool(sending and arriving) and size == want,
                  received=f"{size[0]}x{size[1]}" if size else None, seconds=round(self.now() - t, 1))
        # 片付け：窓の代わりと送出役を止め、FFmpeg が残らないことを確かめる。
        # 送り手が切れると、受け手はいまの回より後に立て直す
        self.done_starts = self.receiver.starts
        w.kill()
        pid = self.last_pid(w, e2e.CONNECTED)
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if pid:
            kill(pid)
        left = self.wait_until_gone(before + ([pid] if pid else []), 15)
        self.step(f"{i}b after the sender is killed, no FFmpeg is left", not left, stopped=before, left=left)


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--sender", required=True)
    p.add_argument("--standin", required=True)
    p.add_argument("--receiver-ffmpeg", required=True)
    p.add_argument("--target", required=True, choices=sorted(e2e.ENCODER))
    p.add_argument("--out", required=True)
    a = p.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    r = Run(a)
    error = None
    try:
        r.run()
    except Failed as e:
        error = str(e)
    return r.finish(error)


if __name__ == "__main__":
    sys.exit(main())
