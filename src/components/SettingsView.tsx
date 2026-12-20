import { useEffect, useState, type CSSProperties } from "react";
import {
  CheckCircle2,
  Cpu,
  Eye,
  FolderOpen,
  Gamepad2,
  HardDrive,
  MemoryStick,
  Monitor,
  RefreshCw,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import { InnerHeader } from "./InnerHeader";
import { LogoMark } from "./Logo";
import { MicrosoftAccountSection } from "./MicrosoftAccountSection";
import type { AccountState } from "../types";

interface SettingsViewProps {
  motionEnabled: boolean;
  animationsEnabled: boolean;
  onMotionChange: (enabled: boolean) => void;
  onAnimationsChange: (enabled: boolean) => void;
  accountState: AccountState | null;
  accountLoading: boolean;
  onAccountStateChange: (state: AccountState) => void;
  onNotify: (message: string, detail?: string) => void;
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
}

function SettingToggle({ checked, onChange, label }: SettingToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={`relative h-7 w-12 shrink-0 rounded-full border transition duration-300 ${
        checked
          ? "border-[#c5ff91]/28 bg-[#a8f57a]/24 shadow-[inset_0_0_14px_rgba(168,245,122,.09)]"
          : "border-white/10 bg-white/[0.055]"
      }`}
    >
      <span
        className={`absolute top-1/2 size-5 -translate-y-1/2 rounded-full shadow-[0_4px_12px_rgba(0,0,0,.3)] transition duration-300 ${
          checked
            ? "left-[24px] bg-[#c7ff92] shadow-[0_0_16px_rgba(168,245,122,.36)]"
            : "left-[3px] bg-white/52"
        }`}
      />
    </button>
  );
}

export function SettingsView({
  motionEnabled,
  animationsEnabled,
  onMotionChange,
  onAnimationsChange,
  accountState,
  accountLoading,
  onAccountStateChange,
  onNotify,
}: SettingsViewProps) {
  const [memory, setMemory] = useState(4);
  const [hideAfterLaunch, setHideAfterLaunch] = useState(false);
  const [autoCheckUpdates, setAutoCheckUpdates] = useState(true);
  const [systemInfo, setSystemInfo] = useState<SystemInfo>({
    appVersion: "0.8.0",
    os: "Windows 11",
    arch: "x86_64",
    dataDir: "正在读取本地数据目录…",
  });

  useEffect(() => {
    let active = true;

    async function loadSystemInfo() {
      if (!("__TAURI_INTERNALS__" in window)) {
        setSystemInfo((current) => ({
          ...current,
          dataDir: "浏览器预览模式 · 桌面版将显示本地目录",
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
    setMemory(4);
    setHideAfterLaunch(false);
    setAutoCheckUpdates(true);
    onMotionChange(true);
    onAnimationsChange(true);
    onNotify("偏好设置已恢复默认", "动态背景与界面动效已重新开启");
  }

  const sliderProgress = ((memory - 2) / 6) * 100;

  return (
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="PREFERENCES / MAKE IT YOURS"
        title="恰到好处，才不打扰。"
        description="管理 Microsoft 正版账号、画面、资源与启动习惯。偏好与公开账号元数据保存在本地，Refresh Token 由 Windows 凭据管理器保护。"
        action={
          <button
            type="button"
            onClick={resetSettings}
            className="flex h-11 items-center gap-2 rounded-[15px] border border-white/11 bg-white/[0.045] px-4 text-[10px] font-semibold text-white/62 backdrop-blur-xl transition hover:bg-white/[0.085] hover:text-white"
          >
            <RotateCcw size={13} />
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

      <div className="settings-grid view-enter mt-4 grid grid-cols-[minmax(0,1.18fr)_minmax(340px,0.82fr)] gap-4 pb-36">
        <div className="flex flex-col gap-4">
          <section className="settings-card rounded-[25px] border border-white/10 bg-[#07120f]/68 p-2 shadow-[0_24px_70px_rgba(0,0,0,.26)] backdrop-blur-2xl">
            <div className="flex items-center justify-between px-4 pt-3.5 pb-2">
              <div>
                <span className="text-[9px] font-bold tracking-[0.17em] text-[#c5fb95]/68">
                  EXPERIENCE
                </span>
                <h3 className="mt-1 text-[14px] font-semibold tracking-[-0.015em] text-white/92">
                  界面体验
                </h3>
              </div>
              <Sparkles size={16} className="text-white/22" />
            </div>

            <div className="p-2 pt-0">
              <div className="flex items-center gap-3.5 rounded-[18px] px-3 py-3.5 transition hover:bg-white/[0.035]">
                <span className="grid size-10 shrink-0 place-items-center rounded-[14px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <Eye size={17} strokeWidth={1.7} />
                </span>
                <span className="min-w-0 flex-1">
                  <strong className="block text-[12px] font-semibold text-white/88">
                    动态场景背景
                  </strong>
                  <span className="mt-1 block text-[10px] leading-4 text-white/38">
                    随指针轻微移动镜头，并保留场景中的微光与粒子
                  </span>
                </span>
                <SettingToggle
                  checked={motionEnabled}
                  onChange={onMotionChange}
                  label="动态场景背景"
                />
              </div>

              <div className="mx-3 h-px bg-white/[0.055]" />

              <div className="flex items-center gap-3.5 rounded-[18px] px-3 py-3.5 transition hover:bg-white/[0.035]">
                <span className="grid size-10 shrink-0 place-items-center rounded-[14px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <Monitor size={17} strokeWidth={1.7} />
                </span>
                <span className="min-w-0 flex-1">
                  <strong className="block text-[12px] font-semibold text-white/88">
                    界面过渡动效
                  </strong>
                  <span className="mt-1 block text-[10px] leading-4 text-white/38">
                    页面切换、列表入场和悬停时的细腻反馈
                  </span>
                </span>
                <SettingToggle
                  checked={animationsEnabled}
                  onChange={onAnimationsChange}
                  label="界面过渡动效"
                />
              </div>
            </div>
          </section>

          <section className="settings-card rounded-[25px] border border-white/10 bg-[#07120f]/68 p-2 shadow-[0_24px_70px_rgba(0,0,0,.26)] backdrop-blur-2xl">
            <div className="flex items-center justify-between px-4 pt-3.5 pb-2">
              <div>
                <span className="text-[9px] font-bold tracking-[0.17em] text-[#c5fb95]/68">
                  LAUNCH & RUNTIME
                </span>
                <h3 className="mt-1 text-[14px] font-semibold tracking-[-0.015em] text-white/92">
                  启动与资源
                </h3>
              </div>
              <Gamepad2 size={16} className="text-white/22" />
            </div>

            <div className="p-2 pt-0">
              <div className="rounded-[19px] border border-white/[0.065] bg-white/[0.026] p-4">
                <div className="flex items-center justify-between gap-4">
                  <div className="flex items-center gap-3">
                    <span className="grid size-9 place-items-center rounded-[13px] bg-white/[0.045] text-[#c9ff99]">
                      <MemoryStick size={16} strokeWidth={1.7} />
                    </span>
                    <span>
                      <strong className="block text-[12px] font-semibold text-white/88">
                        默认内存分配
                      </strong>
                      <span className="mt-0.5 block text-[9px] text-white/36">
                        用于新建或尚未单独配置的实例
                      </span>
                    </span>
                  </div>
                  <div className="text-right">
                    <span className="font-display text-[22px] leading-none font-semibold tracking-[-0.04em] text-white">
                      {memory}
                      <small className="ml-1 text-[10px] font-semibold text-white/38">GB</small>
                    </span>
                  </div>
                </div>

                <div className="mt-5 px-0.5">
                  <input
                    type="range"
                    min={2}
                    max={8}
                    step={1}
                    value={memory}
                    aria-label="默认内存分配"
                    onChange={(event) => setMemory(Number(event.target.value))}
                    className="memory-slider w-full cursor-pointer appearance-none bg-transparent"
                    style={{ "--range-progress": `${sliderProgress}%` } as CSSProperties}
                  />
                  <div className="mt-2 flex justify-between px-0.5 font-display text-[8px] font-bold tracking-[0.06em] text-white/28">
                    {[2, 3, 4, 5, 6, 7, 8].map((value) => (
                      <span
                        key={value}
                        className={value === memory ? "text-[#ccff99]" : ""}
                      >
                        {value}G
                      </span>
                    ))}
                  </div>
                </div>
              </div>

              <div className="mt-1.5 flex items-center gap-3.5 rounded-[18px] px-3 py-3.5 transition hover:bg-white/[0.035]">
                <span className="grid size-10 shrink-0 place-items-center rounded-[14px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <HardDrive size={17} strokeWidth={1.7} />
                </span>
                <span className="min-w-0 flex-1">
                  <strong className="block text-[12px] font-semibold text-white/88">
                    启动后隐藏启动器
                  </strong>
                  <span className="mt-1 block text-[10px] leading-4 text-white/38">
                    正式接入游戏启动后，自动收起窗口并留在系统托盘
                  </span>
                </span>
                <SettingToggle
                  checked={hideAfterLaunch}
                  onChange={setHideAfterLaunch}
                  label="启动后隐藏启动器"
                />
              </div>

              <div className="mx-3 h-px bg-white/[0.055]" />

              <div className="flex items-center gap-3.5 rounded-[18px] px-3 py-3.5 transition hover:bg-white/[0.035]">
                <span className="grid size-10 shrink-0 place-items-center rounded-[14px] border border-white/8 bg-white/[0.045] text-[#c9ff99]">
                  <RefreshCw size={16} strokeWidth={1.7} />
                </span>
                <span className="min-w-0 flex-1">
                  <strong className="block text-[12px] font-semibold text-white/88">
                    自动检查启动器更新
                  </strong>
                  <span className="mt-1 block text-[10px] leading-4 text-white/38">
                    在后台安静检查，仅在发现新版本时提醒
                  </span>
                </span>
                <SettingToggle
                  checked={autoCheckUpdates}
                  onChange={setAutoCheckUpdates}
                  label="自动检查启动器更新"
                />
              </div>
            </div>
          </section>
        </div>

        <div className="flex flex-col gap-4">
          <section className="relative overflow-hidden rounded-[25px] border border-white/11 bg-[#0a1713]/76 shadow-[0_24px_70px_rgba(0,0,0,.3)] backdrop-blur-2xl">
            <div className="relative h-[116px] overflow-hidden">
              <img
                src="/art/twilight-vale.jpg"
                alt=""
                className="size-full object-cover object-center"
              />
              <div className="absolute inset-0 bg-gradient-to-r from-[#07110e]/86 via-[#07110e]/46 to-transparent" />
              <div className="absolute inset-0 bg-gradient-to-t from-[#0a1713] via-transparent to-transparent" />
              <div className="absolute inset-x-0 bottom-0 flex items-end gap-3 p-4">
                <span className="grid size-11 place-items-center rounded-[15px] border border-white/14 bg-[#07110e]/68 shadow-lg backdrop-blur-xl">
                  <LogoMark className="size-8" />
                </span>
                <div className="pb-0.5">
                  <strong className="block font-display text-[14px] tracking-[0.15em] text-white">
                    LUMEN
                  </strong>
                  <span className="mt-0.5 block text-[9px] text-white/46">
                    Modpack Edition · 桌面应用
                  </span>
                </div>
              </div>
            </div>

            <div className="p-4 pt-3">
              <div className="flex items-center justify-between">
                <span className="text-[10px] text-white/42">当前版本</span>
                <span className="rounded-full border border-[#c5ff91]/16 bg-[#a8f57a]/8 px-2.5 py-1 font-display text-[9px] font-bold tracking-[0.08em] text-[#d0ffa2]">
                  v{systemInfo.appVersion}
                </span>
              </div>

              <div className="mt-3 rounded-[17px] border border-white/[0.065] bg-black/18 p-3.5">
                <p className="text-[10px] leading-[1.75] text-white/46">
                  为 Windows 11 打造的新一代 Minecraft
                  启动体验。当前版本已实现真实的本地实例管理、独立目录与
                  Vanilla 官方版本完整下载校验、Microsoft 正版账号认证、独立
                  Java Runtime 管理，以及真实 Vanilla 游戏启动与日志监控。
                </p>
                <div className="mt-3 flex flex-wrap gap-1.5">
                  {["Tauri 2", "Rust", "React 19", "TypeScript", "Tailwind CSS"].map(
                    (technology) => (
                      <span
                        key={technology}
                        className="rounded-full border border-white/8 bg-white/[0.035] px-2.5 py-1 text-[8px] font-medium text-white/42"
                      >
                        {technology}
                      </span>
                    ),
                  )}
                </div>
              </div>

              <div className="mt-3 grid grid-cols-2 gap-2">
                <div className="rounded-[15px] border border-white/[0.065] bg-white/[0.025] p-3">
                  <span className="flex items-center gap-1.5 text-[8px] font-bold tracking-[0.12em] text-white/28">
                    <Cpu size={11} />
                    SYSTEM
                  </span>
                  <strong className="mt-1.5 block text-[10px] font-semibold text-white/72">
                    {systemInfo.os} · {systemInfo.arch}
                  </strong>
                </div>
                <div className="rounded-[15px] border border-white/[0.065] bg-white/[0.025] p-3">
                  <span className="flex items-center gap-1.5 text-[8px] font-bold tracking-[0.12em] text-white/28">
                    <CheckCircle2 size={11} />
                    STATUS
                  </span>
                  <strong className="mt-1.5 flex items-center gap-1.5 text-[10px] font-semibold text-[#c9fa9b]">
                    <span className="size-1.5 rounded-full bg-[#b5ff7f]" />
                    运行正常
                  </strong>
                </div>
              </div>

              <div className="mt-3 flex items-center gap-3 rounded-[15px] border border-white/[0.065] bg-white/[0.025] px-3 py-2.5">
                <FolderOpen size={14} className="shrink-0 text-white/34" />
                <span className="min-w-0 flex-1">
                  <span className="block text-[8px] font-bold tracking-[0.1em] text-white/28">
                    DATA DIRECTORY
                  </span>
                  <span className="mt-0.5 block truncate text-[9px] text-white/54" title={systemInfo.dataDir}>
                    {systemInfo.dataDir}
                  </span>
                </span>
              </div>

              <button
                type="button"
                onClick={() =>
                  onNotify("当前版本为 0.8.0", "后续版本可在这里接入正式更新通道")
                }
                className="mt-3 flex h-10 w-full items-center justify-center gap-2 rounded-[14px] border border-white/10 bg-white/[0.045] text-[10px] font-semibold text-white/68 transition hover:bg-white/[0.085] hover:text-white"
              >
                <RefreshCw size={13} />
                检查更新
              </button>
            </div>
          </section>

          <div className="flex items-center gap-3 rounded-[20px] border border-white/[0.075] bg-black/18 px-4 py-3.5 backdrop-blur-xl">
            <span className="grid size-8 shrink-0 place-items-center rounded-[11px] bg-[#a8f57a]/10 text-[#c8fb98]">
              <CheckCircle2 size={14} />
            </span>
            <p className="text-[9px] leading-4 text-white/42">
              Refresh Token 保存在 Windows 凭据管理器；LUMEN 不会记录 Token
              或上传遥测、存档与账号数据。
            </p>
          </div>
        </div>
      </div>
    </section>
  );
}
