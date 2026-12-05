#!/usr/bin/env python3
"""リリースの前に、本物の送出役と同梱の FFmpeg で長い時間流し続ける（イシュー #38、設計書 11章「長時間の連続」）。

窓の代わり（crates/sender/examples/window_standin.rs）は sender_e2e.py と同じものを使う。
テスト信号（1920×1080、59.94 コマ、6000 kbps、AAC 160 kbps）を、同じPCの中の受け口2つへ送り続ける。
  - main：SRT（srt://127.0.0.1:19460）
  - extra：RTMP（rtmp://127.0.0.1:19476/live/<試験用のキー>）
受け手はどちらも FFmpeg で、届いたパケットの時刻を framecrc で書かせて、この台本が読む。

記録すること:
  - 止まった回数：取り込み・圧縮の処理が「動いている」でなくなった回数と、送出役が終わった回数
  - つなぎ直した回数：配信先ごとに「つなぎ直し中」になった回数
  - 映像が届かなかった一番長い間（受け口ごと。始めの 30 秒は数えない）
  - 映像と音の時刻の差（受け口ごと。はじめの約1分の平均と、おわりの約1分の平均）
  - CPU とメモリ（送出役と FFmpeg の合計。CPU の % は1コアを 100 とする）
通る条件（設計書 11章「長時間の連続」）は、止まった回数とつなぎ直した回数が 0、届かなかった一番長い間が 2 秒未満、
時刻の差の広がり（おわり − はじめ）が ±0.1 秒以内、終わったあとに FFmpeg が残らず、試験用の配信キーが平文で出ないこと。

使い方:
  python3 scripts/verify/soak_e2e.py --seconds 18000 --sender <送出役> --standin <窓の代わり> \
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import subprocess
import sys
import threading
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

import sender_e2e as e2e
from send_method import usage
from sender_e2e import Failed, Standin, alive, guards_of, kill, pids_of, runtime_dir

RTMP_PORT = 19476
WARMUP_SEC = 30  # 始めのこの秒数は、届かなかった間に数えない（つながるまでの時間）
MAX_GAP_SEC = 2.0
MAX_DRIFT_SEC = 0.1
SAMPLE_EVERY = 10.0

PROFILE = {
    **e2e.PROFILE,
    "name": "サンプル会場A 長時間の連続",
    "video": {"width": 1920, "height": 1080, "fps": "60000/1001", "bitrate_kbps": 6000, "keyframe_sec": 2},
    "audio": {"bitrate_kbps": 160, "sample_rate": 48000, "channels": 2},
    "outputs": [
        {**e2e.PROFILE["outputs"][0]},
        {"id": "extra", "slot": "extra", "label": "Example Live RTMP", "protocol": "rtmp",
         "url": f"rtmp://127.0.0.1:{RTMP_PORT}/live", "key_ref": "extra", "enabled": True, "return_url": None},
    ],
}

STATUS = re.compile(r"status active=(\w+) capture=(\w+) ")
DEST_STATE = re.compile(r"\b(main|extra)=(\w+)\b")
GAP_NOTICE = re.compile(r"\bgap since=")


class Receiver:
    """受け手の FFmpeg を1つ持ち、framecrc の行を読む。送り手が切れて終わったら立て直す。"""

    def __init__(self, name: str, ffmpeg: Path, listen: list[str], out: Path, t0: float):
        self.name, self.ffmpeg, self.listen, self.out, self.t0 = name, ffmpeg, listen, out, t0
        self.lock = threading.Lock()
        self.arrivals: list[float] = []  # 映像のパケットが届いた時刻（開始からの秒）
        self.audio = 0
        self.last_v: float | None = None
        self.last_a: float | None = None
        self.av: list[tuple[float, float]] = []  # (開始からの秒, 映像の pts − 音の pts)
        self.starts = 0
        self.stopping = False
        self.proc: subprocess.Popen | None = None
        threading.Thread(target=self._run, daemon=True).start()

    def _run(self) -> None:
        while not self.stopping:
            self.starts += 1
            log = (self.out / f"receiver-{self.name}-{self.starts}.log").open("wb")
            cmd = [str(self.ffmpeg), "-hide_banner", "-nostdin", *self.listen, "-map", "0", "-c", "copy",
                   "-flush_packets", "1", "-f", "framecrc", "-"]
            self.proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log,
                                         text=True, encoding="ascii", errors="replace")
            tb: dict[int, float] = {}
            kind: dict[int, str] = {}
            with self.lock:
                self.last_v = self.last_a = None
            assert self.proc.stdout
            for line in self.proc.stdout:
                if line.startswith("#tb "):
                    i, v = line[4:].split(":")
                    n, d = v.strip().split("/")
                    tb[int(i)] = int(n) / int(d)
                elif line.startswith("#media_type "):
                    i, v = line[12:].split(":")
                    kind[int(i)] = v.strip()
                elif line[:1].isdigit():
                    f = [x.strip() for x in line.split(",")]
                    i, pts = int(f[0]), int(f[2])
                    with self.lock:
                        if kind.get(i) == "video":
                            self.arrivals.append(time.monotonic() - self.t0)
                            self.last_v = pts * tb.get(i, 0.0)
                        elif kind.get(i) == "audio":
                            self.audio += 1
                            self.last_a = pts * tb.get(i, 0.0)
            self.proc.wait()
            log.close()
            time.sleep(0.2)

    def sample(self, now: float) -> None:
        with self.lock:
            if self.last_v is not None and self.last_a is not None:
                self.av.append((round(now, 1), round(self.last_v - self.last_a, 3)))

    def max_gap(self, start: float, end: float) -> float:
        with self.lock:
            ts = [t for t in self.arrivals if start <= t <= end]
        if not ts:
            return end - start
        edges = [start, *ts, end]
        return max(b - a for a, b in zip(edges, edges[1:]))

    def stop(self) -> None:
        self.stopping = True
        if self.proc and self.proc.poll() is None:
            self.proc.kill()


def mean(xs: list[float]) -> float | None:
    return round(sum(xs) / len(xs), 3) if xs else None


class Run(e2e.Run):
    def finish(self, error: str | None) -> int:
        for r in getattr(self, "receivers", {}).values():
            r.stop()
        return super().finish(error)

    def run(self) -> None:
        seconds = self.a.seconds
        profile = self.out / "profile.json"
        profile.write_text(json.dumps(PROFILE, ensure_ascii=False, indent=2), encoding="utf-8")
        log = runtime_dir() / "sender.log"
        if log.exists():
            log.unlink()
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        rf = Path(self.a.receiver_ffmpeg)
        self.receivers = {
            "main": Receiver("main", rf, ["-i", f"srt://127.0.0.1:{e2e.SRT_PORT}?mode=listener"], self.out, self.t0),
            "extra": Receiver("extra", rf, ["-listen", "1", "-i", f"rtmp://127.0.0.1:{RTMP_PORT}/live/{e2e.TEST_KEY}"],
                              self.out, self.t0),
        }
        self.started_at = datetime.now(timezone(timedelta(hours=9)))
        w = Standin(Path(self.a.standin), self.sender, self.out, 1, self.t0, (profile, e2e.ENCODER[self.a.target]))
        self.standins.append(w)
        both = re.compile(r"status active=true capture=Running .*\bmain=sending\b.*\bextra=sending\b")
        if not self.wait_for(lambda: any(both.search(x) for x in w.since(0)), 90):
            raise Failed("the two destinations did not start sending")
        start = self.now()
        sender_pid = self.last_pid(w, e2e.CONNECTED)
        usage_samples: list[dict] = []
        prev: dict[int, float] = {}
        prev_t = time.monotonic()
        sender_ended = 0
        print(f"[{self.now():7.2f}] sending; keep going for {seconds} s", flush=True)
        while self.now() - start < seconds:
            time.sleep(SAMPLE_EVERY)
            t = self.now()
            for r in self.receivers.values():
                r.sample(t)
            if sender_pid is None or not alive(sender_pid):
                sender_ended += 1
                break
            # 使用量：送出役と FFmpeg の合計
            pids = [sender_pid, *pids_of(self.ffmpeg)]
            cpu, mem, now_cpu = 0.0, 0, {}
            for p in pids:
                try:
                    c, m = usage(p)
                except OSError:
                    continue
                now_cpu[p] = c
                cpu += c - prev.get(p, c)
                mem += m
            wall = time.monotonic() - prev_t
            prev, prev_t = now_cpu, time.monotonic()
            usage_samples.append({"t": round(t - start), "cpu_percent": round(cpu / wall * 100, 1),
                                  "mem_mb": round(mem / 2**20, 1)})
            if int(t - start) % 600 < SAMPLE_EVERY:
                print(f"[{t:7.2f}] {round(t - start)} s {usage_samples[-1]}", flush=True)
        end = self.now()
        self.result = self.judge(w, start, end, sender_ended, usage_samples)
        # 片付け：送出役を止め、FFmpeg が残らないことを確かめる
        w.kill()
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        if sender_pid and alive(sender_pid):
            kill(sender_pid)
        left = self.wait_until_gone(before + ([sender_pid] if sender_pid else []), 15)
        for r in self.receivers.values():
            r.stop()
        self.result["ffmpeg_left"] = left
        self.result["ok"] = self.result["ok"] and not left
        (self.out / "soak.json").write_text(json.dumps(self.result, ensure_ascii=False, indent=2), encoding="utf-8")
        (self.out / "soak.md").write_text(summary(self.result), encoding="utf-8")
        print(summary(self.result), flush=True)
        self.step("the long run passes", self.result["ok"], failed=self.result["failed"], ffmpeg_left=left)

    def judge(self, w: Standin, start: float, end: float, sender_ended: int, usage_samples: list[dict]) -> dict:
        capture_stops = 0
        reconnects = {"main": 0, "extra": 0}
        not_sending = {"main": 0, "extra": 0}
        last_capture, last_state = "Running", {"main": "sending", "extra": "sending"}
        gap_notices = 0
        for line in w.since(start):
            if GAP_NOTICE.search(line):
                gap_notices += 1
            m = STATUS.search(line)
            if not m:
                continue
            if m.group(2) != "Running" and last_capture == "Running":
                capture_stops += 1
            last_capture = m.group(2)
            for d, s in DEST_STATE.findall(line):
                if s == "reconnecting" and last_state[d] != "reconnecting":
                    reconnects[d] += 1
                if s != "sending":
                    not_sending[d] += 1
                last_state[d] = s
        receivers = {}
        for n, r in self.receivers.items():
            diffs = [d for _, d in r.av]
            k = max(1, int(60 / SAMPLE_EVERY))
            first, last = mean(diffs[:k]), mean(diffs[-k:])
            receivers[n] = {
                "video_packets": len(r.arrivals),
                "audio_packets": r.audio,
                "receiver_starts": r.starts,
                "longest_gap_s": round(r.max_gap(start + WARMUP_SEC, end), 2),
                "av_first_s": first,
                "av_last_s": last,
                "av_drift_s": round(last - first, 3) if first is not None and last is not None else None,
                "av_min_s": min(diffs) if diffs else None,
                "av_max_s": max(diffs) if diffs else None,
            }
        cpus = [u["cpu_percent"] for u in usage_samples[1:]]  # 最初の値は差を取れないので除く
        mems = [u["mem_mb"] for u in usage_samples]
        failed = []
        if sender_ended:
            failed.append("the sender ended")
        if capture_stops:
            failed.append(f"capture stopped {capture_stops} time(s)")
        for d in reconnects:
            if reconnects[d]:
                failed.append(f"{d} reconnected {reconnects[d]} time(s)")
        for n, x in receivers.items():
            if x["longest_gap_s"] >= MAX_GAP_SEC:
                failed.append(f"{n}: no video for {x['longest_gap_s']} s")
            if x["av_drift_s"] is None or abs(x["av_drift_s"]) > MAX_DRIFT_SEC:
                failed.append(f"{n}: audio and video drifted {x['av_drift_s']} s")
        return {
            "ok": not failed,
            "failed": failed,
            "target": self.a.target,
            "started_jst": self.started_at.strftime("%Y-%m-%d %H:%M"),
            "seconds_planned": self.a.seconds,
            "seconds_sent": round(end - start),
            "environment": {"platform": platform.platform(), "machine": platform.machine(),
                            "cpu_count": os.cpu_count()},
            "profile": "test signal 1920x1080 59.94, 6000 kbps, AAC 160 kbps; SRT and RTMP on this PC",
            "sender_ended": sender_ended,
            "capture_stops": capture_stops,
            "reconnects": reconnects,
            "status_not_sending": not_sending,
            "gap_notices": gap_notices,
            "receivers": receivers,
            "usage": {
                "cpu_percent_avg": round(sum(cpus) / len(cpus), 1) if cpus else None,
                "cpu_percent_max": max(cpus) if cpus else None,
                "mem_mb_first": mems[0] if mems else None,
                "mem_mb_last": mems[-1] if mems else None,
                "mem_mb_max": max(mems) if mems else None,
            },
            "usage_samples": usage_samples,
        }


def hms(sec: int) -> str:
    h, rest = divmod(sec, 3600)
    return f"{h} 時間 {rest // 60} 分" if h else f"{rest // 60} 分 {rest % 60} 秒"


def summary(r: dict) -> str:
    os_name = {"windows-x86_64": "Windows", "macos-arm64": "macOS"}[r["target"]]
    u = r["usage"]
    L = [
        f"### {os_name}：{hms(r['seconds_sent'])}（{'通った' if r['ok'] else '通らなかった'}）",
        "",
        f"- 始めた日時：{r['started_jst']}（日本時間）。環境：GitHub Actions、{r['environment']['platform']}"
        f"（{r['environment']['cpu_count']} 論理コア、GPU なし）",
        "- 送ったもの：テスト信号 1920×1080、59.94 コマ、6000 kbps、音声 AAC 160 kbps。同じPCの中の SRT と RTMP の受け口へ",
        f"- 止まった回数：取り込み・圧縮 {r['capture_stops']} 回、送出役 {r['sender_ended']} 回",
        f"- つなぎ直した回数：SRT {r['reconnects']['main']} 回、RTMP {r['reconnects']['extra']} 回",
        f"- CPU（送出役と FFmpeg の合計、1コアを 100%）：平均 {u['cpu_percent_avg']}%、最大 {u['cpu_percent_max']}%",
        f"- メモリ（同じく合計）：はじめ {u['mem_mb_first']} MB、おわり {u['mem_mb_last']} MB、最大 {u['mem_mb_max']} MB",
        "",
        "| 受け口 | 映像が届かなかった一番長い間 | 映像と音の時刻の差（はじめ → おわり） | 差の幅 |",
        "|---|---|---|---|",
    ]
    for n, x in r["receivers"].items():
        L.append(f"| {'SRT' if n == 'main' else 'RTMP'} | {x['longest_gap_s']} 秒 | "
                 f"{x['av_first_s']} 秒 → {x['av_last_s']} 秒 | {x['av_min_s']}〜{x['av_max_s']} 秒 |")
    if r["failed"]:
        L += ["", "通らなかった理由：" + "、".join(r["failed"])]
    return "\n".join(L) + "\n"


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--seconds", type=int, required=True)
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
