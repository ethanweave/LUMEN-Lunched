import {
  check,
  type DownloadEvent,
} from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

const UPDATE_CHECK_TIMEOUT_MS = 30_000;
const UPDATE_DOWNLOAD_TIMEOUT_MS = 15 * 60_000;

export interface LauncherUpdateInfo {
  version: string;
  currentVersion: string;
  date: string | null;
  notes: string | null;
}

export interface LauncherUpdateProgress {
  phase: "downloading" | "installing";
  downloadedBytes: number;
  contentLength: number | null;
}

export interface LauncherUpdateHandle {
  info: LauncherUpdateInfo;
  download: (
    onProgress: (progress: LauncherUpdateProgress) => void,
  ) => Promise<void>;
  install: () => Promise<void>;
  close: () => Promise<void>;
}

export async function checkForLauncherUpdate(): Promise<LauncherUpdateHandle | null> {
  const update = await check({ timeout: UPDATE_CHECK_TIMEOUT_MS });
  if (!update) return null;
  const pendingUpdate = update;
  let closed = false;

  async function close() {
    if (closed) return;
    closed = true;
    await pendingUpdate.close();
  }

  return {
    info: {
      version: pendingUpdate.version,
      currentVersion: pendingUpdate.currentVersion,
      date: pendingUpdate.date ?? null,
      notes: pendingUpdate.body?.trim() || null,
    },
    async download(onProgress) {
      let downloadedBytes = 0;
      let contentLength: number | null = null;

      await pendingUpdate.download(
        (event: DownloadEvent) => {
          if (event.event === "Started") {
            contentLength = event.data.contentLength ?? null;
            onProgress({
              phase: "downloading",
              downloadedBytes,
              contentLength,
            });
            return;
          }

          if (event.event === "Progress") {
            downloadedBytes += event.data.chunkLength;
            onProgress({
              phase: "downloading",
              downloadedBytes,
              contentLength,
            });
            return;
          }

          if (contentLength !== null) downloadedBytes = contentLength;
          onProgress({
            phase: "downloading",
            downloadedBytes,
            contentLength,
          });
        },
        { timeout: UPDATE_DOWNLOAD_TIMEOUT_MS },
      );
    },
    async install() {
      try {
        await pendingUpdate.install({ restartAfterInstall: true });
        await relaunch();
      } finally {
        await close().catch(() => {});
      }
    },
    close,
  };
}
