// 本番の記録（見本 L7、#13）。線と一覧は中核（`crates/core/src/log.rs`）が決め、ここは描くだけ。
import { useEffect, useState } from "react";
import type { RecordApi, RecordError, RecordReply, RecordRow, Tone } from "../backend";
import { csvRows, type RecordWords } from "../recordText";
import type { Lang } from "../text";
import { STAGE_H, STAGE_W, TopBar } from "./Board";
import { MarkGlyph, PillButton } from "./parts";

const LABEL_X = 28;
const LINE_X0 = 190;
const LINE_X1 = 1172;
const TICK_Y = 106;
const GRID_TOP = 120;
const GRID_BOTTOM = 360;
const FIRST_ROW_Y = 157;
const LAST_ROW_Y = 325;
const ROW_STEP = 56;
const HEAD_Y = 383;
const LIST_TOP = 408;
const ITEM_H = 52;
const TIME_X = 66;
const OUTPUT_X = 168;
const TEXT_X = 356;
/** 記録を読み直す間隔。送出の最中だけ読み直す。 */
const REFRESH_MS = 1000;

/** 配信先の行の高さの中心。多いときは見本の高さに収まるよう詰める。 */
function rowYs(n: number): number[] {
  const step = n > 1 ? Math.min(ROW_STEP, (LAST_ROW_Y - FIRST_ROW_Y) / (n - 1)) : ROW_STEP;
  return Array.from({ length: n }, (_, i) => FIRST_ROW_Y + i * step);
}

const lineX = (x: number) => LINE_X0 + x * (LINE_X1 - LINE_X0);

function toneColor(t: Tone): string | undefined {
  if (t === "attention" || t === "retrying") return "var(--color-amber)";
  if (t === "failed") return "var(--color-red)";
  return undefined;
}

const GLYPH = { done: "ok", attention: "look", retrying: "retrying", failed: "stopped" } as const;

/** 小さい印（直径 20px）。 */
function SmallMark({ tone, cx, cy, scale = 0.77 }: { tone: Tone; cx: number; cy: number; scale?: number }) {
  return (
    <g transform={`translate(${cx} ${cy}) scale(${scale})`}>
      <MarkGlyph mark={GLYPH[tone]} cx={0} cy={0} />
    </g>
  );
}

/** 秒数を時計の形（1:12:48）にする。 */
function clock(total: number): string {
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function Record({
  lang,
  rw,
  venue,
  live,
  api,
  onBack,
}: {
  lang: Lang;
  rw: RecordWords;
  venue: string | null;
  /** 送出の最中の上の帯（送出の画面と同じ文）。送っていなければ `null`。 */
  live: { small: string; big: string } | null;
  api: RecordApi;
  onBack: () => void;
}) {
  const [reply, setReply] = useState<RecordReply | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null);
  const [days, setDays] = useState("");

  const isLive = live !== null;
  useEffect(() => {
    let alive = true;
    let timer: number | undefined;
    const read = () => {
      api.recordView().then(
        (r) => {
          if (!alive) return;
          setReply(r);
          setFailed(null);
          if (isLive) timer = window.setTimeout(read, REFRESH_MS);
        },
        (e: unknown) => {
          if (!alive) return;
          setFailed(rw.error(e as RecordError));
          if (isLive) timer = window.setTimeout(read, REFRESH_MS);
        },
      );
    };
    read();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [api, rw, isLive]);

  const keep = reply?.keep_days;
  const keepDays = keep !== undefined && "Ok" in keep ? keep.Ok : null;
  useEffect(() => {
    if (keepDays !== null) setDays(String(keepDays));
  }, [keepDays]);

  const v = reply?.view ?? null;
  const has = v !== null && v.profile_name !== null;
  const stoppedFor = v?.items.find((i) => i.what.kind === "session_stopped")?.seconds ?? null;
  const top = live ?? (stoppedFor !== null ? { small: rw.sentFor, big: clock(stoppedFor) } : { small: "", big: "" });

  const save = () => {
    if (v === null) return;
    setSaid(null);
    api.saveRecordCsv({ headers: rw.csvHeaders, rows: csvRows(rw, v.items) }).then(
      (r) => setSaid(r.kind === "saved" ? { text: rw.saved, bad: false } : null),
      (e: unknown) => setSaid({ text: rw.error(e as RecordError), bad: true }),
    );
  };

  const applyDays = () => {
    const n = Number(days);
    if (!Number.isInteger(n) || n < 1 || n > 3650) {
      setSaid({ text: rw.keepRange, bad: true });
      return;
    }
    if (n === keepDays) return;
    api.setKeepDays(n).then(
      () => {
        setSaid(null);
        api.recordView().then(setReply, () => {});
      },
      (e: unknown) => setSaid({ text: rw.error(e as RecordError), bad: true }),
    );
  };

  const ys = rowYs(v?.rows.length ?? 0);
  // 配信先が多くて行を詰めたときは、名前の文字を小さくして重ならないようにする
  const rowGap = ys.length > 1 ? ys[1] - ys[0] : ROW_STEP;
  const labelSize = rowGap < 24 ? 13 : 15;
  const labelLead = Math.min(20, Math.floor(rowGap));
  // 知らせることは全部並べる（設定を読めないことと、読めない行があることは両方出す）
  const problems = [
    failed,
    keep !== undefined && "Err" in keep ? rw.keepProblem(keep.Err) : null,
    v !== null && v.unreadable > 0 ? rw.unreadable(v.unreadable) : null,
  ].filter((t): t is string => t !== null);
  const note = said ?? (problems.length > 0 ? { text: problems.join(" "), bad: true } : null);

  return (
    <div className="relative select-none" style={{ width: STAGE_W, height: STAGE_H }} lang={lang}>
      <TopBar venue={v?.profile_name ?? venue} small={top.small} big={top.big}>
        <BackButton label={rw.back} onPress={onBack} />
        {has && <PillButton label={rw.saveCsv} primary={false} onPress={save} />}
      </TopBar>

      {!has ? (
        <div className="absolute text-center" style={{ left: 0, width: STAGE_W, top: 300 }}>
          <p className="m-0 text-[17px] font-semibold">{rw.empty}</p>
          <p className="m-0 mt-2 text-[14px] text-mute">{rw.emptyNote}</p>
        </div>
      ) : (
        <>
          <svg className="absolute left-0 top-0" width={STAGE_W} height={GRID_BOTTOM + 4} aria-hidden="true" style={{ pointerEvents: "none" }}>
            {v.ticks.map((t, i) => (
              <line key={i} x1={lineX(t.x)} x2={lineX(t.x)} y1={GRID_TOP} y2={GRID_BOTTOM} stroke="var(--color-edge)" strokeWidth={1} />
            ))}
            {v.rows.map((r, i) => (
              <RowLines key={i} r={r} y={ys[i]} />
            ))}
          </svg>
          {v.ticks.map((t, i) => (
            <span
              key={i}
              className="absolute text-[13px] leading-[18px] text-mute tabular-nums"
              style={{ left: lineX(t.x) - 22, width: 44, top: TICK_Y - 9, textAlign: "center" }}
            >
              {t.label}
            </span>
          ))}
          {v.rows.map((r, i) => (
            <span
              key={i}
              className={"absolute truncate font-semibold " + (r.idle ? "text-mute" : "")}
              style={{ left: LABEL_X, top: ys[i] - labelLead / 2, width: LINE_X0 - LABEL_X - 16, fontSize: labelSize, lineHeight: `${labelLead}px` }}
              title={r.label}
            >
              {r.label}
            </span>
          ))}
        </>
      )}

      <div className="absolute flex items-center gap-4" style={{ left: LABEL_X, right: 28, top: HEAD_Y - 16, height: 32 }}>
        {has && <h2 className="m-0 shrink-0 text-[14px] font-semibold">{rw.happened}</h2>}
        {note !== null && (
          <p role={note.bad ? "alert" : undefined} className={"m-0 min-w-0 truncate text-[13px] " + (note.bad ? "text-amber" : "text-mute")} title={note.text}>
            {note.text}
          </p>
        )}
        <label className="ml-auto flex shrink-0 items-center gap-2 text-[13px] text-mute">
          {rw.keepBefore}
          <input
            type="number"
            inputMode="numeric"
            min={1}
            max={3650}
            value={days}
            onChange={(e) => setDays(e.target.value)}
            onBlur={applyDays}
            onKeyDown={(e) => {
              if (e.key === "Enter") applyDays();
            }}
            className="h-8 w-[64px] rounded-[3px] bg-well px-2 text-right text-[14px] text-ink tabular-nums"
          />
          {rw.keepAfter}
        </label>
      </div>

      {has && (
        <ol className="absolute m-0 list-none overflow-y-auto p-0" style={{ left: LABEL_X, right: 28, top: LIST_TOP, bottom: 0 }}>
          {v.items.map((it, i) => {
            const color = toneColor(it.tone);
            const text = rw.what(it.what, it.seconds);
            return (
              <li key={i} className="relative border-t border-edge" style={{ height: ITEM_H }}>
                <svg className="absolute" style={{ left: 0, top: 16 }} width={20} height={20} aria-hidden="true">
                  <SmallMark tone={it.tone} cx={10} cy={10} />
                </svg>
                <span className="absolute text-[15px] leading-[20px] text-mute tabular-nums" style={{ left: TIME_X - LABEL_X, top: 16 }}>
                  {it.time}
                </span>
                <span
                  className="absolute truncate text-[15px] leading-[20px] font-semibold"
                  style={{ left: OUTPUT_X - LABEL_X, top: 16, width: TEXT_X - OUTPUT_X - 20 }}
                  title={it.output ?? rw.whole}
                >
                  {it.output ?? <span className="font-normal text-mute">{rw.whole}</span>}
                </span>
                <span
                  className="absolute truncate text-[15px] leading-[20px]"
                  style={{ left: TEXT_X - LABEL_X, right: 0, top: 16, color }}
                  title={text}
                >
                  {text}
                </span>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}

/** 配信先1つの線と印。 */
function RowLines({ r, y }: { r: RecordRow; y: number }) {
  return (
    <g>
      {r.segments.map((s, i) => {
        const style =
          s.kind === "sending"
            ? { stroke: "var(--color-ink)", strokeWidth: "var(--line-width)" }
            : s.kind === "retrying"
              ? { stroke: "var(--color-amber)", strokeWidth: "var(--line-width)", strokeDasharray: "var(--line-dash)" }
              : { stroke: "var(--color-faint)", strokeWidth: "var(--line-width-idle)", strokeDasharray: "var(--line-dot)" };
        return <line key={i} x1={lineX(s.from)} x2={lineX(s.to)} y1={y} y2={y} style={style} />;
      })}
      {r.marks.map((m, i) => (
        <SmallMark key={i} tone={m.tone} cx={lineX(m.x)} cy={y} scale={0.62} />
      ))}
    </g>
  );
}

/** 送出の画面に戻る丸い押す物（44px、輪郭だけ）。 */
export function BackButton({ label, onPress }: { label: string; onPress: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onPress}
      className="flex size-11 shrink-0 items-center justify-center rounded-full border-[1.5px] border-edge transition-transform duration-100 hover:bg-raised active:scale-[0.96]"
    >
      <svg width="16" height="14" viewBox="0 0 16 14" aria-hidden="true">
        <path d="M7 1 1.5 7 7 13M2 7h12.5" fill="none" stroke="var(--color-ink)" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </button>
  );
}
