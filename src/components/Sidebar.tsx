import {
  Boxes,
  Download,
  House,
  PackageOpen,
  Puzzle,
  Settings2,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import type { ViewId } from "../types";

interface SidebarProps {
  activeView: ViewId;
  onNavigate: (view: ViewId) => void;
}

const navigation: Array<{
  id: ViewId;
  label: string;
  icon: LucideIcon;
}> = [
  { id: "home", label: "主页", icon: House },
  { id: "instances", label: "实例", icon: Boxes },
  { id: "mods", label: "模组", icon: Puzzle },
  { id: "modpacks", label: "整合包", icon: PackageOpen },
  { id: "downloads", label: "下载", icon: Download },
  { id: "settings", label: "设置", icon: Settings2 },
];

export function Sidebar({ activeView, onNavigate }: SidebarProps) {
  return (
    <aside className="relative z-40 flex w-[88px] shrink-0 items-center justify-center py-3">
      <nav
        aria-label="主导航"
        className="glass-border flex w-[76px] flex-col items-center rounded-[27px] border border-white/10 bg-[#07100e]/58 px-2 py-3 shadow-[0_24px_70px_rgba(0,0,0,.38)] backdrop-blur-2xl"
      >
        <div className="flex w-full flex-col gap-1.5">
          {navigation.map(({ id, label, icon: Icon }) => {
            const isActive = activeView === id;
            return (
              <button
                key={id}
                type="button"
                aria-current={isActive ? "page" : undefined}
                onClick={() => onNavigate(id)}
                className={`group relative flex h-[62px] w-full flex-col items-center justify-center gap-1.5 rounded-[20px] transition-all duration-300 ${
                  isActive
                    ? "bg-[#b5ff7f]/12 text-[#d6ff9f] shadow-[inset_0_0_0_1px_rgba(190,255,132,.16),0_10px_30px_rgba(100,220,120,.09)]"
                    : "text-white/48 hover:bg-white/[0.055] hover:text-white/90"
                }`}
              >
                {isActive && (
                  <span className="absolute top-1/2 left-[-9px] h-7 w-[3px] -translate-y-1/2 rounded-full bg-[#c7ff8a] shadow-[0_0_14px_#9cf56d]" />
                )}
                <span
                  className={`relative transition-transform duration-300 ${
                    isActive ? "scale-105" : "group-hover:-translate-y-0.5"
                  }`}
                >
                  <Icon
                    size={20}
                    strokeWidth={isActive ? 2.2 : 1.65}
                    fill={isActive && id === "home" ? "currentColor" : "none"}
                    fillOpacity={0.14}
                  />
                  {isActive && (
                    <span className="absolute -top-1 -right-1 size-1.5 rounded-full bg-[#d7ff9e] shadow-[0_0_8px_#b7ff79]" />
                  )}
                </span>
                <span
                  className={`text-[10px] leading-none tracking-[0.08em] ${
                    isActive ? "font-semibold" : "font-medium"
                  }`}
                >
                  {label}
                </span>
              </button>
            );
          })}
        </div>

        <div className="my-2.5 h-px w-8 bg-white/8" />
        <div className="flex flex-col items-center gap-1.5 pb-0.5">
          <span className="relative flex size-7 items-center justify-center">
            <span className="absolute size-5 rounded-full border border-[#a8f57a]/22" />
            <span className="size-2 rounded-full bg-[#a8f57a] shadow-[0_0_12px_rgba(168,245,122,.8)]" />
          </span>
          <span className="font-display text-[8px] font-bold tracking-[0.14em] text-white/30">
            v0.7
          </span>
        </div>
      </nav>
    </aside>
  );
}
