import { Globe2, Sparkles } from "lucide-react";

export type DownloadMode = "vanilla" | "curated";

interface DownloadModeSwitchProps {
  mode: DownloadMode;
  onChange: (mode: DownloadMode) => void;
}

export function DownloadModeSwitch({ mode, onChange }: DownloadModeSwitchProps) {
  return (
    <div
      role="tablist"
      aria-label="下载内容来源"
      className="flex items-center gap-1 rounded-[15px] border border-white/10 bg-black/22 p-1 backdrop-blur-xl"
    >
      <button
        type="button"
        role="tab"
        aria-selected={mode === "vanilla"}
        onClick={() => onChange("vanilla")}
        className={`flex h-9 items-center gap-1.5 rounded-[11px] px-3 text-[10px] font-semibold transition ${
          mode === "vanilla"
            ? "bg-[#b5ff7f]/13 text-[#dcffb9] shadow-[inset_0_0_0_1px_rgba(190,255,140,.15)]"
            : "text-white/42 hover:bg-white/[0.045] hover:text-white/78"
        }`}
      >
        <Globe2 size={13} strokeWidth={1.8} />
        官方版本
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={mode === "curated"}
        onClick={() => onChange("curated")}
        className={`flex h-9 items-center gap-1.5 rounded-[11px] px-3 text-[10px] font-semibold transition ${
          mode === "curated"
            ? "bg-white/[0.1] text-white shadow-[inset_0_0_0_1px_rgba(255,255,255,.09)]"
            : "text-white/42 hover:bg-white/[0.045] hover:text-white/78"
        }`}
      >
        <Sparkles size={13} strokeWidth={1.8} />
        探索精选
      </button>
    </div>
  );
}
