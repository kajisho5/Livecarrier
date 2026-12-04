import { useCallback, useEffect, useRef, useState } from "react";
import {
  appInfo,
  screen,
  startAll,
  startOutput,
  stopAll,
  stopOutput,
  windowReady,
  type OrderError,
  type Screen,
} from "./backend";
import { langOfThisPc, WORDS } from "./text";
import { Board, type Handlers } from "./view/Board";
import { Stage } from "./view/Stage";

/** 状態を聞く間隔。送出役に聞く間隔（設計書 10.1）と同じ。 */
const POLL_MS = 500;

// 送出の画面（#11）。状態は 0.5 秒ごとにアプリから受け取り、そのまま描く。
export function App() {
  const lang = langOfThisPc();
  const words = WORDS[lang];
  const [s, setS] = useState<Screen | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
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
      .then((info) => windowReady(shown, info.version))
      .catch((error: unknown) => console.error("window_ready:", error));
  }, [s]);

  const run = useCallback(
    (order: () => Promise<void>) => {
      order().then(
        () => setNotice(null),
        (e: unknown) => setNotice(words.order(e as OrderError)),
      );
    },
    [words],
  );

  const on: Handlers = {
    startAll: () => run(startAll),
    stopAll: () => run(stopAll),
    start: (id) => run(() => startOutput(id)),
    stop: (id) => run(() => stopOutput(id)),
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
        <Board s={s} lang={lang} words={words} notice={notice} on={on} />
      </Stage>
    </main>
  );
}
