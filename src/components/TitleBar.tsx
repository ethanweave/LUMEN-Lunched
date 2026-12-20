import { Minus, Square, X } from "lucide-react";
import { shortMinecraftUuid } from "../accountPresentation";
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
  if (!isTauriRuntime()) {
    return false;
  }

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
    if (!handled) {
      onNotify("窗口控制仅在桌面程序中生效");
    }
  }

  const authenticated = Boolean(account && accountStatus === "authenticated");
  const restoring = accountStatus === "restoring";
  const needsAttention =
    Boolean(account) &&
    (accountStatus === "needs_reauth" || accountStatus === "error");
  const accountTitle = authenticated && account
    ? account.name
    : restoring
      ? "正在恢复账号"
      : needsAttention && account
        ? account.name
        : "Microsoft 账号";
  const accountDetail = authenticated && account
    ? `已验证 · ${shortMinecraftUuid(account.uuid)}`
    : restoring
      ? "验证 Refresh Token…"
      : needsAttention
        ? "需要重新登录"
        : "未登录 · 点击连接";

  return (
    <header
      className="titlebar relative z-50 flex h-12 shrink-0 items-center justify-between px-4 select-none"
      data-tauri-drag-region
    >
      <div className="flex items-center gap-4" data-tauri-drag-region>
        <div className="ml-1" data-tauri-drag-region>
          <Logo />
        </div>
        <span className="hidden h-4 w-px bg-white/12 sm:block" />
        <span className="hidden text-[10px] font-semibold tracking-[0.18em] text-white/38 xl:block">
          MODPACK EDITION
        </span>
      </div>

      <div
        className="pointer-events-none absolute left-1/2 flex -translate-x-1/2 items-center gap-2 text-[11px] font-medium text-white/42"
        data-tauri-drag-region
      >
        <span className="size-1.5 rounded-full bg-[#a8f57a] shadow-[0_0_12px_#a8f57a]" />
        本地世界已就绪
      </div>

      <div className="flex items-center gap-1.5">
        <button
          type="button"
          onClick={onAccountClick}
          aria-label={`Microsoft 账号：${accountTitle}，打开账号设置`}
          className="group mr-2 hidden items-center gap-2.5 rounded-full border border-white/10 bg-black/18 py-1.5 pr-3.5 pl-1.5 text-left backdrop-blur-xl transition hover:border-white/18 hover:bg-black/28 md:flex"
        >
          <AccountAvatar account={account} className="size-7 rounded-full" />
          <span className="min-w-0">
            <span className="flex items-center gap-1.5 text-[11px] leading-none font-semibold text-white/88">
              <span className="max-w-[120px] truncate">{accountTitle}</span>
              <span
                className={`size-1.5 rounded-full ${
                  authenticated
                    ? "bg-[#b8ff80] shadow-[0_0_8px_rgba(184,255,128,.8)]"
                    : restoring
                      ? "animate-pulse bg-[#8ee9ff]"
                      : needsAttention
                        ? "bg-[#ffbc7c]"
                        : "bg-white/24"
                }`}
              />
            </span>
            <span className="mt-1 block max-w-[150px] truncate text-[8px] leading-none text-white/38">
              {accountDetail}
            </span>
          </span>
        </button>

        <div className="flex items-center rounded-xl border border-white/[0.07] bg-black/16 p-1 backdrop-blur-xl">
          <button
            type="button"
            aria-label="最小化窗口"
            onClick={() => void runWindowAction("minimize")}
            className="grid size-8 place-items-center rounded-lg text-white/52 transition hover:bg-white/10 hover:text-white"
          >
            <Minus size={15} strokeWidth={1.8} />
          </button>
          <button
            type="button"
            aria-label="最大化或还原窗口"
            onClick={() => void runWindowAction("toggleMaximize")}
            className="grid size-8 place-items-center rounded-lg text-white/52 transition hover:bg-white/10 hover:text-white"
          >
            <Square size={12} strokeWidth={1.8} />
          </button>
          <button
            type="button"
            aria-label="关闭窗口"
            onClick={() => void runWindowAction("close")}
            className="grid size-8 place-items-center rounded-lg text-white/52 transition hover:bg-[#e65b58]/85 hover:text-white"
          >
            <X size={15} strokeWidth={1.8} />
          </button>
        </div>
      </div>
    </header>
  );
}
