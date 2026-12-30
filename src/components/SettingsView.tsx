import { useEffect, useState } from "react";
import {
  FolderOpen,
  Info,
  Monitor,
  Moon,
  RotateCcw,
  Sun,
} from "lucide-react";
import type { ThemeMode } from "../lib/theme";
import type { AccountState, ManagedInstance } from "../types";
import type { LauncherUpdateController } from "../lib/useLauncherUpdate";
import { InnerHeader } from "./InnerHeader";
import { JavaRuntimePanel } from "./JavaRuntimePanel";
import { LauncherUpdatePanel } from "./LauncherUpdatePanel";
import { LogoMark } from "./Logo";
import { MicrosoftAccountSection } from "./MicrosoftAccountSection";

interface SettingsViewProps {
  themeMode: ThemeMode;
  onThemeModeChange: (mode: ThemeMode) => void;
  animationsEnabled: boolean;
  onAnimationsChange: (enabled: boolean) => void;
  systemReducedMotion: boolean;
  accountState: AccountState | null;
  accountLoading: boolean;
  instances: ManagedInstance[];
  onAccountStateChange: (state: AccountState) => void;
  onNotify: (message: string, detail?: string) => void;
  launcherUpdate: LauncherUpdateController;
  gameBlockingInstall: boolean;
}

interface SystemInfo {
  appVersion: string;
  os: string;
  arch: string;
  dataDir: string;
}

interface SettingToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
}

function SettingToggle({
  checked,
  onChange,
  label,
  disabled = false,
}: SettingToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className="switch"
    >
      <span className="switch-thumb" />
    </button>
  );
}

export function SettingsView({
  themeMode,
  onThemeModeChange,
  animationsEnabled,
  onAnimationsChange,
  systemReducedMotion,
  accountState,
  accountLoading,
  instances,
  onAccountStateChange,
  onNotify,
  launcherUpdate,
  gameBlockingInstall,
}: SettingsViewProps) {
  const [systemInfo, setSystemInfo] = useState<SystemInfo>({
    appVersion: "",
    os: "",
    arch: "",
    dataDir: "正在读取本地数据目录…",
  });

  useEffect(() => {
    let active = true;

    async function loadSystemInfo() {
      if (!("__TAURI_INTERNALS__" in window)) {
        setSystemInfo((current) => ({
          ...current,
          dataDir: "仅桌面版可用",
        }));
        return;
      }

      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const info = await invoke<SystemInfo>("get_system_info");
        if (active) setSystemInfo(info);
      } catch {
        if (active) {
          setSystemInfo((current) => ({
            ...current,
            dataDir: "本地数据目录不可用",
          }));
        }
      }
    }

    void loadSystemInfo();
    return () => {
      active = false;
    };
  }, []);

  function resetSettings() {
    onThemeModeChange("system");
    onAnimationsChange(true);
    onNotify("已恢复默认设置", "主题已设为跟随系统，界面动效已开启");
  }

  return (
    <section className="page-scroll h-full overflow-y-auto px-7 pt-7 pb-10 xl:px-8 xl:pt-8">
      <div className="mx-auto max-w-[1320px]">
        <InnerHeader
          title="设置"
          description="管理 Microsoft 账号、外观、Java 运行环境与本地数据。"
          action={
            <button
              type="button"
              onClick={resetSettings}
              className="button"
            >
              <RotateCcw size={14} />
              恢复默认
            </button>
          }
        />

        <MicrosoftAccountSection
          accountState={accountState}
          accountLoading={accountLoading}
          onAccountStateChange={onAccountStateChange}
          onNotify={onNotify}
        />

        <JavaRuntimePanel instances={instances} onNotify={onNotify} />

        <div className="view-enter mt-5 grid grid-cols-[minmax(0,1.08fr)_minmax(300px,0.92fr)] gap-5">
          <section
            aria-labelledby="appearance-settings-title"
            className="card p-5"
          >
            <div className="flex items-center gap-3">
              <span className="empty-state-icon size-10">
                <Monitor size={18} strokeWidth={1.8} />
              </span>
              <h2 id="appearance-settings-title" className="section-title">
                外观
              </h2>
            </div>

            <div className="mt-5">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <strong className="block text-[14px] font-semibold text-primary">
                    主题
                  </strong>
                  <span className="meta mt-1 block">
                    跟随系统时，会随 Windows 主题自动切换。
                  </span>
                </div>
                <div
                  className="segmented shrink-0"
                  role="group"
                  aria-label="主题"
                >
                  {(
                    [
                      { value: "light", label: "浅色", icon: Sun },
                      { value: "dark", label: "深色", icon: Moon },
                      { value: "system", label: "跟随系统", icon: Monitor },
                    ] as const
                  ).map(({ value, label, icon: Icon }) => (
                    <button
                      key={value}
                      type="button"
                      aria-pressed={themeMode === value}
                      onClick={() => onThemeModeChange(value)}
                      className="segmented-item flex items-center gap-1.5"
                    >
                      <Icon size={13} />
                      {label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="mt-4 flex items-center justify-between gap-4 border-t border-border pt-4">
                <div>
                  <strong className="block text-[14px] font-semibold text-primary">
                    界面动效
                  </strong>
                  <span className="meta mt-1 block">
                    {systemReducedMotion
                      ? "Windows 已开启减少动态效果，界面过渡已关闭。"
                      : "页面切换与弹窗使用短促过渡。"}
                  </span>
                </div>
                <SettingToggle
                  checked={animationsEnabled && !systemReducedMotion}
                  onChange={onAnimationsChange}
                  label="界面过渡动效"
                  disabled={systemReducedMotion}
                />
              </div>
            </div>
          </section>

          <section aria-labelledby="app-info-title" className="card p-5">
            <div className="flex items-center gap-3">
              <span className="empty-state-icon size-10">
                <Info size={18} strokeWidth={1.8} />
              </span>
              <h2 id="app-info-title" className="section-title">
                应用信息
              </h2>
            </div>

            <div className="mt-5 flex items-center gap-3">
              <span className="grid size-10 shrink-0 place-items-center rounded-[var(--radius-medium)] border border-border bg-sunken">
                <LogoMark className="size-7" />
              </span>
              <div>
                <strong className="block text-[14px] font-semibold text-primary">
                  LUMEN Launcher
                </strong>
                <span className="meta mt-0.5 block">
                  {systemInfo.appVersion
                    ? `版本 ${systemInfo.appVersion}`
                    : "正在读取版本…"}
                </span>
              </div>
            </div>

            <LauncherUpdatePanel
              update={launcherUpdate}
              gameBlockingInstall={gameBlockingInstall}
            />

            <dl className="mt-4 divide-y divide-border border-y border-border">
              <div className="flex items-center justify-between gap-4 py-3">
                <dt className="text-[13px] text-secondary">系统</dt>
                <dd className="text-right text-[13px] font-medium text-primary">
                  {systemInfo.os && systemInfo.arch
                    ? `${systemInfo.os} · ${systemInfo.arch}`
                    : "正在读取…"}
                </dd>
              </div>
              <div className="py-3">
                <dt className="flex items-center gap-2 text-[13px] text-secondary">
                  <FolderOpen size={14} />
                  数据目录
                </dt>
                <dd
                  className="font-code mt-2 break-all text-xs leading-5 text-primary"
                  title={systemInfo.dataDir}
                >
                  {systemInfo.dataDir}
                </dd>
              </div>
            </dl>
          </section>
        </div>
      </div>
    </section>
  );
}
