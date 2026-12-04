#!/usr/bin/env python3
"""映像の圧縮の部品を、設計書 5.3 の順に実際に動かして確かめる（イシュー #3）。

使い方:
  python3 scripts/verify/encoders.py probe --target <windows-x86_64|macos-arm64> \
      --ffmpeg <同梱の FFmpeg> --pinned ffmpeg/PINNED.md --out <結果のフォルダ>
  python3 scripts/verify/encoders.py soak --target windows-x86_64 --encoder h264_mf \
      --seconds 1800 --ffmpeg <同梱の FFmpeg> --pinned ffmpeg/PINNED.md --out <結果のフォルダ>

probe: 部品ごとにテスト信号を 300 コマ（約5秒）圧縮し、できたファイルを読み直す。
       成功・失敗と FFmpeg の出力をそのまま残す。上から順に見て、最初に成功した部品を
       「選ばれる部品」とする。使える部品がなくても、ほかの方法には切り替えない。
soak:  1つの部品で、テスト信号を実時間で長く圧縮し続け、止まらないかを見る。

どちらも、FFmpeg の指紋が ffmpeg/PINNED.md と違えば何もせずに止まる。
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import platform
import re
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

JST = timezone(timedelta(hours=9), "JST")

# 設計書 5.3 の順番。ここを変えるときは設計書を先に変える
ORDER = {
    "windows-x86_64": ["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"],
    "macos-arm64": ["h264_videotoolbox"],
}
EXE_NAME = {"windows-x86_64": "ffmpeg.exe", "macos-arm64": "ffmpeg"}

# 設計書 6章の例と同じ値（1080p、59.94 コマ、6000 kbps、2秒ごとのキーフレーム）
WIDTH, HEIGHT = 1920, 1080
RATE = "60000/1001"
BITRATE = "6000k"
GOP = 120
PIX_FMT = "nv12"
PROBE_FRAMES = 300  # 59.94 コマで約 5.005 秒


def now() -> str:
    return datetime.now(JST).isoformat(timespec="seconds")


def sha256_of(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


PINNED_SECTION = "### 実行ファイルの指紋（SHA-256）"


def pinned_sha256(pinned: Path, target: str) -> str:
    """PINNED.md の「実行ファイルの指紋（SHA-256）」の節にある「| <target> | <ファイル> | `<64桁>` |」の行から値を読む。
    ほかの節（macOS の署名を除いた中身の指紋、#53）の値は読まない。"""
    rows = []
    in_section = False
    for line in pinned.read_text(encoding="utf-8").splitlines():
        if line.startswith("### "):
            in_section = line == PINNED_SECTION
        elif in_section and re.match(rf"^\|\s*{re.escape(target)}\s*\|", line):
            rows.append(line)
    values = [v for line in rows for v in re.findall(r"\b[0-9a-f]{64}\b", line)]
    if len(values) != 1:
        raise SystemExit(f"失敗: {pinned} に {target} の SHA-256 が1つだけ書かれている必要があります")
    return values[0]


def check_pinned(ffmpeg: Path, pinned: Path, target: str) -> str:
    if ffmpeg.name != EXE_NAME[target]:
        raise SystemExit(f"失敗: {target} の FFmpeg は {EXE_NAME[target]} のはずです（指定: {ffmpeg.name}）")
    want = pinned_sha256(pinned, target)
    got = sha256_of(ffmpeg)
    print(f"固定した値: {want}")
    print(f"今回の値:   {got}")
    if want != got:
        raise SystemExit("失敗: この FFmpeg は固定したものと同じではありません。確かめを始めません")
    return got


def read_progress(path: Path) -> dict[str, str]:
    """-progress のファイルの最後のまとまりを読む。まだなければ空。"""
    if not path.exists():
        return {}
    last: dict[str, str] = {}
    cur: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if "=" not in line:
            continue
        k, v = line.split("=", 1)
        cur[k.strip()] = v.strip()
        if k.strip() == "progress":
            last, cur = cur, {}
    return last


def tail(text: str, n: int) -> list[str]:
    lines = [l for l in text.splitlines() if l.strip()]
    return lines[-n:]


def run(cmd: list[str], log: Path, timeout: float) -> tuple[int | None, float, str]:
    """実行して、終わりの番号・かかった秒・stderr を返す。時間切れなら番号は None。"""
    start = time.monotonic()
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout)
        code: int | None = p.returncode
        err = p.stderr.decode("utf-8", errors="replace")
    except subprocess.TimeoutExpired as e:
        code = None
        err = (e.stderr or b"").decode("utf-8", errors="replace") + f"\n[時間切れ: {timeout} 秒]\n"
    elapsed = time.monotonic() - start
    log.write_text("$ " + " ".join(cmd) + "\n\n" + err, encoding="utf-8")
    return code, elapsed, err


def source_args(realtime: bool) -> list[str]:
    args = ["-re"] if realtime else []
    return args + ["-f", "lavfi", "-i", f"testsrc2=size={WIDTH}x{HEIGHT}:rate={RATE}"]


def encode_args(encoder: str) -> list[str]:
    return ["-c:v", encoder, "-pix_fmt", PIX_FMT, "-b:v", BITRATE, "-g", str(GOP)]


def probe_one(ffmpeg: Path, encoder: str, out: Path) -> dict:
    d = out / encoder
    d.mkdir(parents=True, exist_ok=True)
    # 部品の説明（選べる設定）も残す。あとで行の組み立て（イシュー #6）に使う
    subprocess.run(
        [str(ffmpeg), "-hide_banner", "-h", f"encoder={encoder}"],
        stdin=subprocess.DEVNULL,
        stdout=(d / "help.txt").open("wb"),
        stderr=subprocess.STDOUT,
    )
    ts = d / "encoded.ts"
    progress = d / "progress.txt"
    cmd = [str(ffmpeg), "-hide_banner", "-nostdin", "-y", "-progress", str(progress)]
    cmd += source_args(realtime=False) + ["-frames:v", str(PROBE_FRAMES)]
    cmd += encode_args(encoder) + ["-f", "mpegts", str(ts)]
    code, elapsed, err = run(cmd, d / "encode.log", timeout=120)
    prog = read_progress(progress)
    frames = int(prog.get("frame", "0") or 0)

    result = {
        "encoder": encoder,
        "command": cmd,
        "exit_code": code,
        "seconds": round(elapsed, 2),
        "frames_encoded": frames,
        "frames_expected": PROBE_FRAMES,
        "bytes": ts.stat().st_size if ts.exists() else 0,
        "stderr_tail": tail(err, 25),
    }

    # できたファイルを、同じ FFmpeg の H.264 の読み手で最後まで読めるか
    decoded = 0
    if code == 0 and ts.exists() and ts.stat().st_size > 0:
        dprog = d / "decode-progress.txt"
        dcmd = [str(ffmpeg), "-hide_banner", "-nostdin", "-v", "error", "-xerror", "-progress", str(dprog)]
        dcmd += ["-i", str(ts), "-f", "null", "-"]
        dcode, _, derr = run(dcmd, d / "decode.log", timeout=120)
        decoded = int(read_progress(dprog).get("frame", "0") or 0)
        result["decode_exit_code"] = dcode
        result["decode_stderr_tail"] = tail(derr, 10)
    result["frames_decoded"] = decoded

    result["ok"] = (
        code == 0
        and frames == PROBE_FRAMES
        and result.get("decode_exit_code") == 0
        and decoded == PROBE_FRAMES
    )
    if result["ok"]:
        reason = "成功"
    elif code is None:
        reason = "時間切れ"
    elif code != 0:
        reason = f"FFmpeg が {code} で終わった"
    elif frames != PROBE_FRAMES:
        reason = f"圧縮できたコマ数が {frames}（{PROBE_FRAMES} のはず）"
    else:
        reason = f"読み直せたコマ数が {decoded}（{PROBE_FRAMES} のはず）"
    result["reason"] = reason
    # 大きいので残さない（読み直しの結果は上に書いた）
    ts.unlink(missing_ok=True)
    return result


def environment(ffmpeg: Path, sha: str, target: str) -> dict:
    ver = subprocess.run(
        [str(ffmpeg), "-hide_banner", "-version"], stdin=subprocess.DEVNULL, capture_output=True
    ).stdout.decode("utf-8", errors="replace")
    return {
        "target": target,
        "time_jst": now(),
        "platform": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "python": sys.version.split()[0],
        "ffmpeg_sha256": sha,
        "ffmpeg_version": ver.splitlines()[0] if ver else "",
    }


def cmd_probe(a: argparse.Namespace) -> int:
    ffmpeg = Path(a.ffmpeg).resolve()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    sha = check_pinned(ffmpeg, Path(a.pinned), a.target)

    results = []
    for enc in ORDER[a.target]:
        r = probe_one(ffmpeg, enc, out)
        print(f"{enc:20s} {r['reason']}（{r['seconds']} 秒）")
        results.append(r)
    chosen = next((r["encoder"] for r in results if r["ok"]), None)
    print(f"選ばれる部品: {chosen or 'なし（このPCでは映像を圧縮できない）'}")

    report = {
        "kind": "probe",
        "environment": environment(ffmpeg, sha, a.target),
        "settings": {
            "source": f"testsrc2 {WIDTH}x{HEIGHT} {RATE}",
            "frames": PROBE_FRAMES,
            "bitrate": BITRATE,
            "gop": GOP,
            "pix_fmt": PIX_FMT,
        },
        "order": ORDER[a.target],
        "results": results,
        "chosen": chosen,
    }
    (out / "results.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    (out / "summary.md").write_text(summary_probe(report), encoding="utf-8")
    # 部品が使えないことも記録すべき結果なので、ここでは失敗で終わらない
    return 0


def summary_probe(r: dict) -> str:
    e = r["environment"]
    lines = [
        f"## {e['target']}：圧縮の部品の確かめ",
        "",
        f"- 日時：{e['time_jst']}",
        f"- 環境：{e['platform']}（{e['machine']}）",
        f"- FFmpeg：{e['ffmpeg_version']}",
        f"- FFmpeg の指紋：`{e['ffmpeg_sha256']}`（ffmpeg/PINNED.md と一致）",
        f"- 入力：{r['settings']['source']}、{r['settings']['frames']} コマ、"
        f"{r['settings']['bitrate']}、キーフレーム {r['settings']['gop']} コマごと、{r['settings']['pix_fmt']}",
        f"- 選ばれる部品：{r['chosen'] or 'なし（このPCでは映像を圧縮できない）'}",
        "",
        "| 順 | 部品 | 結果 | 圧縮できたコマ | 読み直せたコマ | 秒 |",
        "|---|---|---|---|---|---|",
    ]
    for i, x in enumerate(r["results"], 1):
        lines.append(
            f"| {i} | {x['encoder']} | {x['reason']} | {x['frames_encoded']} | {x['frames_decoded']} | {x['seconds']} |"
        )
    for x in r["results"]:
        if not x["ok"]:
            lines += ["", f"### {x['encoder']} の FFmpeg の出力（最後の部分）", "", "```"]
            lines += x["stderr_tail"] + ["```"]
    return "\n".join(lines) + "\n"


def cmd_soak(a: argparse.Namespace) -> int:
    ffmpeg = Path(a.ffmpeg).resolve()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if a.encoder not in ORDER[a.target]:
        raise SystemExit(f"失敗: {a.encoder} は {a.target} で使う部品ではありません")
    sha = check_pinned(ffmpeg, Path(a.pinned), a.target)

    progress = out / "progress.txt"
    log = out / "encode.log"
    cmd = [str(ffmpeg), "-hide_banner", "-nostdin", "-y", "-progress", str(progress), "-stats_period", "1"]
    cmd += source_args(realtime=True) + ["-t", str(a.seconds)]
    cmd += encode_args(a.encoder) + ["-f", "null", "-"]

    samples = []  # 10秒ごとの様子
    stall_limit = 10.0  # この秒数コマが増えなければ「止まった」とみなす
    stalls = []
    last_frame, last_change = -1, time.monotonic()
    start = time.monotonic()
    with log.open("wb") as lf:
        lf.write(("$ " + " ".join(cmd) + "\n\n").encode("utf-8"))
        lf.flush()
        p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=lf)
        next_sample = start + 10
        stalled_since = None
        while p.poll() is None:
            time.sleep(1)
            t = time.monotonic()
            prog = read_progress(progress)
            frame = int(prog.get("frame", "0") or 0)
            if frame != last_frame:
                if stalled_since is not None:
                    stalls.append({"from_sec": round(stalled_since - start, 1), "to_sec": round(t - start, 1)})
                    stalled_since = None
                last_frame, last_change = frame, t
            elif t - last_change >= stall_limit and stalled_since is None:
                stalled_since = last_change
            if t >= next_sample:
                samples.append(
                    {
                        "sec": round(t - start),
                        "frame": frame,
                        "fps": prog.get("fps"),
                        "speed": prog.get("speed"),
                        "drop_frames": prog.get("drop_frames"),
                        "dup_frames": prog.get("dup_frames"),
                    }
                )
                next_sample += 10
            if t - start > a.seconds + 300:
                p.kill()
                break
        code = p.wait()
    elapsed = time.monotonic() - start
    if stalled_since is not None:
        stalls.append({"from_sec": round(stalled_since - start, 1), "to_sec": None})

    final = read_progress(progress)
    frames = int(final.get("frame", "0") or 0)
    expected = int(a.seconds * 60000 / 1001)
    speeds = [float(s["speed"].rstrip("x")) for s in samples if s["speed"] and s["speed"] not in ("N/A",)]
    err = log.read_text(encoding="utf-8", errors="replace")
    report = {
        "kind": "soak",
        "environment": environment(ffmpeg, sha, a.target),
        "encoder": a.encoder,
        "command": cmd,
        "seconds_requested": a.seconds,
        "seconds_elapsed": round(elapsed, 1),
        "exit_code": code,
        "progress_end": final.get("progress") == "end",
        "frames_encoded": frames,
        "frames_expected_about": expected,
        "speed_min": min(speeds) if speeds else None,
        "speed_max": max(speeds) if speeds else None,
        "stalls": stalls,
        "samples": samples,
        "stderr_tail": tail(err, 20),
    }
    report["ok"] = (
        code == 0 and report["progress_end"] and not stalls and abs(frames - expected) <= 2
    )
    (out / "results.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    (out / "summary.md").write_text(summary_soak(report), encoding="utf-8")
    print(summary_soak(report))
    return 0


def summary_soak(r: dict) -> str:
    e = r["environment"]
    stalls = "なし" if not r["stalls"] else "、".join(
        f"{s['from_sec']} 秒〜{s['to_sec'] if s['to_sec'] is not None else '終わりまで'}" for s in r["stalls"]
    )
    lines = [
        f"## {e['target']}：{r['encoder']} の連続圧縮",
        "",
        f"- 日時：{e['time_jst']}",
        f"- 環境：{e['platform']}（{e['machine']}）",
        f"- FFmpeg の指紋：`{e['ffmpeg_sha256']}`（ffmpeg/PINNED.md と一致）",
        f"- 結果：{'止まらずに最後まで圧縮できた' if r['ok'] else '最後まで圧縮できなかった（下を見る）'}",
        f"- 指定した長さ：{r['seconds_requested']} 秒（実時間で入力）／かかった時間：{r['seconds_elapsed']} 秒",
        f"- FFmpeg の終わりの番号：{r['exit_code']}",
        f"- 圧縮できたコマ：{r['frames_encoded']}（約 {r['frames_expected_about']} のはず）",
        f"- 速さ（10秒ごと）：最小 {r['speed_min']}、最大 {r['speed_max']}",
        f"- 10秒以上コマが増えなかったところ：{stalls}",
    ]
    if not r["ok"]:
        lines += ["", "### FFmpeg の出力（最後の部分）", "", "```"] + r["stderr_tail"] + ["```"]
    return "\n".join(lines) + "\n"


def main() -> int:
    # Windows では、出力先がファイルやパイプだと既定の文字コードが cp1252 などになり、
    # 日本語を書けずに止まる。このスクリプトの出力は UTF-8 に決める
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    ap =argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="mode", required=True)
    for name in ("probe", "soak"):
        s = sub.add_parser(name)
        s.add_argument("--target", required=True, choices=sorted(ORDER))
        s.add_argument("--ffmpeg", required=True)
        s.add_argument("--pinned", required=True)
        s.add_argument("--out", required=True)
        if name == "soak":
            s.add_argument("--encoder", required=True)
            s.add_argument("--seconds", type=int, required=True)
    a = ap.parse_args()
    return cmd_probe(a) if a.mode == "probe" else cmd_soak(a)


if __name__ == "__main__":
    sys.exit(main())
