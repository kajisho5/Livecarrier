#!/usr/bin/env python3
"""送出の方式X・方式Yを、同じPCの中の受け口で実際に動かして比べる（イシュー #2）。

方式X：取り込み・圧縮の処理が、PCの中の受け渡し（UDP、127.0.0.1）へ出し、
       配信先ごとに別の送り出しの処理がそれを読んでそのまま流す（再圧縮しない）。
方式Y：1つの処理の中で tee と fifo を使って配信先ごとに分ける。

受け口は3つ（RTMP 2つ、SRT 1つ）。どれも同梱の FFmpeg を受け手として立て、
届いたパケットの時刻を framecrc で書き出させて、このスクリプトが読む。

使い方:
  python3 scripts/verify/send_method.py events --method X --target <windows-x86_64|macos-arm64> \
      --ffmpeg <同梱の FFmpeg> --pinned ffmpeg/PINNED.md --out <結果のフォルダ>
  python3 scripts/verify/send_method.py soak --method Y --seconds 1800 --target ... \
      --ffmpeg ... --pinned ffmpeg/PINNED.md --out ...

events: 次のことを順に起こし、ほかの受け口が止まらないか、戻るまで何秒かを測る。
  (a) SRT の受け口を止める（ほかの2つが止まらないか）
  (d) 止めた SRT の受け口を戻す（何秒で戻るか）
  (b) RTMP-B の受け口を一時停止させる（詰まり。ほかが遅れないか）
  (c) RTMP-A の送り出しだけを止めて再開する
soak:   何も起こさずに長く流し、受け口ごとに映像と音の時刻のずれが広がらないかを見る。

どちらも、FFmpeg の指紋が ffmpeg/PINNED.md と違えば何もせずに止まる。
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import signal
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import encoders  # noqa: E402  指紋の照合と、OS ごとの部品の決まりを共有する

IS_WINDOWS = os.name == "nt"

# 圧縮の部品：イシュー #3 の検証で、この環境で選ばれたもの
VIDEO_ENCODER = {"windows-x86_64": "h264_mf", "macos-arm64": "h264_videotoolbox"}

RTMP_A_PORT, RTMP_B_PORT, SRT_PORT = 19350, 19351, 19360
HANDOFF_PORTS = {"rtmp-a": 20350, "rtmp-b": 20351, "srt": 20352}  # 方式X の受け渡し
RETRY_SEC = 1.0  # どちらの方式も、送れなくなったら 1 秒ごとにつなぎ直す

# 受け口ごとの「送り先」と、受け手として立てる FFmpeg の入力
OUTPUTS = {
    "rtmp-a": {"format": "flv", "url": f"rtmp://127.0.0.1:{RTMP_A_PORT}/live/s",
               "listen": ["-listen", "1", "-i", f"rtmp://127.0.0.1:{RTMP_A_PORT}/live/s"]},
    "rtmp-b": {"format": "flv", "url": f"rtmp://127.0.0.1:{RTMP_B_PORT}/live/s",
               "listen": ["-listen", "1", "-i", f"rtmp://127.0.0.1:{RTMP_B_PORT}/live/s"]},
    "srt": {"format": "mpegts", "url": f"srt://127.0.0.1:{SRT_PORT}?mode=caller",
            "listen": ["-i", f"srt://127.0.0.1:{SRT_PORT}?mode=listener"]},
}


# ---------------------------------------------------------------- 処理の一時停止・使用量

if IS_WINDOWS:
    import ctypes
    from ctypes import wintypes

    _k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _ntdll = ctypes.WinDLL("ntdll")
    _k32.OpenProcess.restype = wintypes.HANDLE
    _k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]

    class _PMC(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
            ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
            ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
            ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t),
        ]

    def _open(pid: int, access: int):
        h = _k32.OpenProcess(access, False, pid)
        if not h:
            raise OSError(ctypes.get_last_error(), f"OpenProcess({pid}) に失敗")
        return h

    def suspend(pid: int) -> None:
        h = _open(pid, 0x0800)  # PROCESS_SUSPEND_RESUME
        try:
            st = _ntdll.NtSuspendProcess(h)
            if st != 0:
                raise OSError(st, "NtSuspendProcess に失敗")
        finally:
            _k32.CloseHandle(h)

    def resume(pid: int) -> None:
        h = _open(pid, 0x0800)
        try:
            st = _ntdll.NtResumeProcess(h)
            if st != 0:
                raise OSError(st, "NtResumeProcess に失敗")
        finally:
            _k32.CloseHandle(h)

    def usage(pid: int) -> tuple[float, int]:
        """(CPU を使った秒、いまのメモリのバイト数)"""
        h = _open(pid, 0x1000 | 0x0010)  # QUERY_LIMITED_INFORMATION | VM_READ
        try:
            c, e, k, u = (wintypes.FILETIME() for _ in range(4))
            if not _k32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u)):
                raise OSError(ctypes.get_last_error(), "GetProcessTimes に失敗")
            ticks = lambda ft: (ft.dwHighDateTime << 32) | ft.dwLowDateTime  # noqa: E731
            cpu = (ticks(k) + ticks(u)) / 1e7
            pmc = _PMC()
            pmc.cb = ctypes.sizeof(_PMC)
            if not _k32.K32GetProcessMemoryInfo(h, ctypes.byref(pmc), pmc.cb):
                raise OSError(ctypes.get_last_error(), "K32GetProcessMemoryInfo に失敗")
            return cpu, pmc.WorkingSetSize
        finally:
            _k32.CloseHandle(h)

else:

    def suspend(pid: int) -> None:
        os.kill(pid, signal.SIGSTOP)

    def resume(pid: int) -> None:
        os.kill(pid, signal.SIGCONT)

    def usage(pid: int) -> tuple[float, int]:
        out = subprocess.run(["ps", "-o", "rss=,time=", "-p", str(pid)], capture_output=True, text=True).stdout.split()
        if len(out) != 2:
            raise OSError(f"ps で {pid} を読めない")
        rss_kb, t = out
        parts = [float(x) for x in t.replace("-", ":").split(":")]
        sec = 0.0
        for p in parts:
            sec = sec * 60 + p
        return sec, int(rss_kb) * 1024


# ---------------------------------------------------------------- 受け口：届いたパケットを読む


@dataclass
class Receiver:
    """受け手の FFmpeg を1つ持ち、framecrc の行を少しずつ読む。"""

    name: str
    ffmpeg: Path
    out: Path
    t0: float
    proc: subprocess.Popen | None = None
    down: bool = False  # わざと止めている
    generation: int = 0
    video_arrivals: list = field(default_factory=list)  # 届いた時刻（開始からの秒）
    video_gens: list = field(default_factory=list)  # そのパケットが何回目の接続で届いたか
    audio_count: int = 0
    last_v: float | None = None  # いまの世代で最後に届いた映像の pts（秒）
    last_a: float | None = None
    av_samples: list = field(default_factory=list)  # (開始からの秒, 映像の pts - 音の pts)
    restarts: int = 0
    _fh = None
    _buf: str = ""
    _tb: dict = field(default_factory=dict)
    _type: dict = field(default_factory=dict)

    def start(self) -> None:
        self.generation += 1
        crc = self.out / f"recv-{self.name}-{self.generation}.crc"
        log = self.out / f"recv-{self.name}-{self.generation}.log"
        cmd = [str(self.ffmpeg), "-hide_banner", "-nostdin", "-y"] + OUTPUTS[self.name]["listen"]
        cmd += ["-map", "0", "-c", "copy", "-flush_packets", "1", "-f", "framecrc", str(crc)]
        self.proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=log.open("wb"))
        if self._fh:
            self._fh.close()
        self._fh, self._buf, self._tb, self._type = None, "", {}, {}
        self._crc = crc
        self.last_v = self.last_a = None

    def stop(self) -> None:
        if self.proc and self.proc.poll() is None:
            self.proc.kill()
            self.proc.wait()

    def poll(self, now: float) -> None:
        """新しく書かれた行を読む。"""
        if self._fh is None:
            if not self._crc.exists():
                return
            self._fh = self._crc.open("r", encoding="ascii", errors="replace")
        data = self._fh.read()
        if not data:
            return
        self._buf += data
        *lines, self._buf = self._buf.split("\n")
        t = now - self.t0
        for line in lines:
            if line.startswith("#tb "):
                idx, tb = line[4:].split(":")
                n, d = tb.strip().split("/")
                self._tb[int(idx)] = int(n) / int(d)
            elif line.startswith("#media_type "):
                idx, kind = line[12:].split(":")
                self._type[int(idx)] = kind.strip()
            elif line and not line.startswith("#"):
                f = [x.strip() for x in line.split(",")]
                idx, pts = int(f[0]), int(f[2])
                sec = pts * self._tb.get(idx, 0)
                if self._type.get(idx) == "video":
                    self.video_arrivals.append(t)
                    self.video_gens.append(self.generation)
                    self.last_v = sec
                elif self._type.get(idx) == "audio":
                    self.audio_count += 1
                    self.last_a = sec

    def sample_av(self, now: float) -> None:
        if self.last_v is not None and self.last_a is not None:
            self.av_samples.append((round(now - self.t0, 1), round(self.last_v - self.last_a, 3)))


# ---------------------------------------------------------------- 送る側


def source_and_encode(target: str) -> list[str]:
    w, h, rate = encoders.WIDTH, encoders.HEIGHT, encoders.RATE
    return [
        "-re", "-f", "lavfi", "-i", f"testsrc2=size={w}x{h}:rate={rate}",
        "-re", "-f", "lavfi", "-i", "sine=frequency=1000:sample_rate=48000",
        "-map", "0:v", "-map", "1:a",
        "-c:v", VIDEO_ENCODER[target], "-pix_fmt", encoders.PIX_FMT,
        "-b:v", encoders.BITRATE, "-g", str(encoders.GOP),
        "-c:a", "aac", "-b:a", "160k", "-ar", "48000", "-ac", "2",
    ]


class Sender:
    """方式ごとの送る側の処理をまとめて持つ。"""

    def __init__(self, method: str, target: str, ffmpeg: Path, out: Path, seconds: int | None):
        self.method, self.target, self.ffmpeg, self.out, self.seconds = method, target, ffmpeg, out, seconds
        self.procs: dict[str, subprocess.Popen] = {}
        self.stopped: set[str] = set()  # わざと止めている送り出し（方式X）
        self.next_try: dict[str, float] = {}
        self.events: list = []
        self.n = 0

    def _spawn(self, key: str, cmd: list[str]) -> None:
        self.n += 1
        log = self.out / f"send-{key}-{self.n}.log"
        lf = log.open("wb")
        lf.write(("$ " + " ".join(cmd) + "\n\n").encode("utf-8"))
        lf.flush()
        self.procs[key] = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=lf)

    def _duration(self) -> list[str]:
        return ["-t", str(self.seconds)] if self.seconds else []

    def start_encoder(self) -> None:
        base = [str(self.ffmpeg), "-hide_banner", "-nostdin", "-y"] + source_and_encode(self.target) + self._duration()
        if self.method == "Y":
            fifo = ("attempt_recovery=1:recover_any_error=1:recovery_wait_time=1:"
                    "drop_pkts_on_overflow=1:restart_with_keyframe=1:queue_size=600")
            slaves = []
            for name, o in OUTPUTS.items():
                opts = f"f={o['format']}:onfail=ignore"
                if o["format"] == "mpegts":
                    # global_header を付けると SPS・PPS が流れの中に入らないため、キーフレームごとに足す
                    opts += ":bsfs/v=dump_extra=freq=keyframe"
                slaves.append(f"[{opts}]{o['url']}")  # URL に tee の区切り（| [ ]）は入れていない
            cmd = base + ["-flags", "+global_header", "-f", "tee", "-use_fifo", "1",
                          "-fifo_options", fifo, "|".join(slaves)]
        else:
            slaves = [f"[f=mpegts:onfail=ignore]udp://127.0.0.1:{p}?pkt_size=1316" for p in HANDOFF_PORTS.values()]
            cmd = base + ["-f", "tee", "|".join(slaves)]
        self._spawn("encoder", cmd)

    def start_forwarder(self, name: str) -> None:
        o = OUTPUTS[name]
        src = f"udp://127.0.0.1:{HANDOFF_PORTS[name]}?overrun_nonfatal=1"
        cmd = [str(self.ffmpeg), "-hide_banner", "-nostdin", "-y", "-i", src, "-map", "0", "-c", "copy",
               "-f", o["format"], o["url"]]
        self._spawn(name, cmd)

    def start(self) -> None:
        if self.method == "X":
            for name in OUTPUTS:
                self.start_forwarder(name)
        self.start_encoder()

    def supervise(self, now: float, t0: float) -> None:
        """落ちた処理を、1 秒あけて立ち上げ直す（わざと止めたものは除く）。"""
        for key, p in list(self.procs.items()):
            if p.poll() is None or key in self.stopped:
                continue
            if key == "encoder" and self.seconds is not None and p.returncode == 0:
                # 長さを決めて流したとき（soak）は、決めた長さで終わるのが正しい
                self.stopped.add(key)
                self.events.append({"t": round(now - t0, 2), "what": "encoder が決めた長さを流し終えた（番号 0）"})
                continue
            if key not in self.next_try:
                self.events.append({"t": round(now - t0, 2), "what": f"{key} が終わった（番号 {p.returncode}）"})
                self.next_try[key] = now + RETRY_SEC
            elif now >= self.next_try[key]:
                del self.next_try[key]
                if key == "encoder":
                    self.start_encoder()
                else:
                    self.start_forwarder(key)
                self.events.append({"t": round(now - t0, 2), "what": f"{key} を立ち上げ直した"})

    def stop_one(self, name: str) -> None:
        self.stopped.add(name)
        p = self.procs.get(name)
        if p and p.poll() is None:
            p.kill()
            p.wait()

    def start_one(self, name: str) -> None:
        self.stopped.discard(name)
        self.next_try.pop(name, None)
        self.start_forwarder(name)

    def restart_encoder(self) -> None:
        p = self.procs["encoder"]
        if p.poll() is None:
            p.kill()
            p.wait()
        self.next_try.pop("encoder", None)
        self.start_encoder()

    def alive_pids(self) -> list[int]:
        return [p.pid for p in self.procs.values() if p.poll() is None]

    def stop_all(self) -> None:
        for p in self.procs.values():
            if p.poll() is None:
                p.kill()
                p.wait()


# ---------------------------------------------------------------- 測る


def max_gap(arrivals: list[float], start: float, end: float) -> float | None:
    """start〜end のあいだで、映像のパケットが届かなかった一番長い秒数。1つも届かなければ None。"""
    pts = [a for a in arrivals if start <= a <= end]
    if not pts:
        return None
    edges = [start] + pts + [end]
    return round(max(b - a for a, b in zip(edges, edges[1:])), 2)


def first_after(r: "Receiver", t: float, gen_before: int) -> float | None:
    """t のあと、gen_before より後の接続（受け手を立て直したあと）で最初に映像が届くまでの秒。

    前の接続に残っていたパケットは数えない。
    """
    later = [a for a, g in zip(r.video_arrivals, r.video_gens) if a > t and g > gen_before]
    return round(later[0] - t, 2) if later else None


def first_after_any(r: "Receiver", t: float) -> float | None:
    """t のあと、最初に映像が届くまでの秒（接続が続いていてもよい）。"""
    later = [a for a in r.video_arrivals if a > t]
    return round(later[0] - t, 2) if later else None


def environment(ffmpeg: Path, sha: str, target: str, method: str) -> dict:
    env = encoders.environment(ffmpeg, sha, target)
    env["method"] = method
    env["cpu_count"] = os.cpu_count()
    return env


class Run:
    def __init__(self, a: argparse.Namespace, seconds: int | None):
        self.ffmpeg = Path(a.ffmpeg).resolve()
        self.out = Path(a.out).resolve()
        self.out.mkdir(parents=True, exist_ok=True)
        self.sha = encoders.check_pinned(self.ffmpeg, Path(a.pinned), a.target)
        self.target, self.method = a.target, a.method
        self.t0 = time.monotonic()
        self.receivers = {n: Receiver(n, self.ffmpeg, self.out, self.t0) for n in OUTPUTS}
        self.sender = Sender(a.method, a.target, self.ffmpeg, self.out, seconds)
        self.usage: list = []  # 送る側の CPU・メモリ
        self._last_cpu: tuple[float, float] | None = None
        self.log: list = []

    def now(self) -> float:
        return time.monotonic() - self.t0

    def note(self, what: str) -> None:
        self.log.append({"t": round(self.now(), 2), "what": what})
        print(f"{self.now():8.1f}s  {what}", flush=True)

    def start(self) -> None:
        for r in self.receivers.values():
            r.start()
        time.sleep(1.0)
        self.sender.start()
        self.note(f"方式{self.method}を始めた")

    def tick(self) -> None:
        now = time.monotonic()
        for r in self.receivers.values():
            r.poll(now)
            # 受け手は送る側が切れると終わる。わざと止めていなければ、すぐ立て直す（いつも待っている受け口のかわり）
            if not r.down and r.proc and r.proc.poll() is not None:
                r.restarts += 1
                r.start()
        self.sender.supervise(now, self.t0)

    def sample_usage(self) -> None:
        cpu, mem = 0.0, 0
        for pid in self.sender.alive_pids():
            try:
                c, m = usage(pid)
            except OSError:
                continue
            cpu += c
            mem += m
        t = time.monotonic()
        # 立ち上げ直した処理の CPU 秒は 0 からになるので、差が負のときは使わない
        if self._last_cpu and cpu >= self._last_cpu[1]:
            pct = (cpu - self._last_cpu[1]) / (t - self._last_cpu[0]) * 100
            self.usage.append({"t": round(t - self.t0, 1), "cpu_percent": round(pct, 1), "mem_mb": round(mem / 2**20, 1)})
        self._last_cpu = (t, cpu)

    def wait_until(self, t: float, sample_every: float = 5.0) -> None:
        next_sample = self.now()
        while self.now() < t:
            self.tick()
            if self.now() >= next_sample:
                self.sample_usage()
                for r in self.receivers.values():
                    r.sample_av(time.monotonic())
                next_sample += sample_every
            time.sleep(0.1)

    def finish(self) -> None:
        self.sender.stop_all()
        for r in self.receivers.values():
            r.down = True
            r.stop()
            r.poll(time.monotonic())

    def usage_summary(self) -> dict:
        cpus = [u["cpu_percent"] for u in self.usage]
        mems = [u["mem_mb"] for u in self.usage]
        return {
            "cpu_percent_avg": round(sum(cpus) / len(cpus), 1) if cpus else None,
            "cpu_percent_max": max(cpus) if cpus else None,
            "mem_mb_max": max(mems) if mems else None,
            "note": "送る側の処理（方式X は圧縮と送り出し3つ、方式Y は1つ）の合計。CPU の % は1コアを 100 とする",
        }


# ---------------------------------------------------------------- events


def cmd_events(a: argparse.Namespace) -> int:
    run = Run(a, seconds=None)
    R = run.receivers
    run.start()
    run.wait_until(60)

    # (a) SRT の受け口を止める
    t_a = run.now()
    gen_srt = R["srt"].generation
    R["srt"].down = True
    R["srt"].stop()
    run.note("(a) SRT の受け口を止めた")
    run.wait_until(t_a + 30)

    # (d) 止めた SRT の受け口を戻す
    t_d = run.now()
    R["srt"].down = False
    R["srt"].start()
    run.note("(d) SRT の受け口を戻した")
    run.wait_until(t_d + 30)

    # (b) RTMP-B の受け口を一時停止させる（ソケットは開いたまま、読まない）
    t_b = run.now()
    gen_b = R["rtmp-b"].generation
    suspend(R["rtmp-b"].proc.pid)
    run.note("(b) RTMP-B の受け口を一時停止した")
    run.wait_until(t_b + 30)
    t_b2 = run.now()
    resume(R["rtmp-b"].proc.pid)
    run.note("(b) RTMP-B の受け口を再開した")
    run.wait_until(t_b2 + 30)

    # (c) RTMP-A の送り出しだけを止めて、再開する
    t_c = run.now()
    gen_a = R["rtmp-a"].generation
    if a.method == "X":
        run.sender.stop_one("rtmp-a")
        run.note("(c) RTMP-A の送り出しの処理だけを止めた")
        run.wait_until(t_c + 20)
        t_c2 = run.now()
        run.sender.start_one("rtmp-a")
        run.note("(c) RTMP-A の送り出しの処理を始め直した")
    else:
        # 方式Y には1つの出力だけを止める手段がない。止めて始め直すには処理ごと立ち上げ直すしかない
        run.sender.restart_encoder()
        run.note("(c) 方式Yの処理を立ち上げ直した（1つだけを止める手段がないため）")
        t_c2 = t_c
    run.wait_until(t_c2 + 40)
    t_end = run.now()
    run.finish()
    run.note("終わり")

    def win(name: str, s: float, e: float) -> dict:
        r = R[name]
        n = len([x for x in r.video_arrivals if s <= x <= e])
        return {"max_gap_sec": max_gap(r.video_arrivals, s, e), "video_packets": n}

    others_a = ["rtmp-a", "rtmp-b"]
    result = {
        "kind": "events",
        "environment": environment(run.ffmpeg, run.sha, a.target, a.method),
        "timeline": run.log,
        "sender_events": run.sender.events,
        "receiver_restarts": {n: r.restarts for n, r in R.items()},
        "baseline": {n: win(n, 10, t_a) for n in R},
        "a_stop_srt": {"others": {n: win(n, t_a, t_d) for n in others_a}},
        "d_restore_srt": {"seconds_to_first_video": first_after(R["srt"], t_d, gen_srt),
                          "others": {n: win(n, t_d, t_b) for n in others_a}},
        "b_stall_rtmp_b": {
            "others_during": {n: win(n, t_b, t_b2) for n in ["rtmp-a", "srt"]},
            "others_after": {n: win(n, t_b2, t_c) for n in ["rtmp-a", "srt"]},
            "rtmp_b_after_resume": {"seconds_to_first_video": first_after_any(R["rtmp-b"], t_b2),
                                    "receiver_generations": R["rtmp-b"].generation - gen_b,
                                    **win("rtmp-b", t_b2, t_c)},
        },
        "c_stop_one": {
            "how": "送り出しの処理だけを止めて始め直した" if a.method == "X" else "処理ごと立ち上げ直した",
            "rtmp_a_seconds_to_first_video": first_after(R["rtmp-a"], t_c2, gen_a),
            "rtmp_a": win("rtmp-a", t_c, t_end),
            "others": {n: win(n, t_c, t_end) for n in ["rtmp-b", "srt"]},
        },
        "usage": run.usage_summary(),
        "usage_samples": run.usage,
    }
    (run.out / "results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    (run.out / "summary.md").write_text(summary_events(result), encoding="utf-8")
    print(summary_events(result))
    return 0


def fmt(v) -> str:
    return "届かなかった" if v is None else f"{v} 秒"


def summary_events(r: dict) -> str:
    e = r["environment"]
    L = [
        f"## 方式{e['method']}（{e['target']}）：切断・詰まり・個別停止",
        "",
        f"- 日時：{e['time_jst']}／環境：{e['platform']}（{e['machine']}、{e['cpu_count']} 論理コア）",
        f"- FFmpeg の指紋：`{e['ffmpeg_sha256']}`（ffmpeg/PINNED.md と一致）",
        f"- 送る側の使用量：CPU 平均 {r['usage']['cpu_percent_avg']}%、最大 {r['usage']['cpu_percent_max']}%、"
        f"メモリ最大 {r['usage']['mem_mb_max']} MB（{r['usage']['note']}）",
        "",
        "「映像が届かなかった一番長い間」は、その区間で映像のパケットが受け口に届かなかった一番長い秒数。",
        "",
        "| 試したこと | 見た受け口 | 映像が届かなかった一番長い間 | 届いた映像のパケット |",
        "|---|---|---|---|",
    ]
    for n, w in r["baseline"].items():
        L.append(f"| ふだん（10秒〜） | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    for n, w in r["a_stop_srt"]["others"].items():
        L.append(f"| (a) SRT を止めた30秒 | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    for n, w in r["d_restore_srt"]["others"].items():
        L.append(f"| (d) SRT を戻した30秒 | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    for n, w in r["b_stall_rtmp_b"]["others_during"].items():
        L.append(f"| (b) RTMP-B を一時停止した30秒 | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    for n, w in r["b_stall_rtmp_b"]["others_after"].items():
        L.append(f"| (b) RTMP-B を再開したあと30秒 | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    w = r["b_stall_rtmp_b"]["rtmp_b_after_resume"]
    L.append(f"| (b) 再開したあとの RTMP-B | rtmp-b | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    for n, w in r["c_stop_one"]["others"].items():
        L.append(f"| (c) RTMP-A を止めて始め直した（{r['c_stop_one']['how']}） | {n} | {fmt(w['max_gap_sec'])} | {w['video_packets']} |")
    L += [
        "",
        "「届き始めるまで」は、受け手を立て直したあとの新しい接続で、最初に映像が届くまでの秒。前の接続に残っていたパケットは数えない。",
        "",
        f"- (d) SRT の受け口を戻してから、映像が届き始めるまで：{fmt(r['d_restore_srt']['seconds_to_first_video'])}",
        f"- (b) RTMP-B を再開してから、映像が届き始めるまで（接続が続いていればそのまま）：{fmt(r['b_stall_rtmp_b']['rtmp_b_after_resume']['seconds_to_first_video'])}"
        f"（再開のあと受け手を立て直した回数：{r['b_stall_rtmp_b']['rtmp_b_after_resume']['receiver_generations']}）",
        f"- (c) RTMP-A を始め直してから、映像が届き始めるまで：{fmt(r['c_stop_one']['rtmp_a_seconds_to_first_video'])}"
        f"（RTMP-A で映像が届かなかった一番長い間：{fmt(r['c_stop_one']['rtmp_a']['max_gap_sec'])}）",
        f"- 受け手を立て直した回数：{r['receiver_restarts']}",
        "",
        "送る側の出来事：",
        "",
    ]
    L += [f"- {x['t']} 秒：{x['what']}" for x in r["sender_events"]] or ["- なし"]
    return "\n".join(L) + "\n"


# ---------------------------------------------------------------- soak


def cmd_soak(a: argparse.Namespace) -> int:
    run = Run(a, seconds=a.seconds)
    run.start()
    run.wait_until(a.seconds + 15, sample_every=10.0)
    run.finish()
    run.note("終わり")

    expected_v = int(a.seconds * 60000 / 1001)
    expected_a = int(a.seconds * 48000 / 1024)
    per = {}
    for n, r in run.receivers.items():
        s = r.av_samples
        diffs = [d for _, d in s]
        first = diffs[: max(1, len(diffs) // 30)]  # はじめの約1分
        last = diffs[-max(1, len(diffs) // 30):]  # おわりの約1分
        per[n] = {
            "video_packets": len(r.video_arrivals),
            "video_packets_expected_about": expected_v,
            "audio_packets": r.audio_count,
            "audio_packets_expected_about": expected_a,
            "receiver_restarts": r.restarts,
            "max_gap_sec": max_gap(r.video_arrivals, 10, a.seconds - 5),
            "av_diff_first_min_avg": round(sum(first) / len(first), 3) if diffs else None,
            "av_diff_last_min_avg": round(sum(last) / len(last), 3) if diffs else None,
            "av_diff_min": min(diffs) if diffs else None,
            "av_diff_max": max(diffs) if diffs else None,
            "av_samples": s,
        }
    result = {
        "kind": "soak",
        "environment": environment(run.ffmpeg, run.sha, a.target, a.method),
        "seconds": a.seconds,
        "timeline": run.log,
        "sender_events": run.sender.events,
        "receivers": per,
        "usage": run.usage_summary(),
        "usage_samples": run.usage,
    }
    (run.out / "results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    (run.out / "summary.md").write_text(summary_soak(result), encoding="utf-8")
    print(summary_soak(result))
    return 0


def summary_soak(r: dict) -> str:
    e = r["environment"]
    L = [
        f"## 方式{e['method']}（{e['target']}）：{r['seconds']} 秒の連続",
        "",
        f"- 日時：{e['time_jst']}／環境：{e['platform']}（{e['machine']}、{e['cpu_count']} 論理コア）",
        f"- FFmpeg の指紋：`{e['ffmpeg_sha256']}`（ffmpeg/PINNED.md と一致）",
        f"- 送る側の使用量：CPU 平均 {r['usage']['cpu_percent_avg']}%、最大 {r['usage']['cpu_percent_max']}%、"
        f"メモリ最大 {r['usage']['mem_mb_max']} MB",
        "",
        "「映像と音の時刻の差」は、受け口に最後に届いた映像のパケットと音のパケットの時刻（pts）の差。",
        "受け取り方による揺れを含むので、始めと終わりで広がっていないかを見る。",
        "",
        "| 受け口 | 映像のパケット | 音のパケット | 立て直し | 届かなかった一番長い間 | 時刻の差（はじめの約1分の平均） | 時刻の差（おわりの約1分の平均） | 時刻の差の幅 |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for n, x in r["receivers"].items():
        L.append(
            f"| {n} | {x['video_packets']}（約 {x['video_packets_expected_about']}） | "
            f"{x['audio_packets']}（約 {x['audio_packets_expected_about']}） | {x['receiver_restarts']} | "
            f"{fmt(x['max_gap_sec'])} | {x['av_diff_first_min_avg']} 秒 | {x['av_diff_last_min_avg']} 秒 | "
            f"{x['av_diff_min']}〜{x['av_diff_max']} 秒 |"
        )
    L += ["", "送る側の出来事：", ""]
    L += [f"- {x['t']} 秒：{x['what']}" for x in r["sender_events"]] or ["- なし"]
    return "\n".join(L) + "\n"


def main() -> int:
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="mode", required=True)
    for name in ("events", "soak"):
        s = sub.add_parser(name)
        s.add_argument("--method", required=True, choices=["X", "Y"])
        s.add_argument("--target", required=True, choices=sorted(VIDEO_ENCODER))
        s.add_argument("--ffmpeg", required=True)
        s.add_argument("--pinned", required=True)
        s.add_argument("--out", required=True)
        if name == "soak":
            s.add_argument("--seconds", type=int, required=True)
    a = ap.parse_args()
    return cmd_events(a) if a.mode == "events" else cmd_soak(a)


if __name__ == "__main__":
    sys.exit(main())
