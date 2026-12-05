"""縦長に回す向きを、同梱の FFmpeg で確かめる（#40、設計書 7.8）。

中核が組み立てる行は `-vf transpose=clock`（時計回り）と `-vf transpose=cclock`（反時計回り）。
1920×1080 の黒い画面の左上に白い四角を置いて1コマだけ回し、四角がどの角に移ったかと、大きさが 1080×1920 になったかを見る。
時計回りなら右上、反時計回りなら左下に移るはず。

使い方：python3 rotate_check.py <ffmpeg>
"""

import subprocess
import sys

W, H = 1920, 1080
EXPECT = {"clock": "top_right", "cclock": "bottom_left"}


def corners(raw: bytes, w: int, h: int) -> dict[str, int]:
    at = lambda x, y: raw[y * w + x]  # noqa: E731
    m = 50
    return {
        "top_left": at(m, m),
        "top_right": at(w - m, m),
        "bottom_left": at(m, h - m),
        "bottom_right": at(w - m, h - m),
    }


def main() -> int:
    ffmpeg = sys.argv[1]
    failed = 0
    for name, want in EXPECT.items():
        line = [
            ffmpeg, "-hide_banner", "-v", "error",
            "-f", "lavfi", "-i", f"color=black:s={W}x{H},drawbox=x=0:y=0:w=200:h=200:color=white:t=fill",
            "-vf", f"transpose={name}",
            "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-",
        ]
        raw = subprocess.run(line, check=True, capture_output=True).stdout
        w, h = H, W
        if len(raw) != w * h:
            print(f"{name}: size is not {w}x{h} ({len(raw)} bytes)")
            failed += 1
            continue
        lit = [k for k, v in corners(raw, w, h).items() if v > 200]
        ok = lit == [want]
        print(f"{name}: {w}x{h}, white corner {lit} (expected {want}) {'ok' if ok else 'NG'}")
        failed += 0 if ok else 1
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
