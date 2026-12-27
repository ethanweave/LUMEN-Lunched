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
  Info,
  LoaderCircle,
  PackageOpen,
  RefreshCw,
  Search,
  ShieldAlert,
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
    <article className="card p-4">
      <div className="flex flex-wrap items-center gap-4">
        <ModpackIcon
          source={pack.iconUrl}
          alt={pack.title}
          className="size-14 rounded-[var(--radius-medium)] border border-border"
        />
        <div className="min-w-[260px] flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="truncate text-[15px] font-semibold text-primary">
              {pack.title}
            </h3>
            <span className="badge font-code">
              {pack.versionNumber}
            </span>
            <span className="badge">
              {formatPackSource(pack.source)}
            </span>
            {isSelected && (
              <span className="badge badge-success">
                <span className="status-dot status-dot-success" />
                当前实例
              </span>
            )}
            {isRunning && (
              <span className="badge badge-warning">
                <span className="status-dot status-dot-warning" />
                运行中
              </span>
            )}
          </div>

          <div className="meta mt-2 flex flex-wrap items-center gap-2">
            <span className="max-w-[230px] truncate text-secondary">
              实例「{pack.instanceName}」
            </span>
            <span className="text-tertiary">·</span>
            <span>Minecraft {pack.minecraftVersion}</span>
            <span className="text-tertiary">·</span>
            <span>{formatLoaderVersion(pack.loader, pack.loaderVersion)}</span>
            <span className="text-tertiary">·</span>
            <span>
              {pack.fileCount} 个文件 · {formatBytes(pack.totalBytes)}
            </span>
            <span className="text-tertiary">·</span>
            <span>{formatUpdatedAt(pack.updatedAt)}</span>
          </div>

          <div className="mt-2.5 flex flex-wrap items-center gap-2">
            {!hasUpdateSource ? (
              <>
                <span className="badge">
                  <Info size={12} />
                  无更新源
                </span>
                <span className="meta">
                  可导出为 .mrpack，不会检查 Modrinth 更新
                </span>
              </>
            ) : info?.error ? (
              <span
                className="badge badge-danger max-w-[420px] truncate"
                title={info.error}
              >
                <AlertTriangle size={12} className="shrink-0" />
                更新检查失败 · {info.error}
              </span>
            ) : updateChecking && !info ? (
              <span className="badge">
                <LoaderCircle size={12} className="animate-spin" />
                正在检查 Modrinth 更新…
              </span>
            ) : info?.updateAvailable ? (
              <>
                <span className="badge badge-warning">
                  <RefreshCw size={12} />
                  可更新至 {info.latestVersionNumber ?? "新版本"}
                </span>
                <span className="meta">
                  当前 {info.currentVersionNumber ?? pack.versionNumber}
                  ，存档与自定义文件将保留
                </span>
              </>
            ) : info ? (
              <>
                <span className="badge badge-success">
                  <BadgeCheck size={12} />
                  已是最新
                </span>
                <span className="meta">
                  已检查 Modrinth 发布版本
                </span>
              </>
            ) : (
              <span className="badge">
                <Info size={12} />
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
            className="button"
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
                className="button button-primary"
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
                className="button"
              >
                <RefreshCw
                  size={13}
                  className={updateChecking ? "animate-spin" : ""}
                />
                重试检查
              </button>
            ) : info && !info.updateAvailable ? (
              <span className="button text-success">
                <Check size={13} />
                已是最新
              </span>
            ) : (
              <button
                type="button"
                onClick={onRetryCheck}
                disabled={updateChecking}
                className="button"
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
            className="button"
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
          className="mt-3 rounded-[var(--radius-medium)] border border-border bg-sunken px-3.5 py-3"
        >
          <div className="flex items-center gap-2.5 text-[13px] text-secondary">
            {exportProgress?.error ? (
              <AlertTriangle
                size={13}
                className="shrink-0 text-danger"
              />
            ) : (
              <LoaderCircle
                size={13}
                className="shrink-0 animate-spin text-secondary"
              />
            )}
            <span className="min-w-0 flex-1 truncate">
              {exportProgress?.message ?? "正在打包整合包清单、Mod 与 overrides…"}
            </span>
            <span className="font-code text-[12px] text-tertiary">
              {Math.round(exportPercent)}%
            </span>
            <button
              type="button"
              onClick={onCancelExport}
              disabled={cancellingExport}
              className="button"
            >
              {cancellingExport ? "正在取消…" : "取消导出"}
            </button>
          </div>
          <div className="progress mt-2">
            <div
              className="progress-bar"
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
    <section className="page-scroll h-full overflow-y-auto px-7 pt-7 pb-10 xl:px-8 xl:pt-8">
      <InnerHeader
        title="整合包"
        description="浏览 Modrinth、导入本地 .mrpack，并管理已安装整合包。支持 Vanilla、Fabric、Quilt 与 Forge。"
        action={
          <button
            type="button"
            onClick={() => void handleImportPick()}
            disabled={importingInspect}
            className="button button-large"
          >
            {importingInspect ? (
              <LoaderCircle size={15} className="animate-spin" />
            ) : (
              <FileUp size={15} strokeWidth={1.8} />
            )}
            {importingInspect ? "正在检查…" : "导入 .mrpack"}
          </button>
        }
      />

      <div className="view-enter card mt-6 flex flex-wrap items-center justify-between gap-4 px-4 py-3">
        <div className="flex flex-wrap items-center gap-3">
          <span className="badge">
            <PackageOpen size={12} />
            支持 Fabric / Quilt / Forge
          </span>
          {tab === "browse" ? (
            <span className="meta">
              安装到独立实例 · NeoForge 暂不支持
            </span>
          ) : (
            <span className="meta">
              已安装 {installed.length} 个 · 更新保留存档与自定义文件
            </span>
          )}
        </div>
        <div
          role="tablist"
          aria-label="整合包页面"
          className="segmented"
        >
          <button
            type="button"
            role="tab"
            aria-selected={tab === "browse"}
            data-active={tab === "browse" || undefined}
            onClick={() => changeTab("browse")}
            className="segmented-item flex items-center gap-1.5"
          >
            <Search size={12} />
            浏览 Modrinth
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "installed"}
            data-active={tab === "installed" || undefined}
            onClick={() => changeTab("installed")}
            className="segmented-item flex items-center gap-1.5"
          >
            <Archive size={12} />
            已安装
            <span className="font-code text-secondary">
              {installed.length}
            </span>
          </button>
        </div>
      </div>

      {tab === "browse" ? (
        <div className="view-enter mt-4">
          <form
            onSubmit={(event) => void handleSearchSubmit(event)}
            className="flex items-center gap-2"
          >
            <div className="relative min-w-0 flex-1">
              <Search
                size={16}
                className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-tertiary"
              />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                aria-label="搜索 Modrinth 整合包"
                placeholder="搜索 Modrinth 整合包"
                autoComplete="off"
                spellCheck={false}
                className="input h-10"
                style={{ paddingLeft: 36 }}
              />
            </div>
            <button
              type="submit"
              disabled={searchLoading}
              className="button button-primary button-large shrink-0"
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
              className="icon-button size-10"
            >
              <X size={15} />
            </button>
          </form>

          <div className="mt-3 flex flex-wrap items-center gap-2">
            <div
              role="group"
              aria-label="按加载器筛选"
              className="segmented"
            >
              {loaderFilters.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  aria-pressed={loaderFilter === item.id}
                  onClick={() => setLoaderFilter(item.id)}
                  className="segmented-item"
                >
                  {item.label}
                </button>
              ))}
            </div>
            <label className="flex h-[38px] items-center gap-2 rounded-[var(--radius-small)] border border-border bg-surface px-3 transition focus-within:border-primary">
              <span className="shrink-0 text-[12px] font-medium text-secondary">
                MC 版本
              </span>
              <input
                value={gameVersionFilter}
                onChange={(event) => setGameVersionFilter(event.target.value)}
                aria-label="按 Minecraft 版本筛选"
                placeholder="全部"
                autoComplete="off"
                spellCheck={false}
                className="font-code w-[74px] bg-transparent text-[13px] text-primary outline-none placeholder:text-tertiary"
              />
              {gameVersionFilter && (
                <button
                  type="button"
                  aria-label="清空 Minecraft 版本筛选"
                  onClick={() => setGameVersionFilter("")}
                  className="grid place-items-center text-tertiary hover:text-primary"
                >
                  <X size={11} />
                </button>
              )}
            </label>
            <span className="meta ml-auto flex items-center gap-2">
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
                className="button button-ghost min-h-8 px-2"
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
              className="mt-4 flex flex-wrap items-center justify-between gap-4 rounded-[var(--radius-medium)] border border-danger bg-surface p-4 text-[13px] leading-5 text-danger"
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
                className="button"
              >
                <RefreshCw size={12} />
                重试
              </button>
            </div>
          ) : searchLoading && hits.length === 0 ? (
            <div className="mt-4 grid grid-cols-2 gap-3">
              {Array.from({ length: 6 }).map((_, index) => (
                <div
                  key={index}
                  className="card flex h-[154px] animate-pulse items-start gap-4 p-4"
                >
                  <span className="size-14 shrink-0 rounded-[var(--radius-medium)] bg-sunken" />
                  <span className="flex-1 space-y-3">
                    <span className="block h-3 w-1/2 rounded-[var(--radius-small)] bg-sunken" />
                    <span className="block h-2 w-full rounded-[var(--radius-small)] bg-sunken" />
                    <span className="block h-2 w-3/4 rounded-[var(--radius-small)] bg-sunken" />
                    <span className="block h-2 w-2/5 rounded-[var(--radius-small)] bg-sunken" />
                  </span>
                </div>
              ))}
            </div>
          ) : hits.length === 0 ? (
            <div className="empty-state mt-4 border-t border-border">
              <span className="empty-state-icon">
                <PackageOpen size={23} />
              </span>
              <h2 className="mt-4 text-[18px] font-semibold text-primary">
                没有匹配的整合包
              </h2>
              <p className="subtitle mt-2 max-w-[420px]">
                调整关键词、加载器或 Minecraft 版本筛选。
              </p>
              {(query || loaderFilter !== "all" || gameVersionFilter) && (
                <button
                  type="button"
                  onClick={() => {
                    setQuery("");
                    setLoaderFilter("all");
                    setGameVersionFilter("");
                  }}
                  className="button mt-4"
                >
                  清除筛选
                </button>
              )}
            </div>
          ) : (
            <>
              <div className="mt-4 grid grid-cols-2 gap-3">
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
                      className="card view-card-enter group relative flex min-h-[154px] items-start gap-4 p-4 text-left transition hover:border-[var(--border-strong)]"
                      style={{
                        animationDelay: `${Math.min(index, 8) * 35}ms`,
                      }}
                    >
                      <ModpackIcon
                        source={hit.iconUrl}
                        alt={hit.title}
                        className="size-14 rounded-[var(--radius-medium)] border border-border"
                      />
                      <span className="min-w-0 flex-1">
                        <span className="flex items-start justify-between gap-2">
                          <span className="min-w-0">
                            <strong className="block truncate text-[14px] font-semibold text-primary">
                              {hit.title}
                            </strong>
                            <span className="meta mt-0.5 block truncate">
                              作者 {hit.author} · {hit.slug}
                            </span>
                          </span>
                          {installedMatch ? (
                            <span className="badge badge-success shrink-0">
                              <Check size={11} />
                              已安装
                            </span>
                          ) : !supported ? (
                            <span className="badge badge-warning shrink-0">
                              <ShieldAlert size={11} />
                              暂不支持
                            </span>
                          ) : (
                            <span className="grid size-7 shrink-0 place-items-center rounded-[var(--radius-small)] border border-border text-tertiary transition group-hover:border-[var(--border-strong)] group-hover:text-primary">
                              <ExternalLink size={13} />
                            </span>
                          )}
                        </span>
                        <span className="subtitle mt-2 line-clamp-2">
                          {hit.description}
                        </span>
                        <span className="meta mt-2.5 flex flex-wrap items-center gap-1.5">
                          <span className="flex items-center gap-1 text-secondary">
                            <Download size={12} />
                            {formatCount(hit.downloads)}
                          </span>
                          <span className="flex flex-wrap gap-1">
                            <LoaderBadges loaders={hit.loaders} />
                          </span>
                          {hit.gameVersions.length > 0 && (
                            <span className="truncate text-secondary">
                              MC {hit.gameVersions.slice(0, 2).join(" / ")}
                              {hit.gameVersions.length > 2
                                ? ` +${hit.gameVersions.length - 2}`
                                : ""}
                            </span>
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
                    className="button"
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
              <h2 className="section-title">已安装整合包</h2>
              <p className="meta mt-1">
                共 {installed.length} 个 · 更新会备份冲突的自定义文件
              </p>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => void refreshInstalled(false)}
                disabled={installedLoading}
                className="button"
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
                className="button"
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
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-surface px-3.5 py-2.5 text-[13px] leading-5 text-danger"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{installedError}</span>
            </div>
          )}

          {updatesError && (
            <div
              role="alert"
              className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius-medium)] border border-warning bg-surface px-3.5 py-2.5 text-[13px] leading-5 text-warning"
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
                className="button shrink-0"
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
                  className="card flex h-[132px] animate-pulse items-center gap-4 p-4"
                >
                  <span className="size-14 shrink-0 rounded-[var(--radius-medium)] bg-sunken" />
                  <span className="flex-1 space-y-3">
                    <span className="block h-3 w-1/3 rounded-[var(--radius-small)] bg-sunken" />
                    <span className="block h-2 w-2/3 rounded-[var(--radius-small)] bg-sunken" />
                    <span className="block h-2 w-1/2 rounded-[var(--radius-small)] bg-sunken" />
                  </span>
                </div>
              ))}
            </div>
          ) : installed.length === 0 ? (
            <div className="empty-state mt-4 border-t border-border">
              <span className="empty-state-icon">
                <PackageOpen size={26} strokeWidth={1.6} />
              </span>
              <h3 className="mt-4 text-[19px] font-semibold text-primary">
                还没有整合包实例
              </h3>
              <p className="subtitle mt-2 max-w-[420px]">
                从 Modrinth 安装兼容的整合包，或导入本地 .mrpack。每个整合包会创建独立实例。
              </p>
              <div className="mt-5 flex flex-wrap items-center justify-center gap-2">
                <button
                  type="button"
                  onClick={() => changeTab("browse")}
                  className="button button-primary"
                >
                  <Search size={13} />
                  浏览 Modrinth
                </button>
                <button
                  type="button"
                  onClick={() => void handleImportPick()}
                  disabled={importingInspect}
                  className="button"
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
