// アプリ（src-tauri）との受け渡し。画面は受け取って描くだけで、判断しない（設計書 10章）。
import { invoke } from "@tauri-apps/api/core";

export type AppInfo = {
  name: string;
  version: string;
};

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** 名前とバージョンを描き終えたことをアプリに知らせる。描いた文字をそのまま渡す。 */
export function windowReady(shown: AppInfo): Promise<void> {
  return invoke<void>("window_ready", { name: shown.name, version: shown.version });
}
