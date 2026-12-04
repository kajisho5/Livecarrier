// 1200×760 の図を、窓の大きさに合わせて縦横そろえて拡大・縮小し、真ん中に置く。
import { useEffect, useState, type ReactNode } from "react";
import { STAGE_H, STAGE_W } from "./Board";

function fit(): number {
  return Math.min(window.innerWidth / STAGE_W, window.innerHeight / STAGE_H);
}

export function Stage({ children }: { children: ReactNode }) {
  const [scale, setScale] = useState(fit);
  useEffect(() => {
    const onResize = () => setScale(fit());
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return (
    <div className="flex h-full w-full items-center justify-center overflow-hidden">
      <div style={{ width: STAGE_W * scale, height: STAGE_H * scale }}>
        <div style={{ width: STAGE_W, height: STAGE_H, transform: `scale(${scale})`, transformOrigin: "0 0" }}>{children}</div>
      </div>
    </div>
  );
}
