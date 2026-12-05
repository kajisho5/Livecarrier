#!/usr/bin/env python3
"""圧縮が失敗し続けたら予備の方式へ切り替えることを、本物の送出役と同梱の FFmpeg で確かめる（イシュー #44）。

窓の代わり（crates/sender/examples/window_standin.rs）と受け口は sender_e2e.py と同じものを使う。

Windows（GitHub の実行機には NVIDIA の GPU がないので、NVENC は開いた時点で失敗する）:
  A. NVENC で始め、試し圧縮に通った予備として Media Foundation を渡す。
     圧縮の部品の失敗が続いたあと Media Foundation に切り替わり、状態が「送っている」になり、受け口に届く。
     切り替えたあとは元の方式に戻らない
  B. NVENC で始め、予備を渡さない。切り替えず、「失敗し続けていて予備がない」と出し続ける
macOS（VideoToolbox は実行機で動く）:
  C. VideoToolbox で始め、予備として VideoToolbox (CPU) を渡す。圧縮が失敗しなければ切り替えない
どの場合も、終わったら FFmpeg が残らないこと、試験用の配信キーが平文で出ていないことを確かめる。

使い方:
  python3 scripts/verify/fallback_e2e.py --sender <送出役> --standin <窓の代わり> \
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
from pathlib import Path

import sender_e2e as e2e
from sender_e2e import Failed, Receiver, Standin, guards_of, kill, pids_of, runtime_dir

COMPRESSING = re.compile(r"\bcompressing=(\{[^}]*\})")


def compressing_of(line: str) -> dict | None:
    m = COMPRESSING.search(line)
    return json.loads(m.group(1)) if m else None


class Run(e2e.Run):
    def standin_with(self, encoder: str, fallback: str | None) -> Standin:
        start = (self.profile, encoder) + ((fallback,) if fallback else ())
        s = Standin(Path(self.a.standin), self.sender, self.out, len(self.standins) + 1, self.t0, start)
        self.standins.append(s)
        return s

    def kinds(self, w: Standin, since: float) -> list[str]:
        return [c["kind"] for x in w.since(since) if (c := compressing_of(x))]

    def end_sender(self, w: Standin, name: str) -> None:
        """窓の代わりと送出役を止め、FFmpeg が残らないことを確かめる（次の場面の前の片付け）。"""
        w.kill()
        pid = self.last_pid(w, e2e.CONNECTED)
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if pid:
            kill(pid)
        left = self.wait_until_gone(before + ([pid] if pid else []), 15)
        self.step(f"{name} after the sender is killed, no FFmpeg is left", not left, stopped=before, left=left)

    def run(self) -> None:
        self.profile = self.out / "profile.json"
        self.profile.write_text(json.dumps(e2e.PROFILE, ensure_ascii=False, indent=2), encoding="utf-8")
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.receiver = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)
        if self.a.target == "windows-x86_64":
            self.switch_on_windows()
            self.no_fallback_on_windows()
        else:
            self.no_switch_while_working_on_macos()

    def switch_on_windows(self) -> None:
        # A. NVENC → Media Foundation
        t = self.now()
        w = self.standin_with("h264_nvenc", "h264_mf")
        switched = self.wait_for(lambda: next((c for x in w.since(t) if (c := compressing_of(x))
                                               and c["kind"] == "switched"), None), 90)
        sending = self.wait_for(lambda: any(e2e.SENDING.search(x) for x in w.since(t)), 60)
        arriving = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0, 30)
        self.step("A1 NVENC keeps failing, the sender switches to Media Foundation and the destination receives",
                  bool(switched and switched.get("from") == "h264_nvenc" and switched.get("to") == "h264_mf"
                       and sending and arriving),
                  compressing=switched, seconds=round(self.now() - t, 1))
        # 切り替えたあとは、15 秒たっても切り替えたまま（元の方式へ戻らない）
        t = self.now()
        time.sleep(15)
        after = self.kinds(w, t)
        gap = self.receiver.max_gap(t, self.now())
        self.step("A2 it stays on Media Foundation and keeps sending",
                  bool(after) and all(k == "switched" for k in after) and gap < 2.0,
                  kinds=sorted(set(after)), longest_gap_s=round(gap, 2))
        self.end_sender(w, "A3")

    def no_fallback_on_windows(self) -> None:
        # B. NVENC だけ。予備がないので切り替えず、警報を出す
        t = self.now()
        w = self.standin_with("h264_nvenc", None)
        failing = self.wait_for(lambda: "failing_no_fallback" in self.kinds(w, t), 90)
        time.sleep(10)
        kinds = self.kinds(w, t)
        self.step("B1 without a tried backup, NVENC keeps failing and is reported, with no switch",
                  bool(failing) and "switched" not in kinds,
                  kinds=sorted(set(kinds)), seconds=round(self.now() - t, 1))
        self.end_sender(w, "B2")

    def no_switch_while_working_on_macos(self) -> None:
        # C. VideoToolbox は動くので、予備を渡しても切り替えない
        t = self.now()
        w = self.standin_with("h264_videotoolbox", "h264_videotoolbox_sw")
        sending = self.wait_for(lambda: any(e2e.SENDING.search(x) for x in w.since(t)), 90)
        arriving = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0, 30)
        time.sleep(15)
        kinds = self.kinds(w, t)
        self.step("C1 VideoToolbox works, so the sender does not switch to the backup",
                  bool(sending and arriving and kinds) and all(k == "as_started" for k in kinds),
                  kinds=sorted(set(kinds)), seconds=round(self.now() - t, 1))
        self.end_sender(w, "C2")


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
