import { beforeEach, describe, expect, it, vi } from "vitest";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import {
  checkForLauncherUpdate,
  type LauncherUpdateProgress,
} from "./launcherUpdaterApi";

vi.mock("@tauri-apps/plugin-updater", () => ({
  check: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: vi.fn(),
}));

const mockedCheck = vi.mocked(check);
const mockedRelaunch = vi.mocked(relaunch);

beforeEach(() => {
  vi.clearAllMocks();
});

describe("launcher updater API", () => {
  it("uses a bounded check timeout and reports when no update exists", async () => {
    mockedCheck.mockResolvedValue(null);

    await expect(checkForLauncherUpdate()).resolves.toBeNull();
    expect(mockedCheck).toHaveBeenCalledWith({ timeout: 30_000 });
  });

  it("reports cumulative download progress and installs the verified package", async () => {
    const close = vi.fn().mockResolvedValue(undefined);
    const download = vi
      .fn()
      .mockImplementation(async (onEvent: (event: unknown) => void) => {
        onEvent({
          event: "Started",
          data: { contentLength: 20 },
        });
        onEvent({
          event: "Progress",
          data: { chunkLength: 5 },
        });
        onEvent({
          event: "Progress",
          data: { chunkLength: 7 },
        });
        onEvent({ event: "Finished" });
      });
    const install = vi.fn().mockResolvedValue(undefined);
    mockedCheck.mockResolvedValue({
      currentVersion: "1.2.0",
      version: "1.3.0",
      date: "2027-01-02T00:00:00Z",
      body: " Reliability fixes ",
      download,
      install,
      close,
    } as never);
    mockedRelaunch.mockResolvedValue(undefined);

    const update = await checkForLauncherUpdate();
    expect(update?.info).toEqual({
      currentVersion: "1.2.0",
      version: "1.3.0",
      date: "2027-01-02T00:00:00Z",
      notes: "Reliability fixes",
    });

    const events: LauncherUpdateProgress[] = [];
    await update?.download((progress) => events.push(progress));

    expect(download).toHaveBeenCalledWith(expect.any(Function), {
      timeout: 15 * 60_000,
    });
    expect(events).toEqual([
      { phase: "downloading", downloadedBytes: 0, contentLength: 20 },
      { phase: "downloading", downloadedBytes: 5, contentLength: 20 },
      { phase: "downloading", downloadedBytes: 12, contentLength: 20 },
      { phase: "downloading", downloadedBytes: 20, contentLength: 20 },
    ]);

    await update?.install();
    expect(install).toHaveBeenCalledWith({ restartAfterInstall: true });
    expect(mockedRelaunch).toHaveBeenCalledOnce();
    expect(close).toHaveBeenCalledOnce();
  });
});
