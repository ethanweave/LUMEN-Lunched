import { invoke } from "@tauri-apps/api/core";
import type {
  InstanceInput,
  LauncherState,
  MemoryPreviewInput,
  MemoryResolution,
} from "../types";

export function getLauncherState() {
  return invoke<LauncherState>("get_launcher_state");
}

export function createInstance(input: InstanceInput) {
  return invoke<LauncherState>("create_instance", { input });
}

export function updateInstance(id: string, input: InstanceInput) {
  return invoke<LauncherState>("update_instance", { id, input });
}

export function renameInstance(id: string, name: string) {
  return invoke<LauncherState>("rename_instance", { id, name });
}

export function deleteInstance(id: string) {
  return invoke<LauncherState>("delete_instance", { id });
}

export function selectInstance(id: string) {
  return invoke<LauncherState>("select_instance", { id });
}

export function previewInstanceMemory(
  instanceId: string | null,
  input: MemoryPreviewInput,
) {
  return invoke<MemoryResolution>("preview_instance_memory", {
    instanceId,
    input,
  });
}

export function getErrorMessage(error: unknown) {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    return String(error.message);
  }
  return "操作失败，请稍后重试";
}
