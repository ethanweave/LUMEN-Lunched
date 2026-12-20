import {
  AlertTriangle,
  BadgeCheck,
  Check,
  Globe2,
  LoaderCircle,
  LogIn,
  LogOut,
  RefreshCw,
  ShieldCheck,
  UserPlus,
  UserRound,
} from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  activeAccountOf,
  formatMinecraftUuid,
  isAuthenticatedAccount,
} from "../accountPresentation";
import { formatDateTime } from "../instancePresentation";
import {
  logoutMicrosoftAccount,
  restoreMicrosoftSession,
  switchMicrosoftAccount,
} from "../lib/accountApi";
import { getErrorMessage } from "../lib/instanceApi";
import type { AccountMetadata, AccountState } from "../types";
import { AccountAvatar } from "./AccountAvatar";
import { MicrosoftLoginDialog } from "./MicrosoftLoginDialog";

interface MicrosoftAccountSectionProps {
  accountState: AccountState | null;
  accountLoading: boolean;
  onAccountStateChange: (state: AccountState) => void;
  onNotify: (message: string, detail?: string) => void;
}

function LogoutAccountDialog({
  account,
  busy,
  error,
  onClose,
  onConfirm,
}: {
  account: AccountMetadata;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onConfirm: () => void;
}) {
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [busy, onClose]);

  return createPortal(
    <div
      className="launch-overlay fixed inset-0 z-[88] grid place-items-center px-5"
      role="dialog"
      aria-modal="true"
      aria-labelledby="logout-account-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭退出账号确认窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/78 backdrop-blur-[12px]"
        onClick={() => !busy && onClose()}
      />
      <div className="launch-dialog-enter relative w-full max-w-[460px] overflow-hidden rounded-[28px] border border-white/12 bg-[#0b1513]/96 shadow-[0_40px_130px_rgba(0,0,0,.72),inset_0_1px_0_rgba(255,255,255,.09)] backdrop-blur-[32px]">
        <div className="relative px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-20 -right-16 size-56 rounded-full bg-[#ff7868]/9 blur-[70px]" />
          <span className="relative grid size-12 place-items-center rounded-[17px] border border-[#ff9788]/18 bg-[#ff7c6b]/10 text-[#ffb0a4]">
            <LogOut size={20} strokeWidth={1.8} />
          </span>
          <h2
            id="logout-account-title"
            className="relative mt-4 text-[22px] leading-tight font-semibold tracking-[-0.03em] text-white"
          >
            退出「{account.name}」？
          </h2>
          <p className="relative mt-2 text-[10px] leading-5 text-white/46">
            将从此设备移除该账号的 Refresh Token 与账号元数据。下次使用此账号时，需要重新完成
              Microsoft 登录验证。
          </p>
          <div className="relative mt-4 flex items-center gap-3 rounded-[17px] border border-white/[0.07] bg-white/[0.028] p-3">
            <AccountAvatar account={account} className="size-10 rounded-[12px]" />
            <div className="min-w-0">
              <strong className="block truncate text-[11px] font-semibold text-white/88">
                {account.name}
              </strong>
              <span className="mt-0.5 block truncate font-mono text-[8px] text-white/34">
                {formatMinecraftUuid(account.uuid)}
              </span>
            </div>
          </div>
          <p className="relative mt-3 text-[9px] leading-4 text-white/30">
            不会删除 Minecraft 正版档案、游戏实例或已下载的版本文件。
          </p>
          {error && (
            <div
              role="alert"
              className="relative mt-3 flex items-start gap-2 rounded-[13px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="break-words">{error}</span>
            </div>
          )}
        </div>
        <div className="flex items-center justify-end gap-2.5 border-t border-white/[0.07] bg-black/15 px-6 py-4">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={busy}
            className="h-10 rounded-[14px] border border-white/10 bg-white/[0.035] px-5 text-[10px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white disabled:opacity-40"
          >
            取消
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            className="flex h-10 min-w-[104px] items-center justify-center gap-2 rounded-[14px] bg-[#f08375] px-4 text-[10px] font-bold text-[#230d0a] transition hover:bg-[#ff9b8e] disabled:cursor-wait disabled:opacity-60"
          >
            {busy ? (
              <LoaderCircle size={14} className="animate-spin" />
            ) : (
              <LogOut size={13} />
            )}
            {busy ? "正在退出…" : "退出账号"}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

export function MicrosoftAccountSection({
  accountState,
  accountLoading,
  onAccountStateChange,
  onNotify,
}: MicrosoftAccountSectionProps) {
  const [loginOpen, setLoginOpen] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [logoutTarget, setLogoutTarget] = useState<AccountMetadata | null>(null);
  const [logoutBusy, setLogoutBusy] = useState(false);
  const [logoutError, setLogoutError] = useState<string | null>(null);

  const activeAccount = activeAccountOf(accountState);
  const authenticated = isAuthenticatedAccount(
    activeAccount,
    accountState?.sessionStatus,
  );
  const restoring = accountState?.sessionStatus === "restoring";
  const accounts = accountState?.accounts ?? [];

  function openLogin() {
    setLoginOpen(true);
  }

  function handleAuthenticated(state: AccountState, account: AccountMetadata) {
    onAccountStateChange(state);
    setLoginOpen(false);
    setActionError(null);
    onNotify(
      `已登录 Microsoft 账号「${account.name}」`,
      `Minecraft 正版档案已验证 · ${formatMinecraftUuid(account.uuid)}`,
    );
  }

  async function refreshSession() {
    if (busyAction) return;
    setBusyAction("refresh");
    setActionError(null);
    try {
      const nextState = await restoreMicrosoftSession(true);
      onAccountStateChange(nextState);
      if (nextState.sessionStatus === "authenticated") {
        onNotify("账号状态已刷新", "Microsoft、Xbox 与 Minecraft 档案均已重新验证");
      } else {
        onNotify("账号需要重新验证", nextState.lastError ?? "请重新登录 Microsoft 账号");
      }
    } catch (error) {
      const message = getErrorMessage(error);
      setActionError(message);
      onNotify("刷新账号失败", message);
    } finally {
      setBusyAction(null);
    }
  }

  async function switchAccount(account: AccountMetadata) {
    if (busyAction) return;
    setBusyAction(`switch:${account.id}`);
    setActionError(null);
    try {
      const nextState = await switchMicrosoftAccount(account.id);
      onAccountStateChange(nextState);
      onNotify(
        `已切换到「${account.name}」`,
        "已使用安全保存的 Refresh Token 重新验证正版档案",
      );
    } catch (error) {
      const message = getErrorMessage(error);
      setActionError(message);
      onNotify(`切换账号失败`, message);
    } finally {
      setBusyAction(null);
    }
  }

  async function confirmLogout() {
    if (!logoutTarget || logoutBusy) return;
    setLogoutBusy(true);
    setLogoutError(null);
    try {
      const removedId = logoutTarget.id;
      const removedName = logoutTarget.name;
      const nextState = await logoutMicrosoftAccount(removedId);
      onAccountStateChange(nextState);
      setLogoutTarget(null);
      onNotify(
        `已退出账号「${removedName}」`,
        accountState?.activeAccountId === removedId
          ? "Refresh Token 与本地账号记录已安全移除"
          : "该账号凭据已从此设备移除",
      );
    } catch (error) {
      setLogoutError(getErrorMessage(error));
    } finally {
      setLogoutBusy(false);
    }
  }

  const headerActionLabel = authenticated
    ? "添加其他账号"
    : activeAccount
      ? "重新登录"
      : accounts.length > 0
        ? "登录其他账号"
        : "登录 Microsoft 账号";

  return (
    <>
      <section
        aria-labelledby="microsoft-account-heading"
        className="settings-card view-enter mt-6 rounded-[25px] border border-white/10 bg-[#07120f]/72 p-4 shadow-[0_24px_70px_rgba(0,0,0,.27)] backdrop-blur-2xl"
      >
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3.5">
            <span className="grid size-11 shrink-0 place-items-center rounded-[15px] border border-[#c8ff96]/16 bg-[#a8f57a]/8 text-[#cfffa0]">
              <ShieldCheck size={20} strokeWidth={1.7} />
            </span>
            <div>
              <span className="text-[9px] font-bold tracking-[0.17em] text-[#c5fb95]/68">
                MICROSOFT ACCOUNT / XBOX → MINECRAFT
              </span>
              <h3
                id="microsoft-account-heading"
                className="mt-1 text-[14px] font-semibold tracking-[-0.015em] text-white/92"
              >
                Microsoft 正版账号
              </h3>
              <p className="mt-1 max-w-[610px] text-[9px] leading-4 text-white/36">
                使用 Microsoft 官方网页登录完成 Xbox Live、XSTS 与 Minecraft Services
                验证；必要时可切换设备代码登录，LUMEN 不处理密码。
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/14 bg-[#a8f57a]/7 px-2.5 py-1.5 text-[8px] font-semibold text-[#ceff9d]/78">
              <Globe2 size={10} />
              OAuth · PKCE
            </span>
            <button
              type="button"
              onClick={openLogin}
              disabled={accountLoading || restoring}
              className="flex h-9 items-center gap-2 rounded-[12px] bg-[#b8ff80] px-3.5 text-[9px] font-bold text-[#0a1b13] shadow-[0_8px_22px_rgba(150,240,110,.14)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-45"
            >
              {authenticated ? <UserPlus size={13} /> : <LogIn size={13} />}
              {headerActionLabel}
            </button>
          </div>
        </div>

        <div className="mt-4">
          {accountLoading || !accountState ? (
            <div className="flex items-center gap-3 rounded-[18px] border border-white/[0.065] bg-white/[0.025] px-4 py-4 text-[10px] text-white/40">
              <LoaderCircle size={15} className="animate-spin text-[#c9ff99]" />
              正在读取本地 Microsoft 账号状态…
            </div>
          ) : restoring ? (
            <div className="flex items-center gap-4 rounded-[18px] border border-[#b8ff80]/12 bg-[#a8f57a]/[0.035] px-4 py-4">
              <span className="relative grid size-11 place-items-center rounded-[15px] border border-white/10 bg-black/20 text-[#cfff9e]">
                <LoaderCircle size={19} className="animate-spin" />
              </span>
              <div className="min-w-0 flex-1">
                <strong className="block text-[12px] font-semibold text-white/88">
                  正在恢复 Microsoft 登录状态
                </strong>
                <span className="mt-1 block text-[9px] leading-4 text-white/38">
                  正在从 Windows 凭据管理器读取 Refresh Token，并重新验证 Microsoft、Xbox
                  与 Minecraft 档案…
                </span>
              </div>
              {activeAccount && (
                <AccountAvatar account={activeAccount} className="size-10 rounded-[12px]" />
              )}
            </div>
          ) : authenticated && activeAccount ? (
            <div className="rounded-[19px] border border-[#c5ff91]/14 bg-gradient-to-r from-[#a8f57a]/[0.055] to-[#54d5a8]/[0.025] p-3.5">
              <div className="flex flex-wrap items-center gap-4">
                <AccountAvatar
                  account={activeAccount}
                  className="size-16 rounded-[19px] shadow-[0_14px_30px_rgba(0,0,0,.26),inset_0_0_0_1px_rgba(255,255,255,.25)]"
                />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong className="text-[18px] leading-none font-semibold tracking-[-0.025em] text-white">
                      {activeAccount.name}
                    </strong>
                    <span className="flex items-center gap-1 rounded-full border border-[#c5ff91]/18 bg-[#a8f57a]/8 px-2.5 py-1 text-[8px] font-semibold text-[#d4ffa7]">
                      <BadgeCheck size={11} />
                      Minecraft 正版已验证
                    </span>
                  </div>
                  <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[9px] text-white/40">
                    <span className="font-mono text-white/52">
                      UUID · {formatMinecraftUuid(activeAccount.uuid)}
                    </span>
                    <span className="size-0.5 rounded-full bg-white/20" />
                    <span>档案更新于 {formatDateTime(activeAccount.lastProfileAt)}</span>
                  </div>
                  <div className="mt-3 flex flex-wrap items-center gap-1.5">
                    {["Microsoft OAuth", "Xbox Live", "XSTS", "Minecraft Services"].map(
                      (label) => (
                        <span
                          key={label}
                          className="flex items-center gap-1 rounded-full border border-white/8 bg-black/16 px-2.5 py-1 text-[8px] text-white/48"
                        >
                          <Check size={10} className="text-[#c9ff99]" strokeWidth={2.3} />
                          {label}
                        </span>
                      ),
                    )}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void refreshSession()}
                    disabled={Boolean(busyAction)}
                    className="flex h-10 items-center gap-2 rounded-[13px] border border-white/10 bg-white/[0.045] px-3.5 text-[9px] font-semibold text-white/66 transition hover:bg-white/[0.085] hover:text-white disabled:cursor-wait disabled:opacity-50"
                  >
                    {busyAction === "refresh" ? (
                      <LoaderCircle size={13} className="animate-spin" />
                    ) : (
                      <RefreshCw size={13} />
                    )}
                    刷新档案
                  </button>
                  <button
                    type="button"
                    aria-label={`退出账号 ${activeAccount.name}`}
                    onClick={() => {
                      setLogoutError(null);
                      setLogoutTarget(activeAccount);
                    }}
                    className="grid size-10 place-items-center rounded-[13px] border border-white/10 bg-white/[0.045] text-white/42 transition hover:border-[#ff9a8c]/20 hover:bg-[#f08375]/10 hover:text-[#ffbdb3]"
                  >
                    <LogOut size={14} />
                  </button>
                </div>
              </div>
            </div>
          ) : activeAccount &&
            (accountState.sessionStatus === "needs_reauth" ||
              accountState.sessionStatus === "error") ? (
            <div className="rounded-[19px] border border-[#ff9585]/15 bg-[#ff7d6c]/[0.05] p-3.5">
              <div className="flex flex-wrap items-center gap-3.5">
                <AccountAvatar account={activeAccount} className="size-12 rounded-[15px]" />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong className="text-[14px] font-semibold text-white/90">
                      {activeAccount.name}
                    </strong>
                    <span className="flex items-center gap-1 rounded-full border border-[#ff9b8c]/18 bg-[#ff7d6c]/8 px-2.5 py-1 text-[8px] font-semibold text-[#ffbdb3]">
                      <AlertTriangle size={10} />
                      {accountState.sessionStatus === "needs_reauth"
                        ? "需要重新登录"
                        : "验证失败"}
                    </span>
                  </div>
                  <span className="mt-1 block font-mono text-[8px] text-white/34">
                    {formatMinecraftUuid(activeAccount.uuid)}
                  </span>
                  <p className="mt-2 text-[9px] leading-4 text-[#ffc7be]/72">
                    {accountState.lastError ?? "无法使用保存的凭据恢复登录状态"}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void refreshSession()}
                    disabled={Boolean(busyAction)}
                    className="flex h-10 items-center gap-2 rounded-[13px] border border-white/10 bg-white/[0.045] px-3.5 text-[9px] font-semibold text-white/62 transition hover:bg-white/[0.085] hover:text-white disabled:opacity-50"
                  >
                    {busyAction === "refresh" ? (
                      <LoaderCircle size={13} className="animate-spin" />
                    ) : (
                      <RefreshCw size={13} />
                    )}
                    重试恢复
                  </button>
                  <button
                    type="button"
                    onClick={openLogin}
                    className="flex h-10 items-center gap-2 rounded-[13px] bg-[#b8ff80] px-3.5 text-[9px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
                  >
                    <LogIn size={13} />
                    重新登录
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-center justify-between gap-4 rounded-[18px] border border-white/[0.065] bg-black/16 px-4 py-4">
              <div className="flex items-center gap-3.5">
                <span className="grid size-11 shrink-0 place-items-center rounded-[15px] border border-white/8 bg-white/[0.04] text-white/42">
                  <UserRound size={19} strokeWidth={1.7} />
                </span>
                <div>
                  <strong className="block text-[12px] font-semibold text-white/82">
                    尚未登录 Microsoft 账号
                  </strong>
                  <span className="mt-1 block text-[9px] leading-4 text-white/36">
                    点击登录后会在系统浏览器中打开 Microsoft 官方页面，授权成功后自动返回
                    LUMEN，并在重启时恢复正版档案。
                  </span>
                </div>
              </div>
              <button
                type="button"
                onClick={openLogin}
                className="flex h-10 items-center gap-2 rounded-[13px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] transition hover:-translate-y-0.5 hover:bg-[#c9ff98]"
              >
                <LogIn size={14} />
                登录 Microsoft 账号
              </button>
            </div>
          )}

          {accounts.length > 1 ||
          (!authenticated && accounts.length > 0) ? (
            <div className="mt-3">
              <span className="px-1 text-[8px] font-bold tracking-[0.14em] text-white/28">
                SAVED ACCOUNTS · {accounts.length}
              </span>
              <div className="mt-2 grid gap-1.5">
                {accounts.map((account) => {
                  const isActive = account.id === accountState?.activeAccountId;
                  const switching = busyAction === `switch:${account.id}`;
                  return (
                    <div
                      key={account.id}
                      className={`flex items-center gap-3 rounded-[15px] border px-3 py-2.5 ${
                        isActive && authenticated
                          ? "border-[#c5ff91]/13 bg-[#a8f57a]/[0.035]"
                          : "border-white/[0.06] bg-white/[0.02]"
                      }`}
                    >
                      <AccountAvatar account={account} className="size-9 rounded-[11px]" />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <strong className="truncate text-[10px] font-semibold text-white/82">
                            {account.name}
                          </strong>
                          {isActive && authenticated && (
                            <span className="rounded-full bg-[#a8f57a]/10 px-2 py-0.5 text-[7px] font-bold text-[#d2ffa2]">
                              当前账号
                            </span>
                          )}
                        </div>
                        <span className="mt-0.5 block truncate font-mono text-[8px] text-white/30">
                          {formatMinecraftUuid(account.uuid)}
                        </span>
                      </div>
                      {!(isActive && authenticated) && (
                        <button
                          type="button"
                          onClick={() => void switchAccount(account)}
                          disabled={Boolean(busyAction) || restoring}
                          className="flex h-8 items-center gap-1.5 rounded-[10px] border border-white/9 bg-white/[0.04] px-3 text-[8px] font-semibold text-white/58 transition hover:bg-white/[0.08] hover:text-white disabled:cursor-wait disabled:opacity-45"
                        >
                          {switching ? (
                            <LoaderCircle size={11} className="animate-spin" />
                          ) : (
                            <LogIn size={11} />
                          )}
                          {switching ? "切换中…" : "切换"}
                        </button>
                      )}
                      <button
                        type="button"
                        aria-label={`退出账号 ${account.name}`}
                        title="退出并移除此账号"
                        onClick={() => {
                          setLogoutError(null);
                          setLogoutTarget(account);
                        }}
                        disabled={Boolean(busyAction) || restoring}
                        className="grid size-8 place-items-center rounded-[10px] text-white/30 transition hover:bg-[#f08375]/10 hover:text-[#ffbdb3] disabled:opacity-40"
                      >
                        <LogOut size={12} />
                      </button>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : null}

          {actionError && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[13px] border border-[#ff9585]/18 bg-[#ff7d6c]/8 px-3.5 py-2.5 text-[9px] leading-4 text-[#ffc0b6]"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{actionError}</span>
            </div>
          )}
        </div>

        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.06] px-1 pt-3">
          <span className="flex items-center gap-2 text-[8px] text-white/28">
            <ShieldCheck size={12} className="text-[#c9ff99]/70" />
            Refresh Token 由 Windows 凭据管理器保护；配置文件仅保存公开账号元数据。
          </span>
        </div>
      </section>

      {loginOpen && (
        <MicrosoftLoginDialog
          onClose={() => setLoginOpen(false)}
          onAuthenticated={handleAuthenticated}
        />
      )}

      {logoutTarget && (
        <LogoutAccountDialog
          account={logoutTarget}
          busy={logoutBusy}
          error={logoutError}
          onClose={() => {
            if (logoutBusy) return;
            setLogoutTarget(null);
            setLogoutError(null);
          }}
          onConfirm={() => void confirmLogout()}
        />
      )}
    </>
  );
}
