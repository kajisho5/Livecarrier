import { useCallback, useEffect, useRef, useState } from "react";
import {
  appInfo,
  EDIT_API,
  monitorImage,
  notices,
  monitorView,
  newVenue,
  openVenue,
  RECORD_API,
  acknowledgeAlarm,
  returnImage,
  returnView,
  screen,
  startAll,
  standby,
  stopStandby,
  handBack,
  startOutput,
  stopOutput,
  venue,
  windowReady,
  type EditError,
  type OrderError,
  type OutPicture,
  type ReturnPicture,
  type Screen,
  type VenueFile,
} from "./backend";
import { useAlarmSound } from "./alarmSound";
import { EDIT_WORDS } from "./editText";
import { RECORD_WORDS } from "./recordText";
import { langOfThisPc, WORDS } from "./text";
import { Board, type Handlers, type Opening } from "./view/Board";
import { Editor } from "./view/Editor";
import { Licenses } from "./view/Licenses";
import { Record } from "./view/Record";
import { Stage } from "./view/Stage";

/** 状態を聞く間隔。送出役に聞く間隔（設計書 10.1）と同じ。 */
const POLL_MS = 500;

const NO_PICTURE: OutPicture = { state: "off", url: null, left_db: null, right_db: null };
const NO_RETURN: ReturnPicture = { state: "off", url: null, findings: [], alarm: null, sound: false };

/** 監視の絵（送っている映像 #14、戻りの映像 #15）。0.5 秒ごとに様子を受け取り、画像の番号が変わったときだけ画像を受け取る。
 * 画像を出さない様子になったら、前の画像はすぐ消す（古い画像を出し続けない。設計書 8.5）。
 * 窓から受け取れないときは `failed` を出す（監視が動いていないものとして出し、古い画像は出さない）。 */
function usePolledPicture<V extends { image: number | null }, P>(
  name: string,
  view: () => Promise<V>,
  image: () => Promise<ArrayBuffer>,
  picture: (v: V, url: string | null) => P,
  off: P,
  failed: (p: P) => P,
): P {
  const [shownPicture, setPicture] = useState<P>(off);
  useEffect(() => {
    let alive = true;
    let timer: number | undefined;
    let shown: { n: number; url: string } | null = null;
    const drop = () => {
      if (shown !== null) URL.revokeObjectURL(shown.url);
      shown = null;
    };
    const tick = async () => {
      try {
        const v = await view();
        if (!alive) return;
        if (v.image === null) {
          drop();
        } else if (shown?.n !== v.image) {
          const bytes = await image();
          if (!alive) return;
          drop();
          if (bytes.byteLength > 0) shown = { n: v.image, url: URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })) };
        }
        setPicture(picture(v, shown?.url ?? null));
      } catch (error: unknown) {
        console.error(`${name}:`, error);
        if (!alive) return;
        drop();
        setPicture(failed);
      }
      if (alive) timer = window.setTimeout(() => void tick(), POLL_MS);
    };
    void tick();
    return () => {
      alive = false;
      window.clearTimeout(timer);
      drop();
    };
    // 受け取り方は描き直しで変えない（呼ぶ側は決まった関数を渡す）
  }, []);
  return shownPicture;
}

function useOutPicture(): OutPicture {
  return usePolledPicture(
    "monitor",
    monitorView,
    monitorImage,
    (v, url) => ({ state: v.state, url, left_db: v.left_db, right_db: v.right_db }),
    NO_PICTURE,
    (p) => (p.state === "off" ? NO_PICTURE : { ...NO_PICTURE, state: "stopped" }),
  );
}

function useReturnPicture(): ReturnPicture {
  return usePolledPicture(
    "return",
    returnView,
    returnImage,
    (v, url) => ({ state: v.state, url, findings: v.findings, alarm: v.alarm, sound: v.sound }),
    NO_RETURN,
    // 窓から受け取れないときも、上げていた警報は消さない（自動で消さない）
    (p) => ({ ...NO_RETURN, state: p.state === "off" ? "off" : "stopped", alarm: p.alarm, sound: p.sound }),
  );
}

// 送出の画面（#11）。状態は 0.5 秒ごとにアプリから受け取り、そのまま描く。
// 現場ファイルがなければ開くか作る（L9）。ロックを外すと現場を編集する（L10・L6）。
export function App() {
  const lang = langOfThisPc();
  const words = WORDS[lang];
  const ew = EDIT_WORDS[lang];
  const rw = RECORD_WORDS[lang];
  const [recording, setRecording] = useState(false);
  const [readingLicenses, setReadingLicenses] = useState(false);
  const [s, setS] = useState<Screen | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [opening, setOpening] = useState<Opening>(null);
  const [editing, setEditing] = useState<VenueFile | null>(null);
  const announced = useRef(false);
  const picture = useOutPicture();
  const returnPicture = useReturnPicture();
  // 警報のあいだ、現場ファイルで入れていれば警報音を鳴らす（#16）。確認すると止まる
  const soundBlocked = useAlarmSound(returnPicture.alarm !== null && returnPicture.sound);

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
    standby: () => run(standby),
    stopStandby: () => run(stopStandby),
    handBack: () => run(handBack),
    locked: () => setNotice(words.lockedNote),
    start: (id) => run(() => startOutput(id)),
    stop: (id) => run(() => stopOutput(id)),
    edit: () => void startEditing(),
    record: () => setRecording(true),
    licenses: () => setReadingLicenses(true),
    acknowledge: () => void acknowledgeAlarm().catch((error: unknown) => console.error("acknowledge:", error)),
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
            onLicenses={() => setReadingLicenses(true)}
            onDone={(left) => {
              setEditing(null);
              setNotice(left ? ew.notUsedYet : null);
            }}
          />
        ) : (
          <Board s={s} lang={lang} words={words} ew={ew} notice={notice ?? (soundBlocked ? words.alarmSoundBlocked : null)} opening={opening} on={on} recordLabel={rw.open} picture={picture} returnPicture={returnPicture} />
        )}
        {/* 編集の上に重ねて出す（編集を閉じると、打ちかけの中身が渡らないため） */}
        {readingLicenses && (
          <div className="absolute inset-0 bg-panel">
            <Licenses lang={lang} ew={ew} venue={s.venue} small={words.topSmall(s.top)} load={notices} onBack={() => setReadingLicenses(false)} />
          </div>
        )}
      </Stage>
    </main>
  );
}
