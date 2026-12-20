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
import { DownloadModeSwitch } from "./DownloadModeSwitch";
import { InnerHeader } from "./InnerHeader";

interface VanillaDownloadsViewProps {
  selectedInstance: Instance | null;
  onOpenInstances: () => void;
  onSwitchToCurated: () => void;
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
  height: "clamp(320px, calc(100vh - 410px), 460px)",
};

const terminalStages = new Set(["completed", "cancelled", "failed"]);

function filterOf(type: string): VersionFilter {
  if (type === "release") return "release";
  if (type === "snapshot") return "snapshot";
  return "historical";
}

function typeMeta(type: string) {
  if (type === "release") {
    return { label: "正式版", className: "border-[#b8ff80]/20 bg-[#a8f57a]/9 text-[#d0ffa0]" };
  }
  if (type === "snapshot") {
    return { label: "快照版", className: "border-[#8fe9ff]/18 bg-[#79dcf4]/8 text-[#b9f1ff]" };
  }
  return {
    label: type === "old_beta" ? "Beta" : type === "old_alpha" ? "Alpha" : type,
    className: "border-[#ffcd86]/18 bg-[#ffbd75]/8 text-[#ffd7a2]",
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
  onSwitchToCurated,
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
        className: "text-[#b7f3ff]",
      };
    }
    if (installedById.has(version.id)) {
      return { label: "已安装", className: "text-[#cfff9d]" };
    }
    return null;
  };

  return (
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="VANILLA / MOJANG OFFICIAL MANIFEST"
        title="回到原版，也值得认真对待。"
        description="从 Mojang 官方清单选择版本，完整下载并校验客户端、Libraries 与 Assets；公共资源跨实例共享。"
        action={
          <DownloadModeSwitch
            mode="vanilla"
            onChange={(mode) => mode === "curated" && onSwitchToCurated()}
          />
        }
      />

      <div className="view-enter mt-6 flex items-center justify-between gap-4">
        <div
          role="tablist"
          aria-label="版本类型筛选"
          className="flex items-center gap-1.5 rounded-[16px] border border-white/9 bg-black/20 p-1 backdrop-blur-xl"
        >
          {filterOptions.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={filter === id}
              onClick={() => setFilter(id)}
              className={`flex h-9 items-center gap-1.5 rounded-[12px] px-3 text-[10px] font-semibold transition ${
                filter === id
                  ? "bg-white/[0.1] text-white shadow-[inset_0_0_0_1px_rgba(255,255,255,.09)]"
                  : "text-white/42 hover:bg-white/[0.04] hover:text-white/78"
              }`}
            >
              <Icon size={12} strokeWidth={1.8} />
              {label}
              <span
                className={`rounded-full px-1.5 py-0.5 font-display text-[8px] font-bold ${
                  filter === id
                    ? "bg-[#b5ff7f]/12 text-[#d2ffa3]"
                    : "bg-white/[0.045] text-white/30"
                }`}
              >
                {manifest ? filterCounts[id] : "—"}
              </span>
            </button>
          ))}
        </div>

        <div className="flex items-center gap-2">
          <label className="group flex h-10 w-[238px] items-center gap-2.5 rounded-[14px] border border-white/10 bg-black/20 px-3.5 backdrop-blur-xl transition focus-within:border-[#b8ff80]/36 focus-within:bg-black/32">
            <Search
              size={14}
              className="shrink-0 text-white/38 group-focus-within:text-[#cbff9b]"
            />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="搜索版本号，例如 1.20.6…"
              aria-label="搜索 Minecraft 版本"
              className="min-w-0 flex-1 bg-transparent text-[10px] text-white outline-none placeholder:text-white/30"
            />
            {query && (
              <button
                type="button"
                aria-label="清空版本搜索"
                onClick={() => setQuery("")}
                className="text-[9px] text-white/38 transition hover:text-white"
              >
                清空
              </button>
            )}
          </label>
          <button
            type="button"
            aria-label="刷新官方版本清单"
            title="从 Mojang 刷新清单"
            onClick={() => void loadManifest(true)}
            disabled={manifestRefreshing || manifestLoading}
            className="grid size-10 place-items-center rounded-[14px] border border-white/10 bg-black/20 text-white/48 backdrop-blur-xl transition hover:border-white/18 hover:bg-white/[0.07] hover:text-white disabled:cursor-wait disabled:opacity-50"
          >
            <RefreshCw
              size={14}
              className={manifestRefreshing ? "animate-spin" : ""}
            />
          </button>
        </div>
      </div>

      {manifestError && manifest && (
        <div
          role="alert"
          className="mt-3 flex items-center justify-between gap-3 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[10px] text-[#ffc0b6]"
        >
          <span className="flex min-w-0 items-center gap-2">
            <AlertTriangle size={13} className="shrink-0" />
            <span className="truncate">刷新失败，继续显示上次缓存：{manifestError}</span>
          </span>
          <button
            type="button"
            onClick={() => void loadManifest(true)}
            className="shrink-0 font-semibold text-white/72 transition hover:text-white"
          >
            重试
          </button>
        </div>
      )}

      {manifestLoading && !manifest ? (
        <div className="mt-4 grid grid-cols-[minmax(0,1fr)_360px] gap-4">
          <div
            style={panelStyle}
            className="flex flex-col rounded-[24px] border border-white/10 bg-[#07120f]/70 p-4 backdrop-blur-2xl"
          >
            <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.15em] text-[#c9fb98]/68">
              <LoaderCircle size={13} className="animate-spin" />
              FETCHING OFFICIAL MANIFEST
            </div>
            <div className="mt-3 space-y-2">
              {[0, 1, 2, 3, 4, 5].map((item) => (
                <div
                  key={item}
                  className="h-11 animate-pulse rounded-[14px] bg-white/[0.035]"
                  style={{ animationDelay: `${item * 90}ms` }}
                />
              ))}
            </div>
          </div>
          <div
            style={panelStyle}
            className="rounded-[24px] border border-white/10 bg-[#07120f]/70 p-5 backdrop-blur-2xl"
          >
            <div className="h-4 w-24 animate-pulse rounded-full bg-white/[0.06]" />
            <div className="mt-5 h-8 w-36 animate-pulse rounded-xl bg-white/[0.06]" />
            <div className="mt-7 h-20 animate-pulse rounded-[18px] bg-white/[0.035]" />
          </div>
        </div>
      ) : manifestError && !manifest ? (
        <div className="mt-4 flex h-[340px] flex-col items-center justify-center rounded-[25px] border border-white/10 bg-[#07120f]/72 px-8 text-center backdrop-blur-2xl">
          <span className="grid size-14 place-items-center rounded-[19px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 text-[#ffb2a7]">
            <CircleAlert size={23} strokeWidth={1.7} />
          </span>
          <h3 className="mt-4 text-[18px] font-semibold tracking-[-0.02em] text-white">
            无法连接 Mojang 版本服务
          </h3>
          <p className="mt-2 max-w-[460px] text-[10px] leading-5 text-white/42">
            {manifestError}
          </p>
          <p className="mt-1 text-[9px] text-white/28">
            未展示任何模拟版本数据。请检查网络后重试，或点击刷新重新拉取官方清单。
          </p>
          <button
            type="button"
            onClick={() => void loadManifest(true)}
            className="mt-5 flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
          >
            <RefreshCw size={14} />
            重试获取官方清单
          </button>
        </div>
      ) : manifest && selectedVersion ? (
        <div className="mt-4 grid grid-cols-[minmax(0,1fr)_360px] gap-4 pb-36">
          <div
            style={panelStyle}
            className="flex min-h-0 flex-col overflow-hidden rounded-[24px] border border-white/10 bg-[#07120f]/72 shadow-[0_24px_70px_rgba(0,0,0,.28)] backdrop-blur-2xl"
          >
            <div className="flex items-center justify-between gap-3 border-b border-white/[0.065] px-4 py-3">
              <div className="flex items-center gap-2">
                <span className="grid size-7 place-items-center rounded-[10px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <Globe2 size={13} />
                </span>
                <div>
                  <span className="block text-[9px] font-bold tracking-[0.14em] text-white/42">
                    MOJANG VERSION MANIFEST
                  </span>
                  <span className="mt-0.5 block text-[10px] text-white/34">
                    {manifest.versions.length} 个版本 · 最新正式版{" "}
                    <strong className="font-semibold text-white/68">
                      {manifest.latestRelease}
                    </strong>
                  </span>
                </div>
              </div>
              <div className="flex items-center gap-2 text-[9px] text-white/30">
                <span
                  className={`size-1.5 rounded-full ${
                    manifest.fromCache
                      ? "bg-[#ffcf87]"
                      : "bg-[#b8ff80] shadow-[0_0_9px_#b8ff80]"
                  }`}
                />
                {manifest.fromCache ? "本地缓存" : "刚刚同步"} ·{" "}
                {formatDateTime(manifest.fetchedAt)}
              </div>
            </div>

            <div className="grid grid-cols-[22px_minmax(0,1fr)_74px_94px_84px] items-center gap-2 px-4 pt-2.5 pb-1.5 text-[8px] font-bold tracking-[0.14em] text-white/24">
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
                      ? "最新正式"
                      : version.id === manifest.latestSnapshot
                        ? "最新快照"
                        : null;
                  return (
                    <button
                      key={version.id}
                      type="button"
                      role="option"
                      aria-selected={selected}
                      aria-label={`${version.id} ${meta.label} ${formatReleaseDate(version.releaseTime)}${status ? ` ${status.label}` : ""}`}
                      onClick={() => chooseVersion(version)}
                      className={`version-row grid w-full grid-cols-[22px_minmax(0,1fr)_74px_94px_84px] items-center gap-2 rounded-[13px] px-2 py-2 text-left transition ${
                        selected
                          ? "bg-white/[0.075] shadow-[inset_0_0_0_1px_rgba(255,255,255,.075)]"
                          : "hover:bg-white/[0.035]"
                      }`}
                    >
                      <span
                        className={`mx-auto size-1.5 rounded-full ${
                          selected
                            ? "bg-[#c7ff8d] shadow-[0_0_8px_#b8ff7c]"
                            : "bg-white/16"
                        }`}
                      />
                      <span className="flex min-w-0 items-center gap-2">
                        <strong className="truncate font-display text-[12px] font-bold tracking-[-0.01em] text-white/88">
                          {version.id}
                        </strong>
                        {latest && (
                          <span className="hidden shrink-0 rounded-full border border-[#ffcd86]/16 bg-[#ffbd75]/7 px-2 py-0.5 text-[7px] font-bold tracking-[0.06em] text-[#ffd9a8] 2xl:inline">
                            {latest}
                          </span>
                        )}
                      </span>
                      <span
                        className={`w-fit rounded-full border px-2 py-1 text-[8px] font-semibold ${meta.className}`}
                      >
                        {meta.label}
                      </span>
                      <span className="flex items-center gap-1 font-display text-[8px] tracking-[0.02em] text-white/32">
                        <CalendarDays size={10} />
                        {formatReleaseDate(version.releaseTime)}
                      </span>
                      <span className="flex items-center justify-end gap-1.5">
                        {status ? (
                          <span className={`text-[8px] font-semibold ${status.className}`}>
                            {status.label}
                          </span>
                        ) : selected ? (
                          <ChevronRight size={12} className="text-white/42" />
                        ) : (
                          <span className="text-[8px] text-white/18">—</span>
                        )}
                      </span>
                    </button>
                  );
                })}
              </div>
            ) : (
              <div className="flex min-h-0 flex-1 flex-col items-center justify-center px-6 text-center">
                <span className="grid size-11 place-items-center rounded-[15px] bg-white/[0.045] text-white/34">
                  <Search size={18} />
                </span>
                <strong className="mt-3 text-[12px] font-semibold text-white/74">
                  没有匹配的版本
                </strong>
                <span className="mt-1 text-[9px] text-white/34">
                  尝试其他版本号，或切换版本类型
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setQuery("");
                    setFilter("release");
                  }}
                  className="mt-3 rounded-xl border border-white/10 bg-white/[0.05] px-3 py-1.5 text-[9px] text-white/62 transition hover:bg-white/[0.09] hover:text-white"
                >
                  重置筛选
                </button>
              </div>
            )}
          </div>

          <aside
            style={panelStyle}
            className="flex min-h-0 flex-col overflow-hidden rounded-[24px] border border-white/11 bg-[#081511]/80 shadow-[0_26px_80px_rgba(0,0,0,.34)] backdrop-blur-2xl"
          >
            <div className="border-b border-white/[0.065] px-4 py-3">
              <div className="flex items-center justify-between">
                <span className="text-[8px] font-bold tracking-[0.16em] text-[#c9fb98]/68">
                  TARGET INSTANCE
                </span>
                <button
                  type="button"
                  onClick={onOpenInstances}
                  className="text-[9px] font-semibold text-white/38 transition hover:text-[#d4ffa8]"
                >
                  管理实例 →
                </button>
              </div>
              {selectedInstance ? (
                <div className="mt-2.5 flex items-center gap-3">
                  <span className="grid size-9 shrink-0 place-items-center rounded-[13px] bg-gradient-to-br from-[#d9ff8c] via-[#90e893] to-[#3aa988] text-[12px] font-extrabold text-[#0a1b14]">
                    {Array.from(selectedInstance.name)[0] ?? "L"}
                  </span>
                  <span className="min-w-0">
                    <strong className="block truncate text-[13px] font-semibold text-white/92">
                      {selectedInstance.name}
                    </strong>
                    <span className="mt-0.5 block truncate text-[8px] text-white/38">
                      MC {selectedInstance.minecraftVersion} ·{" "}
                      {formatMemory(selectedInstance.memoryMb)} ·{" "}
                      {formatJava(selectedInstance.javaPath)}
                    </span>
                  </span>
                </div>
              ) : (
                <div className="mt-2.5 flex items-center justify-between gap-3 rounded-[14px] border border-[#ffcd86]/15 bg-[#ffbd75]/[0.055] px-3 py-2.5">
                  <span className="text-[9px] leading-4 text-[#ffd9a8]/78">
                    还没有可安装的实例
                  </span>
                  <button
                    type="button"
                    onClick={onOpenInstances}
                    className="shrink-0 rounded-[10px] bg-[#b8ff80] px-2.5 py-1.5 text-[9px] font-bold text-[#0a1b13]"
                  >
                    去创建
                  </button>
                </div>
              )}
            </div>

            <div className="border-b border-white/[0.065] px-4 py-2.5">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <span className="text-[8px] font-bold tracking-[0.16em] text-white/30">
                    SELECTED VERSION
                  </span>
                  <div className="mt-1.5 flex items-center gap-2">
                    <h3 className="truncate font-display text-[23px] leading-none font-semibold tracking-[-0.04em] text-white">
                      {selectedVersion.id}
                    </h3>
                    {selectedType && (
                      <span
                        className={`shrink-0 rounded-full border px-2 py-0.5 text-[8px] font-semibold ${selectedType.className}`}
                      >
                        {selectedType.label}
                      </span>
                    )}
                  </div>
                  <div className="mt-1.5 flex items-center gap-2 text-[8px] text-white/34">
                    <span>{formatReleaseDate(selectedVersion.releaseTime)}</span>
                    {latestBadge && (
                      <>
                        <span className="size-0.5 rounded-full bg-white/20" />
                        <span className="font-semibold text-[#ffd6a1]">
                          {latestBadge}
                        </span>
                      </>
                    )}
                  </div>
                </div>
                <span className="grid size-8 shrink-0 place-items-center rounded-[12px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <PackageOpen size={17} strokeWidth={1.7} />
                </span>
              </div>
            </div>

            {jobRunning ? (
              <div className="flex min-h-0 flex-1 flex-col justify-between px-4 py-3">
                {activeJob ? (
                  <>
                    <div>
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0">
                          <span className="flex items-center gap-2 text-[9px] font-semibold text-white/80">
                            <LoaderCircle size={12} className="animate-spin text-[#caff98]" />
                            {stageLabel(activeJob.stage)}
                          </span>
                          <span className="mt-1 block truncate text-[8px] text-white/34">
                            {activeJob.versionId} → {activeJob.instanceName} ·{" "}
                            {activeJob.message}
                          </span>
                        </div>
                        <strong className="shrink-0 font-display text-[24px] leading-none font-semibold tracking-[-0.05em] text-white">
                          {Math.round(activeJob.percent)}
                          <small className="ml-0.5 text-[10px] text-white/34">%</small>
                        </strong>
                      </div>

                      <div className="mt-3 h-1.5 overflow-hidden rounded-full bg-white/[0.075]">
                        <div
                          className="h-full rounded-full bg-gradient-to-r from-[#7fdc83] via-[#b7ff7f] to-[#d9ff9e] shadow-[0_0_16px_rgba(180,255,125,.4)] transition-[width] duration-200"
                          style={{ width: `${Math.max(2, activeJob.percent)}%` }}
                        />
                      </div>

                      <div className="mt-2.5 grid grid-cols-3 gap-2">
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
                            label: "Client",
                            value: `${activeJob.clientCompleted}/${activeJob.clientTotal}`,
                            icon: Download,
                          },
                        ].map(({ label, value, icon: Icon }) => (
                          <div
                            key={label}
                            className="rounded-[12px] border border-white/[0.06] bg-white/[0.025] px-2.5 py-1.5"
                          >
                            <span className="flex items-center gap-1 text-[7px] font-bold tracking-[0.08em] text-white/30">
                              <Icon size={10} />
                              {label}
                            </span>
                            <strong className="mt-1 block font-display text-[10px] font-semibold text-white/78">
                              {value}
                            </strong>
                          </div>
                        ))}
                      </div>
                    </div>

                    <div className="mt-2.5">
                      <div className="flex items-center justify-between text-[8px] text-white/34">
                        <span>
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
                        className="mt-2.5 flex h-9 w-full items-center justify-center gap-2 rounded-[13px] border border-[#ff988a]/16 bg-[#f08375]/8 text-[10px] font-semibold text-[#ffbcb2] transition hover:bg-[#f08375]/15 hover:text-white disabled:cursor-wait disabled:opacity-55"
                      >
                        {cancelling ? (
                          <LoaderCircle size={13} className="animate-spin" />
                        ) : (
                          <StopCircle size={13} />
                        )}
                        {cancelling ? "正在取消安装…" : "取消安装"}
                      </button>
                    </div>
                  </>
                ) : (
                  <div className="flex flex-1 flex-col items-center justify-center text-center">
                    <LoaderCircle size={24} className="animate-spin text-[#caff98]" />
                    <strong className="mt-3 text-[12px] font-semibold text-white/82">
                      正在准备安装任务
                    </strong>
                    <span className="mt-1 text-[9px] text-white/36">
                      正在读取版本 JSON 与继承关系…
                    </span>
                    <button
                      type="button"
                      onClick={() => void cancelInstall()}
                      disabled={cancelling}
                      className="mt-4 flex h-9 items-center gap-2 rounded-[12px] border border-white/10 bg-white/[0.04] px-4 text-[9px] font-semibold text-white/52 transition hover:text-white disabled:opacity-50"
                    >
                      <StopCircle size={12} />
                      {cancelling ? "正在取消…" : "取消安装"}
                    </button>
                  </div>
                )}
              </div>
            ) : (
              <div className="flex min-h-0 flex-1 flex-col justify-between px-4 py-3">
                <div className="view-scroll min-h-0 overflow-y-auto pr-0.5">
                  {lastResult && !selectedInstalled && (
                    <div className="launch-result-enter mb-3 flex items-start gap-2.5 rounded-[14px] border border-[#b8ff80]/16 bg-[#a8f57a]/[0.055] px-3 py-2.5">
                      <span className="mt-0.5 grid size-6 shrink-0 place-items-center rounded-[9px] bg-[#b8ff80] text-[#0a1b13]">
                        <CheckCircle2 size={13} strokeWidth={2.2} />
                      </span>
                      <span className="min-w-0">
                        <strong className="block text-[9px] font-semibold text-[#dcffb9]">
                          {lastResult.alreadyUpToDate
                            ? "本地安装已校验"
                            : `Minecraft ${lastResult.versionId} 已安装`}
                        </strong>
                        <span className="mt-0.5 block text-[8px] leading-4 text-white/40">
                          下载 {lastResult.downloadedFiles} 个文件 · 复用{" "}
                          {lastResult.reusedFiles} 个文件
                        </span>
                      </span>
                    </div>
                  )}

                  {selectedInstalled ? (
                    <div>
                      <div className="flex items-start gap-2.5 rounded-[14px] border border-[#b8ff80]/14 bg-[#a8f57a]/[0.045] px-3 py-2">
                        <ShieldCheck
                          size={15}
                          className="mt-0.5 shrink-0 text-[#c9ff9a]"
                        />
                        <div className="min-w-0">
                          <strong className="block text-[9px] font-semibold text-[#d6ffad]">
                            已安装到此实例
                          </strong>
                          <span className="mt-0.5 block text-[8px] leading-4 text-white/38">
                            校验于 {formatDateTime(selectedInstalled.verifiedAt)}
                          </span>
                        </div>
                      </div>
                      <div className="mt-2 grid grid-cols-3 gap-2">
                        <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.025] px-2.5 py-2">
                          <span className="text-[7px] font-bold tracking-[0.08em] text-white/28">
                            LIBRARIES
                          </span>
                          <strong className="mt-0.5 block font-display text-[10px] text-white/74">
                            {selectedInstalled.libraryFiles} 文件
                          </strong>
                        </div>
                        <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.025] px-2.5 py-2">
                          <span className="text-[7px] font-bold tracking-[0.08em] text-white/28">
                            ASSETS
                          </span>
                          <strong className="mt-0.5 block font-display text-[10px] text-white/74">
                            {selectedInstalled.assetFiles} 文件
                          </strong>
                        </div>
                        <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.025] px-2.5 py-2">
                          <span className="text-[7px] font-bold tracking-[0.08em] text-white/28">
                            NATIVES
                          </span>
                          <strong className="mt-0.5 block font-display text-[10px] text-white/74">
                            {selectedInstalled.nativeFiles} 文件
                          </strong>
                        </div>
                      </div>
                    </div>
                  ) : installStateLoading ? (
                    <div className="flex items-center gap-2 rounded-[14px] border border-white/[0.065] bg-white/[0.025] px-3 py-3 text-[9px] text-white/38">
                      <LoaderCircle size={13} className="animate-spin" />
                      正在读取当前实例的安装状态…
                    </div>
                  ) : (
                    <div>
                      <div className="rounded-[14px] border border-white/[0.065] bg-white/[0.025] px-3 py-2.5">
                        <div className="flex items-center justify-between gap-3 text-[8px]">
                          <span className="flex items-center gap-1.5 text-white/42">
                            <Download size={11} className="text-[#c9ff99]" />
                            客户端 JAR
                          </span>
                          <span className="text-white/26">SHA-1 校验</span>
                        </div>
                        <div className="mt-2 flex items-center justify-between gap-3 border-t border-white/[0.055] pt-2 text-[8px]">
                          <span className="flex items-center gap-1.5 text-white/42">
                            <FileArchive size={11} className="text-[#c9ff99]" />
                            Libraries 与原生库
                          </span>
                          <span className="text-white/26">共享缓存</span>
                        </div>
                        <div className="mt-2 flex items-center justify-between gap-3 border-t border-white/[0.055] pt-2 text-[8px]">
                          <span className="flex items-center gap-1.5 text-white/42">
                            <CloudDownload size={11} className="text-[#c9ff99]" />
                            Assets 资源对象
                          </span>
                          <span className="text-white/26">12 并发下载</span>
                        </div>
                      </div>
                      <p className="mt-2.5 text-[8px] leading-4 text-white/30">
                        完整解析版本规则、系统条件与继承关系；安装状态仅绑定到当前实例，公共
                        Libraries 与 Assets 自动复用。
                      </p>
                    </div>
                  )}

                  {installError && (
                    <div
                      role="alert"
                      className="mt-2.5 flex items-start gap-2 rounded-[13px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[8px] leading-4 text-[#ffc0b6]"
                    >
                      <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">{installError}</span>
                    </div>
                  )}
                </div>

                <div className="shrink-0">
                  <button
                    type="button"
                    onClick={() => void startInstall()}
                    disabled={!selectedInstance || jobRunning}
                    className="flex h-10 w-full items-center justify-center gap-2 rounded-[14px] bg-[#b8ff80] px-4 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:translate-y-0"
                  >
                    {selectedInstalled ? (
                      <RefreshCw size={14} />
                    ) : (
                      <HardDrive size={14} />
                    )}
                    {!selectedInstance
                      ? "先创建或选择实例"
                      : selectedInstalled
                        ? "重新校验 / 修复安装"
                        : "安装到此实例"}
                    {selectedInstance && <span className="text-[9px] opacity-60">→</span>}
                  </button>
                  <p className="mt-1.5 text-center text-[8px] leading-4 text-white/28">
                    不会下载 Fabric / Forge，也不会启动游戏或执行 Java
                  </p>
                </div>
              </div>
            )}
          </aside>
        </div>
      ) : null}
    </section>
  );
}
