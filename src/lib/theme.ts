export type ThemeMode = "light" | "dark" | "system";
export type ResolvedTheme = "light" | "dark";

export const THEME_STORAGE_KEY = "lumen.theme-mode";
export const MOTION_STORAGE_KEY = "lumen.animations-enabled";

const DARK_QUERY = "(prefers-color-scheme: dark)";

function isThemeMode(value: unknown): value is ThemeMode {
  return value === "light" || value === "dark" || value === "system";
}

export function readThemeMode(): ThemeMode {
  try {
    const stored = window.localStorage.getItem(THEME_STORAGE_KEY);
    return isThemeMode(stored) ? stored : "system";
  } catch {
    return "system";
  }
}

export function resolveThemeMode(
  mode: ThemeMode,
  systemPrefersDark: boolean,
): ResolvedTheme {
  if (mode === "system") return systemPrefersDark ? "dark" : "light";
  return mode;
}

export function applyThemeMode(
  mode: ThemeMode,
  systemPrefersDark = window.matchMedia(DARK_QUERY).matches,
): ResolvedTheme {
  const resolved = resolveThemeMode(mode, systemPrefersDark);
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.dataset.themeMode = mode;

  const themeColor = document.querySelector<HTMLMetaElement>(
    'meta[name="theme-color"]',
  );
  if (themeColor) {
    themeColor.content = resolved === "dark" ? "#1C1C1E" : "#F5F5F7";
  }
  return resolved;
}

export function persistThemeMode(mode: ThemeMode) {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, mode);
  } catch {
    // The selected mode still applies for the current session.
  }
}

export function systemPrefersReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function readAnimationsEnabled(): boolean {
  try {
    const stored = window.localStorage.getItem(MOTION_STORAGE_KEY);
    return stored === null ? true : stored === "true";
  } catch {
    return true;
  }
}

export function persistAnimationsEnabled(enabled: boolean) {
  try {
    window.localStorage.setItem(MOTION_STORAGE_KEY, String(enabled));
  } catch {
    // The preference still applies for the current session.
  }
}
