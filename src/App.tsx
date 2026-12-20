import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, LoaderCircle, RefreshCw } from "lucide-react";
import { activeAccountOf } from "./accountPresentation";
import { BackgroundStage } from "./components/BackgroundStage";
import { DownloadsView } from "./components/DownloadsView";
import { HomeView } from "./components/HomeView";
import {
  DeleteInstanceDialog,
  InstanceFormDialog,
} from "./components/InstanceDialogs";
import { InstancesView } from "./components/InstancesView";
import { LaunchDock } from "./components/LaunchDock";
import { LaunchOverlay } from "./components/LaunchOverlay";
import { LogoMark } from "./components/Logo";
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

function readStoredBoolean(key: string, fallback: boolean) {
  try {
    const value = window.localStorage.getItem(key);
    return value === null ? fallback : value === "true";
  } catch {
    return fallback;
  }
}

export default function App() {
  const prefersReducedMotion =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  const [activeView, setActiveView] = useState<ViewId>("home");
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
  const [launchRequestPending, setLaunchRequestPending] = useState(false);
  const [stopPending, setStopPending] = useState(false);
  const [gameEventsReady, setGameEventsReady] = useState(false);
  const [createDialogOpen, setCreateDialogOpen] = useState(false);
  const [editingInstance, setEditingInstance] = useState<Instance | null>(null);
  const [deletingInstance, setDeletingInstance] = useState<Instance | null>(null);
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const [motionEnabled, setMotionEnabled] = useState(() =>
    readStoredBoolean("lumen.motion-enabled", !prefersReducedMotion),
  );
  const [animationsEnabled, setAnimationsEnabled] = useState(() =>
    readStoredBoolean("lumen.animations-enabled", !prefersReducedMotion),
  );
  const toastTimer = useRef<number | null>(null);
  const gameSnapshotRef = useRef<GameLaunchSnapshot | null>(null);
  const gameOverlayOpenRef = useRef(false);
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

  function commitGameSnapshot(next: GameLaunchSnapshot | null) {
    gameSnapshotRef.current = next;
    setGameSnapshot(next);
  }

  function showGameOverlay(open: boolean) {
    gameOverlayOpenRef.current = open;
    setGameOverlayOpen(open);
  }

  const backdropArt = useMemo(() => {
    if (activeView === "downloads") return "/art/frostspine.jpg";
    if (activeView === "modpacks") return "/art/emberlands.jpg";
    if (activeView === "settings") return "/art/emberlands.jpg";
    return selectedInstance?.art ?? "/art/twilight-vale.jpg";
  }, [activeView, selectedInstance?.art]);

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
      commitGameSnapshot(snapshot);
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
        setGameEventsReady(true);

        const [storedSnapshot, storedLogs] = await Promise.all([
          getGameState(),
          getGameLogs(),
        ]);
        if (disposed) return;
        if (storedSnapshot) {
          commitGameSnapshot(storedSnapshot);
          if (isGameActiveStatus(storedSnapshot.status)) {
            showGameOverlay(true);
          }
        }
        setGameLogs((current) => mergeGameLogs(current, storedLogs));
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
    try {
      window.localStorage.setItem("lumen.motion-enabled", String(motionEnabled));
      window.localStorage.setItem(
        "lumen.animations-enabled",
        String(animationsEnabled),
      );
    } catch {
      // Preferences still apply for the current session without local storage.
    }
  }, [animationsEnabled, motionEnabled]);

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
        "1": "home",
        "2": "instances",
        "3": "downloads",
        "4": "settings",
        "5": "mods",
        "6": "modpacks",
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

  async function startGame(instance: Instance) {
    if (launchRequestPending) {
      showGameOverlay(true);
      return;
    }
    const current = gameSnapshotRef.current;
    if (current && isGameActiveStatus(current.status)) {
      showGameOverlay(true);
      return;
    }
    if (!gameEventsReady) {
      notify("启动界面仍在初始化", "请稍候再试");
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
    setLaunchRequestPending(true);

    try {
      const nextSnapshot = await launchInstanceGame(instance.id);
      commitGameSnapshot(nextSnapshot);
    } catch (error) {
      const message = getErrorMessage(error);
      const latest = gameSnapshotRef.current;
      if (!latest || !isGameTerminalStatus(latest.status)) {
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
      setLaunchRequestPending(false);
    }
  }

  async function handleDockLaunch() {
    const current = gameSnapshotRef.current;
    if (
      launchRequestPending ||
      (current && isGameActiveStatus(current.status))
    ) {
      showGameOverlay(true);
      return;
    }
    if (!selectedInstance) {
      notify("没有可启动的实例", "请先创建并选择一个本地实例");
      return;
    }
    await startGame(selectedInstance);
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
      className={`app-shell relative h-screen w-screen overflow-hidden bg-[#040a08] text-white ${
        animationsEnabled ? "" : "motion-reduce-ui"
      }`}
      data-view={activeView}
    >
      <BackgroundStage
        art={backdropArt}
        isHome={activeView === "home"}
        motionEnabled={motionEnabled}
      />

      <TitleBar
        onNotify={notify}
        account={activeAccount}
        accountStatus={accountState?.sessionStatus}
        onAccountClick={() => navigate("settings")}
      />

      <div className="relative z-20 flex h-[calc(100vh-48px)] min-h-0">
        <Sidebar activeView={activeView} onNavigate={navigate} />
        <main className="relative min-h-0 min-w-0 flex-1">
          {loading ? (
            <div className="relative z-20 grid h-full place-items-center px-8">
              <div className="launch-dialog-enter flex flex-col items-center text-center">
                <span className="relative grid size-[76px] place-items-center rounded-[25px] border border-white/12 bg-[#07100e]/68 shadow-[0_24px_55px_rgba(0,0,0,.34)] backdrop-blur-2xl">
                  <LogoMark className="size-12" />
                  <span className="absolute -inset-1.5 -z-10 rounded-[29px] border border-[#b5ff7f]/18" />
                </span>
                <div className="mt-5 flex items-center gap-2 text-[10px] font-bold tracking-[0.17em] text-[#c8fb98]/72">
                  <LoaderCircle size={13} className="animate-spin" />
                  RESTORING LOCAL INSTANCES
                </div>
                <strong className="mt-2 text-[19px] font-semibold tracking-[-0.02em] text-white">
                  正在读取本地实例
                </strong>
                <span className="mt-1.5 text-[10px] text-white/38">
                  正在恢复版本、内存与 Java 配置…
                </span>
              </div>
            </div>
          ) : loadError ? (
            <div className="relative z-20 grid h-full place-items-center px-8">
              <div className="launch-dialog-enter w-full max-w-[440px] rounded-[26px] border border-white/11 bg-[#081410]/90 p-6 text-center shadow-[0_32px_100px_rgba(0,0,0,.5)] backdrop-blur-2xl">
                <span className="mx-auto grid size-12 place-items-center rounded-[17px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 text-[#ffb2a7]">
                  <AlertTriangle size={20} />
                </span>
                <h2 className="mt-4 text-[20px] font-semibold tracking-[-0.025em] text-white">
                  无法读取本地实例
                </h2>
                <p className="mt-2 text-[10px] leading-5 text-white/44">{loadError}</p>
                <button
                  type="button"
                  onClick={() => void loadState()}
                  className="mx-auto mt-5 flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
                >
                  <RefreshCw size={14} />
                  重新读取
                </button>
              </div>
            </div>
          ) : (
            <div key={activeView} className="h-full min-h-0">
              {activeView === "home" && (
                <HomeView
                  selectedInstance={selectedInstance}
                  account={activeAccount}
                  accountStatus={accountState?.sessionStatus}
                  onExploreDownloads={() => navigate("downloads")}
                  onOpenInstances={() => navigate("instances")}
                  onOpenAccount={() => navigate("settings")}
                />
              )}
              {activeView === "instances" && (
                <InstancesView
                  instances={instances}
                  selectedId={selectedInstance?.id ?? null}
                  onSelect={(instanceId) => void handleSelect(instanceId)}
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
                  motionEnabled={motionEnabled}
                  animationsEnabled={animationsEnabled}
                  onMotionChange={setMotionEnabled}
                  onAnimationsChange={setAnimationsEnabled}
                  accountState={accountState}
                  accountLoading={accountLoading}
                  onAccountStateChange={setAccountState}
                  onNotify={notify}
                />
              )}
            </div>
          )}
        </main>
      </div>

      {!loading && !loadError && (
        <>
          <div className="dock-scrim pointer-events-none absolute inset-x-0 bottom-0 z-[35] h-[138px]" />
          <LaunchDock
            instances={instances}
            selected={selectedInstance}
            onSelect={(instanceId) => void handleSelect(instanceId)}
            onLaunch={() => void handleDockLaunch()}
            onOpenInstances={() => navigate("instances")}
            gameSnapshot={gameSnapshot}
            launchRequestPending={launchRequestPending || !gameEventsReady}
          />
        </>
      )}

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
