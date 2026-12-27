import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { JavaInstallJob, ManagedJava } from "../types";

export const JAVA_INSTALL_PROGRESS_EVENT = "java-install-progress";

export function getJavaRuntimes() {
  return invoke<ManagedJava[]>("get_java_runtimes");
}

export function addLocalJavaRuntime(path: string) {
  return invoke<ManagedJava>("add_local_java_runtime", { path });
}

export function removeJavaRuntime(executable: string) {
  return invoke<ManagedJava[]>("remove_java_runtime", { executable });
}

export function startJavaRuntimeInstall(majorVersion: number) {
  return invoke<JavaInstallJob>("start_java_runtime_install", { majorVersion });
}

export function cancelJavaRuntimeInstall(jobId: string) {
  return invoke<JavaInstallJob>("cancel_java_runtime_install", { jobId });
}

export function getJavaRuntimeJob() {
  return invoke<JavaInstallJob | null>("get_java_runtime_job");
}

export function listenJavaInstallProgress(
  handler: (job: JavaInstallJob) => void,
): Promise<UnlistenFn> {
  return listen<JavaInstallJob>(JAVA_INSTALL_PROGRESS_EVENT, (event) =>
    handler(event.payload),
  );
}
