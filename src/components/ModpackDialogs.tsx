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

function useCancellingWhileBusy(busy: boolean) {
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    if (!busy) setCancelling(false);
  }, [busy]);

  return [cancelling, setCancelling] as const;
}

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
  const [cancelling, setCancelling] = useCancellingWhileBusy(installBusy);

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
    setCancelling(false);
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
      className="modal-backdrop launch-overlay"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-detail-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭整合包详情窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !installBusy && onClose()}
      />

      <div
        className="modal-panel launch-dialog-enter flex flex-col"
        style={{ width: "min(100%, 940px)" }}
      >
        <div className="modal-header shrink-0 items-start gap-4">
          <div className="min-w-0 flex-1">
          {loading ? (
            <div className="flex min-h-14 items-center gap-4">
              <span className="empty-state-icon">
                <LoaderCircle size={20} className="animate-spin text-secondary" />
              </span>
              <strong className="block text-[20px] font-semibold text-primary">
                正在读取整合包与兼容版本…
              </strong>
            </div>
          ) : project ? (
            <div className="flex min-w-0 items-center gap-4">
              <ModpackIcon
                source={project.iconUrl}
                alt={project.title}
                className="size-16 rounded-[var(--radius-medium)] border border-border"
              />
              <div className="min-w-0 flex-1">
                <h2
                  id="modpack-detail-title"
                  className="truncate text-[23px] leading-tight font-semibold text-primary"
                >
                  {project.title}
                </h2>
                <div className="meta mt-2 flex flex-wrap items-center gap-2">
                  <span>
                    {project.author ? `作者 ${project.author}` : project.slug}
                  </span>
                  <span>·</span>
                  <span className="flex items-center gap-1">
                    <Download size={12} />
                    {formatCount(project.downloads)} 次下载
                  </span>
                  <span>·</span>
                  <span>更新于 {formatDate(project.dateModified)}</span>
                </div>
              </div>
            </div>
          ) : (
            <div className="flex min-h-14 items-center gap-4">
              <span className="empty-state-icon text-danger">
                <AlertTriangle size={20} />
              </span>
              <strong className="block text-[20px] font-semibold text-primary">
                无法读取整合包详情
              </strong>
            </div>
          )}
          </div>
          <button
            type="button"
            aria-label="关闭整合包详情窗口"
            disabled={installBusy}
            onClick={onClose}
            className="icon-button shrink-0"
          >
            <X size={16} strokeWidth={1.7} />
          </button>
        </div>

        <div className="modal-body page-scroll min-h-0 flex-1">
          {loadError ? (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-4 rounded-[var(--radius-medium)] border border-danger bg-surface p-4 text-[13px] leading-5 text-danger"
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
                className="button"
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
                    className="card animate-pulse"
                    style={{ height }}
                  />
                ))}
              </div>
              <div className="card h-[360px] animate-pulse" />
            </div>
          ) : project ? (
            <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_350px]">
              <div className="min-w-0">
                <section className="rounded-[var(--radius-medium)] border border-border bg-surface p-4">
                  <h3 className="section-title">简介</h3>
                  <p className="mt-2.5 text-[14px] leading-6 text-secondary">
                    {project.description}
                  </p>
                  <div className="mt-4 flex flex-wrap gap-1.5">
                    {project.displayCategories.slice(0, 10).map((category) => (
                      <span key={category} className="badge">
                        {category}
                      </span>
                    ))}
                  </div>
                </section>

                <section className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
                  <h3 className="section-title">项目说明</h3>
                  <div className="page-scroll mt-3 max-h-[230px] overflow-y-auto pr-2 text-[13px] leading-6 whitespace-pre-wrap text-secondary">
                    {project.body.trim() || "该项目未提供额外说明。"}
                  </div>
                </section>

                <div className="mt-4 grid grid-cols-2 gap-3">
                  <div className="rounded-[var(--radius-medium)] border border-border bg-surface px-3.5 py-3">
                    <span className="meta">支持加载器</span>
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      <LoaderBadges loaders={project.loaders} />
                    </div>
                  </div>
                  <div className="rounded-[var(--radius-medium)] border border-border bg-surface px-3.5 py-3">
                    <span className="meta">游戏版本</span>
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {project.gameVersions.slice(0, 6).map((version) => (
                        <span key={version} className="badge font-code">
                          {version}
                        </span>
                      ))}
                      {project.gameVersions.length > 6 && (
                        <span className="meta">
                          +{project.gameVersions.length - 6}
                        </span>
                      )}
                      {project.gameVersions.length === 0 && (
                        <span className="meta">由版本清单决定</span>
                      )}
                    </div>
                  </div>
                </div>

                <div className="mt-4 flex items-start gap-3 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
                  <ShieldCheck
                    size={17}
                    className="mt-0.5 shrink-0 text-secondary"
                  />
                  <div>
                    <strong className="block text-[13px] font-semibold text-primary">
                      独立实例安装
                    </strong>
                    <p className="subtitle mt-1">
                      安装会创建独立实例与游戏目录，不会修改现有实例或存档。当前支持
                      Vanilla、Fabric、Quilt 与 Forge；NeoForge 版本无法安装。
                    </p>
                  </div>
                </div>
              </div>

              <form
                onSubmit={(event) => void handleInstall(event)}
                className="card min-w-0 self-start p-4"
              >
                <div className="flex items-center justify-between gap-3">
                  <h3 className="section-title">选择版本</h3>
                  <span className="badge font-code">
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
                        className="segmented-item"
                      >
                        {filter === "all"
                          ? "全部"
                          : modpackVersionTypeLabels[filter] ?? filter}{" "}
                        · {count}
                      </button>
                    );
                  })}
                </div>

                <div className="page-scroll mt-3 max-h-[230px] space-y-1.5 overflow-y-auto pr-1">
                  {filteredVersions.length === 0 ? (
                    <p className="meta px-3 py-5 text-center">
                      此筛选条件下没有可用版本。
                    </p>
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
                          className={`w-full rounded-[var(--radius-small)] border px-3 py-2.5 text-left transition ${
                            selected
                              ? "border-primary bg-sunken"
                              : supported
                                ? "border-border bg-surface hover:border-[var(--border-strong)] hover:bg-sunken"
                                : "cursor-not-allowed border-border bg-surface opacity-55"
                          }`}
                        >
                          <span className="flex items-center justify-between gap-2">
                            <strong className="min-w-0 truncate text-[13px] font-semibold text-primary">
                              {version.versionNumber}
                            </strong>
                            <span
                              className={`badge shrink-0 ${
                                version.versionType === "release"
                                  ? "badge-success"
                                  : version.versionType === "beta"
                                    ? "badge-warning"
                                    : ""
                              }`}
                            >
                              {modpackVersionTypeLabels[version.versionType] ??
                                version.versionType}
                            </span>
                          </span>
                          <span className="mt-1.5 flex flex-wrap gap-1">
                            <LoaderBadges loaders={version.loaders} />
                          </span>
                          <span className="meta mt-1.5 flex items-center justify-between gap-2">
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
                    className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-warning bg-surface px-3 py-2.5 text-[12px] leading-5 text-warning"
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
                    <div className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-warning bg-surface px-3 py-2.5 text-[12px] leading-5 text-warning">
                      <Info size={13} className="mt-0.5 shrink-0" />
                      <span>
                        当前版本类型下没有适用于 Vanilla / Fabric / Quilt /
                        Forge 的版本，请切换筛选条件。
                      </span>
                    </div>
                  )}

                <div className="mt-3 border-t border-border pt-3">
                  {inspectionLoading ? (
                    <div className="flex items-center gap-2 rounded-[var(--radius-small)] bg-sunken px-3 py-2.5 text-[12px] text-secondary">
                      <LoaderCircle
                        size={13}
                        className="animate-spin"
                      />
                      正在检查 .mrpack 清单与加载器版本…
                    </div>
                  ) : inspectionError ? (
                    <div
                      role="alert"
                      className="flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3 py-2.5 text-[12px] leading-5 text-danger"
                    >
                      <ShieldAlert size={13} className="mt-0.5 shrink-0" />
                      <span className="min-w-0 break-words">
                        {inspectionError}
                      </span>
                    </div>
                  ) : inspection ? (
                    <div>
                      <span className="flex items-center gap-1.5 text-[12px] font-semibold text-secondary">
                        <BadgeCheck size={13} />
                        安装清单已校验
                      </span>
                      <div className="mt-2 grid grid-cols-2 gap-2">
                        <div className="rounded-[var(--radius-small)] bg-sunken px-2.5 py-2">
                          <span className="meta block">Minecraft</span>
                          <strong className="mt-0.5 block font-code text-[12px] font-semibold text-primary">
                            {inspection.minecraftVersion}
                          </strong>
                        </div>
                        <div className="rounded-[var(--radius-small)] bg-sunken px-2.5 py-2">
                          <span className="meta block">加载器</span>
                          <strong
                            className={`mt-0.5 block text-[12px] font-semibold ${
                              inspectionSupported
                                ? "text-primary"
                                : "text-warning"
                            }`}
                          >
                            {formatLoaderVersion(
                              inspection.loader,
                              inspection.loaderVersion,
                            )}
                          </strong>
                        </div>
                        <div className="rounded-[var(--radius-small)] bg-sunken px-2.5 py-2">
                          <span className="meta block">文件与大小</span>
                          <strong className="mt-0.5 block text-[12px] font-semibold text-primary">
                            {inspection.files} 个 ·{" "}
                            {formatBytes(inspection.totalBytes)}
                          </strong>
                        </div>
                        <div className="rounded-[var(--radius-small)] bg-sunken px-2.5 py-2">
                          <span className="meta block">覆盖文件</span>
                          <strong className="mt-0.5 block text-[12px] font-semibold text-primary">
                            {inspection.overrides} 项
                          </strong>
                        </div>
                      </div>
                      {!inspectionSupported && (
                        <div
                          role="alert"
                          className="mt-2.5 flex items-start gap-2 rounded-[var(--radius-small)] border border-warning bg-surface px-3 py-2.5 text-[12px] leading-5 text-warning"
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
                        <div className="mt-2.5 rounded-[var(--radius-small)] border border-warning bg-surface px-3 py-2.5">
                          <span className="flex items-center gap-1.5 text-[12px] font-semibold text-warning">
                            <Info size={13} />
                            {inspection.warnings.length} 条安装提示
                          </span>
                          <ul className="mt-1.5 space-y-1 text-[12px] leading-5 text-secondary">
                            {inspection.warnings.slice(0, 4).map((warning) => (
                              <li key={warning}>· {warning}</li>
                            ))}
                          </ul>
                        </div>
                      )}
                    </div>
                  ) : !selectedSupported && versions.length > 0 ? (
                    <p className="meta rounded-[var(--radius-small)] border border-border px-3 py-3">
                      请选择一个兼容 Vanilla、Fabric、Quilt 或 Forge
                      的版本以检查安装清单。
                    </p>
                  ) : null}
                </div>

                <label className="mt-3 block">
                  <span className="field-label flex items-center justify-between gap-2">
                    <span>实例名称</span>
                    <span className="meta font-normal">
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
                    className="input"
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
                    className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3 py-2.5 text-[12px] leading-5 text-danger"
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
                  className="button button-primary button-large mt-4 w-full"
                >
                  {installBusy ? (
                    <LoaderCircle size={15} className="animate-spin" />
                  ) : (
                    <PackageOpen size={15} />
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
                <p className="meta mt-2 text-center">
                  安装前会校验 .mrpack 清单、文件大小与哈希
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
  const [cancelling, setCancelling] = useCancellingWhileBusy(busy);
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
    setCancelling(false);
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
      className="modal-backdrop launch-overlay"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-import-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭导入整合包窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !busy && onClose()}
      />
      <div
        className="modal-panel launch-dialog-enter flex flex-col"
        style={{ width: "min(100%, 620px)" }}
      >
        <div className="modal-header shrink-0 items-start">
          <div className="flex min-w-0 flex-1 items-center gap-4">
            <span className="empty-state-icon shrink-0">
              <FileArchive size={22} strokeWidth={1.7} />
            </span>
            <div className="min-w-0">
              <h2
                id="modpack-import-title"
                className="truncate text-[23px] leading-tight font-semibold text-primary"
              >
                导入本地整合包
              </h2>
              <p
                className="meta mt-1 truncate font-code"
                title={path}
              >
                {inspection.fileName}
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label="关闭导入整合包窗口"
            disabled={busy}
            onClick={onClose}
            className="icon-button shrink-0"
          >
            <X size={16} strokeWidth={1.7} />
          </button>
        </div>

        <form
          onSubmit={(event) => void handleImport(event)}
          className="flex min-h-0 flex-1 flex-col"
        >
          <div className="modal-body page-scroll min-h-0 flex-1">
            <section className="rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
              <h3 className="section-title">整合包信息</h3>
              <div className="mt-3 grid grid-cols-2 gap-2.5">
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">整合包</span>
                <strong className="mt-1 block truncate text-[13px] font-semibold text-primary">
                  {inspection.packName}
                </strong>
              </div>
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">版本</span>
                <strong className="mt-1 block truncate text-[13px] font-semibold text-primary">
                  {inspection.versionNumber}
                </strong>
              </div>
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">Minecraft</span>
                <strong className="mt-1 block font-code text-[13px] font-semibold text-primary">
                  {inspection.minecraftVersion}
                </strong>
              </div>
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">加载器</span>
                <strong
                  className={`mt-1 block truncate text-[13px] font-semibold ${
                    supported ? "text-primary" : "text-warning"
                  }`}
                >
                  {formatLoaderVersion(
                    inspection.loader,
                    inspection.loaderVersion,
                  )}
                </strong>
              </div>
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">文件与大小</span>
                <strong className="mt-1 flex items-center gap-1.5 text-[13px] font-semibold text-primary">
                  <HardDrive size={13} className="text-secondary" />
                  {inspection.files} 个 · {formatBytes(inspection.totalBytes)}
                </strong>
              </div>
              <div className="rounded-[var(--radius-small)] bg-surface px-3 py-2.5">
                <span className="meta block">覆盖文件</span>
                <strong className="mt-1 flex items-center gap-1.5 text-[13px] font-semibold text-primary">
                  <Layers3 size={13} className="text-secondary" />
                  {inspection.overrides} 项
                </strong>
              </div>
              </div>

              {!supported && (
                <div
                  role="alert"
                  className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-warning bg-surface px-3.5 py-3 text-[12px] leading-5 text-warning"
                >
                  <ShieldAlert size={14} className="mt-0.5 shrink-0" />
                  <span>
                    当前暂不支持{" "}
                    {formatLoaderVersion(
                      inspection.loader,
                      inspection.loaderVersion,
                    )}{" "}
                    整合包，已阻止导入（NeoForge 暂未支持）。
                  </span>
                </div>
              )}

              {inspection.warnings.length > 0 && (
                <div className="mt-3 rounded-[var(--radius-small)] border border-warning bg-surface px-3.5 py-3">
                  <span className="flex items-center gap-1.5 text-[12px] font-semibold text-warning">
                    <Info size={13} />
                    检查提示 · {inspection.warnings.length} 条
                  </span>
                  <ul className="mt-1.5 space-y-1 text-[12px] leading-5 text-secondary">
                    {inspection.warnings.slice(0, 5).map((warning) => (
                      <li key={warning}>· {warning}</li>
                    ))}
                  </ul>
                </div>
              )}
            </section>

            <label className="mt-4 block">
              <span className="field-label flex items-center justify-between gap-2">
                <span>实例名称</span>
                <span className="meta font-normal">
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
                className="input"
              />
            </label>

            <div className="mt-3 flex items-start gap-2.5 rounded-[var(--radius-medium)] border border-border bg-sunken px-3.5 py-3 text-[13px] leading-5 text-secondary">
              <ShieldCheck size={15} className="mt-0.5 shrink-0" />
              <span>
                导入会在独立实例目录中解压清单、Mod 与 overrides，并校验文件哈希，不会覆盖已有存档或其他实例。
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
                className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3.5 py-2.5 text-[12px] leading-5 text-danger"
              >
                <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                <span className="min-w-0 break-words">{error}</span>
              </div>
            )}
          </div>

          <div className="modal-footer shrink-0">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="button button-large"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={busy || !supported || !instanceName.trim()}
              className="button button-primary button-large min-w-[132px]"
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
  const [cancelling, setCancelling] = useCancellingWhileBusy(busy);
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
    setCancelling(false);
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
      className="modal-backdrop launch-overlay"
      role="dialog"
      aria-modal="true"
      aria-labelledby="modpack-update-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭更新整合包窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !busy && onClose()}
      />
      <div
        className="modal-panel launch-dialog-enter flex flex-col"
        style={{ width: "min(100%, 620px)" }}
      >
        <div className="modal-header shrink-0 items-start">
          <div className="flex min-w-0 flex-1 items-center gap-4">
            <ModpackIcon
              source={pack.iconUrl}
              alt={pack.title}
              className="size-16 rounded-[var(--radius-medium)] border border-border"
            />
            <div className="min-w-0">
              <h2
                id="modpack-update-title"
                className="truncate text-[23px] leading-tight font-semibold text-primary"
              >
                更新「{pack.title}」
              </h2>
              <p className="meta mt-1 truncate">
                实例「{pack.instanceName}」 ·{" "}
                {formatLoaderVersion(pack.loader, pack.loaderVersion)}
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label="关闭更新整合包窗口"
            disabled={busy}
            onClick={onClose}
            className="icon-button shrink-0"
          >
            <X size={16} strokeWidth={1.7} />
          </button>
        </div>

        <div className="modal-body page-scroll min-h-0 flex-1">
          <div className="flex items-center gap-3 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
            <div className="min-w-0 flex-1 rounded-[var(--radius-small)] bg-surface px-3.5 py-3">
              <span className="meta block">当前版本</span>
              <strong className="mt-1 block truncate font-code text-[14px] font-semibold text-primary">
                {info.currentVersionNumber ?? pack.versionNumber}
              </strong>
              <span className="meta mt-1 block">
                Minecraft {pack.minecraftVersion}
              </span>
            </div>
            <span className="grid size-9 shrink-0 place-items-center rounded-[var(--radius-small)] border border-border bg-surface text-secondary">
              <ArrowRight size={16} />
            </span>
            <div className="min-w-0 flex-1 rounded-[var(--radius-small)] border border-border bg-surface px-3.5 py-3">
              <span className="meta block">目标版本</span>
              <strong className="mt-1 block truncate font-code text-[14px] font-semibold text-primary">
                {info.latestVersionNumber ?? "未知版本"}
              </strong>
              <span className="meta mt-1 block">
                {info.gameVersions.length > 0
                  ? `Minecraft ${info.gameVersions.slice(0, 3).join(" / ")}`
                  : "以目标版本清单为准"}
              </span>
            </div>
          </div>

          <div className="meta mt-3 flex flex-wrap items-center gap-2">
            {info.latestVersionType && (
              <span className="badge">
                {modpackVersionTypeLabels[info.latestVersionType] ??
                  info.latestVersionType}
              </span>
            )}
            <span>发布于 {formatDate(info.datePublished)}</span>
            <span>·</span>
            <span>目标加载器</span>
            <LoaderBadges
              loaders={
                info.loaders.length > 0 ? info.loaders : [pack.loader]
              }
            />
          </div>

          <div className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
            <div className="flex items-start gap-3">
              <span className="grid size-10 shrink-0 place-items-center rounded-[var(--radius-medium)] border border-border bg-surface text-secondary">
                <ShieldCheck size={18} />
              </span>
              <div className="min-w-0">
                <h3 className="section-title">
                  存档与自定义文件保护
                </h3>
                <ul className="mt-2 space-y-1.5 text-[13px] leading-5 text-secondary">
                  <li className="flex items-start gap-2">
                    <Check
                      size={13}
                      className="mt-1 shrink-0 text-success"
                    />
                    <span>
                      只替换整合包清单中的受管文件；
                      <strong className="font-semibold text-primary">
                        saves、截图与个人文件会保留
                      </strong>。
                    </span>
                  </li>
                  <li className="flex items-start gap-2">
                    <Check
                      size={13}
                      className="mt-1 shrink-0 text-success"
                    />
                    <span>
                      与目标更新冲突的自定义文件不会静默覆盖，更新前会先写入独立备份目录。
                    </span>
                  </li>
                  <li className="flex items-start gap-2">
                    <Check
                      size={13}
                      className="mt-1 shrink-0 text-success"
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
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-warning bg-surface px-3.5 py-3 text-[13px] leading-5 text-warning"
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
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-medium)] border border-danger bg-surface px-3.5 py-2.5 text-[13px] leading-5 text-danger"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          )}
        </div>

        <div className="modal-footer shrink-0">
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="button button-large"
          >
            取消
          </button>
          <button
            type="button"
            onClick={() => void handleUpdate()}
            disabled={busy || isRunning || !info.latestVersionId}
            className="button button-primary button-large min-w-[138px]"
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
