import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  InstallJobSnapshot,
  InstallResult,
  VanillaInstanceState,
  VanillaManifest,
} from "../types";

export function getVanillaManifest(refresh = false) {
  return invoke<VanillaManifest>("get_vanilla_manifest", { refresh });
}

export function getVanillaInstallState(instanceId: string) {
  return invoke<VanillaInstanceState>("get_vanilla_install_state", {
    instanceId,
  });
}

export function installVanillaVersion(instanceId: string, versionId: string) {
  return invoke<InstallResult>("install_vanilla_version", {
    instanceId,
    versionId,
  });
}

export function cancelVanillaInstall() {
  return invoke<boolean>("cancel_vanilla_install");
}

export function subscribeVanillaProgress(
  handler: (snapshot: InstallJobSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<InstallJobSnapshot>("vanilla-install-progress", (event) => {
    handler(event.payload);
  });
}
