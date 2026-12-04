import { useCallback, useEffect, useRef, useState } from "react";
import {
  appInfo,
  EDIT_API,
  newVenue,
  openVenue,
  RECORD_API,
  screen,
  startAll,
  startOutput,
  stopOutput,
  venue,
  windowReady,
  type EditError,
  type OrderError,
  type Screen,
  type VenueFile,
} from "./backend";
import { EDIT_WORDS } from "./editText";
import { RECORD_WORDS } from "./recordText";
import { langOfThisPc, WORDS } from "./text";
import { Board, type Handlers, type Opening } from "./view/Board";
import { Editor } from "./view/Editor";
import { Record } from "./view/Record";
import { Stage } from "./view/Stage";

/** 状態を聞く間隔。送出役に聞く間隔（設計書 10.1）と同じ。 */
const POLL_MS = 500;

// 送出の画面（#11）。状態は 0.5 秒ごとにアプリから受け取り、そのまま描く。
// 現場ファイルがなければ開くか作る（L9）。ロックを外すと現場を編集する（L10・L6）。
export function App() {
  const lang = langOfThisPc();
  const words = WORDS[lang];
  const ew = EDIT_WORDS[lang];
  const rw = RECORD_WORDS[lang];
  const [recording, setRecording] = useState(false);
  const [s, setS] = useState<Screen | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [opening, setOpening] = useState<Opening>(null);
  const [editing, setEditing] = useState<VenueFile | null>(null);
  const announced = useRef(false);

  useEffect(() => {
    let alive = true;
    let timer: number | undefined;
    const tick = () => {
      screen().then(
        (next) => {
          if (!alive) return;
          setS(next);
          setFailed(null);
          timer = window.setTimeout(tick, POLL_MS);
        },
        (error: unknown) => {
          if (!alive) return;
          setFailed(String(error));
          timer = window.setTimeout(tick, POLL_MS);
        },
      );
    };
    tick();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, []);

  // 描けたら一度だけ、描いた名前をアプリに知らせる（GitHub Actions の起動の確認に使う）
  useEffect(() => {
    if (s === null || announced.current) return;
    announced.current = true;
    const shown = document.querySelector("[data-app-name]")?.textContent ?? "";
    appInfo()
      .then((info) => windowReady(shown, info.version, words.closeWhileSending))
      .catch((error: unknown) => console.error("window_ready:", error));
  }, [s]);

  // 送出役が応答しなくなった・送り始めたなどで、送っていないと言えなくなったら編集を終える
  const top = s?.top.kind;
  useEffect(() => {
    if (editing !== null && (top === "unknown" || top === "on_air" || top === "stopping")) setEditing(null);
  }, [editing, top]);

  const run = useCallback(
    (order: () => Promise<void>) => {
      order().then(
        () => setNotice(null),
        (e: unknown) => setNotice(words.order(e as OrderError)),
      );
    },
    [words],
  );

  const startEditing = () =>
    venue().then(
      (v) => {
        setNotice(null);
        setEditing(v);
      },
      (e: unknown) => setNotice(String(e)),
    );

  const on: Handlers = {
    startAll: () => run(startAll),
    locked: () => setNotice(words.lockedNote),
    start: (id) => run(() => startOutput(id)),
    stop: (id) => run(() => stopOutput(id)),
    edit: () => void startEditing(),
    record: () => setRecording(true),
    open: () => {
      setOpening(null);
      openVenue().then(
        (r) => {
          const message = ew.opened(r);
          if (message === null) return setOpening(null);
          const lines = r.kind === "problems" ? r.problems.map((p) => `${p.path === "" ? ew.wholeFile : `${p.path}:`} ${ew.problem(p)}`) : [];
          setOpening({ message, lines });
        },
        (e: unknown) => setOpening({ message: String(e), lines: [] }),
      );
    },
    make: () => {
      setOpening(null);
      newVenue(ew.newVenueName).then(
        (r) => {
          if (r.kind === "made") void startEditing();
        },
        (e: unknown) => setOpening({ message: ew.edit(e as EditError), lines: [] }),
      );
    },
  };

  if (s === null) {
    return (
      <main className="flex h-full items-center justify-center">
        {failed !== null && <p className="m-0 max-w-[40ch] text-[15px] text-mute">{failed}</p>}
      </main>
    );
  }
  return (
    <main className="h-full">
      <Stage>
        {recording ? (
          <Record
            lang={lang}
            rw={rw}
            venue={s.venue}
            live={top === "on_air" ? { small: words.topSmall(s.top), big: words.topBig(s.top) } : null}
            api={RECORD_API}
            onBack={() => setRecording(false)}
          />
        ) : editing !== null ? (
          <Editor
            s={s}
            initial={editing}
            lang={lang}
            words={words}
            ew={ew}
            api={EDIT_API}
            onDone={(left) => {
              setEditing(null);
              setNotice(left ? ew.notUsedYet : null);
            }}
          />
        ) : (
          <Board s={s} lang={lang} words={words} ew={ew} notice={notice} opening={opening} on={on} recordLabel={rw.open} />
        )}
      </Stage>
    </main>
  );
}
