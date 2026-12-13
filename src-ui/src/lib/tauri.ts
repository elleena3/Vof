import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { AppEvent } from "../types/ipc";

export function isTauriEnv(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function ipc<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriEnv()) {
    throw new Error(`Tauri 데스크톱 환경에서만 '${cmd}' 커맨드를 실행할 수 있습니다.`);
  }
  return invoke<T>(cmd, args);
}

export function toAssetUrl(localPath: string | null, cacheBust = true): string | null {
  if (!localPath) return null;
  if (localPath.startsWith("data:") || localPath.startsWith("blob:") || localPath.startsWith("http")) {
    return localPath;
  }
  if (!isTauriEnv()) return localPath;
  const base = convertFileSrc(localPath);
  if (!cacheBust) return base;
  return `${base}${base.includes("?") ? "&" : "?"}t=${Date.now()}`;
}

export async function resolvePlayableAudioUrl(
  localPath: string | null,
  preferredDataUrl?: string | null
): Promise<string> {
  if (preferredDataUrl && preferredDataUrl.startsWith("data:audio/")) {
    return preferredDataUrl;
  }
  if (!localPath) return "";
  if (isTauriEnv()) {
    try {
      const dataUrl = await ipc<string>("read_audio_data_url", { filePath: localPath });
      if (dataUrl.startsWith("data:audio/")) {
        return dataUrl;
      }
    } catch {
      // fall back to asset protocol
    }
  }
  return toAssetUrl(localPath, true) ?? "";
}

export async function subscribeAppEvents(handler: (ev: AppEvent) => void): Promise<UnlistenFn> {
  if (!isTauriEnv()) {
    return () => {};
  }
  return listen<AppEvent>("voxforge-event", (event) => {
    handler(event.payload);
  });
}

export const windowControls = {
  minimize: () => (isTauriEnv() ? getCurrentWindow().minimize() : Promise.resolve()),
  toggleMaximize: () => (isTauriEnv() ? getCurrentWindow().toggleMaximize() : Promise.resolve()),
  close: () => (isTauriEnv() ? getCurrentWindow().close() : Promise.resolve()),
};
