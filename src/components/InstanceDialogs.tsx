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
import {
  useEffect,
  useState,
  type CSSProperties,
  type FormEvent,
} from "react";
import { formatDateTime, formatMemory } from "../instancePresentation";
import { getErrorMessage } from "../lib/instanceApi";
import {
  listFabricLoaders,
  listForgeLoaders,
  listQuiltLoaders,
} from "../lib/modApi";
import type {
  FabricLoaderSummary,
  Instance,
  InstanceInput,
  ModLoader,
} from "../types";

const fieldClass =
  "h-12 w-full rounded-[15px] border border-white/10 bg-black/24 px-3.5 text-[12px] font-medium text-white outline-none transition placeholder:text-white/24 focus:border-[#b8ff80]/42 focus:bg-black/34";

const versionPresets = ["1.21.4", "1.21.1", "1.20.6", "1.20.4"];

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
    instance?.minecraftVersion ?? "1.21.1",
  );
  const [memoryGb, setMemoryGb] = useState(() =>
    instance ? Math.min(16, Math.max(2, Math.round(instance.memoryMb / 1024))) : 4,
  );
  const [javaPath, setJavaPath] = useState(instance?.javaPath ?? "");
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
        memoryMb: memoryGb * 1024,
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

  const memoryProgress = ((memoryGb - 2) / 14) * 100;
  const bannerArt = instance?.art ?? "/art/twilight-vale.jpg";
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
      className="launch-overlay fixed inset-0 z-[82] grid place-items-center px-5 py-5"
      role="dialog"
      aria-modal="true"
      aria-labelledby="instance-dialog-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭实例配置窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/76 backdrop-blur-[12px]"
        onClick={closeDialog}
      />

      <div className="launch-dialog-enter view-scroll relative max-h-[calc(100vh-36px)] w-full max-w-[640px] overflow-y-auto rounded-[30px] border border-white/13 bg-[#081410]/95 shadow-[0_42px_140px_rgba(0,0,0,.72),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative h-[118px] overflow-hidden">
          <img src={bannerArt} alt="" className="absolute inset-0 size-full object-cover" />
          <div className="absolute inset-0 bg-gradient-to-r from-[#06100d]/94 via-[#06100d]/68 to-[#06100d]/26" />
          <div className="absolute inset-0 bg-gradient-to-t from-[#081410] via-transparent to-black/28" />

          <button
            type="button"
            autoFocus={false}
            aria-label="关闭实例配置窗口"
            onClick={closeDialog}
            className="absolute top-4 right-4 grid size-9 place-items-center rounded-full border border-white/12 bg-black/28 text-white/68 backdrop-blur-xl transition hover:bg-white/12 hover:text-white"
          >
            <X size={16} strokeWidth={1.8} />
          </button>

          <div className="absolute inset-x-0 bottom-0 flex items-end gap-3.5 p-5 pb-4">
            <span className="grid size-11 shrink-0 place-items-center rounded-[15px] border border-[#c7ff91]/18 bg-[#0a1a13]/72 text-[#d1ff9f] shadow-[0_12px_28px_rgba(0,0,0,.3)] backdrop-blur-xl">
              {isEdit ? <MemoryStick size={19} /> : <Plus size={20} />}
            </span>
            <div>
              <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.18em] text-[#c8fb98]/74">
                <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                {isEdit ? "INSTANCE / EDIT CONFIG" : "INSTANCE / CREATE LOCAL"}
              </div>
              <h2
                id="instance-dialog-title"
                className="mt-1.5 text-[23px] leading-tight font-semibold tracking-[-0.03em] text-white"
              >
                {isEdit ? "编辑实例配置" : "创建新的本地实例"}
              </h2>
            </div>
          </div>
        </div>

        <form onSubmit={handleSubmit} className="px-6 pt-4 pb-6">
          <div className="grid grid-cols-[1.08fr_0.92fr] gap-3.5">
            <label className="block">
              <span className="mb-2 block text-[10px] font-semibold tracking-[0.06em] text-white/56">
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
                className={fieldClass}
              />
              <span className="mt-1.5 block text-[9px] text-white/30">
                显示在实例列表、主页与底部启动栏
              </span>
            </label>

            <label className="block">
              <span className="mb-2 block text-[10px] font-semibold tracking-[0.06em] text-white/56">
                Minecraft 版本
              </span>
              <input
                value={minecraftVersion}
                onChange={(event) => updateMinecraftVersion(event.target.value)}
                maxLength={64}
                placeholder="1.21.1"
                list="lumen-minecraft-versions"
                autoComplete="off"
                className={fieldClass}
              />
              <span className="mt-1.5 block text-[9px] text-white/30">
                创建本身不下载文件；安装游戏或加载器时再校验并下载
              </span>
            </label>
          </div>

          <datalist id="lumen-minecraft-versions">
            {versionPresets.map((version) => (
              <option key={version} value={version} />
            ))}
          </datalist>

          <div className="mt-2.5 flex items-center gap-1.5">
            <span className="mr-1 text-[8px] font-bold tracking-[0.12em] text-white/26">
              快速选择
            </span>
            {versionPresets.map((version) => (
              <button
                key={version}
                type="button"
                onClick={() => updateMinecraftVersion(version)}
                className={`rounded-full border px-2.5 py-1 font-display text-[8px] font-bold tracking-[0.04em] transition ${
                  minecraftVersion === version
                    ? "border-[#c5ff91]/24 bg-[#a8f57a]/10 text-[#d2ffa3]"
                    : "border-white/8 bg-white/[0.025] text-white/38 hover:border-white/16 hover:text-white/72"
                }`}
              >
                {version}
              </button>
            ))}
          </div>

          <div className="mt-4 rounded-[19px] border border-white/[0.07] bg-white/[0.028] p-4">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <span className="grid size-9 place-items-center rounded-[13px] bg-[#a8f57a]/8 text-[#c9ff99]">
                  <Puzzle size={16} strokeWidth={1.7} />
                </span>
                <span>
                  <strong className="block text-[11px] font-semibold text-white/88">
                    模组加载器
                  </strong>
                  <span className="mt-0.5 block text-[9px] text-white/34">
                    保留 Vanilla，或为模组生态创建 Fabric / Quilt / Forge 实例
                  </span>
                </span>
              </div>
              <span className="rounded-full border border-white/8 bg-black/18 px-2.5 py-1 text-[8px] font-semibold text-white/42">
                {modLoader === "vanilla"
                  ? "无 Mod 加载"
                  : modLoader === "fabric"
                    ? "Modrinth · Fabric"
                    : modLoader === "quilt"
                      ? "Modrinth · Quilt"
                      : "Modrinth · Forge"}
              </span>
            </div>

            <div className="mt-3 grid grid-cols-4 gap-2">
              {(
                [
                  ["vanilla", "Vanilla", "原版启动"],
                  ["fabric", "Fabric", "Modrinth 生态"],
                  ["quilt", "Quilt", "Fabric 兼容生态"],
                  ["forge", "Forge", "经典 Mod 生态"],
                ] as const
              ).map(([loader, label, detail]) => {
                const active = modLoader === loader;
                return (
                  <button
                    key={loader}
                    type="button"
                    onClick={() => updateModLoader(loader)}
                    className={`rounded-[14px] border px-3 py-2.5 text-left transition ${
                      active
                        ? "border-[#c5ff91]/24 bg-[#a8f57a]/10 text-[#d5ffa8]"
                        : "border-white/8 bg-black/14 text-white/48 hover:border-white/16 hover:bg-white/[0.045] hover:text-white/78"
                    }`}
                  >
                    <strong className="block text-[10px] font-semibold">
                      {label}
                    </strong>
                    <span className="mt-0.5 block text-[8px] opacity-60">
                      {detail}
                    </span>
                  </button>
                );
              })}
            </div>

            {modLoader === "fabric" ||
            modLoader === "quilt" ||
            modLoader === "forge" ? (
              <div className="mt-3 border-t border-white/[0.06] pt-3">
                <label className="block">
                  <span className="mb-2 block text-[9px] font-semibold tracking-[0.05em] text-white/48">
                    {modLoader === "quilt"
                      ? "Quilt"
                      : modLoader === "forge"
                        ? "Forge"
                        : "Fabric"}{" "}
                    Loader 版本
                  </span>
                  <select
                    value={modLoaderVersion}
                    onChange={(event) => setModLoaderVersion(event.target.value)}
                    disabled={loaderCatalogLoading}
                    className={`${fieldClass} appearance-none`}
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
                          ? " · Stable"
                          : loader.version === modLoaderVersion
                            ? " · 当前配置"
                            : modLoader === "quilt"
                              ? " · Beta / Preview"
                              : modLoader === "forge"
                                ? " · Legacy / Beta"
                                : " · Preview"}
                      </option>
                    ))}
                  </select>
                </label>
                <span className="mt-2 block text-[9px] leading-4 text-white/30">
                  {loaderCatalogLoading
                    ? `正在读取 ${modLoader === "quilt" ? "Quilt" : modLoader === "forge" ? "Forge Maven" : "Fabric Meta"} 的兼容 Loader 列表…`
                    : loaderCatalogError
                      ? `加载器列表暂不可用，仍可自动选择：${loaderCatalogError}`
                      : "创建后前往“模组”页安装 Loader；缺少的 Vanilla 基础版本会自动下载。"}
                </span>
              </div>
            ) : (
              <p className="mt-2.5 text-[9px] leading-4 text-white/30">
                Vanilla 实例不会加载 Mod；Fabric、Quilt 或 Forge
                实例需要先安装对应 Loader，才能在“模组”页搜索和安装 Mod。
              </p>
            )}
          </div>

          <div className="mt-4 rounded-[19px] border border-white/[0.07] bg-white/[0.028] p-4">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <span className="grid size-9 place-items-center rounded-[13px] bg-[#a8f57a]/8 text-[#c9ff99]">
                  <MemoryStick size={16} strokeWidth={1.7} />
                </span>
                <span>
                  <strong className="block text-[11px] font-semibold text-white/88">
                    内存分配
                  </strong>
                  <span className="mt-0.5 block text-[9px] text-white/34">
                    每个实例独立保存 · {formatMemory(memoryGb * 1024)}
                  </span>
                </span>
              </div>
              <span className="font-display text-[22px] leading-none font-semibold tracking-[-0.04em] text-white">
                {memoryGb}
                <small className="ml-1 text-[10px] font-semibold text-white/38">GB</small>
              </span>
            </div>
            <div className="mt-4 px-0.5">
              <input
                type="range"
                min={2}
                max={16}
                step={1}
                value={memoryGb}
                aria-label="实例内存分配"
                onChange={(event) => setMemoryGb(Number(event.target.value))}
                className="memory-slider w-full cursor-pointer appearance-none bg-transparent"
                style={{ "--range-progress": `${memoryProgress}%` } as CSSProperties}
              />
              <div className="mt-1.5 flex justify-between font-display text-[8px] font-bold tracking-[0.06em] text-white/28">
                <span>2 GB</span>
                <span>推荐 4–8 GB</span>
                <span>16 GB</span>
              </div>
            </div>
          </div>

          <label className="mt-3.5 block">
            <span className="mb-2 flex items-center justify-between gap-3">
              <span className="flex items-center gap-1.5 text-[10px] font-semibold tracking-[0.06em] text-white/56">
                <Coffee size={12} className="text-[#c9ff99]" />
                Java 路径
                <span className="font-normal tracking-normal text-white/28">可选</span>
              </span>
              {javaPath && (
                <button
                  type="button"
                  onClick={() => setJavaPath("")}
                  className="text-[9px] font-medium text-[#c8fb98]/70 transition hover:text-[#dfffc1]"
                >
                  清空并自动检测
                </button>
              )}
            </span>
            <input
              value={javaPath}
              onChange={(event) => setJavaPath(event.target.value)}
              maxLength={1024}
              placeholder="留空则自动检测，或填写 java.exe 的完整路径"
              spellCheck={false}
              autoComplete="off"
              className={`${fieldClass} font-mono text-[11px]`}
            />
            <span className="mt-1.5 block text-[9px] leading-4 text-white/30">
              留空时由 LUMEN 自动检测或下载匹配的 Java Runtime
            </span>
          </label>

          <div className="mt-4 rounded-[18px] border border-white/[0.065] bg-black/18 p-3.5">
            <div className="flex items-center gap-2 text-[8px] font-bold tracking-[0.14em] text-[#c8fb98]/62">
              <Database size={12} />
              {isEdit ? "STORAGE / LOCAL FILES" : "STORAGE / WILL BE CREATED"}
            </div>
            {isEdit ? (
              <div className="mt-2.5 grid gap-2">
                <div className="flex items-center gap-2.5">
                  <FolderOpen size={13} className="shrink-0 text-white/34" />
                  <span className="min-w-0 flex-1 truncate text-[9px] text-white/48" title={instance?.gameDirectory}>
                    {instance?.gameDirectory}
                  </span>
                </div>
                <div className="flex items-center gap-2.5">
                  <FileJson size={13} className="shrink-0 text-white/34" />
                  <span className="min-w-0 flex-1 truncate text-[9px] text-white/48" title={instance?.configPath}>
                    {instance?.configPath}
                  </span>
                </div>
                <div className="mt-0.5 flex items-center justify-between border-t border-white/[0.06] pt-2 text-[8px] text-white/28">
                  <span>创建于 {formatDateTime(instance?.createdAt ?? 0)}</span>
                  <span>ID · {instance?.id}</span>
                </div>
              </div>
            ) : (
              <div className="mt-2.5 grid gap-2">
                <div className="flex items-center gap-2.5">
                  <FolderOpen size={13} className="shrink-0 text-white/34" />
                  <span className="text-[9px] text-white/48">
                    instances/&lt;自动生成 ID&gt;/game/
                  </span>
                </div>
                <div className="flex items-center gap-2.5">
                  <FileJson size={13} className="shrink-0 text-white/34" />
                  <span className="text-[9px] text-white/48">
                    独立实例目录与 instance.json 配置文件
                  </span>
                </div>
                <p className="mt-0.5 border-t border-white/[0.06] pt-2 text-[8px] leading-4 text-white/30">
                  将同时准备 saves、mods 与 config 子目录。所有数据保存在本机，重启后自动恢复。
                </p>
              </div>
            )}
          </div>

          {error && (
            <div
              role="alert"
              className="mt-3.5 flex items-center gap-2.5 rounded-[14px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[10px] text-[#ffc0b6]"
            >
              <AlertTriangle size={14} className="shrink-0" />
              {error}
            </div>
          )}

          <div className="sticky bottom-0 z-10 -mx-6 -mb-6 mt-5 flex items-center justify-end gap-2.5 border-t border-white/[0.07] bg-[#081410]/95 px-6 py-4 backdrop-blur-xl">
            <button
              type="button"
              onClick={closeDialog}
              disabled={submitting}
              className="h-11 rounded-[15px] border border-white/10 bg-white/[0.035] px-5 text-[11px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={submitting}
              className="flex h-11 min-w-[136px] items-center justify-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-65"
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
      className="launch-overlay fixed inset-0 z-[84] grid place-items-center px-5"
      role="dialog"
      aria-modal="true"
      aria-labelledby="delete-dialog-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭删除确认窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/78 backdrop-blur-[12px]"
        onClick={() => !submitting && onClose()}
      />

      <div className="launch-dialog-enter relative w-full max-w-[480px] overflow-hidden rounded-[28px] border border-white/12 bg-[#0b1513]/95 shadow-[0_40px_130px_rgba(0,0,0,.72),inset_0_1px_0_rgba(255,255,255,.09)] backdrop-blur-[32px]">
        <div className="relative overflow-hidden px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-20 -right-16 size-56 rounded-full bg-[#ff7868]/10 blur-[70px]" />
          <button
            type="button"
            aria-label="关闭删除确认窗口"
            onClick={() => !submitting && onClose()}
            className="absolute top-4 right-4 grid size-9 place-items-center rounded-full border border-white/10 bg-black/24 text-white/56 transition hover:bg-white/10 hover:text-white"
          >
            <X size={16} strokeWidth={1.8} />
          </button>

          <span className="relative grid size-12 place-items-center rounded-[17px] border border-[#ff9788]/20 bg-[#ff7c6b]/10 text-[#ffb0a4]">
            <AlertTriangle size={21} strokeWidth={1.8} />
          </span>
          <h2
            id="delete-dialog-title"
            className="relative mt-4 text-[23px] leading-tight font-semibold tracking-[-0.03em] text-white"
          >
            删除「{instance.name}」？
          </h2>
          <p className="relative mt-2 text-[11px] leading-5 text-white/48">
            这会同时删除该实例的独立游戏目录、配置文件以及其中的所有内容。
          </p>

          <div className="relative mt-4 rounded-[17px] border border-[#ff9183]/12 bg-[#ff7c6b]/[0.045] p-3.5">
            <span className="flex items-center gap-2 text-[8px] font-bold tracking-[0.13em] text-[#ffb2a7]/68">
              <FolderOpen size={12} />
              将被永久删除
            </span>
            <code
              className="mt-2 block truncate font-mono text-[9px] text-white/54"
              title={instance.instanceDirectory}
            >
              {instance.instanceDirectory}
            </code>
            <p className="mt-2 text-[9px] leading-4 text-[#ffb2a7]/58">
              此操作无法撤销，也不会移入回收站。
            </p>
          </div>

          {error && (
            <div
              role="alert"
              className="relative mt-3 flex items-center gap-2 rounded-[13px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[10px] text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="shrink-0" />
              {error}
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2.5 border-t border-white/[0.07] bg-black/15 px-6 py-4">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={submitting}
            className="h-11 rounded-[15px] border border-white/10 bg-white/[0.035] px-5 text-[11px] font-semibold text-white/66 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
          >
            取消
          </button>
          <button
            type="button"
            onClick={() => void confirmDelete()}
            disabled={submitting}
            className="flex h-11 min-w-[108px] items-center justify-center gap-2 rounded-[15px] bg-[#f08375] px-4 text-[11px] font-bold text-[#230d0a] shadow-[0_12px_28px_rgba(240,131,117,.16)] transition hover:-translate-y-0.5 hover:bg-[#ff9b8e] disabled:cursor-wait disabled:opacity-65"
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
