import type { Instance, ManagedInstance } from "./types";
import type { ModLoader } from "./types";

export const AUTOMATIC_MEMORY_MB = 0;

export function formatMemory(memoryMb: number) {
  if (memoryMb === AUTOMATIC_MEMORY_MB) return "自动";
  if (memoryMb >= 1024) {
    const gigabytes = memoryMb / 1024;
    const value = Number.isInteger(gigabytes)
      ? String(gigabytes)
      : gigabytes.toFixed(1);
    return `${value} GB`;
  }
  return `${memoryMb} MB`;
}

export function formatJava(javaPath: string) {
  const normalized = javaPath.trim().replace(/^"|"$/g, "");
  if (!normalized) return "自动检测";
  const parts = normalized.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] || normalized;
}

export function formatModLoader(loader: ModLoader | string | null | undefined) {
  if (loader === "fabric") return "Fabric";
  if (loader === "quilt") return "Quilt";
  if (loader === "forge") return "Forge";
  return "Vanilla";
}

export function formatModLoaderVersion(
  loader: ModLoader | string | null | undefined,
  version: string | null | undefined,
) {
  const label = formatModLoader(loader);
  const normalized = version?.trim();
  if (label === "Vanilla") return "Vanilla";
  return normalized ? `${label} ${normalized}` : `${label} · 待安装`;
}

export function formatUpdatedAt(timestamp: number, now = Date.now()) {
  const date = new Date(timestamp);
  const difference = Math.max(0, now - timestamp);
  if (difference < 60_000) return "刚刚更新";
  if (difference < 3_600_000) return `${Math.floor(difference / 60_000)} 分钟前`;

  const today = new Date(now);
  const time = date.toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
  if (date.toDateString() === today.toDateString()) return `今天 ${time}`;

  const yesterday = new Date(now);
  yesterday.setDate(today.getDate() - 1);
  if (date.toDateString() === yesterday.toDateString()) return `昨天 ${time}`;
  return `${date.getMonth() + 1} 月 ${date.getDate()} 日`;
}

export function formatDateTime(timestamp: number) {
  return new Date(timestamp).toLocaleString("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function toInstanceView(managed: ManagedInstance): Instance {
  return { ...managed };
}
