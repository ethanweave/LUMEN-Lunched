import type { Instance, ManagedInstance } from "./types";
import type { ModLoader } from "./types";

interface VisualTheme {
  art: string;
  accent: string;
}

interface SeedVisual extends VisualTheme {
  englishName: string;
  tagline: string;
  season: string;
}

const visualThemes: VisualTheme[] = [
  { art: "/art/twilight-vale.jpg", accent: "#a8f57a" },
  { art: "/art/frostspine.jpg", accent: "#83e9f4" },
  { art: "/art/emberlands.jpg", accent: "#ffbd75" },
];

const seedVisuals: Record<string, SeedVisual> = {
  "twilight-vale": {
    englishName: "TWILIGHT VALE",
    tagline: "在晨雾散尽之前，去看看瀑布另一端的遗迹。",
    season: "SEASON 02",
    ...visualThemes[0],
  },
  frostspine: {
    englishName: "FROSTSPINE",
    tagline: "极光落下时，雪原深处会亮起古老灯塔。",
    season: "WINTER UPDATE",
    ...visualThemes[1],
  },
  emberlands: {
    englishName: "EMBERLANDS",
    tagline: "沿着风蚀峡谷，寻找落日之前的最后一座营地。",
    season: "BUILD DIARY",
    ...visualThemes[2],
  },
};

function themeForId(id: string) {
  let hash = 0;
  for (const character of id) {
    hash = (hash * 31 + character.charCodeAt(0)) >>> 0;
  }
  return visualThemes[hash % visualThemes.length];
}

export function formatMemory(memoryMb: number) {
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
  const preset = seedVisuals[managed.id];
  const theme = preset ?? themeForId(managed.id);
  return {
    ...managed,
    art: theme.art,
    accent: theme.accent,
    englishName:
      preset?.englishName ?? `MINECRAFT ${managed.minecraftVersion.toUpperCase()}`,
    tagline:
      preset?.tagline ??
      `独立游戏目录 · ${formatMemory(managed.memoryMb)} 内存 · ${
        managed.javaPath.trim() ? `Java · ${formatJava(managed.javaPath)}` : "Java 自动检测"
      }`,
    season: preset?.season ?? "LOCAL INSTANCE",
  };
}
