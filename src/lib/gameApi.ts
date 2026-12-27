import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  GameArtifactKind,
  GameLaunchSnapshot,
  GameLogEntry,
  GameStatus,
} from "../types";

export const GAME_PROGRESS_EVENT = "game-launch-progress";
export const GAME_LOG_EVENT = "game-log";

const pendingStatuses = new Set<GameStatus>([
  "validating",
  "preparing_java",
  "preparing",
  "starting",
]);

const activeStatuses = new Set<GameStatus>([
  ...pendingStatuses,
  "running",
  "stopping",
]);

const terminalStatuses = new Set<GameStatus>([
  "normal_exit",
  "abnormal_exit",
  "stopped",
  "failed",
]);

export function isGamePendingStatus(status: GameStatus | null | undefined) {
  return Boolean(status && pendingStatuses.has(status));
}

export function isGameActiveStatus(status: GameStatus | null | undefined) {
  return Boolean(status && activeStatuses.has(status));
}

export function isGameTerminalStatus(status: GameStatus | null | undefined) {
  return Boolean(status && terminalStatuses.has(status));
}

export function launchInstanceGame(instanceId: string) {
  return invoke<GameLaunchSnapshot>("launch_instance", { instanceId });
}

export function getGameState() {
  return invoke<GameLaunchSnapshot | null>("get_game_state");
}

export function getGameLogs() {
  return invoke<GameLogEntry[]>("get_game_logs");
}

export function stopGameProcess() {
  return invoke<boolean>("stop_game_process");
}

export function openGameArtifact(kind: GameArtifactKind) {
  return invoke<void>("open_game_artifact", { kind });
}

export function subscribeGameProgress(
  handler: (snapshot: GameLaunchSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<GameLaunchSnapshot>(GAME_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}

export function subscribeGameLogs(
  handler: (entry: GameLogEntry) => void,
): Promise<UnlistenFn> {
  return listen<GameLogEntry>(GAME_LOG_EVENT, (event) => {
    handler(event.payload);
  });
}
