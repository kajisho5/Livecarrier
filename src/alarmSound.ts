// 警報音（#16、設計書 8.2）。音のファイルは持たず、Web Audio で短い2音を 2 秒ごとに鳴らす。
// 表示の部品の多くは、人が画面に触れるまで音を出させない。最初に画面に触れたときに音の部品を用意し、
// 警報のときに鳴らせなければ「鳴らせない」と返す（鳴ったことにしない）。

import { useEffect, useState } from "react";

/** 鳴らす間隔。 */
const EVERY_MS = 2000;

let context: AudioContext | null = null;

function ready(): AudioContext | null {
  if (context === null) {
    try {
      context = new AudioContext();
    } catch {
      return null;
    }
  }
  if (context.state === "suspended") void context.resume();
  return context;
}

// 画面に触れたら用意する（触れたあとでないと鳴らせない表示の部品があるため）
if (typeof window !== "undefined") {
  window.addEventListener("pointerdown", () => ready(), { capture: true });
  window.addEventListener("keydown", () => ready(), { capture: true });
}

function beep(c: AudioContext): void {
  const t = c.currentTime;
  for (const [at, hz] of [
    [0, 880],
    [0.22, 660],
  ] as const) {
    const osc = c.createOscillator();
    const gain = c.createGain();
    osc.type = "sine";
    osc.frequency.value = hz;
    gain.gain.setValueAtTime(0, t + at);
    gain.gain.linearRampToValueAtTime(0.25, t + at + 0.01);
    gain.gain.setValueAtTime(0.25, t + at + 0.16);
    gain.gain.linearRampToValueAtTime(0, t + at + 0.18);
    osc.connect(gain).connect(c.destination);
    osc.start(t + at);
    osc.stop(t + at + 0.2);
  }
}

/** `on` のあいだ警報音を鳴らす。鳴らせないとき（音の部品が動いていない）は `true` を返す。 */
export function useAlarmSound(on: boolean): boolean {
  const [blocked, setBlocked] = useState(false);
  useEffect(() => {
    if (!on) {
      setBlocked(false);
      return;
    }
    let alive = true;
    const ring = async () => {
      const c = ready();
      // 用意したばかりで止まっていれば、動き出すのを少し待つ（触れていなければ動き出さない）
      if (c !== null && c.state !== "running") {
        await Promise.race([c.resume().catch(() => undefined), new Promise((r) => window.setTimeout(r, 300))]);
      }
      if (!alive) return;
      if (c === null || c.state !== "running") {
        setBlocked(true);
        return;
      }
      setBlocked(false);
      beep(c);
    };
    void ring();
    const timer = window.setInterval(() => void ring(), EVERY_MS);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [on]);
  return blocked;
}
