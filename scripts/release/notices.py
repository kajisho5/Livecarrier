#!/usr/bin/env python3
"""アプリに入れるライセンスの文（THIRD-PARTY-NOTICES.txt）を作る（#20）。

アプリと一緒に配る部品の名前・バージョン・ライセンスと、部品に入っているライセンスの文を1つの文書にまとめる。
- Rust の部品：窓（livecarrier）と送出役（livecarrier-sender）が使うもの。Windows と macOS の両方の分。
  組み立てのときだけ使う部品（build-dependencies、dev-dependencies）は配らないので入れない
- 画面の部品：package.json の dependencies とその先（書体を含む）。devDependencies は配らないので入れない
- 同梱の FFmpeg とその部品：ffmpeg/PINNED.md のリリースの zip の licenses/
同じ文は1回だけ書き、どの部品のものかを並べる。

使い方:
  python3 scripts/release/notices.py --ffmpeg-licenses <licenses の親のフォルダ>... --out <ファイル>
  python3 scripts/release/notices.py ... --check <ファイル>   いまの中身と同じかを確かめる（違えば 1 で終わる）
Python の標準ライブラリだけを使う。cargo と、npm ci を済ませた node_modules が要る。
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGETS = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"]
OURS = {"livecarrier", "livecarrier-sender", "livecarrier-core"}
SHIPPED = ["livecarrier", "livecarrier-sender"]
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)([-._].*)?$", re.I)


def license_texts(folder: Path) -> list[tuple[str, str]]:
    """フォルダの直下にあるライセンスの文（名前と中身）。"""
    found = []
    for f in sorted(folder.iterdir(), key=lambda p: p.name.lower()):
        if f.is_file() and LICENSE_FILE.match(f.name):
            text = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            if text:
                found.append((f.name, text))
    return found


def rust_packages() -> dict[tuple[str, str], dict]:
    """配る Rust の部品。キーは（名前, バージョン）。"""
    out: dict[tuple[str, str], dict] = {}
    for target in TARGETS:
        meta = json.loads(subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, capture_output=True, text=True).stdout)
        pkgs = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        # 配る2つから、ふつうの依存（kind が null）だけをたどる
        todo = [i for i, p in pkgs.items() if p["name"] in SHIPPED and p["source"] is None]
        seen: set[str] = set()
        while todo:
            i = todo.pop()
            if i in seen:
                continue
            seen.add(i)
            for d in nodes[i]["deps"]:
                if any(k["kind"] is None for k in d["dep_kinds"]):
                    todo.append(d["pkg"])
        for i in seen:
            p = pkgs[i]
            if p["name"] in OURS:
                continue
            out[(p["name"], p["version"])] = p
    return out


def npm_packages() -> dict[tuple[str, str], Path]:
    """配る画面の部品。キーは（名前, バージョン）、値はフォルダ。"""
    root = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))
    out: dict[tuple[str, str], Path] = {}
    todo = list(root.get("dependencies", {}))
    while todo:
        name = todo.pop()
        folder = ROOT / "node_modules" / name
        meta_file = folder / "package.json"
        if not meta_file.exists():
            sys.exit(f"失敗: node_modules に {name} がありません（npm ci を済ませてください）")
        meta = json.loads(meta_file.read_text(encoding="utf-8"))
        key = (meta["name"], meta["version"])
        if key in out:
            continue
        out[key] = folder
        todo.extend(meta.get("dependencies", {}))
    return out


def npm_license(folder: Path) -> str:
    meta = json.loads((folder / "package.json").read_text(encoding="utf-8"))
    lic = meta.get("license")
    if isinstance(lic, dict):
        lic = lic.get("type")
    return lic or "（package.json に書かれていない）"


def build(ffmpeg_licenses: list[Path]) -> str:
    groups: dict[str, list[str]] = {}  # 文 → 部品の並び
    listing: list[str] = []
    missing: list[str] = []

    def add(label: str, texts: list[tuple[str, str]]) -> None:
        if not texts:
            missing.append(label)
        for _, text in texts:
            groups.setdefault(text, [])
            if label not in groups[text]:
                groups[text].append(label)

    for (name, version), p in sorted(rust_packages().items()):
        label = f"{name} {version}"
        listing.append(f"{label}  [{p.get('license') or '（Cargo.toml に書かれていない）'}]  Rust")
        texts = license_texts(Path(p["manifest_path"]).parent)
        add(label, texts)
        if not texts and p.get("repository"):
            missing[-1] = f"{label}  [{p.get('license')}]  {p['repository']}"
    for (name, version), folder in sorted(npm_packages().items()):
        label = f"{name} {version}"
        listing.append(f"{label}  [{npm_license(folder)}]  画面")
        add(label, license_texts(folder))
    ffmpeg_files: dict[str, list[str]] = {}
    for folder in ffmpeg_licenses:
        for f in sorted(folder.iterdir()):
            if not f.is_file():
                continue
            part = re.sub(r"-(LICENSE|COPYING).*$", "", f.name)
            text = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            label = f"{part}（同梱の FFmpeg / bundled FFmpeg）"
            if f.name not in ffmpeg_files.setdefault(label, []):
                ffmpeg_files[label].append(f.name)
            groups.setdefault(text, [])
            if label not in groups[text]:
                groups[text].append(label)
    for label, names in sorted(ffmpeg_files.items()):
        listing.append(f"{label}  [{', '.join(names)}]  FFmpeg")

    own = (ROOT / "LICENSE").read_text(encoding="utf-8").strip()
    lines = [
        "Livecarrier と、一緒に配る部品のライセンス",
        "Licenses of Livecarrier and the components shipped with it",
        "",
        "このファイルは scripts/release/notices.py が作る。手で直さない。",
        "This file is made by scripts/release/notices.py. Do not edit it by hand.",
        "",
        "=" * 72,
        "Livecarrier",
        "=" * 72,
        own,
        "",
        "=" * 72,
        f"部品の一覧 / Components（{len(listing)}）",
        "=" * 72,
        *listing,
    ]
    if missing:
        lines += ["", "ライセンスの文が部品の中に無かったもの（ライセンスと、文のある場所） / "
                      "Components without a license file in the package (license and where the text is):", *missing]
    for text, labels in sorted(groups.items(), key=lambda kv: kv[1][0].lower()):
        lines += ["", "=" * 72, *labels, "-" * 72, text]
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg-licenses", type=Path, nargs="+", required=True)
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--out", type=Path)
    g.add_argument("--check", type=Path)
    a = ap.parse_args()
    text = build(a.ffmpeg_licenses)
    if a.out:
        a.out.write_text(text, encoding="utf-8", newline="\n")
        print(f"wrote {a.out} ({len(text.encode())} bytes)")
        return 0
    now = a.check.read_text(encoding="utf-8") if a.check.exists() else ""
    if now != text:
        print(f"{a.check} is out of date. Run: python3 scripts/release/notices.py --ffmpeg-licenses ... --out {a.check}")
        return 1
    print(f"{a.check} is up to date")
    return 0


if __name__ == "__main__":
    sys.exit(main())
