// 設定の欄（見本 L6・L10）。色と寸法はテーマの値（src/index.css）だけを使う。
// 使えない点は、欄の下に1行で出し、欄の縁をアンバーにする（色だけに頼らず文も出す）。
import { useId, useState, type ReactNode } from "react";

/** 欄1つ分の高さ（見出し・欄・使えない点の1行）。見本の行の間隔（89px）。 */
export const FIELD_PITCH = 89;
const BOX = "h-11 w-full rounded-[3px] bg-well text-[15px] text-ink";

function Field({
  label,
  problem,
  children,
  htmlFor,
}: {
  label: string;
  problem: string | null;
  children: ReactNode;
  htmlFor?: string;
}) {
  return (
    <div className="relative min-w-0" style={{ height: FIELD_PITCH }}>
      <label htmlFor={htmlFor} className="block truncate text-[13px] leading-[17px] text-mute">
        {label}
      </label>
      {children}
      {problem !== null && (
        <p className="absolute left-0 right-0 m-0 truncate text-[12px] leading-[16px] text-amber" style={{ top: 64 }} title={problem}>
          {problem}
        </p>
      )}
    </div>
  );
}

function edge(problem: string | null): string {
  return problem !== null ? " outline outline-[1.5px] -outline-offset-[1.5px] outline-amber" : "";
}

export function TextField({
  label,
  value,
  problem,
  placeholder,
  onChange,
  onCommit,
}: {
  label: string;
  value: string;
  problem: string | null;
  placeholder?: string;
  onChange(v: string): void;
  /** 打ち終えたとき（Enter か、欄を離れたとき）。 */
  onCommit?(): void;
}) {
  const id = useId();
  return (
    <Field label={label} problem={problem} htmlFor={id}>
      <input
        id={id}
        className={`${BOX} block truncate px-3 placeholder:text-faint` + edge(problem)}
        value={value}
        placeholder={placeholder}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={problem !== null}
        onChange={(e) => onChange(e.target.value)}
        onBlur={() => onCommit?.()}
        onKeyDown={(e) => {
          if (e.key === "Enter") onCommit?.();
        }}
      />
    </Field>
  );
}

/** 数の欄。打っているあいだは打った文字のまま、離れたら桁の区切りを付けて見せる。 */
export function NumberField({
  label,
  value,
  unit,
  problem,
  lang,
  decimal = false,
  grouping = true,
  onChange,
}: {
  label: string;
  value: number | string;
  unit?: string;
  problem: string | null;
  lang: string;
  /** 負の数と小数も数として持つ（音量の目標の -23.5 など）。 */
  decimal?: boolean;
  /** 3桁ごとに区切って見せる。ポートの番号のように、量でない数では区切らない。 */
  grouping?: boolean;
  onChange(v: number | string): void;
}) {
  const id = useId();
  const [focused, setFocused] = useState(false);
  const shown = typeof value === "number" && !focused ? value.toLocaleString(lang === "ja" ? "ja-JP" : "en-US", { useGrouping: grouping }) : String(value);
  return (
    <Field label={label} problem={problem} htmlFor={id}>
      <div className={`${BOX} flex items-center px-3` + edge(problem)}>
        <input
          id={id}
          className="h-full min-w-0 flex-1 bg-transparent tabular-nums outline-none"
          inputMode={decimal ? "decimal" : "numeric"}
          value={shown}
          spellCheck={false}
          autoComplete="off"
          aria-invalid={problem !== null}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          onChange={(e) => {
            const t = e.target.value;
            // 数字だけなら数として持つ。ほかは打ったまま中核に渡し、使えるかは中核が決める
            onChange((decimal ? /^-?\d{1,6}(\.\d{1,3})?$/ : /^\d{1,15}$/).test(t) ? Number(t) : t);
          }}
        />
        {unit !== undefined && <span className="ml-2 shrink-0 text-[13px] text-mute">{unit}</span>}
      </div>
    </Field>
  );
}

export type Option = { value: string; label: string };

export function SelectField({
  label,
  value,
  options,
  problem,
  disabled,
  onChange,
}: {
  label: string;
  value: string;
  options: Option[];
  problem: string | null;
  disabled?: boolean;
  onChange(v: string): void;
}) {
  const id = useId();
  return (
    <Field label={label} problem={problem} htmlFor={id}>
      <div className="relative">
        <select
          id={id}
          className={`${BOX} block appearance-none truncate pl-3 pr-10 disabled:text-mute` + edge(problem)}
          value={value}
          disabled={disabled}
          aria-invalid={problem !== null}
          onChange={(e) => onChange(e.target.value)}
        >
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
        <svg className="pointer-events-none absolute right-4 top-[17px]" width="12" height="8" viewBox="0 0 12 8" aria-hidden="true">
          <path d="M1.5 1.5 6 6l4.5-4.5" fill="none" stroke="var(--color-mute)" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </div>
    </Field>
  );
}

/** 2つか3つから1つを選ぶ（丸い地の上で、選んだものだけ INK の地）。 */
export function Segmented({
  label,
  value,
  options,
  problem,
  onChange,
}: {
  label: string;
  value: string;
  options: Option[];
  problem: string | null;
  onChange(v: string): void;
}) {
  return (
    <Field label={label} problem={problem}>
      <div role="radiogroup" aria-label={label} className={"flex h-11 rounded-full border border-edge bg-well p-[3px]" + edge(problem)}>
        {options.map((o) => {
          const on = o.value === value;
          return (
            <button
              key={o.value}
              type="button"
              role="radio"
              aria-checked={on}
              onClick={() => onChange(o.value)}
              className={
                "min-w-0 flex-1 truncate rounded-full px-2 text-[14px] " +
                (on ? "bg-ink font-semibold text-panel" : "text-mute hover:text-ink")
              }
            >
              {o.label}
            </button>
          );
        })}
      </div>
    </Field>
  );
}

/** 配信キーの欄。保存したキーは見せない。「押すと表示」は、まだ保存していない打った文字にだけ効く。 */
export function KeyField({
  label,
  placeholder,
  holdToShow,
  problem,
  onSave,
}: {
  label: string;
  placeholder: string;
  holdToShow: string;
  problem: string | null;
  onSave(key: string): void;
}) {
  const id = useId();
  const [text, setText] = useState("");
  const [shown, setShown] = useState(false);
  const save = () => {
    if (text === "") return;
    onSave(text);
    setText("");
    setShown(false);
  };
  return (
    <Field label={label} problem={problem} htmlFor={id}>
      <div className={`${BOX} flex items-center px-3` + edge(problem)}>
        <input
          id={id}
          type={shown ? "text" : "password"}
          className="h-full min-w-0 flex-1 bg-transparent outline-none placeholder:text-mute"
          value={text}
          placeholder={placeholder}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setText(e.target.value)}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
          }}
        />
        {text !== "" && (
          <button
            type="button"
            className="ml-2 shrink-0 text-[13px] text-mute select-none"
            onPointerDown={(e) => {
              e.preventDefault(); // 欄から離れて保存されないようにする
              setShown(true);
            }}
            onPointerUp={() => setShown(false)}
            onPointerLeave={() => setShown(false)}
          >
            {holdToShow}
          </button>
        )}
      </div>
    </Field>
  );
}

/** 入力の欄の下の確認1行。印の形と文で示し、確かめられたものには色を付けない。 */
export function CheckLine({ mark, text, tight = false }: { mark: "ok" | "look" | "unknown" | "alert"; text: string; tight?: boolean }) {
  const color = mark === "look" ? "var(--color-amber)" : mark === "alert" ? "var(--color-red)" : undefined;
  return (
    <div className={"flex items-center gap-3 text-[15px] " + (tight ? "h-6" : "h-8")} style={{ color }}>
      <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true" className="shrink-0">
        {mark === "ok" && (
          <>
            <circle cx="10" cy="10" r="8.5" fill="none" stroke="var(--color-ink)" strokeWidth="1.6" />
            <path d="M6 10.3 8.7 13 14 7.5" fill="none" stroke="var(--color-ink)" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
          </>
        )}
        {mark === "look" && (
          <>
            <circle cx="10" cy="10" r="9" fill="var(--color-amber)" />
            <path d="M10 5.5v5.5" stroke="var(--color-on-amber)" strokeWidth="2" strokeLinecap="round" />
            <circle cx="10" cy="14.2" r="1.2" fill="var(--color-on-amber)" />
          </>
        )}
        {mark === "alert" && (
          <>
            <circle cx="10" cy="10" r="9" fill="var(--color-red)" />
            <path d="M6.6 6.6 13.4 13.4M13.4 6.6 6.6 13.4" stroke="var(--color-on-red)" strokeWidth="2" strokeLinecap="round" />
          </>
        )}
        {mark === "unknown" && (
          <circle cx="10" cy="10" r="8.5" fill="none" stroke="var(--color-faint)" strokeWidth="1.6" strokeDasharray="3 3" />
        )}
      </svg>
      <span className={"truncate " + (mark === "unknown" ? "text-mute" : "")} title={text}>
        {text}
      </span>
    </div>
  );
}
