#!/usr/bin/env python3
"""送っている映像の監視を、本物の送出役と同梱の FFmpeg で確かめる（イシュー #14）。

窓の代わり（crates/sender/examples/window_standin.rs）は、窓と同じ部品（livecarrier_sender::monitor）で
監視の口を読む。受け口と入力（テスト信号 1280×720、30 コマ、1000 Hz の音）は sender_e2e.py と同じ。
  1. 監視の画像が 1 秒に 1 枚くらい出て、幅 480 px（1280×720 なら 480×270）になる
  2. 左右の音量が出る（テスト信号の音は約 -18 dBFS）。取り込み・圧縮の処理の実測（速さ、落としたコマ）が出る
  3. 監視の FFmpeg を強制終了しても、配信先は送り続ける。監視は「止まっています」か「始めています」を経て、起動し直して画像が戻る
  4. 窓の代わりごと強制終了しても、配信先は送り続け、監視の FFmpeg は残らない
終わったら FFmpeg が残らないこと、試験用の配信キーが平文で出ていないことを確かめる。

使い方:
  python3 scripts/verify/monitor_e2e.py --sender <送出役> --standin <窓の代わり> \\
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from pathlib import Path

import sender_e2e as e2e
from sender_e2e import Failed, Receiver, Standin, alive, guards_of, kill, pids_of, runtime_dir

MONITOR = re.compile(
    r"\bmonitor=(\w+) image=(\d+) bytes=(\d+) l=(\S+) r=(\S+) starts=(\d+) pid=(\S+) speed=(\S+) dropped=(\S+)")
# テスト信号の音（FFmpeg の sine は振幅 1/8。約 -18 dBFS）。AAC で少し動くので幅を持たせる
TONE_DB = (-24.0, -12.0)


def monitor_of(line: str) -> dict | None:
    m = MONITOR.search(line)
    if not m:
        return None
    num = lambda s: None if s == "-" else float(s)  # noqa: E731
    return {"state": m.group(1), "image": int(m.group(2)), "bytes": int(m.group(3)), "l": num(m.group(4)),
            "r": num(m.group(5)), "starts": int(m.group(6)), "pid": None if m.group(7) == "-" else int(m.group(7)),
            "speed": num(m.group(8)), "dropped": num(m.group(9)), "sending": bool(e2e.SENDING.search(line))}


def jpeg_size(data: bytes) -> tuple[int, int] | None:
    """JPEG の SOF から（幅, 高さ）を読む。"""
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            return None
        marker = data[i + 1]
        length = int.from_bytes(data[i + 2:i + 4], "big")
        if marker in (0xC0, 0xC1, 0xC2):
            h = int.from_bytes(data[i + 5:i + 7], "big")
            w = int.from_bytes(data[i + 7:i + 9], "big")
            return w, h
        i += 2 + length
    return None


class Run(e2e.Run):
    def seen(self, w: Standin, since: float) -> list[dict]:
        return [m for x in w.since(since) if (m := monitor_of(x))]

    def run(self) -> None:
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.profile = self.out / "profile.json"
        self.profile.write_text(json.dumps(e2e.PROFILE, ensure_ascii=False, indent=2), encoding="utf-8")
        image = self.out / "monitor.jpg"
        os.environ["LIVECARRIER_STANDIN_MONITOR"] = str(self.ffmpeg)
        os.environ["LIVECARRIER_STANDIN_MONITOR_SAVE"] = str(image)
        self.receiver = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)
        w = self.standin(start=True)

        # 1・2 画像と音量と実測
        t = self.now()
        sending = self.wait_for(lambda: any(e2e.SENDING.search(x) for x in w.since(t)), 60)
        self.step("1 the destination is sending", bool(sending), seconds=round(self.now() - t, 1))
        t = self.now()
        live = self.wait_for(lambda: [m for m in self.seen(w, t) if m["state"] == "Live"], 30)
        self.step("1 the monitor shows a picture", bool(live), seconds=round(self.now() - t, 1))
        t = self.now()
        time.sleep(10)
        window = [m for m in self.seen(w, t) if m["state"] == "Live"]
        images = (window[-1]["image"] - window[0]["image"]) if window else 0
        # 10 秒で 8〜12 枚（1 秒に 1 枚。受け取りの間隔のずれを許す）
        self.step("1 about one picture a second", 8 <= images <= 12, images_in_10s=images,
                  not_live=sum(1 for m in self.seen(w, t) if m["state"] != "Live"))
        size = jpeg_size(image.read_bytes()) if image.exists() else None
        self.step("1 the picture is 480 px wide", size == (480, 270),
                  size=f"{size[0]}x{size[1]}" if size else None, bytes=window[-1]["bytes"] if window else None)
        last = window[-1] if window else {}
        levels_ok = all(last.get(k) is not None and TONE_DB[0] <= last[k] <= TONE_DB[1] for k in ("l", "r"))
        with_levels = sum(1 for m in window if m["l"] is not None and m["r"] is not None)
        self.step("2 left and right levels are shown", levels_ok and with_levels >= len(window) - 1,
                  left=last.get("l"), right=last.get("r"), with_levels=with_levels, lines=len(window))
        speeds = [m["speed"] for m in window if m["speed"] is not None]
        self.step("2 the measured speed and dropped frames are shown",
                  bool(speeds) and all(80 <= s <= 120 for s in speeds) and last.get("dropped") is not None,
                  speed_min=min(speeds, default=None), speed_max=max(speeds, default=None),
                  dropped=last.get("dropped"))

        # 3 監視の FFmpeg を強制終了する
        pid = last.get("pid")
        if not pid:
            raise Failed("no monitor FFmpeg to kill")
        t = self.now()
        kill(pid)
        back = self.wait_for(lambda: [m for m in self.seen(w, t) if m["state"] == "Live" and m["starts"] >= 2], 30)
        after = self.seen(w, t)
        not_sending = sum(1 for m in after if not m["sending"])
        gap = self.receiver.max_gap(t, self.now())
        self.step("3 killing the monitor FFmpeg does not stop sending",
                  not_sending == 0 and gap < 2.0, not_sending_lines=not_sending, lines=len(after),
                  longest_gap=round(gap, 2))
        states = sorted({m["state"] for m in after})
        self.step("3 the monitor says it stopped, then comes back", bool(back) and "Live" in states and
                  bool({"Stopped", "Starting"} & set(states)), states=states,
                  seconds=round(self.now() - t, 1), killed=pid, new_pid=back[0]["pid"] if back else None)

        # 4 窓の代わりごと強制終了する（窓が落ちたとき）
        monitor_pid = back[-1]["pid"] if back else None
        sender_pid = self.last_pid(w, e2e.CONNECTED)
        t = self.now()
        w.kill()
        left = self.wait_until_gone([monitor_pid] if monitor_pid else [], 10)
        self.step("4 when the window dies, the monitor FFmpeg does not stay", monitor_pid is not None and not left,
                  monitor_pid=monitor_pid, left=left, seconds=round(self.now() - t, 1))
        time.sleep(5)
        arrived = self.receiver.count_since(self.now() - 3)
        self.step("4 the sender keeps sending without the window", arrived > 0 and bool(sender_pid)
                  and alive(sender_pid), arrived_in_3s=arrived, sender=sender_pid)

        # 片付け：送出役を止め、FFmpeg が残らないことを確かめる
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if sender_pid:
            kill(sender_pid)
        left = self.wait_until_gone(before + ([sender_pid] if sender_pid else []), 15)
        self.step("5 after the sender is killed, no FFmpeg is left", not left, stopped=before, left=left)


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
