import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCheck,
  ChevronDown,
  CircleStop,
  Clock3,
  FolderOpen,
  Gamepad2,
  LoaderCircle,
  RotateCcw,
  TerminalSquare,
  Trash2,
  X,
  XCircle,
} from "lucide-react";
import {
  isGamePendingStatus,
  isGameTerminalStatus,
} from "../lib/gameApi";
import { formatMemory } from "../instancePresentation";
import type {
  GameLaunchSnapshot,
  GameLogEntry,
  GameStatus,
  Instance,
} from "../types";
import { LogoMark } from "./Logo";

interface LaunchOverlayProps {
  instance: Instance;
  snapshot: GameLaunchSnapshot | null;
  logs: GameLogEntry[];
  stopPending: boolean;
  onClose: () => void;
  onStop: () => void;
  onRetry: () => void;
  onOpenInstance: () => void;
}

const launchStages: Array<{
  status: GameStatus;
  label: string;
  detail: string;
}> = [
  {
    status: "validating",
    label: "校验安装与哈希",
    detail: "客户端、Libraries、Assets 与原生库",
  },
  {
    status: "preparing_java",
    label: "准备 Java Runtime",
    detail: "检测系统 Java 或安装独立运行时",
  },
  {
    status: "preparing",
    label: "解析版本与启动参数",
    detail: "版本 JSON、规则、Classpath 与 Assets",
  },
  {
    status: "starting",
    label: "启动 Java 进程",
    detail: "应用认证参数、工作目录与内存限制",
  },
  {
    status: "running",
    label: "Minecraft 运行中",
    detail: "实时捕获 stdout / stderr 与退出状态",
  },
];

const activeStageIndex: Partial<Record<GameStatus, number>> = {
  validating: 0,
  preparing_java: 1,
  preparing: 2,
  starting: 3,
  running: 4,
  stopping: 4,
};

function formatDuration(durationMs: number | null) {
  if (durationMs === null || !Number.isFinite(durationMs)) return "—";
  if (durationMs < 60_000) return `${(durationMs / 1000).toFixed(1)} 秒`;
  const totalSeconds = Math.floor(durationMs / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes} 分 ${String(seconds).padStart(2, "0")} 秒`;
}

function formatClock(timestamp: number) {
  try {
    return new Date(timestamp).toLocaleTimeString("zh-CN", {
      hour12: false,
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  } catch {
    return "--:--:--";
  }
}

function stageTitle(status: GameStatus) {
  switch (status) {
    case "validating":
      return "正在校验本地安装";
    case "preparing_java":
      return "正在准备 Java 环境";
    case "preparing":
      return "正在生成启动计划";
    case "starting":
      return "正在启动 Minecraft";
    case "running":
      return "游戏运行中";
    case "stopping":
      return "正在停止游戏";
    case "normal_exit":
      return "游戏正常退出";
    case "abnormal_exit":
      return "游戏异常退出";
    case "stopped":
      return "游戏已由用户停止";
    case "failed":
      return "启动失败";
  }
}

function stageEyebrow(status: GameStatus) {
  if (status === "running") return "LUMEN RUNTIME · RUNNING";
  if (status === "stopping") return "LUMEN RUNTIME · STOPPING";
  if (status === "normal_exit") return "LUMEN RUNTIME · EXITED";
  if (status === "abnormal_exit") return "LUMEN RUNTIME · CRASHED";
  if (status === "stopped") return "LUMEN RUNTIME · STOPPED";
  if (status === "failed") return "LUMEN RUNTIME · FAILED";
  return "LUMEN RUNTIME · PREPARING";
}

export function LaunchOverlay({
  instance,
  snapshot,
  logs,
  stopPending,
  onClose,
  onStop,
  onRetry,
  onOpenInstance,
}: LaunchOverlayProps) {
  const status = snapshot?.status ?? "validating";
  const isTerminal = isGameTerminalStatus(status);
  const isPreparing = isGamePendingStatus(status);
  const canStop =
    (status === "starting" || status === "running") && !stopPending;
  const currentStage = activeStageIndex[status];
  const [lastActiveStage, setLastActiveStage] = useState(
    currentStage ?? 0,
  );
  const [clearedJobId, setClearedJobId] = useState<string | null>(null);
  const [clearedThrough, setClearedThrough] = useState(-1);
  const [followLogs, setFollowLogs] = useState(true);
  const [now, setNow] = useState(() => Date.now());
  const logConsoleRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (currentStage !== undefined) setLastActiveStage(currentStage);
  }, [currentStage]);

  useEffect(() => {
    if (status !== "running") return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [status]);

  useEffect(() => {
    const resetJob = window.setTimeout(() => {
      setClearedThrough(-1);
      setClearedJobId(null);
      setFollowLogs(true);
    }, 0);
    return () => window.clearTimeout(resetJob);
  }, [snapshot?.jobId]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [onClose]);

  const jobLogs = useMemo(() => {
    const filtered = snapshot
      ? logs.filter((entry) => entry.jobId === snapshot.jobId)
      : logs;
    if (clearedJobId !== snapshot?.jobId) return filtered;
    return filtered.filter((entry) => entry.sequence > clearedThrough);
  }, [clearedJobId, clearedThrough, logs, snapshot]);

  useEffect(() => {
    if (!followLogs || !logConsoleRef.current) return;
    logConsoleRef.current.scrollTop = logConsoleRef.current.scrollHeight;
  }, [followLogs, jobLogs.length]);

  const progress = Math.min(
    100,
    Math.max(0, snapshot?.progress ?? (isTerminal ? 100 : 0)),
  );
  const durationMs =
    snapshot?.durationMs ??
    (snapshot?.startedAt && !isTerminal
      ? Math.max(0, now - snapshot.startedAt)
      : null);

  function stepState(index: number) {
    if (status === "normal_exit" || status === "abnormal_exit") {
      return "done" as const;
    }
    if (status === "stopped") {
      return index <= lastActiveStage ? ("done" as const) : ("waiting" as const);
    }
    if (status === "failed") {
      if (index < lastActiveStage) return "done" as const;
      if (index === lastActiveStage) return "failed" as const;
      return "waiting" as const;
    }
    const activeIndex = currentStage ?? 0;
    if (index < activeIndex) return "done" as const;
    if (index === activeIndex) {
      return status === "running" ? ("live" as const) : ("active" as const);
    }
    return "waiting" as const;
  }

  function clearVisibleLogs() {
    if (!snapshot || jobLogs.length === 0) return;
    setClearedJobId(snapshot.jobId);
    setClearedThrough(jobLogs[jobLogs.length - 1].sequence);
  }

  const statusTone =
    status === "failed" || status === "abnormal_exit"
      ? "border-[#ff9585]/18 bg-[#ff7d6c]/8 text-[#ffc0b6]"
      : status === "stopped"
        ? "border-[#ffcd86]/16 bg-[#ffbd75]/7 text-[#ffe0b7]"
        : "border-[#c8ff96]/15 bg-[#a8f57a]/[0.065] text-[#d4ffa7]";

  const resultSummary =
    status === "normal_exit"
      ? "Minecraft 进程正常结束，游戏目录与日志已安全收尾。"
      : status === "abnormal_exit"
        ? "Minecraft 以非零状态退出，请检查下方日志定位原因。"
        : status === "stopped"
          ? "游戏进程已按请求终止；本次会话不会继续运行。"
          : snapshot?.error ?? snapshot?.message ?? "启动未能完成。";

  return (
    <div
      className="launch-overlay fixed inset-0 z-[80] grid place-items-center px-5 py-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="launch-dialog-title"
      data-game-status={status}
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="收起启动窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/78 backdrop-blur-[12px]"
        onClick={onClose}
      />

      <div className="launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[860px] flex-col overflow-hidden rounded-[30px] border border-white/13 bg-[#081410]/96 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative h-[148px] shrink-0 overflow-hidden">
          <img
            src={instance.art}
            alt=""
            className="absolute inset-0 size-full scale-[1.04] object-cover"
          />
          <div className="absolute inset-0 bg-gradient-to-r from-[#07110e]/94 via-[#07110e]/64 to-[#07110e]/18" />
          <div className="absolute inset-0 bg-gradient-to-t from-[#081410] via-transparent to-black/42" />

          <button
            type="button"
            aria-label="收起启动窗口"
            onClick={onClose}
            className="absolute top-5 right-5 z-10 grid size-9 place-items-center rounded-full border border-white/12 bg-black/28 text-white/68 backdrop-blur-xl transition hover:bg-white/12 hover:text-white"
          >
            <X size={16} strokeWidth={1.8} />
          </button>

          <div className="absolute inset-x-0 bottom-0 flex items-end justify-between gap-6 px-6 pb-5">
            <div className="flex items-center gap-4">
              <span
                className={`relative grid size-[54px] shrink-0 place-items-center rounded-[18px] border bg-[#07100e]/68 shadow-[0_18px_38px_rgba(0,0,0,.35)] backdrop-blur-xl ${
                  status === "failed" || status === "abnormal_exit"
                    ? "border-[#ff9585]/24 text-[#ffb0a5]"
                    : "border-white/12 text-white"
                }`}
              >
                {status === "failed" || status === "abnormal_exit" ? (
                  <AlertTriangle size={24} strokeWidth={1.8} />
                ) : (
                  <LogoMark className="size-10" />
                )}
                {(isPreparing || status === "running") && (
                  <span className="absolute -inset-1 -z-10 animate-pulse rounded-[21px] border border-[#b5ff7f]/26" />
                )}
              </span>
              <div>
                <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.17em] text-[#c8fb98]/78">
                  <span
                    className={`size-1.5 rounded-full ${
                      status === "failed" || status === "abnormal_exit"
                        ? "bg-[#ff8f80] shadow-[0_0_10px_#ff8f80]"
                        : status === "stopped" || status === "stopping"
                          ? "bg-[#ffd08d] shadow-[0_0_10px_#ffd08d]"
                          : "bg-[#b8ff7f] shadow-[0_0_10px_#b8ff7f]"
                    }`}
                  />
                  {stageEyebrow(status)}
                </div>
                <h2
                  id="launch-dialog-title"
                  className="mt-2 text-[24px] leading-tight font-semibold tracking-[-0.03em] text-white"
                >
                  {stageTitle(status)}
                </h2>
                <p className="mt-1.5 max-w-[520px] truncate text-[10px] text-white/46">
                  {snapshot?.message ||
                    `正在连接实例「${instance.name}」的本地运行环境…`}
                </p>
              </div>
            </div>

            <div className="hidden shrink-0 text-right sm:block">
              <span className="font-display text-[34px] leading-none font-[650] tracking-[-0.05em] text-white/92">
                {Math.round(progress)}
                <small className="ml-0.5 text-[13px] font-semibold text-white/38">%</small>
              </span>
              <span className="mt-1.5 block text-[8px] font-bold tracking-[0.12em] text-white/30">
                MINECRAFT {snapshot?.versionId ?? instance.minecraftVersion}
              </span>
            </div>
          </div>
        </div>

        <div className="view-scroll min-h-0 flex-1 overflow-y-auto px-6 pt-4 pb-5">
          <div className="flex items-center gap-3">
            <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-white/[0.075]">
              <div
                className={`launch-progress h-full rounded-full ${
                  status === "failed" || status === "abnormal_exit"
                    ? "bg-gradient-to-r from-[#ff8778] to-[#ffbe90]"
                    : status === "stopped"
                      ? "bg-gradient-to-r from-[#e2bd78] to-[#ffe3a6]"
                      : "bg-gradient-to-r from-[#7fdc83] via-[#b7ff7f] to-[#d9ff9e]"
                }`}
                style={{ width: `${progress}%` }}
              />
            </div>
            <span className="w-[170px] text-right text-[9px] font-semibold tracking-[0.06em] text-white/42">
              {snapshot?.pid ? `PID ${snapshot.pid} · ` : ""}
              {formatDuration(durationMs)}
            </span>
          </div>

          {isTerminal && (
            <div
              className={`launch-result-enter mt-3 flex items-start gap-3 rounded-[17px] border px-4 py-3 ${statusTone}`}
            >
              <span className="mt-0.5 grid size-8 shrink-0 place-items-center rounded-[11px] bg-white/[0.07]">
                {status === "normal_exit" ? (
                  <CheckCheck size={16} />
                ) : status === "stopped" ? (
                  <CircleStop size={15} />
                ) : (
                  <XCircle size={16} />
                )}
              </span>
              <div className="min-w-0 flex-1">
                <strong className="block text-[11px] font-semibold">
                  {stageTitle(status)}
                </strong>
                <p className="mt-0.5 text-[9px] leading-4 break-words opacity-75">
                  {resultSummary}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-3 text-[9px] opacity-70">
                <span className="flex items-center gap-1">
                  <Clock3 size={11} />
                  {formatDuration(snapshot?.durationMs ?? null)}
                </span>
                <span>退出码 {snapshot?.exitCode ?? "—"}</span>
              </div>
            </div>
          )}

          <div className="mt-4 grid gap-4 md:grid-cols-[270px_minmax(0,1fr)]">
            <div className="grid content-start gap-1.5">
              {launchStages.map((stage, index) => {
                const state = stepState(index);
                return (
                  <div
                    key={stage.status}
                    className={`flex items-center gap-3 rounded-[14px] border px-3 py-2 transition duration-300 ${
                      state === "active"
                        ? "border-white/11 bg-white/[0.055]"
                        : state === "live"
                          ? "border-[#c5ff91]/14 bg-[#a8f57a]/[0.045]"
                          : state === "failed"
                            ? "border-[#ff9585]/16 bg-[#ff7d6c]/[0.055]"
                            : state === "done"
                              ? "border-transparent bg-transparent"
                              : "border-transparent bg-transparent opacity-34"
                    }`}
                  >
                    <span
                      className={`grid size-7 shrink-0 place-items-center rounded-[10px] ${
                        state === "failed"
                          ? "bg-[#ff7d6c]/12 text-[#ffb2a7]"
                          : state === "live"
                            ? "bg-[#b7ff7f]/13 text-[#ceff9d]"
                            : state === "done"
                              ? "bg-[#b7ff7f]/13 text-[#ceff9d]"
                              : state === "active"
                                ? "bg-white/[0.07] text-white/82"
                                : "bg-white/[0.035] text-white/34"
                      }`}
                    >
                      {state === "done" ? (
                        <Check size={14} strokeWidth={2.4} />
                      ) : state === "failed" ? (
                        <X size={14} strokeWidth={2.4} />
                      ) : state === "live" ? (
                        <Gamepad2 size={14} strokeWidth={2} className="animate-pulse" />
                      ) : state === "active" ? (
                        <LoaderCircle size={14} className="animate-spin" />
                      ) : (
                        <span className="size-1.5 rounded-full bg-current" />
                      )}
                    </span>
                    <span className="min-w-0 flex-1">
                      <strong className="block truncate text-[10px] font-semibold text-white/82">
                        {stage.label}
                      </strong>
                      <span className="mt-0.5 block truncate text-[8px] text-white/34">
                        {stage.detail}
                      </span>
                    </span>
                    <span className="text-[7px] font-bold tracking-[0.08em] text-white/28">
                      {state === "done"
                        ? "完成"
                        : state === "live"
                          ? "运行中"
                          : state === "active"
                            ? "进行中"
                            : state === "failed"
                              ? "失败"
                              : "等待"}
                    </span>
                  </div>
                );
              })}

              <div className="mt-1 flex items-center justify-between rounded-[13px] border border-white/[0.06] bg-black/16 px-3 py-2 text-[8px] text-white/34">
                <span>{instance.name}</span>
                <span>
                  {formatMemory(instance.memoryMb)} · MC {snapshot?.versionId ?? instance.minecraftVersion}
                </span>
              </div>
            </div>

            <div className="flex min-w-0 flex-col overflow-hidden rounded-[18px] border border-white/9 bg-[#030c09]/76 shadow-[inset_0_1px_0_rgba(255,255,255,.04)]">
              <div className="flex h-10 shrink-0 items-center justify-between border-b border-white/[0.065] px-3.5">
                <span className="flex items-center gap-2 text-[8px] font-bold tracking-[0.13em] text-white/46">
                  <TerminalSquare size={13} className="text-[#c9ff99]" />
                  LIVE PROCESS LOG
                </span>
                <div className="flex items-center gap-2">
                  <span className="font-mono text-[8px] text-white/28">{jobLogs.length} 行</span>
                  <button
                    type="button"
                    aria-label="清空当前日志显示"
                    title="仅清空当前显示"
                    disabled={jobLogs.length === 0}
                    onClick={clearVisibleLogs}
                    className="grid size-7 place-items-center rounded-[9px] border border-white/7 text-white/32 transition hover:bg-white/[0.07] hover:text-white/72 disabled:opacity-25"
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>

              <div
                ref={logConsoleRef}
                role="log"
                aria-label="Minecraft 实时日志"
                aria-live="polite"
                onScroll={(event) => {
                  const target = event.currentTarget;
                  const nearBottom =
                    target.scrollHeight - target.scrollTop - target.clientHeight < 28;
                  setFollowLogs(nearBottom);
                }}
                className="game-log-console view-scroll h-[245px] overflow-y-auto px-3.5 py-3 font-mono text-[9px] leading-[1.65]"
              >
                {jobLogs.length === 0 ? (
                  <div className="flex h-full flex-col items-center justify-center gap-2 text-center text-white/25">
                    <TerminalSquare size={20} strokeWidth={1.4} />
                    <span className="max-w-[250px] text-[9px] leading-4">
                      {isPreparing
                        ? "后端正在准备运行环境，Java 进程启动后日志会实时显示在这里。"
                        : isTerminal
                          ? "本次进程没有产生标准输出日志。"
                          : "等待 Minecraft 输出日志…"}
                    </span>
                  </div>
                ) : (
                  jobLogs.map((entry) => {
                    const stream = entry.stream.toLowerCase();
                    return (
                      <div
                        key={`${entry.jobId}:${entry.sequence}`}
                        className={`flex gap-2 whitespace-pre-wrap break-words ${
                          stream === "stderr"
                            ? "text-[#ffb7ad]"
                            : stream === "launcher"
                              ? "text-[#c9fb98]"
                              : "text-[#c8d9cd]"
                        }`}
                      >
                        <span className="shrink-0 text-white/22">
                          {formatClock(entry.timestamp)}
                        </span>
                        <span
                          className={`mt-[2px] h-[11px] w-[30px] shrink-0 rounded-[4px] text-center text-[7px] leading-[11px] font-bold tracking-[0.04em] ${
                            stream === "stderr"
                              ? "bg-[#ff7d6c]/14 text-[#ffb7ad]"
                              : stream === "launcher"
                                ? "bg-[#a8f57a]/12 text-[#d0ffa0]"
                                : "bg-white/[0.06] text-white/36"
                          }`}
                        >
                          {stream === "stderr"
                            ? "ERR"
                            : stream === "launcher"
                              ? "LUMEN"
                              : "OUT"}
                        </span>
                        <span className="min-w-0 flex-1">{entry.line}</span>
                      </div>
                    );
                  })
                )}
              </div>

              <div className="flex h-8 shrink-0 items-center justify-between border-t border-white/[0.055] px-3.5 text-[8px] text-white/26">
                <span>日志仅保存在当前会话并自动隐藏认证凭据</span>
                {!followLogs && jobLogs.length > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      setFollowLogs(true);
                      if (logConsoleRef.current) {
                        logConsoleRef.current.scrollTop =
                          logConsoleRef.current.scrollHeight;
                      }
                    }}
                    className="flex items-center gap-1 text-[#c9fb98] transition hover:text-white"
                  >
                    跟随最新日志
                    <ChevronDown size={10} />
                  </button>
                )}
              </div>
            </div>
          </div>

          <div className="mt-4 flex items-center justify-between gap-3 border-t border-white/[0.07] pt-4">
            <div className="flex items-center gap-2 text-[8px] leading-4 text-white/28">
              <span
                className={`size-1.5 shrink-0 rounded-full ${
                  isTerminal
                    ? "bg-white/24"
                    : "bg-[#b8ff7f] shadow-[0_0_8px_#b8ff7f]"
                }`}
              />
              {status === "running"
                ? "关闭此窗口不会结束游戏进程"
                : status === "stopping"
                  ? "等待 Java 进程完成退出收尾…"
                  : isPreparing
                    ? "启动过程在 Rust 后台执行，不会阻塞界面"
                    : "本会话进程已结束，可查看日志或重新启动"}
            </div>

            {isTerminal ? (
              <div className="flex shrink-0 items-center gap-2.5">
                <button
                  type="button"
                  onClick={onOpenInstance}
                  className="flex h-10 items-center gap-2 rounded-[13px] border border-white/10 bg-white/[0.035] px-4 text-[10px] font-semibold text-white/62 transition hover:bg-white/[0.075] hover:text-white"
                >
                  <FolderOpen size={13} />
                  查看实例
                </button>
                <button
                  type="button"
                  onClick={onClose}
                  className="h-10 rounded-[13px] border border-white/10 bg-white/[0.035] px-4 text-[10px] font-semibold text-white/62 transition hover:bg-white/[0.075] hover:text-white"
                >
                  返回大厅
                </button>
                <button
                  type="button"
                  onClick={onRetry}
                  className="flex h-10 items-center gap-2 rounded-[13px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] shadow-[0_10px_26px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98]"
                >
                  <RotateCcw size={13} />
                  再次启动
                </button>
              </div>
            ) : (
              <div className="flex shrink-0 items-center gap-2.5">
                <button
                  type="button"
                  onClick={onClose}
                  className="h-10 rounded-[13px] border border-white/10 bg-white/[0.035] px-4 text-[10px] font-semibold text-white/62 transition hover:bg-white/[0.075] hover:text-white"
                >
                  {status === "running" ? "收起窗口" : "后台查看"}
                </button>
                {(status === "starting" || status === "running") && (
                  <button
                    type="button"
                    onClick={onStop}
                    disabled={!canStop}
                    className="flex h-10 min-w-[112px] items-center justify-center gap-2 rounded-[13px] border border-[#ff9585]/22 bg-[#ff7d6c]/11 px-4 text-[10px] font-bold text-[#ffc1b8] transition hover:bg-[#ff7d6c]/18 hover:text-white disabled:cursor-wait disabled:opacity-55"
                  >
                    {stopPending ? (
                      <LoaderCircle size={13} className="animate-spin" />
                    ) : (
                      <CircleStop size={14} />
                    )}
                    {stopPending ? "正在停止…" : "停止游戏"}
                  </button>
                )}
                {status === "stopping" && (
                  <button
                    type="button"
                    disabled
                    className="flex h-10 min-w-[112px] items-center justify-center gap-2 rounded-[13px] border border-[#ff9585]/16 bg-[#ff7d6c]/8 px-4 text-[10px] font-bold text-[#ffc1b8]/62"
                  >
                    <LoaderCircle size={13} className="animate-spin" />
                    正在停止…
                  </button>
                )}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
