// 線・印・押す物（DESIGN.md 5〜7章）。色と太さはテーマの値（src/index.css）だけを使う。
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

/** 丸い押す物（44px）。始めるは INK の地、止めるは輪郭だけ。 */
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
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onPress}
      className={
        "flex size-11 items-center justify-center rounded-full transition-transform duration-100 active:scale-[0.96] " +
        (start ? "bg-ink" : "border-[1.5px] border-edge hover:bg-raised")
      }
    >
      {start ? (
        <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
          <path d="M3 1.5v9l7.5-4.5z" fill="var(--color-panel)" />
        </svg>
      ) : (
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <rect x="1" y="1" width="8" height="8" rx="1" fill="var(--color-ink)" />
        </svg>
      )}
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
export function LockButton({ open, label, onPress }: { open: boolean; label: string; onPress: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={open}
      onClick={onPress}
      className="flex size-11 shrink-0 items-center justify-center rounded-full border-[1.5px] border-edge transition-transform duration-100 hover:bg-raised active:scale-[0.96]"
    >
      <svg width="14" height="16" viewBox="0 0 14 16" aria-hidden="true">
        <rect x="1.5" y="7" width="11" height="8" rx="1.5" fill="var(--color-ink)" />
        <path
          d={open ? "M4 7V4.6a3 3 0 0 1 5.8-1.1" : "M4 7V4.6a3 3 0 0 1 6 0V7"}
          fill="none"
          stroke="var(--color-ink)"
          strokeWidth="1.8"
          strokeLinecap="round"
        />
      </svg>
    </button>
  );
}
