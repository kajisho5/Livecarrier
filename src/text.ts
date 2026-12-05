// 画面の言葉（設計書 9.4）。英語を標準にし、OS の言葉が日本語なら日本語にする。
// 日本語は見本 L8 の言い回しに合わせる。状態の判断はしない（中核が決めたものを言葉に直すだけ）。
import { ENCODER_LABEL } from "./backend";
import type { Check, Compress, Compressing, Detail, Finding, InputView, Key, OrderError, PairBar, Protocol, Raised, ReturnView, Slot, Top } from "./backend";
import { EDIT_WORDS } from "./editText";

export type Lang = "en" | "ja";

export function langOfThisPc(): Lang {
  return navigator.language.toLowerCase().startsWith("ja") ? "ja" : "en";
}

const SLOT: Record<Lang, Record<Slot, string | null>> = {
  en: { main: "Main", backup: "Backup", extra: null },
  ja: { main: "メイン", backup: "バックアップ", extra: null },
};

const PROTOCOL: Record<Protocol, string> = { srt: "SRT", rtmps: "RTMPS", rtmp: "RTMP" };

/** 「Main, SRT」。役目が「ほか」なら送り方だけ。 */
function about(lang: Lang, slot: Slot | null, protocol: Protocol | null): string {
  const parts = [slot ? SLOT[lang][slot] : null, protocol ? PROTOCOL[protocol] : null].filter(
    (p): p is string => p !== null,
  );
  return parts.join(lang === "ja" ? "、" : ", ");
}

const KEY: Record<Lang, Record<Key, string>> = {
  en: { saved: "Key saved.", missing: "No key saved.", unknown: "Key not checked." },
  ja: { saved: "キーは保存済み。", missing: "キーが入っていません。", unknown: "キーを確かめられません。" },
};

/** 時:分:秒（1:12:48）。 */
export function clock(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

/** 秒数を「14 s」「2 min 5 s」「1 h 3 min」（日本語は「14 秒」「2 分 5 秒」「1 時間 3 分」）にする。数と単位のあいだで折り返さない。 */
export function span(lang: Lang, sec: number): string {
  const nb = "\u00a0";
  const [h, m, s] = [Math.floor(sec / 3600), Math.floor((sec % 3600) / 60), sec % 60];
  const u = lang === "ja" ? { h: "時間", m: "分", s: "秒" } : { h: "h", m: "min", s: "s" };
  if (h > 0) return m > 0 ? `${h}${nb}${u.h} ${m}${nb}${u.m}` : `${h}${nb}${u.h}`;
  if (m > 0) return s > 0 ? `${m}${nb}${u.m} ${s}${nb}${u.s}` : `${m}${nb}${u.m}`;
  return `${s}${nb}${u.s}`;
}

/** 1970 年からのミリ秒を、このPCの時計の時:分にする（9:41 の形。切断の時刻とそろえる）。 */
export function hhmm(ms: number): string {
  const d = new Date(ms);
  return `${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;
}

export function kbpsNumber(lang: Lang, kbps: number): string {
  return kbps.toLocaleString(lang === "ja" ? "ja-JP" : "en-US");
}

export type Words = {
  topSmall(top: Top): string;
  topBig(top: Top): string;
  startAll: string;
  /** 二重化（#18）：待機を始める・やめる・長押しでメインへ戻す。 */
  standby: string;
  stopStandby: string;
  handBack: string;
  /** 二重化の様子の1文（#18、見本 L4）。tone が attention なら琥珀色で出す。 */
  pair(p: PairBar): { text: string; attention: boolean };
  /** 送出中のスリープ防止の印の説明（held は読み上げ用、failed は画面にも出す）。 */
  awakeHeld: string;
  awakeFailed: string;
  /** 送っているあいだに圧縮の方式を切り替えた・失敗し続けているときの1文（#44）。いつもどおりなら null。 */
  compressing(k: Compressing): string | null;
  /** 送っている（または分からない）ときに窓を閉じる・終了するときの確かめ（#12）。 */
  closeWhileSending: { title: string; message: string; close: string; keep: string };
  /** 送出中に鍵を押したとき。 */
  lockedNote: string;
  start(label: string): string;
  stop(label: string): string;
  out: string;
  outNote: string;
  /** 送っていないとき、送っている映像の欄に出す文（#14）。 */
  outFrame: string;
  /** 監視を始めたところで、まだ画像がないとき（#14）。 */
  outStarting: string;
  /** 送っているのに監視が動いていない・画像が古いとき（#14、設計書 8.5）。 */
  outStopped: string;
  /** 取り込み・圧縮の処理の実測（#14）。速さは 100 倍した値。 */
  outMeasured(speedHundredths: number, dropped: number): string;
  /** 音量の目盛りの読み上げ（#14）。 */
  levels(leftDb: number | null, rightDb: number | null): string;
  return: string;
  returnNote(r: ReturnView | null): string;
  returnFrame(r: ReturnView | null, onAir: boolean): string;
  /** 戻りを受け取り始めたところで、まだ画像がないとき（#15）。 */
  returnStarting: string;
  /** 戻りを見ているが、新しい画像がないとき（#15）。判定はまだ出ていない。 */
  returnWaiting: string;
  /** 戻りの判定（#15、見本 L5 の赤い札）。重い順に並んだものをつなぐ。 */
  findings(f: Finding[]): string;
  /** 上の帯の警報の1文（#16、見本 L5）。 */
  alarm(r: Raised): string;
  /** 警報を消す押す物（見本 L5）。 */
  alarmSeen: string;
  /** 警報音を鳴らせないとき（画面に一度も触れていないなど）。 */
  alarmSoundBlocked: string;
  detail(d: Detail, slot: Slot | null, protocol: Protocol | null): string;
  input(i: InputView | null, c: Compress, onAir: boolean): string;
  /** 開始前の点検の1項目（見本 L3 の左下）。確かめられたものは短く、だめなものは編集の画面と同じ文で言う。 */
  check(c: Check): string;
  /** 点検の並びの読み上げ用の名前。 */
  checksLabel: string;
  order(e: OrderError): string;
};

function mbps(kbps: number): string {
  return (kbps / 1000).toFixed(1);
}

function source(lang: Lang, i: InputView): string {
  return i.video_device ?? (lang === "ja" ? "テスト信号" : "Test signal");
}

const REFUSED: Record<Lang, Record<string, string>> = {
  en: {
    already_sending: "Already sending.",
    not_sending: "Not sending.",
    unknown_output: "This destination is not in the venue file.",
    bad_profile: "The venue file has problems.",
    unknown_encoder: "This PC cannot use that compressor.",
    encoder_not_for_os: "This PC cannot use that compressor.",
    unsupported_os: "This PC is not supported.",
    no_outputs: "No destination is turned on.",
    key_missing: "A destination has no key saved.",
    key_unavailable: "Could not read a key from this PC's keychain.",
    bad_output: "A destination's address cannot be used.",
    bad_capture: "The input cannot be used.",
    ffmpeg_missing: "FFmpeg is missing. Reinstall Livecarrier.",
    ffmpeg_mismatch: "FFmpeg does not match this version. Reinstall Livecarrier.",
    ffmpeg_not_pinned: "FFmpeg is not set up for this build.",
    no_handoff_port: "Could not open a port inside this PC.",
    use_standby: "This venue file is for the standby backup PC. Use Stand by.",
    not_standby: "This venue file is not for a standby backup PC.",
    passphrase_missing: "The pair passphrase is not saved. Save it when editing the venue.",
    passphrase_unavailable: "Could not read the pair passphrase from this PC's key store.",
    passphrase_too_short: "The pair passphrase is too short. Use 12 characters or more.",
    pair_port_busy: "Could not open the pair port. Another program may be using it.",
    cannot_hand_back: "Cannot hand back yet. The main PC is not seen sending.",
  },
  ja: {
    already_sending: "もう送っています。",
    not_sending: "送っていません。",
    unknown_output: "この配信先は現場ファイルにありません。",
    bad_profile: "現場ファイルに問題があります。",
    unknown_encoder: "このPCではその圧縮の部品を使えません。",
    encoder_not_for_os: "このPCではその圧縮の部品を使えません。",
    unsupported_os: "このPCには対応していません。",
    no_outputs: "使う配信先がありません。",
    key_missing: "キーが入っていない配信先があります。",
    key_unavailable: "このPCの鍵の保管場所からキーを読めませんでした。",
    bad_output: "使えない宛先の配信先があります。",
    bad_capture: "この入力は使えません。",
    ffmpeg_missing: "FFmpeg が見つかりません。Livecarrier を入れ直してください。",
    ffmpeg_mismatch: "FFmpeg がこのバージョンのものと違います。Livecarrier を入れ直してください。",
    ffmpeg_not_pinned: "この組み立てには FFmpeg が用意されていません。",
    no_handoff_port: "PCの中の受け渡しの口を開けませんでした。",
    use_standby: "待機のバックアップの PC 用の現場ファイルです。「待機する」を使ってください。",
    not_standby: "待機のバックアップの PC 用の現場ファイルではありません。",
    passphrase_missing: "二重化の合言葉が保存されていません。現場の編集で保存してください。",
    passphrase_unavailable: "この PC の鍵の保管場所から二重化の合言葉を読めませんでした。",
    passphrase_too_short: "二重化の合言葉が短すぎます。12 文字以上にしてください。",
    pair_port_busy: "二重化のポートを開けませんでした。ほかのプログラムが使っているかもしれません。",
    cannot_hand_back: "まだ戻せません。メインの PC が送っているのを確かめられていません。",
  },
};

const EN: Words = {
  topSmall: (t) =>
    t.kind === "on_air" ? "on air" : t.kind === "unknown" ? "sender not answering" : t.kind === "stopping" ? "" : t.kind === "standing_by" ? "backup PC" : "not sending",
  topBig: (t) =>
    ({
      unknown: "Unknown",
      no_venue: "No venue file",
      not_ready: "Not ready",
      ready: "Ready",
      on_air: t.kind === "on_air" ? clock(t.seconds) : "",
      stopping: "Stopping",
      standing_by: "Standing by",
    })[t.kind],
  startAll: "Start all",
  standby: "Stand by",
  stopStandby: "Stop standing by",
  handBack: "Hold to hand back",
  pair: (p) => {
    const main = p.role === "main";
    const l = p.line;
    switch (l.kind) {
      case "unseen": {
        const why = l.rejected === "bad_mac" ? " Its notices do not match the passphrase." : "";
        return { text: (main ? "The backup PC is out of sight." : "The main PC is out of sight.") + why, attention: true };
      }
      case "seen":
        if (main) return { text: "The backup PC is standing by.", attention: false };
        if (!l.peer_sending) return { text: "Standing by. The main PC is not sending.", attention: false };
        if (l.failing_sec !== null) return { text: `Standing by. None of the main PC's outputs are getting through for ${span("en", l.failing_sec)}.`, attention: true };
        return { text: "Standing by. The main PC is sending.", attention: false };
      case "held":
        return {
          text:
            (l.why === "lost" ? "The main PC is out of sight" : "None of the main PC's outputs are getting through") +
            ", but the return feed is arriving. Not taking over.",
          attention: true,
        };
      case "took_over": {
        const why =
          l.why === "lost"
            ? l.silent_sec === null
              ? "The main PC is out of sight."
              : `The main PC has been out of sight for ${span("en", l.silent_sec)}.`
            : "None of the main PC's outputs were getting through.";
        return { text: `This PC took over at ${l.at}. ${why}`, attention: true };
      }
      case "peer_took_over":
        return { text: "The backup PC took over and is sending.", attention: true };
    }
  },
  awakeHeld: "This PC will not sleep while sending",
  awakeFailed: "Sleep not blocked",
  compressing: (k) => {
    switch (k.kind) {
      case "as_started":
        return null;
      case "switched":
        return `Encoding kept failing on ${ENCODER_LABEL[k.from]}. Switched to ${ENCODER_LABEL[k.to]} at ${hhmm(k.at_ms)}.`;
      case "failing_no_fallback":
        return `Encoding keeps failing on ${ENCODER_LABEL[k.encoder]}. No backup encoder to switch to. Retrying.`;
    }
  },
  closeWhileSending: {
    title: "Livecarrier may be sending",
    message: "Closing this window does not stop sending. To stop, hold the stop button of each destination.",
    close: "Close the window",
    keep: "Keep it open",
  },
  lockedNote: "Settings are locked while sending. To stop, hold the stop button of each destination for 1 second.",
  start: (label) => `Start ${label}`,
  stop: (label) => `Hold to stop ${label}`,
  out: "Out",
  outNote: "what you are sending",
  outFrame: "Shown here while sending",
  outStarting: "Starting the monitor",
  outStopped: "Monitor is not running",
  outMeasured: (speed, dropped) => `${(speed / 100).toFixed(2)}× real time, ${kbpsNumber("en", dropped)} frames dropped`,
  levels: (l, r) => `Levels: left ${l === null ? "unknown" : `${l.toFixed(0)} dB`}, right ${r === null ? "unknown" : `${r.toFixed(0)} dB`}`,
  return: "Return",
  returnNote: (r) => (r === null ? "" : r.kind === "from" ? `from ${r.label}` : "not set"),
  returnFrame: (r, onAir) =>
    r !== null && r.kind === "not_set"
      ? "Not set"
      : onAir
        ? "Return is not checked yet"
        : "Return appears after you start",
  returnStarting: "Starting to receive the return",
  returnWaiting: "Waiting for the return picture",
  findings: (f) =>
    f
      .map((x) => {
        switch (x.kind) {
          case "not_receiving":
            return `Not receiving for ${x.seconds} s`;
          case "frozen":
            return `Frozen for ${x.seconds} s`;
          case "black":
            return `Black for ${x.seconds} s`;
          case "silent":
            return `Silent for ${x.seconds} s`;
          case "one_side_silent":
            return `${x.side === "left" ? "Left" : "Right"} silent for ${x.seconds} s`;
        }
      })
      .map((t, i) => (i === 0 ? t : t[0].toLowerCase() + t.slice(1)))
      .join(", "),
  alarm: (r) => {
    const s = r.seconds;
    if (!r.ongoing) {
      const what = {
        not_receiving: "the return did not arrive",
        frozen: "the picture did not change",
        black: "the picture was black",
        silent: "there was no sound",
        one_side_silent: `the ${r.kind === "one_side_silent" ? r.side : ""} side had no sound`,
      }[r.kind];
      return `${r.label}: ${what} for ${s} s from ${hhmm(r.since_ms)}.`;
    }
    switch (r.kind) {
      case "not_receiving":
        return `The return from ${r.label} has not arrived for ${s} s.`;
      case "frozen":
        return `${r.label} is receiving, but the picture has not changed for ${s} s.`;
      case "black":
        return `${r.label} is receiving, but the picture has been black for ${s} s.`;
      case "silent":
        return `${r.label} is receiving, but there has been no sound for ${s} s.`;
      case "one_side_silent":
        return `${r.label} is receiving, but the ${r.side} side has had no sound for ${s} s.`;
    }
  },
  alarmSeen: "I have seen this",
  alarmSoundBlocked: "The alarm sound cannot play. Click anywhere in this window to allow it.",
  detail: (d, slot, protocol) => {
    switch (d.kind) {
      case "about":
        return d.key === null ? about("en", slot, protocol) : `${about("en", slot, protocol)}. ${KEY.en[d.key]}`;
      case "connecting":
        return "Connecting";
      case "dropped": {
        const when = d.at === null ? "Dropped." : `Dropped at ${d.at}.`;
        return d.next_try_sec === null ? `${when} Trying again.` : `${when} Next try in ${d.next_try_sec} s.`;
      }
      case "congested":
        return `Line congested since ${d.since}`;
      case "key_rejected":
        return "The destination refused the key.";
      case "could_not_start":
        return "Could not start sending.";
      case "not_started":
        return "Not started";
    }
  },
  input: (i, c, _onAir) => {
    if (c.kind === "none_works") return "This PC cannot compress video.";
    if (i === null) return "";
    const what =
      i.rotate === "none"
        ? `${source("en", i)} at ${i.height}p ${i.fps}`
        : `${source("en", i)} at vertical ${i.height} × ${i.width} ${i.fps}`;
    switch (c.kind) {
      case "chosen":
        return `${what}, compressed by ${c.label} to ${mbps(i.bitrate_kbps)} Mbps.`;
      case "checking":
        return `${what}. Checking how this PC compresses.`;
      case "unknown":
        return `${what}. Could not check how this PC compresses.`;
    }
  },
  check: (c) => {
    const s = c.say;
    switch (s.kind) {
      case "capture_found":
        return "Capture found";
      case "test_signal":
        return "Test signal";
      case "keys_saved":
        return "Keys saved";
      case "ffmpeg_verified":
        return `FFmpeg ${s.version} verified`;
      case "compressor":
        if (s.compress.kind === "chosen") return `${s.compress.label} ready`;
    }
    return EDIT_WORDS.en.check(c);
  },
  checksLabel: "Checks before starting",
  order: (e) => {
    switch (e.kind) {
      case "refused":
        return REFUSED.en[e.reason.kind] ?? "The sender did not start.";
      case "no_sender":
        return "The sender is not answering.";
      case "no_venue":
        return "Open a venue file first.";
      case "no_encoder":
        return "This PC has no compressor to use yet.";
      case "busy":
        return "Checking this PC. Try again in a moment.";
      case "not_ready":
        return "Not started. Fix the checks below the return.";
    }
  },
};

const JA: Words = {
  topSmall: (t) =>
    t.kind === "on_air" ? "送出中" : t.kind === "unknown" ? "送出役の応答なし" : t.kind === "stopping" ? "" : t.kind === "standing_by" ? "バックアップの PC" : "送っていません",
  topBig: (t) =>
    ({
      unknown: "不明",
      no_venue: "現場ファイルなし",
      not_ready: "準備が足りません",
      ready: "開始できます",
      on_air: t.kind === "on_air" ? clock(t.seconds) : "",
      stopping: "止めています",
      standing_by: "待機中",
    })[t.kind],
  startAll: "すべて開始",
  standby: "待機する",
  stopStandby: "待機をやめる",
  handBack: "長押しでメインへ戻す",
  pair: (p) => {
    const main = p.role === "main";
    const l = p.line;
    switch (l.kind) {
      case "unseen": {
        const why = l.rejected === "bad_mac" ? "届いた知らせが合言葉と合いません。" : "";
        return { text: (main ? "バックアップの PC が見えません。" : "メインの PC が見えません。") + why, attention: true };
      }
      case "seen":
        if (main) return { text: "バックアップの PC が待機しています。", attention: false };
        if (!l.peer_sending) return { text: "待機しています。メインの PC は送っていません。", attention: false };
        if (l.failing_sec !== null) return { text: `待機しています。メインの PC のどの配信先も ${span("ja", l.failing_sec)}送れていません。`, attention: true };
        return { text: "待機しています。メインの PC は送っています。", attention: false };
      case "held":
        return {
          text:
            (l.why === "lost" ? "メインの PC が見えません" : "メインの PC のどの配信先も送れていません") +
            "が、戻りの映像は届いています。引き継ぎません。",
          attention: true,
        };
      case "took_over": {
        const why =
          l.why === "lost"
            ? l.silent_sec === null
              ? "メインの PC が見えません。"
              : `メインの PC が ${span("ja", l.silent_sec)}見えていません。`
            : "メインの PC のどの配信先も送れていませんでした。";
        return { text: `この PC が ${l.at} に引き継ぎました。${why}`, attention: true };
      }
      case "peer_took_over":
        return { text: "バックアップの PC が引き継いで送っています。", attention: true };
    }
  },
  awakeHeld: "送出中はこのPCをスリープさせません",
  awakeFailed: "スリープを止められません",
  compressing: (k) => {
    switch (k.kind) {
      case "as_started":
        return null;
      case "switched":
        return `${ENCODER_LABEL[k.from]} での圧縮が失敗し続けたので、${hhmm(k.at_ms)} に ${ENCODER_LABEL[k.to]} に切り替えました。`;
      case "failing_no_fallback":
        return `${ENCODER_LABEL[k.encoder]} での圧縮が失敗し続けています。切り替えられる予備の方式がなく、起動し直しています。`;
    }
  },
  closeWhileSending: {
    title: "送出しているかもしれません",
    message: "窓を閉じても送出は止まりません。止めるときは配信先ごとの停止を押し続けてください。",
    close: "窓を閉じる",
    keep: "閉じない",
  },
  lockedNote: "送出中は設定を変えられません。止めるときは配信先ごとの停止を1秒押し続けてください。",
  start: (label) => `${label} を開始`,
  stop: (label) => `${label} を停止（1秒押し続ける）`,
  out: "送出",
  outNote: "いま送っている映像",
  outFrame: "送っているあいだ、ここに出します",
  outStarting: "監視を始めています",
  outStopped: "監視が止まっています",
  outMeasured: (speed, dropped) => `実時間の ${(speed / 100).toFixed(2)} 倍、落としたコマ ${kbpsNumber("ja", dropped)}`,
  levels: (l, r) => `音量 左 ${l === null ? "分からない" : `${l.toFixed(0)} dB`}、右 ${r === null ? "分からない" : `${r.toFixed(0)} dB`}`,
  return: "戻り",
  returnNote: (r) => (r === null ? "" : r.kind === "from" ? `${r.label} から受け取った映像` : "未設定"),
  returnFrame: (r, onAir) =>
    r !== null && r.kind === "not_set"
      ? "未設定"
      : onAir
        ? "戻りの映像はまだ確かめていません"
        : "開始すると戻りの映像が出ます",
  returnStarting: "戻りの映像を受け取り始めています",
  returnWaiting: "戻りの映像を待っています",
  findings: (f) =>
    f
      .map((x) => {
        switch (x.kind) {
          case "not_receiving":
            return `受け取れない ${x.seconds} 秒`;
          case "frozen":
            return `静止 ${x.seconds} 秒`;
          case "black":
            return `真っ黒 ${x.seconds} 秒`;
          case "silent":
            return `無音 ${x.seconds} 秒`;
          case "one_side_silent":
            return `${x.side === "left" ? "左" : "右"}だけ無音 ${x.seconds} 秒`;
        }
      })
      .join("、"),
  alarm: (r) => {
    const s = r.seconds;
    const side = r.kind === "one_side_silent" ? (r.side === "left" ? "左" : "右") : "";
    if (!r.ongoing) {
      const what = {
        not_receiving: "戻りが届きませんでした",
        frozen: "映像が変わりませんでした",
        black: "映像が真っ黒でした",
        silent: "音がありませんでした",
        one_side_silent: `${side}の音がありませんでした`,
      }[r.kind];
      return `${r.label}：${hhmm(r.since_ms)} から ${s} 秒、${what}。`;
    }
    switch (r.kind) {
      case "not_receiving":
        return `${r.label} の戻りが ${s} 秒届いていません。`;
      case "frozen":
        return `${r.label} は受け取れていますが、映像が ${s} 秒変わっていません。`;
      case "black":
        return `${r.label} は受け取れていますが、映像が ${s} 秒真っ黒です。`;
      case "silent":
        return `${r.label} は受け取れていますが、${s} 秒音がありません。`;
      case "one_side_silent":
        return `${r.label} は受け取れていますが、${side}の音が ${s} 秒ありません。`;
    }
  },
  alarmSeen: "確認しました",
  alarmSoundBlocked: "警報音を鳴らせません。この画面のどこかを一度押すと鳴らせるようになります。",
  detail: (d, slot, protocol) => {
    switch (d.kind) {
      case "about":
        return d.key === null ? about("ja", slot, protocol) : `${about("ja", slot, protocol)}。${KEY.ja[d.key]}`;
      case "connecting":
        return "接続しています";
      case "dropped": {
        const when = d.at === null ? "切断。" : `${d.at} に切断。`;
        return d.next_try_sec === null ? `${when}もう一度試しています。` : `${when}次は ${d.next_try_sec} 秒後に試します。`;
      }
      case "congested":
        return `${d.since} から回線が詰まっています`;
      case "key_rejected":
        return "配信先がキーを断りました。";
      case "could_not_start":
        return "送り出しを始められませんでした。";
      case "not_started":
        return "開始していません";
    }
  },
  input: (i, c, onAir) => {
    if (c.kind === "none_works") return "このPCでは映像を圧縮できません。";
    if (i === null) return "";
    const what =
      i.rotate === "none"
        ? `${source("ja", i)}、${i.height}p ${i.fps}。`
        : `${source("ja", i)}、縦長 ${i.height} × ${i.width} ${i.fps}。`;
    switch (c.kind) {
      case "chosen":
        return `${what}${c.label} で ${mbps(i.bitrate_kbps)} Mbps に圧縮${onAir ? "しています" : "します"}。`;
      case "checking":
        return `${what}このPCの圧縮の部品を確かめています。`;
      case "unknown":
        return `${what}このPCの圧縮の部品を確かめられませんでした。`;
    }
  },
  check: (c) => {
    const s = c.say;
    switch (s.kind) {
      case "capture_found":
        return "取り込み機器あり";
      case "test_signal":
        return "テスト信号";
      case "keys_saved":
        return "キー保存済み";
      case "ffmpeg_verified":
        return `FFmpeg ${s.version} 確認済み`;
      case "compressor":
        if (s.compress.kind === "chosen") return `${s.compress.label} 使用可`;
    }
    return EDIT_WORDS.ja.check(c);
  },
  checksLabel: "開始前の点検",
  order: (e) => {
    switch (e.kind) {
      case "refused":
        return REFUSED.ja[e.reason.kind] ?? "送出役が始めませんでした。";
      case "no_sender":
        return "送出役が応答しません。";
      case "no_venue":
        return "先に現場ファイルを開いてください。";
      case "no_encoder":
        return "このPCで使う圧縮の部品がまだ決まっていません。";
      case "busy":
        return "このPCを確かめています。少し待ってからもう一度押してください。";
      case "not_ready":
        return "始めませんでした。戻りの映像の下の点検を直してください。";
    }
  },
};

export const WORDS: Record<Lang, Words> = { en: EN, ja: JA };
