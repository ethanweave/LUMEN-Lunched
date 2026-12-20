import {
  AlertTriangle,
  ArrowRight,
  BadgeCheck,
  Check,
  Download,
  FileArchive,
  HardDrive,
  Info,
  Layers3,
  LoaderCircle,
  PackageOpen,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import {
  useEffect,
  useMemo,
  useState,
  type FormEvent,
} from "react";
import { createPortal } from "react-dom";
import { getErrorMessage } from "../lib/instanceApi";
import {
  cancelModpackOperation,
  getModrinthModpack,
  getModrinthModpackVersions,
  importModpackArchive,
  inspectModrinthModpackVersion,
  installModrinthModpack,
  updateModpack,
} from "../lib/modpackApi";
import type {
  InstalledModpack,
  ModpackArchiveInspection,
  ModpackInstallResult,
  ModpackInstallSnapshot,
  ModpackProject,
  ModpackUpdateInfo,
  ModpackUpdateResult,
  ModpackVersion,
} from "../types";
import {
  LoaderBadges,
  ModpackIcon,
  OperationProgress,
  formatBytes,
  formatCount,
  formatDate,
  formatLoaderVersion,
  isLoaderListSupported,
  isSupportedLoader,
  modpackVersionTypeLabels,
} from "./ModpackShared";

interface ModpackDetailDialogProps {
  projectId: string;
  progress: ModpackInstallSnapshot | null;
  onResetProgress: () => void;
  onClose: () => void;
  onInstalled: (result: ModpackInstallResult) => Promise<void> | void;
}

export function ModpackDetailDialog({
  projectId,
  progress,
  onResetProgress,
  onClose,
  onInstalled,
}: ModpackDetailDialogProps) {
  const [project, setProject] = useState<ModpackProject | null>(null);
  const [versions, setVersions] = useState<ModpackVersion[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [versionFilter, setVersionFilter] = useState<
    "all" | "release" | "beta" | "alpha"
  >("all");
  const [selectedVersionId, setSelectedVersionId] = useState<string | null>(
    null,
  );
  const [inspection, setInspection] =
    useState<ModpackArchiveInspection | null>(null);
  const [inspectionLoading, setInspectionLoading] = useState(false);
  const [inspectionError, setInspectionError] = useState<string | null>(null);
  const [instanceName, setInstanceName] = useState("");
  const [installBusy, setInstallBusy] = useState(false);
  const [installError, setInstallError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    setProject(null);
    setVersions([]);
    setSelectedVersionId(null);
    setInspection(null);
    setInspectionError(null);
    setInstallError(null);
    setVersionFilter("all");
    void Promise.all([
      getModrinthModpack(projectId),
      getModrinthModpackVersions(projectId),
    ])
      .then(([nextProject, nextVersions]) => {
        if (cancelled) return;
        setProject(nextProject);
        setVersions(nextVersions);
        setInstanceName((current) =>
          current.trim() ? current : nextProject.title.slice(0, 48),
        );
        const initial =
          nextVersions.find(
            (version) =>
              version.versionType === "release" &&
              isLoaderListSupported(version.loaders),
          ) ??
          nextVersions.find((version) =>
            isLoaderListSupported(version.loaders),
          ) ??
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
  }, [projectId, reloadToken]);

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
      filteredVersions.some(
        (version) =>
          version.id === selectedVersionId &&
          isLoaderListSupported(version.loaders),
      )
    ) {
      return;
    }
    const next = filteredVersions.find((version) =>
      isLoaderListSupported(version.loaders),
    );
    setSelectedVersionId(next?.id ?? null);
  }, [filteredVersions, selectedVersionId]);

  useEffect(() => {
    if (!selectedVersionId) {
      setInspection(null);
      setInspectionError(null);
      setInspectionLoading(false);
      return;
    }
    let cancelled = false;
    setInspectionLoading(true);
    setInspection(null);
    setInspectionError(null);
    setInstallError(null);
    void inspectModrinthModpackVersion(selectedVersionId)
      .then((nextInspection) => {
        if (!cancelled) setInspection(nextInspection);
      })
      .catch((error) => {
        if (!cancelled) setInspectionError(getErrorMessage(error));
      })
      .finally(() => {
        if (!cancelled) setInspectionLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedVersionId]);

  const activeProgress =
    progress?.operation === "install" ? progress : null;

  useEffect(() => {
    if (activeProgress?.error) setInstallError(activeProgress.error);
  }, [activeProgress?.error]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !installBusy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [installBusy, onClose]);

  const selectedVersion =
    versions.find((version) => version.id === selectedVersionId) ?? null;
  const selectedSupported = selectedVersion
    ? isLoaderListSupported(selectedVersion.loaders)
    : false;
  const inspectionSupported = inspection
    ? isSupportedLoader(inspection.loader)
    : false;
  const hasSupportedVersion = versions.some((version) =>
    isLoaderListSupported(version.loaders),
  );
  const filteredHasSupported = filteredVersions.some((version) =>
    isLoaderListSupported(version.loaders),
  );
  const versionTypes = ["all", "release", "beta", "alpha"] as const;

  async function handleInstall(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (installBusy || !selectedVersionId || !inspection) return;
    const trimmedName = instanceName.trim();
    if (!trimmedName) {
      setInstallError("请输入新实例名称");
      return;
    }
    if (Array.from(trimmedName).length > 48) {
      setInstallError("实例名称不能超过 48 个字符");
      return;
    }
    if (!inspectionSupported) {
      setInstallError(
        "当前仅支持 Vanilla、Fabric、Quilt 或 Forge 整合包，无法安装此版本",
      );
      return;
    }

    setInstallBusy(true);
    setInstallError(null);
    onResetProgress();
    try {
      const result = await installModrinthModpack(
        projectId,
        selectedVersionId,
        trimmedName,
      );
      setInstallBusy(false);
      await onInstalled(result);
    } catch (error) {
      setInstallError(getErrorMessage(error));
      setInstallBusy(false);
    }
  }

  async function handleCancelOperation() {
    if (!installBusy || cancelling) return;
    setCancelling(true);
    try {
      const cancelled = await cancelModpackOperation();
      if (!cancelled) setCancelling(false);
    } catch (error) {
      setInstallError(getErrorMessage(error));
      setCancelling(false);
    }
  }

  return createPortal(
    <div
      className="launch-overlay fixed inset-0 z-[84] grid place-items-center px-5 py-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-detail-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭整合包详情窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={() => !installBusy && onClose()}
      />

      <div className="launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[980px] flex-col overflow-hidden rounded-[30px] border border-white/13 bg-[#081410]/97 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative shrink-0 overflow-hidden border-b border-white/[0.07] px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-24 -right-12 size-72 rounded-full bg-[#55dca8]/10 blur-[85px]" />
          <button
            type="button"
            aria-label="关闭整合包详情窗口"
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
                  MODRINTH / MODPACK DETAILS
                </span>
                <strong className="mt-2 block text-[18px] font-semibold text-white/80">
                  正在读取整合包与兼容版本…
                </strong>
              </div>
            </div>
          ) : project ? (
            <div className="relative flex items-center gap-4 pr-12">
              <ModpackIcon
                source={project.iconUrl}
                alt={project.title}
                className="size-[66px] rounded-[20px] border border-white/12"
              />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/68">
                  <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                  MODRINTH / MODPACK
                </div>
                <h2
                  id="modpack-detail-title"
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
                </div>
              </div>
            </div>
          ) : (
            <div className="flex h-[88px] items-center gap-4">
              <span className="grid size-14 place-items-center rounded-[18px] border border-[#ff9585]/16 bg-[#ff7d6c]/8 text-[#ffb2a7]">
                <AlertTriangle size={20} />
              </span>
              <div>
                <span className="text-[9px] font-bold tracking-[0.16em] text-[#ffc0b6]/68">
                  MODRINTH / UNAVAILABLE
                </span>
                <strong className="mt-2 block text-[18px] font-semibold text-white/80">
                  无法读取整合包详情
                </strong>
              </div>
            </div>
          )}
        </div>

        <div className="view-scroll min-h-0 flex-1 overflow-y-auto px-6 py-5">
          {loadError ? (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-4 rounded-[18px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 p-4 text-[10px] leading-5 text-[#ffc0b6]"
            >
              <span className="flex items-start gap-3">
                <AlertTriangle size={16} className="mt-0.5 shrink-0" />
                <span>
                  <strong className="block font-semibold">
                    无法读取整合包信息
                  </strong>
                  <span className="mt-1 block">{loadError}</span>
                </span>
              </span>
              <button
                type="button"
                onClick={() => setReloadToken((value) => value + 1)}
                className="flex h-9 items-center gap-1.5 rounded-[12px] border border-white/10 bg-white/[0.05] px-3.5 text-[9px] font-semibold text-white/70 transition hover:bg-white/10 hover:text-white"
              >
                <RefreshCw size={12} />
                重试
              </button>
            </div>
          ) : loading ? (
            <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_350px]">
              <div className="space-y-4">
                {[92, 170, 78].map((height) => (
                  <div
                    key={height}
                    className="animate-pulse rounded-[20px] border border-white/[0.06] bg-white/[0.025]"
                    style={{ height }}
                  />
                ))}
              </div>
              <div className="h-[360px] animate-pulse rounded-[21px] border border-white/[0.06] bg-white/[0.025]" />
            </div>
          ) : project ? (
            <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_350px]">
              <div className="min-w-0">
                <section className="rounded-[20px] border border-white/[0.075] bg-white/[0.025] p-4">
                  <span className="text-[8px] font-bold tracking-[0.15em] text-white/30">
                    ABOUT THIS MODPACK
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
                  <div className="view-scroll mt-3 max-h-[230px] overflow-y-auto pr-2 text-[10px] leading-[1.85] whitespace-pre-wrap text-white/52">
                    {project.body.trim() || "该项目未提供额外说明。"}
                  </div>
                </section>

                <div className="mt-4 grid grid-cols-2 gap-2.5">
                  <div className="rounded-[16px] border border-white/[0.07] bg-white/[0.025] px-3.5 py-3">
                    <span className="text-[8px] font-bold tracking-[0.12em] text-white/28">
                      LOADER SUPPORT
                    </span>
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      <LoaderBadges loaders={project.loaders} />
                    </div>
                  </div>
                  <div className="rounded-[16px] border border-white/[0.07] bg-white/[0.025] px-3.5 py-3">
                    <span className="text-[8px] font-bold tracking-[0.12em] text-white/28">
                      GAME VERSIONS
                    </span>
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {project.gameVersions.slice(0, 6).map((version) => (
                        <span
                          key={version}
                          className="rounded-full border border-white/8 bg-black/16 px-2 py-0.5 font-display text-[8px] text-white/52"
                        >
                          {version}
                        </span>
                      ))}
                      {project.gameVersions.length > 6 && (
                        <span className="px-1 py-0.5 text-[8px] text-white/32">
                          +{project.gameVersions.length - 6}
                        </span>
                      )}
                      {project.gameVersions.length === 0 && (
                        <span className="text-[8px] text-white/32">
                          由版本清单决定
                        </span>
                      )}
                    </div>
                  </div>
                </div>

                <div className="mt-4 flex items-start gap-3 rounded-[18px] border border-[#c5ff91]/12 bg-gradient-to-br from-[#a8f57a]/[0.055] to-[#07120f]/35 p-4">
                  <ShieldCheck
                    size={17}
                    className="mt-0.5 shrink-0 text-[#cfff9e]"
                  />
                  <div>
                    <strong className="block text-[10px] font-semibold text-white/82">
                      独立实例安装
                    </strong>
                    <p className="mt-1 text-[9px] leading-5 text-white/42">
                      整合包会创建新的独立实例与游戏目录，不会修改现有实例或存档。当前启动器支持
                      Vanilla、Fabric、Quilt 与 Forge；NeoForge
                      版本会被明确标记并阻止安装。
                    </p>
                  </div>
                </div>
              </div>

              <form
                onSubmit={(event) => void handleInstall(event)}
                className="min-w-0 self-start rounded-[21px] border border-[#c5ff91]/12 bg-gradient-to-b from-[#a8f57a]/[0.055] to-[#07120f]/44 p-4"
              >
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <span className="text-[8px] font-bold tracking-[0.15em] text-[#c8fb98]/68">
                      AVAILABLE VERSIONS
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
                        aria-pressed={versionFilter === filter}
                        onClick={() => setVersionFilter(filter)}
                        className={`rounded-full border px-2.5 py-1 text-[8px] font-semibold transition ${
                          versionFilter === filter
                            ? "border-[#c5ff91]/24 bg-[#a8f57a]/12 text-[#d4ffa7]"
                            : "border-white/8 bg-black/14 text-white/38 hover:text-white/70"
                        }`}
                      >
                        {filter === "all"
                          ? "全部"
                          : modpackVersionTypeLabels[filter] ?? filter}{" "}
                        · {count}
                      </button>
                    );
                  })}
                </div>

                <div className="view-scroll mt-3 max-h-[230px] space-y-1.5 overflow-y-auto pr-1">
                  {filteredVersions.length === 0 ? (
                    <div className="rounded-[15px] border border-dashed border-white/10 px-3 py-5 text-center text-[9px] leading-4 text-white/34">
                      该筛选条件下没有可用版本。
                    </div>
                  ) : (
                    filteredVersions.map((version) => {
                      const selected = version.id === selectedVersionId;
                      const supported = isLoaderListSupported(version.loaders);
                      return (
                        <button
                          key={version.id}
                          type="button"
                          aria-pressed={selected}
                          disabled={!supported}
                          title={
                            supported
                              ? undefined
                              : "当前仅支持 Vanilla、Fabric、Quilt 或 Forge，此版本不可安装"
                          }
                          onClick={() => setSelectedVersionId(version.id)}
                          className={`w-full rounded-[14px] border px-3 py-2.5 text-left transition ${
                            selected
                              ? "border-[#c5ff91]/28 bg-[#a8f57a]/10"
                              : supported
                                ? "border-white/[0.065] bg-black/14 hover:border-white/14 hover:bg-white/[0.04]"
                                : "cursor-not-allowed border-white/[0.045] bg-black/10 opacity-55"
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
                              {modpackVersionTypeLabels[version.versionType] ??
                                version.versionType}
                            </span>
                          </span>
                          <span className="mt-1.5 flex flex-wrap gap-1">
                            <LoaderBadges loaders={version.loaders} />
                          </span>
                          <span className="mt-1.5 flex items-center justify-between gap-2 text-[8px] text-white/32">
                            <span>{formatDate(version.datePublished)}</span>
                            <span>{formatCount(version.downloads)} 下载</span>
                          </span>
                        </button>
                      );
                    })
                  )}
                </div>

                {!hasSupportedVersion && versions.length > 0 && (
                  <div
                    role="alert"
                    className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ffd08d]/18 bg-[#ffd08d]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffe0aa]"
                  >
                    <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                    <span>
                      此整合包仅提供 NeoForge
                      或其他当前不支持的加载器版本，无法安装。
                    </span>
                  </div>
                )}
                {hasSupportedVersion &&
                  !filteredHasSupported &&
                  filteredVersions.length > 0 && (
                    <div className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ffd08d]/16 bg-[#ffd08d]/7 px-3 py-2.5 text-[9px] leading-4 text-[#ffe0aa]">
                      <Info size={13} className="mt-0.5 shrink-0" />
                      <span>
                        当前版本类型下没有适用于 Vanilla / Fabric / Quilt /
                        Forge 的版本，请切换筛选条件。
                      </span>
                    </div>
                  )}

                <div className="mt-3 border-t border-white/[0.07] pt-3">
                  {inspectionLoading ? (
                    <div className="flex items-center gap-2 rounded-[14px] border border-white/[0.06] bg-black/14 px-3 py-2.5 text-[9px] text-white/42">
                      <LoaderCircle
                        size={13}
                        className="animate-spin text-[#c9ff99]"
                      />
                      正在检查 .mrpack 清单与加载器版本…
                    </div>
                  ) : inspectionError ? (
                    <div
                      role="alert"
                      className="flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
                    >
                      <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">
                        {inspectionError}
                      </span>
                    </div>
                  ) : inspection ? (
                    <div>
                      <span className="flex items-center gap-1.5 text-[8px] font-bold tracking-[0.12em] text-[#c8fb98]/64">
                        <BadgeCheck size={11} />
                        ARCHIVE INSPECTION · 已校验
                      </span>
                      <div className="mt-2 grid grid-cols-2 gap-1.5">
                        <div className="rounded-[12px] bg-black/16 px-2.5 py-2">
                          <span className="block text-[7px] tracking-[0.08em] text-white/28">
                            MINECRAFT
                          </span>
                          <strong className="mt-0.5 block text-[9px] font-semibold text-white/72">
                            {inspection.minecraftVersion}
                          </strong>
                        </div>
                        <div className="rounded-[12px] bg-black/16 px-2.5 py-2">
                          <span className="block text-[7px] tracking-[0.08em] text-white/28">
                            LOADER
                          </span>
                          <strong
                            className={`mt-0.5 block text-[9px] font-semibold ${
                              inspectionSupported
                                ? "text-white/72"
                                : "text-[#ffe0aa]"
                            }`}
                          >
                            {formatLoaderVersion(
                              inspection.loader,
                              inspection.loaderVersion,
                            )}
                          </strong>
                        </div>
                        <div className="rounded-[12px] bg-black/16 px-2.5 py-2">
                          <span className="block text-[7px] tracking-[0.08em] text-white/28">
                            FILES / SIZE
                          </span>
                          <strong className="mt-0.5 block text-[9px] font-semibold text-white/72">
                            {inspection.files} 个 ·{" "}
                            {formatBytes(inspection.totalBytes)}
                          </strong>
                        </div>
                        <div className="rounded-[12px] bg-black/16 px-2.5 py-2">
                          <span className="block text-[7px] tracking-[0.08em] text-white/28">
                            OVERRIDES
                          </span>
                          <strong className="mt-0.5 block text-[9px] font-semibold text-white/72">
                            {inspection.overrides} 项
                          </strong>
                        </div>
                      </div>
                      {!inspectionSupported && (
                        <div
                          role="alert"
                          className="mt-2.5 flex items-start gap-2 rounded-[13px] border border-[#ffd08d]/18 bg-[#ffd08d]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffe0aa]"
                        >
                          <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                          <span>
                            检测到 {formatLoaderVersion(
                              inspection.loader,
                              inspection.loaderVersion,
                            )}。当前启动器暂不支持此加载器，无法安装此版本。
                          </span>
                        </div>
                      )}
                      {inspection.warnings.length > 0 && (
                        <div className="mt-2.5 rounded-[13px] border border-[#ffd08d]/14 bg-[#ffd08d]/6 px-3 py-2.5">
                          <span className="flex items-center gap-1.5 text-[8px] font-semibold text-[#ffe0aa]/82">
                            <Info size={11} />
                            {inspection.warnings.length} 条安装提示
                          </span>
                          <ul className="mt-1.5 space-y-1 text-[8px] leading-4 text-white/42">
                            {inspection.warnings.slice(0, 4).map((warning) => (
                              <li key={warning}>· {warning}</li>
                            ))}
                          </ul>
                        </div>
                      )}
                    </div>
                  ) : !selectedSupported && versions.length > 0 ? (
                    <div className="rounded-[14px] border border-dashed border-white/10 px-3 py-3 text-[9px] leading-4 text-white/34">
                      请选择一个兼容 Vanilla、Fabric、Quilt 或 Forge
                      的版本以检查安装清单。
                    </div>
                  ) : null}
                </div>

                <label className="mt-3 block">
                  <span className="mb-1.5 flex items-center justify-between gap-2 text-[8px] font-bold tracking-[0.12em] text-white/36">
                    <span>新实例名称</span>
                    <span className="font-normal tracking-normal text-white/24">
                      创建后仍可重命名
                    </span>
                  </span>
                  <input
                    value={instanceName}
                    onChange={(event) => setInstanceName(event.target.value)}
                    maxLength={48}
                    disabled={installBusy}
                    aria-label="新实例名称"
                    autoComplete="off"
                    spellCheck={false}
                    placeholder="输入新实例名称"
                    className="h-10 w-full rounded-[13px] border border-white/10 bg-black/24 px-3 text-[10px] font-medium text-white outline-none transition placeholder:text-white/24 focus:border-[#b8ff80]/42 focus:bg-black/34 disabled:opacity-50"
                  />
                </label>

                {(installBusy || activeProgress) && (
                  <div className="mt-3">
                    <OperationProgress
                      progress={activeProgress}
                      busy={installBusy}
                      fallbackMessage="正在提交安装请求并校验整合包清单…"
                      cancelling={cancelling}
                      onCancel={() => void handleCancelOperation()}
                    />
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
                  type="submit"
                  disabled={
                    installBusy ||
                    !selectedVersion ||
                    !inspection ||
                    !inspectionSupported ||
                    inspectionLoading ||
                    !instanceName.trim()
                  }
                  className="mt-4 flex h-11 w-full items-center justify-center gap-2 rounded-[15px] bg-[#b8ff80] px-4 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:translate-y-0"
                >
                  {installBusy ? (
                    <LoaderCircle size={15} className="animate-spin" />
                  ) : selectedVersion?.versionType === "release" ? (
                    <PackageOpen size={15} />
                  ) : (
                    <Sparkles size={15} />
                  )}
                  {installBusy
                    ? "正在安装整合包…"
                    : inspection && !inspectionSupported
                      ? "不支持该加载器"
                      : !selectedVersion
                        ? versions.length > 0 && !hasSupportedVersion
                          ? "当前整合包不支持安装"
                          : hasSupportedVersion && !filteredHasSupported
                            ? "请切换兼容版本筛选"
                            : "请选择兼容版本"
                        : "安装整合包"}
                </button>
                <p className="mt-2 text-center text-[8px] leading-4 text-white/28">
                  支持 Vanilla / Fabric / Quilt / Forge · 安装前由 Rust 校验
                  .mrpack 清单、文件大小与哈希
                </p>
              </form>
            </div>
          ) : null}
        </div>
      </div>
    </div>,
    document.body,
  );
}

interface ModpackImportDialogProps {
  path: string;
  inspection: ModpackArchiveInspection;
  progress: ModpackInstallSnapshot | null;
  onResetProgress: () => void;
  onClose: () => void;
  onImported: (result: ModpackInstallResult) => Promise<void> | void;
}

export function ModpackImportDialog({
  path,
  inspection,
  progress,
  onResetProgress,
  onClose,
  onImported,
}: ModpackImportDialogProps) {
  const [instanceName, setInstanceName] = useState(
    inspection.packName.trim().slice(0, 48),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const supported = isSupportedLoader(inspection.loader);
  const activeProgress =
    progress?.operation === "import" ? progress : null;

  useEffect(() => {
    if (activeProgress?.error) setError(activeProgress.error);
  }, [activeProgress?.error]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [busy, onClose]);

  async function handleImport(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !supported) return;
    const trimmedName = instanceName.trim();
    if (!trimmedName) {
      setError("请输入新实例名称");
      return;
    }
    if (Array.from(trimmedName).length > 48) {
      setError("实例名称不能超过 48 个字符");
      return;
    }
    setBusy(true);
    setError(null);
    onResetProgress();
    try {
      const result = await importModpackArchive(path, trimmedName);
      setBusy(false);
      await onImported(result);
    } catch (importError) {
      setError(getErrorMessage(importError));
      setBusy(false);
    }
  }

  async function handleCancelOperation() {
    if (!busy || cancelling) return;
    setCancelling(true);
    try {
      const cancelled = await cancelModpackOperation();
      if (!cancelled) setCancelling(false);
    } catch (cancelError) {
      setError(getErrorMessage(cancelError));
      setCancelling(false);
    }
  }

  return createPortal(
    <div
      className="launch-overlay fixed inset-0 z-[86] grid place-items-center px-5 py-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-import-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭导入整合包窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={() => !busy && onClose()}
      />
      <div className="launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[600px] flex-col overflow-hidden rounded-[30px] border border-white/13 bg-[#081410]/97 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative shrink-0 overflow-hidden border-b border-white/[0.07] px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-24 -right-12 size-72 rounded-full bg-[#55dca8]/10 blur-[85px]" />
          <button
            type="button"
            aria-label="关闭导入整合包窗口"
            disabled={busy}
            onClick={onClose}
            className="absolute top-5 right-5 z-10 grid size-9 place-items-center rounded-full border border-white/11 bg-black/24 text-white/58 transition hover:bg-white/10 hover:text-white disabled:cursor-wait disabled:opacity-40"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
          <div className="flex items-center gap-4 pr-12">
            <span className="grid size-14 shrink-0 place-items-center rounded-[18px] border border-[#c5ff91]/16 bg-[#a8f57a]/8 text-[#d2ffa2]">
              <FileArchive size={22} strokeWidth={1.7} />
            </span>
            <div className="min-w-0">
              <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/68">
                <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                LOCAL ARCHIVE / INSPECTED
              </div>
              <h2
                id="modpack-import-title"
                className="mt-1.5 truncate text-[23px] leading-tight font-semibold tracking-[-0.035em] text-white"
              >
                导入本地整合包
              </h2>
              <p
                className="mt-1 truncate text-[8px] text-white/32"
                title={path}
              >
                {inspection.fileName}
              </p>
            </div>
          </div>
        </div>

        <form
          onSubmit={(event) => void handleImport(event)}
          className="view-scroll min-h-0 flex-1 overflow-y-auto px-6 py-5"
        >
          <div className="rounded-[20px] border border-white/[0.075] bg-white/[0.025] p-4">
            <span className="text-[8px] font-bold tracking-[0.15em] text-white/30">
              ARCHIVE SUMMARY
            </span>
            <div className="mt-3 grid grid-cols-2 gap-2.5">
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  MODPACK
                </span>
                <strong className="mt-1 block truncate text-[10px] font-semibold text-white/82">
                  {inspection.packName}
                </strong>
              </div>
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  VERSION
                </span>
                <strong className="mt-1 block truncate text-[10px] font-semibold text-white/82">
                  {inspection.versionNumber}
                </strong>
              </div>
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  MINECRAFT
                </span>
                <strong className="mt-1 block text-[10px] font-semibold text-white/82">
                  {inspection.minecraftVersion}
                </strong>
              </div>
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  LOADER
                </span>
                <strong
                  className={`mt-1 block truncate text-[10px] font-semibold ${
                    supported ? "text-white/82" : "text-[#ffe0aa]"
                  }`}
                >
                  {formatLoaderVersion(
                    inspection.loader,
                    inspection.loaderVersion,
                  )}
                </strong>
              </div>
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  FILES / SIZE
                </span>
                <strong className="mt-1 flex items-center gap-1.5 text-[10px] font-semibold text-white/82">
                  <HardDrive size={11} className="text-[#cfff9e]" />
                  {inspection.files} 个 · {formatBytes(inspection.totalBytes)}
                </strong>
              </div>
              <div className="rounded-[14px] bg-black/18 px-3 py-2.5">
                <span className="block text-[7px] tracking-[0.1em] text-white/28">
                  OVERRIDES
                </span>
                <strong className="mt-1 flex items-center gap-1.5 text-[10px] font-semibold text-white/82">
                  <Layers3 size={11} className="text-[#cfff9e]" />
                  {inspection.overrides} 项
                </strong>
              </div>
            </div>

            {!supported && (
              <div
                role="alert"
                className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ffd08d]/20 bg-[#ffd08d]/8 px-3.5 py-3 text-[9px] leading-5 text-[#ffe0aa]"
              >
                <ShieldAlert size={14} className="mt-0.5 shrink-0" />
                <span>
                  当前启动器暂不支持此加载器，检测到{" "}
                  {formatLoaderVersion(
                    inspection.loader,
                    inspection.loaderVersion,
                  )}
                  。为避免创建无法启动的实例，已阻止导入此加载器的整合包（NeoForge
                  暂未支持）。
                </span>
              </div>
            )}

            {inspection.warnings.length > 0 && (
              <div className="mt-3 rounded-[14px] border border-[#ffd08d]/14 bg-[#ffd08d]/6 px-3.5 py-3">
                <span className="flex items-center gap-1.5 text-[8px] font-semibold text-[#ffe0aa]/82">
                  <Info size={12} />
                  检查提示 · {inspection.warnings.length} 条
                </span>
                <ul className="mt-1.5 space-y-1 text-[8px] leading-4 text-white/42">
                  {inspection.warnings.slice(0, 5).map((warning) => (
                    <li key={warning}>· {warning}</li>
                  ))}
                </ul>
              </div>
            )}
          </div>

          <label className="mt-4 block">
            <span className="mb-1.5 flex items-center justify-between gap-2 text-[8px] font-bold tracking-[0.12em] text-white/36">
              <span>新实例名称</span>
              <span className="font-normal tracking-normal text-white/24">
                导入不会修改现有实例
              </span>
            </span>
            <input
              value={instanceName}
              onChange={(event) => setInstanceName(event.target.value)}
              maxLength={48}
              disabled={busy}
              autoFocus
              aria-label="导入后的新实例名称"
              autoComplete="off"
              spellCheck={false}
              placeholder="输入新实例名称"
              className="h-11 w-full rounded-[14px] border border-white/10 bg-black/24 px-3.5 text-[11px] font-medium text-white outline-none transition placeholder:text-white/24 focus:border-[#b8ff80]/42 focus:bg-black/34 disabled:opacity-50"
            />
          </label>

          <div className="mt-3 flex items-start gap-2.5 rounded-[15px] border border-[#c5ff91]/12 bg-[#a8f57a]/[0.045] px-3.5 py-3 text-[9px] leading-5 text-white/46">
            <ShieldCheck size={15} className="mt-0.5 shrink-0 text-[#cfff9e]" />
            <span>
              导入会在独立实例目录中解压清单、Mod 与 overrides，并校验文件哈希；不会覆盖已有存档或其他实例。
            </span>
          </div>

          {(busy || activeProgress) && (
            <div className="mt-3">
              <OperationProgress
                progress={activeProgress}
                busy={busy}
                fallbackMessage="正在解析 .mrpack 并准备导入…"
                cancelling={cancelling}
                onCancel={() => void handleCancelOperation()}
              />
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          )}

          <div className="sticky bottom-0 z-10 -mx-6 -mb-5 mt-5 flex items-center justify-end gap-2.5 border-t border-white/[0.07] bg-[#081410]/95 px-6 py-4 backdrop-blur-xl">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="h-11 rounded-[15px] border border-white/10 bg-white/[0.035] px-5 text-[10px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={busy || !supported || !instanceName.trim()}
              className="flex h-11 min-w-[132px] items-center justify-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[10px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:translate-y-0"
            >
              {busy ? (
                <LoaderCircle size={14} className="animate-spin" />
              ) : supported ? (
                <FileArchive size={14} />
              ) : (
                <ShieldAlert size={14} />
              )}
              {busy
                ? "正在导入…"
                : supported
                  ? "确认导入"
                  : "不支持此加载器"}
            </button>
          </div>
        </form>
      </div>
    </div>,
    document.body,
  );
}

interface ModpackUpdateDialogProps {
  pack: InstalledModpack;
  info: ModpackUpdateInfo;
  progress: ModpackInstallSnapshot | null;
  isRunning: boolean;
  onResetProgress: () => void;
  onClose: () => void;
  onUpdated: (result: ModpackUpdateResult) => Promise<void> | void;
}

export function ModpackUpdateDialog({
  pack,
  info,
  progress,
  isRunning,
  onResetProgress,
  onClose,
  onUpdated,
}: ModpackUpdateDialogProps) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const activeProgress =
    progress?.operation === "update" &&
    (progress.instanceId === null || progress.instanceId === pack.instanceId)
      ? progress
      : null;

  useEffect(() => {
    if (activeProgress?.error) setError(activeProgress.error);
  }, [activeProgress?.error]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [busy, onClose]);

  async function handleUpdate() {
    if (busy || isRunning || !info.latestVersionId) return;
    setBusy(true);
    setError(null);
    onResetProgress();
    try {
      const result = await updateModpack(
        pack.instanceId,
        info.latestVersionId,
      );
      setBusy(false);
      await onUpdated(result);
    } catch (updateError) {
      setError(getErrorMessage(updateError));
      setBusy(false);
    }
  }

  async function handleCancelOperation() {
    if (!busy || cancelling) return;
    setCancelling(true);
    try {
      const cancelled = await cancelModpackOperation();
      if (!cancelled) setCancelling(false);
    } catch (cancelError) {
      setError(getErrorMessage(cancelError));
      setCancelling(false);
    }
  }

  return createPortal(
    <div
      className="launch-overlay fixed inset-0 z-[86] grid place-items-center px-5 py-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-update-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭更新整合包窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={() => !busy && onClose()}
      />
      <div className="launch-dialog-enter relative flex max-h-[calc(100vh-32px)] w-full max-w-[620px] flex-col overflow-hidden rounded-[30px] border border-white/13 bg-[#081410]/97 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative shrink-0 overflow-hidden border-b border-white/[0.07] px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-24 -right-12 size-72 rounded-full bg-[#55dca8]/10 blur-[85px]" />
          <button
            type="button"
            aria-label="关闭更新整合包窗口"
            disabled={busy}
            onClick={onClose}
            className="absolute top-5 right-5 z-10 grid size-9 place-items-center rounded-full border border-white/11 bg-black/24 text-white/58 transition hover:bg-white/10 hover:text-white disabled:cursor-wait disabled:opacity-40"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
          <div className="flex items-center gap-4 pr-12">
            <ModpackIcon
              source={pack.iconUrl}
              alt={pack.title}
              className="size-[62px] rounded-[19px] border border-white/12"
            />
            <div className="min-w-0">
              <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.16em] text-[#c8fb98]/68">
                <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                MODPACK UPDATE / SAFE REPLACE
              </div>
              <h2
                id="modpack-update-title"
                className="mt-1.5 truncate text-[23px] leading-tight font-semibold tracking-[-0.035em] text-white"
              >
                更新「{pack.title}」
              </h2>
              <p className="mt-1 truncate text-[9px] text-white/38">
                实例「{pack.instanceName}」 · {formatLoaderVersion(
                  pack.loader,
                  pack.loaderVersion,
                )}
              </p>
            </div>
          </div>
        </div>

        <div className="view-scroll min-h-0 flex-1 overflow-y-auto px-6 py-5">
          <div className="flex items-center gap-3 rounded-[20px] border border-white/[0.075] bg-white/[0.025] p-4">
            <div className="min-w-0 flex-1 rounded-[15px] bg-black/18 px-3.5 py-3">
              <span className="block text-[7px] font-bold tracking-[0.12em] text-white/28">
                CURRENT
              </span>
              <strong className="mt-1 block truncate text-[12px] font-semibold text-white/72">
                {info.currentVersionNumber ?? pack.versionNumber}
              </strong>
              <span className="mt-1 block text-[8px] text-white/32">
                Minecraft {pack.minecraftVersion}
              </span>
            </div>
            <span className="grid size-9 shrink-0 place-items-center rounded-full border border-[#c5ff91]/16 bg-[#a8f57a]/8 text-[#cfff9e]">
              <ArrowRight size={16} />
            </span>
            <div className="min-w-0 flex-1 rounded-[15px] border border-[#c5ff91]/18 bg-[#a8f57a]/[0.07] px-3.5 py-3">
              <span className="block text-[7px] font-bold tracking-[0.12em] text-[#c8fb98]/64">
                AVAILABLE
              </span>
              <strong className="mt-1 block truncate text-[12px] font-semibold text-[#d8ffab]">
                {info.latestVersionNumber ?? "未知版本"}
              </strong>
              <span className="mt-1 block text-[8px] text-white/38">
                {info.gameVersions.length > 0
                  ? `Minecraft ${info.gameVersions.slice(0, 3).join(" / ")}`
                  : "以目标版本清单为准"}
              </span>
            </div>
          </div>

          <div className="mt-3 flex flex-wrap items-center gap-2 text-[8px] text-white/38">
            {info.latestVersionType && (
              <span className="rounded-full border border-white/8 bg-white/[0.035] px-2.5 py-1 font-semibold uppercase text-white/58">
                {modpackVersionTypeLabels[info.latestVersionType] ??
                  info.latestVersionType}
              </span>
            )}
            <span>发布于 {formatDate(info.datePublished)}</span>
            <span className="size-0.5 rounded-full bg-white/20" />
            <span>目标加载器</span>
            <LoaderBadges
              loaders={
                info.loaders.length > 0 ? info.loaders : [pack.loader]
              }
            />
          </div>

          <div className="mt-4 rounded-[19px] border border-[#c5ff91]/16 bg-gradient-to-br from-[#a8f57a]/[0.065] to-[#07120f]/38 p-4">
            <div className="flex items-start gap-3">
              <span className="grid size-10 shrink-0 place-items-center rounded-[14px] border border-[#c5ff91]/18 bg-[#a8f57a]/10 text-[#d5ffa7]">
                <ShieldCheck size={18} />
              </span>
              <div className="min-w-0">
                <strong className="block text-[11px] font-semibold text-white/88">
                  存档与自定义文件保护
                </strong>
                <ul className="mt-2 space-y-1.5 text-[9px] leading-5 text-white/48">
                  <li className="flex items-start gap-2">
                    <Check
                      size={11}
                      className="mt-1 shrink-0 text-[#cfff9e]"
                    />
                    <span>
                      更新只替换整合包清单中的受管文件；<strong className="font-semibold text-white/72">saves、截图与个人文件会保留</strong>。
                    </span>
                  </li>
                  <li className="flex items-start gap-2">
                    <Check
                      size={11}
                      className="mt-1 shrink-0 text-[#cfff9e]"
                    />
                    <span>
                      与目标更新冲突的自定义文件不会静默覆盖，更新前会先写入独立备份目录。
                    </span>
                  </li>
                  <li className="flex items-start gap-2">
                    <Check
                      size={11}
                      className="mt-1 shrink-0 text-[#cfff9e]"
                    />
                    <span>
                      更新结果会明确报告新增、替换、移除与保留的文件数量，以及备份路径。
                    </span>
                  </li>
                </ul>
              </div>
            </div>
          </div>

          {isRunning && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-3 text-[9px] leading-5 text-[#ffc0b6]"
            >
              <ShieldAlert size={14} className="mt-0.5 shrink-0" />
              <span>
                实例「{pack.instanceName}」正在运行 Minecraft。请先停止游戏，再更新整合包文件。
              </span>
            </div>
          )}

          {(busy || activeProgress) && (
            <div className="mt-3">
              <OperationProgress
                progress={activeProgress}
                busy={busy}
                fallbackMessage="正在校验目标版本并准备安全更新…"
                cancelling={cancelling}
                onCancel={() => void handleCancelOperation()}
              />
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center justify-end gap-2.5 border-t border-white/[0.07] bg-black/15 px-6 py-4">
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="h-11 rounded-[15px] border border-white/10 bg-white/[0.035] px-5 text-[10px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
          >
            暂不更新
          </button>
          <button
            type="button"
            onClick={() => void handleUpdate()}
            disabled={busy || isRunning || !info.latestVersionId}
            className="flex h-11 min-w-[138px] items-center justify-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[10px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:translate-y-0"
          >
            {busy ? (
              <LoaderCircle size={14} className="animate-spin" />
            ) : isRunning ? (
              <ShieldAlert size={14} />
            ) : (
              <RefreshCw size={14} />
            )}
            {busy
              ? "正在更新…"
              : isRunning
                ? "实例运行中"
                : "确认更新"}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
