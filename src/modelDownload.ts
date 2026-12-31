import { useSyncExternalStore } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import type { DownloadProgress } from "./types";

type Download = {
  isRunning: boolean;
  /** Null until the first progress. */
  progress: DownloadProgress | null;
  error: string;
};

// Outside React: the download goes on when the Categorize screen closes.
let download: Download = { isRunning: false, progress: null, error: "" };
const listeners = new Set<() => void>();

function update(next: Download) {
  download = next;
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export const useModelDownload = () =>
  useSyncExternalStore(subscribe, () => download);

export function downloadModel() {
  if (download.isRunning) return;
  update({ isRunning: true, progress: null, error: "" });
  const onProgress = new Channel<DownloadProgress>((progress) => {
    if (download.isRunning) update({ ...download, progress });
  });
  invoke("download_model", { onProgress }).then(
    () => update({ isRunning: false, progress: null, error: "" }),
    (error) =>
      update({ isRunning: false, progress: null, error: String(error) }),
  );
}
