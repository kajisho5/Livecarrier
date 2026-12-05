#!/usr/bin/env python3
"""回線が詰まった配信先だけが「詰まっている」になることを、本物の送出役と同梱の FFmpeg で確かめる（イシュー #45）。

窓の代わり（crates/sender/examples/window_standin.rs）と SRT の受け口は sender_e2e.py と同じものを使う。
配信先を2つにする。
  - main：SRT。sender_e2e.py と同じ受け口へ直接送る
  - slow：RTMP。この台本の中継（TCP）を通して、FFmpeg の RTMP の受け手へ送る。中継は、決めた速さを超えて
    受け手へ渡さない。中継が読むのを遅らせると、送り出しの処理の書き込みが遅れる（回線が細いのと同じ）

順に次のことを起こして確かめる。
  1. 2つとも送れていて、どちらも「詰まっている」にならない
  2. slow の中継を、送っている量（約 3.1 Mbps）より細い 1 Mbps にする。slow だけが「詰まっている」になり、
     main は「送出中」のまま、受け口への到着が途切れない
  3. 中継の細さを戻す。slow の「詰まっている」が消える
  4. 片付け：送出役を強制終了し、FFmpeg が残らないことを確かめる
最後に、試験用の配信キーが窓の代わりの出力と送出役の記録に平文で出ていないことを確かめる。

使い方:
  python3 scripts/verify/congestion_e2e.py --sender <送出役> --standin <窓の代わり> \\
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import re
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

import sender_e2e as e2e
from sender_e2e import Failed, Receiver, Standin, guards_of, kill, pids_of, runtime_dir

PROXY_PORT = 19472  # 送り出しの処理がつなぐ所（中継）
RTMP_PORT = 19473  # FFmpeg の RTMP の受け手
NARROW_KBPS = 1000

PROFILE = {
    **e2e.PROFILE,
    "name": "サンプル会場A 詰まりの確認",
    "outputs": [
        {**e2e.PROFILE["outputs"][0]},
        {"id": "slow", "slot": "extra", "label": "Example Live 細い回線", "protocol": "rtmp",
         "url": f"rtmp://127.0.0.1:{PROXY_PORT}/live", "key_ref": "slow", "enabled": True, "return_url": None},
    ],
}

CONGESTED = re.compile(r"\bcongested=(\S+)")
BOTH_SENDING = re.compile(r"status active=true capture=Running .*\bmain=sending\b.*\bslow=sending\b")
MAIN_SENDING = re.compile(r"\bmain=sending\b")
SLOW_STATE = re.compile(r"\bslow=(\w+)")


def congested_of(line: str) -> set[str] | None:
    """状態の行なら、詰まっている配信先の集まり。状態の行でなければ None。"""
    m = CONGESTED.search(line)
    if not m:
        return None
    return set() if m.group(1) == "-" else set(m.group(1).split(","))


class RtmpReceiver:
    """RTMP の受け手。送り手が切れると終わるので、終わるたびに立て直す。"""

    def __init__(self, ffmpeg: Path, out: Path, t0: float):
        self.ffmpeg, self.out, self.t0 = ffmpeg, out, t0
        self.arrivals: list[float] = []
        self.lock = threading.Lock()
        self.stopping = False
        self.starts = 0
        self.proc: subprocess.Popen | None = None
        threading.Thread(target=self._run, daemon=True).start()

    def _run(self) -> None:
        while not self.stopping:
            self.starts += 1
            log = (self.out / f"rtmp-receiver-{self.starts}.log").open("wb")
            # 送り出しの処理は「URL/キー」につなぐ。受け手は同じ道で待つ（キーは受け手の引数にだけ入る）
            cmd = [str(self.ffmpeg), "-hide_banner", "-nostdin", "-listen", "1", "-i",
                   f"rtmp://127.0.0.1:{RTMP_PORT}/live/{e2e.TEST_KEY}", "-map", "0", "-c", "copy",
                   "-flush_packets", "1", "-f", "framecrc", "-"]
            self.proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log)
            assert self.proc.stdout
            for raw in self.proc.stdout:
                if raw[:1].isdigit():
                    with self.lock:
                        self.arrivals.append(time.monotonic() - self.t0)
            self.proc.wait()
            log.close()
            time.sleep(0.2)

    def stop(self) -> None:
        self.stopping = True
        if self.proc and self.proc.poll() is None:
            self.proc.kill()

    def count_since(self, t: float) -> int:
        with self.lock:
            return sum(1 for a in self.arrivals if a >= t)


class Narrow:
    """TCP の中継。送り手から受け手へ渡す量を `kbps` までにする（None なら絞らない）。"""

    def __init__(self):
        self.kbps: int | None = None
        self.relayed = 0  # 受け手へ渡したバイト数
        self.lock = threading.Lock()
        self.server = socket.create_server(("127.0.0.1", PROXY_PORT))
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self) -> None:
        while True:
            try:
                client, _ = self.server.accept()
            except OSError:
                return
            try:
                upstream = socket.create_connection(("127.0.0.1", RTMP_PORT), timeout=5)
                upstream.settimeout(None)
            except OSError:
                client.close()
                continue
            threading.Thread(target=self._forward, args=(client, upstream, True), daemon=True).start()
            threading.Thread(target=self._forward, args=(upstream, client, False), daemon=True).start()

    def _forward(self, src: socket.socket, dst: socket.socket, limited: bool) -> None:
        try:
            while True:
                chunk = src.recv(4096)
                if not chunk:
                    break
                dst.sendall(chunk)
                if limited:
                    with self.lock:
                        self.relayed += len(chunk)
                    kbps = self.kbps
                    if kbps:
                        time.sleep(len(chunk) * 8 / (kbps * 1000))
        except OSError:
            pass
        finally:
            for s in (src, dst):
                try:
                    s.close()
                except OSError:
                    pass

    def close(self) -> None:
        self.server.close()


class Run(e2e.Run):
    def congested_since(self, w: Standin, t: float) -> list[set[str]]:
        return [c for x in w.since(t) if (c := congested_of(x)) is not None]

    def run(self) -> None:
        self.profile = self.out / "profile.json"
        self.profile.write_text(json.dumps(PROFILE, ensure_ascii=False, indent=2), encoding="utf-8")
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.receiver = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)
        self.rtmp = RtmpReceiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)
        self.narrow = Narrow()
        try:
            self.steps_in_order()
        finally:
            self.rtmp.stop()
            self.narrow.close()

    def steps_in_order(self) -> None:
        # 1. 2つとも送れていて、詰まっていない
        t = self.now()
        w = self.standin(start=True)
        both = self.wait_for(lambda: any(BOTH_SENDING.search(x) for x in w.since(t)), 90)
        arriving = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0
                                 and self.rtmp.count_since(self.now() - 2) > 0, 30)
        t1 = self.now()
        time.sleep(15)
        seen = self.congested_since(w, t1)
        self.step("1 both destinations send and neither is congested",
                  bool(both and arriving and seen) and not any(seen), seconds=round(self.now() - t, 1))

        # 2. slow だけを細くする
        t = self.now()
        relayed_before = self.narrow.relayed
        self.narrow.kbps = NARROW_KBPS
        found = self.wait_for(lambda: next((self.now() for c in self.congested_since(w, t) if "slow" in c), None),
                              90)
        time.sleep(10)
        end = self.now()
        seen = self.congested_since(w, t)
        main_states = [bool(MAIN_SENDING.search(x)) for x in w.since(t) if congested_of(x) is not None]
        gap = self.receiver.max_gap(t, end)
        relayed_kbps = (self.narrow.relayed - relayed_before) * 8 / 1000 / max(end - t, 1)
        self.step("2 only the narrowed destination becomes congested; the other keeps sending",
                  bool(found) and not any("main" in c for c in seen) and all(main_states) and gap < 2.0,
                  congested_after_s=round(found - t, 1) if found else None,
                  main_longest_gap_s=round(gap, 2), slow_relayed_kbps=round(relayed_kbps),
                  slow_states=sorted({m.group(1) for x in w.since(t) if (m := SLOW_STATE.search(x))}))

        # 3. 細さを戻すと、詰まりが消える
        t = self.now()
        self.narrow.kbps = None
        cleared = self.wait_for(
            lambda: next((self.now() for x in w.since(t)
                          if (c := congested_of(x)) is not None and not c and BOTH_SENDING.search(x)), None), 90)
        self.step("3 after the line is widened again, the congestion clears",
                  bool(cleared), cleared_after_s=round(cleared - t, 1) if cleared else None)

        # 4. 片付け
        w.kill()
        pid = self.last_pid(w, e2e.CONNECTED)
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if pid:
            kill(pid)
        left = self.wait_until_gone(before + ([pid] if pid else []), 15)
        self.step("4 after the sender is killed, no FFmpeg is left", not left, stopped=before, left=left)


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
