import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import {
  AlertTriangle,
  CalendarDays,
  CheckCircle2,
  ChevronRight,
  CircleAlert,
  CloudDownload,
  Download,
  FileArchive,
  FlaskConical,
  Globe2,
  HardDrive,
  History,
  LoaderCircle,
  PackageOpen,
  RefreshCw,
  Rocket,
  Search,
  ShieldCheck,
  StopCircle,
  X,
} from "lucide-react";
import { formatDateTime, formatJava, formatMemory } from "../instancePresentation";
import { getErrorMessage } from "../lib/instanceApi";
import {
  cancelVanillaInstall,
  getVanillaInstallState,
  getVanillaManifest,
  installVanillaVersion,
  subscribeVanillaProgress,
} from "../lib/vanillaApi";
import type {
  InstallJobSnapshot,
  InstallResult,
  Instance,
  InstalledVanillaVersion,
  VanillaInstanceState,
  VanillaManifest,
  VanillaVersionSummary,
} from "../types";
import { InnerHeader } from "./InnerHeader";

interface VanillaDownloadsViewProps {
  selectedInstance: Instance | null;
  onOpenInstances: () => void;
  onNotify: (message: string, detail?: string) => void;
}

type VersionFilter = "release" | "snapshot" | "historical";

const filterOptions: Array<{
  id: VersionFilter;
  label: string;
  icon: typeof Rocket;
}> = [
  { id: "release", label: "正式版", icon: Rocket },
  { id: "snapshot", label: "快照版", icon: FlaskConical },
  { id: "historical", label: "历史版本", icon: History },
];

const panelStyle: CSSProperties = {
  height: "clamp(460px, calc(100vh - 300px), 620px)",
};

const terminalStages = new Set(["completed", "cancelled", "failed"]);

function filterOf(type: string): VersionFilter {
  if (type === "release") return "release";
  if (type === "snapshot") return "snapshot";
  return "historical";
}

function typeMeta(type: string) {
  if (type === "release") return { label: "正式版" };
  if (type === "snapshot") return { label: "快照版" };
  return {
    label: type === "old_beta" ? "Beta" : type === "old_alpha" ? "Alpha" : type,
  };
}

function formatReleaseDate(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

function formatBytes(bytes: number) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

function stageLabel(stage: InstallJobSnapshot["stage"]) {
  switch (stage) {
    case "preparing":
      return "解析版本与继承关系";
    case "downloading":
      return "并发下载并校验 SHA-1";
    case "extracting":
      return "解压原生库与准备实例文件";
    case "completed":
      return "安装完成";
    case "cancelled":
      return "安装已取消";
    case "failed":
      return "安装失败";
  }
}

export function VanillaDownloadsView({
  selectedInstance,
  onOpenInstances,
  onNotify,
}: VanillaDownloadsViewProps) {
  const [manifest, setManifest] = useState<VanillaManifest | null>(null);
  const [manifestLoading, setManifestLoading] = useState(true);
  const [manifestRefreshing, setManifestRefreshing] = useState(false);
  const [manifestError, setManifestError] = useState<string | null>(null);
  const [filter, setFilter] = useState<VersionFilter>("release");
  const [query, setQuery] = useState("");
  const [selectedVersionId, setSelectedVersionId] = useState<string | null>(null);
  const [installState, setInstallState] = useState<VanillaInstanceState | null>(null);
  const [installStateLoading, setInstallStateLoading] = useState(false);
  const [activeJob, setActiveJob] = useState<InstallJobSnapshot | null>(null);
  const [installing, setInstalling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [installError, setInstallError] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<InstallResult | null>(null);
  const selectedIdRef = useRef<string | null>(null);

  selectedIdRef.current = selectedInstance?.id ?? null;

  async function refreshInstallState(instanceId: string | null, quiet = false) {
    if (!instanceId) {
      setInstallState(null);
      return;
    }
    if (!quiet) setInstallStateLoading(true);
    try {
      const nextState = await getVanillaInstallState(instanceId);
      if (selectedIdRef.current !== instanceId) return;
      setInstallState(nextState);
      if (nextState.activeJob) {
        setActiveJob(nextState.activeJob);
      }
    } catch (error) {
      if (!quiet) {
        setInstallError(getErrorMessage(error));
      }
    } finally {
      if (!quiet) setInstallStateLoading(false);
    }
  }

  async function loadManifest(refresh = false) {
    if (refresh) setManifestRefreshing(true);
    else setManifestLoading(true);
    try {
      const nextManifest = await getVanillaManifest(refresh);
      setManifest(nextManifest);
      setManifestError(null);
      setSelectedVersionId((current) => {
        if (current && nextManifest.versions.some((version) => version.id === current)) {
          return current;
        }
        return nextManifest.latestRelease ?? nextManifest.versions[0]?.id ?? null;
      });
      if (refresh) {
        onNotify(
          "官方版本清单已更新",
          `${nextManifest.versions.length} 个版本 · 最新正式版 ${nextManifest.latestRelease}`,
        );
      }
    } catch (error) {
      const message = getErrorMessage(error);
      setManifestError(message);
      if (refresh) onNotify("刷新版本清单失败", message);
    } finally {
      setManifestLoading(false);
      setManifestRefreshing(false);
    }
  }

  useEffect(() => {
    void loadManifest(false);

    let disposed = false;
    let unlisten: (() => void) | undefined;
    void subscribeVanillaProgress((snapshot) => {
      if (disposed) return;
      if (terminalStages.has(snapshot.stage)) {
        setActiveJob(null);
        if (snapshot.stage === "completed") {
          void refreshInstallState(selectedIdRef.current, true);
        }
        return;
      }
      setActiveJob(snapshot);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });

    return () => {
      disposed = true;
      unlisten?.();
    };
    // The listener and initial manifest load intentionally run once on mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    setInstallError(null);
    setLastResult(null);
    setInstallState(null);
    void refreshInstallState(selectedInstance?.id ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedInstance?.id]);

  const sortedVersions = useMemo(() => {
    if (!manifest) return [];
    return [...manifest.versions].sort(
      (left, right) =>
        new Date(right.releaseTime).getTime() - new Date(left.releaseTime).getTime(),
    );
  }, [manifest]);

  const filterCounts = useMemo(() => {
    const counts: Record<VersionFilter, number> = {
      release: 0,
      snapshot: 0,
      historical: 0,
    };
    for (const version of sortedVersions) counts[filterOf(version.type)] += 1;
    return counts;
  }, [sortedVersions]);

  const filteredVersions = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return sortedVersions.filter((version) => {
      if (filterOf(version.type) !== filter) return false;
      if (!normalizedQuery) return true;
      return (
        version.id.toLowerCase().includes(normalizedQuery) ||
        version.releaseTime.toLowerCase().includes(normalizedQuery) ||
        typeMeta(version.type).label.toLowerCase().includes(normalizedQuery)
      );
    });
  }, [filter, query, sortedVersions]);

  useEffect(() => {
    if (filteredVersions.length === 0) return;
    if (!filteredVersions.some((version) => version.id === selectedVersionId)) {
      setSelectedVersionId(filteredVersions[0].id);
    }
  }, [filteredVersions, selectedVersionId]);

  const selectedVersion =
    sortedVersions.find((version) => version.id === selectedVersionId) ?? null;

  const installedById = useMemo(() => {
    const map = new Map<string, InstalledVanillaVersion>();
    for (const installed of installState?.installedVersions ?? []) {
      map.set(installed.versionId, installed);
    }
    return map;
  }, [installState]);

  const selectedInstalled = selectedVersion
    ? installedById.get(selectedVersion.id)
    : undefined;
  const jobRunning = installing || Boolean(activeJob);
  const selectedType = selectedVersion ? typeMeta(selectedVersion.type) : null;
  const latestBadge =
    selectedVersion?.id === manifest?.latestRelease
      ? "最新正式版"
      : selectedVersion?.id === manifest?.latestSnapshot
        ? "最新快照"
        : null;

  async function startInstall() {
    if (!selectedInstance || !selectedVersion || jobRunning) return;
    const targetInstanceId = selectedInstance.id;
    const targetVersionId = selectedVersion.id;
    setInstalling(true);
    setCancelling(false);
    setInstallError(null);
    setLastResult(null);
    try {
      const result = await installVanillaVersion(
        targetInstanceId,
        targetVersionId,
      );
      setActiveJob(null);
      if (selectedIdRef.current === targetInstanceId) {
        setLastResult(result);
        await refreshInstallState(targetInstanceId, true);
      }
      if (result.alreadyUpToDate) {
        onNotify(
          `Minecraft ${result.versionId} 已是最新`,
          `已校验并复用 ${result.reusedFiles} 个本地文件，无需重复下载`,
        );
      } else {
        onNotify(
          `Minecraft ${result.versionId} 安装完成`,
          `下载 ${result.downloadedFiles} 个文件 · 复用 ${result.reusedFiles} 个文件`,
        );
      }
    } catch (error) {
      const message = getErrorMessage(error);
      setActiveJob(null);
      setLastResult(null);
      if (message.includes("取消")) {
        onNotify("安装已取消", "未写入安装记录，可以稍后重新开始");
      } else {
        setInstallError(message);
        onNotify("Minecraft 安装未完成", message);
      }
    } finally {
      setInstalling(false);
      setCancelling(false);
    }
  }

  async function cancelInstall() {
    if (cancelling) return;
    setCancelling(true);
    try {
      await cancelVanillaInstall();
    } catch (error) {
      setCancelling(false);
      setInstallError(getErrorMessage(error));
    }
  }

  function chooseVersion(version: VanillaVersionSummary) {
    setSelectedVersionId(version.id);
    setInstallError(null);
    setLastResult(null);
  }

  const versionStatus = (version: VanillaVersionSummary) => {
    if (activeJob?.versionId === version.id) {
      return {
        label: `安装中 · ${Math.round(activeJob.percent)}%`,
        className: "text-secondary",
      };
    }
    if (installedById.has(version.id)) {
      return { label: "已安装", className: "text-success" };
    }
    return null;
  };

  return (
    <section className="page-scroll h-full overflow-y-auto px-7 pt-7 pb-10 xl:px-8 xl:pt-8">
      <div className="mx-auto max-w-[1320px]">
        <InnerHeader
          title="下载"
          description="从 Mojang 官方清单选择 Minecraft 版本，下载并校验客户端、Libraries 与 Assets。"
        />

        <div className="view-enter mt-6 flex flex-wrap items-center justify-between gap-3 border-y border-border py-4">
          <div
            role="tablist"
            aria-label="版本类型筛选"
            className="segmented"
          >
            {filterOptions.map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={filter === id}
                data-active={filter === id}
                onClick={() => setFilter(id)}
                className="segmented-item inline-flex items-center gap-1.5"
              >
                <Icon size={14} strokeWidth={1.8} />
                {label}
                <span className="font-code text-xs text-tertiary">
                  {manifest ? filterCounts[id] : "—"}
                </span>
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <label className="relative w-[232px]">
              <span className="sr-only">搜索 Minecraft 版本</span>
              <Search
                size={15}
                className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-tertiary"
              />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={
                  manifest
                    ? `搜索版本号，例如 ${manifest.latestRelease}`
                    : "搜索版本号"
                }
                className="input"
                style={{ paddingLeft: "34px", paddingRight: "34px" }}
              />
              {query && (
                <button
                  type="button"
                  aria-label="清空版本搜索"
                  onClick={() => setQuery("")}
                  className="icon-button absolute top-1/2 right-0.5 h-8 w-8 -translate-y-1/2"
                >
                  <X size={14} />
                </button>
              )}
            </label>
            <button
              type="button"
              onClick={() => void loadManifest(true)}
              disabled={manifestRefreshing || manifestLoading}
              className="button"
            >
              <RefreshCw
                size={14}
                className={manifestRefreshing ? "animate-spin" : ""}
              />
              刷新
            </button>
          </div>
        </div>

        {manifestError && manifest && (
          <div
            role="alert"
            className="mt-3 flex items-center justify-between gap-3 rounded-[10px] border border-border bg-surface px-4 py-3 text-[13px]"
          >
            <span className="flex min-w-0 items-center gap-2">
              <AlertTriangle size={15} className="shrink-0 text-danger" />
              <span className="truncate">
                刷新失败，继续显示上次缓存：{manifestError}
              </span>
            </span>
            <button
              type="button"
              onClick={() => void loadManifest(true)}
              className="button button-ghost min-h-8 px-2 text-xs"
            >
              重试
            </button>
          </div>
        )}

        {manifestLoading && !manifest ? (
          <div className="mt-4 grid grid-cols-[minmax(0,1fr)_340px] gap-4">
            <div
              style={panelStyle}
              className="card flex flex-col p-4"
            >
              <div className="flex items-center gap-2 text-[13px] font-medium text-secondary">
                <LoaderCircle size={15} className="animate-spin" />
                正在读取 Mojang 版本清单
              </div>
              <div className="mt-4 space-y-2">
                {[0, 1, 2, 3, 4, 5].map((item) => (
                  <div
                    key={item}
                    className="h-11 animate-pulse rounded-[8px] bg-sunken"
                    style={{ animationDelay: `${item * 90}ms` }}
                  />
                ))}
              </div>
            </div>
            <div style={panelStyle} className="card p-5">
              <div className="h-4 w-24 animate-pulse rounded-[6px] bg-sunken" />
              <div className="mt-5 h-8 w-36 animate-pulse rounded-[8px] bg-sunken" />
              <div className="mt-7 h-24 animate-pulse rounded-[10px] bg-sunken" />
            </div>
          </div>
        ) : manifestError && !manifest ? (
          <div className="card empty-state mt-4 min-h-[360px]">
            <span className="empty-state-icon">
              <CircleAlert size={22} strokeWidth={1.8} />
            </span>
            <h2 className="mt-4 text-[18px] font-semibold text-primary">
              无法连接 Mojang 版本服务
            </h2>
            <p className="subtitle mt-2 max-w-[520px]">{manifestError}</p>
            <p className="meta mt-1">请检查网络连接后重试。</p>
            <button
              type="button"
              onClick={() => void loadManifest(true)}
              className="button button-primary mt-5"
            >
              <RefreshCw size={14} />
              重试
            </button>
          </div>
      ) : manifest && selectedVersion ? (
        <div className="mt-4 grid grid-cols-[minmax(0,1fr)_340px] gap-4 pb-2">
          <div
            style={panelStyle}
            className="card flex min-h-0 flex-col overflow-hidden"
          >
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border px-4 py-3">
              <div className="flex items-center gap-3">
                <span className="grid h-9 w-9 place-items-center rounded-[8px] bg-sunken text-secondary">
                  <Globe2 size={17} />
                </span>
                <div>
                  <h2 className="section-title">Minecraft 版本</h2>
                  <p className="meta mt-0.5 block">
                    {manifest.versions.length} 个版本 · 最新正式版{" "}
                    <strong className="font-code font-semibold text-secondary">
                      {manifest.latestRelease}
                    </strong>
                  </p>
                </div>
              </div>
              <div className="flex items-center gap-2 text-xs text-tertiary">
                <span
                  className={
                    manifest.fromCache
                      ? "status-dot"
                      : "status-dot status-dot-success"
                  }
                />
                {manifest.fromCache ? "本地缓存" : "刚刚同步"} ·{" "}
                {formatDateTime(manifest.fetchedAt)}
              </div>
            </div>

            <div className="grid grid-cols-[12px_minmax(0,1fr)_66px_100px_84px] items-center gap-2 px-4 pt-2.5 pb-1.5 text-xs font-medium text-tertiary">
              <span />
              <span>版本</span>
              <span>类型</span>
              <span>发布日期</span>
              <span className="text-right">状态</span>
            </div>

            {filteredVersions.length > 0 ? (
              <div
                role="listbox"
                aria-label="Minecraft 版本列表"
                className="view-scroll min-h-0 flex-1 overflow-y-auto px-2 pb-2"
              >
                {filteredVersions.map((version) => {
                  const selected = version.id === selectedVersion.id;
                  const meta = typeMeta(version.type);
                  const status = versionStatus(version);
                  const latest =
                    version.id === manifest.latestRelease
                      ? "最新"
                      : version.id === manifest.latestSnapshot
                        ? "最新"
                        : null;
                  return (
                    <button
                      key={version.id}
                      type="button"
                      role="option"
                      aria-selected={selected}
                      aria-label={`${version.id} ${meta.label} ${formatReleaseDate(version.releaseTime)}${status ? ` ${status.label}` : ""}`}
                      onClick={() => chooseVersion(version)}
                      className={`version-row grid w-full grid-cols-[12px_minmax(0,1fr)_66px_100px_84px] items-center gap-2 rounded-[8px] border px-2 py-2 text-left transition ${
                        selected
                          ? "border-[var(--border-strong)] bg-[var(--selected)]"
                          : "border-transparent hover:bg-[var(--hover)]"
                      }`}
                    >
                      <span
                        className={
                          selected
                            ? "status-dot bg-action"
                            : "status-dot opacity-50"
                        }
                      />
                      <span className="flex min-w-0 items-center gap-2">
                        <strong className="truncate font-code text-[13px] font-semibold text-primary">
                          {version.id}
                        </strong>
                        {latest && (
                          <span className="shrink-0 rounded-[4px] border border-border px-1.5 py-0.5 text-xs font-medium text-secondary">
                            {latest}
                          </span>
                        )}
                      </span>
                      <span className="badge w-fit">
                        {meta.label}
                      </span>
                      <span className="flex items-center gap-1 font-code text-xs text-secondary">
                        <CalendarDays size={12} />
                        {formatReleaseDate(version.releaseTime)}
                      </span>
                      <span className="flex items-center justify-end gap-1.5">
                        {status ? (
                          <span
                            className={`text-xs font-semibold ${status.className}`}
                          >
                            {status.label}
                          </span>
                        ) : selected ? (
                          <ChevronRight size={14} className="text-tertiary" />
                        ) : null}
                      </span>
                    </button>
                  );
                })}
              </div>
            ) : (
              <div className="flex min-h-0 flex-1 flex-col items-center justify-center px-6 text-center">
                <span className="empty-state-icon">
                  <Search size={20} />
                </span>
                <strong className="mt-3 text-[15px] font-semibold text-primary">
                  没有匹配的版本
                </strong>
                <span className="mt-1 text-[13px] text-secondary">
                  尝试其他版本号，或切换版本类型
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setQuery("");
                    setFilter("release");
                  }}
                  className="button mt-4"
                >
                  重置筛选
                </button>
              </div>
            )}
          </div>

          <aside
            style={panelStyle}
            className="card flex min-h-0 flex-col overflow-hidden"
          >
            <div className="border-b border-border px-4 py-3">
              <div className="flex items-center justify-between gap-3">
                <h2 className="section-title">安装到</h2>
                <button
                  type="button"
                  onClick={onOpenInstances}
                  className="button button-ghost min-h-8 px-2 text-xs"
                >
                  管理实例
                </button>
              </div>
              {selectedInstance ? (
                <div className="mt-2 flex items-center gap-3">
                  <span className="grid h-10 w-10 shrink-0 place-items-center rounded-[8px] bg-sunken text-[14px] font-semibold text-primary">
                    {Array.from(selectedInstance.name)[0] ?? "L"}
                  </span>
                  <span className="min-w-0">
                    <strong className="block truncate text-[14px] font-semibold text-primary">
                      {selectedInstance.name}
                    </strong>
                    <span
                      className="meta mt-0.5 block truncate"
                      title={`Minecraft ${selectedInstance.minecraftVersion} · ${formatMemory(selectedInstance.memoryMb)} · ${formatJava(selectedInstance.javaPath)}`}
                    >
                      Minecraft {selectedInstance.minecraftVersion} ·{" "}
                      {formatMemory(selectedInstance.memoryMb)} ·{" "}
                      {formatJava(selectedInstance.javaPath)}
                    </span>
                  </span>
                </div>
              ) : (
                <div className="mt-2 flex items-center justify-between gap-3 rounded-[10px] border border-border bg-sunken px-3 py-2.5">
                  <span className="text-[13px] leading-5 text-secondary">
                    没有已选择的实例
                  </span>
                  <button
                    type="button"
                    onClick={onOpenInstances}
                    className="button min-h-8 shrink-0 px-2 text-xs"
                  >
                    选择实例
                  </button>
                </div>
              )}
            </div>

            <div className="border-b border-border px-4 py-3">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <h2 className="section-title">所选版本</h2>
                  <div className="mt-2 flex items-center gap-2">
                    <h3 className="truncate font-code text-[24px] leading-none font-semibold text-primary">
                      {selectedVersion.id}
                    </h3>
                    {selectedType && (
                      <span className="badge shrink-0">
                        {selectedType.label}
                      </span>
                    )}
                  </div>
                  <div className="mt-2 flex items-center gap-2 text-xs text-tertiary">
                    <span className="font-code">
                      {formatReleaseDate(selectedVersion.releaseTime)}
                    </span>
                    {latestBadge && (
                      <>
                        <span className="status-dot" />
                        <span className="font-medium text-secondary">
                          {latestBadge}
                        </span>
                      </>
                    )}
                  </div>
                </div>
                <span className="grid h-9 w-9 shrink-0 place-items-center rounded-[8px] bg-sunken text-secondary">
                  <PackageOpen size={17} strokeWidth={1.7} />
                </span>
              </div>
            </div>

            {jobRunning ? (
              <div className="flex min-h-0 flex-1 flex-col justify-between px-4 py-4">
                {activeJob ? (
                  <>
                    <div>
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0">
                          <span className="flex items-center gap-2 text-[13px] font-semibold text-primary">
                            <LoaderCircle size={14} className="animate-spin text-secondary" />
                            {stageLabel(activeJob.stage)}
                          </span>
                          <span className="mt-1 block text-xs leading-5 text-secondary">
                            <span className="font-code">{activeJob.versionId}</span>
                            {" · "}
                            {activeJob.instanceName}
                            <span className="block text-tertiary">
                              {activeJob.message}
                            </span>
                          </span>
                        </div>
                        <strong className="shrink-0 font-code text-[28px] leading-none font-semibold text-primary">
                          {Math.round(activeJob.percent)}
                          <small className="ml-0.5 text-[13px] text-tertiary">%</small>
                        </strong>
                      </div>

                      <div className="progress mt-4">
                        <div
                          className="progress-bar launch-progress"
                          style={{ width: `${Math.max(2, activeJob.percent)}%` }}
                        />
                      </div>

                      <div className="mt-4 grid grid-cols-3 gap-2">
                        {[
                          {
                            label: "Libraries",
                            value: `${activeJob.librariesCompleted}/${activeJob.librariesTotal}`,
                            icon: FileArchive,
                          },
                          {
                            label: "Assets",
                            value: `${activeJob.assetsCompleted}/${activeJob.assetsTotal}`,
                            icon: CloudDownload,
                          },
                          {
                            label: "客户端",
                            value: `${activeJob.clientCompleted}/${activeJob.clientTotal}`,
                            icon: Download,
                          },
                        ].map(({ label, value, icon: Icon }) => (
                          <div
                            key={label}
                            className="rounded-[8px] bg-sunken px-2.5 py-2"
                          >
                            <span className="flex items-center gap-1 text-xs text-tertiary">
                              <Icon size={12} />
                              {label}
                            </span>
                            <strong className="mt-1 block font-code text-[13px] font-semibold text-primary">
                              {value}
                            </strong>
                          </div>
                        ))}
                      </div>
                    </div>

                    <div className="mt-3">
                      <div className="flex items-center justify-between gap-2 text-xs text-tertiary">
                        <span className="font-code">
                          {formatBytes(activeJob.completedBytes)} /{" "}
                          {formatBytes(activeJob.totalBytes)}
                        </span>
                        <span>
                          已下载 {activeJob.downloadedFiles} · 复用 {activeJob.reusedFiles}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => void cancelInstall()}
                        disabled={cancelling}
                        className="button mt-3 w-full"
                      >
                        {cancelling ? (
                          <LoaderCircle size={14} className="animate-spin" />
                        ) : (
                          <StopCircle size={14} />
                        )}
                        {cancelling ? "正在取消安装…" : "取消安装"}
                      </button>
                    </div>
                  </>
                ) : (
                  <div className="flex flex-1 flex-col items-center justify-center text-center">
                    <LoaderCircle size={24} className="animate-spin text-secondary" />
                    <strong className="mt-3 text-[14px] font-semibold text-primary">
                      正在准备安装任务
                    </strong>
                    <span className="mt-1 text-[13px] text-secondary">
                      正在读取版本信息与继承关系
                    </span>
                    <button
                      type="button"
                      onClick={() => void cancelInstall()}
                      disabled={cancelling}
                      className="button mt-4"
                    >
                      <StopCircle size={14} />
                      {cancelling ? "正在取消安装…" : "取消安装"}
                    </button>
                  </div>
                )}
              </div>
            ) : (
              <div className="flex min-h-0 flex-1 flex-col justify-between px-4 py-4">
                <div className="view-scroll min-h-0 overflow-y-auto pr-0.5">
                  {lastResult && !selectedInstalled && (
                    <div className="launch-result-enter mb-3 flex items-start gap-3 rounded-[10px] border border-border bg-sunken px-3 py-3">
                      <CheckCircle2
                        size={16}
                        className="mt-0.5 shrink-0 text-success"
                      />
                      <span className="min-w-0">
                        <strong className="block text-[13px] font-semibold text-primary">
                          {lastResult.alreadyUpToDate
                            ? "本地安装已校验"
                            : `Minecraft ${lastResult.versionId} 已安装`}
                        </strong>
                        <span className="mt-1 block text-xs leading-5 text-secondary">
                          下载 {lastResult.downloadedFiles} 个文件 · 复用{" "}
                          {lastResult.reusedFiles} 个文件
                        </span>
                      </span>
                    </div>
                  )}

                  {selectedInstalled ? (
                    <div>
                      <div className="flex items-start gap-3 rounded-[10px] border border-border bg-sunken px-3 py-3">
                        <ShieldCheck
                          size={17}
                          className="mt-0.5 shrink-0 text-success"
                        />
                        <div className="min-w-0">
                          <strong className="block text-[13px] font-semibold text-primary">
                            已安装到此实例
                          </strong>
                          <span className="mt-1 block text-xs leading-5 text-secondary">
                            校验于 {formatDateTime(selectedInstalled.verifiedAt)}
                          </span>
                        </div>
                      </div>
                      <div className="mt-3 grid grid-cols-3 gap-2">
                        <div className="rounded-[8px] bg-sunken px-2.5 py-2">
                          <span className="text-xs text-tertiary">
                            Libraries
                          </span>
                          <strong className="mt-1 block font-code text-[13px] font-semibold text-primary">
                            {selectedInstalled.libraryFiles} 文件
                          </strong>
                        </div>
                        <div className="rounded-[8px] bg-sunken px-2.5 py-2">
                          <span className="text-xs text-tertiary">
                            Assets
                          </span>
                          <strong className="mt-1 block font-code text-[13px] font-semibold text-primary">
                            {selectedInstalled.assetFiles} 文件
                          </strong>
                        </div>
                        <div className="rounded-[8px] bg-sunken px-2.5 py-2">
                          <span className="text-xs text-tertiary">
                            原生库
                          </span>
                          <strong className="mt-1 block font-code text-[13px] font-semibold text-primary">
                            {selectedInstalled.nativeFiles} 文件
                          </strong>
                        </div>
                      </div>
                    </div>
                  ) : installStateLoading ? (
                    <div className="flex items-center gap-2 rounded-[10px] bg-sunken px-3 py-4 text-[13px] text-secondary">
                      <LoaderCircle size={15} className="animate-spin" />
                      正在读取当前实例的安装状态
                    </div>
                  ) : (
                    <div>
                      <div className="rounded-[10px] border border-border px-3 py-1.5">
                        <div className="flex items-center justify-between gap-3 py-2 text-xs">
                          <span className="flex items-center gap-2 text-secondary">
                            <Download size={14} className="text-secondary" />
                            客户端 JAR
                          </span>
                          <span className="text-tertiary">SHA-1 校验</span>
                        </div>
                        <div className="flex items-center justify-between gap-3 border-t border-border py-2 text-xs">
                          <span className="flex items-center gap-2 text-secondary">
                            <FileArchive size={14} className="text-secondary" />
                            Libraries 与原生库
                          </span>
                          <span className="text-tertiary">共享缓存</span>
                        </div>
                        <div className="flex items-center justify-between gap-3 border-t border-border py-2 text-xs">
                          <span className="flex items-center gap-2 text-secondary">
                            <CloudDownload size={14} className="text-secondary" />
                            Assets 资源对象
                          </span>
                          <span className="text-tertiary">并发下载</span>
                        </div>
                      </div>
                      <p className="mt-3 text-xs leading-5 text-secondary">
                        安装时校验版本规则、系统条件与继承关系；公共 Libraries 与
                        Assets 可在实例间复用。
                      </p>
                    </div>
                  )}

                  {installError && (
                    <div
                      role="alert"
                      className="mt-3 flex items-start gap-3 rounded-[10px] border border-border bg-surface px-3 py-3"
                    >
                      <AlertTriangle
                        size={16}
                        className="mt-0.5 shrink-0 text-danger"
                      />
                      <span className="min-w-0">
                        <strong className="block text-[13px] font-semibold text-danger">
                          安装失败
                        </strong>
                        <span className="mt-1 block break-words text-xs leading-5 text-secondary">
                          {installError}
                        </span>
                      </span>
                    </div>
                  )}
                </div>

                <div className="shrink-0 pt-3">
                  <button
                    type="button"
                    onClick={() => void startInstall()}
                    disabled={!selectedInstance || jobRunning}
                    className="button button-primary button-large w-full"
                  >
                    {selectedInstalled ? (
                      <RefreshCw size={15} />
                    ) : (
                      <HardDrive size={15} />
                    )}
                    {!selectedInstance
                      ? "选择实例后安装"
                      : selectedInstalled
                        ? "重新校验安装"
                        : "安装到实例"}
                  </button>
                  <p className="mt-2 text-center text-xs leading-5 text-tertiary">
                    此流程仅安装 Minecraft Vanilla 文件，不包含 Fabric、Forge，也不会启动游戏。
                  </p>
                </div>
              </div>
            )}
          </aside>
        </div>
      ) : null}
      </div>
    </section>
  );
}
