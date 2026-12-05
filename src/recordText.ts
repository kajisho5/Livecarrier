// 本番の記録（L7、#13）の言葉。英語が標準、日本語は L8 の言い回しに合わせる。
// CSV の見出しと文もここから作る（画面と同じ言葉で書き出す）。
import { ENCODER_LABEL } from "./backend";
import type { RecordError, RecordItem, SettingsProblem, What } from "./backend";
import type { Lang } from "./text";

export type RecordWords = {
  title: string;
  open: string;
  back: string;
  saveCsv: string;
  happened: string;
  empty: string;
  emptyNote: string;
  onAir: string;
  sentFor: string;
  whole: string;
  what: (w: What, seconds: number | null) => string;
  unreadable: (n: number) => string;
  keepBefore: string;
  keepAfter: string;
  keepProblem: (p: SettingsProblem) => string;
  keepRange: string;
  saved: string;
  error: (e: RecordError) => string;
  csvHeaders: [string, string, string, string];
};

/** 秒数を「2 min 12 s」「2分12秒」の形にする。 */
export function duration(lang: Lang, total: number): string {
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (lang === "ja") {
    if (h > 0) return m > 0 ? `${h}時間${m}分` : `${h}時間`;
    if (m > 0) return s > 0 ? `${m}分${s}秒` : `${m}分`;
    return `${s}秒`;
  }
  if (h > 0) return m > 0 ? `${h} h ${m} min` : `${h} h`;
  if (m > 0) return s > 0 ? `${m} min ${s} s` : `${m} min`;
  return `${s} s`;
}

const ORDINALS = ["First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh", "Eighth", "Ninth", "Tenth"];

const EN: RecordWords = {
  title: "Record",
  open: "Show the record",
  back: "Back to sending",
  saveCsv: "Save as CSV",
  happened: "What happened",
  empty: "Nothing recorded yet.",
  emptyNote: "Sending is recorded from the moment it starts.",
  onAir: "on air",
  sentFor: "sent for",
  whole: "All",
  what: (w, seconds) => {
    const d = seconds === null ? "" : duration("en", seconds);
    switch (w.kind) {
      case "session_started":
        return "Sending started.";
      case "session_stopped":
        return "Sending stopped.";
      case "started":
        return "Started.";
      case "not_connected":
        return "Could not connect. Trying again.";
      case "dropped":
        return w.others_sending ? "Connection dropped. Other outputs kept sending." : "Connection dropped.";
      case "back": {
        const tried = w.tries === 0 ? "" : w.tries <= ORDINALS.length ? ` ${ORDINALS[w.tries - 1]} try succeeded.` : ` Try ${w.tries} succeeded.`;
        return `Back after ${d}.${tried}`;
      }
      case "stopped":
        return "Stopped.";
      case "failed_auth":
        return "The key was refused. Not trying again.";
      case "failed_start":
        return "FFmpeg could not start.";
      case "capture_restarting":
        return "Input stopped. Restarting it.";
      case "capture_back":
        return `Input back after ${d}.`;
      case "capture_failed":
        return "Input could not be restarted.";
      case "sender_gap":
        return `The sender was not answering for ${d}.`;
      case "encoder_switched":
        return `Encoding kept failing on ${ENCODER_LABEL[w.from]}. Switched to ${ENCODER_LABEL[w.to]}.`;
      case "encoder_failing":
        return `Encoding keeps failing on ${ENCODER_LABEL[w.encoder]}. No backup encoder to switch to.`;
      case "congested":
        return "The line got congested. Not all is getting through.";
      case "uncongested":
        return `The line is clear again after ${d}.`;
      case "standby_started":
        return "Standing by as the backup PC.";
      case "standby_stopped":
        return "Stopped standing by.";
      case "took_over": {
        const why = w.why === "lost" ? "The main PC went out of sight." : "None of the main PC's outputs were getting through.";
        const ret = w.return_seen === "not_receiving" ? " The return feed was not arriving." : w.return_seen === "receiving" ? "" : " The return feed could not be checked.";
        return `This PC took over. ${why}${ret}`;
      }
      case "peer_took_over":
        return "The backup PC says it took over.";
      case "handed_back":
        return "Handed back to the main PC. Standing by again.";
    }
  },
  unreadable: (n) => (n === 1 ? "1 line of the record could not be read." : `${n} lines of the record could not be read.`),
  keepBefore: "Keep records for",
  keepAfter: "days",
  keepProblem: (p) => (p === "unreadable" ? "The record setting could not be read. Nothing is deleted." : "The days to keep are out of range. Nothing is deleted."),
  keepRange: "Use 1 to 3650 days.",
  saved: "Saved.",
  error: (e) => {
    switch (e.kind) {
      case "no_folder":
        return "There is no folder for records on this PC.";
      case "io":
        return "The record could not be read or written.";
      case "out_of_range":
        return "Use 1 to 3650 days.";
    }
  },
  csvHeaders: ["Time", "Output", "What happened", "Seconds"],
};

const JA: RecordWords = {
  title: "記録",
  open: "記録を見る",
  back: "送出の画面に戻る",
  saveCsv: "CSV で保存",
  happened: "起きたこと",
  empty: "まだ記録がありません。",
  emptyNote: "送出を始めると記録します。",
  onAir: "送出中",
  sentFor: "送出した時間",
  whole: "全体",
  what: (w, seconds) => {
    const d = seconds === null ? "" : duration("ja", seconds);
    switch (w.kind) {
      case "session_started":
        return "送出を始めました。";
      case "session_stopped":
        return "送出を止めました。";
      case "started":
        return "送り始めました。";
      case "not_connected":
        return "つながりませんでした。もう一度試しています。";
      case "dropped":
        return w.others_sending ? "接続が切れました。ほかの配信先は送り続けました。" : "接続が切れました。";
      case "back":
        return w.tries === 0 ? `${d}後に戻りました。` : `${d}後に戻りました（${w.tries}回目の試み）。`;
      case "stopped":
        return "止めました。";
      case "failed_auth":
        return "配信先がキーを受け付けませんでした。もう試しません。";
      case "failed_start":
        return "FFmpeg を起動できませんでした。";
      case "capture_restarting":
        return "入力が止まりました。起動し直しています。";
      case "capture_back":
        return `入力が${d}後に戻りました。`;
      case "capture_failed":
        return "入力を起動し直せませんでした。";
      case "sender_gap":
        return `送出役が${d}応答しませんでした。`;
      case "encoder_switched":
        return `${ENCODER_LABEL[w.from]} での圧縮が失敗し続けたので、${ENCODER_LABEL[w.to]} に切り替えました。`;
      case "encoder_failing":
        return `${ENCODER_LABEL[w.encoder]} での圧縮が失敗し続けています。切り替えられる予備の方式がありません。`;
      case "congested":
        return "回線が詰まり、送りきれなくなりました。";
      case "uncongested":
        return `回線の詰まりが${d}後に消えました。`;
      case "standby_started":
        return "バックアップとして待機を始めました。";
      case "standby_stopped":
        return "待機をやめました。";
      case "took_over": {
        const why = w.why === "lost" ? "メインの PC が見えなくなりました。" : "メインの PC のどの配信先も送れていませんでした。";
        const ret = w.return_seen === "not_receiving" ? "戻りの映像は届いていませんでした。" : w.return_seen === "receiving" ? "" : "戻りの映像では確かめられませんでした。";
        return `この PC が引き継ぎました。${why}${ret}`;
      }
      case "peer_took_over":
        return "バックアップの PC が引き継いだと知らせてきました。";
      case "handed_back":
        return "メインの PC へ戻しました。また待機しています。";
    }
  },
  unreadable: (n) => `記録のうち ${n} 行を読めませんでした。`,
  keepBefore: "記録を残す日数",
  keepAfter: "日",
  keepProblem: (p) => (p === "unreadable" ? "記録の設定を読めません。何も消しません。" : "残す日数が範囲の外です。何も消しません。"),
  keepRange: "1〜3650 日で入れてください。",
  saved: "保存しました。",
  error: (e) => {
    switch (e.kind) {
      case "no_folder":
        return "この PC に記録の置き場がありません。";
      case "io":
        return "記録を読み書きできませんでした。";
      case "out_of_range":
        return "1〜3650 日で入れてください。";
    }
  },
  csvHeaders: ["時刻", "配信先", "起きたこと", "続いた秒数"],
};

export const RECORD_WORDS: Record<Lang, RecordWords> = { en: EN, ja: JA };

/** 画面の一覧（新しい順）から、CSV の表（古い順）を作る。 */
export function csvRows(words: RecordWords, items: RecordItem[]) {
  return [...items].reverse().map((i) => ({
    at_ms: i.at_ms,
    output: i.output ?? "",
    text: words.what(i.what, i.seconds),
    seconds: i.seconds,
  }));
}
