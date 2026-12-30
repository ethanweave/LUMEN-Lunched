import {
  AlertTriangle,
  Check,
  Coffee,
  Database,
  FileJson,
  FolderOpen,
  LoaderCircle,
  MemoryStick,
  Plus,
  Puzzle,
  Trash2,
  X,
} from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import {
  AUTOMATIC_MEMORY_MB,
  formatDateTime,
  formatJava,
  formatMemory,
} from "../instancePresentation";
import {
  getErrorMessage,
  previewInstanceMemory,
} from "../lib/instanceApi";
import {
  addLocalJavaRuntime,
  getJavaRuntimes,
} from "../lib/javaApi";
import {
  listFabricLoaders,
  listForgeLoaders,
  listQuiltLoaders,
} from "../lib/modApi";
import { getVanillaManifest } from "../lib/vanillaApi";
import type {
  FabricLoaderSummary,
  Instance,
  InstanceInput,
  ManagedJava,
  MemoryResolution,
  ModLoader,
  VanillaManifest,
} from "../types";

const VERSION_PRESET_LIMIT = 4;

function buildVersionPresets(manifest: VanillaManifest) {
  const releases = manifest.versions
    .filter((version) => version.type === "release")
    .sort((left, right) =>
      right.releaseTime.localeCompare(left.releaseTime),
    );
  const seen = new Set<string>();
  const presets: string[] = [];
  for (const candidate of [
    manifest.latestRelease,
    ...releases.map((version) => version.id),
  ]) {
    const version = candidate.trim();
    if (!version || seen.has(version)) continue;
    seen.add(version);
    presets.push(version);
    if (presets.length === VERSION_PRESET_LIMIT) break;
  }
  return presets;
}

interface InstanceFormDialogProps {
  mode: "create" | "edit";
  instance?: Instance;
  onClose: () => void;
  onSubmit: (input: InstanceInput) => Promise<void>;
}

export function InstanceFormDialog({
  mode,
  instance,
  onClose,
  onSubmit,
}: InstanceFormDialogProps) {
  const isEdit = mode === "edit" && instance;
  const [name, setName] = useState(instance?.name ?? "");
  const [minecraftVersion, setMinecraftVersion] = useState(
    instance?.minecraftVersion ?? "",
  );
  const versionTouchedRef = useRef(Boolean(instance));
  const [versionPresets, setVersionPresets] = useState<string[]>([]);
  const [versionsLoading, setVersionsLoading] = useState(false);
  const [versionsError, setVersionsError] = useState<string | null>(null);
  const memoryMb = instance?.memoryMb ?? AUTOMATIC_MEMORY_MB;
  const [memoryPreview, setMemoryPreview] =
    useState<MemoryResolution | null>(null);
  const [memoryPreviewLoading, setMemoryPreviewLoading] = useState(false);
  const [memoryPreviewError, setMemoryPreviewError] =
    useState<string | null>(null);
  const [javaPath, setJavaPath] = useState(instance?.javaPath ?? "");
  const [javaRuntimes, setJavaRuntimes] = useState<ManagedJava[]>([]);
  const [javaLoading, setJavaLoading] = useState(false);
  const [javaError, setJavaError] = useState<string | null>(null);
  const [javaNotice, setJavaNotice] = useState<string | null>(null);
  const [modLoader, setModLoader] = useState<ModLoader>(
    instance?.modLoader ?? "vanilla",
  );
  const [modLoaderVersion, setModLoaderVersion] = useState(
    instance?.modLoaderVersion ?? "",
  );
  const [loaderCatalog, setLoaderCatalog] = useState<FabricLoaderSummary[]>([]);
  const [loaderCatalogLoading, setLoaderCatalogLoading] = useState(false);
  const [loaderCatalogError, setLoaderCatalogError] = useState<string | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    setVersionsLoading(true);
    setVersionsError(null);
    void getVanillaManifest(false)
      .then((manifest) => {
        if (!active) return;
        const presets = buildVersionPresets(manifest);
        setVersionPresets(presets);
        if (mode === "create" && !versionTouchedRef.current && presets[0]) {
          setMinecraftVersion(presets[0]);
        }
      })
      .catch((loadError) => {
        if (active) setVersionsError(getErrorMessage(loadError));
      })
      .finally(() => {
        if (active) setVersionsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [mode]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    setJavaLoading(true);
    void getJavaRuntimes()
      .then((runtimes) => {
        if (active) setJavaRuntimes(runtimes.filter((runtime) => runtime.available));
      })
      .catch((loadError) => {
        if (active) setJavaError(getErrorMessage(loadError));
      })
      .finally(() => {
        if (active) setJavaLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  async function browseForJava() {
    if (!("__TAURI_INTERNALS__" in window)) return;
    setJavaError(null);
    setJavaNotice(null);
    try {
      const selected = await openDialog({
        title: "选择 Java 可执行文件",
        multiple: false,
        directory: false,
        filters: [{ name: "Java Runtime", extensions: ["exe"] }],
      });
      if (typeof selected !== "string") return;
      setJavaLoading(true);
      const runtime = await addLocalJavaRuntime(selected);
      setJavaRuntimes((current) => {
        const next = current.filter(
          (candidate) => candidate.executable !== runtime.executable,
        );
        return [...next, runtime].sort(
          (left, right) => right.majorVersion - left.majorVersion,
        );
      });
      setJavaPath(runtime.executable);
      setJavaNotice(
        `已验证 Java ${runtime.majorVersion} · ${runtime.version} · ${runtime.architecture}`,
      );
    } catch (browseError) {
      setJavaError(getErrorMessage(browseError));
    } finally {
      setJavaLoading(false);
    }
  }

  function runtimeLabel(runtime: ManagedJava) {
    const origin =
      runtime.source === "system"
        ? "系统"
        : runtime.source === "local"
          ? "本地"
          : runtime.provider === "mojang"
            ? "LUMEN · Mojang"
            : runtime.provider === "adoptium"
              ? "LUMEN · Temurin"
              : "LUMEN";
    return `Java ${runtime.majorVersion} · ${runtime.version} · ${origin}`;
  }

  useEffect(() => {
    if (
      modLoader !== "fabric" &&
      modLoader !== "quilt" &&
      modLoader !== "forge"
    ) {
      setLoaderCatalog([]);
      setLoaderCatalogError(null);
      setLoaderCatalogLoading(false);
      return;
    }
    const version = minecraftVersion.trim();
    if (!version) {
      setLoaderCatalog([]);
      return;
    }
    let cancelled = false;
    setLoaderCatalogLoading(true);
    setLoaderCatalogError(null);
    const timer = window.setTimeout(() => {
      const request =
        modLoader === "quilt"
          ? listQuiltLoaders(version)
          : modLoader === "forge"
            ? listForgeLoaders(version)
            : listFabricLoaders(version);
      void request
        .then((loaders) => {
          if (cancelled) return;
          setLoaderCatalog(loaders);
        })
        .catch((loadError) => {
          if (cancelled) return;
          setLoaderCatalog([]);
          setLoaderCatalogError(getErrorMessage(loadError));
        })
        .finally(() => {
          if (!cancelled) setLoaderCatalogLoading(false);
        });
    }, 260);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [minecraftVersion, modLoader]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const version = minecraftVersion.trim();
    setMemoryPreview(null);
    setMemoryPreviewError(null);
    if (!version) {
      setMemoryPreviewLoading(false);
      return;
    }
    let active = true;
    setMemoryPreviewLoading(true);
    const timer = window.setTimeout(() => {
      void previewInstanceMemory(mode === "edit" && instance ? instance.id : null, {
        memoryMb,
        minecraftVersion: version,
        modLoader,
        modLoaderVersion: modLoaderVersion.trim(),
        javaPath: javaPath.trim(),
      })
        .then((resolution) => {
          if (active) setMemoryPreview(resolution);
        })
        .catch((previewError) => {
          if (active) setMemoryPreviewError(getErrorMessage(previewError));
        })
        .finally(() => {
          if (active) setMemoryPreviewLoading(false);
        });
    }, 240);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [
    instance?.id,
    javaPath,
    memoryMb,
    minecraftVersion,
    mode,
    modLoader,
    modLoaderVersion,
  ]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !submitting) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [onClose, submitting]);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmedName = name.trim();
    const trimmedVersion = minecraftVersion.trim();
    const trimmedJava = javaPath.trim();

    if (!trimmedName) {
      setError("请输入实例名称");
      return;
    }
    if (Array.from(trimmedName).length > 48) {
      setError("实例名称不能超过 48 个字符");
      return;
    }
    if (!trimmedVersion) {
      setError("请输入 Minecraft 版本");
      return;
    }
    if (trimmedVersion.length > 64) {
      setError("Minecraft 版本不能超过 64 个字符");
      return;
    }
    if (trimmedJava.length > 1024) {
      setError("Java 路径不能超过 1024 个字符");
      return;
    }
    const trimmedLoaderVersion =
      modLoader === "vanilla" ? "" : modLoaderVersion.trim();
    if (trimmedLoaderVersion.length > 64) {
      setError("加载器版本不能超过 64 个字符");
      return;
    }
    if (
      trimmedLoaderVersion &&
      !/^[A-Za-z0-9._+-]+$/.test(trimmedLoaderVersion)
    ) {
      setError("加载器版本包含不支持的字符");
      return;
    }

    setError(null);
    setSubmitting(true);
    try {
      await onSubmit({
        name: trimmedName,
        minecraftVersion: trimmedVersion,
        memoryMb,
        javaPath: trimmedJava,
        modLoader,
        modLoaderVersion: trimmedLoaderVersion,
      });
    } catch (submitError) {
      setError(getErrorMessage(submitError));
    } finally {
      setSubmitting(false);
    }
  }

  function closeDialog() {
    if (!submitting) onClose();
  }

  const preferredLoaders =
    modLoader === "quilt"
      ? loaderCatalog.slice(0, 40)
      : modLoader === "forge"
        ? loaderCatalog.slice(0, 40)
        : loaderCatalog.filter((loader) => loader.stable);
  const selectableLoaderVersions = preferredLoaders.some(
    (loader) => loader.version === modLoaderVersion,
  )
    ? preferredLoaders
    : modLoaderVersion
      ? [
          {
            version: modLoaderVersion,
            stable: false,
            minecraftVersion,
          },
          ...preferredLoaders,
        ]
      : preferredLoaders;

  function updateMinecraftVersion(nextVersion: string) {
    versionTouchedRef.current = true;
    if (nextVersion !== minecraftVersion && modLoader !== "vanilla") {
      setModLoaderVersion("");
    }
    setMinecraftVersion(nextVersion);
  }

  function updateModLoader(nextLoader: ModLoader) {
    if (nextLoader !== modLoader && nextLoader !== "vanilla") {
      setModLoaderVersion("");
    }
    setModLoader(nextLoader);
    if (nextLoader === "vanilla") {
      setModLoaderVersion("");
    }
  }

  return (
    <div
      className="modal-backdrop launch-overlay"
      style={{ zIndex: 82 }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="instance-dialog-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭实例配置窗口"
        className="absolute inset-0 cursor-default"
        onClick={closeDialog}
      />

      <div
        className="modal-panel launch-dialog-enter flex flex-col"
        style={{ width: "min(100%, 640px)" }}
      >
        <div className="modal-header shrink-0 items-start">
          <div>
            <h2
              id="instance-dialog-title"
              className="text-[23px] leading-tight font-semibold text-primary"
            >
              {isEdit ? "编辑实例" : "新建实例"}
            </h2>
          </div>
          <button
            type="button"
            autoFocus={false}
            aria-label="关闭实例配置窗口"
            onClick={closeDialog}
            className="icon-button"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="flex min-h-0 flex-1 flex-col">
          <div className="modal-body page-scroll min-h-0 flex-1">
          <div className="grid grid-cols-[minmax(0,1.08fr)_minmax(0,0.92fr)] gap-3.5">
            <label className="block">
              <span className="field-label">
                实例名称
              </span>
              <input
                id="instance-name-input"
                autoFocus
                value={name}
                onChange={(event) => setName(event.target.value)}
                maxLength={64}
                placeholder="例如：新的生存世界"
                autoComplete="off"
                className="input"
              />
              <span className="field-help">
                最多 48 个字符，显示在实例列表中。
              </span>
            </label>

            <label className="block">
              <span className="field-label">
                Minecraft 版本
              </span>
              <input
                value={minecraftVersion}
                onChange={(event) => updateMinecraftVersion(event.target.value)}
                maxLength={64}
                placeholder={
                  versionsLoading
                    ? "正在获取最新正式版…"
                    : (versionPresets[0] ?? "输入版本号")
                }
                list="lumen-minecraft-versions"
                autoComplete="off"
                className="input"
              />
              <span className="field-help">
                启动和安装时会按 Mojang 官方清单验证版本并下载所需文件。
              </span>
            </label>
          </div>

          <datalist id="lumen-minecraft-versions">
            {versionPresets.map((version) => (
              <option key={version} value={version} />
            ))}
          </datalist>

          {versionPresets.length > 0 && (
            <div
              className="segmented mt-3 flex-wrap"
              role="group"
              aria-label="常用版本"
            >
              {versionPresets.map((version) => (
                <button
                  key={version}
                  type="button"
                  onClick={() => updateMinecraftVersion(version)}
                  aria-pressed={minecraftVersion === version}
                  className="segmented-item font-code"
                >
                  {version}
                </button>
              ))}
            </div>
          )}
          {versionsLoading && versionPresets.length === 0 && (
            <p className="field-help mt-2 flex items-center gap-2">
              <LoaderCircle size={13} className="animate-spin" />
              正在同步 Mojang 正式版本清单…
            </p>
          )}
          {versionsError && (
            <p className="field-error mt-2 flex items-start gap-2">
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span>
                版本清单同步失败，仍可手动输入版本号：{versionsError}
              </span>
            </p>
          )}

          <div className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
            <div className="flex items-center gap-2">
              <Puzzle size={16} className="text-secondary" strokeWidth={1.7} />
              <h3 className="text-[14px] font-semibold text-primary">Mod 加载器</h3>
            </div>

            <div
              className="segmented mt-3 w-full"
              role="group"
              aria-label="Mod 加载器"
            >
              {(
                [
                  ["vanilla", "Vanilla"],
                  ["fabric", "Fabric"],
                  ["quilt", "Quilt"],
                  ["forge", "Forge"],
                ] as const
              ).map(([loader, label]) => (
                <button
                  key={loader}
                  type="button"
                  aria-pressed={modLoader === loader}
                  onClick={() => updateModLoader(loader)}
                  className="segmented-item min-w-0 flex-1"
                >
                  {label}
                </button>
              ))}
            </div>

            {modLoader === "fabric" ||
            modLoader === "quilt" ||
            modLoader === "forge" ? (
              <div className="mt-4">
                <label className="block">
                  <span className="field-label">
                    {modLoader === "quilt"
                      ? "Quilt"
                      : modLoader === "forge"
                        ? "Forge"
                        : "Fabric"}{" "}
                    版本
                  </span>
                  <select
                    value={modLoaderVersion}
                    onChange={(event) => setModLoaderVersion(event.target.value)}
                    disabled={loaderCatalogLoading}
                    className="select"
                  >
                    <option value="">
                      {modLoader === "quilt"
                        ? "自动选择最新可用版"
                        : modLoader === "forge"
                          ? "自动选择最新推荐版"
                          : "自动选择最新稳定版"}
                    </option>
                    {selectableLoaderVersions.map((loader) => (
                      <option key={loader.version} value={loader.version}>
                        {loader.version}
                        {loader.stable
                          ? " · 稳定版"
                          : loader.version === modLoaderVersion
                            ? " · 当前配置"
                            : modLoader === "quilt"
                              ? " · 测试版"
                              : modLoader === "forge"
                                ? " · 旧版或测试版"
                                : " · 测试版"}
                      </option>
                    ))}
                  </select>
                </label>
                <p
                  className={
                    loaderCatalogError ? "field-error" : "field-help"
                  }
                >
                  {loaderCatalogLoading
                    ? `正在读取兼容的 ${modLoader === "quilt" ? "Quilt" : modLoader === "forge" ? "Forge" : "Fabric"} 版本…`
                    : loaderCatalogError
                      ? `加载器列表不可用，仍可自动选择：${loaderCatalogError}`
                      : "创建后在 Mods 页面安装对应加载器；缺少的基础版本会自动下载。"}
                </p>
              </div>
            ) : (
              <p className="field-help">
                Vanilla 不加载 Mod。选择 Fabric、Quilt 或 Forge 后可继续创建，并在 Mods 页面安装加载器。
              </p>
            )}
          </div>

          <div className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-center gap-2">
                <MemoryStick size={16} className="text-secondary" strokeWidth={1.7} />
                <span className="field-label" style={{ marginBottom: 0 }}>
                  内存分配
                </span>
              </div>
              <span className="font-code text-[15px] font-semibold text-primary">
                {formatMemory(memoryMb)}
              </span>
            </div>
            <p className="field-help mt-2">
              {memoryMb === AUTOMATIC_MEMORY_MB
                ? "启动前根据当前可用内存自动选择，无需手动调整。"
                : "此实例沿用已保存的手动配置；新建实例默认自动分配。"}
            </p>
            {memoryPreviewLoading && (
              <p className="field-help mt-1">正在按当前系统内存估算 Java 堆上限…</p>
            )}
            {!memoryPreviewLoading && memoryPreview && (
              <>
                <p className="field-help mt-1">
                  预计 Java 堆{" "}
                  <strong className="text-primary">
                    {memoryPreview.heapMib > 0
                      ? formatMemory(memoryPreview.heapMib)
                      : "不可用"}
                  </strong>
                  {" · "}系统已用{" "}
                  {formatMemory(
                    Math.max(
                      0,
                      memoryPreview.snapshot.totalMb -
                        memoryPreview.snapshot.availableMb,
                    ),
                  )}
                  {" / "}总计 {formatMemory(memoryPreview.snapshot.totalMb)}
                  {memoryPreview.source === "nativeJvmArgs"
                    ? " · 已沿用版本原生参数"
                    : memoryPreview.source === "instanceOverride"
                      ? " · 手动值已在当前内存压力下校验"
                      : ""}
                </p>
                {memoryPreview.errors[0] && (
                  <p className="field-error mt-1">
                    {memoryPreview.errors[0]}
                  </p>
                )}
                {!memoryPreview.errors.length &&
                  memoryPreview.warnings[0] && (
                    <p className="field-help mt-1">
                      {memoryPreview.warnings[0]}
                    </p>
                  )}
              </>
            )}
            {!memoryPreviewLoading && memoryPreviewError && (
              <p className="field-help mt-1">
                实时预览暂不可用：{memoryPreviewError}；启动前仍会按最新系统内存重新校验。
              </p>
            )}
          </div>

          <div className="mt-5">
            <div className="mb-2 flex items-center justify-between gap-3">
              <h3 className="flex items-center gap-2 text-[13px] font-semibold text-primary">
                <Coffee size={14} className="text-secondary" />
                Java Runtime
                <span className="text-xs font-normal text-tertiary">可选</span>
              </h3>
              {javaPath && (
                <button
                  type="button"
                  onClick={() => {
                    setJavaPath("");
                    setJavaError(null);
                    setJavaNotice(null);
                  }}
                  className="button button-ghost"
                  style={{ minHeight: 32, padding: "0 8px", fontSize: 12 }}
                >
                  清空并自动检测
                </button>
              )}
            </div>

            {"__TAURI_INTERNALS__" in window && (
              <div className="mb-2">
                <select
                  aria-label="选择已安装的 Java Runtime"
                  value={
                    javaRuntimes.some(
                      (runtime) => runtime.executable === javaPath,
                    )
                      ? javaPath
                      : ""
                  }
                  disabled={javaLoading || submitting}
                  onChange={(event) => {
                    setJavaPath(event.target.value);
                    setJavaError(null);
                    setJavaNotice(null);
                  }}
                  className="select"
                >
                  <option value="">自动检测并选择兼容 Runtime</option>
                  {javaPath.trim() &&
                    !javaRuntimes.some(
                      (runtime) => runtime.executable === javaPath,
                    ) && (
                      <option value={javaPath}>
                        当前指定路径 · {formatJava(javaPath)}
                      </option>
                    )}
                  {javaRuntimes.map((runtime) => (
                    <option key={runtime.executable} value={runtime.executable}>
                      {runtimeLabel(runtime)}
                    </option>
                  ))}
                </select>
              </div>
            )}

            <div className="flex gap-2">
              <input
                value={javaPath}
                onChange={(event) => {
                  setJavaPath(event.target.value);
                  setJavaError(null);
                  setJavaNotice(null);
                }}
                maxLength={1024}
                placeholder="留空自动检测，或填写 java.exe 路径"
                spellCheck={false}
                autoComplete="off"
                className="input font-code min-w-0 flex-1"
              />
              {"__TAURI_INTERNALS__" in window && (
                <button
                  type="button"
                  disabled={javaLoading || submitting}
                  onClick={() => void browseForJava()}
                  className="button shrink-0"
                >
                  {javaLoading ? (
                    <LoaderCircle size={14} className="animate-spin" />
                  ) : (
                    <FolderOpen size={14} />
                  )}
                  浏览
                </button>
              )}
            </div>
            <p className="field-help">
              留空时按 Minecraft 版本自动选择；启动前会实际检测兼容性与可用性。
            </p>
            {javaNotice && (
              <p className="mt-2 flex items-center gap-2 text-xs text-success">
                <Check size={13} />
                {javaNotice}
              </p>
            )}
            {javaError && (
              <p className="field-error flex items-start gap-2">
                <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                {javaError}
              </p>
            )}
          </div>

          <div className="mt-5 border-t border-border pt-4">
            <h3 className="flex items-center gap-2 text-[13px] font-semibold text-primary">
              <Database size={14} className="text-secondary" />
              存储位置
            </h3>
            {isEdit ? (
              <div className="mt-3 grid min-w-0 gap-2.5">
                <div className="flex min-w-0 items-start gap-2.5">
                  <FolderOpen size={14} className="shrink-0 text-tertiary" />
                  <code
                    className="font-code min-w-0 flex-1 break-all text-xs leading-5 text-secondary"
                    title={instance?.gameDirectory}
                  >
                    {instance?.gameDirectory}
                  </code>
                </div>
                <div className="flex min-w-0 items-start gap-2.5">
                  <FileJson size={14} className="shrink-0 text-tertiary" />
                  <code
                    className="font-code min-w-0 flex-1 break-all text-xs leading-5 text-secondary"
                    title={instance?.configPath}
                  >
                    {instance?.configPath}
                  </code>
                </div>
                <div className="meta flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2">
                  <span>创建于 {formatDateTime(instance?.createdAt ?? 0)}</span>
                  <span className="font-code">ID · {instance?.id}</span>
                </div>
              </div>
            ) : (
              <div className="mt-3 grid gap-2.5">
                <div className="flex items-center gap-2.5">
                  <FolderOpen size={14} className="shrink-0 text-tertiary" />
                  <code className="font-code text-xs text-secondary">
                    instances/&lt;自动生成 ID&gt;/game/
                  </code>
                </div>
                <p className="field-help" style={{ marginTop: 0 }}>
                  将创建 instance.json、saves、mods 与 config。
                </p>
              </div>
            )}
          </div>

          {error && (
            <div
              role="alert"
              className="mt-4 flex items-center gap-2 rounded-[var(--radius-medium)] border border-danger bg-surface px-3 py-2.5 text-[13px] text-danger"
            >
              <AlertTriangle size={14} className="shrink-0" />
              {error}
            </div>
          )}
          </div>

          <div className="modal-footer shrink-0">
            <button
              type="button"
              onClick={closeDialog}
              disabled={submitting}
              className="button button-large"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={submitting}
              className="button button-primary button-large min-w-[136px]"
            >
              {submitting ? (
                <LoaderCircle size={15} className="animate-spin" />
              ) : isEdit ? (
                <Check size={15} strokeWidth={2.2} />
              ) : (
                <Plus size={15} strokeWidth={2.2} />
              )}
              {submitting ? "正在保存…" : isEdit ? "保存更改" : "创建实例"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

interface DeleteInstanceDialogProps {
  instance: Instance;
  onClose: () => void;
  onConfirm: () => Promise<void>;
}

export function DeleteInstanceDialog({
  instance,
  onClose,
  onConfirm,
}: DeleteInstanceDialogProps) {
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !submitting) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [onClose, submitting]);

  async function confirmDelete() {
    setError(null);
    setSubmitting(true);
    try {
      await onConfirm();
    } catch (deleteError) {
      setError(getErrorMessage(deleteError));
      setSubmitting(false);
    }
  }

  return (
    <div
      className="modal-backdrop launch-overlay"
      style={{ zIndex: 84 }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="delete-dialog-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭删除确认窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !submitting && onClose()}
      />

      <div
        className="modal-panel launch-dialog-enter"
        style={{ width: "min(100%, 480px)" }}
      >
        <div className="modal-header items-start">
          <div className="flex min-w-0 items-start gap-3">
            <span className="empty-state-icon shrink-0">
              <AlertTriangle size={19} strokeWidth={1.8} />
            </span>
            <div className="min-w-0">
              <h2
                id="delete-dialog-title"
                className="text-[21px] leading-tight font-semibold text-primary"
              >
                删除「{instance.name}」？
              </h2>
              <p className="subtitle" style={{ marginTop: 4 }}>
                将删除该实例的独立游戏目录和全部文件。
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label="关闭删除确认窗口"
            onClick={() => !submitting && onClose()}
            className="icon-button shrink-0"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
        </div>

        <div className="modal-body">
          <div className="rounded-[var(--radius-medium)] border border-danger bg-sunken p-4">
            <span className="flex items-center gap-2 text-[13px] font-semibold text-danger">
              <FolderOpen size={14} />
              删除目录
            </span>
            <code
              className="font-code mt-1.5 block break-all text-xs leading-5 text-secondary"
              title={instance.instanceDirectory}
            >
              {instance.instanceDirectory}
            </code>
            <p className="field-error">
              此操作无法撤销，文件不会移入回收站。
            </p>
          </div>

          {error && (
            <div
              role="alert"
              className="mt-4 flex items-center gap-2 rounded-[var(--radius-medium)] border border-danger bg-surface px-3 py-2.5 text-[13px] text-danger"
            >
              <AlertTriangle size={13} className="shrink-0" />
              {error}
            </div>
          )}
        </div>

        <div className="modal-footer">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={submitting}
            className="button button-large"
          >
            取消
          </button>
          <button
            type="button"
            onClick={() => void confirmDelete()}
            disabled={submitting}
            className="button button-danger button-large min-w-[112px]"
          >
            {submitting ? (
              <LoaderCircle size={15} className="animate-spin" />
            ) : (
              <Trash2 size={14} strokeWidth={2.1} />
            )}
            {submitting ? "正在删除…" : "删除实例"}
          </button>
        </div>
      </div>
    </div>
  );
}
