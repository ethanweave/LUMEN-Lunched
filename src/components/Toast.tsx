import { CircleAlert, CheckCircle2, Info } from "lucide-react";
import type { ToastMessage } from "../types";

function toastKind(toast: ToastMessage) {
  if (toast.tone) return toast.tone;
  return /失败|错误|无法|不能|不可用/.test(toast.message) ? "error" : "info";
}

export function Toast({ toast }: { toast: ToastMessage | null }) {
  if (!toast) return null;
  const kind = toastKind(toast);
  const Icon =
    kind === "error"
      ? CircleAlert
      : kind === "success"
        ? CheckCircle2
        : Info;

  return (
    <div
      key={toast.id}
      role={kind === "error" ? "alert" : "status"}
      aria-live={kind === "error" ? "assertive" : "polite"}
      className="toast toast-enter pointer-events-none fixed right-6 bottom-6 z-[90] flex max-w-[520px] items-start gap-3 px-4 py-3"
    >
      <Icon
        size={17}
        className={`mt-0.5 shrink-0 ${
          kind === "error"
            ? "text-danger"
            : kind === "success"
              ? "text-success"
              : "text-secondary"
        }`}
      />
      <span className="min-w-0">
        <span className="block text-[13px] font-semibold text-primary">
          {toast.message}
        </span>
        {toast.detail && (
          <span className="mt-0.5 block text-xs leading-5 text-secondary">
            {toast.detail}
          </span>
        )}
      </span>
    </div>
  );
}
