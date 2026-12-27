import {
  Boxes,
  Download,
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
  { id: "instances", label: "实例", icon: Boxes },
  { id: "mods", label: "Mods", icon: Puzzle },
  { id: "modpacks", label: "整合包", icon: PackageOpen },
  { id: "downloads", label: "下载", icon: Download },
  { id: "settings", label: "设置", icon: Settings2 },
];

export function Sidebar({ activeView, onNavigate }: SidebarProps) {
  return (
    <aside className="w-[228px] shrink-0 border-r border-border bg-canvas">
      <nav aria-label="主导航" className="flex h-full flex-col px-3 py-3">
        <div className="flex flex-col gap-1">
          {navigation.map(({ id, label, icon: Icon }) => {
            const isActive = activeView === id;
            return (
              <button
                key={id}
                type="button"
                aria-current={isActive ? "page" : undefined}
                onClick={() => onNavigate(id)}
                className={`relative flex h-10 w-full items-center gap-3 rounded-md px-3 text-left text-sm ${
                  isActive
                    ? "bg-[var(--selected)] font-semibold text-primary"
                    : "font-medium text-secondary hover:bg-[var(--hover)] hover:text-primary"
                }`}
              >
                {isActive && (
                  <span className="absolute top-2 bottom-2 left-0 w-[3px] rounded-full bg-primary" />
                )}
                <Icon size={17} strokeWidth={isActive ? 2 : 1.7} />
                <span>{label}</span>
              </button>
            );
          })}
        </div>
      </nav>
    </aside>
  );
}
