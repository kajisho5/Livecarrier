// Every word on the page, in English and Japanese. Taken from README.md, docs/ja/README.md and the manual:
// the page makes no promise that those do not make (docs/design.ja.md, 13.1).

export const REPO = "https://github.com/kajisho5/Livecarrier";
export const RELEASES = `${REPO}/releases/latest`;
const issue = (n: number) => `${REPO}/issues/${n}`;

export interface Item {
  title: string;
  text: string;
}

export interface Row {
  label: string;
  text: string;
  /** Issues where the work is tracked. */
  issues?: number[];
}

export interface Texts {
  lang: "en" | "ja";
  home: string;
  other: { href: string; label: string };
  title: string;
  description: string;
  skip: string;
  nav: { manual: string; source: string };
  hero: { title: string[]; lead: string; status: string; download: string; manual: string };
  diagram: { label: string; input: string; detail: string; main: string; backup: string; retry: string; idle: string };
  does: { title: string; items: Item[] };
  screen: { title: string; alt: string; caption: string; src: string };
  never: { title: string; lead: string; items: Item[] };
  stands: { title: string; lead: string; done: Row; notYet: Row[] };
  install: { title: string; items: Item[]; download: string; manual: string };
  licence: { title: string; items: string[] };
  footer: { made: string; source: string };
  notFound: { title: string; text: string; home: string };
  issue: (n: number) => string;
  issueLabel: (n: number) => string;
}

const en: Texts = {
  lang: "en",
  home: "/",
  other: { href: "/ja/", label: "日本語" },
  title: "Livecarrier: send-only live streaming",
  description:
    "Livecarrier takes one input and sends it to your destinations, and nothing else. No switching, no scenes, no overlays. For Windows and macOS. A preview, free under the MIT Licence.",
  skip: "Skip to content",
  nav: { manual: "Manual", source: "GitHub" },
  hero: {
    title: ["Send-only", "live streaming"],
    lead: "One input in, your destinations out. No switching, no scenes, no overlays. The window shows what you send next to what actually arrived.",
    status: "A preview. Not yet tried with real capture devices or real streaming services. Rehearse before you rely on it.",
    download: "Download",
    manual: "Read the manual",
  },
  diagram: {
    label: "One input branching to four destinations: two sending, one reconnecting, one not started.",
    input: "Delta Capture 4K",
    detail: "1080p 59.94, 6000 kbps",
    main: "Main",
    backup: "Backup",
    retry: "Reconnecting",
    idle: "Extra, not started",
  },
  does: {
    title: "It only sends",
    items: [
      { title: "One input", text: "A capture device, or a built-in test signal for rehearsals. The picture can be turned 90° for vertical streams." },
      { title: "Each destination on its own", text: "RTMP, RTMPS and SRT. Capture and encoding happen once; one stuck destination does not spread to the others." },
      { title: "Reconnects until you stop it", text: "After 1, 2, 4 and 8 seconds, then every 15 seconds. A destination whose line cannot keep up is marked as congested." },
      { title: "Watches what arrived", text: "The picture received back from the destination sits next to what you send. An alarm sounds when it freezes, goes black or silent." },
      { title: "Two PCs", text: "A backup PC on the same LAN starts sending when the main PC stops. It never hands back by itself." },
      { title: "Hard to stop by accident", text: "Stop is a one-second hold. Settings are locked while sending, the PC is kept awake, and pre-start checks must pass first." },
    ],
  },
  screen: {
    title: "The window",
    alt: "The Livecarrier window while sending: one input on the left, a line that branches to four destinations, one of them reconnecting",
    caption: "The app's own screen code, drawn in a browser with made-up data. Not a capture of a real stream.",
    src: "/screen-en.png",
  },
  never: {
    title: "What it will never do",
    lead: "These are rules of the project, not a to-do list.",
    items: [
      { title: "Nothing but sending", text: "No switching, scenes, compositing, titles, plugins or comment display." },
      { title: "No leaked stream keys", text: "Keys stay in the operating system's key store, never in plain text in files, logs, the screen or error messages." },
      { title: "No guessing", text: "A state is either confirmed or unknown. Unknown is never shown as OK." },
      { title: "No other network traffic", text: "Only your destinations, your return addresses and the paired PC on your LAN. No usage data, no update checks." },
    ],
  },
  stands: {
    title: "Where it stands",
    lead: "Checked automatically on GitHub Actions virtual machines (Windows without a GPU, and macOS on Apple silicon), sending a test signal to receivers on the same machine.",
    done: {
      label: "Checked",
      text: "Sending, reconnecting, congestion, the trial encode and the fallback encoder, monitoring, two-PC failover, five hours of continuous sending, and the notarized Mac app.",
    },
    notYet: [
      { label: "Real capture devices and GPUs", text: "Not tried yet.", issues: [19] },
      { label: "Real streaming services", text: "Not tried yet, including whether a public platform's viewer stream can be used as the return.", issues: [37] },
      { label: "Two real PCs", text: "Pulling the LAN cable between two real PCs has not been tried.", issues: [18] },
      { label: "macOS permissions", text: "How the camera and microphone prompt appears on a real Mac.", issues: [58] },
    ],
  },
  install: {
    title: "Install",
    items: [
      { title: "Windows (x86_64)", text: "Open the setup file. It is not signed yet, so Windows shows “Windows protected your PC”. Press “More info”, then “Run anyway”." },
      { title: "macOS (Apple silicon)", text: "Open the disk image and move Livecarrier to Applications. It is signed and notarized by Apple." },
    ],
    download: "Download from GitHub",
    manual: "Manual",
  },
  licence: {
    title: "Licence",
    items: [
      "Livecarrier's own code is under the MIT Licence.",
      "The bundled FFmpeg is built under the LGPL, version 2.1 or later, without GPL or nonfree components. Its source, its build settings and the libsrt source are published with each release. The licence texts can be read under “Licenses” in the app.",
      "Livecarrier is not affiliated with Adobe, the FFmpeg project, or any streaming service.",
    ],
  },
  footer: { made: "Made by SEVENTHWELL.", source: "Source on GitHub" },
  notFound: { title: "Page not found", text: "There is no page here.", home: "Livecarrier" },
  issue,
  issueLabel: (n) => `#${n}`,
};

const ja: Texts = {
  lang: "ja",
  home: "/ja/",
  other: { href: "/", label: "English" },
  title: "Livecarrier：送出だけをする配信ソフト",
  description:
    "Livecarrier は入力を1つ受けて、配信先へ送るだけの配信ソフトです。切り替えも、シーンも、テロップもありません。Windows と macOS 向け。試作で、MIT ライセンスの無料のソフトです。",
  skip: "本文へ",
  nav: { manual: "説明書", source: "GitHub" },
  hero: {
    title: ["送出だけをする", "配信ソフト"],
    lead: "入力を1つ受けて、配信先へ送ります。切り替えも、シーンも、テロップもありません。送っている映像と、配信先に届いた映像を並べて見られます。",
    status: "試作です。実際のキャプチャ機器と配信先では、まだ確かめていません。本番で使う前にリハーサルをしてください。",
    download: "ダウンロード",
    manual: "説明書を読む",
  },
  diagram: {
    label: "1つの入力から4つの配信先へ枝分かれする図。2つは送っていて、1つはつなぎ直し中、1つはまだ始まっていない。",
    input: "Delta Capture 4K",
    detail: "1080p 59.94、6000 kbps",
    main: "メイン",
    backup: "バックアップ",
    retry: "つなぎ直し中",
    idle: "ほか（まだ）",
  },
  does: {
    title: "することは、送ることだけ",
    items: [
      { title: "入力は1つ", text: "キャプチャ機器か、リハーサル用の内蔵のテスト信号。縦長の配信のために映像を 90° 回せます。" },
      { title: "配信先ごとに送る", text: "RTMP、RTMPS、SRT。取り込みと圧縮は1回だけで、1つの配信先が詰まってもほかへ広げません。" },
      { title: "止めるまでつなぎ直す", text: "1秒、2秒、4秒、8秒のあと、15秒ごと。回線が詰まった配信先には、詰まっていると出します。" },
      { title: "届いた映像を見る", text: "配信先から受け取り直した映像を、送っている映像の横に並べます。止まる、真っ黒、無音のときに警報を出します。" },
      { title: "PC2台で引き継ぐ", text: "メインの PC が止まったら、同じ LAN のバックアップの PC が送り始めます。自動ではメインへ戻しません。" },
      { title: "うっかり止めない", text: "停止は1秒の長押しです。送出中は設定を変えられず、PC はスリープしません。開始前の点検を通らなければ始めません。" },
    ],
  },
  screen: {
    title: "画面",
    alt: "送出中の Livecarrier の画面。左に入力が1つあり、線が4つの配信先へ枝分かれしている。そのうち1つがつなぎ直し中",
    caption: "アプリの画面のコードを、架空のデータでブラウザに描いたものです。実際の配信を撮ったものではありません。",
    src: "/screen-ja.png",
  },
  never: {
    title: "絶対にしないこと",
    lead: "このソフトの決まりです。これから作るものの一覧とは違います。",
    items: [
      { title: "送出以外はしない", text: "切り替え、シーン、合成、テロップ、プラグイン、コメントの表示は作りません。" },
      { title: "配信キーを漏らさない", text: "キーは OS の鍵の保管場所に置きます。ファイル、記録、画面、エラー文に平文では出しません。" },
      { title: "推測で埋めない", text: "状態は「確認できた」か「分からない」のどちらかです。分からないものを「正常」とは出しません。" },
      { title: "余計な通信をしない", text: "相手は配信先、戻りの宛先、LAN の中の二重化の相手だけ。利用状況の送信も、自動更新の確認もしません。" },
    ],
  },
  stands: {
    title: "いまの状態",
    lead: "GitHub Actions の仮想の環境（Windows は GPU なし、macOS は Apple のシリコン）で、テスト信号を同じ PC の中の受け口へ送って自動で確かめました。",
    done: {
      label: "確かめたこと",
      text: "送出、つなぎ直し、回線の詰まり、開始前の試し圧縮と予備の方式への切り替え、監視、PC2台の引き継ぎ、5時間の連続の送出、公証を通した Mac のアプリ。",
    },
    notYet: [
      { label: "実際のキャプチャ機器と GPU", text: "まだ確かめていません。", issues: [19] },
      { label: "実際の配信先", text: "まだ確かめていません。大手の配信サービスの視聴者向けの映像を、戻りの映像として受け取れるかも未確認です。", issues: [37] },
      { label: "2台の実機", text: "2台の実機のあいだの LAN を抜く確認は、まだです。", issues: [18] },
      { label: "macOS の許可", text: "実機の Mac で、カメラとマイクの許可を求める画面がどう出るか。", issues: [58] },
    ],
  },
  install: {
    title: "入れる",
    items: [
      { title: "Windows（x86_64）", text: "インストーラーを開きます。いまは署名がないので「Windows によって PC が保護されました」と出ます。「詳細情報」を押し、「実行」を押すと入れられます。" },
      { title: "macOS（Apple のシリコン）", text: "ディスクイメージを開き、Livecarrier を「アプリケーション」へ入れます。Apple の公証を通してあります。" },
    ],
    download: "GitHub からダウンロード",
    manual: "説明書",
  },
  licence: {
    title: "ライセンス",
    items: [
      "Livecarrier 自身のコードは MIT ライセンスです。",
      "同梱の FFmpeg は LGPL（バージョン 2.1 以降）で、GPL の部品と nonfree の部品を入れずに組み立てています。FFmpeg のソースと組み立ての設定、libsrt のソースは、リリースごとに並べています。ライセンスの文は、アプリの「ライセンス」で読めます。",
      "Livecarrier は Adobe、FFmpeg プロジェクト、各配信サービスとは無関係です。",
    ],
  },
  footer: { made: "SEVENTHWELL が作っています。", source: "GitHub のソース" },
  notFound: { title: "ページが見つかりません", text: "ここにはページがありません。", home: "Livecarrier（日本語）" },
  issue,
  issueLabel: (n) => `#${n}`,
};

export const texts = { en, ja };

export const MANUAL = { en: `${REPO}/blob/main/docs/manual.md`, ja: `${REPO}/blob/main/docs/manual.ja.md` };
