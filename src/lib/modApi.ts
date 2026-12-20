import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  FabricInstallResult,
  FabricInstallSnapshot,
  FabricLoaderSummary,
  InstalledMod,
  ModInstallPlan,
  ModInstallResult,
  ModInstallSnapshot,
  ModLoaderState,
  ModProject,
  ModSearchResult,
  ModVersion,
} from "../types";

export const FABRIC_PROGRESS_EVENT = "fabric-install-progress";
export const FORGE_PROGRESS_EVENT = "forge-install-progress";
export const MOD_INSTALL_PROGRESS_EVENT = "mod-install-progress";

export function listFabricLoaders(minecraftVersion: string) {
  return invoke<FabricLoaderSummary[]>("list_fabric_loaders", {
    minecraftVersion,
  });
}

export function listQuiltLoaders(minecraftVersion: string) {
  return invoke<FabricLoaderSummary[]>("list_quilt_loaders", {
    minecraftVersion,
  });
}

export function listForgeLoaders(minecraftVersion: string) {
  return invoke<FabricLoaderSummary[]>("list_forge_loaders", {
    minecraftVersion,
  });
}

export function installFabricLoader(
  instanceId: string,
  loaderVersion?: string | null,
) {
  return invoke<FabricInstallResult>("install_fabric_loader", {
    instanceId,
    loaderVersion: loaderVersion?.trim() || null,
  });
}

export function installForgeLoader(
  instanceId: string,
  loaderVersion?: string | null,
) {
  return invoke<FabricInstallResult>("install_forge_loader", {
    instanceId,
    loaderVersion: loaderVersion?.trim() || null,
  });
}

export function getModLoaderState(instanceId: string) {
  return invoke<ModLoaderState>("get_mod_loader_state", { instanceId });
}

export function subscribeFabricInstallProgress(
  handler: (snapshot: FabricInstallSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<FabricInstallSnapshot>(FABRIC_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}

export function subscribeForgeInstallProgress(
  handler: (snapshot: FabricInstallSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<FabricInstallSnapshot>(FORGE_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}

export function searchModrinthMods(
  instanceId: string,
  query: string,
  offset = 0,
  limit = 12,
) {
  return invoke<ModSearchResult>("search_modrinth_mods", {
    instanceId,
    query,
    offset,
    limit,
  });
}

export function getModrinthProject(projectId: string) {
  return invoke<ModProject>("get_modrinth_project", { projectId });
}

export function getModrinthVersions(instanceId: string, projectId: string) {
  return invoke<ModVersion[]>("get_modrinth_versions", {
    instanceId,
    projectId,
  });
}

export function listInstalledMods(instanceId: string) {
  return invoke<InstalledMod[]>("list_installed_mods", { instanceId });
}

export function planModrinthInstall(instanceId: string, versionId: string) {
  return invoke<ModInstallPlan>("plan_modrinth_install", {
    instanceId,
    versionId,
  });
}

export function installModrinthVersion(instanceId: string, versionId: string) {
  return invoke<ModInstallResult>("install_modrinth_version", {
    instanceId,
    versionId,
  });
}

export function setModEnabled(
  instanceId: string,
  projectId: string,
  enabled: boolean,
) {
  return invoke<InstalledMod[]>("set_mod_enabled", {
    instanceId,
    projectId,
    enabled,
  });
}

export function deleteInstalledMod(instanceId: string, projectId: string) {
  return invoke<InstalledMod[]>("delete_installed_mod", {
    instanceId,
    projectId,
  });
}

export function subscribeModInstallProgress(
  handler: (snapshot: ModInstallSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<ModInstallSnapshot>(MOD_INSTALL_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}
