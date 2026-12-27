import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCheck,
  ChevronDown,
  CircleStop,
  Clock3,
  Copy,
  FileText,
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
  openGameArtifact,
} from "../lib/gameApi";
import { formatMemory } from "../instancePresentation";
import type {
  GameArtifactKind,
  GameLaunchSnapshot,
  GameLogEntry,
  GameStatus,
  Instance,
} from "../types";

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

async function writeClipboard(text: string) {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const textarea = document.createElement("textarea");
  textarea.value = text;
  textarea.style.position = "fixed";
  textarea.style.opacity = "0";
  document.body.appendChild(textarea);
  textarea.select();
  const copied = document.execCommand("copy");
  textarea.remove();
  if (!copied) throw new Error("系统剪贴板不可用");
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
  const [copiedJobId, setCopiedJobId] = useState<string | null>(null);
  const [artifactError, setArtifactError] = useState<string | null>(null);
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
      setCopiedJobId(null);
      setArtifactError(null);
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

  async function copyLogs() {
    if (jobLogs.length === 0) return;
    const text = jobLogs
      .map(
        (entry) =>
          `${new Date(entry.timestamp).toISOString()} [${entry.stream}] ${entry.line}`,
      )
      .join("\n");
    try {
      await writeClipboard(text);
      setArtifactError(null);
      setCopiedJobId(snapshot?.jobId ?? null);
      window.setTimeout(() => setCopiedJobId(null), 1600);
    } catch (error) {
      setArtifactError(
        error instanceof Error ? error.message : "复制日志失败，请稍后重试",
      );
    }
  }

  async function openArtifact(kind: GameArtifactKind) {
    try {
      await openGameArtifact(kind);
      setArtifactError(null);
    } catch (error) {
      setArtifactError(
        typeof error === "string" ? error : "无法打开诊断文件，请稍后重试",
      );
    }
  }

  const isFailure = status === "failed" || status === "abnormal_exit";
  const isStopped = status === "stopped" || status === "stopping";
  const statusBorder = isFailure
    ? "border-danger"
    : isStopped
      ? "border-warning"
      : status === "normal_exit"
        ? "border-success"
        : "border-border";
  const statusText = isFailure
    ? "text-danger"
    : isStopped
      ? "text-warning"
      : status === "normal_exit"
        ? "text-success"
        : "text-primary";
  const progressTone = isFailure
    ? "var(--danger)"
    : isStopped
      ? "var(--warning)"
      : status === "normal_exit"
        ? "var(--success)"
        : "var(--action-background)";
  const resultSummary =
    status === "normal_exit"
      ? "Minecraft 已正常退出。"
      : status === "abnormal_exit"
        ? "Minecraft 异常退出，请查看日志。"
        : status === "stopped"
          ? "游戏进程已停止。"
          : snapshot?.error ?? snapshot?.message ?? "启动未完成。";
  const diagnosis = snapshot?.diagnosis ?? null;

  return (
    <div
      className="modal-backdrop launch-overlay"
      style={{ zIndex: 80 }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="launch-dialog-title"
      data-game-status={status}
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="收起启动窗口"
        className="absolute inset-0 cursor-default"
        onClick={onClose}
      />

      <div
        className="modal-panel launch-dialog-enter flex flex-col"
        style={{ width: "min(100%, 900px)", maxHeight: "calc(100vh - 32px)" }}
      >
        <header className="modal-header shrink-0 items-start">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span
                className={`status-dot ${
                  isFailure
                    ? "status-dot-danger"
                    : isStopped
                      ? "status-dot-warning"
                      : status === "normal_exit"
                        ? "status-dot-success"
                        : ""
                }`}
              />
              <h2
                id="launch-dialog-title"
                className="text-[23px] leading-tight font-semibold text-primary"
              >
                {stageTitle(status)}
              </h2>
            </div>
            <p className="subtitle truncate" style={{ marginTop: 4 }}>
              {snapshot?.message || `准备启动「${instance.name}」`}
            </p>
            <p className="meta mt-1 truncate">
              {instance.name} · Minecraft{" "}
              {snapshot?.versionId ?? instance.minecraftVersion} ·{" "}
              {formatMemory(instance.memoryMb)}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-3">
            <div className="text-right">
              <span className="font-code text-[24px] leading-none font-semibold text-primary">
                {Math.round(progress)}%
              </span>
              <span className="meta mt-1 block">启动进度</span>
            </div>
            <button
              type="button"
              aria-label="收起启动窗口"
              onClick={onClose}
              className="icon-button"
            >
              <X size={16} strokeWidth={1.8} />
            </button>
          </div>
        </header>

        <div className="modal-body page-scroll min-h-0 flex-1">
          <div className="flex items-center gap-3">
            <div
              className="progress flex-1"
              role="progressbar"
              aria-label="启动进度"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(progress)}
            >
              <div
                className="progress-bar launch-progress"
                style={{ width: `${progress}%`, background: progressTone }}
              />
            </div>
            <span className="meta w-[170px] text-right font-code">
              {snapshot?.pid ? `PID ${snapshot.pid} · ` : ""}
              {formatDuration(durationMs)}
            </span>
          </div>

          {isTerminal && (
            <div
              className={`launch-result-enter mt-4 flex flex-wrap items-start gap-3 rounded-[var(--radius-medium)] border bg-surface p-4 ${statusBorder}`}
            >
              <span
                className={`mt-0.5 grid size-8 shrink-0 place-items-center rounded-[var(--radius-small)] bg-sunken ${statusText}`}
              >
                {status === "normal_exit" ? (
                  <CheckCheck size={16} />
                ) : status === "stopped" ? (
                  <CircleStop size={15} />
                ) : isFailure ? (
                  <AlertTriangle size={16} />
                ) : (
                  <XCircle size={16} />
                )}
              </span>
              <div className="min-w-0 flex-1">
                <strong className={`block text-[14px] font-semibold ${statusText}`}>
                  {diagnosis?.title ?? stageTitle(status)}
                </strong>
                <p className="mt-1 text-[13px] leading-5 break-words text-secondary">
                  {diagnosis?.summary ?? resultSummary}
                </p>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  {jobLogs.length > 0 && (
                    <button
                      type="button"
                      onClick={() => void copyLogs()}
                      className="button"
                      style={{ minHeight: 30, padding: "0 10px", fontSize: 12 }}
                    >
                      {copiedJobId === snapshot?.jobId ? (
                        <Check size={13} />
                      ) : (
                        <Copy size={13} />
                      )}
                      {copiedJobId === snapshot?.jobId ? "已复制" : "复制日志"}
                    </button>
                  )}
                  {snapshot?.sessionLogPath && (
                    <button
                      type="button"
                      onClick={() => void openArtifact("log")}
                      className="button"
                      style={{ minHeight: 30, padding: "0 10px", fontSize: 12 }}
                    >
                      <FileText size={13} />
                      打开日志
                    </button>
                  )}
                  {diagnosis?.archivePath && (
                    <button
                      type="button"
                      onClick={() => void openArtifact("diagnostic")}
                      className="button"
                      style={{ minHeight: 30, padding: "0 10px", fontSize: 12 }}
                    >
                      <FolderOpen size={13} />
                      诊断目录
                    </button>
                  )}
                  {diagnosis?.crashReportPath && (
                    <button
                      type="button"
                      onClick={() => void openArtifact("crash_report")}
                      className="button button-danger"
                      style={{ minHeight: 30, padding: "0 10px", fontSize: 12 }}
                    >
                      <FileText size={13} />
                      崩溃报告
                    </button>
                  )}
                </div>
                {artifactError && (
                  <p className="field-error">
                    {artifactError}
                  </p>
                )}
              </div>
              <div className="meta flex shrink-0 flex-wrap items-center gap-3 font-code">
                <span className="flex items-center gap-1">
                  <Clock3 size={13} />
                  {formatDuration(snapshot?.durationMs ?? null)}
                </span>
                <span>退出码 {snapshot?.exitCode ?? "—"}</span>
              </div>
            </div>
          )}

          <div className="mt-4 grid gap-4 md:grid-cols-[270px_minmax(0,1fr)]">
            <div className="grid content-start gap-2">
              {launchStages.map((stage, index) => {
                const state = stepState(index);
                return (
                  <div
                    key={stage.status}
                    className={`flex items-center gap-3 rounded-[var(--radius-small)] border px-3 py-2 ${
                      state === "active"
                        ? "border-border bg-[var(--hover)]"
                        : state === "live"
                          ? "border-success bg-[var(--hover)]"
                          : state === "failed"
                            ? "border-danger bg-[var(--hover)]"
                            : state === "done"
                              ? "border-transparent bg-transparent"
                              : "border-transparent bg-transparent opacity-55"
                    }`}
                  >
                    <span
                      className={`grid size-7 shrink-0 place-items-center rounded-[var(--radius-small)] border ${
                        state === "failed"
                          ? "border-danger bg-surface text-danger"
                          : state === "live" || state === "done"
                            ? "border-border bg-surface text-success"
                              : state === "active"
                              ? "border-border bg-surface text-primary"
                              : "border-border bg-sunken text-tertiary"
                      }`}
                    >
                      {state === "done" ? (
                        <Check size={14} strokeWidth={2.4} />
                      ) : state === "failed" ? (
                        <X size={14} strokeWidth={2.4} />
                      ) : state === "live" ? (
                        <Gamepad2 size={14} strokeWidth={2} />
                      ) : state === "active" ? (
                        <LoaderCircle size={14} className="animate-spin" />
                      ) : (
                        <span className="size-1.5 rounded-full bg-current" />
                      )}
                    </span>
                    <span className="min-w-0 flex-1">
                      <strong className="block truncate text-[13px] font-semibold text-primary">
                        {stage.label}
                      </strong>
                      <span className="mt-0.5 block truncate text-xs text-tertiary">
                        {stage.detail}
                      </span>
                    </span>
                    <span
                      className={`shrink-0 text-xs font-medium ${
                        state === "failed"
                          ? "text-danger"
                          : state === "live"
                            ? "text-success"
                            : state === "done"
                              ? "text-success"
                              : state === "active"
                                ? "text-secondary"
                                : "text-tertiary"
                      }`}
                    >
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

              <div className="mt-1 flex min-w-0 items-center justify-between gap-3 rounded-[var(--radius-small)] border border-border bg-sunken px-3 py-2 text-xs text-secondary">
                <span className="truncate font-medium text-primary">
                  {instance.name}
                </span>
                <span className="shrink-0 font-code">
                  {formatMemory(instance.memoryMb)} · MC {snapshot?.versionId ?? instance.minecraftVersion}
                </span>
              </div>
            </div>

            <div className="card flex min-w-0 flex-col overflow-hidden">
              <div className="flex h-11 shrink-0 items-center justify-between gap-3 border-b border-border px-4">
                <span className="flex items-center gap-2 text-[13px] font-semibold text-primary">
                  <TerminalSquare size={15} className="text-secondary" />
                  进程日志
                </span>
                <div className="flex items-center gap-2">
                  <span className="font-code text-xs text-tertiary">
                    {jobLogs.length} 行
                  </span>
                  <button
                    type="button"
                    aria-label="清空当前日志显示"
                    title="仅清空当前显示"
                    disabled={jobLogs.length === 0}
                    onClick={clearVisibleLogs}
                    className="icon-button"
                    style={{ width: 32, height: 32 }}
                  >
                    <Trash2 size={14} />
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
                className="game-log-console view-scroll h-[280px] overflow-y-auto bg-sunken p-3 font-code text-[12px] leading-[1.7]"
              >
                {jobLogs.length === 0 ? (
                  <div className="empty-state h-full gap-2 p-4 text-tertiary">
                    <TerminalSquare size={22} strokeWidth={1.5} />
                    <span className="max-w-[280px] text-[12px] leading-5">
                      {isPreparing
                        ? "正在准备运行环境，Java 进程启动后将在此显示日志。"
                        : isTerminal
                          ? "本次进程未产生标准输出日志。"
                          : "等待 Minecraft 输出日志…"}
                    </span>
                  </div>
                ) : (
                  jobLogs.map((entry) => {
                    const stream = entry.stream.toLowerCase();
                    return (
                      <div
                        key={`${entry.jobId}:${entry.sequence}`}
                        className={`flex items-start gap-2 whitespace-pre-wrap break-words ${
                          stream === "stderr"
                            ? "text-danger"
                            : stream === "launcher"
                              ? "text-primary"
                              : "text-secondary"
                        }`}
                      >
                        <span className="shrink-0 text-tertiary">
                          {formatClock(entry.timestamp)}
                        </span>
                        <span
                          className={`badge shrink-0 font-code ${
                            stream === "stderr" ? "badge-danger" : ""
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

              <div className="flex min-h-10 shrink-0 flex-wrap items-center justify-between gap-2 border-t border-border px-4 py-2 text-xs text-tertiary">
                <span>会话日志已保存，认证凭据已隐藏</span>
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
                    className="button button-ghost"
                    style={{ minHeight: 28, padding: "0 8px", fontSize: 12 }}
                  >
                    跟随最新日志
                    <ChevronDown size={12} />
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>

        <footer className="modal-footer shrink-0">
          <div className="flex w-full flex-wrap items-center justify-between gap-3">
            <div className="flex min-w-0 items-center gap-2 text-xs leading-5 text-secondary">
              <span
                className={`status-dot ${
                  status === "running" || status === "normal_exit"
                    ? "status-dot-success"
                    : isFailure
                      ? "status-dot-danger"
                      : isStopped
                        ? "status-dot-warning"
                        : ""
                }`}
              />
              <span>
                {status === "running"
                  ? "关闭窗口不会停止游戏进程"
                  : status === "stopping"
                    ? "正在等待 Java 进程退出"
                    : isPreparing
                      ? "启动在后台执行，可收起窗口"
                      : "进程已结束，可查看日志或再次启动"}
              </span>
            </div>

            {isTerminal ? (
              <div className="flex shrink-0 flex-wrap items-center gap-2">
                <button
                  type="button"
                  onClick={onOpenInstance}
                  className="button"
                >
                  <FolderOpen size={14} />
                  查看实例
                </button>
                <button type="button" onClick={onClose} className="button">
                  返回大厅
                </button>
                <button
                  type="button"
                  onClick={onRetry}
                  className="button button-primary"
                >
                  <RotateCcw size={14} />
                  再次启动
                </button>
              </div>
            ) : (
              <div className="flex shrink-0 flex-wrap items-center gap-2">
                <button type="button" onClick={onClose} className="button">
                  {status === "running" ? "收起窗口" : "后台查看"}
                </button>
                {(status === "starting" || status === "running") && (
                  <button
                    type="button"
                    onClick={onStop}
                    disabled={!canStop}
                    className="button button-danger min-w-[112px]"
                  >
                    {stopPending ? (
                      <LoaderCircle size={14} className="animate-spin" />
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
                    className="button button-danger min-w-[112px]"
                  >
                    <LoaderCircle size={14} className="animate-spin" />
                    正在停止…
                  </button>
                )}
              </div>
            )}
          </div>
        </footer>
      </div>
    </div>
  );
}
