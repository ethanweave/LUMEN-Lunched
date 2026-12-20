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
  Sparkles,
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
  formatMemory,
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
        className={`grid shrink-0 place-items-center bg-gradient-to-br from-[#b7ff7f]/18 to-[#56cda2]/8 text-[#d5ffa7] ${className ?? ""}`}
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
      className="launch-overlay fixed inset-0 z-[90] grid place-items-center px-5"
      role="dialog"
      aria-modal="true"
      aria-labelledby="delete-mod-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭移除 Mod 确认窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={() => !busy && onClose()}
      />
      <div className="launch-dialog-enter relative w-full max-w-[470px] overflow-hidden rounded-[28px] border border-white/12 bg-[#0b1513]/96 shadow-[0_40px_130px_rgba(0,0,0,.72),inset_0_1px_0_rgba(255,255,255,.09)] backdrop-blur-[32px]">
        <div className="px-6 pt-6 pb-5">
          <span className="grid size-12 place-items-center rounded-[17px] border border-[#ff9788]/18 bg-[#ff7c6b]/10 text-[#ffb0a4]">
            <Trash2 size={20} strokeWidth={1.8} />
          </span>
          <h2
            id="delete-mod-title"
            className="mt-4 text-[22px] leading-tight font-semibold tracking-[-0.03em] text-white"
          >
            移除「{mod.title}」？
          </h2>
          <p className="mt-2 text-[10px] leading-5 text-white/46">
            将永久删除该 Mod 的 JAR 文件与安装记录。不会删除 Minecraft
            存档、配置目录或其他 Mod。
          </p>
          <div className="mt-4 rounded-[16px] border border-white/[0.07] bg-white/[0.028] p-3.5">
            <strong className="block text-[11px] font-semibold text-white/82">
              {mod.title}
            </strong>
            <span className="mt-1 block truncate font-mono text-[8px] text-white/34">
              {mod.filename}
            </span>
          </div>
          <p className="mt-3 flex items-start gap-2 text-[9px] leading-4 text-white/30">
            <Info size={12} className="mt-0.5 shrink-0" />
            若其他已启用 Mod 依赖它，后端会拒绝删除并列出依赖方。
          </p>
          {error && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[13px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          )}
        </div>
        <div className="flex items-center justify-end gap-2.5 border-t border-white/[0.07] bg-black/15 px-6 py-4">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={busy}
            className="h-10 rounded-[14px] border border-white/10 bg-white/[0.035] px-5 text-[10px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
          >
            取消
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            className="flex h-10 min-w-[108px] items-center justify-center gap-2 rounded-[14px] bg-[#f08375] px-4 text-[10px] font-bold text-[#230d0a] transition hover:bg-[#ff9b8e] disabled:cursor-wait disabled:opacity-60"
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
      className="launch-overlay fixed inset-0 z-[84] grid place-items-center px-5 py-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="mod-detail-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭 Mod 详情窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={() => !installBusy && onClose()}
      />

      <div className="launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[960px] flex-col overflow-hidden rounded-[30px] border border-white/13 bg-[#081410]/97 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative shrink-0 overflow-hidden border-b border-white/[0.07] px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-24 -right-12 size-72 rounded-full bg-[#55dca8]/10 blur-[85px]" />
          <button
            type="button"
            aria-label="关闭 Mod 详情窗口"
            disabled={installBusy}
            onClick={onClose}
            className="absolute top-5 right-5 z-10 grid size-9 place-items-center rounded-full border border-white/11 bg-black/24 text-white/58 transition hover:bg-white/10 hover:text-white disabled:cursor-wait disabled:opacity-40"
          >
            <X size={16} strokeWidth={1.8} />
          </button>

          {loading ? (
            <div className="flex h-[88px] items-center gap-4">
              <span className="grid size-14 place-items-center rounded-[18px] border border-white/10 bg-white/[0.04]">
                <LoaderCircle size={20} className="animate-spin text-[#c9ff99]" />
              </span>
              <div>
                <span className="text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/64">
                  MODRINTH / PROJECT DETAILS
                </span>
                <strong className="mt-2 block text-[18px] font-semibold text-white/80">
                  正在读取项目与兼容版本…
                </strong>
              </div>
            </div>
          ) : project ? (
            <div className="relative flex items-center gap-4 pr-12">
              <ModIcon
                source={project.iconUrl}
                alt={project.title}
                className="size-[64px] rounded-[19px] border border-white/12"
              />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/68">
                  <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                  MODRINTH / {instance.modLoader.toUpperCase()}
                </div>
                <h2
                  id="mod-detail-title"
                  className="mt-1.5 truncate text-[24px] leading-tight font-semibold tracking-[-0.035em] text-white"
                >
                  {project.title}
                </h2>
                <div className="mt-2 flex flex-wrap items-center gap-2 text-[9px] text-white/42">
                  <span>
                    {project.author ? `by ${project.author}` : project.slug}
                  </span>
                  <span className="size-0.5 rounded-full bg-white/22" />
                  <span className="flex items-center gap-1">
                    <Download size={10} />
                    {formatCount(project.downloads)} 次下载
                  </span>
                  <span className="size-0.5 rounded-full bg-white/22" />
                  <span>更新于 {formatDate(project.dateModified)}</span>
                  <span className="rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/7 px-2 py-0.5 text-[8px] font-semibold text-[#d2ffa2]/78">
                    兼容 Minecraft {instance.minecraftVersion}
                  </span>
                </div>
              </div>
            </div>
          ) : null}
        </div>

        <div className="view-scroll min-h-0 flex-1 overflow-y-auto px-6 py-5">
          {loadError ? (
            <div
              role="alert"
              className="flex items-start gap-3 rounded-[18px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 p-4 text-[10px] leading-5 text-[#ffc0b6]"
            >
              <AlertTriangle size={16} className="mt-0.5 shrink-0" />
              <div>
                <strong className="block font-semibold">无法读取 Mod 信息</strong>
                <span className="mt-1 block">{loadError}</span>
              </div>
            </div>
          ) : project ? (
            <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_340px]">
              <div className="min-w-0">
                <section className="rounded-[20px] border border-white/[0.075] bg-white/[0.025] p-4">
                  <span className="text-[8px] font-bold tracking-[0.15em] text-white/30">
                    ABOUT THIS MOD
                  </span>
                  <p className="mt-2.5 text-[11px] leading-5 font-medium text-white/72">
                    {project.description}
                  </p>
                  <div className="mt-4 flex flex-wrap gap-1.5">
                    {project.displayCategories.slice(0, 10).map((category) => (
                      <span
                        key={category}
                        className="rounded-full border border-white/8 bg-black/16 px-2.5 py-1 text-[8px] font-medium text-white/44"
                      >
                        {category}
                      </span>
                    ))}
                  </div>
                </section>

                <section className="mt-4 rounded-[20px] border border-white/[0.075] bg-black/16 p-4">
                  <span className="text-[8px] font-bold tracking-[0.15em] text-white/30">
                    README / DESCRIPTION
                  </span>
                  <div className="view-scroll mt-3 max-h-[220px] overflow-y-auto pr-2 text-[10px] leading-[1.85] whitespace-pre-wrap text-white/52">
                    {project.body.trim() || "该项目未提供额外说明。"}
                  </div>
                </section>

                <div className="mt-4 grid grid-cols-2 gap-2.5">
                  <div className="rounded-[16px] border border-white/[0.07] bg-white/[0.025] px-3.5 py-3">
                    <span className="text-[8px] font-bold tracking-[0.12em] text-white/28">
                      CLIENT / SERVER
                    </span>
                    <strong className="mt-1.5 block text-[10px] font-semibold text-white/68">
                      客户端 {project.clientSide} · 服务端 {project.serverSide}
                    </strong>
                  </div>
                  <div className="rounded-[16px] border border-white/[0.07] bg-white/[0.025] px-3.5 py-3">
                    <span className="text-[8px] font-bold tracking-[0.12em] text-white/28">
                      PROJECT LINKS
                    </span>
                    <strong className="mt-1.5 block truncate font-mono text-[9px] font-medium text-[#ceff9d]/72">
                      {project.sourceUrl ??
                        project.issuesUrl ??
                        project.wikiUrl ??
                        `modrinth.com/mod/${project.slug}`}
                    </strong>
                  </div>
                </div>
              </div>

              <aside className="min-w-0 rounded-[21px] border border-[#c5ff91]/12 bg-gradient-to-b from-[#a8f57a]/[0.055] to-[#07120f]/44 p-4">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <span className="text-[8px] font-bold tracking-[0.15em] text-[#c8fb98]/68">
                      COMPATIBLE VERSIONS
                    </span>
                    <strong className="mt-1 block text-[12px] font-semibold text-white/88">
                      选择要安装的版本
                    </strong>
                  </div>
                  <span className="rounded-full border border-white/8 bg-black/18 px-2.5 py-1 text-[8px] text-white/42">
                    {versions.length} 个
                  </span>
                </div>

                <div className="mt-3 flex flex-wrap gap-1.5">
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
                        onClick={() => setVersionFilter(filter)}
                        className={`rounded-full border px-2.5 py-1 text-[8px] font-semibold transition ${
                          versionFilter === filter
                            ? "border-[#c5ff91]/24 bg-[#a8f57a]/12 text-[#d4ffa7]"
                            : "border-white/8 bg-black/14 text-white/38 hover:text-white/70"
                        }`}
                      >
                        {filter === "all" ? "全部" : typeLabels[filter]} · {count}
                      </button>
                    );
                  })}
                </div>

                <div className="view-scroll mt-3 max-h-[235px] space-y-1.5 overflow-y-auto pr-1">
                  {filteredVersions.length === 0 ? (
                    <div className="rounded-[15px] border border-dashed border-white/10 px-3 py-5 text-center text-[9px] leading-4 text-white/34">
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
                          className={`w-full rounded-[14px] border px-3 py-2.5 text-left transition ${
                            selected
                              ? "border-[#c5ff91]/28 bg-[#a8f57a]/10"
                              : "border-white/[0.065] bg-black/14 hover:border-white/14 hover:bg-white/[0.04]"
                          }`}
                        >
                          <span className="flex items-center justify-between gap-2">
                            <strong className="min-w-0 truncate text-[10px] font-semibold text-white/86">
                              {version.versionNumber}
                            </strong>
                            <span
                              className={`shrink-0 rounded-full px-2 py-0.5 text-[7px] font-bold uppercase ${
                                version.versionType === "release"
                                  ? "bg-[#a8f57a]/10 text-[#d2ffa2]"
                                  : version.versionType === "beta"
                                    ? "bg-[#ffcb7c]/10 text-[#ffe0aa]"
                                    : "bg-white/[0.055] text-white/42"
                              }`}
                            >
                              {typeLabels[version.versionType] ??
                                version.versionType}
                            </span>
                          </span>
                          <span className="mt-1 flex items-center justify-between gap-2 text-[8px] text-white/32">
                            <span>{formatDate(version.datePublished)}</span>
                            <span>{formatCount(version.downloads)} 下载</span>
                          </span>
                        </button>
                      );
                    })
                  )}
                </div>

                <div className="mt-3 border-t border-white/[0.07] pt-3">
                  {planLoading ? (
                    <div className="flex items-center gap-2 rounded-[14px] border border-white/[0.06] bg-black/14 px-3 py-2.5 text-[9px] text-white/42">
                      <LoaderCircle size={13} className="animate-spin text-[#c9ff99]" />
                      正在检查版本与必需依赖…
                    </div>
                  ) : planError ? (
                    <div
                      role="alert"
                      className="flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                    >
                      <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">{planError}</span>
                    </div>
                  ) : plan ? (
                    <div>
                      <span className="flex items-center gap-1.5 text-[8px] font-bold tracking-[0.12em] text-[#c8fb98]/64">
                        <Package size={11} />
                        INSTALL PLAN · {plan.items.length} 项
                      </span>
                      <div className="mt-2 space-y-1">
                        {plan.items.map((item) => (
                          <div
                            key={`${item.projectId}:${item.versionId}`}
                            className="flex items-center gap-2 rounded-[11px] bg-black/16 px-2.5 py-1.5"
                          >
                            <span
                              className={`size-1.5 shrink-0 rounded-full ${
                                item.isDependency
                                  ? "bg-[#ffd08d]"
                                  : "bg-[#b8ff7f]"
                              }`}
                            />
                            <span className="min-w-0 flex-1 truncate text-[9px] text-white/66">
                              {item.title}
                            </span>
                            <span className="shrink-0 text-[7px] font-semibold text-white/32">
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
                        <p className="mt-2 flex items-start gap-1.5 text-[8px] leading-4 text-[#ffdfae]/66">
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
                    className="mt-3 rounded-[15px] border border-[#c5ff91]/12 bg-black/18 p-3"
                  >
                    <div className="flex items-center gap-2 text-[9px] text-white/58">
                      {installBusy ? (
                        <LoaderCircle
                          size={13}
                          className="shrink-0 animate-spin text-[#c9ff99]"
                        />
                      ) : installProgress?.error ? (
                        <AlertTriangle
                          size={13}
                          className="shrink-0 text-[#ffb0a5]"
                        />
                      ) : (
                        <Check size={13} className="text-[#c9ff99]" />
                      )}
                      <span className="min-w-0 flex-1 truncate">
                        {installProgress?.message ??
                          "已提交安装请求，正在校验版本与依赖…"}
                      </span>
                      {installProgress && (
                        <span className="font-display text-[8px] text-white/38">
                          {Math.round(progressPercent)}%
                        </span>
                      )}
                    </div>
                    <div className="mt-2 h-1 overflow-hidden rounded-full bg-white/[0.07]">
                      <div
                        className="h-full rounded-full bg-gradient-to-r from-[#7fdc83] to-[#d5ff9c] transition-all duration-200"
                        style={{ width: `${progressPercent}%` }}
                      />
                    </div>
                    {installProgress &&
                      installProgress.total > 0 &&
                      installProgress.modTitle && (
                        <span className="mt-1.5 block truncate text-[8px] text-white/34">
                          {installProgress.modTitle} · {installProgress.current}/
                          {installProgress.total}
                        </span>
                      )}
                  </div>
                )}

                {installError && (
                  <div
                    role="alert"
                    className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                  >
                    <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                    <span className="min-w-0 break-words">{installError}</span>
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => void handleInstall()}
                  disabled={!selectedVersion || !plan || planLoading || installBusy}
                  className="mt-4 flex h-11 w-full items-center justify-center gap-2 rounded-[15px] bg-[#b8ff80] px-4 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:translate-y-0"
                >
                  {installBusy ? (
                    <LoaderCircle size={15} className="animate-spin" />
                  ) : selectedVersion?.versionType === "release" ? (
                    <Download size={14} />
                  ) : (
                    <Sparkles size={14} />
                  )}
                  {installBusy
                    ? "正在校验并安装…"
                    : existing
                      ? "更新并安装"
                      : dependencyCount > 0
                        ? `安装 Mod + ${dependencyCount} 个依赖`
                        : "安装 Mod"}
                </button>
                <p className="mt-2 text-center text-[8px] leading-4 text-white/28">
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
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 pb-36 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="MOD WORKBENCH / MODRINTH"
        title="给世界，添上新玩法。"
        description="浏览与当前实例精确兼容的 Modrinth 项目，检查必需依赖，校验文件完整性后再安装。Vanilla 实例保持原样，不会被修改。"
        action={
          selectedInstance ? (
            <div className="flex items-center gap-3 rounded-[18px] border border-white/10 bg-[#07120f]/64 px-3.5 py-2.5 shadow-[0_18px_50px_rgba(0,0,0,.24)] backdrop-blur-2xl">
              <span className="grid size-9 place-items-center rounded-[12px] border border-white/9 bg-white/[0.045] text-[#ceff9d]">
                <Puzzle size={16} />
              </span>
              <span className="max-w-[190px]">
                <strong className="block truncate text-[10px] font-semibold text-white/82">
                  {selectedInstance.name}
                </strong>
                <span className="mt-0.5 block truncate text-[8px] text-white/36">
                  Minecraft {selectedInstance.minecraftVersion} ·{" "}
                  {selectedLoaderLabel}
                </span>
              </span>
            </div>
          ) : null
        }
      />

      {!selectedInstance ? (
        <div className="view-card-enter mt-7 flex min-h-[360px] flex-col items-center justify-center rounded-[27px] border border-dashed border-white/13 bg-[#07120f]/58 px-8 text-center backdrop-blur-2xl">
          <span className="grid size-16 place-items-center rounded-[22px] border border-[#b8ff80]/16 bg-[#b8ff80]/8 text-[#cfff9e]">
            <Puzzle size={26} strokeWidth={1.65} />
          </span>
          <h3 className="mt-5 text-[22px] font-semibold tracking-[-0.03em] text-white">
            先选择一个本地实例
          </h3>
          <p className="mt-2 max-w-[420px] text-[11px] leading-5 text-white/42">
            模组浏览器会按当前实例的 Minecraft 版本与加载器筛选内容。
            创建一个 Fabric、Quilt 或 Forge 实例后即可开始。
          </p>
          <button
            type="button"
            onClick={onOpenInstances}
            className="mt-5 flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
          >
            <Package size={15} />
            前往实例管理
          </button>
        </div>
      ) : !modded ? (
        <div className="view-card-enter mt-7 overflow-hidden rounded-[27px] border border-white/11 bg-[#07120f]/66 shadow-[0_24px_70px_rgba(0,0,0,.28)] backdrop-blur-2xl">
          <div className="relative h-[132px] overflow-hidden">
            <img
              src={selectedInstance.art}
              alt=""
              className="size-full object-cover opacity-55"
            />
            <div className="absolute inset-0 bg-gradient-to-r from-[#07110e] via-[#07110e]/76 to-[#07110e]/28" />
            <div className="absolute inset-x-0 bottom-0 flex items-end justify-between gap-6 p-6">
              <div className="flex items-center gap-3.5">
                <span className="grid size-12 place-items-center rounded-[17px] border border-white/12 bg-[#07100e]/68 text-[#d5ffa7] backdrop-blur-xl">
                  <Puzzle size={20} />
                </span>
                <div>
                  <span className="text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/70">
                    VANILLA INSTANCE · PROTECTED
                  </span>
                  <h3 className="mt-1 text-[21px] leading-tight font-semibold tracking-[-0.03em] text-white">
                    当前实例是 Vanilla
                  </h3>
                </div>
              </div>
              <span className="rounded-full border border-white/10 bg-black/24 px-3 py-1.5 text-[9px] text-white/48 backdrop-blur-xl">
                {formatMemory(selectedInstance.memoryMb)} · Minecraft{" "}
                {selectedInstance.minecraftVersion}
              </span>
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-5 p-6">
            <div className="max-w-[600px]">
              <p className="text-[12px] leading-6 text-white/72">
                Vanilla 实例不会加载 Mod，也不会被搜索或安装操作修改。请创建一个
                <strong className="mx-1 font-semibold text-[#d4ffa7]">
                  Fabric / Quilt / Forge
                </strong>
                实例，安装加载器后即可浏览并安装 Modrinth 模组。
              </p>
              <p className="mt-2 text-[9px] leading-5 text-white/34">
                现有 「{selectedInstance.name}」 的存档、下载文件与实例配置将完整保留。
              </p>
            </div>
            <button
              type="button"
              onClick={onOpenInstances}
              className="flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98]"
            >
              <Package size={15} />
              前往创建模组实例
            </button>
          </div>
        </div>
      ) : (
        <>
          {!loaderReady ? (
            <div className="view-card-enter mt-7 rounded-[26px] border border-[#c5ff91]/14 bg-gradient-to-br from-[#0a1b13]/82 via-[#07120f]/76 to-[#07120f]/58 p-5 shadow-[0_24px_70px_rgba(0,0,0,.28)] backdrop-blur-2xl">
              <div className="flex flex-wrap items-start justify-between gap-5">
                <div className="flex max-w-[650px] items-start gap-4">
                  <span className="grid size-12 shrink-0 place-items-center rounded-[17px] border border-[#c5ff91]/16 bg-[#a8f57a]/8 text-[#d2ffa2]">
                    <Puzzle size={21} strokeWidth={1.7} />
                  </span>
                  <div>
                    <span className="text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/68">
                      {selectedLoaderName.toUpperCase()} RUNTIME /{" "}
                      {loaderStateLoading ? "CHECKING" : "NOT INSTALLED"}
                    </span>
                    <h3 className="mt-1.5 text-[20px] leading-tight font-semibold tracking-[-0.03em] text-white">
                      {loaderStateLoading
                        ? "正在检查 Loader 安装状态"
                        : `为「${selectedInstance.name}」安装 ${selectedLoaderName} Loader`}
                    </h3>
                    <p className="mt-2 text-[10px] leading-5 text-white/46">
                      将安装与 Minecraft {selectedInstance.minecraftVersion}{" "}
                      兼容的 {selectedLoaderName} Loader。若基础 Vanilla
                      版本尚未安装，后端会先复用官方下载引擎补齐；
                      {selectedInstance.modLoader === "forge"
                        ? "Forge 将通过官方 Installer 与现有 Java 环境完成安装，并校验生成的版本与库文件。"
                        : `随后下载并 SHA-1 校验 ${selectedLoaderName} 所需的全部库。`}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void handleInstallFabric()}
                  disabled={fabricInstalling || loaderStateLoading}
                  className="flex h-11 shrink-0 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-60"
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
                  className="mt-4 rounded-[17px] border border-white/[0.07] bg-black/18 p-4"
                >
                  <div className="flex items-center gap-2.5 text-[10px] text-white/62">
                    {fabricProgress?.error ? (
                      <AlertTriangle size={14} className="shrink-0 text-[#ffb0a5]" />
                    ) : fabricInstalling ? (
                      <LoaderCircle
                        size={14}
                        className="shrink-0 animate-spin text-[#c9ff99]"
                      />
                    ) : (
                      <Check size={14} className="text-[#c9ff99]" />
                    )}
                    <span className="min-w-0 flex-1">
                      {fabricProgress?.message ??
                        `正在连接 ${loaderSourceLabel} 并检查本地安装状态…`}
                    </span>
                    <span className="font-display text-[9px] text-white/38">
                      {Math.round(fabricPercent)}%
                    </span>
                  </div>
                  <div className="mt-2.5 h-1.5 overflow-hidden rounded-full bg-white/[0.07]">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-[#7fdc83] via-[#b7ff7f] to-[#d9ff9e] transition-all duration-300"
                      style={{ width: `${fabricPercent}%` }}
                    />
                  </div>
                  <span className="mt-2 block text-[8px] text-white/30">
                    {fabricProgress?.stage
                      ? `阶段 · ${fabricProgress.stage}`
                      : "下载与校验在 Rust 后台执行，不会阻塞界面"}
                  </span>
                </div>
              )}

              {loaderError && (
                <div
                  role="alert"
                  className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                >
                  <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                  <span className="min-w-0 break-words">{loaderError}</span>
                </div>
              )}
            </div>
          ) : (
            <>
              <div className="view-enter mt-7 flex flex-wrap items-center justify-between gap-4 rounded-[21px] border border-white/[0.075] bg-[#07120f]/58 px-4 py-3 shadow-[0_18px_50px_rgba(0,0,0,.2)] backdrop-blur-2xl">
                <div className="flex items-center gap-3">
                  <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/16 bg-[#a8f57a]/8 px-3 py-1.5 text-[9px] font-semibold text-[#d5ffa8]">
                    <BadgeCheck size={12} />
                    {formatModLoaderVersion(
                      selectedInstance.modLoader,
                      loaderState?.installedVersion,
                    )}
                  </span>
                  <span className="flex items-center gap-1.5 rounded-full border border-white/8 bg-white/[0.025] px-3 py-1.5 text-[9px] text-white/44">
                    Minecraft {selectedInstance.minecraftVersion}
                  </span>
                  <span className="text-[9px] text-white/32">
                    Modrinth 搜索由后端绑定当前实例的版本与加载器
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleInstallFabric()}
                    disabled={fabricInstalling}
                    className="flex h-7 items-center gap-1.5 rounded-full border border-white/9 bg-white/[0.035] px-2.5 text-[8px] font-semibold text-white/52 transition hover:border-white/16 hover:text-white/82 disabled:cursor-wait disabled:opacity-50"
                  >
                    {fabricInstalling ? (
                      <LoaderCircle size={10} className="animate-spin" />
                    ) : (
                      <RefreshCw size={10} />
                    )}
                    重新安装
                  </button>
                  <button
                    type="button"
                    onClick={onOpenInstances}
                    className="flex h-7 items-center gap-1.5 rounded-full border border-white/9 bg-white/[0.035] px-2.5 text-[8px] font-semibold text-white/52 transition hover:border-white/16 hover:text-white/82"
                  >
                    更换版本
                  </button>
                </div>
                <div className="flex items-center gap-2 rounded-[15px] border border-white/[0.075] bg-black/18 p-1">
                  <button
                    type="button"
                    onClick={() => setTab("browse")}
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
                    onClick={() => setTab("installed")}
                    className={`flex h-8 items-center gap-1.5 rounded-[11px] px-3.5 text-[9px] font-semibold transition ${
                      tab === "installed"
                        ? "bg-[#b8ff80] text-[#0a1b13]"
                        : "text-white/48 hover:text-white/80"
                    }`}
                  >
                    <Package size={12} />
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

              {(fabricInstalling || fabricProgress) && (
                <div
                  role="status"
                  className="view-enter mt-3 rounded-[17px] border border-white/[0.07] bg-[#07120f]/58 px-4 py-3 backdrop-blur-2xl"
                >
                  <div className="flex items-center gap-2.5 text-[9px] text-white/58">
                    {fabricProgress?.error ? (
                      <AlertTriangle size={13} className="shrink-0 text-[#ffb0a5]" />
                    ) : fabricInstalling ? (
                      <LoaderCircle
                        size={13}
                        className="shrink-0 animate-spin text-[#c9ff99]"
                      />
                    ) : (
                      <Check size={13} className="text-[#c9ff99]" />
                    )}
                    <span className="min-w-0 flex-1">
                      {fabricProgress?.message ??
                        `正在连接 ${loaderSourceLabel} 并检查本地安装状态…`}
                    </span>
                    <span className="font-display text-[8px] text-white/38">
                      {Math.round(fabricPercent)}%
                    </span>
                  </div>
                  <div className="mt-2 h-1 overflow-hidden rounded-full bg-white/[0.07]">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-[#7fdc83] via-[#b7ff7f] to-[#d9ff9e] transition-all duration-300"
                      style={{ width: `${fabricPercent}%` }}
                    />
                  </div>
                </div>
              )}

              {loaderError && (
                <div
                  role="alert"
                  className="view-enter mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                >
                  <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                  <span className="min-w-0 break-words">{loaderError}</span>
                </div>
              )}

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
                        aria-label="搜索 Modrinth Mod"
                        placeholder={
                          selectedInstance.modLoader === "forge"
                            ? "搜索 Modrinth — 例如 JEI、Create、Forge API…"
                            : "搜索 Modrinth — 例如 Sodium、Lithium、Fabric API…"
                        }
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
                      }}
                      disabled={searchLoading || !query}
                      aria-label="清空搜索"
                      className="grid h-12 w-12 shrink-0 place-items-center rounded-[16px] border border-white/9 bg-white/[0.035] text-white/42 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-25"
                    >
                      <X size={15} />
                    </button>
                  </form>

                  <div className="mt-4 flex items-center justify-between gap-4">
                    <div className="flex items-center gap-2 text-[9px] text-white/34">
                      <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/12 bg-[#a8f57a]/[0.045] px-2.5 py-1 text-[#d2ffa2]/72">
                        <Puzzle size={10} />
                        {selectedInstance.modLoader} · MC{" "}
                        {selectedInstance.minecraftVersion}
                      </span>
                      {query.trim() ? (
                        <span>
                          「{query.trim()}」共 {totalHits} 个兼容结果
                        </span>
                      ) : (
                        <span>当前实例的热门兼容 Mod</span>
                      )}
                    </div>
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
                      刷新结果
                    </button>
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
                          className="flex h-[138px] animate-pulse items-center gap-4 rounded-[21px] border border-white/[0.06] bg-[#07120f]/48 p-4"
                        >
                          <span className="size-[62px] shrink-0 rounded-[17px] bg-white/[0.055]" />
                          <span className="flex-1 space-y-2.5">
                            <span className="block h-3 w-1/2 rounded bg-white/[0.07]" />
                            <span className="block h-2 w-full rounded bg-white/[0.04]" />
                            <span className="block h-2 w-3/4 rounded bg-white/[0.04]" />
                          </span>
                        </div>
                      ))}
                    </div>
                  ) : hits.length === 0 ? (
                    <div className="mt-4 flex min-h-[250px] flex-col items-center justify-center rounded-[24px] border border-dashed border-white/11 bg-[#07120f]/40 px-8 text-center">
                      <Search size={26} className="text-white/22" />
                      <strong className="mt-3 text-[14px] font-semibold text-white/72">
                        没有找到兼容的 Mod
                      </strong>
                      <span className="mt-1 text-[9px] text-white/34">
                        尝试其他关键词；结果始终限制为 Minecraft{" "}
                        {selectedInstance.minecraftVersion} ·{" "}
                        {selectedInstance.modLoader}
                      </span>
                    </div>
                  ) : (
                    <>
                      <div className="mt-4 grid grid-cols-2 gap-3.5">
                        {hits.map((hit, index) => {
                          const installedMod = installed.find(
                            (mod) => mod.projectId === hit.projectId,
                          );
                          return (
                            <button
                              key={hit.projectId}
                              type="button"
                              onClick={() => setDetailProjectId(hit.projectId)}
                              className="view-card-enter group relative flex min-h-[138px] items-start gap-4 rounded-[21px] border border-white/9 bg-[#07120f]/60 p-4 text-left shadow-[0_18px_50px_rgba(0,0,0,.22)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-[#c5ff91]/22 hover:bg-[#07120f]/78"
                              style={{ animationDelay: `${Math.min(index, 8) * 35}ms` }}
                            >
                              <ModIcon
                                source={hit.iconUrl}
                                alt={hit.title}
                                className="size-[64px] rounded-[18px] border border-white/11"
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
                                  {installedMod ? (
                                    <span className="flex shrink-0 items-center gap-1 rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/8 px-2 py-0.5 text-[7px] font-semibold text-[#d3ffa3]">
                                      <Check size={9} />
                                      已安装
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
                                <span className="mt-2.5 flex flex-wrap items-center gap-2 text-[8px] text-white/30">
                                  <span className="flex items-center gap-1 text-white/44">
                                    <Download size={10} />
                                    {formatCount(hit.downloads)}
                                  </span>
                                  <span className="size-0.5 rounded-full bg-white/20" />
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
                                  <span className="ml-auto text-[#d2ffa2]/58">
                                    兼容 {selectedInstance.minecraftVersion}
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
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <span className="text-[9px] font-bold tracking-[0.15em] text-[#c8fb98]/64">
                        MANAGED MODS / CURRENT INSTANCE
                      </span>
                      <p className="mt-1 text-[10px] text-white/38">
                        已启用 {activeCount} 个 · 已禁用{" "}
                        {installed.length - activeCount} 个 · 所有文件均来自
                        Modrinth 并通过哈希校验
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => void refreshInstalled()}
                      disabled={installedLoading}
                      className="flex h-9 items-center gap-1.5 rounded-[12px] border border-white/9 bg-white/[0.035] px-3.5 text-[9px] font-semibold text-white/48 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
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
                      className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                    >
                      <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">{installedError}</span>
                    </div>
                  )}

                  {installedLoading && installed.length === 0 ? (
                    <div className="mt-4 flex min-h-[220px] items-center justify-center rounded-[24px] border border-white/[0.065] bg-[#07120f]/40 text-[10px] text-white/38">
                      <LoaderCircle
                        size={15}
                        className="mr-2 animate-spin text-[#c9ff99]"
                      />
                      正在读取实例中的 Mod…
                    </div>
                  ) : installed.length === 0 ? (
                    <div className="mt-4 flex min-h-[300px] flex-col items-center justify-center rounded-[26px] border border-dashed border-white/12 bg-[#07120f]/42 px-8 text-center backdrop-blur-xl">
                      <span className="grid size-16 place-items-center rounded-[22px] border border-[#b8ff80]/14 bg-[#b8ff80]/7 text-[#cfff9e]">
                        <Package size={26} strokeWidth={1.6} />
                      </span>
                      <h3 className="mt-4 text-[19px] font-semibold tracking-[-0.025em] text-white/86">
                        这个实例还没有 Mod
                      </h3>
                      <p className="mt-2 max-w-[380px] text-[10px] leading-5 text-white/40">
                        回到 Modrinth
                        浏览页搜索并安装第一个兼容模组。依赖与文件哈希会在安装前完整检查。
                      </p>
                      <button
                        type="button"
                        onClick={() => setTab("browse")}
                        className="mt-5 flex h-10 items-center gap-2 rounded-[14px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
                      >
                        <Search size={13} />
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
                            className={`flex items-center gap-4 rounded-[20px] border p-3.5 shadow-[0_16px_44px_rgba(0,0,0,.2)] backdrop-blur-2xl transition ${
                              mod.enabled
                                ? "border-white/9 bg-[#07120f]/62"
                                : "border-white/[0.055] bg-[#07120f]/34 opacity-65"
                            }`}
                          >
                            <ModIcon
                              source={mod.iconUrl}
                              alt={mod.title}
                              className="size-[58px] rounded-[16px] border border-white/10"
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-2">
                                <button
                                  type="button"
                                  onClick={() => setDetailProjectId(mod.projectId)}
                                  className="truncate text-left text-[13px] font-semibold text-white/90 transition hover:text-[#d5ffa8]"
                                >
                                  {mod.title}
                                </button>
                                <span className="rounded-full border border-white/8 bg-white/[0.035] px-2 py-0.5 font-mono text-[8px] text-white/42">
                                  {mod.versionNumber}
                                </span>
                                <span
                                  className={`rounded-full border px-2 py-0.5 text-[7px] font-semibold ${
                                    mod.enabled
                                      ? "border-[#c5ff91]/14 bg-[#a8f57a]/8 text-[#d2ffa2]"
                                      : "border-[#ffd08d]/14 bg-[#ffd08d]/7 text-[#ffe0aa]"
                                  }`}
                                >
                                  {mod.enabled ? "已启用" : "已禁用"}
                                </span>
                              </div>
                              <div className="mt-1.5 flex flex-wrap items-center gap-2 text-[8px] text-white/30">
                                <span
                                  className="max-w-[340px] truncate font-mono"
                                  title={mod.filename}
                                >
                                  {mod.filename}
                                </span>
                                <span className="size-0.5 rounded-full bg-white/20" />
                                <span>{formatDate(new Date(mod.installedAt).toISOString())}</span>
                                <span className="size-0.5 rounded-full bg-white/20" />
                                <span>
                                  SHA-1 {mod.sha1.slice(0, 10)}…
                                </span>
                                {requiredCount > 0 && (
                                  <>
                                    <span className="size-0.5 rounded-full bg-white/20" />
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
                                title={mod.enabled ? "禁用 Mod" : "启用 Mod"}
                                disabled={busy}
                                onClick={() => void handleToggleMod(mod)}
                                className={`relative h-8 w-[54px] rounded-full border transition disabled:cursor-wait disabled:opacity-50 ${
                                  mod.enabled
                                    ? "border-[#c5ff91]/28 bg-[#a8f57a]/22"
                                    : "border-white/10 bg-white/[0.055]"
                                }`}
                              >
                                <span
                                  className={`absolute top-1/2 grid size-6 -translate-y-1/2 place-items-center rounded-full shadow-[0_4px_12px_rgba(0,0,0,.3)] transition duration-300 ${
                                    mod.enabled
                                      ? "left-[25px] bg-[#c7ff92] text-[#0a1b13]"
                                      : "left-[3px] bg-white/42 text-white/72"
                                  }`}
                                >
                                  {busy ? (
                                    <LoaderCircle size={11} className="animate-spin" />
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
                                className="grid size-10 place-items-center rounded-[13px] border border-white/8 bg-white/[0.03] text-white/34 transition hover:border-[#ff9585]/18 hover:bg-[#ff7d6c]/8 hover:text-[#ffb8ae]"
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
