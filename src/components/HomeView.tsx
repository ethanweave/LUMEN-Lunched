import {
  ArrowUpRight,
  Compass,
  Feather,
  Leaf,
  LoaderCircle,
  Puzzle,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { accountStatusLabel, shortMinecraftUuid } from "../accountPresentation";
import {
  formatJava,
  formatMemory,
  formatModLoaderVersion,
} from "../instancePresentation";
import type {
  AccountMetadata,
  AccountSessionStatus,
  Instance,
} from "../types";
import { AccountAvatar } from "./AccountAvatar";

interface HomeViewProps {
  selectedInstance: Instance | null;
  account: AccountMetadata | null;
  accountStatus: AccountSessionStatus | undefined;
  onExploreDownloads: () => void;
  onOpenInstances: () => void;
  onOpenAccount: () => void;
}

const proofPoints = [
  {
    index: "01",
    title: "轻装上阵",
    detail: "只保留进入世界所需的必要步骤",
    icon: Feather,
  },
  {
    index: "02",
    title: "井然有序",
    detail: "版本、模组与世界各自独立运转",
    icon: ShieldCheck,
  },
  {
    index: "03",
    title: "本地优先",
    detail: "你的存档与配置始终掌握在手中",
    icon: Leaf,
  },
];

export function HomeView({
  selectedInstance,
  account,
  accountStatus,
  onExploreDownloads,
  onOpenInstances,
  onOpenAccount,
}: HomeViewProps) {
  const authenticated = Boolean(account && accountStatus === "authenticated");
  const restoring = accountStatus === "restoring";
  const needsAttention =
    Boolean(account) &&
    (accountStatus === "needs_reauth" || accountStatus === "error");

  return (
    <section className="relative z-20 h-full min-w-0 overflow-hidden">
      <div className="home-copy pointer-events-none relative z-10 flex h-full flex-col justify-start px-12 pt-12 xl:px-14 xl:pt-14">
        <div className="home-reveal home-reveal-1 inline-flex w-fit items-center gap-2 rounded-full border border-white/14 bg-black/20 py-1.5 pr-3.5 pl-2 text-[10px] font-semibold tracking-[0.13em] text-white/72 backdrop-blur-xl">
          <span className="grid size-5 place-items-center rounded-full bg-[#b6ff7f]/14 text-[#d8ffab]">
            <Sparkles size={11} strokeWidth={2.1} />
          </span>
          LUMEN LAUNCHER
          <span className="text-white/24">/</span>
          <span className="text-[#c7f99a]/88">MODPACK EDITION</span>
        </div>

        <h1 className="home-title home-reveal home-reveal-2 mt-6 font-display text-[clamp(3.5rem,6.2vw,6.15rem)] leading-[0.98] font-[760] tracking-[-0.055em] text-white">
          <span className="block">世界，</span>
          <span className="headline-accent block">
            该出发了
            <span className="headline-dot">。</span>
          </span>
        </h1>

        <p className="home-lead home-reveal home-reveal-3 mt-6 max-w-[480px] text-[14px] leading-7 font-[420] text-white/66 xl:text-[15px]">
          把繁杂留给后台，把专注还给冒险。
          <br className="hidden xl:block" />
          你的下一片大陆，已经在地平线等候。
        </p>

        <div className="home-reveal home-reveal-4 mt-9 grid max-w-[610px] grid-cols-3 gap-0 border-y border-white/[0.09] py-4">
          {proofPoints.map(({ index, title, detail, icon: Icon }, itemIndex) => (
            <div
              key={index}
              className={`group pointer-events-auto px-4 first:pl-0 last:pr-0 ${
                itemIndex > 0 ? "border-l border-white/[0.09]" : ""
              }`}
            >
              <div className="mb-2.5 flex items-center justify-between">
                <Icon size={15} className="text-[#c3fb8e]" strokeWidth={1.7} />
                <span className="font-display text-[9px] font-bold tracking-[0.16em] text-white/28">
                  {index}
                </span>
              </div>
              <strong className="block text-[12px] font-semibold tracking-[0.02em] text-white/90">
                {title}
              </strong>
              <span className="mt-1 hidden text-[10px] leading-4 text-white/38 2xl:block">
                {detail}
              </span>
            </div>
          ))}
        </div>
      </div>

      <button
        type="button"
        onClick={onExploreDownloads}
        className="home-reveal home-reveal-5 group absolute top-9 right-8 z-20 flex items-center gap-3.5 rounded-[20px] border border-white/12 bg-[#07120f]/48 py-2.5 pr-3 pl-2.5 text-left shadow-[0_18px_55px_rgba(0,0,0,.25)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-white/22 hover:bg-[#07120f]/68 xl:top-11 xl:right-11"
      >
        <span className="relative grid size-11 place-items-center overflow-hidden rounded-[14px] bg-[#a8f57a]/13 text-[#ccff98]">
          <span className="absolute inset-0 bg-gradient-to-br from-[#c7ff8a]/15 to-transparent" />
          <Compass size={20} strokeWidth={1.7} className="scene-float" />
        </span>
        <span className="pr-1">
          <span className="flex items-center gap-2 text-[9px] font-bold tracking-[0.16em] text-[#c5fb91]/80">
            本周探索
            <span className="h-px w-5 bg-[#c5fb91]/35" />
          </span>
          <strong className="mt-1 block text-[12px] font-semibold text-white/92">
            为下一片大陆，挑好装备
          </strong>
        </span>
        <span className="grid size-8 place-items-center rounded-xl border border-white/8 bg-white/[0.045] text-white/62 transition group-hover:bg-[#b5ff7f]/12 group-hover:text-[#d5ffa6]">
          <ArrowUpRight size={15} strokeWidth={1.8} />
        </span>
      </button>

      <button
        type="button"
        onClick={onOpenAccount}
        aria-label={`Microsoft 账号状态：${accountStatusLabel(accountStatus)}，打开账号设置`}
        className="home-reveal home-reveal-5 group absolute top-[126px] right-8 z-20 w-[252px] rounded-[20px] border border-white/12 bg-[#07120f]/46 p-3.5 text-left shadow-[0_18px_55px_rgba(0,0,0,.24)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-white/22 hover:bg-[#07120f]/64 xl:right-11"
      >
        <span className="flex items-center justify-between gap-2">
          <span className="text-[8px] font-bold tracking-[0.16em] text-[#c5fb91]/72">
            MICROSOFT ACCOUNT
          </span>
          <span
            className={`flex items-center gap-1.5 text-[8px] font-semibold ${
              authenticated
                ? "text-[#cbff97]"
                : restoring
                  ? "text-[#a8efff]"
                  : needsAttention
                    ? "text-[#ffd09b]"
                    : "text-white/34"
            }`}
          >
            <span
              className={`size-1.5 rounded-full ${
                authenticated
                  ? "bg-[#b8ff80] shadow-[0_0_8px_rgba(184,255,128,.8)]"
                  : restoring
                    ? "animate-pulse bg-[#8ee9ff]"
                    : needsAttention
                      ? "bg-[#ffbd7b]"
                      : "bg-white/24"
              }`}
            />
            {accountStatusLabel(accountStatus)}
          </span>
        </span>
        <span className="mt-2.5 flex items-center gap-3">
          {authenticated || restoring || needsAttention ? (
            <AccountAvatar account={account} className="size-9 rounded-[11px]" />
          ) : (
            <span className="grid size-9 shrink-0 place-items-center rounded-[11px] border border-white/9 bg-white/[0.045] text-white/38">
              <Sparkles size={15} strokeWidth={1.7} />
            </span>
          )}
          <span className="min-w-0 flex-1">
            <strong className="block truncate text-[12px] font-semibold text-white/90">
              {authenticated && account
                ? account.name
                : restoring
                  ? "正在恢复账号…"
                  : needsAttention && account
                    ? account.name
                    : "连接 Microsoft 账号"}
            </strong>
            <span className="mt-1 block truncate text-[8px] text-white/36">
              {authenticated && account
                ? `UUID · ${shortMinecraftUuid(account.uuid)}`
                : restoring
                  ? "刷新 Token 并验证 Minecraft 档案…"
                  : needsAttention
                    ? "点击进入设置重新验证"
                    : "登录以准备正版游戏档案"}
            </span>
          </span>
          <span className="grid size-7 shrink-0 place-items-center rounded-full border border-white/8 bg-white/[0.04] text-white/48 transition group-hover:border-[#b6ff7f]/22 group-hover:text-[#d3ffa3]">
            {restoring ? (
              <LoaderCircle size={13} className="animate-spin" />
            ) : (
              <ArrowUpRight size={13} strokeWidth={1.8} />
            )}
          </span>
        </span>
      </button>

      {selectedInstance ? (
        <button
          type="button"
          key={selectedInstance.id}
          onClick={onOpenInstances}
          className="world-marker world-marker-enter group absolute right-9 bottom-[152px] z-20 w-[252px] rounded-[22px] border border-white/12 bg-[#07100e]/42 p-4 text-left shadow-[0_20px_70px_rgba(0,0,0,.24)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-white/22 hover:bg-[#07100e]/62 xl:right-12"
        >
          <span className="flex items-center justify-between">
            <span className="flex items-center gap-2 text-[9px] font-bold tracking-[0.17em] text-white/48">
              <span className="size-1.5 rounded-full bg-[#c6ff8d] shadow-[0_0_10px_#b6ff7c]" />
              当前世界
            </span>
            <span className="font-display text-[9px] font-bold tracking-[0.14em] text-white/32">
              {selectedInstance.season}
            </span>
          </span>
          <span className="mt-3 flex items-end justify-between gap-3">
            <span className="min-w-0">
              <strong className="block truncate text-[19px] leading-none font-semibold tracking-[-0.02em] text-white">
                {selectedInstance.name}
              </strong>
              <span className="mt-1.5 block truncate font-display text-[8px] font-bold tracking-[0.19em] text-white/38">
                {selectedInstance.englishName}
              </span>
            </span>
            <span className="flex size-9 shrink-0 items-center justify-center rounded-full border border-white/10 bg-white/[0.055] text-white/68 transition group-hover:border-[#b6ff7f]/25 group-hover:text-[#d3ffa3]">
              <ArrowUpRight size={15} />
            </span>
          </span>
          <span className="mt-3 flex items-center justify-between border-t border-white/[0.08] pt-3 text-[10px] text-white/42">
            <span>{formatMemory(selectedInstance.memoryMb)} · {formatJava(selectedInstance.javaPath)}</span>
            <span className="flex items-center gap-1.5">
              {selectedInstance.modLoader !== "vanilla" && (
                <span
                  className="flex items-center gap-1 rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/7 px-1.5 py-0.5 text-[8px] font-semibold text-[#d3ffa3]"
                  title={formatModLoaderVersion(
                    selectedInstance.modLoader,
                    selectedInstance.modLoaderVersion,
                  )}
                >
                  <Puzzle size={9} />
                  {formatModLoaderVersion(
                    selectedInstance.modLoader,
                    selectedInstance.modLoaderVersion,
                  )}
                </span>
              )}
              <span>{selectedInstance.minecraftVersion}</span>
            </span>
          </span>
        </button>
      ) : (
        <button
          type="button"
          onClick={onOpenInstances}
          className="world-marker world-marker-enter group absolute right-9 bottom-[152px] z-20 w-[252px] rounded-[22px] border border-white/12 bg-[#07100e]/42 p-4 text-left shadow-[0_20px_70px_rgba(0,0,0,.24)] backdrop-blur-2xl transition duration-300 hover:-translate-y-0.5 hover:border-white/22 hover:bg-[#07100e]/62 xl:right-12"
        >
          <span className="flex items-center justify-between">
            <span className="flex items-center gap-2 text-[9px] font-bold tracking-[0.17em] text-white/48">
              <span className="size-1.5 rounded-full bg-white/30" />
              当前世界
            </span>
            <span className="font-display text-[9px] font-bold tracking-[0.14em] text-white/32">
              EMPTY
            </span>
          </span>
          <span className="mt-3 flex items-end justify-between gap-3">
            <span>
              <strong className="block text-[19px] leading-none font-semibold tracking-[-0.02em] text-white">
                还没有实例
              </strong>
              <span className="mt-1.5 block text-[9px] text-white/42">
                创建后，这里会显示当前选择的世界
              </span>
            </span>
            <span className="flex size-9 shrink-0 items-center justify-center rounded-full border border-white/10 bg-white/[0.055] text-white/68 transition group-hover:border-[#b6ff7f]/25 group-hover:text-[#d3ffa3]">
              <ArrowUpRight size={15} />
            </span>
          </span>
          <span className="mt-3 flex items-center justify-between border-t border-white/[0.08] pt-3 text-[10px] text-[#c8fb98]/72">
            <span>前往实例页创建</span>
            <span>＋</span>
          </span>
        </button>
      )}

      <div className="pointer-events-none absolute right-[42px] bottom-[128px] hidden h-[310px] w-px bg-gradient-to-t from-[#bfff88]/32 via-white/8 to-transparent 2xl:block" />
    </section>
  );
}
