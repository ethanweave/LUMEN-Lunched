import {
  AlertTriangle,
  Check,
  LoaderCircle,
  PackageOpen,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { ModpackInstallSnapshot } from "../types";

export const modpackVersionTypeLabels: Record<string, string> = {
  release: "Release",
  beta: "Beta",
  alpha: "Alpha",
};

export function formatCount(value: number) {
  return new Intl.NumberFormat("zh-CN", {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(value);
}

export function formatDate(value: string | null | undefined) {
  if (!value) return "时间未知";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return date.toLocaleDateString("zh-CN", {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

export function formatBytes(bytes: number) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)} ${units[unitIndex]}`;
}

export function normalizeLoader(loader: string) {
  return loader.trim().toLowerCase();
}

export function isSupportedLoader(loader: string) {
  const normalized = normalizeLoader(loader);
  return (
    normalized === "fabric" ||
    normalized === "quilt" ||
    normalized === "forge" ||
    normalized === "vanilla" ||
    normalized === "minecraft"
  );
}

export function supportedLoaders(loaders: string[] | null | undefined) {
  const normalized = new Set<string>();
  for (const loader of loaders ?? []) {
    const value = normalizeLoader(loader);
    if (isSupportedLoader(value)) normalized.add(value);
  }
  return [...normalized];
}

export function isLoaderListSupported(loaders: string[] | null | undefined) {
  return supportedLoaders(loaders).length > 0;
}

export function formatLoaderLabel(loader: string) {
  const normalized = normalizeLoader(loader);
  if (normalized === "fabric") return "Fabric";
  if (normalized === "quilt") return "Quilt";
  if (normalized === "forge") return "Forge";
  if (normalized === "neoforge") return "NeoForge";
  if (normalized === "vanilla" || normalized === "minecraft") return "Vanilla";
  return loader.trim() || "未知";
}

export function formatLoaderVersion(loader: string, version: string) {
  const label = formatLoaderLabel(loader);
  const normalizedVersion = version.trim();
  return normalizedVersion ? `${label} ${normalizedVersion}` : label;
}

export function formatPackSource(source: string | null | undefined) {
  const normalized = (source ?? "").trim().toLowerCase();
  if (normalized.includes("modrinth")) return "Modrinth";
  return "本地导入";
}

export function safeFileName(value: string) {
  const sanitized = value
    .trim()
    .replace(/[<>:"/\\|?*]/g, "-")
    .replace(/\s+/g, "-")
    .replace(/-+/g, "-")
    .replace(/^[.-]+|[.-]+$/g, "")
    .slice(0, 80);
  return sanitized || "modpack";
}

export function ModpackIcon({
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
        <PackageOpen size={22} strokeWidth={1.7} />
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

export function LoaderBadges({
  loaders,
}: {
  loaders: string[] | null | undefined;
}) {
  const unique = [
    ...new Set(
      (loaders ?? []).map(normalizeLoader).filter((loader) => Boolean(loader)),
    ),
  ];

  if (unique.length === 0) {
    return (
      <span className="badge">
        加载器未知
      </span>
    );
  }

  return (
    <>
      {unique.map((loader) => {
        const supported = isSupportedLoader(loader);
        return (
          <span
            key={loader}
            className={`badge ${supported ? "" : "badge-warning"}`}
          >
            {formatLoaderLabel(loader)}
            {!supported ? " · 不支持" : ""}
          </span>
        );
      })}
    </>
  );
}

export function OperationProgress({
  progress,
  busy,
  fallbackMessage,
  cancelling = false,
  onCancel,
}: {
  progress: ModpackInstallSnapshot | null;
  busy: boolean;
  fallbackMessage: string;
  cancelling?: boolean;
  onCancel?: () => void;
}) {
  if (!busy && !progress) return null;
  const percent = Math.max(0, Math.min(100, progress?.percent ?? 0));

  return (
    <div
      role="status"
      aria-live="polite"
      className="rounded-[var(--radius-medium)] border border-border bg-sunken p-3.5"
    >
      <div className="flex items-center gap-2.5 text-[13px] text-secondary">
        {progress?.error ? (
          <AlertTriangle size={14} className="shrink-0 text-danger" />
        ) : busy ? (
          <LoaderCircle
            size={14}
            className="shrink-0 animate-spin text-secondary"
          />
        ) : (
          <Check size={14} className="shrink-0 text-success" />
        )}
        <span className="min-w-0 flex-1 truncate">
          {progress?.message ?? fallbackMessage}
        </span>
        {progress && (
          <span className="font-code text-[12px] text-tertiary">
            {Math.round(percent)}%
          </span>
        )}
      </div>
      <div className="progress mt-2.5">
        <div
          className="progress-bar"
          style={{ width: `${percent}%` }}
        />
      </div>
      <div className="mt-2 flex items-center justify-between gap-3">
        <span className="meta min-w-0 truncate">
          {progress?.stage
            ? `阶段 · ${progress.stage}${progress.total > 0 ? ` · ${progress.current}/${progress.total}` : ""}`
            : "文件操作在后台执行"}
        </span>
        {busy && onCancel && (
          <button
            type="button"
            onClick={onCancel}
            disabled={cancelling}
            className="button shrink-0"
          >
            {cancelling ? "正在取消…" : "取消操作"}
          </button>
        )}
      </div>
    </div>
  );
}
