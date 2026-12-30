import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, LoaderCircle, RefreshCw } from "lucide-react";
import { activeAccountOf } from "./accountPresentation";
import { DownloadsView } from "./components/DownloadsView";
import {
  DeleteInstanceDialog,
  InstanceFormDialog,
} from "./components/InstanceDialogs";
import { InstancesView } from "./components/InstancesView";
import { LaunchOverlay } from "./components/LaunchOverlay";
import { ModpacksView } from "./components/ModpacksView";
import { ModsView } from "./components/ModsView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { Toast } from "./components/Toast";
import { formatModLoader, toInstanceView } from "./instancePresentation";
import {
  getAccountState,
  restoreMicrosoftSession,
} from "./lib/accountApi";
import {
  getGameLogs,
  getGameState,
  isGameActiveStatus,
  isGameTerminalStatus,
  launchInstanceGame,
  stopGameProcess,
  subscribeGameLogs,
  subscribeGameProgress,
} from "./lib/gameApi";
import {
  createInstance,
  deleteInstance,
  getErrorMessage,
  getLauncherState,
  renameInstance,
  selectInstance,
  updateInstance,
} from "./lib/instanceApi";
import {
  applyThemeMode,
  persistAnimationsEnabled,
  persistThemeMode,
  readAnimationsEnabled,
  readThemeMode,
  systemPrefersReducedMotion,
  type ThemeMode,
} from "./lib/theme";
import { useLauncherUpdate } from "./lib/useLauncherUpdate";
import type {
  AccountState,
  GameLaunchSnapshot,
  GameLogEntry,
  Instance,
  InstanceInput,
  LauncherState,
  ToastMessage,
  ViewId,
} from "./types";

const emptyLauncherState: LauncherState = {
  instances: [],
  selectedInstanceId: null,
};

const MAX_RENDERED_GAME_LOGS = 1000;
const gameStatusOrder: Record<GameLaunchSnapshot["status"], number> = {
  validating: 0,
  preparing_java: 1,
  preparing: 2,
  starting: 3,
  running: 4,
  stopping: 5,
  normal_exit: 6,
  abnormal_exit: 6,
  stopped: 6,
  failed: 6,
};

function mergeGameLogs(
  current: GameLogEntry[],
  incoming: GameLogEntry[],
) {
  const merged = new Map<string, GameLogEntry>();
  for (const entry of current) {
    merged.set(`${entry.jobId}:${entry.sequence}`, entry);
  }
  for (const entry of incoming) {
    merged.set(`${entry.jobId}:${entry.sequence}`, entry);
  }
  return [...merged.values()]
    .sort((left, right) => {
      if (left.jobId === right.jobId) return left.sequence - right.sequence;
      return left.timestamp - right.timestamp;
    })
    .slice(-MAX_RENDERED_GAME_LOGS);
}

function gameTerminalToast(snapshot: GameLaunchSnapshot) {
  if (snapshot.status === "normal_exit") {
    return {
      message: `「${snapshot.instanceName}」已正常退出`,
      detail: `Minecraft ${snapshot.versionId} · 退出码 ${snapshot.exitCode ?? 0}`,
    };
  }
  if (snapshot.status === "stopped") {
    return {
      message: `已停止「${snapshot.instanceName}」`,
      detail: "Java 游戏进程已结束",
    };
  }
  if (snapshot.status === "abnormal_exit") {
    return {
      message: `「${snapshot.instanceName}」异常退出`,
      detail:
        snapshot.error ??
        `退出码 ${snapshot.exitCode ?? "未知"}，可重新打开日志查看详情`,
    };
  }
  return {
    message: `「${snapshot.instanceName}」启动失败`,
    detail: snapshot.error ?? snapshot.message,
  };
}

export default function App() {
  const [activeView, setActiveView] = useState<ViewId>("instances");
  const [launcherState, setLauncherState] =
    useState<LauncherState>(emptyLauncherState);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [accountState, setAccountState] = useState<AccountState | null>(null);
  const [accountLoading, setAccountLoading] = useState(true);
  const [gameSnapshot, setGameSnapshot] =
    useState<GameLaunchSnapshot | null>(null);
  const [gameLogs, setGameLogs] = useState<GameLogEntry[]>([]);
  const [gameOverlayOpen, setGameOverlayOpen] = useState(false);
  const [pendingLaunchInstanceId, setPendingLaunchInstanceId] = useState<
    string | null
  >(null);
  const [stopPending, setStopPending] = useState(false);
  const [gameEventsReady, setGameEventsReady] = useState(false);
  const [createDialogOpen, setCreateDialogOpen] = useState(false);
  const [editingInstance, setEditingInstance] = useState<Instance | null>(null);
  const [deletingInstance, setDeletingInstance] = useState<Instance | null>(null);
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const [themeMode, setThemeMode] = useState<ThemeMode>(() => readThemeMode());
  const [animationsEnabled, setAnimationsEnabled] = useState(() =>
    readAnimationsEnabled(),
  );
  const [systemReducedMotion, setSystemReducedMotion] = useState(() =>
    systemPrefersReducedMotion(),
  );
  const toastTimer = useRef<number | null>(null);
  const gameSnapshotRef = useRef<GameLaunchSnapshot | null>(null);
  const gameOverlayOpenRef = useRef(false);
  const launchPendingRef = useRef(false);
  const lastTerminalToastRef = useRef<string | null>(null);
  const notifyRef = useRef<(message: string, detail?: string) => void>(() => {});

  const instances = useMemo(
    () => launcherState.instances.map(toInstanceView),
    [launcherState.instances],
  );
  const selectedInstance =
    instances.find((instance) => instance.id === launcherState.selectedInstanceId) ??
    instances[0] ??
    null;
  const gameInstance =
    instances.find((instance) => instance.id === gameSnapshot?.instanceId) ??
    selectedInstance;
  const activeAccount = activeAccountOf(accountState);
  const runningInstanceId =
    gameSnapshot && isGameActiveStatus(gameSnapshot.status)
      ? gameSnapshot.instanceId
      : null;
  const launcherUpdate = useLauncherUpdate({
    installBlocked:
      !gameEventsReady ||
      Boolean(runningInstanceId) ||
      pendingLaunchInstanceId !== null,
  });
  const notifiedUpdateVersionRef = useRef<string | null>(null);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const syncTheme = () => {
      applyThemeMode(themeMode, media.matches);
    };
    syncTheme();
    media.addEventListener("change", syncTheme);
    return () => media.removeEventListener("change", syncTheme);
  }, [themeMode]);

  useEffect(() => {
    persistThemeMode(themeMode);
  }, [themeMode]);

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const syncMotion = () => setSystemReducedMotion(media.matches);
    syncMotion();
    media.addEventListener("change", syncMotion);
    return () => media.removeEventListener("change", syncMotion);
  }, []);

  useEffect(() => {
    persistAnimationsEnabled(animationsEnabled);
  }, [animationsEnabled]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void import("@tauri-apps/api/core").then(({ invoke }) =>
      invoke("show_main_window"),
    );
  }, []);

  useEffect(() => {
    const version = launcherUpdate.state.availableVersion;
    if (
      launcherUpdate.state.phase !== "available" ||
      !version ||
      notifiedUpdateVersionRef.current === version
    ) {
      return;
    }
    notifiedUpdateVersionRef.current = version;
    notifyRef.current(
      `发现 LUMEN v${version}`,
      "可在“设置 → 应用信息”中下载并安装更新",
    );
  }, [
    launcherUpdate.state.availableVersion,
    launcherUpdate.state.phase,
  ]);

  function commitGameSnapshot(next: GameLaunchSnapshot | null) {
    if (!next) {
      gameSnapshotRef.current = null;
      setGameSnapshot(null);
      return true;
    }
    const current = gameSnapshotRef.current;
    if (current) {
      if (next.updatedAt < current.updatedAt) return false;
      if (
        next.jobId === current.jobId &&
        next.updatedAt === current.updatedAt &&
        gameStatusOrder[next.status] < gameStatusOrder[current.status]
      ) {
        return false;
      }
    }
    gameSnapshotRef.current = next;
    setGameSnapshot(next);
    return true;
  }

  function showGameOverlay(open: boolean) {
    gameOverlayOpenRef.current = open;
    setGameOverlayOpen(open);
  }

  async function loadState() {
    setLoading(true);
    setLoadError(null);
    try {
      const nextState = await getLauncherState();
      setLauncherState(nextState);
    } catch (error) {
      setLoadError(getErrorMessage(error));
    } finally {
      setLoading(false);
    }
  }

  async function refreshLauncherState() {
    const nextState = await getLauncherState();
    setLauncherState(nextState);
  }

  useEffect(() => {
    void loadState();
  }, []);

  useEffect(() => {
    let cancelled = false;

    async function restoreAccount() {
      setAccountLoading(true);
      try {
        const initial = await getAccountState();
        if (cancelled) return;
        if (!initial.activeAccountId) {
          setAccountState(initial);
          setAccountLoading(false);
          return;
        }

        setAccountState({ ...initial, sessionStatus: "restoring" });
        setAccountLoading(false);
        try {
          const restored = await restoreMicrosoftSession(false);
          if (!cancelled) setAccountState(restored);
        } catch (error) {
          if (!cancelled) {
            setAccountState({
              ...initial,
              sessionStatus: "error",
              lastError: getErrorMessage(error),
            });
          }
        }
      } catch (error) {
        if (cancelled) return;
        setAccountState({
          accounts: [],
          activeAccountId: null,
          sessionStatus: "error",
          lastError: getErrorMessage(error),
          oauthConfig: {
            clientId: "",
            configured: false,
            source: "missing",
          },
        });
      } finally {
        if (!cancelled) setAccountLoading(false);
      }
    }

    void restoreAccount();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlistenProgress: (() => void) | undefined;
    let unlistenLogs: (() => void) | undefined;

    function handleProgress(snapshot: GameLaunchSnapshot) {
      if (disposed) return;
      if (!commitGameSnapshot(snapshot)) return;
      if (isGameActiveStatus(snapshot.status)) {
        lastTerminalToastRef.current = null;
        return;
      }
      if (!isGameTerminalStatus(snapshot.status)) return;
      const terminalKey = `${snapshot.jobId}:${snapshot.status}`;
      if (lastTerminalToastRef.current === terminalKey) return;
      lastTerminalToastRef.current = terminalKey;
      if (!gameOverlayOpenRef.current) {
        const toastContent = gameTerminalToast(snapshot);
        window.setTimeout(() => {
          notifyRef.current(toastContent.message, toastContent.detail);
        }, 0);
      }
    }

    function handleLog(entry: GameLogEntry) {
      if (disposed) return;
      setGameLogs((current) => mergeGameLogs(current, [entry]));
    }

    async function initializeGameBridge() {
      try {
        const [stopProgress, stopLogs] = await Promise.all([
          subscribeGameProgress(handleProgress),
          subscribeGameLogs(handleLog),
        ]);
        if (disposed) {
          stopProgress();
          stopLogs();
          return;
        }
        unlistenProgress = stopProgress;
        unlistenLogs = stopLogs;

        const [storedSnapshot, storedLogs] = await Promise.all([
          getGameState(),
          getGameLogs(),
        ]);
        if (disposed) return;
        if (storedSnapshot) {
          commitGameSnapshot(storedSnapshot);
        }
        const restored = gameSnapshotRef.current;
        if (restored && isGameActiveStatus(restored.status)) {
          showGameOverlay(true);
        }
        setGameLogs((current) => mergeGameLogs(current, storedLogs));
        setGameEventsReady(true);
      } catch (error) {
        if (disposed) return;
        setGameEventsReady(true);
        notifyRef.current("无法读取游戏进程状态", getErrorMessage(error));
      }
    }

    void initializeGameBridge();
    return () => {
      disposed = true;
      setGameEventsReady(false);
      unlistenProgress?.();
      unlistenLogs?.();
    };
  }, []);

  useEffect(() => {
    return () => {
      if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
    };
  }, []);

  useEffect(() => {
    const handleShortcut = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
      if (createDialogOpen || editingInstance || deletingInstance) return;
      if (document.querySelector('[aria-modal="true"]')) return;
      const target = event.target as HTMLElement | null;
      if (target?.matches("input, textarea, [contenteditable='true']")) return;

      const shortcuts: Record<string, ViewId> = {
        "1": "instances",
        "2": "downloads",
        "3": "settings",
        "4": "mods",
        "5": "modpacks",
        ",": "settings",
      };
      const destination = shortcuts[event.key];
      if (destination) {
        event.preventDefault();
        setActiveView(destination);
      }
    };

    window.addEventListener("keydown", handleShortcut);
    return () => window.removeEventListener("keydown", handleShortcut);
  }, [createDialogOpen, deletingInstance, editingInstance]);

  function notify(message: string, detail?: string) {
    if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now(), message, detail });
    toastTimer.current = window.setTimeout(() => {
      setToast(null);
      toastTimer.current = null;
    }, 3600);
  }
  notifyRef.current = notify;

  function navigate(view: ViewId) {
    setActiveView(view);
  }

  async function handleSelect(instanceId: string) {
    if (instanceId === selectedInstance?.id) return;
    try {
      const nextState = await selectInstance(instanceId);
      setLauncherState(nextState);
    } catch (error) {
      notify("切换实例失败", getErrorMessage(error));
    }
  }

  async function handleCreate(input: InstanceInput) {
    const nextState = await createInstance(input);
    setLauncherState(nextState);
    const created = nextState.instances.find(
      (instance) => instance.id === nextState.selectedInstanceId,
    );
    setCreateDialogOpen(false);
    if (created) {
      const modded = created.modLoader !== "vanilla";
      if (modded) setActiveView("mods");
      const loaderName = formatModLoader(created.modLoader);
      notify(
        `已创建实例「${created.name}」`,
        modded
          ? `${loaderName} 实例已就绪，请继续安装 Loader 并浏览 Modrinth`
          : `独立游戏目录：${created.gameDirectory}`,
      );
    }
  }

  async function handleUpdate(instance: Instance, input: InstanceInput) {
    const renameOnly =
      input.name !== instance.name &&
      input.minecraftVersion === instance.minecraftVersion &&
      input.memoryMb === instance.memoryMb &&
      input.javaPath.trim() === instance.javaPath &&
      input.modLoader === instance.modLoader &&
      input.modLoaderVersion === instance.modLoaderVersion;
    const nextState = renameOnly
      ? await renameInstance(instance.id, input.name)
      : await updateInstance(instance.id, input);
    setLauncherState(nextState);
    setEditingInstance(null);
    notify(
      renameOnly
        ? `实例已重命名为「${input.name}」`
        : `实例「${input.name}」配置已保存`,
      "更改已写入 instance.json",
    );
  }

  async function handleDelete(instance: Instance) {
    if (
      gameSnapshotRef.current?.instanceId === instance.id &&
      isGameActiveStatus(gameSnapshotRef.current.status)
    ) {
      notify(
        "该实例正在运行 Minecraft",
        "请先在启动窗口停止游戏进程，再删除实例目录",
      );
      return;
    }
    const wasSelected = instance.id === selectedInstance?.id;
    const nextState = await deleteInstance(instance.id);
    setLauncherState(nextState);
    setDeletingInstance(null);
    notify(
      `已删除实例「${instance.name}」`,
      wasSelected
        ? nextState.instances.length > 0
          ? "已自动切换到下一个可用实例"
          : "所有本地实例已删除，可随时重新创建"
        : "独立游戏目录与配置文件已移除",
    );
    if (
      gameSnapshotRef.current?.instanceId === instance.id &&
      isGameTerminalStatus(gameSnapshotRef.current.status)
    ) {
      showGameOverlay(false);
      commitGameSnapshot(null);
      setGameLogs([]);
    }
  }

  function beginLaunch(instanceId: string) {
    const current = gameSnapshotRef.current;
    if (
      launchPendingRef.current ||
      (current && isGameActiveStatus(current.status))
    ) {
      showGameOverlay(true);
      return false;
    }
    launchPendingRef.current = true;
    setPendingLaunchInstanceId(instanceId);
    return true;
  }

  function finishLaunch() {
    launchPendingRef.current = false;
    setPendingLaunchInstanceId(null);
  }

  async function runGameLaunch(instance: Instance) {
    const current = gameSnapshotRef.current;
    if (current && isGameActiveStatus(current.status)) {
      finishLaunch();
      showGameOverlay(true);
      return;
    }

    const requestId = `request-${Date.now()}`;
    const pendingSnapshot: GameLaunchSnapshot = {
      jobId: requestId,
      instanceId: instance.id,
      instanceName: instance.name,
      versionId: instance.minecraftVersion,
      status: "validating",
      message: "正在提交启动请求并准备读取本地安装状态…",
      progress: 2,
      pid: null,
      startedAt: null,
      endedAt: null,
      durationMs: null,
      exitCode: null,
      error: null,
      updatedAt: Date.now(),
    };
    lastTerminalToastRef.current = null;
    setStopPending(false);
    commitGameSnapshot(pendingSnapshot);
    showGameOverlay(true);

    try {
      const nextSnapshot = await launchInstanceGame(instance.id);
      commitGameSnapshot(nextSnapshot);
    } catch (error) {
      const message = getErrorMessage(error);
      const latest = gameSnapshotRef.current;
      if (!latest || latest.jobId === requestId) {
        const failedSnapshot: GameLaunchSnapshot = {
          ...(latest ?? pendingSnapshot),
          jobId: latest?.jobId ?? requestId,
          status: "failed",
          message: "启动请求未完成",
          error: message,
          updatedAt: Date.now(),
        };
        commitGameSnapshot(failedSnapshot);
        if (!gameOverlayOpenRef.current) {
          notify("启动失败", message);
        }
      }
    } finally {
      finishLaunch();
    }
  }

  async function startGame(instance: Instance) {
    if (!gameEventsReady) {
      notify("启动界面仍在初始化", "请稍候再试");
      return;
    }
    if (!beginLaunch(instance.id)) return;
    await runGameLaunch(instance);
  }

  async function handleInstanceLaunch(instance: Instance) {
    if (!gameEventsReady) {
      notify("启动界面仍在初始化", "请稍候再试");
      return;
    }
    if (!beginLaunch(instance.id)) return;
    if (instance.id !== selectedInstance?.id) {
      try {
        const nextState = await selectInstance(instance.id);
        setLauncherState(nextState);
      } catch (error) {
        finishLaunch();
        notify("切换实例失败", getErrorMessage(error));
        return;
      }
    }
    await runGameLaunch(instance);
  }

  async function handleRetryGame() {
    const snapshot = gameSnapshotRef.current;
    const target =
      instances.find((instance) => instance.id === snapshot?.instanceId) ??
      selectedInstance;
    if (!target) {
      notify("无法再次启动", "原实例已不存在");
      return;
    }
    await startGame(target);
  }

  async function handleStopGame() {
    if (stopPending) return;
    setStopPending(true);
    try {
      const stopped = await stopGameProcess();
      if (!stopped) {
        notify("没有可停止的游戏进程", "进程可能已经结束");
      }
    } catch (error) {
      notify("停止游戏失败", getErrorMessage(error));
    } finally {
      setStopPending(false);
    }
  }

  function handleCloseGameOverlay() {
    showGameOverlay(false);
  }

  function openInstancesFromOverlay() {
    showGameOverlay(false);
    setActiveView("instances");
  }

  return (
    <div
      className={`app-shell relative h-screen w-screen overflow-hidden ${
        animationsEnabled && !systemReducedMotion ? "" : "motion-reduce-ui"
      }`}
      data-view={activeView}
    >
      <TitleBar
        onNotify={notify}
        account={activeAccount}
        accountStatus={accountState?.sessionStatus}
        onAccountClick={() => navigate("settings")}
      />

      <div className="relative flex h-[calc(100vh-40px)] min-h-0">
        <Sidebar activeView={activeView} onNavigate={navigate} />
        <main className="relative min-h-0 min-w-0 flex-1 bg-canvas">
          {loading ? (
            <div className="grid h-full place-items-center px-8">
              <div className="launch-dialog-enter flex flex-col items-center text-center">
                <LoaderCircle
                  size={24}
                  className="animate-spin text-secondary"
                  strokeWidth={1.7}
                />
                <strong className="mt-3 text-[16px] font-semibold text-primary">
                  正在读取实例
                </strong>
                <span className="mt-1 text-[13px] text-secondary">
                  正在恢复本地配置…
                </span>
              </div>
            </div>
          ) : loadError ? (
            <div className="grid h-full place-items-center px-8">
              <div className="card-elevated launch-dialog-enter w-full max-w-[460px] p-6 text-center">
                <span className="empty-state-icon mx-auto text-danger">
                  <AlertTriangle size={20} />
                </span>
                <h1 className="mt-4 text-[20px] font-semibold text-primary">
                  无法读取本地实例
                </h1>
                <p className="subtitle mt-2">{loadError}</p>
                <button
                  type="button"
                  onClick={() => void loadState()}
                  className="button button-primary button-large mt-5"
                >
                  <RefreshCw size={15} />
                  重新读取
                </button>
              </div>
            </div>
          ) : (
            <div key={activeView} className="h-full min-h-0">
              {activeView === "instances" && (
                <InstancesView
                  instances={instances}
                  selectedId={selectedInstance?.id ?? null}
                  runningInstanceId={runningInstanceId}
                  pendingLaunchInstanceId={pendingLaunchInstanceId}
                  onSelect={(instanceId) => void handleSelect(instanceId)}
                  onLaunch={(instance) => void handleInstanceLaunch(instance)}
                  onCreate={() => setCreateDialogOpen(true)}
                  onEdit={setEditingInstance}
                  onDelete={setDeletingInstance}
                />
              )}
              {activeView === "downloads" && (
                <DownloadsView
                  selectedInstance={selectedInstance}
                  onOpenInstances={() => navigate("instances")}
                  onNotify={notify}
                />
              )}
              {activeView === "mods" && (
                <ModsView
                  selectedInstance={selectedInstance}
                  onRefreshInstances={refreshLauncherState}
                  onOpenInstances={() => navigate("instances")}
                  onNotify={notify}
                />
              )}
              {activeView === "modpacks" && (
                <ModpacksView
                  selectedInstanceId={selectedInstance?.id ?? null}
                  runningInstanceId={runningInstanceId}
                  onRefreshInstances={refreshLauncherState}
                  onSelectInstance={handleSelect}
                  onOpenInstances={() => navigate("instances")}
                  onNotify={notify}
                />
              )}
              {activeView === "settings" && (
                <SettingsView
                  themeMode={themeMode}
                  onThemeModeChange={setThemeMode}
                  animationsEnabled={animationsEnabled}
                  onAnimationsChange={setAnimationsEnabled}
                  systemReducedMotion={systemReducedMotion}
                  accountState={accountState}
                  accountLoading={accountLoading}
                  instances={launcherState.instances}
                  onAccountStateChange={setAccountState}
                  onNotify={notify}
                  launcherUpdate={launcherUpdate}
                  gameBlockingInstall={
                    !gameEventsReady ||
                    Boolean(runningInstanceId) ||
                    pendingLaunchInstanceId !== null
                  }
                />
              )}
            </div>
          )}
        </main>
      </div>

      {gameOverlayOpen && gameInstance && (
        <LaunchOverlay
          key={gameSnapshot?.jobId ?? gameInstance.id}
          instance={gameInstance}
          snapshot={gameSnapshot}
          logs={gameLogs}
          stopPending={stopPending}
          onClose={handleCloseGameOverlay}
          onStop={() => void handleStopGame()}
          onRetry={() => void handleRetryGame()}
          onOpenInstance={openInstancesFromOverlay}
        />
      )}

      {createDialogOpen && (
        <InstanceFormDialog
          key="create-instance"
          mode="create"
          onClose={() => setCreateDialogOpen(false)}
          onSubmit={handleCreate}
        />
      )}

      {editingInstance && (
        <InstanceFormDialog
          key={`edit-${editingInstance.id}`}
          mode="edit"
          instance={editingInstance}
          onClose={() => setEditingInstance(null)}
          onSubmit={(input) => handleUpdate(editingInstance, input)}
        />
      )}

      {deletingInstance && (
        <DeleteInstanceDialog
          key={`delete-${deletingInstance.id}`}
          instance={deletingInstance}
          onClose={() => setDeletingInstance(null)}
          onConfirm={() => handleDelete(deletingInstance)}
        />
      )}

      <Toast toast={toast} />
    </div>
  );
}
