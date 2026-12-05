// 線・印・押す物（DESIGN.md 5〜7章）。色と太さはテーマの値（src/index.css）だけを使う。
import { useEffect, useRef, useState } from "react";
import type { Line, Mark } from "../backend";

/** 線の色・太さ・破線。 */
export function lineStyle(line: Line) {
  switch (line) {
    case "flowing":
      return { stroke: "var(--color-ink)", strokeWidth: "var(--line-width)" };
    case "retrying":
      return { stroke: "var(--color-amber)", strokeWidth: "var(--line-width)", strokeDasharray: "var(--line-dash)" };
    case "stopped":
      return { stroke: "var(--color-red)", strokeWidth: "var(--line-width)", strokeDasharray: "var(--line-dash)" };
    case "idle":
      return { stroke: "var(--color-faint)", strokeWidth: "var(--line-width-idle)", strokeDasharray: "var(--line-dot)" };
  }
}

/** 線の色（文や細い線に使う）。正常と動いていないは色なし。 */
export function troubleColor(line: Line): string | undefined {
  if (line === "retrying") return "var(--color-amber)";
  if (line === "stopped") return "var(--color-red)";
  return undefined;
}

/** 印（直径 26px）。`cx`・`cy` は中心。SVG の中に置く。 */
export function MarkGlyph({ mark, cx, cy }: { mark: Mark; cx: number; cy: number }) {
  const r = 12;
  const at = `translate(${cx} ${cy})`;
  switch (mark) {
    case "ok":
      return (
        <g transform={at}>
          <circle r={r} fill="var(--color-panel)" stroke="var(--color-ink)" strokeWidth={2} />
          <path d="M-5.5 0.5 -1.8 4.2 5.5 -3.5" fill="none" stroke="var(--color-ink)" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
        </g>
      );
    case "look":
      return (
        <g transform={at}>
          <circle r={r + 1} fill="var(--color-amber)" />
          <path d="M0 -6V2" stroke="var(--color-on-amber)" strokeWidth={2.4} strokeLinecap="round" />
          <circle cy={6} r={1.5} fill="var(--color-on-amber)" />
        </g>
      );
    case "retrying":
      return (
        <g transform={at}>
          <circle r={r + 1} fill="var(--color-amber)" />
          <path d="M5.2 -1.5A5.5 5.5 0 1 1 2.2 -5" fill="none" stroke="var(--color-on-amber)" strokeWidth={2.2} strokeLinecap="round" />
          <path d="M1 -8.2 5.6 -5.6 2.4 -1.6" fill="none" stroke="var(--color-on-amber)" strokeWidth={2.2} strokeLinecap="round" strokeLinejoin="round" />
        </g>
      );
    case "stopped":
      return (
        <g transform={at}>
          <circle r={r + 1} fill="var(--color-red)" />
          <path d="M-4.5 -4.5 4.5 4.5M4.5 -4.5 -4.5 4.5" stroke="var(--color-on-red)" strokeWidth={2.4} strokeLinecap="round" />
        </g>
      );
    case "not_yet":
      return (
        <g transform={at}>
          <circle r={r} fill="var(--color-panel)" stroke="var(--color-faint)" strokeWidth={2} strokeDasharray="3 3" />
        </g>
      );
  }
}

/** 止めるのに押し続ける時間（設計書 7.5）。 */
export const HOLD_MS = 1000;

/** 丸い押す物（44px）。始めるは INK の地、止めるは輪郭だけ。止めるは 1 秒押し続けたときだけ効く（#12）。 */
export function RoundButton({
  kind,
  label,
  onPress,
}: {
  kind: "start" | "stop";
  label: string;
  onPress: () => void;
}) {
  const start = kind === "start";
  const hold = useHold(onPress);
  const R = 21;
  const ring = 2 * Math.PI * R;
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={start ? onPress : undefined}
      {...(start ? {} : hold.handlers)}
      className={
        "relative flex size-11 select-none items-center justify-center rounded-full transition-transform duration-100 active:scale-[0.96] " +
        (start ? "bg-ink" : "border-[1.5px] border-edge hover:bg-raised")
      }
      style={start ? undefined : { touchAction: "none" }}
    >
      {start ? (
        <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 1.5v9l7.5-4.5z" fill="var(--color-panel)" />
        </svg>
      ) : (
        <>
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <rect x="1" y="1" width="8" height="8" rx="1" fill="var(--color-ink)" />
          </svg>
          {/* 押し続けているあいだ、縁が 1 秒で一周する */}
          <svg className="pointer-events-none absolute -inset-[1.5px]" width="44" height="44" viewBox="0 0 44 44" aria-hidden="true">
            <circle
              cx="22"
              cy="22"
              r={R}
              fill="none"
              stroke="var(--color-ink)"
              strokeWidth="2"
              strokeDasharray={ring}
              strokeDashoffset={hold.holding ? 0 : ring}
              transform="rotate(-90 22 22)"
              style={{ transition: hold.holding ? `stroke-dashoffset ${HOLD_MS}ms linear` : "none" }}
            />
          </svg>
        </>
      )}
    </button>
  );
}

/** 押し続けて `HOLD_MS` たったら `done` を呼ぶ。途中で離す・外れる・取り消されたら何もしない。キーボードは Space か Enter を押し続ける。 */
function useHold(done: () => void) {
  const [holding, setHolding] = useState(false);
  const timer = useRef<number | null>(null);
  const begin = () => {
    if (timer.current !== null) return;
    setHolding(true);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      setHolding(false);
      done();
    }, HOLD_MS);
  };
  const cancel = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    setHolding(false);
  };
  useEffect(() => cancel, []);
  return {
    holding,
    handlers: {
      onPointerDown: (e: React.PointerEvent<HTMLButtonElement>) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        begin();
      },
      onPointerUp: cancel,
      onPointerCancel: cancel,
      onLostPointerCapture: cancel,
      onKeyDown: (e: React.KeyboardEvent<HTMLButtonElement>) => {
        if ((e.key === " " || e.key === "Enter") && !e.repeat) {
          e.preventDefault();
          begin();
        }
      },
      onKeyUp: (e: React.KeyboardEvent<HTMLButtonElement>) => {
        if (e.key === " " || e.key === "Enter") cancel();
      },
      onBlur: cancel,
      onContextMenu: (e: React.MouseEvent) => e.preventDefault(),
    },
  };
}

/** 押し続けて効く横長の押す物（44px、輪郭だけ）。押し続けているあいだ、地が左から 1 秒で満ちる（マウスを乗せたときの地より明るい色。#18、見本 L4 の「長押しでメインへ戻す」）。 */
export function HoldPillButton({ label, onPress }: { label: string; onPress: () => void }) {
  const hold = useHold(onPress);
  return (
    <button
      type="button"
      {...hold.handlers}
      className="relative h-11 select-none overflow-hidden whitespace-nowrap rounded-full border-[1.5px] border-edge px-[18px] text-[14px] font-semibold text-ink hover:bg-raised"
      style={{ touchAction: "none" }}
    >
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 origin-left bg-faint"
        style={{
          transform: `scaleX(${hold.holding ? 1 : 0})`,
          transition: hold.holding ? `transform ${HOLD_MS}ms linear` : "none",
        }}
      />
      <span className="relative">{label}</span>
    </button>
  );
}

/** 横長の押す物（44px）。いちばん大事な操作だけ INK の地にする。 */
export function PillButton({ label, primary, onPress }: { label: string; primary: boolean; onPress: () => void }) {
  return (
    <button
      type="button"
      onClick={onPress}
      className={
        "h-11 whitespace-nowrap rounded-full px-[18px] text-[14px] font-semibold transition-transform duration-100 active:scale-[0.97] " +
        (primary ? "bg-ink text-panel" : "border-[1.5px] border-edge text-ink hover:bg-raised")
      }
    >
      {label}
    </button>
  );
}

/** 鍵の丸い押す物（44px、輪郭だけ）。かかっていれば閉じた鍵、編集中は開いた鍵（見本 L6・L10）。 */
export function LockButton({
  open,
  filled = false,
  label,
  onPress,
}: {
  open: boolean;
  /** 送出中の本番ロック（見本 L1・L2）：INK の地に暗い鍵。 */
  filled?: boolean;
  label: string;
  onPress: () => void;
}) {
  const fg = filled ? "var(--color-panel)" : "var(--color-ink)";
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={open}
      onClick={onPress}
      className={
        "flex size-11 shrink-0 items-center justify-center rounded-full transition-transform duration-100 active:scale-[0.96] " +
        (filled ? "bg-ink" : "border-[1.5px] border-edge hover:bg-raised")
      }
    >
      <svg width="14" height="16" viewBox="0 0 14 16" aria-hidden="true">
        <rect x="1.5" y="7" width="11" height="8" rx="1.5" fill={fg} />
        <path
          d={open ? "M4 7V4.6a3 3 0 0 1 5.8-1.1" : "M4 7V4.6a3 3 0 0 1 6 0V7"}
          fill="none"
          stroke={fg}
          strokeWidth="1.8"
          strokeLinecap="round"
        />
      </svg>
    </button>
  );
}

/** 送出中のスリープ防止の印（見本 L2 の画面とチェック）。止められなかったときはアンバーにして文も出す。 */
export function AwakeMark({ awake, held, failed }: { awake: "off" | "held" | "failed"; held: string; failed: string }) {
  if (awake === "off") return null;
  const bad = awake === "failed";
  const color = bad ? "var(--color-amber)" : "var(--color-ink)";
  return (
    <span className="flex items-center gap-2" role="img" aria-label={bad ? failed : held} title={bad ? failed : held}>
      <svg width="34" height="20" viewBox="0 0 34 20" aria-hidden="true" className="shrink-0">
        <rect x="1.8" y="2.8" width="17.4" height="11.4" rx="2" fill="none" stroke={color} strokeWidth="1.6" />
        <path d="M7 17.8h7M10.5 14.2v3.6" stroke={color} strokeWidth="1.6" strokeLinecap="round" />
        {bad ? (
          <path d="M28 4.5v6.5M28 14.6v.4" stroke={color} strokeWidth="2" strokeLinecap="round" />
        ) : (
          <path d="m24 9.6 2.7 2.7 5.3-5.6" fill="none" stroke={color} strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
        )}
      </svg>
      {bad && <span className="whitespace-nowrap text-[13px] text-amber">{failed}</span>}
    </span>
  );
}

/** 送出の画面の上の帯に置く、記録を開く丸い押す物（44px、輪郭だけ）。 */
export function RecordButton({ label, onPress }: { label: string; onPress: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onPress}
      className="flex size-11 shrink-0 items-center justify-center rounded-full border-[1.5px] border-edge transition-transform duration-100 hover:bg-raised active:scale-[0.96]"
    >
      <svg width="18" height="14" viewBox="0 0 18 14" aria-hidden="true">
        <path d="M1 2h16M1 7h16M1 12h10" fill="none" stroke="var(--color-ink)" strokeWidth="1.8" strokeLinecap="round" />
      </svg>
    </button>
  );
}

/** ライセンスの文を開く、文字だけの押す物（#20）。 */
export function LicensesLink({ label, onPress }: { label: string; onPress: () => void }) {
  return (
    <button type="button" onClick={onPress} className="mt-[10px] h-11 text-[13px] text-mute underline decoration-faint underline-offset-4 hover:text-ink">
      {label}
    </button>
  );
}
