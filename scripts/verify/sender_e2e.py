#!/usr/bin/env python3
"""窓が落ちても送出が止まらないことを、本物の送出役と同梱の FFmpeg で確かめる（イシュー #43・#8）。

窓の代わりに、窓と同じつなぎ方をする小さなプログラム（crates/sender/examples/window_standin.rs）を使う。
受け口は同梱の FFmpeg の写しを SRT の受け手として立て、届いたパケットの時刻を読む。

順に次のことを起こして確かめる。
  1. 窓の代わりを起動し、送出を始める。受け口に届き、状態が「送っている」になる
     受け口を止めると「つなぎ直し中」になり、戻すと送出が戻る
  2. 窓の代わりを強制終了する。そのあいだも送出役は動き続け、受け口への到着が途切れない
  3. 窓の代わりを起動し直す。同じ送出役につながり、いまの状態を受け取る（送出役を起動し直さない）
  4. 送出役を強制終了する。その送出役が動かしていた FFmpeg が残らない。窓の代わりが送出役を立ち上げ直し、
     送出が戻り、途切れた秒数が記録される
  5. 片付け：送出役を強制終了し、FFmpeg が残らないことをもう一度確かめる
最後に、試験用の配信キーが窓の代わりの出力と送出役の記録に平文で出ていないことを確かめる。

使い方:
  python3 scripts/verify/sender_e2e.py --sender <送出役> --standin <窓の代わり> \
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
送出役と同じフォルダに、同梱の FFmpeg（指紋は送出役が ffmpeg/PINNED.md の値と照らす）を置いておく。
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

IS_WINDOWS = os.name == "nt"
APP_ID = "com.seventhwell.livecarrier"
SRT_PORT = 19460
# 試験用の配信キー（架空）。送出役は test-keys を付けて組み立てたときだけ、これを環境変数から読む
TEST_KEY = "e2e-fictional-key-7f3a9c"
ENCODER = {"windows-x86_64": "h264_mf", "macos-arm64": "h264_videotoolbox"}

PROFILE = {
    "format": 1,
    "name": "サンプル会場A 送出役の確認",
    "role": "main",
    "input": {"kind": "test"},
    "video": {"width": 1280, "height": 720, "fps": "30", "bitrate_kbps": 3000, "keyframe_sec": 2},
    "audio": {"bitrate_kbps": 128, "sample_rate": 48000, "channels": 2},
    "outputs": [
        {"id": "main", "slot": "main", "label": "Example Live メイン", "protocol": "srt",
         "url": f"srt://127.0.0.1:{SRT_PORT}", "key_ref": "main", "enabled": True, "return_url": None},
    ],
    "monitor": {"silence_sec": 10, "freeze_sec": 10, "black_sec": 10, "audio_target_lufs": -24,
                "alarm_sound": True},
}


class Failed(Exception):
    pass


# ---------------------------------------------------------------- 処理の扱い

if IS_WINDOWS:
    import ctypes
    from ctypes import wintypes

    _k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _k32.OpenProcess.restype = wintypes.HANDLE
    _k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    _k32.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    _k32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    _k32.CloseHandle.argtypes = [wintypes.HANDLE]
    _QUERY, _TERMINATE, _STILL_ACTIVE = 0x1000, 0x0001, 259

    def alive(pid: int) -> bool:
        h = _k32.OpenProcess(_QUERY, False, pid)
        if not h:
            return False
        try:
            code = wintypes.DWORD()
            return bool(_k32.GetExitCodeProcess(h, ctypes.byref(code))) and code.value == _STILL_ACTIVE
        finally:
            _k32.CloseHandle(h)

    def kill(pid: int) -> None:
        h = _k32.OpenProcess(_TERMINATE, False, pid)
        if not h:
            raise Failed(f"could not open process {pid} to stop it")
        try:
            if not _k32.TerminateProcess(h, 1):
                raise Failed(f"could not stop process {pid}")
        finally:
            _k32.CloseHandle(h)

    def pids_of(program: Path) -> list[int]:
        """この実行ファイルで動いている処理の番号。"""
        ps = ("Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq $env:E2E_PROGRAM } "
              "| ForEach-Object { $_.ProcessId }")
        out = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True,
                             env={**os.environ, "E2E_PROGRAM": str(program)}, timeout=60, check=True)
        return [int(x) for x in out.stdout.split()]

    def guards_of(sender: Path) -> list[int]:
        return []  # Windows では見張り役を使わない（送出役が自分ごと FFmpeg をまとめて止める）

    def runtime_dir() -> Path:
        return Path(os.environ["LOCALAPPDATA"]) / APP_ID / "run"
else:
    def alive(pid: int) -> bool:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        # 終わったが片付けられていない処理は、動いているとみなさない
        out = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True)
        return out.returncode == 0 and not out.stdout.strip().startswith("Z")

    def kill(pid: int) -> None:
        os.kill(pid, signal.SIGKILL)

    def _ps() -> list[tuple[int, str]]:
        out = subprocess.run(["ps", "-axo", "pid=,args="], capture_output=True, text=True, check=True)
        rows = []
        for line in out.stdout.splitlines():
            pid, _, args = line.strip().partition(" ")
            rows.append((int(pid), args.strip()))
        return rows

    def pids_of(program: Path) -> list[int]:
        p = str(program)
        return [pid for pid, args in _ps() if args == p or args.startswith(p + " ")]

    def guards_of(sender: Path) -> list[int]:
        p = str(sender) + " --guard "
        return [pid for pid, args in _ps() if args.startswith(p)]

    def runtime_dir() -> Path:
        # crates/sender/src/paths.rs の RUNTIME_DIR_NAME
        return Path(tempfile.gettempdir()) / (APP_ID + ".sender")


# ---------------------------------------------------------------- 受け口


class Receiver:
    """SRT の受け手。送り手が切れると受け手の FFmpeg も終わるので、終わるたびに立て直す。"""

    def __init__(self, ffmpeg: Path, out: Path, t0: float, port: int = SRT_PORT, name: str = "receiver"):
        self.ffmpeg, self.out, self.t0, self.port, self.name = ffmpeg, out, t0, port, name
        self.arrivals: list[float] = []  # 届いた時刻（開始からの秒）
        self.lock = threading.Lock()
        self.stopping = False
        self.starts = 0
        self.down = False  # わざと止めている
        self.proc: subprocess.Popen | None = None
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.stopping:
            if self.down:
                time.sleep(0.2)
                continue
            self.starts += 1
            log = (self.out / f"{self.name}-{self.starts}.log").open("wb")
            cmd = [str(self.ffmpeg), "-hide_banner", "-nostdin", "-i",
                   f"srt://127.0.0.1:{self.port}?mode=listener", "-map", "0", "-c", "copy",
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

    def take_down(self) -> None:
        self.down = True
        if self.proc and self.proc.poll() is None:
            self.proc.kill()

    def bring_up(self) -> None:
        self.down = False

    def stop(self) -> None:
        self.stopping = True
        if self.proc and self.proc.poll() is None:
            self.proc.kill()

    def count_since(self, t: float) -> int:
        with self.lock:
            return sum(1 for a in self.arrivals if a >= t)

    def max_gap(self, start: float, end: float) -> float:
        """start から end のあいだで、到着が途切れたいちばん長い秒数（両端も含める）。"""
        with self.lock:
            inside = [a for a in self.arrivals if start <= a <= end]
        points = [start] + inside + [end]
        return max(b - a for a, b in zip(points, points[1:]))


# ---------------------------------------------------------------- 窓の代わり


class Standin:
    def __init__(self, exe: Path, sender: Path, out: Path, n: int, t0: float, start: tuple[Path, ...] | None,
                 env: dict[str, str] | None = None, name: str = "standin"):
        """`start` は（現場ファイル、圧縮の方式[、予備の方式（#44）]）。`env` は足す環境変数（#18 で送出役を2つ動かすため）。"""
        self.lines: list[tuple[float, str]] = []
        self.lock = threading.Lock()
        self.t0 = t0
        self.log = (out / f"{name}-{n}.out").open("w", encoding="utf-8")
        cmd = [str(exe), str(sender)]
        if start:
            cmd += [str(x) for x in start]
        self.proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                                     errors="replace",
                                     env={**os.environ, "LIVECARRIER_TEST_KEY": TEST_KEY, **(env or {})})
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        assert self.proc.stdout
        for line in self.proc.stdout:
            t = time.monotonic() - self.t0
            with self.lock:
                self.lines.append((t, line.rstrip("\n")))
            self.log.write(f"{t:8.2f} {line}")
            self.log.flush()

    def command(self, line: str) -> None:
        """窓の代わりに1行の命令を書く（stop_output <id>、start_output <id>）。"""
        assert self.proc.stdin
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()

    def since(self, t: float) -> list[str]:
        with self.lock:
            return [line for at, line in self.lines if at >= t]

    def kill(self) -> None:
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait()


SENDING = re.compile(r"status active=true capture=Running .*\bmain=sending\b")
RETRYING = re.compile(r"status active=true .*\bmain=(reconnecting|connecting)\b")
STOPPED_ONE = re.compile(r"status active=true capture=Running .*\bmain=stopped\b")
RATE = re.compile(r"\bmain:(\d+)kbps\b")
CONNECTED = re.compile(r"Connected \{ pid: (\d+) \}")
SPAWNED = re.compile(r"Spawned \{ pid: (\d+) \}")
GAP = re.compile(r"gap since=([\d.]+) seconds=([\d.]+)")


# ---------------------------------------------------------------- 本体


class Run:
    def __init__(self, a: argparse.Namespace):
        self.a = a
        self.out = Path(a.out)
        self.out.mkdir(parents=True, exist_ok=True)
        self.t0 = time.monotonic()
        self.sender = Path(os.path.realpath(a.sender))
        self.ffmpeg = self.sender.parent / ("ffmpeg.exe" if IS_WINDOWS else "ffmpeg")
        self.steps: list[dict] = []
        self.standins: list[Standin] = []

    def now(self) -> float:
        return time.monotonic() - self.t0

    def step(self, name: str, ok: bool, **detail) -> None:
        self.steps.append({"step": name, "ok": ok, **detail})
        print(f"[{self.now():7.2f}] {'ok  ' if ok else 'FAIL'} {name} {json.dumps(detail, ensure_ascii=False)}",
              flush=True)
        if not ok:
            raise Failed(name)

    def wait_for(self, what, seconds: float, every: float = 0.25):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            v = what()
            if v:
                return v
            time.sleep(every)
        return what()

    def standin(self, start: bool) -> Standin:
        prof = (self.profile, ENCODER[self.a.target]) if start else None
        s = Standin(Path(self.a.standin), self.sender, self.out, len(self.standins) + 1, self.t0, prof)
        self.standins.append(s)
        return s

    def run(self) -> None:
        self.profile = self.out / "profile.json"
        self.profile.write_text(json.dumps(PROFILE, ensure_ascii=False, indent=2), encoding="utf-8")
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.receiver = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0)

        # 1. 始める
        t = self.now()
        w = self.standin(start=True)
        sending = self.wait_for(lambda: any(SENDING.search(x) for x in w.since(t)), 90)
        arriving = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0, 30)
        pid = self.last_pid(w, CONNECTED)
        self.step("1 started and the destination receives", bool(sending and arriving and pid),
                  sender_pid=pid, seconds=round(self.now() - t, 1))

        # 1b. 受け口を止めると、つなぎ直し中になる。戻すと送出が戻る
        t = self.now()
        self.receiver.take_down()
        retrying = self.wait_for(lambda: any(RETRYING.search(x) for x in w.since(t)), 30)
        time.sleep(max(0.0, 5 - (self.now() - t)))
        self.step("1b the destination stops and the sender shows it is reconnecting", bool(retrying),
                  seconds=round(self.now() - t, 1))
        t = self.now()
        self.receiver.bring_up()
        sending = self.wait_for(lambda: any(SENDING.search(x) for x in w.since(t)), 60)
        arriving = self.wait_for(lambda: self.receiver.count_since(t) > 0, 30)
        self.step("1c the destination comes back and sending resumes", bool(sending and arriving),
                  seconds=round(self.now() - t, 1))

        # 1d. 送っているあいだ、実測の速度が出る（#11）
        # つなぎ直した直後は測れる長さに届かず「分からない」なので、測れるまで待つ
        t = self.now()

        def measured():
            return [int(m.group(1)) for x in w.since(t) if (m := RATE.search(x))]

        shown = self.wait_for(lambda: any(r > 0 for r in measured()), 15)
        self.step("1d the measured rate is shown while sending", bool(shown),
                  kbps=measured()[-3:], seconds=round(self.now() - t, 1))

        # 1e. 配信先を1つだけ止めると、取り込みは動いたまま、その配信先には届かなくなる。始め直すと戻る（#11）
        t = self.now()
        w.command("stop_output main")
        stopped = self.wait_for(lambda: any(STOPPED_ONE.search(x) for x in w.since(t)), 15)
        time.sleep(5)
        quiet = self.receiver.count_since(self.now() - 2) == 0
        self.step("1e one destination is stopped while capture goes on", bool(stopped and quiet),
                  seconds=round(self.now() - t, 1))
        t = self.now()
        w.command("start_output main")
        sending = self.wait_for(lambda: any(SENDING.search(x) for x in w.since(t)), 60)
        arriving = self.wait_for(lambda: self.receiver.count_since(t) > 0, 30)
        self.step("1f the stopped destination is started again", bool(sending and arriving),
                  seconds=round(self.now() - t, 1))

        # 2. 窓の代わりを強制終了しても、送出は止まらない
        time.sleep(3)
        t = self.now()
        w.kill()
        time.sleep(15)
        end = self.now()
        gap = self.receiver.max_gap(t, end)
        self.step("2 the window is killed and sending goes on", alive(pid) and gap < 2.0,
                  sender_alive=alive(pid), longest_gap_s=round(gap, 2))

        # 3. 窓の代わりを起動し直すと、同じ送出役から状態を受け取る
        t = self.now()
        w = self.standin(start=False)
        sending = self.wait_for(lambda: any(SENDING.search(x) for x in w.since(t)), 15)
        again = self.last_pid(w, CONNECTED)
        spawned = any(SPAWNED.search(x) for x in w.since(t))
        self.step("3 a new window connects to the same sender and sees it sending",
                  bool(sending) and again == pid and not spawned, sender_pid=again, spawned=spawned)

        # 4. 送出役を強制終了する
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if len(pids_of(self.ffmpeg)) < 2:
            self.step("4a FFmpeg (capture and forwarder) are running", False, ffmpeg=pids_of(self.ffmpeg))
        time.sleep(2)
        t = self.now()
        kill(pid)
        left = self.wait_until_gone(before, 10)
        self.step("4b the FFmpeg of the killed sender are gone", not left, stopped=before, left=left,
                  seconds=round(self.now() - t, 1))
        gap_line = self.wait_for(lambda: next((GAP.search(x) for x in w.since(t) if GAP.search(x)), None), 60)
        new_pid = self.last_pid(w, CONNECTED)
        back = self.wait_for(lambda: self.receiver.count_since(self.now() - 2) > 0, 30)
        resumed_at = next((a for a in self.receiver.arrivals if a > t + 0.5), None)
        self.step("4c the window restarts the sender, sending comes back and the gap is recorded",
                  bool(gap_line and back and new_pid and new_pid != pid),
                  new_sender_pid=new_pid,
                  gap_recorded_s=float(gap_line.group(2)) if gap_line else None,
                  receiver_back_after_s=round(resumed_at - t, 1) if resumed_at else None)

        # 5. 片付け
        w.kill()
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        kill(new_pid)
        left = self.wait_until_gone(before, 10)
        self.step("5 after the last sender is killed, no FFmpeg is left", not left, stopped=before, left=left)

    def wait_until_gone(self, pids: list[int], seconds: float) -> list[int]:
        end = time.monotonic() + seconds
        left = [p for p in pids if alive(p)]
        while left and time.monotonic() < end:
            time.sleep(0.25)
            left = [p for p in left if alive(p)]
        return left

    @staticmethod
    def last_pid(w: Standin, pattern: re.Pattern) -> int | None:
        found = [int(m.group(1)) for x in w.since(0) if (m := pattern.search(x))]
        return found[-1] if found else None

    def finish(self, error: str | None) -> int:
        for w in self.standins:
            w.kill()
        if hasattr(self, "receiver"):
            self.receiver.stop()
        # 残っていれば止める（失敗のときだけ起こる）
        for p in pids_of(self.ffmpeg) + guards_of(self.sender) + pids_of(self.sender):
            try:
                kill(p)
            except (Failed, OSError):
                pass
        log = runtime_dir() / "sender.log"
        sender_log = log.read_text(encoding="utf-8", errors="replace") if log.exists() else ""
        (self.out / "sender.log").write_text(sender_log, encoding="utf-8")
        texts = {"sender.log": sender_log}
        for f in sorted(self.out.glob("standin-*.out")):
            texts[f.name] = f.read_text(encoding="utf-8", errors="replace")
        leaked = [name for name, text in texts.items() if TEST_KEY in text]
        self.steps.append({"step": "the test key is not written in plain text", "ok": not leaked,
                           "found_in": leaked})
        ok = error is None and not leaked
        result = {"target": self.a.target, "ok": ok, "error": error, "steps": self.steps}
        (self.out / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        lines = [f"## 送出役の確認（{self.a.target}）", "", "| 確かめたこと | 結果 | 詳しく |", "|---|---|---|"]
        for s in self.steps:
            detail = {k: v for k, v in s.items() if k not in ("step", "ok")}
            lines.append(f"| {s['step']} | {'○' if s['ok'] else '×'} | `{json.dumps(detail, ensure_ascii=False)}` |")
        if error:
            lines += ["", f"止まった所：{error}"]
        (self.out / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        print("--- sender.log")
        print(sender_log)
        return 0 if ok else 1


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--sender", required=True)
    p.add_argument("--standin", required=True)
    p.add_argument("--receiver-ffmpeg", required=True)
    p.add_argument("--target", required=True, choices=sorted(ENCODER))
    p.add_argument("--out", required=True)
    a = p.parse_args()
    # Windows の標準出力は日本語を書けない文字コードのことがある。記録をそのまま出すため UTF-8 にする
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
