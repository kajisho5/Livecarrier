// アプリと一緒に配る部品のライセンスの文（#20）。文は組み立てのときにアプリへ埋め込んだものを、そのまま出す。
import { useEffect, useState } from "react";
import type { EditWords } from "../editText";
import type { Lang } from "../text";
import { STAGE_H, STAGE_W, TopBar } from "./Board";
import { BackButton } from "./Record";

export function Licenses({
  lang,
  ew,
  venue,
  small,
  load,
  onBack,
}: {
  lang: Lang;
  ew: EditWords;
  venue: string | null;
  small: string;
  load: () => Promise<string>;
  onBack: () => void;
}) {
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    load().then(
      (t) => live && setText(t),
      () => live && setFailed(true),
    );
    return () => {
      live = false;
    };
  }, [load]);

  return (
    <div className="relative" style={{ width: STAGE_W, height: STAGE_H }} lang={lang}>
      <TopBar venue={venue} small={small} big={ew.licenses}>
        <BackButton label={ew.licensesBack} onPress={onBack} />
      </TopBar>
      <div className="absolute overflow-y-auto rounded-[2px] border border-edge bg-well" style={{ left: 28, right: 28, top: 96, bottom: 28 }}>
        {text === null ? (
          <p className={"m-0 p-5 text-[14px] " + (failed ? "text-amber" : "text-mute")} role={failed ? "alert" : undefined}>
            {failed ? ew.licensesFailed : ew.licensesLoading}
          </p>
        ) : (
          // 文は英語のものが多い。選んで写せるようにする
          <pre lang="en" className="m-0 select-text whitespace-pre-wrap break-words p-5 font-mono text-[12px] leading-[18px] text-ink">
            {text}
          </pre>
        )}
      </div>
    </div>
  );
}
