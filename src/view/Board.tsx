// 送出の画面（見本 L1・L2・L3・L8）と、現場ファイルがないときの画面（L9）。1200×760 の図として描き、窓の大きさに合わせて拡大・縮小する。
// 何を出すかは中核が決める（`Screen`）。ここでは位置と言葉だけを決める。
import type { ReactNode } from "react";
import { ENCODER_LABEL, type OutPicture, type ReturnPicture, type Row, type Screen } from "../backend";
import type { EditWords } from "../editText";
import { kbpsNumber, type Lang, type Words } from "../text";
import { CheckLine } from "./fields";
import { AwakeMark, HoldPillButton, LicensesLink, LockButton, lineStyle, MarkGlyph, PillButton, RecordButton, RoundButton, troubleColor } from "./parts";
import symbol from "../../assets/logo/symbol-white.svg";

export const STAGE_W = 1200;
export const STAGE_H = 760;

// 見本から測った位置
const FRAME_X = 28;
const FRAME_W = 427;
const OUT_Y = 110;
const RETURN_Y = 406;
const FRAME_H = 240;
// 送っている映像の右の音量の目盛り（見本 L2）。左右 6px の柱を 2px あけて並べ、上が 0 dB、下が -60 dB
const METER_X = 465;
const METER_W = 6;
const METER_GAP = 2;
const METER_FLOOR_DB = -60;
const TICK_X = 484;
const TICK_W = 4;
// 目盛りの線：-6 dB から 12 dB ごと（見本と同じ 48px ごと）
const TICK_DB = [-6, -18, -30, -42, -54];
const JOIN_Y = OUT_Y + FRAME_H / 2; // 送っている映像の真ん中から幹が出る
const STUB_X = 495;
const TRUNK_X = 528;
const MARK_X = 594;
const MARK_R = 13;
const TEXT_X = 624;
const TEXT_W = 192;
const SPARK_X = 836;
const SPARK_W = 120;
const NUMBER_RIGHT = 1073;
const BUTTON_X = 1150;
const FIRST_ROW_Y = 177;
const LAST_ROW_Y = 627;
const ROW_STEP = 150;
// 開始前の点検（見本 L3）。戻りの映像の下に、1行 32px で折り返して並べる。
// 全部確かめられたときは見本と同じく折り返す幅。だめな項目があるときは横いっぱいに広げ、1項目を 540px までにする。
// Livecanary の行（#22）は最後に足す。知らせの文は点検の行の下に続ける。
// 5項目でだめな項目があると 3 行になりうるので、そのときは 1 行を 24px に詰めて知らせの文まで画面に収める
const CHECKS_Y = RETURN_Y + FRAME_H + 13;
const CHECKS_CALM_W = 540;

/** 行の真ん中の高さ。4つまでは見本の間隔、それより多ければ同じ高さに詰める。 */
export function rowCenters(n: number): number[] {
  const step = n > 1 ? Math.min(ROW_STEP, (LAST_ROW_Y - FIRST_ROW_Y) / (n - 1)) : 0;
  return Array.from({ length: n }, (_, i) => FIRST_ROW_Y + i * step);
}

export type Handlers = {
  startAll(): void;
  /** 二重化（#18）：待機する・待機をやめる・長押しでメインへ戻す。 */
  standby(): void;
  stopStandby(): void;
  handBack(): void;
  /** 送出中に鍵を押した（本番ロック。何も変えず、そう知らせる）。 */
  locked(): void;
  start(id: string): void;
  stop(id: string): void;
  /** 現場を編集する（送っていないときだけ出す）。 */
  edit(): void;
  /** 現場ファイルを開く（L9）。 */
  open(): void;
  /** 新しい現場を作る（L9）。 */
  make(): void;
  /** 戻りの映像の警報を「確認しました」（#16）。 */
  acknowledge(): void;
  /** 本番の記録を開く（L7、#13）。 */
  record(): void;
  /** ライセンスの文を開く（L9、#20）。 */
  licenses(): void;
};

/** 現場ファイルを開いた結果の文（L9 の押す物の下）。開けたら出さない。 */
export type Opening = { message: string; lines: string[] } | null;

export function Board({
  s,
  lang,
  words,
  ew,
  notice,
  opening,
  on,
  recordLabel,
  picture,
  returnPicture,
}: {
  s: Screen;
  lang: Lang;
  words: Words;
  ew: EditWords;
  notice: string | null;
  opening: Opening;
  on: Handlers;
  /** 記録を開く押す物の名前（L7、#13）。 */
  recordLabel: string;
  /** 送っている映像の監視（#14）。 */
  picture: OutPicture;
  /** 戻りの映像の監視（#15）。 */
  returnPicture: ReturnPicture;
}) {
  const ys = rowCenters(s.rows.length);
  const alarm = returnPicture.alarm;
  const onAir = s.top.kind === "on_air";
  // 予備の方式に切り替えたあとは、いま使っている方式の名前で出す（#44）
  const compress = s.compressing.kind === "switched" ? { kind: "chosen" as const, label: ENCODER_LABEL[s.compressing.to] } : s.compress;
  const inputLine = words.input(s.input, compress, onAir);
  const compressingLine = words.compressing(s.compressing);
  const editable = s.top.kind === "ready" || s.top.kind === "not_ready";
  const calm = s.checks.every((c) => c.mark === "ok");
  const tight = !calm && s.checks.length > 4;
  return (
    <div className="relative select-none" style={{ width: STAGE_W, height: STAGE_H }} lang={lang}>
      <TopBar
        venue={s.venue}
        small={words.topSmall(s.top)}
        big={words.topBig(s.top)}
        alarm={alarm === null ? null : words.alarm(alarm)}
        pair={s.pair === null ? null : words.pair(s.pair)}
      >
        <AwakeMark awake={s.awake} held={words.awakeHeld} failed={words.awakeFailed} />
        {alarm !== null ? (
          // 警報のあいだは「確認しました」だけを出す（見本 L5）。押すまで帯は消えない
          <PillButton label={words.alarmSeen} primary onPress={on.acknowledge} />
        ) : (
          <>
            <RecordButton label={recordLabel} onPress={on.record} />
            {editable && <LockButton open={false} label={ew.editVenue} onPress={on.edit} />}
            {s.action === "start_all" && <PillButton label={words.startAll} primary onPress={on.startAll} />}
            {s.action === "locked" && <LockButton open={false} filled label={words.lockedNote} onPress={on.locked} />}
            {s.action === "standby" && <PillButton label={words.standby} primary onPress={on.standby} />}
            {s.action === "stop_standby" && <PillButton label={words.stopStandby} primary={false} onPress={on.stopStandby} />}
            {s.action === "hand_back" && <HoldPillButton label={words.handBack} onPress={on.handBack} />}
          </>
        )}
      </TopBar>

      <Caption
        y={OUT_Y - 17}
        left={words.out}
        right={
          s.out.speed_hundredths !== null && s.out.dropped_frames !== null
            ? words.outMeasured(s.out.speed_hundredths, s.out.dropped_frames)
            : words.outNote
        }
      />
      <OutFrame s={s} picture={picture} words={words} noInput={ew.noInputYet} />
      <Caption y={RETURN_Y - 17} left={words.return} right={words.returnNote(s.return_video)} />
      <ReturnFrame s={s} picture={returnPicture} words={words} />
      {s.checks.length > 0 ? (
        // 点検の行が折り返して増えても、知らせの文はその下に続ける
        <div className="absolute" style={{ left: FRAME_X, top: CHECKS_Y, width: STAGE_W - FRAME_X * 2 }}>
        <ul
          aria-label={words.checksLabel}
          className="m-0 flex list-none flex-wrap gap-x-[22px] p-0"
          style={{ width: calm ? CHECKS_CALM_W : STAGE_W - FRAME_X * 2 }}
        >
          {s.checks.map((c, i) => (
            <li key={i} style={{ maxWidth: CHECKS_CALM_W }}>
              <CheckLine mark={c.mark} text={words.check(c)} tight={tight} />
            </li>
          ))}
        </ul>
          {notice !== null && (
            <p role="alert" className="m-0 mt-[6px] text-[13px] leading-[18px] text-amber" style={{ width: 540 }}>
              {notice}
            </p>
          )}
        </div>
      ) : (
        <p
          className="absolute m-0 truncate text-[13px] leading-[18px]"
          style={{
            left: FRAME_X,
            top: RETURN_Y + FRAME_H + 18,
            width: 540,
            color: s.compress.kind === "none_works" ? "var(--color-amber)" : "var(--color-mute)",
          }}
          title={inputLine}
        >
          {inputLine}
        </p>
      )}
      {compressingLine !== null && s.checks.length === 0 && (
        <p
          role="status"
          className="absolute m-0 text-[13px] leading-[18px] text-amber"
          style={{ left: FRAME_X, top: RETURN_Y + FRAME_H + 42, width: 540 }}
        >
          {compressingLine}
        </p>
      )}
      {notice !== null && s.checks.length === 0 && (
        <p
          role="alert"
          className="absolute m-0 text-[13px] leading-[18px] text-amber"
          style={{ left: FRAME_X, top: RETURN_Y + FRAME_H + (compressingLine === null ? 42 : 84), width: 540 }}
        >
          {notice}
        </p>
      )}

      {s.top.kind === "no_venue" && <OpenPanel ew={ew} opening={opening} on={on} />}

      <Tree s={s} ys={ys} />
      {s.rows.map((r, i) => (
        <RowView key={r.id} r={r} y={ys[i]} lang={lang} words={words} on={on} />
      ))}
    </div>
  );
}

/** いちばん上の帯。印・名前・現場の名前と、右に状態の1文と押す物。 */
export function TopBar({
  venue,
  small,
  big,
  alarm = null,
  pair = null,
  children,
}: {
  venue: string | null;
  small: string;
  big: string;
  /** 警報の1文（#16、見本 L5）。現場の名前の右に赤で出す。 */
  alarm?: string | null;
  /** 二重化の様子の1文（#18、見本 L4）。警報がないときに、現場の名前の右に出す。人が動く必要があるときだけ琥珀色。 */
  pair?: { text: string; attention: boolean } | null;
  children?: ReactNode;
}) {
  return (
    <div className="absolute flex items-center" style={{ left: FRAME_X, right: 28, top: 16, height: 44 }}>
      <img src={symbol} alt="" width={26} height={26} className="block" />
      <span data-app-name className="ml-3 text-[15px] font-semibold">
        Livecarrier
      </span>
      {venue !== null && (
        <span className={`ml-3 truncate text-[15px] text-mute ${alarm === null && pair === null ? "max-w-[420px]" : "max-w-[180px] shrink-0"}`} title={venue}>
          {venue}
        </span>
      )}
      {alarm !== null && (
        <span role="alert" className="ml-4 line-clamp-2 min-w-0 flex-1 text-[15px] leading-[19px] text-red" title={alarm}>
          {alarm}
        </span>
      )}
      {alarm === null && pair !== null && (
        <span
          role="status"
          className={`ml-4 line-clamp-2 min-w-0 flex-1 text-[15px] leading-[19px] ${pair.attention ? "text-amber" : "text-mute"}`}
          title={pair.text}
        >
          {pair.text}
        </span>
      )}
      <div className="ml-auto flex shrink-0 items-center gap-3 pl-4">
        {small !== "" && <span className="mt-2 whitespace-nowrap text-[14px] text-mute">{small}</span>}
        <span className="whitespace-nowrap font-condensed text-[34px] font-semibold leading-[44px] tabular-nums tracking-[-0.2px]">
          {big}
        </span>
        {children}
      </div>
    </div>
  );
}

/** 現場ファイルがないとき（見本 L9）。右側に、開くか新しく作るかを出す。 */
function OpenPanel({ ew, opening, on }: { ew: EditWords; opening: Opening; on: Handlers }) {
  const shownLines = opening?.lines.slice(0, 6) ?? [];
  const more = (opening?.lines.length ?? 0) - shownLines.length;
  return (
    <div className="absolute" style={{ left: TEXT_X, top: 268, width: 520 }}>
      <h1 className="m-0 text-[24px] font-semibold leading-[32px]">{ew.openTitle}</h1>
      <p className="m-0 mt-[10px] text-[15px] leading-[23px] text-mute">{ew.openAbout}</p>
      <div className="mt-[28px] flex gap-3">
        <PillButton label={ew.openButton} primary onPress={on.open} />
        <PillButton label={ew.newButton} primary={false} onPress={on.make} />
      </div>
      {opening !== null && (
        <div role="alert" className="mt-5 text-[13px] leading-[19px] text-amber">
          <p className="m-0">{opening.message}</p>
          {shownLines.map((l, i) => (
            <p key={i} className="m-0 truncate" title={l}>
              {l}
            </p>
          ))}
          {more > 0 && <p className="m-0">+{more}</p>}
        </div>
      )}
      <p className="m-0 mt-[33px] text-[13px] leading-[20px] text-mute" style={{ width: 380 }}>
        {ew.keysNote}
      </p>
      <LicensesLink label={ew.licenses} onPress={on.licenses} />
    </div>
  );
}

function Caption({ y, left, right }: { y: number; left: string; right: string }) {
  return (
    <div className="absolute flex text-[13px] leading-[18px]" style={{ left: FRAME_X, top: y - 9, width: FRAME_W }}>
      <span className="shrink-0 whitespace-nowrap font-semibold">{left}</span>
      <span className="ml-auto truncate pl-4 text-mute">{right}</span>
    </div>
  );
}

/** 送っている映像（#14）。画像があれば画像と音量、なければ状態の1文。送っていないときは目盛りも出さない。 */
function OutFrame({ s, picture, words, noInput }: { s: Screen; picture: OutPicture; words: Words; noInput: string }) {
  const sending = s.top.kind === "on_air" || s.top.kind === "stopping";
  if (s.input === null) return <Frame y={OUT_Y} text={noInput} />;
  if (!sending || picture.state === "off") return <Frame y={OUT_Y} text={words.outFrame} />;
  const live = picture.state === "live" && picture.url !== null;
  return (
    <>
      {live ? (
        <div
          className="absolute overflow-hidden rounded-[2px] border border-edge bg-well"
          style={{ left: FRAME_X, top: OUT_Y, width: FRAME_W, height: FRAME_H }}
        >
          {/* 縦長（#40）も枠に収め、余りは暗いままにする */}
          <img src={picture.url ?? undefined} alt={words.outNote} className="block h-full w-full object-contain" />
        </div>
      ) : (
        <Frame
          y={OUT_Y}
          text={picture.state === "starting" ? words.outStarting : words.outStopped}
          alert={picture.state === "stopped"}
        />
      )}
      <Meters left={live ? picture.left_db : null} right={live ? picture.right_db : null} label={words.levels(live ? picture.left_db : null, live ? picture.right_db : null)} />
    </>
  );
}

/** 戻りの映像（#15、見本 L5）。判定があれば枠を赤くし、左下に赤い札で出す。画像がなければ状態の1文。 */
function ReturnFrame({ s, picture, words }: { s: Screen; picture: ReturnPicture; words: Words }) {
  const sending = s.top.kind === "on_air" || s.top.kind === "stopping";
  const set = s.return_video !== null && s.return_video.kind === "from";
  if (!sending || !set || picture.state === "off") return <Frame y={RETURN_Y} text={words.returnFrame(s.return_video, s.top.kind === "on_air")} />;
  if (picture.state === "starting" || picture.state === "stopped")
    return <Frame y={RETURN_Y} text={picture.state === "starting" ? words.returnStarting : words.outStopped} alert={picture.state === "stopped"} />;
  const found = picture.findings.length > 0;
  return (
    <div
      className={`absolute overflow-hidden rounded-[2px] border bg-well ${found ? "border-red" : "border-edge"}`}
      style={{ left: FRAME_X, top: RETURN_Y, width: FRAME_W, height: FRAME_H, borderWidth: found ? 2 : 1 }}
    >
      {picture.url !== null ? (
        <img src={picture.url} alt={words.returnNote(s.return_video)} className="block h-full w-full object-contain" />
      ) : (
        !found && <div className="flex h-full items-center justify-center px-6 text-center text-[14px] text-mute">{words.returnWaiting}</div>
      )}
      {found && (
        // 秒数が 0.5 秒ごとに変わるので、読み上げの知らせにはしない（知らせは上の帯の文、#16）
        <p
          className="absolute bottom-[10px] left-[10px] m-0 rounded-full bg-red px-[10px] py-[4px] text-[13px] font-semibold leading-[18px] text-on-red"
          style={{ maxWidth: FRAME_W - 24 }}
        >
          {words.findings(picture.findings)}
        </p>
      )}
    </div>
  );
}

/** 左右の音量の柱と目盛り（見本 L2）。値がない側は柱を描かない（無音と分からないを分けるため、無音は -60 dB の高さ 0 で描く）。 */
function Meters({ left, right, label }: { left: number | null; right: number | null; label: string }) {
  const height = (db: number) => (Math.min(0, Math.max(METER_FLOOR_DB, db)) / -METER_FLOOR_DB + 1) * FRAME_H;
  return (
    <svg
      className="pointer-events-none absolute left-0 top-0"
      width={STAGE_W}
      height={STAGE_H}
      role="img"
      aria-label={label}
    >
      {[left, right].map((db, i) => {
        const x = METER_X + i * (METER_W + METER_GAP);
        return (
          <g key={i}>
            <rect x={x + 0.5} y={OUT_Y + 0.5} width={METER_W - 1} height={FRAME_H - 1} fill="var(--color-well)" stroke="var(--color-edge)" />
            {db !== null && <rect x={x} y={OUT_Y + FRAME_H - height(db)} width={METER_W} height={height(db)} fill="var(--color-ink)" />}
          </g>
        );
      })}
      {TICK_DB.map((db) => (
        <path key={db} d={`M${TICK_X} ${OUT_Y + (db / METER_FLOOR_DB) * FRAME_H}h${TICK_W}`} stroke="var(--color-faint)" strokeWidth={1} />
      ))}
    </svg>
  );
}

function Frame({ y, text, alert = false }: { y: number; text: string; alert?: boolean }) {
  return (
    <div
      className={`absolute flex items-center justify-center rounded-[2px] border border-edge bg-well px-6 text-center text-[14px] ${alert ? "text-amber" : "text-mute"}`}
      style={{ left: FRAME_X, top: y, width: FRAME_W, height: FRAME_H }}
      role={alert ? "status" : undefined}
    >
      {text}
    </div>
  );
}

/** 幹と枝の線、印。 */
function Tree({ s, ys }: { s: Screen; ys: number[] }) {
  const segments = s.rows.map((r, i) => ({ from: i === 0 ? JOIN_Y : ys[i - 1], to: ys[i], line: r.reach }));
  // 動いていない線を先に描き、流れている線を上に重ねる
  const order = (l: string) => (l === "idle" ? 0 : 1);
  return (
    <svg className="absolute left-0 top-0" width={STAGE_W} height={STAGE_H} aria-hidden="true" style={{ pointerEvents: "none" }}>
      {s.rows.length > 0 && (
        <path d={`M${STUB_X} ${JOIN_Y}H${TRUNK_X}`} fill="none" {...lineStyle(s.trunk)} />
      )}
      {[...segments]
        .sort((a, b) => order(a.line) - order(b.line))
        .map((g, i) => (
          <path key={`v${i}`} d={`M${TRUNK_X} ${g.from}V${g.to}`} fill="none" {...lineStyle(g.line)} />
        ))}
      {s.rows.map((r, i) => (
        <g key={r.id}>
          <path d={`M${TRUNK_X} ${ys[i]}H${MARK_X - MARK_R}`} fill="none" {...lineStyle(r.line)} />
          <MarkGlyph mark={r.mark} cx={MARK_X} cy={ys[i]} />
        </g>
      ))}
    </svg>
  );
}

function RowView({ r, y, lang, words, on }: { r: Row; y: number; lang: Lang; words: Words; on: Handlers }) {
  const trouble = troubleColor(r.line) ?? (r.mark === "look" ? "var(--color-amber)" : undefined);
  const detail = words.detail(r.detail, r.slot, r.protocol);
  return (
    <>
      <div className="absolute" style={{ left: TEXT_X, top: y - 28, width: 250 }}>
        <div
          className="truncate text-[20px] font-semibold leading-[26px]"
          style={{ width: TEXT_W + 20, color: r.line === "idle" ? "var(--color-mute)" : "var(--color-ink)" }}
          title={r.label}
        >
          {r.label}
        </div>
        <div className="truncate text-[14px] leading-[20px]" style={{ color: trouble ?? "var(--color-mute)" }} title={detail}>
          {detail}
        </div>
      </div>
      <TrailLine r={r} y={y + 29} />
      {r.history.length > 1 && <Spark r={r} y={y} />}
      {r.kbps !== null && (
        <div className="absolute flex items-baseline justify-end" style={{ right: STAGE_W - (NUMBER_RIGHT + 36), top: y - 20, width: 150 }}>
          <span className="font-condensed text-[30px] font-semibold leading-[40px] tabular-nums">{kbpsNumber(lang, r.kbps)}</span>
          <span className="ml-[7px] w-[29px] text-[13px] text-mute">kbps</span>
        </div>
      )}
      {r.button !== null && (
        <div className="absolute" style={{ left: BUTTON_X - 22, top: y - 22 }}>
          <RoundButton
            kind={r.button}
            label={r.button === "start" ? words.start(r.label) : words.stop(r.label)}
            onPress={() => (r.button === "start" ? on.start(r.id) : on.stop(r.id))}
          />
        </div>
      )}
    </>
  );
}

/** 名前の下の線：直近 60 秒のうち、送れた時間（灰色）と送れなかった時間。いまの異常だけに色を付ける。 */
function TrailLine({ r, y }: { r: Row; y: number }) {
  const total = r.trail.reduce((n, t) => n + t.seconds, 0) || 1;
  let x = TEXT_X;
  const color = { quiet: "var(--color-edge)", sent: "var(--color-trail)", retrying: "var(--color-amber)", stopped: "var(--color-red)" };
  return (
    <svg className="absolute left-0 top-0" width={STAGE_W} height={STAGE_H} aria-hidden="true" style={{ pointerEvents: "none" }}>
      {r.trail.map((t, i) => {
        const w = (t.seconds / total) * TEXT_W;
        const x0 = x;
        x += w;
        return <rect key={i} x={x0} y={y - 1} width={w} height={2} fill={color[t.kind]} />;
      })}
    </svg>
  );
}

/** 1 秒ごとの速度の細い線。いちばん速かった値を上の端にする。 */
function Spark({ r, y }: { r: Row; y: number }) {
  const top = y - 13;
  const height = 28;
  const max = Math.max(...r.history, 1);
  const n = r.history.length;
  const points = r.history.map((v, i) => `${SPARK_X + (i / (n - 1)) * SPARK_W},${top + height - (v / max) * height}`);
  return (
    <svg className="absolute left-0 top-0" width={STAGE_W} height={STAGE_H} aria-hidden="true" style={{ pointerEvents: "none" }}>
      <polyline
        points={points.join(" ")}
        fill="none"
        stroke={troubleColor(r.line) ?? "var(--color-ink)"}
        strokeWidth={2}
        strokeLinejoin="round"
        strokeLinecap="round"
      />
    </svg>
  );
}
