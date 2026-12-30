import {
  CheckCircle2,
  Coffee,
  Download,
  FolderOpen,
  LoaderCircle,
  RefreshCw,
  ShieldCheck,
  Trash2,
  X,
  XCircle,
} from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useRef, useState } from "react";
import { getErrorMessage } from "../lib/instanceApi";
import {
  addLocalJavaRuntime,
  cancelJavaRuntimeInstall,
  getJavaRuntimeJob,
  getJavaRuntimes,
  listenJavaInstallProgress,
  removeJavaRuntime,
  startJavaRuntimeInstall,
} from "../lib/javaApi";
import type { JavaInstallJob, ManagedInstance, ManagedJava } from "../types";

interface JavaRuntimePanelProps {
  instances: ManagedInstance[];
  onNotify: (message: string, detail?: string) => void;
}

const DOWNLOADABLE_MAJORS = [8, 17, 21, 25] as const;

function isTauriRuntime() {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function normalizePath(value: string) {
  return value.trim().replace(/\\/g, "/").replace(/\/+/g, "/").toLowerCase();
}

function displayPath(value: string) {
  return value
    .replace(/^\\\\\?\\UNC\\/i, "\\\\")
    .replace(/^\\\\\?\\/i, "");
}

function runtimeRoot(executable: string) {
  return normalizePath(executable).replace(/\/bin\/java(?:w)?\.exe$/, "");
}

function instancesUsing(runtime: ManagedJava, instances: ManagedInstance[]) {
  const executable = normalizePath(runtime.executable);
  const root = runtimeRoot(runtime.executable);
  return instances.filter((instance) => {
    const javaPath = normalizePath(instance.javaPath);
    return (
      javaPath.length > 0 &&
      (javaPath === executable ||
        javaPath === root ||
        javaPath.startsWith(`${root}/`))
    );
  });
}

function sourceLabel(runtime: ManagedJava) {
  if (runtime.source === "system") return "系统 Java";
  if (runtime.source === "local") return "本地 Java";
  if (runtime.source === "custom") return "实例指定";
  if (runtime.provider === "mojang") return "LUMEN · Mojang 官方";
  if (runtime.provider === "adoptium") return "LUMEN · Temurin";
  return "LUMEN 托管";
}

function isJobActive(job: JavaInstallJob) {
  return !["completed", "ready", "cancelled", "failed"].includes(job.stage);
}

function formatMegabytes(bytes: number) {
  if (bytes <= 0) return "0 MB";
  return `${(bytes / 1_048_576).toFixed(1)} MB`;
}

export function JavaRuntimePanel({
  instances,
  onNotify,
}: JavaRuntimePanelProps) {
  const desktop = isTauriRuntime();
  const [runtimes, setRuntimes] = useState<ManagedJava[]>([]);
  const [job, setJob] = useState<JavaInstallJob | null>(null);
  const [loading, setLoading] = useState(desktop);
  const [detecting, setDetecting] = useState(false);
  const [busyExecutable, setBusyExecutable] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const handledCompletionsRef = useRef(new Set<string>());

  function acceptJob(nextJob: JavaInstallJob) {
    setJob((current) => {
      if (
        current &&
        current.jobId !== nextJob.jobId &&
        current.updatedAt >= nextJob.updatedAt
      ) {
        return current;
      }
      if (
        current?.jobId === nextJob.jobId &&
        current.updatedAt > nextJob.updatedAt
      ) {
        return current;
      }
      return nextJob;
    });
  }

  function handleIncomingJob(nextJob: JavaInstallJob) {
    acceptJob(nextJob);
    if (
      (nextJob.stage === "completed" || nextJob.stage === "ready") &&
      !handledCompletionsRef.current.has(nextJob.jobId)
    ) {
      handledCompletionsRef.current.add(nextJob.jobId);
      void refreshRuntimes();
      onNotify(
        "Java Runtime 安装完成",
        `Java ${nextJob.majorVersion} 已通过验证，可用于实例启动`,
      );
    }
  }

  async function refreshRuntimes(showFeedback = false) {
    if (!desktop) return;
    setDetecting(true);
    setError(null);
    try {
      const next = await getJavaRuntimes();
      setRuntimes(next);
      if (showFeedback) {
        onNotify(
          "Java 环境检测完成",
          `发现 ${next.filter((runtime) => runtime.available).length} 个可用 Runtime`,
        );
      }
    } catch (refreshError) {
      const message = getErrorMessage(refreshError);
      setError(message);
      if (showFeedback) onNotify("Java 环境检测失败", message);
    } finally {
      setDetecting(false);
      setLoading(false);
    }
  }

  useEffect(() => {
    if (!desktop) {
      setLoading(false);
      return;
    }

    let active = true;
    let unlisten: (() => void) | null = null;
    void listenJavaInstallProgress((nextJob) => {
      if (active) handleIncomingJob(nextJob);
    })
      .then((dispose) => {
        if (active) {
          unlisten = dispose;
        } else {
          dispose();
        }
      })
      .catch(() => {});
    void Promise.all([getJavaRuntimes(), getJavaRuntimeJob()])
      .then(([nextRuntimes, activeJob]) => {
        if (!active) return;
        setRuntimes(nextRuntimes);
        if (activeJob) {
          if (activeJob.stage === "completed" || activeJob.stage === "ready") {
            handledCompletionsRef.current.add(activeJob.jobId);
          }
          acceptJob(activeJob);
        }
      })
      .catch((loadError) => {
        if (active) setError(getErrorMessage(loadError));
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [desktop]);

  async function handleAddLocalJava() {
    if (!desktop) return;
    try {
      const selected = await openDialog({
        title: "选择本地 Java 可执行文件",
        multiple: false,
        directory: false,
        filters: [{ name: "Java Runtime", extensions: ["exe"] }],
      });
      if (typeof selected !== "string") return;
      setBusyExecutable("add");
      setError(null);
      const runtime = await addLocalJavaRuntime(selected);
      await refreshRuntimes();
      onNotify(
        "已添加本地 Java",
        `Java ${runtime.majorVersion} · ${runtime.version}`,
      );
    } catch (addError) {
      const message = getErrorMessage(addError);
      setError(message);
      onNotify("无法添加本地 Java", message);
    } finally {
      setBusyExecutable(null);
    }
  }

  async function handleRemoveRuntime(runtime: ManagedJava) {
    if (!desktop || busyExecutable) return;
    if (
      job &&
      isJobActive(job) &&
      job.majorVersion === runtime.majorVersion
    ) {
      onNotify(
        `Java ${runtime.majorVersion} 正在安装`,
        "请等待安装结束或先取消当前任务，再删除同版本 Runtime",
      );
      return;
    }
    const references = instancesUsing(runtime, instances);
    if (references.length > 0) {
      onNotify(
        "Java Runtime 正在被实例使用",
        references.map((instance) => instance.name).join("、"),
      );
      return;
    }
    const confirmed = window.confirm(
      runtime.managed
        ? `删除由 LUMEN 管理的 Java ${runtime.majorVersion} Runtime？\n该运行时文件会从磁盘移除。`
        : `从 LUMEN 列表移除此本地 Java 记录？\n不会删除磁盘上的 Java 文件。`,
    );
    if (!confirmed) return;

    setBusyExecutable(runtime.executable);
    setError(null);
    try {
      const next = await removeJavaRuntime(runtime.executable);
      setRuntimes(next);
      onNotify(
        runtime.managed ? "已删除 LUMEN Runtime" : "已移除本地 Java 记录",
        runtime.managed
          ? `Java ${runtime.majorVersion} 已从管理目录移除`
          : "原始 Java 安装未受影响",
      );
    } catch (removeError) {
      const message = getErrorMessage(removeError);
      setError(message);
      onNotify("无法移除 Java Runtime", message);
    } finally {
      setBusyExecutable(null);
    }
  }

  async function handleStartInstall(majorVersion: number) {
    if (!desktop || (job && isJobActive(job))) return;
    setError(null);
    setCancelling(false);
    try {
      const nextJob = await startJavaRuntimeInstall(majorVersion);
      acceptJob(nextJob);
    } catch (installError) {
      const message = getErrorMessage(installError);
      setError(message);
      onNotify("无法开始安装 Java Runtime", message);
    }
  }

  async function handleCancelInstall() {
    if (!job || !isJobActive(job) || cancelling || job.stage === "cancelling") {
      return;
    }
    setCancelling(true);
    setError(null);
    try {
      const nextJob = await cancelJavaRuntimeInstall(job.jobId);
      acceptJob(nextJob);
    } catch (cancelError) {
      const message = getErrorMessage(cancelError);
      setError(message);
    } finally {
      setCancelling(false);
    }
  }

  const activeJob = job && isJobActive(job) ? job : null;
  const totalBytes = job?.totalBytes ?? 0;
  const percent = Math.max(0, Math.min(100, Math.round(job?.percent ?? 0)));

  return (
    <section
      aria-labelledby="java-runtime-title"
      className="card view-enter mt-5 p-5"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <span className="empty-state-icon size-10">
            <Coffee size={18} strokeWidth={1.8} />
          </span>
          <div>
            <h3 id="java-runtime-title" className="section-title">
              Java 运行环境
            </h3>
            <p className="meta mt-1">
              {desktop
                ? `${runtimes.filter((runtime) => runtime.available).length} 个可用 Runtime`
                : "仅桌面版可用"}
            </p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={!desktop || detecting || loading}
            onClick={() => void refreshRuntimes(true)}
            className="button"
          >
            {detecting ? (
              <LoaderCircle size={12} className="animate-spin" />
            ) : (
              <RefreshCw size={12} />
            )}
            自动检测
          </button>
          <button
            type="button"
            disabled={!desktop || busyExecutable === "add"}
            onClick={() => void handleAddLocalJava()}
            className="button button-primary"
          >
            {busyExecutable === "add" ? (
              <LoaderCircle size={12} className="animate-spin" />
            ) : (
              <FolderOpen size={12} />
            )}
            添加本地 Java
          </button>
        </div>
      </div>

      <div className="mt-5">
        {!desktop && (
          <div className="rounded-[var(--radius-medium)] border border-border bg-sunken p-4 text-[13px] leading-5 text-secondary">
            桌面版会自动检测系统 Java，并允许管理独立运行时。
          </div>
        )}

        {desktop && (
          <>
            <div className="border-y border-border py-4">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <strong className="block text-[14px] font-semibold text-primary">
                    安装独立 Java Runtime
                  </strong>
                  <span className="meta mt-1 block">
                    优先使用 Mojang 官方 Runtime，自动校验文件并供实例单独选择。
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  {DOWNLOADABLE_MAJORS.map((major) => (
                    <button
                      key={major}
                      type="button"
                      disabled={Boolean(activeJob)}
                      onClick={() => void handleStartInstall(major)}
                      className="button"
                    >
                      <Download size={11} />
                      Java {major}
                    </button>
                  ))}
                </div>
              </div>
            </div>

            {job && (
              <div
                className={`mt-3 rounded-[var(--radius-medium)] border p-3.5 ${
                  job.stage === "failed"
                    ? "border-danger bg-sunken"
                    : job.stage === "cancelled"
                      ? "border-border bg-sunken"
                      : job.stage === "completed" || job.stage === "ready"
                        ? "border-border bg-sunken"
                        : "border-[var(--border-strong)] bg-sunken"
                }`}
              >
                <div className="flex items-start gap-3">
                  <span
                    className={`mt-0.5 grid size-8 shrink-0 place-items-center rounded-[var(--radius-small)] ${
                      job.stage === "failed"
                        ? "text-danger"
                        : job.stage === "completed" || job.stage === "ready"
                          ? "text-success"
                          : "text-secondary"
                    }`}
                  >
                    {activeJob ? (
                      <LoaderCircle size={14} className="animate-spin" />
                    ) : job.stage === "failed" ? (
                      <XCircle size={14} />
                    ) : job.stage === "cancelled" ? (
                      <X size={14} />
                    ) : (
                      <CheckCircle2 size={14} />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <strong className="text-[13px] font-semibold text-primary">
                        Java {job.majorVersion}
                        {job.component ? ` · ${job.component}` : ""}
                      </strong>
                      {activeJob && (
                        <button
                          type="button"
                          disabled={
                            cancelling || job.stage === "cancelling"
                          }
                          onClick={() => void handleCancelInstall()}
                          className="button min-h-8 px-2.5 text-xs"
                        >
                          {(cancelling || job.stage === "cancelling") && (
                            <LoaderCircle size={9} className="animate-spin" />
                          )}
                          {cancelling || job.stage === "cancelling"
                            ? "正在取消…"
                            : "取消安装"}
                        </button>
                      )}
                    </div>
                    <p
                      className={`mt-1 text-xs leading-5 ${
                        job.stage === "failed" ? "text-danger" : "text-secondary"
                      }`}
                    >
                      {job.error ?? job.message}
                    </p>
                    {activeJob && totalBytes > 0 && (
                      <div className="mt-3">
                        <div className="progress">
                          <div
                            className="progress-bar"
                            style={{ width: `${percent}%` }}
                          />
                        </div>
                        <div className="meta mt-1.5 flex justify-between">
                          <span>
                            {formatMegabytes(job.downloadedBytes)} /{" "}
                            {formatMegabytes(job.totalBytes)}
                          </span>
                          <span>{percent}%</span>
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            )}

            {(error || detectError(runtimes)) && (
              <div
                role="alert"
                className="mt-3 rounded-[var(--radius-medium)] border border-danger bg-sunken px-3.5 py-2.5 text-xs leading-5 text-danger"
              >
                {error ?? detectError(runtimes)}
              </div>
            )}

            <div className="mt-4 flex items-center justify-between">
              <span className="text-[13px] font-semibold text-primary">
                已检测到的 Java Runtime
              </span>
              <span className="meta">
                {runtimes.filter((runtime) => runtime.available).length} 个可用
              </span>
            </div>

            <div className="mt-2 divide-y divide-border border-y border-border">
              {loading ? (
                <div className="grid place-items-center py-9 text-[13px] text-secondary">
                  正在执行 Java 版本与架构检测…
                </div>
              ) : runtimes.length === 0 ? (
                <div className="px-4 py-9 text-center">
                  <Coffee size={20} className="mx-auto text-tertiary" />
                  <strong className="mt-2 block text-[13px] font-semibold text-primary">
                    尚未检测到 Java Runtime
                  </strong>
                  <span className="meta mt-1 block">
                    自动检测系统 Java，或安装 LUMEN 管理的独立运行时。
                  </span>
                </div>
              ) : (
                runtimes.map((runtime) => {
                  const references = instancesUsing(runtime, instances);
                  const isBusy = busyExecutable === runtime.executable;
                  const isInstallTarget =
                    activeJob?.majorVersion === runtime.majorVersion;
                  const canRemove =
                    runtime.managed || runtime.source === "local";
                  return (
                    <div
                      key={`${runtime.executable}:${runtime.source}`}
                      className={`flex flex-wrap items-center gap-3 py-3.5 ${
                        runtime.available
                          ? ""
                          : "bg-sunken"
                      }`}
                    >
                      <span
                        className={`grid size-10 shrink-0 place-items-center rounded-[var(--radius-medium)] border border-border ${
                          runtime.available
                            ? "text-primary"
                            : "text-danger"
                        }`}
                      >
                        {runtime.available ? (
                          <Coffee size={17} strokeWidth={1.7} />
                        ) : (
                          <XCircle size={17} strokeWidth={1.7} />
                        )}
                      </span>
                      <div className="min-w-[180px] flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <strong className="text-[14px] font-semibold text-primary">
                            {runtime.available
                              ? `Java ${runtime.majorVersion}`
                              : "损坏或不完整的 Runtime"}
                          </strong>
                          <span className="badge">
                            {sourceLabel(runtime)}
                          </span>
                          {runtime.available && (
                            <span className="badge badge-success">
                              可用
                            </span>
                          )}
                          {references.length > 0 && (
                            <span className="badge badge-warning">
                              被 {references.length} 个实例使用
                            </span>
                          )}
                        </div>
                        <span
                          className={`mt-1 block text-xs leading-5 ${
                            runtime.available ? "text-secondary" : "text-danger"
                          }`}
                        >
                          {runtime.available
                            ? `${runtime.version} · ${runtime.architecture} · ${runtime.vendor}`
                            : runtime.error ?? "Java 检测失败"}
                        </span>
                        <span
                          className="font-code mt-0.5 block break-all text-xs leading-5 text-tertiary"
                          title={displayPath(runtime.executable)}
                        >
                          {displayPath(runtime.executable)}
                        </span>
                      </div>
                      <div className="ml-auto flex items-center gap-2">
                        {runtime.source === "system" ? (
                          <span
                            className="badge"
                            title="LUMEN 不会删除用户自行安装的系统 Java"
                          >
                            <ShieldCheck size={11} />
                            受系统保护
                          </span>
                        ) : canRemove ? (
                          <button
                            type="button"
                            disabled={
                              isBusy ||
                              isInstallTarget ||
                              references.length > 0
                            }
                            onClick={() => void handleRemoveRuntime(runtime)}
                            title={
                              isInstallTarget
                                ? `Java ${runtime.majorVersion} 正在安装，暂时不能删除`
                                : references.length > 0
                                ? "该 Runtime 正被实例使用，请先切换实例 Java"
                                : runtime.managed
                                  ? "删除 LUMEN 管理的 Runtime"
                                  : "仅移除本地 Java 记录，不删除磁盘文件"
                            }
                            className="button button-danger min-h-8 px-2.5 text-xs"
                          >
                            {isBusy ? (
                              <LoaderCircle size={11} className="animate-spin" />
                            ) : (
                              <Trash2 size={11} />
                            )}
                            {runtime.managed ? "删除" : "移除记录"}
                          </button>
                        ) : runtime.source === "custom" ? (
                          <span className="meta">
                            实例单独指定
                          </span>
                        ) : null}
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </>
        )}
      </div>
    </section>
  );
}

function detectError(runtimes: ManagedJava[]) {
  const unavailable = runtimes.filter((runtime) => !runtime.available);
  if (unavailable.length === 0) return null;
  const hasBrokenLocal = unavailable.some(
    (runtime) => runtime.source === "local",
  );
  const hasBrokenManaged = unavailable.some(
    (runtime) => runtime.source === "managed",
  );
  if (hasBrokenLocal && !hasBrokenManaged) {
    return "检测到损坏或缺失的本地 Java 记录；可移除记录后重新选择或安装可用 Runtime。LUMEN 不会自动使用不可用的 Java。";
  }
  if (hasBrokenManaged && !hasBrokenLocal) {
    return "检测到损坏或不完整的 LUMEN Runtime；可删除后重新安装。LUMEN 不会自动使用不可用的 Java。";
  }
  return "检测到损坏或不完整的 Java Runtime；请移除或删除对应条目后重新检测，LUMEN 不会自动使用不可用的 Java。";
}
