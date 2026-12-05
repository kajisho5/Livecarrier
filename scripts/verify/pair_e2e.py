#!/usr/bin/env python3
"""PC2台の二重化を、同じ PC で送出役を2つ動かして確かめる（イシュー #18、設計書 7.6）。

メインと待機のバックアップは、それぞれ別の置き場（Windows は LOCALAPPDATA と名前付きパイプの名前、macOS は TMPDIR と HOME）を使う別の送出役にする。
知らせはループバック（127.0.0.1）で送り合う。合言葉は試験用の配信キーと同じ値（test-keys の送出役は、どの名前にもこの値を返す）。
メインは受け口 A（SRT 19460）へ、バックアップは受け口 B（SRT 19461）へ送る。戻りの映像は「戻りの URL がない」として渡し、
現場ファイルの without_return は take_over にする。

順に次のことを起こして確かめる。
  P1 メインが始め、受け口 A に届く
  P2 バックアップが待機する。互いの知らせが届き、バックアップはメインが送っているのを見る。バックアップは送らない
  P3 人がメインを止めると、知らせが届かなくなっても、バックアップは引き継がない（受け口 B に届かない）
  P4 メインを始め直すと、バックアップはまたメインを見る
  P5 メインの窓と送出役を強制終了する（メインの PC が落ちた）。メインの FFmpeg が残らない
  P6 バックアップが引き継ぎ、受け口 B に届く。引き継いだことと、その時刻（壁の時計）が状態に出る
  P7 メインが見えないあいだは、メインへ戻せない
  P8 メインを始め直すと、メインは「バックアップが引き継いだ」と知る
  P9 バックアップをメインへ戻す。バックアップは送るのをやめ、また待機する。FFmpeg が終わったあと、受け口 B に届かない。
     窓（の代わり）が始め直しを頼まない
  P10 バックアップの記録に「待機を始めた」「引き継いだ」「メインへ戻した」があり、メインの記録に「バックアップが引き継いだ」がある
  P11 片付け：両方を止め、FFmpeg が残らない
最後に、試験用の配信キー（合言葉）が窓の代わりの出力と送出役の記録・本番の記録に平文で出ていないことを確かめる。

使い方:
  python3 scripts/verify/pair_e2e.py --sender <送出役> --standin <窓の代わり> \
      --receiver-ffmpeg <受け手に使う FFmpeg> --target <windows-x86_64|macos-arm64> --out <結果のフォルダ>
Python の標準ライブラリだけを使う。
"""

from __future__ import annotations

import argparse
import copy
import json
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path

import sender_e2e as e2e
from sender_e2e import IS_WINDOWS, TEST_KEY, Failed, Receiver, Standin, alive, guards_of, kill, pids_of

PORT_A, PORT_B = 19460, 19461
PAIR_MAIN, PAIR_BACKUP = 47210, 47211
LOST_SEC = 3

PAIR_VIEW = re.compile(r"\bpair=(\{[^}]*\}|-)")
STANDBY = re.compile(r"\bstandby=(true|false)")
PEER_TOOK_OVER = re.compile(r"\bpeer_took_over=(true|false)")
ACTIVE = re.compile(r"status active=(true|false)")


def profile(role: str, out_id: str, slot: str, port: int, pair_port: int, peer_port: int) -> dict:
    p = copy.deepcopy(e2e.PROFILE)
    p["name"] = "サンプル会場A 二重化の確認"
    p["role"] = role
    p["outputs"] = [{"id": out_id, "slot": slot, "label": f"Example Live {slot}", "protocol": "srt",
                     "url": f"srt://127.0.0.1:{port}", "key_ref": out_id, "enabled": True, "return_url": None}]
    p["pair"] = {"peer": f"127.0.0.1:{peer_port}", "port": pair_port, "lost_sec": LOST_SEC, "failing_sec": 5,
                 "without_return": "take_over"}
    return p


def parse(line: str) -> dict | None:
    """窓の代わりの状態の行から、送出の最中か・二重化の様子・配信先の状態を読む。"""
    a = ACTIVE.search(line)
    v = PAIR_VIEW.search(line)
    if not (a and v):
        return None
    s = STANDBY.search(line)
    p = PEER_TOOK_OVER.search(line)
    return {
        "active": a.group(1) == "true",
        "pair": None if v.group(1) == "-" else json.loads(v.group(1)),
        "standby": bool(s and s.group(1) == "true"),
        "peer_took_over": bool(p and p.group(1) == "true"),
        "line": line,
    }


class Side:
    """メインかバックアップの、送出役の置き場と環境変数。"""

    def __init__(self, name: str):
        self.name = name
        # macOS のソケットの道筋の長さの上限（104 バイト）に収まるよう、短い場所に作る
        self.root = Path(tempfile.mkdtemp(prefix=f"lc{name[0]}", dir=None if IS_WINDOWS else "/tmp"))
        if IS_WINDOWS:
            # 名前付きパイプは利用者ごとに1つなので、test-keys の送出役だけが読む名前の後ろを分ける
            self.env = {"LOCALAPPDATA": str(self.root), "LIVECARRIER_TEST_INSTANCE": name}
        else:
            (self.root / "t").mkdir()
            (self.root / "h").mkdir()
            self.env = {"TMPDIR": str(self.root / "t"), "HOME": str(self.root / "h")}

    def runtime_dir(self) -> Path:
        if IS_WINDOWS:
            return self.root / e2e.APP_ID / "run"
        return self.root / "t" / (e2e.APP_ID + ".sender")

    def records_dir(self) -> Path:
        if IS_WINDOWS:
            return self.root / e2e.APP_ID / "records"
        if sys.platform == "darwin":
            return self.root / "h" / "Library" / "Application Support" / e2e.APP_ID / "records"
        return self.root / "h" / ".local" / "share" / e2e.APP_ID / "records"

    def records_text(self) -> str:
        d = self.records_dir()
        if not d.exists():
            return ""
        return "\n".join(f.read_text(encoding="utf-8", errors="replace") for f in sorted(d.rglob("*")) if f.is_file())


class Run(e2e.Run):
    def side_standin(self, side: Side, prof: Path, extra: dict[str, str]) -> Standin:
        s = Standin(Path(self.a.standin), self.sender, self.out, len(self.standins) + 1, self.t0,
                    (prof, e2e.ENCODER[self.a.target]), env={**side.env, **extra}, name=f"standin-{side.name}")
        self.standins.append(s)
        return s

    def states(self, w: Standin, since: float) -> list[dict]:
        return [p for x in w.since(since) if (p := parse(x))]

    def latest(self, w: Standin, since: float) -> dict | None:
        s = self.states(w, since)
        return s[-1] if s else None

    def wait_state(self, w: Standin, since: float, ok, seconds: float) -> dict | None:
        return self.wait_for(lambda: next((p for p in reversed(self.states(w, since)) if ok(p)), None), seconds)

    def said(self, w: Standin, since: float, pattern: str, seconds: float) -> str | None:
        return self.wait_for(lambda: next((x for x in w.since(since) if pattern in x), None), seconds)

    def stopped_after_hand_back(self, side: Side) -> bool:
        """送出役の記録で、最後にメインへ戻したあと、FFmpeg が終わって「stopped」と書いたか。"""
        log = side.runtime_dir() / "sender.log"
        if not log.exists():
            return False
        text = log.read_text(encoding="utf-8", errors="replace")
        i = text.rfind("handing back to the main PC")
        return i >= 0 and "livecarrier-sender: stopped" in text[i:]

    def start_main(self) -> Standin:
        return self.side_standin(self.main, self.main_profile, {})

    def run(self) -> None:
        self.main, self.backup = Side("main"), Side("backup")
        self.sides = [self.main, self.backup]
        self.main_profile = self.out / "profile-main.json"
        self.backup_profile = self.out / "profile-backup.json"
        self.main_profile.write_text(json.dumps(profile("main", "main", "main", PORT_A, PAIR_MAIN, PAIR_BACKUP),
                                                ensure_ascii=False, indent=2), encoding="utf-8")
        self.backup_profile.write_text(json.dumps(profile("backup-standby", "backup", "backup", PORT_B, PAIR_BACKUP,
                                                          PAIR_MAIN), ensure_ascii=False, indent=2), encoding="utf-8")
        if pids_of(self.ffmpeg) or guards_of(self.sender):
            raise Failed("FFmpeg from an earlier run is still running")
        self.a_rx = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0, PORT_A, "receiver-a")
        self.b_rx = Receiver(Path(self.a.receiver_ffmpeg), self.out, self.t0, PORT_B, "receiver-b")
        self.receiver = self.a_rx  # 片付けで止める

        # P1 メインが始める
        t = self.now()
        m = self.start_main()
        sending = self.wait_state(m, t, lambda p: p["active"] and "main=sending" in p["line"], 90)
        arriving = self.wait_for(lambda: self.a_rx.count_since(self.now() - 2) > 0, 30)
        self.step("P1 the main starts and destination A receives", bool(sending and arriving),
                  seconds=round(self.now() - t, 1))

        # P2 バックアップが待機する
        t = self.now()
        b = self.side_standin(self.backup, self.backup_profile,
                              {"LIVECARRIER_STANDIN_STANDBY": "1", "LIVECARRIER_STANDIN_RETURN": "not_set"})
        b_sees = self.wait_state(b, t, lambda p: p["standby"] and (p["pair"] or {}).get("kind") == "seen"
                                 and p["pair"].get("sending") is True, 60)
        m_sees = self.wait_state(m, t, lambda p: (p["pair"] or {}).get("kind") == "seen", 30)
        self.step("P2 the backup stands by and both see each other", bool(b_sees and m_sees),
                  backup=b_sees and b_sees["pair"], main=m_sees and m_sees["pair"], seconds=round(self.now() - t, 1))
        t = self.now()
        time.sleep(8)
        quiet = not any(p["active"] for p in self.states(b, t)) and self.b_rx.count_since(t) == 0
        self.step("P2b the standing-by backup does not send", quiet)

        # P3 人がメインを止める：知らせが届かなくなっても引き継がない
        t = self.now()
        m.command("stop")
        stopped = self.wait_state(b, t, lambda p: (p["pair"] or {}).get("kind") == "seen"
                                  and p["pair"].get("sending") is False, 15)
        unseen = self.wait_state(b, t, lambda p: (p["pair"] or {}).get("kind") == "unseen", LOST_SEC + 10)
        time.sleep(LOST_SEC + 5)
        held = not any(p["active"] for p in self.states(b, t)) and self.b_rx.count_since(t) == 0
        self.step("P3 the main is stopped by a person and the backup does not take over",
                  bool(stopped and unseen) and held, seconds=round(self.now() - t, 1))

        # P4 メインを始め直す
        t = self.now()
        m.command("start")
        sending = self.wait_state(m, t, lambda p: p["active"] and "main=sending" in p["line"], 60)
        b_sees = self.wait_state(b, t, lambda p: (p["pair"] or {}).get("kind") == "seen"
                                 and p["pair"].get("sending") is True, 30)
        self.step("P4 the main starts again and the backup sees it sending", bool(sending and b_sees),
                  seconds=round(self.now() - t, 1))
        time.sleep(3)

        # P5 メインの PC が落ちた：窓の代わりと送出役を強制終了する
        main_pid = self.last_pid(m, e2e.CONNECTED)
        main_ffmpeg = pids_of(self.ffmpeg)  # バックアップは待機中なので、いま動いている FFmpeg はメインのもの
        t = self.now()
        m.kill()
        if main_pid:
            kill(main_pid)
        left = self.wait_until_gone(main_ffmpeg + ([main_pid] if main_pid else []), 15)
        self.step("P5 the main PC goes down and its FFmpeg are gone", bool(main_pid and main_ffmpeg) and not left,
                  stopped=main_ffmpeg, left=left)

        # P6 バックアップが引き継ぐ
        took = self.wait_state(b, t, lambda p: p["active"] and (p["pair"] or {}).get("kind") == "took_over"
                               and "backup=sending" in p["line"], 90)
        arriving = self.wait_for(lambda: self.b_rx.count_since(self.now() - 2) > 0, 30)
        first_b = next((x for x in self.b_rx.arrivals if x > t), None)
        # 引き継いだ時刻は壁の時計（画面に日本時間で出す）。2020 年より後であること
        wall = bool(took) and took["pair"].get("at_ms", 0) > 1_577_836_800_000
        self.step("P6 the backup takes over and destination B receives", bool(took and arriving and wall),
                  pair=took and took["pair"], b_receives_after_s=round(first_b - t, 1) if first_b else None)

        # P7 メインが見えないあいだは戻せない
        t = self.now()
        b.command("hand_back")
        refused = self.said(b, t, "hand_back -> Ok(Refused { reason: CannotHandBack })", 10)
        self.step("P7 it cannot hand back while the main is out of sight", bool(refused))

        # P8 メインを始め直す。メインはバックアップが引き継いだことを知る
        t = self.now()
        m = self.start_main()
        sending = self.wait_state(m, t, lambda p: p["active"] and "main=sending" in p["line"], 90)
        knows = self.wait_state(m, t, lambda p: p["peer_took_over"], 30)
        self.step("P8 the main comes back and learns that the backup took over", bool(sending and knows),
                  seconds=round(self.now() - t, 1))

        # P9 メインへ戻す
        t = self.now()
        b_starts = self.b_rx.starts
        handed = None
        for _ in range(10):
            b.command("hand_back")
            handed = self.said(b, t, "hand_back -> Ok(Stopping)", 3)
            if handed:
                break
        standing = self.wait_state(b, t, lambda p: not p["active"] and p["standby"]
                                   and (p["pair"] or {}).get("kind") in ("seen", "unseen"), 30)
        # 止めるときの FFmpeg は、送り残しを送ってから終わる（Windows の CI では 3 秒ほどかかった）。
        # 送出役が FFmpeg の終わりを見届けて「stopped」と書いたかを見る
        stopped = self.wait_for(lambda: self.stopped_after_hand_back(self.backup), 30)
        # 受け口 B の FFmpeg は、つながりが切れたと知って終わるときに、手元に残していたコマを書き出す
        # （Windows の CI で 2 コマ）。それを「届いた」と数えないよう、受け口 B が立て直されてから見る
        rx_restarted = self.wait_for(lambda: self.b_rx.starts > b_starts, 30)
        time.sleep(1)
        quiet_from = self.now()
        time.sleep(4)
        b_quiet = self.b_rx.count_since(quiet_from) == 0
        not_told = self.wait_state(m, t, lambda p: not p["peer_took_over"], 15)
        # 戻したあと、窓が始め直しを頼まない（引き継いだ送出は窓が送りたいものではない）
        resent = sum("Resent" in x for x in b.since(t))
        self.step("P9 the backup hands back, stops sending and stands by again",
                  bool(handed and standing and stopped and rx_restarted and not_told) and b_quiet and resent == 0,
                  seconds=round(self.now() - t, 1), standing=bool(standing), ffmpeg_ended=bool(stopped),
                  receiver_b_ended=bool(rx_restarted),
                  main_not_told=bool(not_told), b_quiet=b_quiet, start_resent=resent)

        # P11 片付け（P10 は送出役が記録を書き終えてから、最後に見る）
        t = self.now()
        b.command("stop")
        m.command("stop")
        ended = self.wait_state(b, t, lambda p: p["pair"] is None and not p["active"], 15)
        pids = [p for p in (self.last_pid(m, e2e.CONNECTED), self.last_pid(b, e2e.CONNECTED)) if p]
        time.sleep(2)
        for w in (m, b):
            w.kill()
        before = pids_of(self.ffmpeg) + guards_of(self.sender)
        for p in pids:
            if alive(p):
                kill(p)
        left = self.wait_until_gone(before + pids, 15)
        self.step("P11 both are stopped, standing by ends and no FFmpeg is left", bool(ended) and not left,
                  left=left)

        backup_records = self.backup.records_text()
        main_records = self.main.records_text()
        kinds_b = [k for k in ("standby_started", "took_over", "handed_back", "standby_stopped")
                   if f'"kind":"{k}"' in backup_records]
        self.step("P10 the records say what happened",
                  len(kinds_b) == 4 and '"kind":"peer_took_over"' in main_records,
                  backup=kinds_b, main_has_peer_took_over='"kind":"peer_took_over"' in main_records)

    def finish(self, error: str | None) -> int:
        for w in self.standins:
            w.kill()
        for r in ("a_rx", "b_rx"):
            if hasattr(self, r):
                getattr(self, r).stop()
        for p in pids_of(self.ffmpeg) + guards_of(self.sender) + pids_of(self.sender):
            try:
                kill(p)
            except (Failed, OSError):
                pass
        texts: dict[str, str] = {}
        for side in getattr(self, "sides", []):
            log = side.runtime_dir() / "sender.log"
            text = log.read_text(encoding="utf-8", errors="replace") if log.exists() else ""
            (self.out / f"sender-{side.name}.log").write_text(text, encoding="utf-8")
            texts[f"sender-{side.name}.log"] = text
            texts[f"records-{side.name}"] = side.records_text()
            (self.out / f"records-{side.name}.txt").write_text(texts[f"records-{side.name}"], encoding="utf-8")
        for f in sorted(self.out.glob("standin-*.out")):
            texts[f.name] = f.read_text(encoding="utf-8", errors="replace")
        leaked = [name for name, text in texts.items() if TEST_KEY in text]
        self.steps.append({"step": "the test key and passphrase are not written in plain text", "ok": not leaked,
                           "found_in": leaked})
        ok = error is None and not leaked
        result = {"target": self.a.target, "ok": ok, "error": error, "steps": self.steps}
        (self.out / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        lines = [f"## 二重化の確認（{self.a.target}）", "", "| 確かめたこと | 結果 | 詳しく |", "|---|---|---|"]
        for s in self.steps:
            detail = {k: v for k, v in s.items() if k not in ("step", "ok")}
            lines.append(f"| {s['step']} | {'○' if s['ok'] else '×'} | `{json.dumps(detail, ensure_ascii=False)}` |")
        if error:
            lines += ["", f"止まった所：{error}"]
        (self.out / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        for name in ("sender-main.log", "sender-backup.log"):
            if name in texts:
                print(f"--- {name}")
                print(texts[name])
        for side in getattr(self, "sides", []):
            shutil.rmtree(side.root, ignore_errors=True)
        return 0 if ok else 1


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
