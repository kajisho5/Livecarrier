#!/usr/bin/env python3
"""戻りの映像の監視を、同梱の FFmpeg で確かめる（イシュー #15）。

窓と同じ部品（livecarrier_sender::return_watch）を動かす代わり（crates/sender/examples/return_standin.rs）が、
同じ PC の SRT の受け口（同梱の FFmpeg で作るテスト信号）を戻りとして読む。判定の秒数は 3 秒にする。
  1. 正常：動く模様と左右の音。画像が 1 秒に 1 枚くらい出て幅 480 px、判定は出ない
  2. 黒い画面と無音：静止・真っ黒・無音を出す
  3. 灰色の止まった画面と、左だけの音：静止と「右だけ無音」を出し、真っ黒・無音は出さない
  4. 途中で戻りが切れる：監視の FFmpeg を起動し直しながら、「受け取れない」を出す
  5. 戻りの受け口がない：始めのうちは「始めています」、30 秒を過ぎたら「受け取れない」
  6. 窓の代わりを強制終了しても、監視の FFmpeg は残らない
戻りの URL に入れた試験用の合言葉（streamid）が、出力と置き場に平文で出ていないことも確かめる。

使い方:
  python3 scripts/verify/return_e2e.py --sender <送出役> --standin <return_standin> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

from sender_e2e import IS_WINDOWS, Failed, alive, guards_of, kill, pids_of, runtime_dir

SECONDS = 3
SECRET = "return-fictional-secret-4b8e"
LINE = re.compile(r"^(\S+) return=(\w+) image=(\d+) bytes=(\d+) findings=(\S+) starts=(\d+) pid=(\S+) not_pinned=(\w+)")
# 受け口の FFmpeg に渡すテスト信号（映像, 音）
SOURCES = {
    "normal": ("testsrc2=size=1280x720:rate=30", "sine=f=1000:sample_rate=48000,pan=stereo|c0=c0|c1=c0"),
    "black_silent": ("color=c=black:size=1280x720:rate=30", "anullsrc=r=48000:cl=stereo"),
    "frozen_left_only": ("color=c=gray:size=1280x720:rate=30",
                         "aevalsrc=0.125*sin(2*PI*1000*t)|0:s=48000:c=stereo"),
}


def parse(line: str) -> dict | None:
    m = LINE.match(line)
    if not m:
        return None
    findings = {}
    if m.group(5) != "-":
        for f in m.group(5).split(","):
            kind, _, secs = f.rpartition(":")
            findings[kind] = int(secs)
    return {"t": float(m.group(1)), "state": m.group(2), "image": int(m.group(3)), "bytes": int(m.group(4)),
            "findings": findings, "starts": int(m.group(6)), "pid": None if m.group(7) == "-" else int(m.group(7)),
            "not_pinned": m.group(8) == "true"}


def jpeg_size(data: bytes) -> tuple[int, int] | None:
    """JPEG の SOF から（幅, 高さ）を読む。"""
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            return None
        marker = data[i + 1]
        length = int.from_bytes(data[i + 2:i + 4], "big")
        if marker in (0xC0, 0xC1, 0xC2):
            return int.from_bytes(data[i + 7:i + 9], "big"), int.from_bytes(data[i + 5:i + 7], "big")
        i += 2 + length
    return None


class Source:
    """戻りの受け口（SRT の listener）。`seconds` で終わる。"""

    def __init__(self, ffmpeg: Path, out: Path, name: str, port: int, seconds: int):
        video, audio = SOURCES["normal" if name == "cut" else name]
        cmd = [str(ffmpeg), "-hide_banner", "-loglevel", "error", "-nostdin",
               "-re", "-f", "lavfi", "-i", video, "-re", "-f", "lavfi", "-i", audio,
               "-map", "0:v", "-map", "1:a", "-c:v", "mpeg2video", "-b:v", "2M", "-g", "30",
               "-c:a", "aac", "-b:a", "128k", "-t", str(seconds), "-f", "mpegts",
               f"srt://127.0.0.1:{port}?mode=listener"]
        self.log = (out / f"source-{name}.log").open("wb")
        self.proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=self.log)

    def stop(self) -> None:
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait()
        self.log.close()


class Watch:
    """return_standin。標準出力を読み、行を時刻つきで残す。"""

    def __init__(self, exe: Path, ffmpeg: Path, sender: Path, out: Path, name: str, url: str, t0: float):
        self.t0 = t0
        self.lines: list[tuple[float, str]] = []
        self.lock = threading.Lock()
        self.image = out / f"return-{name}.jpg"
        self.file = (out / f"standin-{name}.out").open("w", encoding="utf-8")
        env = {**os.environ, "LIVECARRIER_STANDIN_RETURN_URL": url, "LIVECARRIER_STANDIN_RETURN_SAVE": str(self.image)}
        self.proc = subprocess.Popen([str(exe), str(ffmpeg), str(sender), *[str(SECONDS)] * 3], env=env,
                                     stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                     text=True, encoding="utf-8", errors="replace")
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self) -> None:
        assert self.proc.stdout
        for line in self.proc.stdout:
            with self.lock:
                self.lines.append((time.monotonic() - self.t0, line.rstrip("\n")))
            self.file.write(line)
            self.file.flush()

    def since(self, t: float) -> list[dict]:
        with self.lock:
            return [p for at, x in self.lines if at >= t and (p := parse(x))]

    def kill(self) -> None:
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait()
        self.thread.join(5)
        self.file.close()


class Run:
    def __init__(self, a: argparse.Namespace):
        self.a = a
        self.out = Path(a.out)
        self.out.mkdir(parents=True, exist_ok=True)
        self.t0 = time.monotonic()
        self.sender = Path(os.path.realpath(a.sender))
        self.ffmpeg = self.sender.parent / ("ffmpeg.exe" if IS_WINDOWS else "ffmpeg")
        self.steps: list[dict] = []
        self.watches: list[Watch] = []
        self.sources: list[Source] = []
        self.port = 23700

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

    def wait_until_gone(self, pids: list[int], seconds: float) -> list[int]:
        end = time.monotonic() + seconds
        left = [p for p in pids if alive(p)]
        while left and time.monotonic() < end:
            time.sleep(0.25)
            left = [p for p in left if alive(p)]
        return left

    def start(self, name: str, source_seconds: int | None) -> Watch:
        self.port += 1
        if source_seconds is not None:
            self.sources.append(Source(self.ffmpeg, self.out, name, self.port, source_seconds))
            time.sleep(1)
        url = f"srt://127.0.0.1:{self.port}?streamid={SECRET}"
        w = Watch(Path(self.a.standin), self.ffmpeg, self.sender, self.out, name, url, self.t0)
        self.watches.append(w)
        return w

    def end(self, name: str, w: Watch) -> None:
        """窓の代わりを強制終了し、監視の FFmpeg が残らないことを確かめる。受け口も止める。"""
        pids = [m["pid"] for m in w.since(0) if m["pid"]]
        pid = pids[-1] if pids else None
        w.kill()
        left = self.wait_until_gone([pid] if pid else [], 10)
        for s in self.sources:
            s.stop()
        self.sources.clear()
        self.step(f"{name}: when the window dies, the monitor FFmpeg does not stay", not left, monitor_pid=pid,
                  left=left)

    def findings_within(self, w: Watch, t: float, seconds: float, want: set[str]) -> dict | None:
        return self.wait_for(lambda: next((m for m in w.since(t) if want <= set(m["findings"])), None), seconds)

    def run(self) -> None:
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")

        # 1 正常
        t = self.now()
        w = self.start("normal", 60)
        first = self.wait_for(lambda: next((m for m in w.since(t) if m["image"] > 0), None), 30)
        if first and first["not_pinned"]:
            raise Failed("the bundled FFmpeg does not match its fingerprint")
        self.step("1 the return picture appears", bool(first), seconds=round(self.now() - t, 1))
        t = self.now()
        time.sleep(10)
        window = [m for m in w.since(t) if m["state"] == "Watching"]
        images = (window[-1]["image"] - window[0]["image"]) if window else 0
        size = jpeg_size(w.image.read_bytes()) if w.image.exists() else None
        self.step("1 about one picture a second, 480 px wide", 8 <= images <= 12 and size == (480, 270),
                  images_in_10s=images, size=f"{size[0]}x{size[1]}" if size else None)
        found = sorted({k for m in window for k in m["findings"]})
        self.step("1 a normal return has no findings", bool(window) and not found, findings=found,
                  lines=len(window))
        self.end("1", w)

        # 2 黒い画面と無音
        t = self.now()
        w = self.start("black_silent", 60)
        hit = self.findings_within(w, t, 30, {"frozen", "black", "silent"})
        self.step("2 black and silent: frozen, black and silent are found", bool(hit),
                  findings=hit["findings"] if hit else None, seconds=round(self.now() - t, 1))
        self.end("2", w)

        # 3 灰色の止まった画面と、左だけの音
        t = self.now()
        w = self.start("frozen_left_only", 60)
        hit = self.findings_within(w, t, 30, {"frozen", "one_side_silent_right"})
        time.sleep(3)
        later = w.since(self.now() - 2)
        wrong = sorted({k for m in later for k in m["findings"]} & {"black", "silent", "one_side_silent_left"})
        self.step("3 frozen gray with only the left: frozen and right side silent, nothing else", bool(hit)
                  and not wrong, findings=hit["findings"] if hit else None, wrong=wrong)
        self.end("3", w)

        # 4 途中で戻りが切れる
        t = self.now()
        w = self.start("cut", 10)
        seen = self.wait_for(lambda: next((m for m in w.since(t) if m["image"] > 0), None), 30)
        self.step("4 the return arrives before it is cut", bool(seen))
        cut = self.wait_for(lambda: self.sources[-1].proc.poll() is not None, 20)
        t_cut = self.now()
        hit = self.findings_within(w, t_cut, 30, {"not_receiving"})
        others = sorted({k for m in w.since(t_cut + 4) for k in m["findings"]} - {"not_receiving"})
        self.step("4 when the return is cut, it says not receiving and keeps retrying", bool(cut) and bool(hit)
                  and hit["starts"] >= 2 and not others, seconds=round(self.now() - t_cut, 1),
                  starts=hit["starts"] if hit else None, others=others)
        self.end("4", w)

        # 5 戻りの受け口がない
        t = self.now()
        w = self.start("no_source", None)
        time.sleep(20)
        early = sorted({m["state"] for m in w.since(t)})
        hit = self.findings_within(w, t, 25, {"not_receiving"})
        self.step("5 with no return, it says starting, then not receiving after 30 s", early == ["Starting"]
                  and bool(hit) and hit["t"] >= 29, early_states=early, at=hit["t"] if hit else None)
        self.end("5", w)

    def finish(self, error: str | None) -> int:
        for w in self.watches:
            w.kill()
        for s in self.sources:
            s.stop()
        # 残っていれば止める（失敗のときだけ起こる）
        left = pids_of(self.ffmpeg) + guards_of(self.sender)
        for p in left:
            try:
                kill(p)
            except (Failed, OSError):
                pass
        self.steps.append({"step": "6 no FFmpeg is left at the end", "ok": not left, "left": left})
        texts = {f.name: f.read_text(encoding="utf-8", errors="replace") for f in sorted(self.out.glob("standin-*.out"))}
        run = runtime_dir()
        if run.exists():
            for f in run.rglob("*"):
                if f.is_file():
                    texts[str(f)] = f.read_text(encoding="utf-8", errors="replace")
        leaked = [name for name, text in texts.items() if SECRET in text]
        self.steps.append({"step": "the return URL's secret is not written in plain text", "ok": not leaked,
                           "found_in": leaked})
        ok = error is None and not leaked and not left
        result = {"target": self.a.target, "ok": ok, "error": error, "steps": self.steps}
        (self.out / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        lines = [f"## 戻りの映像の監視の確認（{self.a.target}）", "", "| 確かめたこと | 結果 | 詳しく |", "|---|---|---|"]
        for s in self.steps:
            detail = {k: v for k, v in s.items() if k not in ("step", "ok")}
            lines.append(f"| {s['step']} | {'○' if s['ok'] else '×'} | `{json.dumps(detail, ensure_ascii=False)}` |")
        if error:
            lines += ["", f"止まった所：{error}"]
        (self.out / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        return 0 if ok else 1


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--sender", required=True)
    p.add_argument("--standin", required=True)
    p.add_argument("--target", required=True, choices=["windows-x86_64", "macos-arm64"])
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
