import { Minus, Square, X } from "lucide-react";
import type { AccountMetadata, AccountSessionStatus } from "../types";
import { AccountAvatar } from "./AccountAvatar";
import { Logo } from "./Logo";

interface TitleBarProps {
  onNotify: (message: string) => void;
  account: AccountMetadata | null;
  accountStatus: AccountSessionStatus | undefined;
  onAccountClick: () => void;
}

function isTauriRuntime() {
  return "__TAURI_INTERNALS__" in window;
}

async function withAppWindow(action: "minimize" | "toggleMaximize" | "close") {
  if (!isTauriRuntime()) return false;

  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const appWindow = getCurrentWindow();
    if (action === "minimize") await appWindow.minimize();
    if (action === "toggleMaximize") await appWindow.toggleMaximize();
    if (action === "close") await appWindow.close();
    return true;
  } catch {
    return false;
  }
}

export function TitleBar({
  onNotify,
  account,
  accountStatus,
  onAccountClick,
}: TitleBarProps) {
  async function runWindowAction(action: "minimize" | "toggleMaximize" | "close") {
    const handled = await withAppWindow(action);
    if (!handled) onNotify("窗口控制仅在桌面程序中生效");
  }

  const authenticated = Boolean(account && accountStatus === "authenticated");
  const restoring = accountStatus === "restoring";
  const needsAttention =
    Boolean(account) &&
    (accountStatus === "needs_reauth" || accountStatus === "error");
  const accountLabel = authenticated && account
    ? account.name
    : restoring
      ? "正在恢复账号"
      : needsAttention
        ? "账号需要验证"
        : "登录 Microsoft 账号";
  const statusClass = authenticated
    ? "status-dot-success"
    : restoring
      ? "status-dot-warning"
      : needsAttention
        ? "status-dot-danger"
        : "";

  return (
    <header
      className="titlebar relative z-50 flex h-10 shrink-0 items-center justify-between pl-3 select-none"
      data-tauri-drag-region
    >
      <div data-tauri-drag-region>
        <Logo compact />
      </div>

      <div className="flex h-full items-center gap-1">
        <button
          type="button"
          onClick={onAccountClick}
          aria-label={`${accountLabel}，打开账号设置`}
          className="mr-1 hidden h-8 max-w-[220px] items-center gap-2 rounded-md px-2.5 text-xs font-medium text-secondary hover:bg-[var(--hover)] hover:text-primary md:flex"
        >
          {authenticated || restoring || needsAttention ? (
            <AccountAvatar account={account} className="size-5 rounded-full" />
          ) : (
            <span className={`status-dot ${statusClass}`} />
          )}
          <span className="truncate">{accountLabel}</span>
          <span className={`status-dot ${statusClass}`} />
        </button>

        <button
          type="button"
          aria-label="最小化窗口"
          onClick={() => void runWindowAction("minimize")}
          className="grid h-10 w-11 place-items-center text-secondary hover:bg-[var(--hover)] hover:text-primary"
        >
          <Minus size={15} strokeWidth={1.7} />
        </button>
        <button
          type="button"
          aria-label="最大化或还原窗口"
          onClick={() => void runWindowAction("toggleMaximize")}
          className="grid h-10 w-11 place-items-center text-secondary hover:bg-[var(--hover)] hover:text-primary"
        >
          <Square size={12} strokeWidth={1.6} />
        </button>
        <button
          type="button"
          aria-label="关闭窗口"
          onClick={() => void runWindowAction("close")}
          className="grid h-10 w-11 place-items-center text-secondary hover:bg-[var(--danger)] hover:text-white"
        >
          <X size={15} strokeWidth={1.7} />
        </button>
      </div>
    </header>
  );
}
