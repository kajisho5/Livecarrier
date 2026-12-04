#!/usr/bin/env python3
"""送出中にスリープを防ぐ頼みが OS に届き、取り下げると消え、強制終了しても残らないことを確かめる（イシュー #12）。

crates/sender/examples/hold_awake.rs を起動し、OS の一覧で頼みを探す。
  - Windows：`powercfg /requests` に、送出役が付けた理由の文（Livecarrier is sending a live stream）が出るか
  - macOS：`pmset -g assertions` に、送出役が起動した caffeinate の行が出るか
順に次のことを確かめる。
  1. 頼んだら一覧に出る
  2. 取り下げたら一覧から消える
  3. もう一度頼んでから処理を強制終了すると、一覧から消える（Windows は文書に書かれていないので、ここで確かめる）

使い方:
  python3 scripts/verify/awake_check.py --hold <hold_awake の実行ファイル>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import os
import platform
import signal
import subprocess
import sys
import time

REASON = "Livecarrier is sending a live stream"


def listing() -> str:
    if platform.system() == "Windows":
        out = subprocess.run(["powercfg", "/requests"], capture_output=True, text=True, errors="replace")
    else:
        out = subprocess.run(["pmset", "-g", "assertions"], capture_output=True, text=True, errors="replace")
    if out.returncode != 0:
        sys.exit(f"could not list the power requests ({out.returncode}): {out.stderr}")
    return out.stdout


def caffeinate_for(pid: int) -> list[int]:
    """`caffeinate -i -w <pid>` の処理の番号。"""
    out = subprocess.run(["pgrep", "-f", f"caffeinate -i -w {pid}$"], capture_output=True, text=True)
    return [int(x) for x in out.stdout.split()]


def held(pid: int) -> bool:
    text = listing()
    if platform.system() == "Windows":
        return REASON in text
    return any(f"pid {c}(caffeinate)" in text for c in caffeinate_for(pid)) and "PreventUserIdleSystemSleep" in text


def wait_until(what: str, check, seconds: float = 15.0) -> None:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if check():
            print(f"ok: {what}")
            return
        time.sleep(0.5)
    print(listing())
    sys.exit(f"failed: {what}")


def start(hold: str) -> tuple[subprocess.Popen, int]:
    p = subprocess.Popen([hold], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    first = p.stdout.readline().strip()
    if not first.startswith("held "):
        sys.exit(f"hold_awake did not hold: {first!r}")
    return p, int(first.split()[1])


def kill(p: subprocess.Popen, pid: int) -> None:
    if platform.system() == "Windows":
        subprocess.run(["taskkill", "/F", "/PID", str(pid)], check=True)
    else:
        os.kill(pid, signal.SIGKILL)
    p.wait(timeout=15)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--hold", required=True)
    args = ap.parse_args()

    if platform.system() == "Windows" and REASON in listing():
        sys.exit("a request is already there before starting")

    p, pid = start(args.hold)
    wait_until("the request shows while holding", lambda: held(pid))
    print(listing())
    p.stdin.write("release\n")
    p.stdin.flush()
    if p.stdout.readline().strip() != "released":
        sys.exit("hold_awake did not release")
    wait_until("the request is gone after releasing", lambda: not held(pid))
    kill(p, pid)

    p, pid = start(args.hold)
    wait_until("the request shows again", lambda: held(pid))
    kill(p, pid)
    wait_until("the request is gone after the process was killed", lambda: not held(pid))
    if platform.system() != "Windows":
        wait_until("caffeinate is not left behind", lambda: not caffeinate_for(pid))
    print(listing())


if __name__ == "__main__":
    main()
