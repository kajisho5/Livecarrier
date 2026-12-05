// 現場の編集（見本 L10・L6。監視の設定は #16 で足した欄）。ロックを外すと入る。1200×760 の図として描く。
// 直した中身は、少し待ってからアプリに渡す。使えるかは中核が決め、使えない点は欄の下に出す（画面では判断しない）。
// 名前は打ち終えたときに渡す（名前を変えると配信キーを新しい名前の下へ移すため、打っている途中の名前では移さない）。
import { useCallback, useEffect, useRef, useState } from "react";
import { PASSPHRASE_REF } from "../backend";
import type { EditApi, EditError, InputEdit, KeyAnswer, Problem, Rotate, Screen, VenueFile, VenueMonitor, VenueOutput, VenuePair } from "../backend";
import type { EditWords } from "../editText";
import type { Lang, Words } from "../text";
import { STAGE_H, STAGE_W, TopBar } from "./Board";
import { CheckLine, KeyField, NumberField, SelectField, Segmented, TextField, type Option } from "./fields";
import { LicensesLink, LockButton, PillButton } from "./parts";

/** 入力の向きの選び方（#40）。 */
const ROTATES: readonly Rotate[] = ["none", "clockwise", "counterclockwise"];

/** 左の一覧の項目。監視の設定（#16）と二重化（#18）は配信先のあと、一覧の最後に置く。 */
export type Pane = { kind: "input" } | { kind: "output"; id: string } | { kind: "monitor" } | { kind: "pair" };

/** 二重化を使い始めたときに入れておく値。相手のアドレスは空にして、人に書いてもらう。
 * 秒数は設計書 7.6 の 5 秒・10 秒。戻りで確かめられないときは、2台が同じキーへ送らないよう「人が始める」にしておく。 */
const PAIR_START: VenuePair = { peer: "", port: 47100, lost_sec: 5, failing_sec: 10, without_return: "stay" };

// 見本から測った位置
const LIST_X = 28;
const LIST_TOP = 120;
const LIST_BOTTOM = 610;
const ITEM_STEP = 64;
const DOT_DX = 13; // 一覧の左から印の中心まで
const DOT_DY = 21; // 項目の上から印の中心まで
const BRANCH_X = 250;
const PANE_X = 400;
const PANE_W = 772;
const NOTE_TOP = 640;
/** 一覧の下の「配信先を足す」の高さと、その上の空き。 */
const ADD_H = 46;
/** 直した中身をアプリに渡すまで待つ時間。 */
const APPLY_AFTER_MS = 400;

/** 打ったものに使えない点がないか。 */
export type Done = (leftProblems: boolean) => void;

export function Editor({
  s,
  initial,
  lang,
  words,
  ew,
  api,
  onDone,
  first = { kind: "input" },
  shownProblems = [],
  onLicenses,
}: {
  s: Screen;
  initial: VenueFile;
  lang: Lang;
  words: Words;
  ew: EditWords;
  api: EditApi;
  onDone: Done;
  /** はじめに開く欄。 */
  first?: Pane;
  /** はじめから出す使えない点（撮影用の見本で、使えない点の出方を撮るため）。 */
  shownProblems?: Problem[];
  /** ライセンスの文を開く（#20）。 */
  onLicenses?: () => void;
}) {
  const [draft, setDraft] = useState<VenueFile>(initial);
  const [applied, setApplied] = useState<VenueFile>(initial);
  const [name, setName] = useState(initial.name);
  const [problems, setProblems] = useState<Problem[]>(shownProblems);
  const [notice, setNotice] = useState<string | null>(null);
  const [pane, setPane] = useState<Pane>(first);
  const [inputEdit, setInputEdit] = useState<InputEdit | null>(null);
  const [listScroll, setListScroll] = useState(0);
  const latest = useRef(initial);
  const dirty = useRef(false);
  const seq = useRef(0);
  const timer = useRef<number | undefined>(undefined);
  // キャプチャ機器からテスト信号に切り替えても、戻したときに同じ機器を選べるように覚える
  const lastDevice = useRef(initial.input.kind === "device" ? initial.input : null);

  const refreshInput = useCallback(() => {
    api.inputEdit().then(setInputEdit, () => setInputEdit(null));
  }, [api]);

  useEffect(() => {
    refreshInput();
    api.listDevices().then(refreshInput, refreshInput);
    // 圧縮の部品を試し終えたら変わるので、ときどき聞き直す（FFmpeg は動かさない）
    const t = window.setInterval(refreshInput, 1500);
    return () => window.clearInterval(t);
  }, [api, refreshInput]);

  const apply = useCallback(
    async (next: VenueFile): Promise<boolean> => {
      const n = ++seq.current;
      try {
        await api.setVenue(JSON.stringify({ format: 1, ...next }));
        if (n === seq.current) {
          dirty.current = false;
          setProblems([]);
          setNotice(null);
          setApplied(next);
          refreshInput();
        }
        return true;
      } catch (e) {
        if (n === seq.current) {
          const err = e as EditError;
          setProblems(err.kind === "problems" ? err.problems : []);
          setNotice(ew.edit(err));
        }
        return false;
      }
    },
    [api, ew, refreshInput],
  );

  const change = (next: VenueFile, now = false) => {
    setDraft(next);
    latest.current = next;
    dirty.current = true;
    window.clearTimeout(timer.current);
    if (now) void apply(next);
    else timer.current = window.setTimeout(() => void apply(next), APPLY_AFTER_MS);
  };

  const finish = async () => {
    window.clearTimeout(timer.current);
    let next = latest.current;
    if (name !== next.name) next = { ...next, name };
    const ok = dirty.current || next !== latest.current ? await apply(next) : true;
    onDone(!ok);
  };

  const problemAt = (...paths: string[]): string | null => {
    const p = problems.find((x) => paths.includes(x.path));
    return p === undefined ? null : ew.problem(p);
  };
  const outputIndex = (id: string) => draft.outputs.findIndex((o) => o.id === id);
  const hasProblem = (prefix: string[]) => problems.some((p) => prefix.some((x) => p.path === x || p.path.startsWith(x + ".")));

  const items: { pane: Pane; title: string; sub: string; trouble: boolean }[] = [
    {
      pane: { kind: "input" },
      title: ew.input,
      sub: draft.input.kind === "device" ? draft.input.video || ew.captureDevice : ew.testSignal,
      trouble: hasProblem(["name", "input", "video", "audio"]),
    },
    ...draft.outputs.map((o, i) => ({
      pane: { kind: "output", id: o.id } as Pane,
      title: o.label === "" ? ew.newDestination : o.label,
      sub: ew.slot[o.slot],
      trouble: hasProblem([`outputs[${i}]`]),
    })),
    {
      pane: { kind: "monitor" },
      title: ew.monitor,
      sub: watchedLabel(),
      trouble: hasProblem(["monitor"]),
    },
    {
      pane: { kind: "pair" },
      title: ew.pair,
      sub: draft.pair == null ? ew.pairOff : roleLabel(draft.role),
      trouble: hasProblem(["pair", "role"]),
    },
  ];
  const paneKey = (p: Pane) => (p.kind === "output" ? `output:${p.id}` : p.kind);
  const shownOutput = pane.kind === "output" ? draft.outputs[outputIndex(pane.id)] : undefined;
  // 開いていた配信先を消したときは入力に戻る
  const shownPane: Pane = pane.kind === "output" && shownOutput === undefined ? { kind: "input" } : pane;
  const current = Math.max(0, items.findIndex((it) => paneKey(it.pane) === paneKey(shownPane)));

  // どの欄にも出さない使えない点（役割、監視の設定、配信先の id など）
  const fieldPaths = new Set([
    "name",
    "input",
    "input.kind",
    "input.video",
    "input.audio",
    "video.width",
    "video.height",
    "video.fps",
    "video.bitrate_kbps",
    "video.keyframe_sec",
    "video.rotate",
    "audio.bitrate_kbps",
    "audio.sample_rate",
    "audio.channels",
    ...draft.outputs.flatMap((_, i) => ["label", "slot", "protocol", "url", "return_url"].map((f) => `outputs[${i}].${f}`)),
    ...["silence_sec", "freeze_sec", "black_sec", "audio_target_lufs", "alarm_sound", "watch"].map((f) => `monitor.${f}`),
    "role",
    "pair",
    ...["peer", "port", "lost_sec", "failing_sec", "without_return"].map((f) => `pair.${f}`),
  ]);
  const elsewhere = problems.filter((p) => !fieldPaths.has(p.path));

  const branchY = LIST_TOP + current * ITEM_STEP + DOT_DY - listScroll;
  const branchShown = branchY > LIST_TOP && branchY < LIST_BOTTOM - ADD_H;

  return (
    <div className="relative select-none" style={{ width: STAGE_W, height: STAGE_H }} lang={lang}>
      <TopBar venue={applied.name} small={words.topSmall(s.top)} big={ew.editing}>
        <LockButton open label={ew.finishEditing} onPress={() => void finish()} />
      </TopBar>

      {/* 左の一覧：入力と配信先 */}
      <div className="absolute" style={{ left: LIST_X, top: LIST_TOP, width: BRANCH_X - LIST_X - 8 }}>
        <div
          className="overflow-y-auto"
          style={{ maxHeight: LIST_BOTTOM - LIST_TOP - ADD_H }}
          onScroll={(e) => setListScroll(e.currentTarget.scrollTop)}
        >
        <div className="relative" style={{ height: items.length * ITEM_STEP }}>
          {items.length > 1 && (
            <div
              className="absolute bg-faint"
              style={{ left: DOT_DX - 1, top: DOT_DY, width: 2, height: (items.length - 1) * ITEM_STEP }}
              aria-hidden="true"
            />
          )}
          {items.map((it, i) => {
            const on = i === current;
            return (
              <button
                key={paneKey(it.pane)}
                type="button"
                aria-current={on}
                onClick={() => setPane(it.pane)}
                className="absolute left-0 right-0 flex text-left"
                style={{ top: i * ITEM_STEP, height: ITEM_STEP - 8 }}
              >
                <svg className="absolute" style={{ left: DOT_DX - 9, top: DOT_DY - 9 }} width="18" height="18" aria-hidden="true">
                  {it.trouble ? (
                    <>
                      <circle cx="9" cy="9" r="8" fill="var(--color-amber)" />
                      <path d="M9 5v4.5" stroke="var(--color-on-amber)" strokeWidth="1.8" strokeLinecap="round" />
                      <circle cx="9" cy="12.3" r="1" fill="var(--color-on-amber)" />
                    </>
                  ) : on ? (
                    <circle cx="9" cy="9" r="8" fill="var(--color-ink)" />
                  ) : (
                    <circle cx="9" cy="9" r="6.5" fill="var(--color-panel)" stroke="var(--color-faint)" strokeWidth="2" />
                  )}
                </svg>
                <span className="ml-[38px] min-w-0 flex-1">
                  <span className={"block truncate text-[16px] font-semibold leading-[22px] " + (on ? "text-ink" : "text-mute")}>
                    {it.title}
                  </span>
                  <span className="block truncate text-[13px] leading-[20px] text-mute">{it.sub}</span>
                </span>
              </button>
            );
          })}
        </div>
        </div>
        {/* 配信先が多くて一覧が動いても、足す押す物はいつも見えるところに置く */}
        <div className="mt-[2px]">
          <PillButton label={ew.addDestination} primary={false} onPress={() => void addOutput()} />
        </div>
      </div>
      {branchShown && (
        <div className="absolute bg-ink" style={{ left: BRANCH_X, top: branchY - 1.5, width: PANE_X - 16 - BRANCH_X, height: 3 }} aria-hidden="true" />
      )}
      <div className="absolute" style={{ left: LIST_X, top: NOTE_TOP, width: 300 }}>
        <p className="m-0 text-[13px] leading-[20px] text-mute">{ew.keysNote}</p>
        {onLicenses !== undefined && <LicensesLink label={ew.licenses} onPress={onLicenses} />}
      </div>

      {/* 右の欄 */}
      {/* 問題が多いときは欄ごとに縦に流す（見本の 760 の高さに収まらない最悪の場合のため） */}
      <div className="absolute overflow-y-auto" style={{ left: PANE_X, top: 96, width: PANE_W, bottom: 16 }}>
        {/* 部品の型として描かず、関数として呼ぶ（描くたびに作り直して、打っている欄から離れないように） */}
        {shownOutput !== undefined
          ? outputPane(shownOutput, outputIndex(shownOutput.id))
          : shownPane.kind === "monitor"
            ? monitorPane()
            : shownPane.kind === "pair"
              ? pairPane()
              : inputPane()}
        {elsewhere.length > 0 && (
          <div className="mt-3 text-[13px] leading-[19px] text-amber">
            <p className="m-0">{ew.problemsElsewhere}</p>
            {elsewhere.slice(0, 3).map((p, i) => (
              <p key={i} className="m-0 truncate">
                {(p.path === "" ? ew.wholeFile : `${p.path}:`) + " " + ew.problem(p)}
              </p>
            ))}
          </div>
        )}
        {notice !== null && elsewhere.length === 0 && (
          <p role="alert" className="m-0 mt-3 text-[13px] leading-[19px] text-amber">
            {notice}
          </p>
        )}
      </div>
    </div>
  );

  async function addOutput() {
    const used = draft.outputs.flatMap((o) => [o.id, o.key_ref]);
    let id: string;
    try {
      id = await api.freshOutputId(used);
    } catch {
      setNotice(ew.edit({ kind: "no_sender" }));
      return;
    }
    const o: VenueOutput = {
      id,
      slot: "extra",
      label: ew.newDestination,
      protocol: "srt",
      url: "",
      key_ref: id,
      enabled: true,
      return_url: null,
    };
    change({ ...latest.current, outputs: [...latest.current.outputs, o] }, true);
    setPane({ kind: "output", id });
  }

  /** 映像の欄。向き（#40）は入力の欄でだけ選ぶ（配信先の欄では、どの配信先にも同じ映像だと見せるだけ）。 */
  function videoFields(withRotate: boolean) {
    const v = draft.video;
    const pictures = inputEdit?.pictures ?? [{ width: v.width, height: v.height, fps: v.fps, fps_label: v.fps }];
    const key = (w: number, h: number, f: string) => `${w}x${h}@${f}`;
    const options: Option[] = pictures.map((p) => ({ value: key(p.width, p.height, p.fps), label: `${p.width} × ${p.height}, ${p.fps_label}` }));
    return (
      <>
        <SelectField
          label={ew.picture}
          value={key(v.width, v.height, v.fps)}
          options={options}
          problem={problemAt("video.width", "video.height", "video.fps")}
          onChange={(value) => {
            const p = pictures.find((x) => key(x.width, x.height, x.fps) === value);
            if (p !== undefined) change({ ...latest.current, video: { ...latest.current.video, width: p.width, height: p.height, fps: p.fps } });
          }}
        />
        {withRotate && (
        <SelectField
          label={ew.rotate}
          value={v.rotate ?? "none"}
          options={ROTATES.map((r) => ({ value: r, label: ew.rotateOptions[r] }))}
          problem={problemAt("video.rotate")}
          onChange={(value) => {
            const r = ROTATES.find((x) => x === value);
            if (r !== undefined) change({ ...latest.current, video: { ...latest.current.video, rotate: r } });
          }}
        />
        )}
        <NumberField
          label={ew.bitrate}
          value={v.bitrate_kbps}
          unit="kbps"
          lang={lang}
          problem={problemAt("video.bitrate_kbps")}
          onChange={(n) => change({ ...latest.current, video: { ...latest.current.video, bitrate_kbps: n } })}
        />
        <NumberField
          label={ew.keyframe}
          value={v.keyframe_sec}
          unit={ew.seconds}
          lang={lang}
          problem={problemAt("video.keyframe_sec")}
          onChange={(n) => change({ ...latest.current, video: { ...latest.current.video, keyframe_sec: n } })}
        />
      </>
    );
  }

  function deviceOptions(which: "video" | "audio", now: string): { options: Option[]; disabled: boolean } {
    const choices = which === "video" ? inputEdit?.video_choices : inputEdit?.audio_choices;
    if (choices === undefined || choices.state === "checking") {
      return { options: [{ value: now, label: now === "" ? ew.checking : now }], disabled: true };
    }
    const names = choices.names.includes(now) || now !== "" ? choices.names : ["", ...choices.names];
    return {
      options: names.map((n) => ({ value: n, label: n === "" ? ew.chooseDevice : n })),
      disabled: false,
    };
  }

  function firstName(which: "video" | "audio"): string {
    const c = which === "video" ? inputEdit?.video_choices : inputEdit?.audio_choices;
    return c !== undefined && c.state !== "checking" ? (c.names[0] ?? "") : "";
  }

  function inputPane() {
    const d = draft.input;
    const video = d.kind === "device" ? deviceOptions("video", d.video) : null;
    const audio = d.kind === "device" ? deviceOptions("audio", d.audio) : null;
    return (
      <>
        <PaneTitle title={ew.input} note={ew.savesAsYouType} />
        <div className="grid grid-cols-2 gap-x-5">
          <TextField
            label={ew.venueName}
            value={name}
            problem={problemAt("name")}
            onChange={setName}
            onCommit={() => {
              if (name !== latest.current.name) change({ ...latest.current, name }, true);
            }}
          />
          <Segmented
            label={ew.source}
            value={d.kind}
            options={[
              { value: "device", label: ew.captureDevice },
              { value: "test", label: ew.testSignal },
            ]}
            problem={problemAt("input", "input.kind")}
            onChange={(k) => {
              if (k === d.kind) return;
              if (k === "test") {
                if (d.kind === "device") lastDevice.current = d;
                change({ ...latest.current, input: { kind: "test" } }, true);
              } else {
                const back = lastDevice.current ?? { kind: "device" as const, video: firstName("video"), audio: firstName("audio") };
                change({ ...latest.current, input: back }, true);
              }
            }}
          />
          {d.kind === "device" && video !== null && audio !== null && (
            <>
              <SelectField
                label={ew.video}
                value={d.video}
                options={video.options}
                disabled={video.disabled}
                problem={problemAt("input.video")}
                onChange={(v) => change({ ...latest.current, input: { ...d, video: v } }, true)}
              />
              <SelectField
                label={ew.sound}
                value={d.audio}
                options={audio.options}
                disabled={audio.disabled}
                problem={problemAt("input.audio")}
                onChange={(a) => change({ ...latest.current, input: { ...d, audio: a } }, true)}
              />
            </>
          )}
        </div>
        <div className="grid grid-cols-3 gap-x-5">
          {videoFields(true)}
          <NumberField
            label={ew.soundBitrate}
            value={draft.audio.bitrate_kbps}
            unit="kbps"
            lang={lang}
            problem={problemAt("audio.bitrate_kbps")}
            onChange={(n) => change({ ...latest.current, audio: { ...latest.current.audio, bitrate_kbps: n } })}
          />
          <NumberField
            label={ew.sampleRate}
            value={draft.audio.sample_rate}
            unit="Hz"
            lang={lang}
            problem={problemAt("audio.sample_rate")}
            onChange={(n) => change({ ...latest.current, audio: { ...latest.current.audio, sample_rate: n } })}
          />
          <NumberField
            label={ew.channels}
            value={draft.audio.channels}
            lang={lang}
            problem={problemAt("audio.channels")}
            onChange={(n) => change({ ...latest.current, audio: { ...latest.current.audio, channels: n } })}
          />
        </div>
        <p className="m-0 -mt-2 text-[13px] leading-[18px] text-mute">{ew.sameForAll}</p>
        <div className="mt-[22px]">
          {(inputEdit?.checks ?? []).map((c, i) => (
            <CheckLine key={i} mark={c.mark} text={ew.check(c)} />
          ))}
        </div>
      </>
    );
  }

  function outputPane(o: VenueOutput, i: number) {
    const at = (f: string) => problemAt(`outputs[${i}].${f}`);
    const set = (patch: Partial<VenueOutput>, now = false) =>
      change({ ...latest.current, outputs: latest.current.outputs.map((x) => (x.id === o.id ? { ...x, ...patch } : x)) }, now);
    return (
      <>
        <PaneTitle title={o.label === "" ? ew.newDestination : o.label} note={ew.savesAsYouType} />
        <div className="grid grid-cols-2 gap-x-5">
          <TextField label={ew.name} value={o.label} problem={at("label")} onChange={(label) => set({ label })} />
          <Segmented
            label={ew.role}
            value={o.slot}
            options={(["main", "backup", "extra"] as const).map((v) => ({ value: v, label: ew.slot[v] }))}
            problem={at("slot")}
            onChange={(v) => set({ slot: v as VenueOutput["slot"] }, true)}
          />
          <Segmented
            label={ew.protocol}
            value={o.protocol}
            options={[
              { value: "srt", label: "SRT" },
              { value: "rtmps", label: "RTMPS" },
              { value: "rtmp", label: "RTMP" },
            ]}
            problem={at("protocol")}
            onChange={(v) => set({ protocol: v as VenueOutput["protocol"] }, true)}
          />
          <TextField label={ew.address} value={o.url} problem={at("url")} onChange={(url) => set({ url })} />
          <KeyBox key={o.key_ref} api={api} ew={ew} venueName={applied.name} keyRef={o.key_ref} />
          <TextField
            label={ew.returnAddress}
            value={o.return_url ?? ""}
            placeholder={ew.returnNotSet}
            problem={at("return_url")}
            onChange={(r) => set({ return_url: r === "" ? null : r })}
          />
        </div>
        <div className="grid grid-cols-3 gap-x-5">{videoFields(false)}</div>
        <div className="-mt-2 flex items-center gap-4" style={{ minHeight: 44 }}>
          <p className="m-0 min-w-0 flex-1 text-[13px] leading-[18px] text-mute">{ew.usedForEvery}</p>
          <button
            type="button"
            onClick={() => removeOutput(o)}
            className="h-11 shrink-0 whitespace-nowrap rounded-full border-[1.5px] border-edge px-[18px] text-[14px] font-semibold text-red transition-transform duration-100 hover:bg-raised active:scale-[0.97]"
          >
            {ew.remove}
          </button>
        </div>
      </>
    );
  }

  /** 一覧の監視の項目の下に出す、戻りを見る配信先。 */
  function watchedLabel(): string {
    const id = draft.monitor.watch;
    if (id === undefined || id === null) return ew.watchFirstShort;
    const o = draft.outputs.find((x) => x.id === id);
    return o === undefined ? id : o.label === "" ? ew.newDestination : o.label;
  }

  function monitorPane() {
    const m = draft.monitor;
    const set = (patch: Partial<VenueMonitor>, now = false) => change({ ...latest.current, monitor: { ...latest.current.monitor, ...patch } }, now);
    const watch = m.watch ?? null;
    const chosen = watch === null ? undefined : draft.outputs.find((o) => o.id === watch);
    // 選べるのは、使う配信先で戻りのURLがあるもの。選んである配信先が選べなくなっていても、黙って替えずにそのまま出す
    const options: Option[] = [
      { value: "", label: ew.watchFirst },
      ...draft.outputs
        .filter((o) => watchable(o) || o.id === watch)
        .map((o) => {
          const label = o.label === "" ? ew.newDestination : o.label;
          return { value: o.id, label: watchable(o) ? label : ew.watchCannot(label) };
        }),
    ];
    if (watch !== null && chosen === undefined) options.push({ value: watch, label: ew.watchCannot(watch) });
    return (
      <>
        <PaneTitle title={ew.monitor} note={ew.savesAsYouType} />
        <div className="grid grid-cols-3 gap-x-5">
          <NumberField
            label={ew.silenceAfter}
            value={m.silence_sec}
            unit={ew.seconds}
            lang={lang}
            problem={problemAt("monitor.silence_sec")}
            onChange={(n) => set({ silence_sec: n })}
          />
          <NumberField
            label={ew.freezeAfter}
            value={m.freeze_sec}
            unit={ew.seconds}
            lang={lang}
            problem={problemAt("monitor.freeze_sec")}
            onChange={(n) => set({ freeze_sec: n })}
          />
          <NumberField
            label={ew.blackAfter}
            value={m.black_sec}
            unit={ew.seconds}
            lang={lang}
            problem={problemAt("monitor.black_sec")}
            onChange={(n) => set({ black_sec: n })}
          />
        </div>
        <div className="grid grid-cols-2 gap-x-5">
          <SelectField
            label={ew.watchOutput}
            value={watch ?? ""}
            options={options}
            problem={problemAt("monitor.watch") ?? (watch !== null && (chosen === undefined || !watchable(chosen)) ? ew.watchCannotNote : null)}
            onChange={(v) => set({ watch: v === "" ? null : v }, true)}
          />
          <Segmented
            label={ew.alarmSound}
            value={m.alarm_sound ? "on" : "off"}
            options={[
              { value: "on", label: ew.alarmOn },
              { value: "off", label: ew.alarmOff },
            ]}
            problem={problemAt("monitor.alarm_sound")}
            onChange={(v) => set({ alarm_sound: v === "on" }, true)}
          />
          <NumberField
            label={ew.audioTarget}
            value={m.audio_target_lufs}
            unit="LUFS"
            lang={lang}
            decimal
            problem={problemAt("monitor.audio_target_lufs")}
            onChange={(n) => set({ audio_target_lufs: n })}
          />
        </div>
        <p className="m-0 -mt-2 text-[13px] leading-[18px] text-mute">{ew.audioTargetNote}</p>
        <p className="m-0 mt-[22px] text-[13px] leading-[18px] text-mute">{ew.monitorNote}</p>
      </>
    );
  }

  function roleLabel(role: string): string {
    return role === "backup-standby" ? ew.roleStandby : role === "backup-hot" ? ew.roleHot : ew.roleMain;
  }

  function pairPane() {
    const p = draft.pair ?? null;
    const set = (patch: Partial<VenuePair>, now = false) => {
      const cur = latest.current.pair;
      if (cur == null) return;
      change({ ...latest.current, pair: { ...cur, ...patch } }, now);
    };
    // 常時送出のバックアップは画面では選ばせないが、現場ファイルにあれば黙って替えずにそのまま出す
    const roles = ["main", "backup-standby", ...(draft.role === "backup-hot" ? ["backup-hot"] : [])];
    return (
      <>
        <PaneTitle title={ew.pair} note={ew.savesAsYouType} />
        <div className="grid grid-cols-2 gap-x-5">
          <Segmented
            label={ew.pairUse}
            value={p === null ? "off" : "on"}
            options={[
              { value: "on", label: ew.pairUseOn },
              { value: "off", label: ew.pairUseOff },
            ]}
            problem={problemAt("pair")}
            onChange={(v) => {
              const cur = latest.current;
              if (v === "on" && cur.pair == null) change({ ...cur, pair: PAIR_START }, true);
              // 待機のバックアップは二重化なしでは使えないので、メインに戻す
              if (v === "off" && cur.pair != null) {
                change({ ...cur, pair: null, role: cur.role === "backup-standby" ? "main" : cur.role }, true);
                // まだアプリに渡していない二重化の合言葉は、ここで消す（渡したものはアプリが消す）
                if (applied.pair == null) void api.deleteKey(applied.name, PASSPHRASE_REF).catch(() => undefined);
              }
            }}
          />
          {p !== null && (
            <Segmented
              label={ew.thisPc}
              value={draft.role}
              options={roles.map((r) => ({
                value: r,
                label: roles.length > 2 ? (r === "backup-standby" ? ew.roleStandbyShort : r === "backup-hot" ? ew.roleHotShort : ew.roleMain) : roleLabel(r),
              }))}
              problem={problemAt("role")}
              onChange={(r) => change({ ...latest.current, role: r }, true)}
            />
          )}
        </div>
        {p === null ? (
          <p className="m-0 -mt-2 text-[13px] leading-[18px] text-mute">{ew.pairNote}</p>
        ) : (
          <>
            <div className="grid grid-cols-2 gap-x-5">
              <TextField label={ew.peer} value={p.peer} placeholder="192.168.10.20:47100" problem={problemAt("pair.peer")} onChange={(peer) => set({ peer })} />
              <NumberField label={ew.pairPort} value={p.port} lang={lang} grouping={false} problem={problemAt("pair.port")} onChange={(port) => set({ port })} />
              <KeyBox
                key={PASSPHRASE_REF}
                api={api}
                ew={ew}
                venueName={applied.name}
                keyRef={PASSPHRASE_REF}
                label={ew.passphrase}
                rejected={ew.passphraseRejected}
              />
              <Segmented
                label={ew.withoutReturn}
                value={p.without_return}
                options={[
                  { value: "stay", label: ew.withoutReturnStay },
                  { value: "take_over", label: ew.withoutReturnTakeOver },
                ]}
                problem={problemAt("pair.without_return")}
                onChange={(v) => set({ without_return: v === "take_over" ? "take_over" : "stay" }, true)}
              />
              <NumberField
                label={ew.lostAfter}
                value={p.lost_sec}
                unit={ew.seconds}
                lang={lang}
                problem={problemAt("pair.lost_sec")}
                onChange={(n) => set({ lost_sec: n })}
              />
              <NumberField
                label={ew.failingAfter}
                value={p.failing_sec}
                unit={ew.seconds}
                lang={lang}
                problem={problemAt("pair.failing_sec")}
                onChange={(n) => set({ failing_sec: n })}
              />
            </div>
            <p className="m-0 -mt-2 text-[13px] leading-[18px] text-mute">{ew.pairNote}</p>
            <p className="m-0 mt-[6px] text-[13px] leading-[18px] text-mute">{ew.pairOffNote}</p>
          </>
        )}
      </>
    );
  }

  function removeOutput(o: VenueOutput) {
    // まだアプリに渡していない配信先のキーは、ここで消す（渡したものはアプリが消す）
    const known = applied.outputs.some((x) => x.key_ref === o.key_ref);
    setPane({ kind: "input" });
    const cur = latest.current;
    // 戻りを見る配信先に選んでいたら、選ぶ前（戻りのURLがある最初の配信先）に戻す。ない配信先を選んだままでは現場ファイルが使えないため
    const monitor = cur.monitor.watch === o.id ? { ...cur.monitor, watch: null } : cur.monitor;
    change({ ...cur, outputs: cur.outputs.filter((x) => x.id !== o.id), monitor }, true);
    if (!known) void api.deleteKey(applied.name, o.key_ref).catch(() => undefined);
  }
}

/** 戻りを見る配信先として選べるか（使う配信先で、戻りのURLがある）。 */
function watchable(o: VenueOutput): boolean {
  return o.enabled && o.return_url !== null;
}

function PaneTitle({ title, note }: { title: string; note: string }) {
  return (
    <div className="flex items-start gap-6" style={{ height: 64 }}>
      <h1 className="m-0 min-w-0 flex-1 truncate text-[26px] font-semibold leading-[34px]" title={title}>
        {title}
      </h1>
      <p className="m-0 shrink-0 pt-[8px] text-[13px] leading-[17px] text-mute">{note}</p>
    </div>
  );
}

/** 配信キーの欄と、その状態。キーそのものは画面に戻ってこない。 */
function KeyBox({
  api,
  ew,
  venueName,
  keyRef,
  label = ew.key,
  rejected = ew.keyRejected,
}: {
  api: EditApi;
  ew: EditWords;
  venueName: string;
  keyRef: string;
  label?: string;
  rejected?: string;
}) {
  const [state, setState] = useState<"checking" | "saved" | "missing" | "unknown">("checking");
  const [problem, setProblem] = useState<string | null>(null);

  const check = useCallback(() => {
    api.keyState(venueName, keyRef).then(
      (a: KeyAnswer) => {
        if (a.result === "state") setState(a.present ? "saved" : "missing");
        else {
          setState("unknown");
          setProblem(ew.keyAnswer(a));
        }
      },
      () => setState("unknown"),
    );
  }, [api, ew, venueName, keyRef]);

  useEffect(check, [check]);

  const placeholder =
    state === "saved" ? ew.keySaved : state === "missing" ? ew.keyMissing : state === "unknown" ? ew.keyUnknown : "";
  return (
    <KeyField
      label={label}
      placeholder={placeholder}
      holdToShow={ew.holdToShow}
      problem={problem}
      onSave={(key) => {
        api.saveKey(venueName, keyRef, key).then(
          (a) => {
            setProblem(ew.keyAnswer(a));
            check();
          },
          () => setProblem(rejected),
        );
      }}
    />
  );
}
