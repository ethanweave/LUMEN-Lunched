import {
  AlertTriangle,
  BadgeCheck,
  Check,
  ChevronDown,
  Download,
  ExternalLink,
  Info,
  LoaderCircle,
  Package,
  Power,
  PowerOff,
  Puzzle,
  RefreshCw,
  Search,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { createPortal } from "react-dom";
import {
  formatModLoader,
  formatModLoaderVersion,
} from "../instancePresentation";
import { getErrorMessage } from "../lib/instanceApi";
import {
  deleteInstalledMod,
  getModLoaderState,
  getModrinthProject,
  getModrinthVersions,
  installFabricLoader,
  installForgeLoader,
  installModrinthVersion,
  listInstalledMods,
  planModrinthInstall,
  searchModrinthMods,
  setModEnabled,
  subscribeFabricInstallProgress,
  subscribeForgeInstallProgress,
  subscribeModInstallProgress,
} from "../lib/modApi";
import type {
  FabricInstallSnapshot,
  InstalledMod,
  Instance,
  ModInstallPlan,
  ModInstallResult,
  ModInstallSnapshot,
  ModLoaderState,
  ModProject,
  ModSearchHit,
  ModVersion,
} from "../types";
import { InnerHeader } from "./InnerHeader";

interface ModsViewProps {
  selectedInstance: Instance | null;
  onRefreshInstances: () => Promise<void>;
  onOpenInstances: () => void;
  onNotify: (message: string, detail?: string) => void;
}

const PAGE_SIZE = 12;
const typeLabels: Record<string, string> = {
  release: "Release",
  beta: "Beta",
  alpha: "Alpha",
};

function formatCount(value: number) {
  return new Intl.NumberFormat("zh-CN", {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(value);
}

function formatDate(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return date.toLocaleDateString("zh-CN", {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

function ModIcon({
  source,
  alt,
  className,
}: {
  source: string | null | undefined;
  alt: string;
  className?: string;
}) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [source]);

  if (!source || failed) {
    return (
      <span
        className={`grid shrink-0 place-items-center border border-border bg-sunken text-secondary ${className ?? ""}`}
      >
        <Puzzle size={18} strokeWidth={1.7} />
      </span>
    );
  }

  return (
    <img
      src={source}
      alt={alt}
      className={`shrink-0 object-cover ${className ?? ""}`}
      referrerPolicy="no-referrer"
      onError={() => setFailed(true)}
    />
  );
}

function DeleteModDialog({
  mod,
  busy,
  error,
  onClose,
  onConfirm,
}: {
  mod: InstalledMod;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onConfirm: () => void;
}) {
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [busy, onClose]);

  return createPortal(
    <div
      className="modal-backdrop launch-overlay"
      role="dialog"
      aria-modal="true"
      aria-labelledby="delete-mod-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭移除 Mod 确认窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !busy && onClose()}
      />
      <div className="modal-panel launch-dialog-enter relative max-w-[480px]">
        <div className="modal-header items-start">
          <div className="min-w-0">
            <span className="empty-state-icon mb-3 text-danger">
              <Trash2 size={20} strokeWidth={1.8} />
            </span>
            <h2
              id="delete-mod-title"
              className="text-[23px] leading-tight font-semibold text-primary"
            >
              移除「{mod.title}」？
            </h2>
            <p className="subtitle mt-2">
              将永久删除该 Mod 的 JAR 文件与安装记录。不会删除 Minecraft
              存档、配置目录或其他 Mod。
            </p>
          </div>
        </div>
        <div className="modal-body">
          <div className="rounded-[var(--radius-medium)] border border-border bg-sunken p-3.5">
            <strong className="block text-[13px] font-semibold text-primary">
              {mod.title}
            </strong>
            <span className="font-code mt-1 block truncate text-xs text-secondary">
              {mod.filename}
            </span>
          </div>
          <p className="meta mt-3 flex items-start gap-2">
            <Info size={12} className="mt-0.5 shrink-0" />
            若其他已启用 Mod 依赖它，后端会拒绝删除并列出依赖方。
          </p>
          {error && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-sunken px-3 py-2.5 text-xs leading-5 text-danger"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          )}
        </div>
        <div className="modal-footer">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={busy}
            className="button button-large"
          >
            取消
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            className="button button-danger button-large min-w-[116px]"
          >
            {busy ? (
              <LoaderCircle size={14} className="animate-spin" />
            ) : (
              <Trash2 size={13} />
            )}
            {busy ? "正在移除…" : "移除 Mod"}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

function ModDetailDialog({
  instance,
  projectId,
  installed,
  onClose,
  onInstalled,
  onNotify,
}: {
  instance: Instance;
  projectId: string;
  installed: InstalledMod[];
  onClose: () => void;
  onInstalled: (result: ModInstallResult) => void;
  onNotify: (message: string, detail?: string) => void;
}) {
  const [project, setProject] = useState<ModProject | null>(null);
  const [versions, setVersions] = useState<ModVersion[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [versionFilter, setVersionFilter] = useState<
    "all" | "release" | "beta" | "alpha"
  >("all");
  const [selectedVersionId, setSelectedVersionId] = useState<string | null>(
    null,
  );
  const [plan, setPlan] = useState<ModInstallPlan | null>(null);
  const [planLoading, setPlanLoading] = useState(false);
  const [planError, setPlanError] = useState<string | null>(null);
  const [installBusy, setInstallBusy] = useState(false);
  const [installError, setInstallError] = useState<string | null>(null);
  const [installProgress, setInstallProgress] =
    useState<ModInstallSnapshot | null>(null);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    setProject(null);
    setVersions([]);
    setSelectedVersionId(null);
    setPlan(null);
    setPlanError(null);
    setInstallError(null);
    setVersionFilter("all");
    void Promise.all([
      getModrinthProject(projectId),
      getModrinthVersions(instance.id, projectId),
    ])
      .then(([nextProject, nextVersions]) => {
        if (cancelled) return;
        setProject(nextProject);
        setVersions(nextVersions);
        const initial =
          nextVersions.find((version) => version.versionType === "release") ??
          nextVersions[0] ??
          null;
        setSelectedVersionId(initial?.id ?? null);
      })
      .catch((error) => {
        if (!cancelled) setLoadError(getErrorMessage(error));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [instance.id, instance.minecraftVersion, instance.modLoader, projectId]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void subscribeModInstallProgress((snapshot) => {
      if (disposed || snapshot.instanceId !== instance.id) return;
      setInstallProgress(snapshot);
      if (snapshot.error) setInstallError(snapshot.error);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [instance.id]);

  const filteredVersions = useMemo(
    () =>
      versionFilter === "all"
        ? versions
        : versions.filter((version) => version.versionType === versionFilter),
    [versionFilter, versions],
  );

  useEffect(() => {
    if (
      selectedVersionId &&
      filteredVersions.some((version) => version.id === selectedVersionId)
    ) {
      return;
    }
    setSelectedVersionId(filteredVersions[0]?.id ?? null);
  }, [filteredVersions, selectedVersionId]);

  useEffect(() => {
    if (!selectedVersionId) {
      setPlan(null);
      setPlanError(null);
      return;
    }
    let cancelled = false;
    setPlanLoading(true);
    setPlan(null);
    setPlanError(null);
    setInstallError(null);
    void planModrinthInstall(instance.id, selectedVersionId)
      .then((nextPlan) => {
        if (!cancelled) setPlan(nextPlan);
      })
      .catch((error) => {
        if (!cancelled) setPlanError(getErrorMessage(error));
      })
      .finally(() => {
        if (!cancelled) setPlanLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [instance.id, selectedVersionId]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !installBusy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [installBusy, onClose]);

  const selectedVersion =
    versions.find((version) => version.id === selectedVersionId) ?? null;
  const existing = installed.find((mod) => mod.projectId === projectId) ?? null;
  const dependencyCount =
    plan?.items.filter((item) => item.isDependency && !item.alreadyInstalled)
      .length ?? 0;
  const progressPercent = Math.max(
    0,
    Math.min(100, installProgress?.percent ?? 0),
  );

  async function handleInstall() {
    if (!selectedVersionId || !plan || installBusy) return;
    setInstallBusy(true);
    setInstallError(null);
    setInstallProgress(null);
    try {
      const result = await installModrinthVersion(instance.id, selectedVersionId);
      setInstallBusy(false);
      onInstalled(result);
      onNotify(
        existing ? `已更新「${project?.title ?? "Mod"}」` : `已安装「${project?.title ?? "Mod"}」`,
        dependencyCount > 0
          ? `同时安装 ${dependencyCount} 个必需依赖 · SHA-1 / SHA-512 校验通过`
          : "下载完整性校验通过 · 已写入当前实例",
      );
      onClose();
    } catch (error) {
      const message = getErrorMessage(error);
      setInstallError(message);
      setInstallBusy(false);
    }
  }

  const versionTypes = ["all", "release", "beta", "alpha"] as const;

  return createPortal(
    <div
      className="modal-backdrop launch-overlay p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="mod-detail-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭 Mod 详情窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !installBusy && onClose()}
      />

      <div className="modal-panel launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[960px] flex-col">
        <div className="modal-header relative shrink-0 pr-14">
          <button
            type="button"
            aria-label="关闭 Mod 详情窗口"
            disabled={installBusy}
            onClick={onClose}
            className="icon-button absolute top-3 right-3"
          >
            <X size={16} strokeWidth={1.8} />
          </button>

          {loading ? (
            <div className="flex min-h-[76px] items-center gap-3">
              <LoaderCircle
                size={20}
                className="animate-spin text-secondary"
              />
              <h2
                id="mod-detail-title"
                className="text-[20px] font-semibold text-primary"
              >
                正在读取项目与兼容版本…
              </h2>
            </div>
          ) : project ? (
            <div className="flex items-center gap-4">
              <ModIcon
                source={project.iconUrl}
                alt={project.title}
                className="size-16 rounded-[var(--radius-medium)] border border-border"
              />
              <div className="min-w-0 flex-1">
                <h2
                  id="mod-detail-title"
                  className="truncate text-[24px] leading-tight font-semibold text-primary"
                >
                  {project.title}
                </h2>
                <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-secondary">
                  <span>
                    {project.author ? `作者 ${project.author}` : project.slug}
                  </span>
                  <span className="flex items-center gap-1">
                    <Download size={12} />
                    {formatCount(project.downloads)} 次下载
                  </span>
                  <span>更新于 {formatDate(project.dateModified)}</span>
                  <span className="badge">
                    兼容 Minecraft {instance.minecraftVersion}
                  </span>
                </div>
              </div>
            </div>
          ) : (
            <h2
              id="mod-detail-title"
              className="text-[22px] font-semibold text-primary"
            >
              Mod 详情
            </h2>
          )}
        </div>

        <div className="modal-body page-scroll min-h-0 flex-1">
          {loadError ? (
            <div
              role="alert"
              className="flex items-start gap-3 rounded-[var(--radius-medium)] border border-danger bg-sunken p-4 text-[13px] leading-5 text-danger"
            >
              <AlertTriangle size={16} className="mt-0.5 shrink-0" />
              <div>
                <strong className="block font-semibold">无法读取 Mod 信息</strong>
                <span className="mt-1 block">{loadError}</span>
              </div>
            </div>
          ) : project ? (
            <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_320px]">
              <div className="min-w-0">
                <section>
                  <h3 className="text-[14px] font-semibold text-primary">简介</h3>
                  <p className="mt-2 text-[14px] leading-6 text-secondary">
                    {project.description}
                  </p>
                  <div className="mt-3 flex flex-wrap gap-1.5">
                    {project.displayCategories.slice(0, 10).map((category) => (
                      <span key={category} className="badge">
                        {category}
                      </span>
                    ))}
                  </div>
                </section>

                <section className="mt-5 border-t border-border pt-5">
                  <h3 className="text-[14px] font-semibold text-primary">
                    项目说明
                  </h3>
                  <div className="page-scroll mt-3 max-h-[240px] overflow-x-hidden overflow-y-auto pr-2 text-[13px] leading-6 break-words whitespace-pre-wrap text-secondary select-text">
                    {project.body.trim() || "该项目未提供额外说明。"}
                  </div>
                </section>

                <div className="mt-5 grid grid-cols-2 gap-4 border-t border-border pt-5">
                  <div className="min-w-0">
                    <span className="meta block">客户端与服务端</span>
                    <strong className="mt-1 block text-[13px] font-medium text-primary">
                      客户端 {project.clientSide} · 服务端 {project.serverSide}
                    </strong>
                  </div>
                  <div className="min-w-0">
                    <span className="meta block">项目页面</span>
                    <strong className="font-code mt-1 block truncate text-xs font-medium text-secondary">
                      {project.sourceUrl ??
                        project.issuesUrl ??
                        project.wikiUrl ??
                        `modrinth.com/mod/${project.slug}`}
                    </strong>
                  </div>
                </div>
              </div>

              <aside className="min-w-0 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
                <div className="flex items-center justify-between gap-3">
                  <h3 className="text-[14px] font-semibold text-primary">
                    兼容版本
                  </h3>
                  <span className="badge">
                    {versions.length} 个
                  </span>
                </div>

                <div className="segmented mt-3 flex-wrap">
                  {versionTypes.map((filter) => {
                    const count =
                      filter === "all"
                        ? versions.length
                        : versions.filter(
                            (version) => version.versionType === filter,
                          ).length;
                    return (
                      <button
                        key={filter}
                        type="button"
                        aria-pressed={versionFilter === filter}
                        onClick={() => setVersionFilter(filter)}
                        className="segmented-item min-h-7 px-2.5"
                      >
                        {filter === "all" ? "全部" : typeLabels[filter]} · {count}
                      </button>
                    );
                  })}
                </div>

                <div className="page-scroll mt-3 max-h-[235px] space-y-1.5 overflow-y-auto pr-1">
                  {filteredVersions.length === 0 ? (
                    <div className="rounded-[var(--radius-small)] border border-dashed border-border px-3 py-5 text-center text-xs leading-5 text-secondary">
                      该筛选条件下没有适用于 Minecraft{" "}
                      {instance.minecraftVersion} 与{" "}
                      {formatModLoaderVersion(
                        instance.modLoader,
                        instance.modLoaderVersion,
                      )}{" "}
                      的版本。
                    </div>
                  ) : (
                    filteredVersions.map((version) => {
                      const selected = version.id === selectedVersionId;
                      return (
                        <button
                          key={version.id}
                          type="button"
                          aria-pressed={selected}
                          onClick={() => setSelectedVersionId(version.id)}
                          className={`w-full rounded-[var(--radius-small)] border px-3 py-2.5 text-left transition ${
                            selected
                              ? "border-primary bg-surface"
                              : "border-border bg-transparent hover:bg-[var(--hover)]"
                          }`}
                        >
                          <span className="flex items-center justify-between gap-2">
                            <strong className="min-w-0 truncate text-xs font-semibold text-primary">
                              {version.versionNumber}
                            </strong>
                            <span
                              className={`shrink-0 text-xs font-medium ${
                                version.versionType === "release"
                                  ? "text-success"
                                  : version.versionType === "beta"
                                    ? "text-warning"
                                    : "text-tertiary"
                              }`}
                            >
                              {typeLabels[version.versionType] ??
                                version.versionType}
                            </span>
                          </span>
                          <span className="mt-1 flex items-center justify-between gap-2 text-xs text-tertiary">
                            <span>{formatDate(version.datePublished)}</span>
                            <span>{formatCount(version.downloads)} 下载</span>
                          </span>
                        </button>
                      );
                    })
                  )}
                </div>

                <div className="mt-3 border-t border-border pt-3">
                  {planLoading ? (
                    <div className="flex items-center gap-2 text-xs text-secondary">
                      <LoaderCircle
                        size={13}
                        className="animate-spin text-secondary"
                      />
                      正在检查版本与必需依赖…
                    </div>
                  ) : planError ? (
                    <div
                      role="alert"
                      className="flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3 py-2.5 text-xs leading-5 text-danger"
                    >
                      <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">{planError}</span>
                    </div>
                  ) : plan ? (
                    <div>
                      <span className="flex items-center gap-1.5 text-xs font-semibold text-primary">
                        <Package size={11} />
                        安装内容 · {plan.items.length} 项
                      </span>
                      <div className="mt-2 space-y-1">
                        {plan.items.map((item) => (
                          <div
                            key={`${item.projectId}:${item.versionId}`}
                            className="flex items-center gap-2 rounded-[var(--radius-small)] bg-surface px-2.5 py-2"
                          >
                            <span
                              className={`status-dot ${
                                item.alreadyInstalled
                                  ? "status-dot-success"
                                  : ""
                              }`}
                            />
                            <span className="min-w-0 flex-1 truncate text-xs text-primary">
                              {item.title}
                            </span>
                            <span className="shrink-0 text-xs text-tertiary">
                              {item.alreadyInstalled
                                ? "已安装"
                                : item.isDependency
                                  ? "必需依赖"
                                  : "目标"}
                            </span>
                          </div>
                        ))}
                      </div>
                      {existing && (
                        <p className="meta mt-2 flex items-start gap-1.5">
                          <Info size={11} className="mt-0.5 shrink-0" />
                          将更新已安装版本 {existing.versionNumber}，旧 JAR 会在成功后替换。
                        </p>
                      )}
                    </div>
                  ) : null}
                </div>

                {(installBusy || installProgress) && (
                  <div
                    role="status"
                    className="mt-3 rounded-[var(--radius-small)] border border-border bg-surface p-3"
                  >
                    <div className="flex items-center gap-2 text-xs text-secondary">
                      {installBusy ? (
                        <LoaderCircle
                          size={13}
                          className="shrink-0 animate-spin text-secondary"
                        />
                      ) : installProgress?.error ? (
                        <AlertTriangle
                          size={13}
                          className="shrink-0 text-danger"
                        />
                      ) : (
                        <Check size={13} className="text-success" />
                      )}
                      <span className="min-w-0 flex-1 truncate">
                        {installProgress?.message ??
                          "已提交安装请求，正在校验版本与依赖…"}
                      </span>
                      {installProgress && (
                        <span className="font-code text-xs text-tertiary">
                          {Math.round(progressPercent)}%
                        </span>
                      )}
                    </div>
                    <div className="progress mt-2">
                      <div
                        className="progress-bar"
                        style={{ width: `${progressPercent}%` }}
                      />
                    </div>
                    {installProgress &&
                      installProgress.total > 0 &&
                      installProgress.modTitle && (
                        <span className="mt-1.5 block truncate text-xs text-tertiary">
                          {installProgress.modTitle} · {installProgress.current}/
                          {installProgress.total}
                        </span>
                      )}
                  </div>
                )}

                {installError && (
                  <div
                    role="alert"
                    className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3 py-2.5 text-xs leading-5 text-danger"
                  >
                    <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                    <span className="min-w-0 break-words">{installError}</span>
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => void handleInstall()}
                  disabled={!selectedVersion || !plan || planLoading || installBusy}
                  className="button button-primary button-large mt-4 w-full"
                >
                  {installBusy ? (
                    <LoaderCircle size={15} className="animate-spin" />
                  ) : (
                    <Download size={14} />
                  )}
                  {installBusy
                    ? "正在校验并安装…"
                    : existing
                      ? "更新并安装"
                      : dependencyCount > 0
                        ? `安装 Mod + ${dependencyCount} 个依赖`
                        : "安装 Mod"}
                </button>
                <p className="meta mt-2 text-center">
                  {instance.minecraftVersion} ·{" "}
                  {formatModLoaderVersion(
                    instance.modLoader,
                    instance.modLoaderVersion,
                  )}{" "}
                  · 安装前由 Rust 再次校验兼容性与哈希
                </p>
              </aside>
            </div>
          ) : null}
        </div>
      </div>
    </div>,
    document.body,
  );
}

export function ModsView({
  selectedInstance,
  onRefreshInstances,
  onOpenInstances,
  onNotify,
}: ModsViewProps) {
  const [tab, setTab] = useState<"browse" | "installed">("browse");
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<ModSearchHit[]>([]);
  const [totalHits, setTotalHits] = useState(0);
  const [searchLoading, setSearchLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [installed, setInstalled] = useState<InstalledMod[]>([]);
  const [installedLoading, setInstalledLoading] = useState(false);
  const [installedError, setInstalledError] = useState<string | null>(null);
  const [mutatingProjectId, setMutatingProjectId] = useState<string | null>(
    null,
  );
  const [fabricInstalling, setFabricInstalling] = useState(false);
  const [fabricError, setFabricError] = useState<string | null>(null);
  const [fabricProgress, setFabricProgress] =
    useState<FabricInstallSnapshot | null>(null);
  const [loaderState, setLoaderState] = useState<ModLoaderState | null>(null);
  const [loaderStateLoading, setLoaderStateLoading] = useState(false);
  const [loaderStateError, setLoaderStateError] = useState<string | null>(null);
  const [detailProjectId, setDetailProjectId] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<InstalledMod | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const searchSequence = useRef(0);
  const installedSequence = useRef(0);
  const loaderStateSequence = useRef(0);

  const modded =
    selectedInstance?.modLoader === "fabric" ||
    selectedInstance?.modLoader === "quilt" ||
    selectedInstance?.modLoader === "forge";
  const selectedLoaderName = formatModLoader(selectedInstance?.modLoader);
  const loaderSourceLabel =
    selectedInstance?.modLoader === "forge"
      ? "Forge Maven"
      : `${selectedLoaderName} Meta`;
  const loaderReady = Boolean(
    selectedInstance &&
      modded &&
      loaderState?.installed &&
      loaderState.loader === selectedInstance.modLoader &&
      loaderState.installedVersion,
  );
  const canSearch = Boolean(selectedInstance && modded && loaderReady);

  useEffect(() => {
    const handleFabricProgress = (snapshot: FabricInstallSnapshot) => {
      if (snapshot.instanceId !== selectedInstance?.id) return;
      setFabricProgress(snapshot);
      if (snapshot.error) setFabricError(snapshot.error);
    };
    let disposed = false;
    let unlisteners: Array<() => void> = [];
    void Promise.all([
      subscribeFabricInstallProgress(handleFabricProgress),
      subscribeForgeInstallProgress(handleFabricProgress),
    ]).then((stops) => {
      if (disposed) stops.forEach((stop) => stop());
      else unlisteners = stops;
    });
    return () => {
      disposed = true;
      unlisteners.forEach((stop) => stop());
    };
  }, [selectedInstance?.id]);

  async function refreshLoaderState(instanceId: string) {
    const sequence = ++loaderStateSequence.current;
    setLoaderStateLoading(true);
    setLoaderStateError(null);
    try {
      const state = await getModLoaderState(instanceId);
      if (loaderStateSequence.current === sequence) setLoaderState(state);
    } catch (error) {
      if (loaderStateSequence.current === sequence) {
        setLoaderState(null);
        setLoaderStateError(getErrorMessage(error));
      }
    } finally {
      if (loaderStateSequence.current === sequence) {
        setLoaderStateLoading(false);
      }
    }
  }

  useEffect(() => {
    if (!selectedInstance || !modded) {
      loaderStateSequence.current += 1;
      setLoaderState(null);
      setLoaderStateLoading(false);
      setLoaderStateError(null);
      return;
    }
    setLoaderState(null);
    setFabricProgress(null);
    setFabricError(null);
    void refreshLoaderState(selectedInstance.id);
    // Loader configuration changes should re-check the persisted launch profile.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    selectedInstance?.id,
    selectedInstance?.modLoader,
    selectedInstance?.modLoaderVersion,
  ]);

  useEffect(() => {
    const sequence = ++installedSequence.current;
    if (!selectedInstance) {
      setInstalled([]);
      setInstalledLoading(false);
      setInstalledError(null);
      return;
    }
    setInstalled([]);
    setInstalledLoading(true);
    setInstalledError(null);
    void listInstalledMods(selectedInstance.id)
      .then((mods) => {
        if (installedSequence.current === sequence) setInstalled(mods);
      })
      .catch((error) => {
        if (installedSequence.current === sequence) {
          setInstalledError(getErrorMessage(error));
        }
      })
      .finally(() => {
        if (installedSequence.current === sequence) setInstalledLoading(false);
      });
  }, [selectedInstance?.id, selectedInstance?.modLoaderVersion]);

  useEffect(() => {
    setTab("browse");
    setQuery("");
    setHits([]);
    setTotalHits(0);
    setSearchError(null);
    setFabricError(null);
    setFabricProgress(null);
    setDetailProjectId(null);
  }, [selectedInstance?.id]);

  async function performSearch(offset: number, append: boolean) {
    if (!selectedInstance || !canSearch) return;
    const sequence = ++searchSequence.current;
    if (append) setLoadingMore(true);
    else setSearchLoading(true);
    setSearchError(null);
    try {
      const result = await searchModrinthMods(
        selectedInstance.id,
        query.trim(),
        offset,
        PAGE_SIZE,
      );
      if (searchSequence.current !== sequence) return;
      setHits((current) =>
        append
          ? [
              ...current,
              ...result.hits.filter(
                (hit) =>
                  !current.some((existing) => existing.projectId === hit.projectId),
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

  useEffect(() => {
    if (!canSearch) {
      searchSequence.current += 1;
      setHits([]);
      setTotalHits(0);
      setSearchLoading(false);
      setSearchError(null);
      return;
    }
    const timer = window.setTimeout(
      () => void performSearch(0, false),
      query.trim() ? 420 : 0,
    );
    return () => window.clearTimeout(timer);
    // performSearch intentionally reads the current instance/query snapshot.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    canSearch,
    query,
    selectedInstance?.id,
    selectedInstance?.minecraftVersion,
    selectedInstance?.modLoader,
    selectedInstance?.modLoaderVersion,
  ]);

  async function refreshInstalled() {
    if (!selectedInstance) return;
    const sequence = ++installedSequence.current;
    setInstalledLoading(true);
    setInstalledError(null);
    try {
      const mods = await listInstalledMods(selectedInstance.id);
      if (installedSequence.current === sequence) setInstalled(mods);
    } catch (error) {
      if (installedSequence.current === sequence) {
        setInstalledError(getErrorMessage(error));
      }
    } finally {
      if (installedSequence.current === sequence) setInstalledLoading(false);
    }
  }

  async function handleInstallFabric() {
    if (!selectedInstance || fabricInstalling || !modded) return;
    setFabricInstalling(true);
    setFabricError(null);
    setFabricProgress(null);
    try {
      const result =
        selectedInstance.modLoader === "forge"
          ? await installForgeLoader(
              selectedInstance.id,
              selectedInstance.modLoaderVersion || null,
            )
          : await installFabricLoader(
              selectedInstance.id,
              selectedInstance.modLoaderVersion || null,
            );
      let refreshError: string | null = null;
      try {
        await onRefreshInstances();
      } catch (error) {
        refreshError = getErrorMessage(error);
      }
      await refreshLoaderState(selectedInstance.id);
      onNotify(
        `${selectedLoaderName} Loader ${result.loaderVersion} 已安装`,
        `Minecraft ${result.minecraftVersion} · ${result.libraries} 个加载器库已校验`,
      );
      if (refreshError) {
        onNotify("实例状态刷新失败", refreshError);
      }
    } catch (error) {
      setFabricError(getErrorMessage(error));
    } finally {
      setFabricInstalling(false);
    }
  }

  async function handleSearchSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await performSearch(0, false);
  }

  async function handleToggleMod(mod: InstalledMod) {
    if (!selectedInstance || mutatingProjectId) return;
    setMutatingProjectId(mod.projectId);
    setInstalledError(null);
    try {
      const next = await setModEnabled(
        selectedInstance.id,
        mod.projectId,
        !mod.enabled,
      );
      setInstalled(next);
      onNotify(
        mod.enabled ? `已禁用「${mod.title}」` : `已启用「${mod.title}」`,
        mod.enabled
          ? "JAR 已重命名为 .disabled，下次启动不会加载"
          : "依赖关系已检查，Mod 将于下次启动加载",
      );
    } catch (error) {
      const message = getErrorMessage(error);
      setInstalledError(message);
      onNotify("切换 Mod 状态失败", message);
    } finally {
      setMutatingProjectId(null);
    }
  }

  async function confirmDeleteMod() {
    if (!selectedInstance || !deleteTarget || deleteBusy) return;
    setDeleteBusy(true);
    setDeleteError(null);
    try {
      const next = await deleteInstalledMod(
        selectedInstance.id,
        deleteTarget.projectId,
      );
      setInstalled(next);
      onNotify(`已移除「${deleteTarget.title}」`, "Mod 文件与安装记录已删除");
      setDeleteTarget(null);
    } catch (error) {
      setDeleteError(getErrorMessage(error));
    } finally {
      setDeleteBusy(false);
    }
  }

  function handleInstalledResult(result: ModInstallResult) {
    setInstalled(result.installed);
    setTab("installed");
  }

  const activeCount = installed.filter((mod) => mod.enabled).length;
  const fabricPercent = Math.max(
    0,
    Math.min(100, fabricProgress?.progress ?? 0),
  );
  const loaderError = fabricError ?? loaderStateError;
  const selectedLoaderLabel = selectedInstance
    ? formatModLoaderVersion(
        selectedInstance.modLoader,
        loaderState?.installedVersion ?? selectedInstance.modLoaderVersion,
      )
    : "未选择";

  return (
    <section className="page-scroll h-full overflow-y-auto px-7 pt-7 pb-10 xl:px-8 xl:pt-8">
      <div className="mx-auto max-w-[1320px]">
        <InnerHeader
          title="Mods"
          description="按当前实例的 Minecraft 版本与加载器搜索、安装和管理 Mod。"
          action={
            selectedInstance ? (
              <div className="flex items-center gap-2.5 rounded-[var(--radius-medium)] border border-border bg-surface px-3 py-2">
                <span className="grid size-9 place-items-center rounded-[var(--radius-small)] border border-border bg-sunken text-secondary">
                  <Puzzle size={16} />
                </span>
                <div className="max-w-[190px] min-w-0">
                  <strong className="block truncate text-[13px] font-semibold text-primary">
                    {selectedInstance.name}
                  </strong>
                  <span className="meta block truncate">
                    Minecraft {selectedInstance.minecraftVersion} ·{" "}
                    {selectedLoaderLabel}
                  </span>
                </div>
              </div>
            ) : null
          }
        />

        {!selectedInstance ? (
          <div className="empty-state card view-card-enter mt-6 border-dashed">
            <span className="empty-state-icon">
              <Puzzle size={24} strokeWidth={1.7} />
            </span>
            <h2 className="mt-4 text-[18px] font-semibold text-primary">
              未选择实例
            </h2>
            <p className="subtitle mt-2 max-w-[430px]">
              请先选择或创建一个本地实例。Mod
              搜索会按实例的 Minecraft 版本与加载器筛选内容。
            </p>
            <button
              type="button"
              onClick={onOpenInstances}
              className="button button-primary button-large mt-5"
            >
              <Package size={15} />
              打开实例库
            </button>
          </div>
        ) : !modded ? (
          <div className="card view-card-enter mt-6 p-6">
            <div className="flex flex-wrap items-start justify-between gap-5">
              <div className="flex max-w-[620px] items-start gap-4">
                <span className="empty-state-icon shrink-0">
                  <Puzzle size={22} strokeWidth={1.7} />
                </span>
                <div>
                  <h2 className="text-[20px] font-semibold text-primary">
                    当前实例是原版
                  </h2>
                  <p className="subtitle mt-2">
                    原版实例不会加载 Mod，也不会被搜索或安装操作修改。请创建或使用已安装
                    Fabric、Quilt 或 Forge 加载器的实例。
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={onOpenInstances}
                className="button button-primary button-large"
              >
                <Package size={15} />
                管理实例
              </button>
            </div>
          </div>
        ) : (
          <>
            {!loaderReady ? (
              <div className="card view-card-enter mt-6 p-5">
                <div className="flex flex-wrap items-start justify-between gap-5">
                  <div className="flex max-w-[680px] items-start gap-4">
                    <span className="empty-state-icon shrink-0">
                      <Puzzle size={22} strokeWidth={1.7} />
                    </span>
                    <div>
                      <h2 className="text-[20px] font-semibold text-primary">
                        {loaderStateLoading
                          ? "正在检查加载器状态"
                          : `为「${selectedInstance.name}」安装 ${selectedLoaderName} Loader`}
                      </h2>
                      <p className="subtitle mt-2">
                        将安装与 Minecraft{" "}
                        {selectedInstance.minecraftVersion} 兼容的{" "}
                        {selectedLoaderName} Loader。
                        {selectedInstance.modLoader === "forge"
                          ? "Forge 将通过官方 Installer 使用现有 Java 环境安装，并校验生成的版本与库文件。"
                          : `若基础版本尚未安装，后端会先补齐官方文件，再下载并校验 ${selectedLoaderName} 所需库。`}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleInstallFabric()}
                    disabled={fabricInstalling || loaderStateLoading}
                    className="button button-primary button-large shrink-0"
                  >
                    {fabricInstalling ? (
                      <LoaderCircle size={15} className="animate-spin" />
                    ) : (
                      <Download size={15} />
                    )}
                    {fabricInstalling
                      ? `正在准备 ${selectedLoaderName}…`
                      : `安装 ${selectedLoaderName} Loader`}
                  </button>
                </div>

                {(fabricInstalling || fabricProgress) && (
                  <div
                    role="status"
                    className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4"
                  >
                    <div className="flex items-center gap-2.5 text-[13px] text-secondary">
                      {fabricProgress?.error ? (
                        <AlertTriangle
                          size={14}
                          className="shrink-0 text-danger"
                        />
                      ) : fabricInstalling ? (
                        <LoaderCircle
                          size={14}
                          className="shrink-0 animate-spin text-secondary"
                        />
                      ) : (
                        <Check size={14} className="text-success" />
                      )}
                      <span className="min-w-0 flex-1">
                        {fabricProgress?.message ??
                          `正在连接 ${loaderSourceLabel} 并检查本地安装状态…`}
                      </span>
                      <span className="font-code text-xs text-tertiary">
                        {Math.round(fabricPercent)}%
                      </span>
                    </div>
                    <div className="progress mt-2.5">
                      <div
                        className="progress-bar"
                        style={{ width: `${fabricPercent}%` }}
                      />
                    </div>
                    {fabricProgress?.stage && (
                      <span className="meta mt-2 block">
                        阶段：{fabricProgress.stage}
                      </span>
                    )}
                  </div>
                )}

                {loaderError && (
                  <div
                    role="alert"
                    className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-sunken px-3.5 py-2.5 text-xs leading-5 text-danger"
                  >
                    <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                    <span className="min-w-0 break-words">{loaderError}</span>
                  </div>
                )}
              </div>
            ) : (
              <>
                <div className="view-enter mt-6 flex flex-wrap items-center justify-between gap-3 border-y border-border py-4">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="badge badge-success">
                      <BadgeCheck size={12} />
                      {formatModLoaderVersion(
                        selectedInstance.modLoader,
                        loaderState?.installedVersion,
                      )}
                    </span>
                    <span className="badge">
                      Minecraft {selectedInstance.minecraftVersion}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleInstallFabric()}
                      disabled={fabricInstalling}
                      className="button min-h-8 px-2.5 text-xs"
                    >
                      {fabricInstalling ? (
                        <LoaderCircle size={12} className="animate-spin" />
                      ) : (
                        <RefreshCw size={12} />
                      )}
                      重新安装
                    </button>
                    <button
                      type="button"
                      onClick={onOpenInstances}
                      className="button min-h-8 px-2.5 text-xs"
                    >
                      更换版本
                    </button>
                  </div>
                  <div className="segmented" role="tablist">
                    <button
                      type="button"
                      role="tab"
                      aria-selected={tab === "browse"}
                      data-active={tab === "browse"}
                      onClick={() => setTab("browse")}
                      className="segmented-item flex items-center gap-1.5"
                    >
                      <Search size={12} />
                      浏览 Modrinth
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={tab === "installed"}
                      data-active={tab === "installed"}
                      onClick={() => setTab("installed")}
                      className="segmented-item flex items-center gap-1.5"
                    >
                      <Package size={12} />
                      已安装
                      <span className="font-code">{installed.length}</span>
                    </button>
                  </div>
                </div>

                {(fabricInstalling || fabricProgress) && (
                  <div
                    role="status"
                    className="view-enter mt-3 rounded-[var(--radius-medium)] border border-border bg-sunken px-4 py-3"
                  >
                    <div className="flex items-center gap-2.5 text-[13px] text-secondary">
                      {fabricProgress?.error ? (
                        <AlertTriangle
                          size={13}
                          className="shrink-0 text-danger"
                        />
                      ) : fabricInstalling ? (
                        <LoaderCircle
                          size={13}
                          className="shrink-0 animate-spin text-secondary"
                        />
                      ) : (
                        <Check size={13} className="text-success" />
                      )}
                      <span className="min-w-0 flex-1">
                        {fabricProgress?.message ??
                          `正在连接 ${loaderSourceLabel} 并检查本地安装状态…`}
                      </span>
                      <span className="font-code text-xs text-tertiary">
                        {Math.round(fabricPercent)}%
                      </span>
                    </div>
                    <div className="progress mt-2">
                      <div
                        className="progress-bar"
                        style={{ width: `${fabricPercent}%` }}
                      />
                    </div>
                  </div>
                )}

                {loaderError && (
                  <div
                    role="alert"
                    className="view-enter mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-sunken px-3.5 py-2.5 text-xs leading-5 text-danger"
                  >
                    <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                    <span className="min-w-0 break-words">{loaderError}</span>
                  </div>
                )}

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
                          aria-label="搜索 Modrinth Mod"
                          placeholder={
                            selectedInstance.modLoader === "forge"
                              ? "搜索 JEI、Create、Forge API 等 Mod"
                              : "搜索 Sodium、Lithium、Fabric API 等 Mod"
                          }
                          autoComplete="off"
                          spellCheck={false}
                          className="input pl-9"
                        />
                      </div>
                      <button
                        type="submit"
                        disabled={searchLoading}
                        className="button button-primary min-h-10 px-4"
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
                        }}
                        disabled={searchLoading || !query}
                        aria-label="清空搜索"
                        className="icon-button h-10 w-10 border-border bg-surface"
                      >
                        <X size={15} />
                      </button>
                    </form>

                    <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="badge">
                          <Puzzle size={12} />
                          {selectedLoaderName} · Minecraft{" "}
                          {selectedInstance.minecraftVersion}
                        </span>
                        <span className="meta">
                          {query.trim()
                            ? `「${query.trim()}」共 ${totalHits} 个兼容结果`
                            : "当前实例的兼容 Mod"}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => void performSearch(0, false)}
                        disabled={searchLoading}
                        className="button button-ghost min-h-8 px-2 text-xs"
                      >
                        <RefreshCw
                          size={12}
                          className={searchLoading ? "animate-spin" : ""}
                        />
                        刷新结果
                      </button>
                    </div>

                    {searchError ? (
                      <div
                        role="alert"
                        className="mt-4 flex flex-wrap items-center justify-between gap-4 rounded-[var(--radius-medium)] border border-danger bg-sunken p-4 text-[13px] leading-5 text-danger"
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
                          className="button min-h-9"
                        >
                          <RefreshCw size={12} />
                          重试
                        </button>
                      </div>
                    ) : searchLoading && hits.length === 0 ? (
                      <div
                        role="status"
                        aria-label="正在加载 Mod 搜索结果"
                        className="mt-4 grid grid-cols-[repeat(auto-fit,minmax(340px,1fr))] gap-3"
                      >
                        {Array.from({ length: 6 }).map((_, index) => (
                          <div
                            key={index}
                            className="card flex min-h-[132px] items-center gap-4 p-4"
                          >
                            <span className="size-14 shrink-0 rounded-[var(--radius-medium)] border border-border bg-sunken" />
                            <span className="flex-1 space-y-2.5">
                              <span className="block h-3 w-1/2 rounded bg-sunken" />
                              <span className="block h-2.5 w-full rounded bg-sunken" />
                              <span className="block h-2.5 w-3/4 rounded bg-sunken" />
                            </span>
                          </div>
                        ))}
                      </div>
                    ) : hits.length === 0 ? (
                      <div className="empty-state card mt-4 border-dashed">
                        <span className="empty-state-icon">
                          <Search size={24} strokeWidth={1.7} />
                        </span>
                        <h2 className="mt-4 text-[18px] font-semibold text-primary">
                          没有找到兼容的 Mod
                        </h2>
                        <p className="subtitle mt-2">
                          请尝试其他关键词。结果限制为 Minecraft{" "}
                          {selectedInstance.minecraftVersion} ·{" "}
                          {selectedLoaderName}。
                        </p>
                      </div>
                    ) : (
                      <>
                        <div className="mt-4 grid grid-cols-[repeat(auto-fit,minmax(340px,1fr))] gap-3">
                          {hits.map((hit) => {
                            const installedMod = installed.find(
                              (mod) => mod.projectId === hit.projectId,
                            );
                            return (
                              <button
                                key={hit.projectId}
                                type="button"
                                onClick={() => setDetailProjectId(hit.projectId)}
                                className="card view-card-enter group flex min-h-[132px] items-start gap-3 p-4 text-left hover:border-[var(--border-strong)] hover:bg-[var(--hover)]"
                              >
                                <ModIcon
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
                                    {installedMod ? (
                                      <span className="badge badge-success shrink-0">
                                        <Check size={11} />
                                        已安装
                                      </span>
                                    ) : (
                                      <span className="grid size-7 shrink-0 place-items-center rounded-[var(--radius-small)] border border-border text-tertiary group-hover:text-primary">
                                        <ExternalLink size={13} />
                                      </span>
                                    )}
                                  </span>
                                  <span className="mt-2 line-clamp-2 text-[13px] leading-5 text-secondary">
                                    {hit.description}
                                  </span>
                                  <span className="meta mt-3 flex flex-wrap items-center gap-x-2 gap-y-1">
                                    <span className="flex items-center gap-1">
                                      <Download size={12} />
                                      {formatCount(hit.downloads)}
                                    </span>
                                    <span aria-hidden="true">·</span>
                                    <span>
                                      {hit.displayCategories
                                        .filter(
                                          (category) =>
                                            !["fabric", "quilt", "forge"].includes(
                                              category.toLowerCase(),
                                            ),
                                        )
                                        .slice(0, 2)
                                        .join(" · ") || "Mod"}
                                    </span>
                                    <span className="ml-auto">
                                      兼容 Minecraft{" "}
                                      {selectedInstance.minecraftVersion}
                                    </span>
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
                              onClick={() =>
                                void performSearch(hits.length, true)
                              }
                              disabled={loadingMore}
                              className="button"
                            >
                              {loadingMore ? (
                                <LoaderCircle
                                  size={13}
                                  className="animate-spin"
                                />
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
                        <h2 className="section-title">已安装 Mod</h2>
                        <p className="meta mt-1">
                          已启用 {activeCount} 个 · 已禁用{" "}
                          {installed.length - activeCount} 个 · 来自 Modrinth
                          并通过哈希校验
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => void refreshInstalled()}
                        disabled={installedLoading}
                        className="button min-h-9"
                      >
                        <RefreshCw
                          size={12}
                          className={installedLoading ? "animate-spin" : ""}
                        />
                        刷新
                      </button>
                    </div>

                    {installedError && (
                      <div
                        role="alert"
                        className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-sunken px-3.5 py-2.5 text-xs leading-5 text-danger"
                      >
                        <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                        <span className="min-w-0 break-words">
                          {installedError}
                        </span>
                      </div>
                    )}

                    {installedLoading && installed.length === 0 ? (
                      <div
                        role="status"
                        className="empty-state card mt-4 border-dashed"
                      >
                        <LoaderCircle
                          size={20}
                          className="animate-spin text-secondary"
                        />
                        <p className="subtitle mt-3">
                          正在读取实例中的 Mod…
                        </p>
                      </div>
                    ) : installed.length === 0 ? (
                      <div className="empty-state card mt-4 border-dashed">
                        <span className="empty-state-icon">
                          <Package size={24} strokeWidth={1.7} />
                        </span>
                        <h3 className="mt-4 text-[18px] font-semibold text-primary">
                          当前实例还没有安装 Mod
                        </h3>
                        <p className="subtitle mt-2 max-w-[420px]">
                          在 Modrinth 浏览页搜索并安装兼容 Mod。依赖与文件哈希会在安装前检查。
                        </p>
                        <button
                          type="button"
                          onClick={() => setTab("browse")}
                          className="button button-primary button-large mt-5"
                        >
                          <Search size={14} />
                          浏览 Modrinth
                        </button>
                      </div>
                    ) : (
                      <div className="mt-4 space-y-2">
                        {installed.map((mod) => {
                          const busy = mutatingProjectId === mod.projectId;
                          const requiredCount = mod.dependencies.filter(
                            (dependency) =>
                              dependency.dependencyType === "required",
                          ).length;
                          return (
                            <div
                              key={mod.projectId}
                              className={`card flex items-center gap-3 p-3.5 ${
                                mod.enabled ? "" : "bg-sunken"
                              }`}
                            >
                              <ModIcon
                                source={mod.iconUrl}
                                alt={mod.title}
                                className="size-12 rounded-[var(--radius-medium)] border border-border"
                              />
                              <div className="min-w-0 flex-1">
                                <div className="flex flex-wrap items-center gap-2">
                                  <button
                                    type="button"
                                    onClick={() =>
                                      setDetailProjectId(mod.projectId)
                                    }
                                    className="truncate text-left text-[14px] font-semibold text-primary hover:underline"
                                  >
                                    {mod.title}
                                  </button>
                                  <span className="badge font-code">
                                    {mod.versionNumber}
                                  </span>
                                  <span
                                    className={`badge ${
                                      mod.enabled
                                        ? "badge-success"
                                        : "badge-warning"
                                    }`}
                                  >
                                    {mod.enabled ? "已启用" : "已禁用"}
                                  </span>
                                </div>
                                <div className="meta mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1">
                                  <span
                                    className="font-code max-w-[340px] truncate"
                                    title={mod.filename}
                                  >
                                    {mod.filename}
                                  </span>
                                  <span aria-hidden="true">·</span>
                                  <span>
                                    {formatDate(
                                      new Date(mod.installedAt).toISOString(),
                                    )}
                                  </span>
                                  <span aria-hidden="true">·</span>
                                  <span>
                                    SHA-1 {mod.sha1.slice(0, 10)}…
                                  </span>
                                  {requiredCount > 0 && (
                                    <>
                                      <span aria-hidden="true">·</span>
                                      <span>{requiredCount} 个必需依赖</span>
                                    </>
                                  )}
                                </div>
                              </div>
                              <div className="flex shrink-0 items-center gap-2">
                                <button
                                  type="button"
                                  role="switch"
                                  aria-checked={mod.enabled}
                                  aria-label={`${mod.enabled ? "禁用" : "启用"} ${mod.title}`}
                                  title={
                                    mod.enabled ? "禁用 Mod" : "启用 Mod"
                                  }
                                  disabled={busy}
                                  onClick={() => void handleToggleMod(mod)}
                                  className="switch disabled:cursor-wait"
                                >
                                  <span
                                    className={`switch-thumb grid place-items-center ${
                                      mod.enabled
                                        ? "text-action"
                                        : "text-action-foreground"
                                    }`}
                                  >
                                    {busy ? (
                                      <LoaderCircle
                                        size={11}
                                        className="animate-spin"
                                      />
                                    ) : mod.enabled ? (
                                      <Power size={11} strokeWidth={2.3} />
                                    ) : (
                                      <PowerOff size={11} strokeWidth={2.1} />
                                    )}
                                  </span>
                                </button>
                                <button
                                  type="button"
                                  aria-label={`移除 ${mod.title}`}
                                  title="删除 Mod"
                                  onClick={() => {
                                    setDeleteError(null);
                                    setDeleteTarget(mod);
                                  }}
                                  className="button button-danger h-9 min-h-9 w-9 px-0"
                                >
                                  <Trash2 size={14} />
                                </button>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                )}
              </>
            )}
          </>
        )}
      </div>

      {detailProjectId && selectedInstance && loaderReady && (
        <ModDetailDialog
          instance={selectedInstance}
          projectId={detailProjectId}
          installed={installed}
          onClose={() => setDetailProjectId(null)}
          onInstalled={handleInstalledResult}
          onNotify={onNotify}
        />
      )}

      {deleteTarget && (
        <DeleteModDialog
          mod={deleteTarget}
          busy={deleteBusy}
          error={deleteError}
          onClose={() => {
            if (deleteBusy) return;
            setDeleteTarget(null);
            setDeleteError(null);
          }}
          onConfirm={() => void confirmDeleteMod()}
        />
      )}
    </section>
  );
}
