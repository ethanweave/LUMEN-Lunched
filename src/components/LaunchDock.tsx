import { useEffect, useRef, useState } from "react";
import {
  Boxes,
  Check,
  ChevronDown,
  Gamepad2,
  LoaderCircle,
  Play,
  Puzzle,
  SlidersHorizontal,
} from "lucide-react";
import {
  isGameActiveStatus,
  isGamePendingStatus,
  isGameTerminalStatus,
} from "../lib/gameApi";
import {
  formatJava,
  formatMemory,
  formatModLoaderVersion,
  formatUpdatedAt,
} from "../instancePresentation";
import type { GameLaunchSnapshot, Instance } from "../types";

interface LaunchDockProps {
  instances: Instance[];
  selected: Instance | null;
  onSelect: (instanceId: string) => void;
  onLaunch: () => void;
  onOpenInstances: () => void;
  gameSnapshot: GameLaunchSnapshot | null;
  launchRequestPending: boolean;
}

export function LaunchDock({
  instances,
  selected,
  onSelect,
  onLaunch,
  onOpenInstances,
  gameSnapshot,
  launchRequestPending,
}: LaunchDockProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuAreaRef = useRef<HTMLDivElement>(null);
  const gameStatus = gameSnapshot?.status ?? null;
  const gamePreparing =
    launchRequestPending || isGamePendingStatus(gameStatus);
  const gameRunning = gameStatus === "running";
  const gameStopping = gameStatus === "stopping";
  const gameActive =
    launchRequestPending || isGameActiveStatus(gameStatus);
  const gameTerminal = isGameTerminalStatus(gameStatus);
  const lastRunFailed =
    gameStatus === "failed" || gameStatus === "abnormal_exit";
  const dockStatusLabel = gamePreparing
    ? "正在启动"
    : gameRunning
      ? "游戏运行中"
      : gameStopping
        ? "正在停止"
        : gameTerminal
          ? lastRunFailed
            ? "上次异常退出"
            : "上次已退出"
          : "已就绪";
  const launchEyebrow = gamePreparing
    ? "PREPARING"
    : gameRunning
      ? "OPEN GAME LOGS"
      : gameStopping
        ? "STOPPING"
        : gameTerminal && lastRunFailed
          ? "LAST RUN FAILED"
          : "READY TO PLAY";
  const launchLabel = gamePreparing
    ? "正在准备"
    : gameRunning
      ? "游戏运行中"
      : gameStopping
        ? "正在停止"
        : gameTerminal
          ? "再次启动"
          : "启动游戏";

  useEffect(() => {
    if (!menuOpen) return;

    const handlePointerDown = (event: PointerEvent) => {
      if (!menuAreaRef.current?.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenuOpen(false);
    };

    document.addEventListener("pointerdown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [menuOpen]);

  if (!selected) {
    return (
      <footer className="pointer-events-none absolute right-7 bottom-5 left-[112px] z-40">
        <div className="launch-dock-shell pointer-events-auto relative flex h-[106px] items-center rounded-[31px] border border-white/12 bg-[#07100e]/72 px-4 shadow-[0_28px_90px_rgba(0,0,0,.52),inset_0_1px_0_rgba(255,255,255,.08)] backdrop-blur-[28px]">
          <div className="flex min-w-0 items-center gap-3.5 px-2">
            <span className="grid h-[72px] w-[92px] shrink-0 place-items-center rounded-[18px] border border-white/12 bg-[#a8f57a]/8 text-[#c8fb98]">
              <Boxes size={25} strokeWidth={1.5} />
            </span>
            <span className="min-w-0">
              <span className="block text-[9px] font-bold tracking-[0.15em] text-white/38">
                当前实例
              </span>
              <strong className="mt-1 block text-[16px] font-semibold tracking-[-0.015em] text-white/76">
                还没有本地实例
              </strong>
              <span className="mt-1 block text-[10px] text-white/38">
                创建一个实例后即可在这里切换
              </span>
            </span>
          </div>
          <span className="dock-divider mx-4 h-12 w-px shrink-0 bg-gradient-to-b from-transparent via-white/12 to-transparent" />
          <p className="hidden min-w-0 flex-1 px-3 text-[10px] leading-5 text-white/34 md:block">
            版本、内存与 Java 路径会随实例一起保存在 instance.json 中。
          </p>
          <div className="ml-auto flex shrink-0 items-center gap-2.5">
            <button
              type="button"
              onClick={onOpenInstances}
              className="flex h-[52px] items-center gap-2 rounded-[18px] border border-white/10 bg-white/[0.045] px-4 text-[10px] font-semibold text-white/68 transition hover:bg-white/[0.085] hover:text-white"
            >
              <Boxes size={15} />
              管理实例
            </button>
            <button
              type="button"
              disabled
              className="flex h-[72px] w-[172px] cursor-not-allowed items-center gap-3 rounded-[23px] border border-white/8 bg-white/[0.035] px-3 text-left opacity-50"
            >
              <span className="grid size-11 shrink-0 place-items-center rounded-[16px] bg-white/[0.055] text-white/38">
                <Play size={16} />
              </span>
              <span>
                <span className="block text-[7px] font-bold tracking-[0.15em] text-white/32">
                  NO INSTANCE
                </span>
                <strong className="mt-0.5 block text-[13px] font-semibold text-white/46">
                  等待实例
                </strong>
              </span>
            </button>
          </div>
        </div>
      </footer>
    );
  }

  return (
    <footer className="pointer-events-none absolute right-7 bottom-5 left-[112px] z-40">
      <div className="launch-dock-shell pointer-events-auto relative flex h-[106px] items-center rounded-[31px] border border-white/12 bg-[#07100e]/72 px-4 shadow-[0_28px_90px_rgba(0,0,0,.52),inset_0_1px_0_rgba(255,255,255,.08)] backdrop-blur-[28px]">
        <div ref={menuAreaRef} className="relative shrink-0">
          <button
            type="button"
            aria-haspopup="listbox"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((open) => !open)}
            className={`dock-trigger group flex w-[308px] items-center gap-3.5 rounded-[22px] p-2 pr-3 text-left transition duration-300 ${
              menuOpen ? "bg-white/[0.075]" : "hover:bg-white/[0.05]"
            }`}
          >
            <span
              className="relative h-[72px] w-[92px] shrink-0 overflow-hidden rounded-[18px] border border-white/14 bg-[#11241e] shadow-[0_12px_30px_rgba(0,0,0,.28)]"
              style={{ boxShadow: `0 14px 34px ${selected.accent}18, inset 0 0 0 1px rgba(255,255,255,.08)` }}
            >
              <img
                key={selected.art}
                src={selected.art}
                alt=""
                className="art-swap size-full object-cover transition duration-700 group-hover:scale-[1.06]"
              />
              <span className="absolute inset-x-0 bottom-0 h-1/2 bg-gradient-to-t from-black/65 to-transparent" />
              <span
                className="absolute bottom-2 left-2 rounded-full px-2 py-0.5 text-[8px] font-bold tracking-[0.1em] text-[#08130f]"
                style={{ backgroundColor: selected.accent }}
              >
                {selected.minecraftVersion}
              </span>
              {selected.modLoader !== "vanilla" && (
                <span className="absolute top-2 right-2 flex items-center gap-1 rounded-full border border-white/12 bg-black/58 px-2 py-0.5 text-[7px] font-bold tracking-[0.06em] text-[#d4ffa7] backdrop-blur-md">
                  <Puzzle size={9} />
                  {formatModLoaderVersion(
                    selected.modLoader,
                    selected.modLoaderVersion,
                  )}
                </span>
              )}
            </span>

            <span className="min-w-0 flex-1">
              <span className="block text-[9px] font-bold tracking-[0.15em] text-[#c4fa91]/72">
                当前实例
              </span>
              <strong className="mt-1 block truncate text-[16px] font-semibold tracking-[-0.015em] text-white">
                {selected.name}
              </strong>
              <span className="mt-1 flex items-center gap-1.5 text-[10px] text-white/42">
                Minecraft {selected.minecraftVersion}
                <span className="size-0.5 rounded-full bg-white/28" />
                {formatMemory(selected.memoryMb)}
              </span>
            </span>

            <ChevronDown
              size={16}
              className={`text-white/38 transition duration-300 group-hover:text-white/72 ${
                menuOpen ? "rotate-180" : ""
              }`}
            />
          </button>

          {menuOpen && (
            <div className="instance-menu-enter view-scroll absolute bottom-[calc(100%+15px)] left-0 z-50 max-h-[440px] w-[388px] overflow-y-auto rounded-[26px] border border-white/12 bg-[#081310]/96 p-2.5 shadow-[0_30px_90px_rgba(0,0,0,.58)] backdrop-blur-[30px]">
              <div className="flex items-center justify-between px-2.5 pt-1.5 pb-2.5">
                <span className="text-[10px] font-bold tracking-[0.14em] text-white/44">
                  选择实例
                </span>
                <span className="rounded-full border border-white/8 bg-white/[0.04] px-2 py-0.5 text-[9px] text-white/42">
                  {instances.length} 个本地世界
                </span>
              </div>

              <div role="listbox" aria-label="选择实例" className="space-y-1">
                {instances.map((instance) => {
                  const active = instance.id === selected.id;
                  return (
                    <button
                      key={instance.id}
                      type="button"
                      role="option"
                      aria-selected={active}
                      onClick={() => {
                        onSelect(instance.id);
                        setMenuOpen(false);
                      }}
                      className={`group/item flex w-full items-center gap-3 rounded-[18px] p-2 text-left transition ${
                        active
                          ? "bg-[#a8f57a]/10 shadow-[inset_0_0_0_1px_rgba(176,255,125,.13)]"
                          : "hover:bg-white/[0.05]"
                      }`}
                    >
                      <span className="relative h-[54px] w-[72px] shrink-0 overflow-hidden rounded-[13px] border border-white/10">
                        <img src={instance.art} alt="" className="size-full object-cover" />
                        <span className="absolute inset-0 bg-gradient-to-tr from-black/30 to-transparent" />
                      </span>
                      <span className="min-w-0 flex-1">
                        <strong className="block truncate text-[12px] font-semibold text-white/94">
                          {instance.name}
                        </strong>
                        <span className="mt-1 flex items-center gap-1.5 text-[9px] text-white/42">
                          {instance.minecraftVersion}
                          <span className="size-0.5 rounded-full bg-white/24" />
                          {instance.modLoader !== "vanilla" ? (
                            <>
                              <span className="text-[#d2ffa2]/72">
                                {formatModLoaderVersion(
                                  instance.modLoader,
                                  instance.modLoaderVersion,
                                )}
                              </span>
                              <span className="size-0.5 rounded-full bg-white/24" />
                              {formatMemory(instance.memoryMb)}
                            </>
                          ) : (
                            <>
                              {formatMemory(instance.memoryMb)}
                              <span className="size-0.5 rounded-full bg-white/24" />
                              {formatUpdatedAt(instance.updatedAt)}
                            </>
                          )}
                        </span>
                      </span>
                      {active ? (
                        <span className="grid size-7 shrink-0 place-items-center rounded-full bg-[#b7ff7f] text-[#0a1a13]">
                          <Check size={14} strokeWidth={2.6} />
                        </span>
                      ) : (
                        <span className="grid size-7 shrink-0 place-items-center rounded-full border border-white/8 text-white/28 transition group-hover/item:border-white/18 group-hover/item:text-white/62">
                          <Play size={11} fill="currentColor" />
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>

              <div className="mt-2 border-t border-white/[0.08] p-1 pt-2">
                <button
                  type="button"
                  onClick={() => {
                    setMenuOpen(false);
                    onOpenInstances();
                  }}
                  className="flex w-full items-center justify-between rounded-[14px] px-3 py-2 text-[10px] font-medium text-white/52 transition hover:bg-white/[0.05] hover:text-white/88"
                >
                  管理全部实例
                  <span className="text-white/32">→</span>
                </button>
              </div>
            </div>
          )}
        </div>

        <span className="dock-divider mx-4 h-12 w-px shrink-0 bg-gradient-to-b from-transparent via-white/12 to-transparent" />

        <div className="dock-meta flex min-w-0 flex-1 items-center justify-center gap-7">
          <div className="min-w-0">
            <span className="block text-[8px] font-bold tracking-[0.17em] text-white/32">
              {selected.modLoader === "vanilla" ? "VERSION" : "VERSION / LOADER"}
            </span>
            <strong className="mt-1.5 flex items-center gap-1.5 text-[11px] font-semibold whitespace-nowrap text-white/82">
              Minecraft
              <span className="font-normal text-white/38">{selected.minecraftVersion}</span>
              {selected.modLoader !== "vanilla" && (
                <span className="rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/7 px-1.5 py-0.5 text-[8px] text-[#d2ffa2]/78">
                  {formatModLoaderVersion(
                    selected.modLoader,
                    selected.modLoaderVersion,
                  )}
                </span>
              )}
            </strong>
          </div>
          <span className="dock-runtime-divider h-8 w-px bg-white/[0.075]" />
          <div className="dock-runtime min-w-0">
            <span className="block text-[8px] font-bold tracking-[0.17em] text-white/32">
              MEMORY
            </span>
            <strong className="mt-1.5 flex items-center gap-1.5 text-[11px] font-semibold whitespace-nowrap text-white/82">
              {formatMemory(selected.memoryMb)}
              <span className="font-normal text-white/38">
                · {formatJava(selected.javaPath)}
              </span>
            </strong>
          </div>
          <span className="dock-status-divider h-8 w-px bg-white/[0.075]" />
          <div className="dock-status min-w-0">
            <span className="block text-[8px] font-bold tracking-[0.17em] text-white/32">
              STATUS
            </span>
            <span
              className={`mt-1.5 flex items-center gap-1.5 text-[11px] font-semibold whitespace-nowrap ${
                lastRunFailed
                  ? "text-[#ffc0b6]"
                  : gameStopping || gameStatus === "stopped"
                    ? "text-[#ffe0b7]"
                    : "text-[#c8fb98]"
              }`}
            >
              <span className="relative flex size-2">
                {gameActive && (
                  <span
                    className={`absolute inline-flex size-full animate-ping rounded-full opacity-40 ${
                      lastRunFailed
                        ? "bg-[#ff8f80]"
                        : gameStopping
                          ? "bg-[#ffd08d]"
                          : "bg-[#a8f57a]"
                    }`}
                  />
                )}
                <span
                  className={`relative inline-flex size-2 rounded-full ${
                    lastRunFailed
                      ? "bg-[#ff8f80]"
                      : gameStopping || gameStatus === "stopped"
                        ? "bg-[#ffd08d]"
                        : "bg-[#a8f57a]"
                  }`}
                />
              </span>
              {dockStatusLabel}
            </span>
          </div>
        </div>

        <div className="dock-actions ml-4 flex shrink-0 items-center gap-2.5">
          <button
            type="button"
            aria-label="打开实例管理"
            title="实例设置"
            onClick={onOpenInstances}
            className="grid size-[52px] place-items-center rounded-[18px] border border-white/9 bg-white/[0.04] text-white/52 transition hover:border-white/16 hover:bg-white/[0.075] hover:text-white"
          >
            <SlidersHorizontal size={18} strokeWidth={1.7} />
          </button>

          <button
            type="button"
            onClick={onLaunch}
            title={
              gameActive
                ? `${launchLabel} · 点击查看实时日志`
                : launchLabel
            }
            className="dock-launch launch-button group relative flex h-[72px] w-[190px] items-center overflow-hidden rounded-[23px] px-3 text-left text-[#07140f] shadow-[0_16px_42px_rgba(145,238,112,.22),inset_0_1px_0_rgba(255,255,255,.55)] transition duration-300 hover:-translate-y-0.5 hover:shadow-[0_20px_50px_rgba(145,238,112,.3)] active:translate-y-0"
          >
            <span className="launch-button-shine absolute inset-0" />
            <span className="relative grid size-12 shrink-0 place-items-center rounded-[17px] bg-[#07140f] text-[#c7ff90] shadow-[0_8px_18px_rgba(7,20,15,.22)] transition duration-300 group-hover:scale-[1.04]">
              {gamePreparing || gameStopping ? (
                <LoaderCircle size={20} className="animate-spin" strokeWidth={2} />
              ) : gameRunning ? (
                <Gamepad2 size={20} strokeWidth={1.8} />
              ) : (
                <Play size={18} fill="currentColor" className="ml-0.5" strokeWidth={1.5} />
              )}
            </span>
            <span className="relative ml-3">
              <span className="block text-[8px] font-extrabold tracking-[0.18em] text-[#173222]/58">
                {launchEyebrow}
              </span>
              <strong className="mt-0.5 block text-[16px] leading-tight font-extrabold tracking-[-0.02em]">
                {launchLabel}
              </strong>
            </span>
          </button>
        </div>
      </div>
    </footer>
  );
}
