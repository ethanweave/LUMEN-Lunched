import {
  AlertTriangle,
  Archive,
  BadgeCheck,
  Check,
  ChevronDown,
  Download,
  ExternalLink,
  FileUp,
  FolderOpen,
  HardDrive,
  Info,
  LoaderCircle,
  PackageOpen,
  RefreshCw,
  Search,
  ShieldAlert,
  Sparkles,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { formatUpdatedAt } from "../instancePresentation";
import { getErrorMessage } from "../lib/instanceApi";
import {
  cancelModpackOperation,
  checkModpackUpdates,
  exportModpack,
  inspectModpackArchive,
  listInstalledModpacks,
  searchModrinthModpacks,
  subscribeModpackProgress,
} from "../lib/modpackApi";
import type {
  InstalledModpack,
  ModpackArchiveInspection,
  ModpackInstallResult,
  ModpackInstallSnapshot,
  ModpackSearchHit,
  ModpackUpdateInfo,
  ModpackUpdateResult,
} from "../types";
import {
  ModpackDetailDialog,
  ModpackImportDialog,
  ModpackUpdateDialog,
} from "./ModpackDialogs";
import {
  LoaderBadges,
  ModpackIcon,
  formatBytes,
  formatCount,
  formatLoaderVersion,
  formatPackSource,
  isLoaderListSupported,
  safeFileName,
} from "./ModpackShared";
import { InnerHeader } from "./InnerHeader";

type LoaderFilter = "all" | "fabric" | "quilt" | "forge";
type ModpackTab = "browse" | "installed";

interface ModpacksViewProps {
  selectedInstanceId: string | null;
  runningInstanceId: string | null;
  onRefreshInstances: () => Promise<void>;
  onSelectInstance: (instanceId: string) => Promise<void>;
  onOpenInstances: () => void;
  onNotify: (message: string, detail?: string) => void;
}

const PAGE_SIZE = 12;
const loaderFilters: Array<{ id: LoaderFilter; label: string }> = [
  { id: "all", label: "全部加载器" },
  { id: "fabric", label: "Fabric" },
  { id: "quilt", label: "Quilt" },
  { id: "forge", label: "Forge" },
];

function upsertInstalled(
  current: InstalledModpack[],
  pack: InstalledModpack,
) {
  const index = current.findIndex(
    (item) => item.instanceId === pack.instanceId,
  );
  if (index < 0) return [pack, ...current];
  const next = [...current];
  next[index] = pack;
  return next;
}

interface InstalledModpackRowProps {
  pack: InstalledModpack;
  info: ModpackUpdateInfo | null;
  updateChecking: boolean;
  isRunning: boolean;
  isSelected: boolean;
  selecting: boolean;
  exportBusy: boolean;
  exportProgress: ModpackInstallSnapshot | null;
  actionsDisabled: boolean;
  cancellingExport: boolean;
  onUpdate: () => void;
  onRetryCheck: () => void;
  onExport: () => void;
  onCancelExport: () => void;
  onOpen: () => void;
}

function InstalledModpackRow({
  pack,
  info,
  updateChecking,
  isRunning,
  isSelected,
  selecting,
  exportBusy,
  exportProgress,
  actionsDisabled,
  cancellingExport,
  onUpdate,
  onRetryCheck,
  onExport,
  onCancelExport,
  onOpen,
}: InstalledModpackRowProps) {
  const hasUpdateSource = Boolean(pack.projectId && pack.versionId);
  const exportPercent = Math.max(
    0,
    Math.min(100, exportProgress?.percent ?? 0),
  );

  return (
    <article className="rounded-[23px] border border-white/9 bg-[#07120f]/64 p-4 shadow-[0_20px_58px_rgba(0,0,0,.24)] backdrop-blur-2xl transition hover:border-white/16">
      <div className="flex flex-wrap items-center gap-4">
        <ModpackIcon
          source={pack.iconUrl}
          alt={pack.title}
          className="size-[68px] rounded-[20px] border border-white/11"
        />
        <div className="min-w-[260px] flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="truncate text-[15px] font-semibold tracking-[-0.02em] text-white/94">
              {pack.title}
            </h3>
            <span className="rounded-full border border-white/8 bg-white/[0.035] px-2 py-0.5 font-mono text-[8px] text-white/48">
              {pack.versionNumber}
            </span>
            <span className="rounded-full border border-white/8 bg-black/18 px-2 py-0.5 text-[7px] font-semibold text-white/42">
              {formatPackSource(pack.source)}
            </span>
            {isSelected && (
              <span className="flex items-center gap-1 rounded-full border border-[#c5ff91]/16 bg-[#a8f57a]/8 px-2 py-0.5 text-[7px] font-semibold text-[#d2ffa2]">
                <span className="size-1 rounded-full bg-[#b8ff7f]" />
                当前实例
              </span>
            )}
            {isRunning && (
              <span className="rounded-full border border-[#ffd08d]/16 bg-[#ffd08d]/8 px-2 py-0.5 text-[7px] font-semibold text-[#ffe0aa]">
                运行中
              </span>
            )}
          </div>

          <div className="mt-2 flex flex-wrap items-center gap-2 text-[8px] text-white/34">
            <span className="max-w-[230px] truncate text-white/52">
              实例「{pack.instanceName}」
            </span>
            <span className="size-0.5 rounded-full bg-white/20" />
            <span>Minecraft {pack.minecraftVersion}</span>
            <span className="size-0.5 rounded-full bg-white/20" />
            <span>{formatLoaderVersion(pack.loader, pack.loaderVersion)}</span>
            <span className="size-0.5 rounded-full bg-white/20" />
            <span>
              {pack.fileCount} 个文件 · {formatBytes(pack.totalBytes)}
            </span>
            <span className="size-0.5 rounded-full bg-white/20" />
            <span>{formatUpdatedAt(pack.updatedAt)}</span>
          </div>

          <div className="mt-2.5 flex flex-wrap items-center gap-2 text-[8px]">
            {!hasUpdateSource ? (
              <>
                <span className="flex items-center gap-1.5 rounded-full border border-white/8 bg-white/[0.03] px-2.5 py-1 text-white/46">
                  <Info size={10} />
                  本地导入 · 无更新源
                </span>
                <span className="text-white/28">
                  可继续导出为 .mrpack，但不会连接 Modrinth 检查更新
                </span>
              </>
            ) : info?.error ? (
              <>
                <span
                  className="flex max-w-[420px] items-center gap-1.5 truncate rounded-full border border-[#ff9585]/16 bg-[#ff7d6c]/8 px-2.5 py-1 text-[#ffc0b6]"
                  title={info.error}
                >
                  <AlertTriangle size={10} className="shrink-0" />
                  更新检查失败 · {info.error}
                </span>
              </>
            ) : updateChecking && !info ? (
              <span className="flex items-center gap-1.5 rounded-full border border-white/8 bg-white/[0.03] px-2.5 py-1 text-white/42">
                <LoaderCircle size={10} className="animate-spin text-[#c9ff99]" />
                正在检查 Modrinth 更新…
              </span>
            ) : info?.updateAvailable ? (
              <>
                <span className="flex items-center gap-1.5 rounded-full border border-[#ffd08d]/16 bg-[#ffd08d]/8 px-2.5 py-1 font-semibold text-[#ffe0aa]">
                  <RefreshCw size={10} />
                  可更新至 {info.latestVersionNumber ?? "新版本"}
                </span>
                <span className="text-white/28">
                  当前 {info.currentVersionNumber ?? pack.versionNumber} · 存档与自定义文件将保留
                </span>
              </>
            ) : info ? (
              <>
                <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/8 px-2.5 py-1 font-semibold text-[#d2ffa2]">
                  <BadgeCheck size={10} />
                  已是最新
                </span>
                <span className="text-white/28">
                  已检查 Modrinth 发布版本
                </span>
              </>
            ) : (
              <span className="flex items-center gap-1.5 rounded-full border border-white/8 bg-white/[0.03] px-2.5 py-1 text-white/42">
                <Info size={10} />
                {updateChecking ? "正在检查更新…" : "尚未检查更新"}
              </span>
            )}
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center justify-end gap-2">
          <button
            type="button"
            onClick={onOpen}
            disabled={selecting || exportBusy}
            className="flex h-10 items-center gap-1.5 rounded-[13px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/62 transition hover:border-white/16 hover:bg-white/[0.075] hover:text-white disabled:cursor-wait disabled:opacity-45"
          >
            {selecting ? (
              <LoaderCircle size={13} className="animate-spin" />
            ) : (
              <FolderOpen size={13} />
            )}
            打开实例
          </button>

          {hasUpdateSource &&
            (info?.updateAvailable ? (
              <button
                type="button"
                onClick={onUpdate}
                disabled={isRunning || actionsDisabled}
                title={
                  isRunning
                    ? "实例正在运行 Minecraft，停止游戏后才能更新"
                    : `更新至 ${info.latestVersionNumber ?? "最新版本"}`
                }
                className="flex h-10 items-center gap-1.5 rounded-[13px] bg-[#b8ff80] px-3.5 text-[9px] font-bold text-[#0a1b13] shadow-[0_10px_24px_rgba(150,240,110,.14)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:translate-y-0"
              >
                {isRunning ? (
                  <ShieldAlert size={13} />
                ) : (
                  <RefreshCw size={13} />
                )}
                {isRunning ? "运行中" : "更新"}
              </button>
            ) : info?.error ? (
              <button
                type="button"
                onClick={onRetryCheck}
                disabled={updateChecking}
                className="flex h-10 items-center gap-1.5 rounded-[13px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/58 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-45"
              >
                <RefreshCw
                  size={13}
                  className={updateChecking ? "animate-spin" : ""}
                />
                重试检查
              </button>
            ) : info && !info.updateAvailable ? (
              <span className="flex h-10 items-center gap-1.5 rounded-[13px] border border-[#c5ff91]/12 bg-[#a8f57a]/[0.045] px-3.5 text-[9px] font-semibold text-[#d2ffa2]/72">
                <Check size={13} />
                已是最新
              </span>
            ) : (
              <button
                type="button"
                onClick={onRetryCheck}
                disabled={updateChecking}
                className="flex h-10 items-center gap-1.5 rounded-[13px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/58 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-45"
              >
                {updateChecking ? (
                  <LoaderCircle size={13} className="animate-spin" />
                ) : (
                  <RefreshCw size={13} />
                )}
                {updateChecking ? "检查中…" : "检查更新"}
              </button>
            ))}

          <button
            type="button"
            onClick={onExport}
            disabled={actionsDisabled || exportBusy}
            title="导出为 Modrinth .mrpack"
            className="flex h-10 items-center gap-1.5 rounded-[13px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/62 transition hover:border-[#c5ff91]/18 hover:bg-[#a8f57a]/8 hover:text-[#d8ffab] disabled:cursor-wait disabled:opacity-45"
          >
            {exportBusy ? (
              <LoaderCircle size={13} className="animate-spin" />
            ) : (
              <Archive size={13} />
            )}
            {exportBusy ? "正在导出…" : "导出 .mrpack"}
          </button>
        </div>
      </div>

      {exportBusy && (
        <div
          role="status"
          aria-live="polite"
          className="mt-3 rounded-[14px] border border-white/[0.07] bg-black/18 px-3.5 py-3"
        >
          <div className="flex items-center gap-2.5 text-[9px] text-white/58">
            {exportProgress?.error ? (
              <AlertTriangle
                size={13}
                className="shrink-0 text-[#ffb0a5]"
              />
            ) : (
              <LoaderCircle
                size={13}
                className="shrink-0 animate-spin text-[#c9ff99]"
              />
            )}
            <span className="min-w-0 flex-1 truncate">
              {exportProgress?.message ?? "正在打包整合包清单、Mod 与 overrides…"}
            </span>
            <span className="font-display text-[8px] text-white/38">
              {Math.round(exportPercent)}%
            </span>
            <button
              type="button"
              onClick={onCancelExport}
              disabled={cancellingExport}
              className="rounded-full border border-white/10 bg-white/[0.04] px-2.5 py-1 text-[8px] font-semibold text-white/52 transition hover:bg-white/[0.08] hover:text-white disabled:cursor-wait disabled:opacity-45"
            >
              {cancellingExport ? "正在取消…" : "取消导出"}
            </button>
          </div>
          <div className="mt-2 h-1 overflow-hidden rounded-full bg-white/[0.07]">
            <div
              className="h-full rounded-full bg-gradient-to-r from-[#7fdc83] via-[#b7ff7f] to-[#d9ff9e] transition-all duration-300"
              style={{ width: `${exportPercent}%` }}
            />
          </div>
        </div>
      )}
    </article>
  );
}

export function ModpacksView({
  selectedInstanceId,
  runningInstanceId,
  onRefreshInstances,
  onSelectInstance,
  onOpenInstances,
  onNotify,
}: ModpacksViewProps) {
  const [tab, setTab] = useState<ModpackTab>("browse");
  const [query, setQuery] = useState("");
  const [loaderFilter, setLoaderFilter] = useState<LoaderFilter>("all");
  const [gameVersionFilter, setGameVersionFilter] = useState("");
  const [hits, setHits] = useState<ModpackSearchHit[]>([]);
  const [totalHits, setTotalHits] = useState(0);
  const [searchLoading, setSearchLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [detailProjectId, setDetailProjectId] = useState<string | null>(null);
  const [installed, setInstalled] = useState<InstalledModpack[]>([]);
  const [installedLoading, setInstalledLoading] = useState(false);
  const [installedError, setInstalledError] = useState<string | null>(null);
  const [updateInfo, setUpdateInfo] = useState<
    Record<string, ModpackUpdateInfo>
  >({});
  const [updateChecking, setUpdateChecking] = useState(false);
  const [updatesError, setUpdatesError] = useState<string | null>(null);
  const [importingInspect, setImportingInspect] = useState(false);
  const [importTarget, setImportTarget] = useState<{
    path: string;
    inspection: ModpackArchiveInspection;
  } | null>(null);
  const [updateTarget, setUpdateTarget] = useState<{
    pack: InstalledModpack;
    info: ModpackUpdateInfo;
  } | null>(null);
  const [exportingInstanceId, setExportingInstanceId] = useState<string | null>(
    null,
  );
  const [cancellingExport, setCancellingExport] = useState(false);
  const [selectingInstanceId, setSelectingInstanceId] = useState<string | null>(
    null,
  );
  const [operationProgress, setOperationProgress] =
    useState<ModpackInstallSnapshot | null>(null);
  const searchSequence = useRef(0);
  const installedSequence = useRef(0);
  const updateSequence = useRef(0);
  const searchTimerRef = useRef<number | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void subscribeModpackProgress((snapshot) => {
      if (!disposed) setOperationProgress(snapshot);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    return () => {
      if (searchTimerRef.current !== null) {
        window.clearTimeout(searchTimerRef.current);
        searchTimerRef.current = null;
      }
      searchSequence.current += 1;
      installedSequence.current += 1;
      updateSequence.current += 1;
    };
  }, []);

  useEffect(() => {
    searchSequence.current += 1;
    setHits([]);
    setTotalHits(0);
    setSearchError(null);
    setSearchLoading(true);
    if (searchTimerRef.current !== null) {
      window.clearTimeout(searchTimerRef.current);
    }
    searchTimerRef.current = window.setTimeout(
      () => {
        searchTimerRef.current = null;
        void performSearch(0, false);
      },
      query.trim() ? 420 : 0,
    );
    return () => {
      if (searchTimerRef.current !== null) {
        window.clearTimeout(searchTimerRef.current);
        searchTimerRef.current = null;
      }
    };
    // Search filters intentionally define the request snapshot.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, loaderFilter, gameVersionFilter]);

  async function performSearch(offset: number, append: boolean) {
    if (searchTimerRef.current !== null) {
      window.clearTimeout(searchTimerRef.current);
      searchTimerRef.current = null;
    }
    const sequence = ++searchSequence.current;
    if (append) setLoadingMore(true);
    else setSearchLoading(true);
    setSearchError(null);
    try {
      const loader = loaderFilter === "all" ? null : loaderFilter;
      const gameVersion = gameVersionFilter.trim() || null;
      const result = await searchModrinthModpacks(
        query.trim(),
        offset,
        PAGE_SIZE,
        loader,
        gameVersion,
      );
      if (searchSequence.current !== sequence) return;
      setHits((current) =>
        append
          ? [
              ...current,
              ...result.hits.filter(
                (hit) =>
                  !current.some(
                    (existing) => existing.projectId === hit.projectId,
                  ),
              ),
            ]
          : result.hits,
      );
      setTotalHits(result.totalHits);
    } catch (error) {
      if (searchSequence.current === sequence) {
        if (!append) setHits([]);
        setSearchError(getErrorMessage(error));
      }
    } finally {
      if (searchSequence.current === sequence) {
        setSearchLoading(false);
        setLoadingMore(false);
      }
    }
  }

  async function refreshInstalled(checkUpdates = true) {
    const sequence = ++installedSequence.current;
    setInstalledLoading(true);
    setInstalledError(null);
    let loaded = false;
    try {
      const packs = await listInstalledModpacks();
      if (installedSequence.current !== sequence) return;
      setInstalled(packs);
      loaded = true;
    } catch (error) {
      if (installedSequence.current === sequence) {
        setInstalledError(getErrorMessage(error));
      }
    } finally {
      if (installedSequence.current === sequence) {
        setInstalledLoading(false);
      }
    }
    if (loaded && checkUpdates) void refreshUpdates();
  }

  async function refreshUpdates() {
    const sequence = ++updateSequence.current;
    setUpdateChecking(true);
    setUpdatesError(null);
    try {
      const infos = await checkModpackUpdates();
      if (updateSequence.current !== sequence) return;
      setUpdateInfo(
        Object.fromEntries(
          infos.map((info) => [info.instanceId, info] as const),
        ),
      );
    } catch (error) {
      if (updateSequence.current === sequence) {
        setUpdatesError(getErrorMessage(error));
      }
    } finally {
      if (updateSequence.current === sequence) {
        setUpdateChecking(false);
      }
    }
  }

  function changeTab(nextTab: ModpackTab) {
    setTab(nextTab);
    if (nextTab === "installed") void refreshInstalled(true);
  }

  async function handleSearchSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await performSearch(0, false);
  }

  async function handleImportPick() {
    if (importingInspect) return;
    let selected: string | string[] | null;
    try {
      selected = await openDialog({
        title: "选择 Modrinth 整合包",
        multiple: false,
        directory: false,
        filters: [
          { name: "Modrinth 整合包", extensions: ["mrpack"] },
        ],
      });
    } catch (error) {
      onNotify("无法打开文件选择窗口", getErrorMessage(error));
      return;
    }
    const path = Array.isArray(selected) ? selected[0] : selected;
    if (!path) return;

    setImportingInspect(true);
    setOperationProgress(null);
    try {
      const inspection = await inspectModpackArchive(path);
      setImportTarget({ path, inspection });
    } catch (error) {
      onNotify("无法读取整合包", getErrorMessage(error));
    } finally {
      setImportingInspect(false);
    }
  }

  async function syncCreatedPack(
    result: ModpackInstallResult,
    operation: "install" | "import",
  ) {
    setDetailProjectId(null);
    setImportTarget(null);
    setOperationProgress(null);
    setInstalled((current) => upsertInstalled(current, result.pack));
    setTab("installed");
    void refreshInstalled(false);
    void refreshUpdates();

    let syncError: string | null = null;
    try {
      await onRefreshInstances();
    } catch (error) {
      syncError = getErrorMessage(error);
    }
    try {
      await onSelectInstance(result.instanceId);
    } catch (error) {
      syncError ??= getErrorMessage(error);
    }

    const warningDetail =
      result.warnings.length > 0
        ? ` · ${result.warnings.length} 条提示`
        : "";
    if (operation === "install") {
      onNotify(
        `已安装整合包「${result.pack.title}」`,
        `${result.pack.instanceName} · MC ${result.pack.minecraftVersion} · ${formatLoaderVersion(result.pack.loader, result.pack.loaderVersion)}${warningDetail}`,
      );
    } else {
      onNotify(
        `已导入整合包「${result.pack.title}」`,
        `${result.pack.instanceName} · ${result.filesDownloaded} 个文件 · ${result.overridesApplied} 项覆盖${warningDetail}`,
      );
    }
    if (syncError) onNotify("实例状态同步失败", syncError);
  }

  async function handleUpdated(result: ModpackUpdateResult) {
    setUpdateTarget(null);
    setOperationProgress(null);
    setInstalled((current) => upsertInstalled(current, result.pack));
    setUpdateInfo((current) => {
      const previous = current[result.pack.instanceId];
      if (!previous) return current;
      return {
        ...current,
        [result.pack.instanceId]: {
          ...previous,
          instanceName: result.pack.instanceName,
          currentVersionId: result.pack.versionId,
          currentVersionNumber: result.pack.versionNumber,
          latestVersionId: result.pack.versionId,
          latestVersionNumber: result.pack.versionNumber,
          updateAvailable: false,
          error: null,
        },
      };
    });
    void refreshInstalled(false);
    void refreshUpdates();

    let syncError: string | null = null;
    try {
      await onRefreshInstances();
    } catch (error) {
      syncError = getErrorMessage(error);
    }

    const summary = `新增 ${result.addedFiles} · 更新 ${result.updatedFiles} · 移除 ${result.removedFiles} · 保留自定义 ${result.preservedFiles}`;
    const warningDetail =
      result.warnings.length > 0
        ? ` · ${result.warnings.length} 条提示`
        : "";
    const backupDetail = result.backupPath
      ? ` · 自定义文件备份：${result.backupPath}`
      : "";
    onNotify(
      `整合包「${result.pack.title}」已更新至 ${result.pack.versionNumber}`,
      `${summary}${warningDetail}${backupDetail}`,
    );
    if (syncError) onNotify("实例状态同步失败", syncError);
  }

  async function handleExport(pack: InstalledModpack) {
    if (exportingInstanceId) return;
    const defaultName = `${safeFileName(pack.slug ?? pack.title)}-${safeFileName(pack.versionNumber)}.mrpack`;
    let destination: string | null;
    try {
      destination = await saveDialog({
        title: "导出 Modrinth 整合包",
        defaultPath: defaultName,
        filters: [
          { name: "Modrinth 整合包", extensions: ["mrpack"] },
        ],
      });
    } catch (error) {
      onNotify("无法打开保存窗口", getErrorMessage(error));
      return;
    }
    if (!destination) return;

    setExportingInstanceId(pack.instanceId);
    setCancellingExport(false);
    setOperationProgress(null);
    try {
      const result = await exportModpack(pack.instanceId, destination);
      onNotify(
        `整合包「${pack.title}」已导出`,
        `${result.fileName} · ${result.files} 个文件 · ${formatBytes(result.totalBytes)}${result.warnings.length > 0 ? ` · ${result.warnings.length} 条提示` : ""}`,
      );
    } catch (error) {
      onNotify("导出整合包失败", getErrorMessage(error));
    } finally {
      setExportingInstanceId(null);
      setCancellingExport(false);
      setOperationProgress(null);
    }
  }

  async function handleCancelExport() {
    if (!exportingInstanceId || cancellingExport) return;
    setCancellingExport(true);
    try {
      const cancelled = await cancelModpackOperation();
      if (!cancelled) setCancellingExport(false);
    } catch (error) {
      onNotify("取消导出失败", getErrorMessage(error));
      setCancellingExport(false);
    }
  }

  async function handleOpenInstance(pack: InstalledModpack) {
    if (selectingInstanceId) return;
    setSelectingInstanceId(pack.instanceId);
    try {
      await onSelectInstance(pack.instanceId);
      onOpenInstances();
    } catch (error) {
      onNotify("切换实例失败", getErrorMessage(error));
    } finally {
      setSelectingInstanceId(null);
    }
  }

  function handleOpenUpdate(pack: InstalledModpack) {
    if (runningInstanceId === pack.instanceId) {
      onNotify(
        "该实例正在运行 Minecraft",
        "请先停止游戏进程，再更新整合包文件",
      );
      return;
    }
    const info = updateInfo[pack.instanceId];
    if (!info?.updateAvailable || !info.latestVersionId) return;
    setOperationProgress(null);
    setUpdateTarget({ pack, info });
  }

  const installedProjectIds = new Set(
    installed
      .map((pack) => pack.projectId)
      .filter((projectId): projectId is string => Boolean(projectId)),
  );
  const activeUpdateTarget = updateTarget
    ? {
        pack: updateTarget.pack,
        info: updateInfo[updateTarget.pack.instanceId] ?? updateTarget.info,
      }
    : null;
  const exportProgress =
    operationProgress?.operation === "export" &&
    (operationProgress.instanceId === null ||
      operationProgress.instanceId === exportingInstanceId)
      ? operationProgress
      : null;

  return (
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 pb-36 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="MODPACK LIBRARY / MODRINTH"
        title="一整套世界，一次就位。"
        description="浏览 Modrinth 整合包，检查版本与加载器兼容性，在独立实例中安全安装。也可以导入本地 .mrpack、检查更新并导出备份；支持 Vanilla、Fabric、Quilt 与 Forge。"
        action={
          <button
            type="button"
            onClick={() => void handleImportPick()}
            disabled={importingInspect}
            className="flex h-11 items-center gap-2 rounded-[15px] border border-white/12 bg-[#b5ff7f]/10 px-4 text-[11px] font-semibold text-[#ddffbc] backdrop-blur-xl transition hover:border-[#c8ff9c]/28 hover:bg-[#b5ff7f]/16 hover:text-white disabled:cursor-wait disabled:opacity-55"
          >
            {importingInspect ? (
              <LoaderCircle size={15} className="animate-spin" />
            ) : (
              <FileUp size={15} strokeWidth={2} />
            )}
            {importingInspect ? "正在检查…" : "导入 .mrpack"}
          </button>
        }
      />

      <div className="view-enter mt-7 flex flex-wrap items-center justify-between gap-4 rounded-[21px] border border-white/[0.075] bg-[#07120f]/58 px-4 py-3 shadow-[0_18px_50px_rgba(0,0,0,.2)] backdrop-blur-2xl">
        <div className="flex flex-wrap items-center gap-3">
          <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/16 bg-[#a8f57a]/8 px-3 py-1.5 text-[9px] font-semibold text-[#d5ffa8]">
            <PackageOpen size={12} />
            支持 Fabric / Quilt / Forge
          </span>
          {tab === "browse" ? (
            <span className="text-[9px] text-white/32">
              安装自动创建独立实例 · NeoForge 会被明确标记并阻止
            </span>
          ) : (
            <span className="text-[9px] text-white/32">
              已安装 {installed.length} 个整合包 · 更新保留存档与自定义文件
            </span>
          )}
        </div>
        <div
          role="tablist"
          aria-label="整合包页面"
          className="flex items-center gap-2 rounded-[15px] border border-white/[0.075] bg-black/18 p-1"
        >
          <button
            type="button"
            role="tab"
            aria-selected={tab === "browse"}
            onClick={() => changeTab("browse")}
            className={`flex h-8 items-center gap-1.5 rounded-[11px] px-3.5 text-[9px] font-semibold transition ${
              tab === "browse"
                ? "bg-[#b8ff80] text-[#0a1b13]"
                : "text-white/48 hover:text-white/80"
            }`}
          >
            <Search size={12} />
            浏览 Modrinth
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "installed"}
            onClick={() => changeTab("installed")}
            className={`flex h-8 items-center gap-1.5 rounded-[11px] px-3.5 text-[9px] font-semibold transition ${
              tab === "installed"
                ? "bg-[#b8ff80] text-[#0a1b13]"
                : "text-white/48 hover:text-white/80"
            }`}
          >
            <Archive size={12} />
            已安装
            <span
              className={`rounded-full px-1.5 py-0.5 text-[7px] ${
                tab === "installed"
                  ? "bg-[#0a1b13]/12"
                  : "bg-white/[0.055]"
              }`}
            >
              {installed.length}
            </span>
          </button>
        </div>
      </div>

      {tab === "browse" ? (
        <div className="view-enter mt-4">
          <form
            onSubmit={(event) => void handleSearchSubmit(event)}
            className="flex items-center gap-2.5"
          >
            <div className="relative min-w-0 flex-1">
              <Search
                size={16}
                className="pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-white/34"
              />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                aria-label="搜索 Modrinth 整合包"
                placeholder="搜索 Modrinth 整合包 — 例如 Fabulously Optimized、Simply Optimized…"
                autoComplete="off"
                spellCheck={false}
                className="h-12 w-full rounded-[16px] border border-white/10 bg-[#06100d]/68 pr-4 pl-10 text-[11px] font-medium text-white outline-none backdrop-blur-xl transition placeholder:text-white/24 focus:border-[#b8ff80]/32 focus:bg-[#06100d]/82"
              />
            </div>
            <button
              type="submit"
              disabled={searchLoading}
              className="flex h-12 shrink-0 items-center gap-2 rounded-[16px] bg-[#b8ff80] px-5 text-[10px] font-bold text-[#0a1b13] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-60"
            >
              {searchLoading ? (
                <LoaderCircle size={14} className="animate-spin" />
              ) : (
                <Search size={14} />
              )}
              搜索
            </button>
            <button
              type="button"
              onClick={() => {
                setQuery("");
                setLoaderFilter("all");
                setGameVersionFilter("");
              }}
              disabled={
                searchLoading ||
                (!query && loaderFilter === "all" && !gameVersionFilter)
              }
              aria-label="清空搜索与筛选"
              className="grid h-12 w-12 shrink-0 place-items-center rounded-[16px] border border-white/9 bg-white/[0.035] text-white/42 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-25"
            >
              <X size={15} />
            </button>
          </form>

          <div className="mt-3 flex flex-wrap items-center gap-2.5">
            <div
              role="group"
              aria-label="按加载器筛选"
              className="flex items-center gap-1 rounded-[13px] border border-white/9 bg-black/20 p-1 backdrop-blur-xl"
            >
              {loaderFilters.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  aria-pressed={loaderFilter === item.id}
                  onClick={() => setLoaderFilter(item.id)}
                  className={`rounded-[10px] px-3 py-1.5 text-[9px] font-semibold transition ${
                    loaderFilter === item.id
                      ? "bg-[#a8f57a]/12 text-[#d4ffa7] shadow-[inset_0_0_0_1px_rgba(190,255,140,.15)]"
                      : "text-white/42 hover:bg-white/[0.045] hover:text-white/78"
                  }`}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <label className="flex h-9 items-center gap-2 rounded-[13px] border border-white/9 bg-black/20 px-3 backdrop-blur-xl transition focus-within:border-[#b8ff80]/32">
              <span className="shrink-0 text-[8px] font-semibold tracking-[0.06em] text-white/34">
                MC 版本
              </span>
              <input
                value={gameVersionFilter}
                onChange={(event) => setGameVersionFilter(event.target.value)}
                aria-label="按 Minecraft 版本筛选"
                placeholder="全部"
                autoComplete="off"
                spellCheck={false}
                className="w-[74px] bg-transparent text-[9px] font-medium text-white outline-none placeholder:text-white/24"
              />
              {gameVersionFilter && (
                <button
                  type="button"
                  aria-label="清空 Minecraft 版本筛选"
                  onClick={() => setGameVersionFilter("")}
                  className="text-white/34 transition hover:text-white"
                >
                  <X size={11} />
                </button>
              )}
            </label>
            <span className="ml-auto flex items-center gap-2 text-[9px] text-white/34">
              {query.trim() ? (
                <span>
                  「{query.trim()}」共 {totalHits} 个结果
                </span>
              ) : (
                <span>当前热门整合包 · {totalHits} 个结果</span>
              )}
              <button
                type="button"
                onClick={() => void performSearch(0, false)}
                disabled={searchLoading}
                className="flex items-center gap-1.5 text-[9px] font-medium text-white/40 transition hover:text-[#d4ffa7] disabled:opacity-35"
              >
                <RefreshCw
                  size={11}
                  className={searchLoading ? "animate-spin" : ""}
                />
                刷新
              </button>
            </span>
          </div>

          {searchError ? (
            <div
              role="alert"
              className="mt-4 flex flex-wrap items-center justify-between gap-4 rounded-[20px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 p-4 text-[10px] leading-5 text-[#ffc0b6]"
            >
              <span className="flex items-start gap-3">
                <AlertTriangle size={16} className="mt-0.5 shrink-0" />
                <span>
                  <strong className="block font-semibold">
                    无法连接 Modrinth
                  </strong>
                  <span className="mt-0.5 block">{searchError}</span>
                </span>
              </span>
              <button
                type="button"
                onClick={() => void performSearch(0, false)}
                className="flex h-9 items-center gap-1.5 rounded-[12px] border border-white/10 bg-white/[0.05] px-3.5 text-[9px] font-semibold text-white/70 transition hover:bg-white/10 hover:text-white"
              >
                <RefreshCw size={12} />
                重试
              </button>
            </div>
          ) : searchLoading && hits.length === 0 ? (
            <div className="mt-4 grid grid-cols-2 gap-3.5">
              {Array.from({ length: 6 }).map((_, index) => (
                <div
                  key={index}
                  className="flex h-[154px] animate-pulse items-start gap-4 rounded-[21px] border border-white/[0.06] bg-[#07120f]/48 p-4"
                >
                  <span className="size-[68px] shrink-0 rounded-[19px] bg-white/[0.055]" />
                  <span className="flex-1 space-y-2.5">
                    <span className="block h-3 w-1/2 rounded bg-white/[0.07]" />
                    <span className="block h-2 w-full rounded bg-white/[0.04]" />
                    <span className="block h-2 w-3/4 rounded bg-white/[0.04]" />
                    <span className="block h-2 w-2/5 rounded bg-white/[0.04]" />
                  </span>
                </div>
              ))}
            </div>
          ) : hits.length === 0 ? (
            <div className="mt-4 flex min-h-[270px] flex-col items-center justify-center rounded-[24px] border border-dashed border-white/11 bg-[#07120f]/40 px-8 text-center">
              <span className="grid size-14 place-items-center rounded-[19px] border border-white/8 bg-white/[0.035] text-white/30">
                <PackageOpen size={23} />
              </span>
              <strong className="mt-3 text-[14px] font-semibold text-white/72">
                没有找到匹配的整合包
              </strong>
              <span className="mt-1 max-w-[420px] text-[9px] leading-5 text-white/34">
                尝试其他关键词或切换加载器筛选；当前启动器支持 Vanilla /
                Fabric / Quilt / Forge 整合包。
              </span>
              {(query || loaderFilter !== "all" || gameVersionFilter) && (
                <button
                  type="button"
                  onClick={() => {
                    setQuery("");
                    setLoaderFilter("all");
                    setGameVersionFilter("");
                  }}
                  className="mt-4 rounded-[12px] border border-white/10 bg-white/[0.05] px-3.5 py-2 text-[9px] font-semibold text-white/68 transition hover:bg-white/[0.09] hover:text-white"
                >
                  重置搜索与筛选
                </button>
              )}
            </div>
          ) : (
            <>
              <div className="mt-4 grid grid-cols-2 gap-3.5">
                {hits.map((hit, index) => {
                  const installedMatch = installedProjectIds.has(
                    hit.projectId,
                  );
                  const supported = isLoaderListSupported(hit.loaders);
                  return (
                    <button
                      key={hit.projectId}
                      type="button"
                      onClick={() => {
                        setOperationProgress(null);
                        setDetailProjectId(hit.projectId);
                      }}
                      className="view-card-enter group relative flex min-h-[154px] items-start gap-4 rounded-[21px] border border-white/9 bg-[#07120f]/60 p-4 text-left shadow-[0_18px_50px_rgba(0,0,0,.22)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-[#c5ff91]/22 hover:bg-[#07120f]/78"
                      style={{
                        animationDelay: `${Math.min(index, 8) * 35}ms`,
                      }}
                    >
                      <ModpackIcon
                        source={hit.iconUrl}
                        alt={hit.title}
                        className="size-[68px] rounded-[19px] border border-white/11"
                      />
                      <span className="min-w-0 flex-1">
                        <span className="flex items-start justify-between gap-2">
                          <span className="min-w-0">
                            <strong className="block truncate text-[14px] font-semibold tracking-[-0.015em] text-white/92">
                              {hit.title}
                            </strong>
                            <span className="mt-0.5 block truncate text-[8px] text-white/32">
                              by {hit.author} · {hit.slug}
                            </span>
                          </span>
                          {installedMatch ? (
                            <span className="flex shrink-0 items-center gap-1 rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/8 px-2 py-0.5 text-[7px] font-semibold text-[#d3ffa3]">
                              <Check size={9} />
                              已安装
                            </span>
                          ) : !supported ? (
                            <span className="flex shrink-0 items-center gap-1 rounded-full border border-[#ffd08d]/16 bg-[#ffd08d]/8 px-2 py-0.5 text-[7px] font-semibold text-[#ffe0aa]">
                              <ShieldAlert size={9} />
                              暂不支持
                            </span>
                          ) : (
                            <span className="grid size-7 shrink-0 place-items-center rounded-full border border-white/8 text-white/26 transition group-hover:border-[#c5ff91]/22 group-hover:text-[#d3ffa3]">
                              <ExternalLink size={11} />
                            </span>
                          )}
                        </span>
                        <span className="mt-2 line-clamp-2 text-[9px] leading-[1.65] text-white/44">
                          {hit.description}
                        </span>
                        <span className="mt-2.5 flex flex-wrap items-center gap-1.5 text-[8px] text-white/30">
                          <span className="flex items-center gap-1 text-white/44">
                            <Download size={10} />
                            {formatCount(hit.downloads)}
                          </span>
                          <span className="size-0.5 rounded-full bg-white/20" />
                          <span className="flex flex-wrap gap-1">
                            <LoaderBadges loaders={hit.loaders} />
                          </span>
                          {hit.gameVersions.length > 0 && (
                            <>
                              <span className="size-0.5 rounded-full bg-white/20" />
                              <span className="truncate text-[#d2ffa2]/58">
                                MC{" "}
                                {hit.gameVersions.slice(0, 2).join(" / ")}
                                {hit.gameVersions.length > 2
                                  ? ` +${hit.gameVersions.length - 2}`
                                  : ""}
                              </span>
                            </>
                          )}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
              {hits.length < totalHits && (
                <div className="mt-5 flex justify-center">
                  <button
                    type="button"
                    onClick={() => void performSearch(hits.length, true)}
                    disabled={loadingMore}
                    className="flex h-10 items-center gap-2 rounded-[14px] border border-white/10 bg-white/[0.035] px-5 text-[9px] font-semibold text-white/58 transition hover:bg-white/[0.075] hover:text-white disabled:cursor-wait disabled:opacity-50"
                  >
                    {loadingMore ? (
                      <LoaderCircle size={13} className="animate-spin" />
                    ) : (
                      <ChevronDown size={13} />
                    )}
                    {loadingMore
                      ? "正在加载…"
                      : `加载更多 · 已显示 ${hits.length}/${totalHits}`}
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      ) : (
        <div className="view-enter mt-4">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div>
              <span className="text-[9px] font-bold tracking-[0.15em] text-[#c8fb98]/64">
                MANAGED MODPACKS / LOCAL INSTANCES
              </span>
              <p className="mt-1 text-[10px] text-white/38">
                由整合包管理的独立实例 · 更新保留存档，自定义冲突会先备份 ·{" "}
                {installed.length} 个
              </p>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => void refreshInstalled(false)}
                disabled={installedLoading}
                className="flex h-9 items-center gap-1.5 rounded-[12px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/48 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
              >
                <RefreshCw
                  size={12}
                  className={installedLoading ? "animate-spin" : ""}
                />
                刷新列表
              </button>
              <button
                type="button"
                onClick={() => void refreshUpdates()}
                disabled={updateChecking || installed.length === 0}
                className="flex h-9 items-center gap-1.5 rounded-[12px] border border-[#c5ff91]/14 bg-[#a8f57a]/[0.065] px-3.5 text-[9px] font-semibold text-[#d2ffa2]/82 transition hover:bg-[#a8f57a]/12 hover:text-white disabled:cursor-wait disabled:opacity-40"
              >
                {updateChecking ? (
                  <LoaderCircle size={12} className="animate-spin" />
                ) : (
                  <RefreshCw size={12} />
                )}
                {updateChecking ? "正在检查更新…" : "检查更新"}
              </button>
            </div>
          </div>

          {installedError && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{installedError}</span>
            </div>
          )}

          {updatesError && (
            <div
              role="alert"
              className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-[14px] border border-[#ffd08d]/18 bg-[#ffd08d]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffe0aa]"
            >
              <span className="flex min-w-0 items-start gap-2">
                <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                <span className="min-w-0 break-words">
                  检查更新失败：{updatesError}
                </span>
              </span>
              <button
                type="button"
                onClick={() => void refreshUpdates()}
                disabled={updateChecking}
                className="flex shrink-0 items-center gap-1.5 rounded-[10px] border border-white/10 bg-white/[0.05] px-2.5 py-1.5 text-[8px] font-semibold text-white/70 transition hover:bg-white/10 hover:text-white disabled:opacity-40"
              >
                <RefreshCw size={10} />
                重试
              </button>
            </div>
          )}

          {installedLoading && installed.length === 0 ? (
            <div className="mt-4 space-y-3">
              {Array.from({ length: 3 }).map((_, index) => (
                <div
                  key={index}
                  className="flex h-[132px] animate-pulse items-center gap-4 rounded-[23px] border border-white/[0.06] bg-[#07120f]/48 p-4"
                >
                  <span className="size-[68px] shrink-0 rounded-[20px] bg-white/[0.055]" />
                  <span className="flex-1 space-y-2.5">
                    <span className="block h-3 w-1/3 rounded bg-white/[0.07]" />
                    <span className="block h-2 w-2/3 rounded bg-white/[0.04]" />
                    <span className="block h-2 w-1/2 rounded bg-white/[0.04]" />
                  </span>
                </div>
              ))}
            </div>
          ) : installed.length === 0 ? (
            <div className="mt-4 flex min-h-[320px] flex-col items-center justify-center rounded-[26px] border border-dashed border-white/12 bg-[#07120f]/42 px-8 text-center backdrop-blur-xl">
              <span className="grid size-16 place-items-center rounded-[22px] border border-[#b8ff80]/14 bg-[#b8ff80]/7 text-[#cfff9e]">
                <PackageOpen size={26} strokeWidth={1.6} />
              </span>
              <h3 className="mt-4 text-[19px] font-semibold tracking-[-0.025em] text-white/86">
                还没有整合包实例
              </h3>
              <p className="mt-2 max-w-[420px] text-[10px] leading-5 text-white/40">
                从 Modrinth 安装一个兼容 Vanilla、Fabric、Quilt 或 Forge
                的整合包，或导入本地 .mrpack。LUMEN
                会为它创建独立实例，并在更新前保护存档与自定义文件。
              </p>
              <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
                <button
                  type="button"
                  onClick={() => changeTab("browse")}
                  className="flex h-10 items-center gap-2 rounded-[14px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
                >
                  <Search size={13} />
                  浏览 Modrinth
                </button>
                <button
                  type="button"
                  onClick={() => void handleImportPick()}
                  disabled={importingInspect}
                  className="flex h-10 items-center gap-2 rounded-[14px] border border-white/10 bg-white/[0.04] px-4 text-[10px] font-semibold text-white/64 transition hover:bg-white/[0.08] hover:text-white disabled:opacity-45"
                >
                  {importingInspect ? (
                    <LoaderCircle size={13} className="animate-spin" />
                  ) : (
                    <FileUp size={13} />
                  )}
                  导入 .mrpack
                </button>
              </div>
            </div>
          ) : (
            <div className="mt-4 space-y-3">
              {installed.map((pack) => (
                <InstalledModpackRow
                  key={pack.instanceId}
                  pack={pack}
                  info={updateInfo[pack.instanceId] ?? null}
                  updateChecking={updateChecking}
                  isRunning={runningInstanceId === pack.instanceId}
                  isSelected={selectedInstanceId === pack.instanceId}
                  selecting={selectingInstanceId === pack.instanceId}
                  exportBusy={exportingInstanceId === pack.instanceId}
                  exportProgress={
                    exportingInstanceId === pack.instanceId
                      ? exportProgress
                      : null
                  }
                  actionsDisabled={Boolean(exportingInstanceId)}
                  cancellingExport={cancellingExport}
                  onUpdate={() => handleOpenUpdate(pack)}
                  onRetryCheck={() => void refreshUpdates()}
                  onExport={() => void handleExport(pack)}
                  onCancelExport={() => void handleCancelExport()}
                  onOpen={() => void handleOpenInstance(pack)}
                />
              ))}
              <div className="flex items-center justify-between gap-4 rounded-[18px] border border-white/[0.065] bg-black/14 px-4 py-3 text-[8px] text-white/32">
                <span className="flex items-center gap-2">
                  <HardDrive size={12} />
                  整合包文件、实例配置与备份均保存在本机
                </span>
                <span className="flex items-center gap-2">
                  <Sparkles size={11} className="text-[#cfff9e]/70" />
                  更新会先写入暂存与备份，再提交受管文件
                </span>
              </div>
            </div>
          )}
        </div>
      )}

      {detailProjectId && (
        <ModpackDetailDialog
          key={detailProjectId}
          projectId={detailProjectId}
          progress={operationProgress}
          onResetProgress={() => setOperationProgress(null)}
          onClose={() => setDetailProjectId(null)}
          onInstalled={(result) => syncCreatedPack(result, "install")}
        />
      )}

      {importTarget && (
        <ModpackImportDialog
          path={importTarget.path}
          inspection={importTarget.inspection}
          progress={operationProgress}
          onResetProgress={() => setOperationProgress(null)}
          onClose={() => setImportTarget(null)}
          onImported={(result) => syncCreatedPack(result, "import")}
        />
      )}

      {activeUpdateTarget && (
        <ModpackUpdateDialog
          pack={activeUpdateTarget.pack}
          info={activeUpdateTarget.info}
          progress={operationProgress}
          isRunning={runningInstanceId === activeUpdateTarget.pack.instanceId}
          onResetProgress={() => setOperationProgress(null)}
          onClose={() => setUpdateTarget(null)}
          onUpdated={handleUpdated}
        />
      )}
    </section>
  );
}
