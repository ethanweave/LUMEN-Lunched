import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AccountState,
  BrowserLoginSession,
  DeviceLoginSession,
  MicrosoftAuthProgress,
  OAuthConfigState,
} from "../types";

export function getAccountState() {
  return invoke<AccountState>("get_account_state");
}

export function restoreMicrosoftSession(force = false) {
  return invoke<AccountState>("restore_microsoft_session", { force });
}

export function getMicrosoftOAuthConfig() {
  return invoke<OAuthConfigState>("get_microsoft_oauth_config");
}

export function setMicrosoftClientId(clientId: string) {
  return invoke<OAuthConfigState>("set_microsoft_client_id", { clientId });
}

export function startMicrosoftDeviceLogin() {
  return invoke<DeviceLoginSession>("start_microsoft_device_login");
}

export function startMicrosoftBrowserLogin() {
  return invoke<BrowserLoginSession>("start_microsoft_browser_login");
}

export function completeMicrosoftBrowserLogin(flowId: string) {
  return invoke<AccountState>("complete_microsoft_browser_login", { flowId });
}

export function completeMicrosoftDeviceLogin(flowId: string) {
  return invoke<AccountState>("complete_microsoft_device_login", { flowId });
}

export function cancelMicrosoftDeviceLogin(flowId: string) {
  return invoke<boolean>("cancel_microsoft_device_login", { flowId });
}

export function openMicrosoftLoginPage(flowId: string) {
  return invoke<void>("open_microsoft_login_page", { flowId });
}

export function switchMicrosoftAccount(accountId: string) {
  return invoke<AccountState>("switch_microsoft_account", { accountId });
}

export function logoutMicrosoftAccount(accountId: string) {
  return invoke<AccountState>("logout_microsoft_account", { accountId });
}

export function subscribeMicrosoftAuthProgress(
  handler: (progress: MicrosoftAuthProgress) => void,
): Promise<UnlistenFn> {
  return listen<MicrosoftAuthProgress>("microsoft-auth-progress", (event) => {
    handler(event.payload);
  });
}
