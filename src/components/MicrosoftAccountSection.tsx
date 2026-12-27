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
  X,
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
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="logout-account-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭退出账号确认窗口"
        className="absolute inset-0 cursor-default"
        onClick={() => !busy && onClose()}
      />
      <div className="modal-panel launch-dialog-enter relative z-10 flex max-h-[calc(100vh-48px)] w-full max-w-[460px] flex-col">
        <div className="modal-header shrink-0">
          <div>
            <h2
              id="logout-account-title"
              className="text-[22px] leading-tight font-semibold text-primary"
            >
              退出「{account.name}」？
            </h2>
            <p className="subtitle mt-2">
              将从此设备移除该账号的 Refresh Token 与账号元数据，下次使用需重新登录。
            </p>
          </div>
          <button
            type="button"
            aria-label="关闭退出账号确认窗口"
            onClick={() => !busy && onClose()}
            className="icon-button"
          >
            <X size={16} />
          </button>
        </div>

        <div className="modal-body min-h-0 flex-1">
          <div className="flex items-center gap-3 rounded-[var(--radius-medium)] border border-danger bg-sunken p-3">
            <LogOut size={18} className="shrink-0 text-danger" />
            <AccountAvatar account={account} className="size-10" />
            <div className="min-w-0">
              <strong className="block truncate text-[13px] font-semibold text-primary">
                {account.name}
              </strong>
              <span className="font-code mt-0.5 block truncate text-xs text-secondary">
                {formatMinecraftUuid(account.uuid)}
              </span>
            </div>
          </div>
          <p className="field-help">
            不会删除 Minecraft 正版档案、游戏实例或已下载的版本文件。
          </p>
          {error && (
            <div
              role="alert"
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-surface px-3 py-2.5 text-[13px] leading-5 text-danger"
            >
              <AlertTriangle size={14} className="mt-0.5 shrink-0" />
              <span className="break-words">{error}</span>
            </div>
          )}
        </div>

        <div className="modal-footer shrink-0">
          <button
            type="button"
            autoFocus
            onClick={onClose}
            disabled={busy}
            className="button"
          >
            取消
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            className="button button-danger min-w-[104px]"
          >
            {busy ? (
              <LoaderCircle size={14} className="animate-spin" />
            ) : (
              <LogOut size={14} />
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
      onNotify("切换账号失败", message);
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
        className="card view-enter mt-5 p-5"
      >
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <span className="empty-state-icon size-10 shrink-0">
              <ShieldCheck size={18} strokeWidth={1.8} />
            </span>
            <div>
              <h2
                id="microsoft-account-heading"
                className="section-title"
              >
                Microsoft 正版账号
              </h2>
              <p className="subtitle mt-1 max-w-[620px]">
                通过 Microsoft 官方页面完成 Xbox Live、XSTS 与 Minecraft Services
                验证；LUMEN 不处理密码。
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <span className="badge">
              <Globe2 size={12} />
              OAuth · PKCE
            </span>
            <button
              type="button"
              onClick={openLogin}
              disabled={accountLoading || restoring}
              className="button button-primary"
            >
              {authenticated ? <UserPlus size={14} /> : <LogIn size={14} />}
              {headerActionLabel}
            </button>
          </div>
        </div>

        <div className="mt-5">
          {accountLoading || !accountState ? (
            <div className="flex items-center gap-3 border-y border-border py-4 text-[13px] text-secondary">
              <LoaderCircle size={16} className="animate-spin" />
              正在读取 Microsoft 账号状态…
            </div>
          ) : restoring ? (
            <div className="flex items-center gap-4 rounded-[var(--radius-medium)] border border-border bg-sunken px-4 py-4">
              <span className="empty-state-icon size-10">
                <LoaderCircle size={18} className="animate-spin" />
              </span>
              <div className="min-w-0 flex-1">
                <strong className="block text-[14px] font-semibold text-primary">
                  正在恢复 Microsoft 登录状态
                </strong>
                <span className="meta mt-1 block">
                  正在读取 Windows 凭据管理器中保存的会话并验证 Minecraft 档案。
                </span>
              </div>
              {activeAccount && (
                <AccountAvatar account={activeAccount} className="size-10" />
              )}
            </div>
          ) : authenticated && activeAccount ? (
            <div className="rounded-[var(--radius-medium)] border border-border bg-sunken p-4">
              <div className="flex flex-wrap items-center gap-4">
                <AccountAvatar account={activeAccount} className="size-14" />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong className="text-[18px] leading-tight font-semibold text-primary">
                      {activeAccount.name}
                    </strong>
                    <span className="badge badge-success">
                      <BadgeCheck size={12} />
                      Minecraft 正版已验证
                    </span>
                  </div>
                  <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1">
                    <span className="font-code text-xs text-secondary">
                      UUID · {formatMinecraftUuid(activeAccount.uuid)}
                    </span>
                    <span className="meta">
                      档案更新于 {formatDateTime(activeAccount.lastProfileAt)}
                    </span>
                  </div>
                  <div className="mt-3 flex flex-wrap items-center gap-1.5">
                    {["Microsoft OAuth", "Xbox Live", "XSTS", "Minecraft Services"].map(
                      (label) => (
                        <span key={label} className="badge">
                          <Check size={11} className="text-success" />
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
                    className="button"
                  >
                    {busyAction === "refresh" ? (
                      <LoaderCircle size={14} className="animate-spin" />
                    ) : (
                      <RefreshCw size={14} />
                    )}
                    刷新档案
                  </button>
                  <button
                    type="button"
                    aria-label={`退出账号 ${activeAccount.name}`}
                    title="退出账号"
                    onClick={() => {
                      setLogoutError(null);
                      setLogoutTarget(activeAccount);
                    }}
                    className="icon-button hover:text-danger"
                  >
                    <LogOut size={15} />
                  </button>
                </div>
              </div>
            </div>
          ) : activeAccount &&
            (accountState.sessionStatus === "needs_reauth" ||
              accountState.sessionStatus === "error") ? (
            <div className="rounded-[var(--radius-medium)] border border-danger bg-sunken p-4">
              <div className="flex flex-wrap items-center gap-4">
                <AccountAvatar account={activeAccount} className="size-12" />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong className="text-[14px] font-semibold text-primary">
                      {activeAccount.name}
                    </strong>
                    <span className="badge badge-danger">
                      <AlertTriangle size={11} />
                      {accountState.sessionStatus === "needs_reauth"
                        ? "需要重新登录"
                        : "验证失败"}
                    </span>
                  </div>
                  <span className="font-code mt-1 block text-xs text-secondary">
                    {formatMinecraftUuid(activeAccount.uuid)}
                  </span>
                  <p className="field-error">
                    {accountState.lastError ?? "无法使用保存的凭据恢复登录状态"}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void refreshSession()}
                    disabled={Boolean(busyAction)}
                    className="button"
                  >
                    {busyAction === "refresh" ? (
                      <LoaderCircle size={14} className="animate-spin" />
                    ) : (
                      <RefreshCw size={14} />
                    )}
                    重试恢复
                  </button>
                  <button
                    type="button"
                    onClick={openLogin}
                    className="button button-primary"
                  >
                    <LogIn size={14} />
                    重新登录
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-center justify-between gap-4 rounded-[var(--radius-medium)] border border-border px-4 py-4">
              <div className="flex items-center gap-3">
                <span className="empty-state-icon size-10 shrink-0">
                  <UserRound size={18} strokeWidth={1.8} />
                </span>
                <div>
                  <strong className="block text-[14px] font-semibold text-primary">
                    尚未登录 Microsoft 账号
                  </strong>
                  <span className="meta mt-1 block">
                    在系统浏览器中完成官方授权，返回后自动保存正版档案。
                  </span>
                </div>
              </div>
              <button
                type="button"
                onClick={openLogin}
                className="button button-primary"
              >
                <LogIn size={14} />
                登录 Microsoft 账号
              </button>
            </div>
          )}

          {accounts.length > 1 ||
          (!authenticated && accounts.length > 0) ? (
            <div className="mt-4 border-t border-border pt-4">
              <h3 className="text-[13px] font-semibold text-secondary">
                已保存的账号 · {accounts.length}
              </h3>
              <div className="mt-2 grid gap-2">
                {accounts.map((account) => {
                  const isActive = account.id === accountState?.activeAccountId;
                  const switching = busyAction === `switch:${account.id}`;
                  return (
                    <div
                      key={account.id}
                      className={`flex items-center gap-3 rounded-[var(--radius-small)] border px-3 py-2.5 ${
                        isActive && authenticated
                          ? "border-border bg-sunken"
                          : "border-border"
                      }`}
                    >
                      <AccountAvatar account={account} className="size-9" />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <strong className="truncate text-[13px] font-semibold text-primary">
                            {account.name}
                          </strong>
                          {isActive && authenticated && (
                            <span className="badge badge-success">当前账号</span>
                          )}
                        </div>
                        <span className="font-code mt-0.5 block truncate text-xs text-secondary">
                          {formatMinecraftUuid(account.uuid)}
                        </span>
                      </div>
                      {!(isActive && authenticated) && (
                        <button
                          type="button"
                          onClick={() => void switchAccount(account)}
                          disabled={Boolean(busyAction) || restoring}
                          className="button min-h-8 px-3 text-xs"
                        >
                          {switching ? (
                            <LoaderCircle size={12} className="animate-spin" />
                          ) : (
                            <LogIn size={12} />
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
                        className="icon-button size-8 hover:text-danger"
                      >
                        <LogOut size={13} />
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
              className="mt-3 flex items-start gap-2 rounded-[var(--radius-small)] border border-danger bg-sunken px-3.5 py-2.5 text-[13px] leading-5 text-danger"
            >
              <AlertTriangle size={14} className="mt-0.5 shrink-0" />
              <span className="min-w-0 break-words">{actionError}</span>
            </div>
          )}
        </div>

        <div className="mt-4 flex items-center gap-2 border-t border-border pt-3 text-xs text-secondary">
          <ShieldCheck size={13} className="shrink-0" />
          Refresh Token 由 Windows 凭据管理器保护，配置文件仅保存公开账号元数据。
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
