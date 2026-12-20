import type { AccountMetadata, AccountSessionStatus, AccountState } from "./types";

export function formatMinecraftUuid(uuid: string) {
  const normalized = uuid.replace(/-/g, "").toLowerCase();
  if (!/^[0-9a-f]{32}$/.test(normalized)) return uuid;
  return [
    normalized.slice(0, 8),
    normalized.slice(8, 12),
    normalized.slice(12, 16),
    normalized.slice(16, 20),
    normalized.slice(20),
  ].join("-");
}

export function shortMinecraftUuid(uuid: string) {
  const normalized = uuid.replace(/-/g, "").toLowerCase();
  if (!/^[0-9a-f]{32}$/.test(normalized)) return uuid.slice(0, 12);
  return `${normalized.slice(0, 8)}…${normalized.slice(-4)}`;
}

export function activeAccountOf(
  state: AccountState | null,
): AccountMetadata | null {
  if (!state?.activeAccountId) return null;
  return state.accounts.find((account) => account.id === state.activeAccountId) ?? null;
}

export function isAuthenticatedAccount(
  account: AccountMetadata | null,
  status: AccountSessionStatus | undefined,
) {
  return Boolean(account && status === "authenticated");
}

export function accountStatusLabel(status: AccountSessionStatus | undefined) {
  switch (status) {
    case "authenticated":
      return "正版档案已验证";
    case "restoring":
      return "正在恢复登录状态";
    case "needs_reauth":
      return "需要重新登录";
    case "error":
      return "账号验证失败";
    default:
      return "未登录";
  }
}
