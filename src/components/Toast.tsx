import { CheckCircle2 } from "lucide-react";
import type { ToastMessage } from "../types";

export function Toast({ toast }: { toast: ToastMessage | null }) {
  if (!toast) return null;

  return (
    <div
      key={toast.id}
      role="status"
      aria-live="polite"
      className="toast-enter pointer-events-none fixed top-[60px] left-1/2 z-[90] flex -translate-x-1/2 items-center gap-3 rounded-2xl border border-white/12 bg-[#0b1714]/88 px-4 py-3 shadow-[0_22px_70px_rgba(0,0,0,.45)] backdrop-blur-2xl"
    >
      <span className="grid size-8 shrink-0 place-items-center rounded-xl bg-[#a8f57a]/12 text-[#c9ff92]">
        <CheckCircle2 size={17} strokeWidth={2} />
      </span>
      <span>
        <span className="block text-[12px] font-semibold text-white/94">{toast.message}</span>
        {toast.detail && (
          <span className="mt-0.5 block text-[10px] text-white/48">{toast.detail}</span>
        )}
      </span>
    </div>
  );
}
