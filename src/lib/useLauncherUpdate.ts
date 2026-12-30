import { useCallback, useEffect, useRef, useState } from "react";
import {
  checkForLauncherUpdate,
  type LauncherUpdateHandle,
  type LauncherUpdateProgress,
} from "./launcherUpdaterApi";

export type LauncherUpdatePhase =
  | "idle"
  | "checking"
  | "up-to-date"
  | "available"
  | "downloading"
  | "downloaded"
  | "installing"
  | "error";

export interface LauncherUpdateState {
  phase: LauncherUpdatePhase;
  supported: boolean;
  currentVersion: string | null;
  availableVersion: string | null;
  releasedAt: string | null;
  notes: string | null;
  downloadedBytes: number;
  contentLength: number | null;
  error: string | null;
}

export interface LauncherUpdateController {
  state: LauncherUpdateState;
  check: () => void;
  install: () => void;
}

interface UseLauncherUpdateOptions {
  installBlocked: boolean;
}

function isTauriRuntime() {
  return "__TAURI_INTERNALS__" in window;
}

function updateErrorMessage(error: unknown) {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message.trim()) return error.message;
  return "更新失败，请稍后重试";
}

export function useLauncherUpdate({
  installBlocked,
}: UseLauncherUpdateOptions): LauncherUpdateController {
  const supported = isTauriRuntime();
  const [state, setState] = useState<LauncherUpdateState>(() => ({
    phase: "idle",
    supported,
    currentVersion: null,
    availableVersion: null,
    releasedAt: null,
    notes: null,
    downloadedBytes: 0,
    contentLength: null,
    error: null,
  }));
  const updateRef = useRef<LauncherUpdateHandle | null>(null);
  const downloadCompleteRef = useRef(false);
  const checkSequenceRef = useRef(0);
  const installationInProgressRef = useRef(false);
  const autoCheckStartedRef = useRef(false);
  const installBlockedRef = useRef(installBlocked);
  installBlockedRef.current = installBlocked;

  const checkForUpdates = useCallback(async () => {
    if (!supported || installationInProgressRef.current) return;

    const sequence = ++checkSequenceRef.current;
    setState((current) => ({
      ...current,
      phase: "checking",
      downloadedBytes: 0,
      contentLength: null,
      error: null,
    }));

    try {
      const nextUpdate = await checkForLauncherUpdate();
      if (sequence !== checkSequenceRef.current) {
        await nextUpdate?.close().catch(() => {});
        return;
      }

      const previousUpdate = updateRef.current;
      updateRef.current = nextUpdate;
      downloadCompleteRef.current = false;
      if (previousUpdate && previousUpdate !== nextUpdate) {
        await previousUpdate.close().catch(() => {});
      }

      if (!nextUpdate) {
        setState((current) => ({
          ...current,
          phase: "up-to-date",
          availableVersion: null,
          releasedAt: null,
          notes: null,
        }));
        return;
      }

      setState((current) => ({
        ...current,
        phase: "available",
        currentVersion: nextUpdate.info.currentVersion,
        availableVersion: nextUpdate.info.version,
        releasedAt: nextUpdate.info.date,
        notes: nextUpdate.info.notes,
      }));
    } catch (error) {
      if (sequence !== checkSequenceRef.current) return;
      setState((current) => ({
        ...current,
        phase: "error",
        error: `检查更新失败：${updateErrorMessage(error)}`,
      }));
    }
  }, [supported]);

  useEffect(() => {
    if (!supported || autoCheckStartedRef.current) return;
    autoCheckStartedRef.current = true;
    void checkForUpdates();
  }, [checkForUpdates, supported]);

  const installUpdate = useCallback(async () => {
    const update = updateRef.current;
    if (!update || installationInProgressRef.current) return;
    const pendingUpdate = update;
    if (installBlockedRef.current) {
      if (downloadCompleteRef.current) {
        setState((current) => ({
          ...current,
          phase: "downloaded",
          error: null,
        }));
      } else {
        setState((current) => ({
          ...current,
          phase: "error",
          error: "请先停止正在运行或启动中的游戏，再安装 LUMEN 更新",
        }));
      }
      return;
    }

    installationInProgressRef.current = true;
    const sequence = ++checkSequenceRef.current;

    async function installDownloadedUpdate() {
      if (sequence !== checkSequenceRef.current) return;
      if (installBlockedRef.current) {
        setState((current) => ({
          ...current,
          phase: "downloaded",
          error: null,
        }));
        return;
      }

      setState((current) => ({
        ...current,
        phase: "installing",
        error: null,
      }));
      try {
        await pendingUpdate.install();
      } catch (error) {
        if (updateRef.current === pendingUpdate) updateRef.current = null;
        downloadCompleteRef.current = false;
        await pendingUpdate.close().catch(() => {});
        if (sequence === checkSequenceRef.current) {
          setState((current) => ({
            ...current,
            phase: "error",
            error: `安装更新失败：${updateErrorMessage(error)}`,
          }));
        }
      }
    }

    function handleProgress(progress: LauncherUpdateProgress) {
      if (sequence !== checkSequenceRef.current) return;
      setState((current) => ({
        ...current,
        phase: progress.phase,
        downloadedBytes: progress.downloadedBytes,
        contentLength: progress.contentLength,
      }));
    }

    try {
      if (downloadCompleteRef.current) {
        await installDownloadedUpdate();
        return;
      }

      setState((current) => ({
        ...current,
        phase: "downloading",
        downloadedBytes: 0,
        contentLength: null,
        error: null,
      }));
      await pendingUpdate.download(handleProgress);
      downloadCompleteRef.current = true;
      await installDownloadedUpdate();
    } catch (error) {
      if (updateRef.current === pendingUpdate) updateRef.current = null;
      downloadCompleteRef.current = false;
      await pendingUpdate.close().catch(() => {});
      if (sequence === checkSequenceRef.current) {
        setState((current) => ({
          ...current,
          phase: "error",
          error: `安装更新失败：${updateErrorMessage(error)}`,
        }));
      }
    } finally {
      installationInProgressRef.current = false;
    }
  }, []);

  return {
    state,
    check: () => {
      void checkForUpdates();
    },
    install: () => {
      void installUpdate();
    },
  };
}
