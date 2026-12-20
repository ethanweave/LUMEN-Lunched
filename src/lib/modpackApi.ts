import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  InstalledModpack,
  ModpackArchiveInspection,
  ModpackExportResult,
  ModpackInstallResult,
  ModpackInstallSnapshot,
  ModpackProject,
  ModpackSearchResult,
  ModpackUpdateInfo,
  ModpackUpdateResult,
  ModpackVersion,
} from "../types";

export const MODPACK_PROGRESS_EVENT = "modpack-progress";

export function searchModrinthModpacks(
  query: string,
  offset = 0,
  limit = 12,
  loader: string | null = null,
  gameVersion: string | null = null,
) {
  return invoke<ModpackSearchResult>("search_modrinth_modpacks", {
    query,
    offset,
    limit,
    loader,
    gameVersion,
  });
}

export function getModrinthModpack(projectId: string) {
  return invoke<ModpackProject>("get_modrinth_modpack", { projectId });
}

export function getModrinthModpackVersions(projectId: string) {
  return invoke<ModpackVersion[]>("get_modrinth_modpack_versions", {
    projectId,
  });
}

export function inspectModrinthModpackVersion(versionId: string) {
  return invoke<ModpackArchiveInspection>(
    "inspect_modrinth_modpack_version",
    { versionId },
  );
}

export function installModrinthModpack(
  projectId: string,
  versionId: string,
  instanceName: string,
) {
  return invoke<ModpackInstallResult>("install_modrinth_modpack", {
    projectId,
    versionId,
    instanceName,
  });
}

export function inspectModpackArchive(path: string) {
  return invoke<ModpackArchiveInspection>("inspect_modpack_archive", { path });
}

export function importModpackArchive(path: string, instanceName: string) {
  return invoke<ModpackInstallResult>("import_modpack_archive", {
    path,
    instanceName,
  });
}

export function listInstalledModpacks() {
  return invoke<InstalledModpack[]>("list_installed_modpacks", {});
}

export function getInstanceModpack(instanceId: string) {
  return invoke<InstalledModpack | null>("get_instance_modpack", {
    instanceId,
  });
}

export function checkModpackUpdates() {
  return invoke<ModpackUpdateInfo[]>("check_modpack_updates", {});
}

export function updateModpack(instanceId: string, targetVersionId: string) {
  return invoke<ModpackUpdateResult>("update_modpack", {
    instanceId,
    targetVersionId,
  });
}

export function exportModpack(instanceId: string, destinationPath: string) {
  return invoke<ModpackExportResult>("export_modpack", {
    instanceId,
    destinationPath,
  });
}

export function cancelModpackOperation() {
  return invoke<boolean>("cancel_modpack_operation", {});
}

export function subscribeModpackProgress(
  handler: (snapshot: ModpackInstallSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<ModpackInstallSnapshot>(MODPACK_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}
