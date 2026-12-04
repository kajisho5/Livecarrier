import { useEffect, useState } from "react";
import { appInfo, windowReady, type AppInfo } from "./backend";

type Load = { kind: "waiting" } | { kind: "ready"; info: AppInfo } | { kind: "failed"; message: string };

// いまは名前とバージョンだけを出す（イシュー #4）。送出の画面は M2 で作る。
export function App() {
  const [load, setLoad] = useState<Load>({ kind: "waiting" });

  useEffect(() => {
    let alive = true;
    appInfo().then(
      (info) => alive && setLoad({ kind: "ready", info }),
      (error: unknown) => alive && setLoad({ kind: "failed", message: String(error) }),
    );
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (load.kind !== "ready") return;
    windowReady(load.info).catch((error: unknown) => console.error("window_ready:", error));
  }, [load]);

  return (
    <main className="flex h-full flex-col items-center justify-center gap-2">
      {load.kind === "ready" && (
        <>
          <h1 className="m-0 text-[28px] font-semibold leading-tight">{load.info.name}</h1>
          <p className="m-0 text-[15px] text-mute">{load.info.version}</p>
        </>
      )}
      {load.kind === "failed" && <p className="m-0 max-w-[40ch] text-[15px] text-mute">{load.message}</p>}
    </main>
  );
}
