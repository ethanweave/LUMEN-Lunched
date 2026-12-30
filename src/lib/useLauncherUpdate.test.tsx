// @vitest-environment jsdom

import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  checkForLauncherUpdate,
  type LauncherUpdateHandle,
} from "./launcherUpdaterApi";
import { useLauncherUpdate } from "./useLauncherUpdate";

vi.mock("./launcherUpdaterApi", () => ({
  checkForLauncherUpdate: vi.fn(),
}));

const mockedCheck = vi.mocked(checkForLauncherUpdate);

function updateHandle(
  {
    download = vi.fn().mockResolvedValue(undefined),
    install = vi.fn().mockResolvedValue(undefined),
  }: Pick<LauncherUpdateHandle, "download" | "install"> = {
    download: vi.fn().mockResolvedValue(undefined),
    install: vi.fn().mockResolvedValue(undefined),
  },
): LauncherUpdateHandle {
  return {
    info: {
      version: "1.3.0",
      currentVersion: "1.2.0",
      date: "2027-01-02T00:00:00Z",
      notes: "可靠性修复",
    },
    download,
    install,
    close: vi.fn().mockResolvedValue(undefined),
  };
}

beforeEach(() => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {},
  });
});

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.clearAllMocks();
});

describe("useLauncherUpdate", () => {
  it("checks once on startup and exposes an available release", async () => {
    mockedCheck.mockResolvedValue(updateHandle());

    const { result, rerender } = renderHook(
      ({ installBlocked }: { installBlocked: boolean }) =>
        useLauncherUpdate({ installBlocked }),
      { initialProps: { installBlocked: false } },
    );

    await waitFor(() =>
      expect(result.current.state.phase).toBe("available"),
    );
    expect(result.current.state.availableVersion).toBe("1.3.0");
    expect(mockedCheck).toHaveBeenCalledOnce();

    rerender({ installBlocked: true });
    expect(mockedCheck).toHaveBeenCalledOnce();
  });

  it("streams download progress before handing off to the installer", async () => {
    const download = vi.fn().mockImplementation(async (onProgress) => {
      onProgress({
        phase: "downloading",
        downloadedBytes: 50,
        contentLength: 200,
      });
    });
    const install = vi.fn().mockResolvedValue(undefined);
    mockedCheck.mockResolvedValue(updateHandle({ download, install }));

    const { result } = renderHook(() =>
      useLauncherUpdate({ installBlocked: false }),
    );
    await waitFor(() =>
      expect(result.current.state.phase).toBe("available"),
    );

    await act(async () => {
      result.current.install();
    });

    expect(download).toHaveBeenCalledOnce();
    expect(install).toHaveBeenCalledOnce();
    expect(result.current.state.phase).toBe("installing");
    expect(result.current.state.downloadedBytes).toBe(50);
    expect(result.current.state.contentLength).toBe(200);
  });

  it("pauses after download when a game starts before installation", async () => {
    let finishDownload = () => {};
    const download = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finishDownload = resolve;
        }),
    );
    const install = vi.fn().mockResolvedValue(undefined);
    mockedCheck.mockResolvedValue(updateHandle({ download, install }));

    const { result, rerender } = renderHook(
      ({ installBlocked }: { installBlocked: boolean }) =>
        useLauncherUpdate({ installBlocked }),
      { initialProps: { installBlocked: false } },
    );
    await waitFor(() =>
      expect(result.current.state.phase).toBe("available"),
    );

    act(() => {
      result.current.install();
    });
    await waitFor(() => expect(download).toHaveBeenCalledOnce());

    rerender({ installBlocked: true });
    await act(async () => {
      finishDownload();
    });
    await waitFor(() =>
      expect(result.current.state.phase).toBe("downloaded"),
    );
    expect(install).not.toHaveBeenCalled();

    rerender({ installBlocked: false });
    await act(async () => {
      result.current.install();
    });
    await waitFor(() =>
      expect(result.current.state.phase).toBe("installing"),
    );
    expect(download).toHaveBeenCalledOnce();
    expect(install).toHaveBeenCalledOnce();
  });

  it("refuses to replace LUMEN while a game is starting or running", async () => {
    const download = vi.fn().mockResolvedValue(undefined);
    const install = vi.fn().mockResolvedValue(undefined);
    mockedCheck.mockResolvedValue(updateHandle({ download, install }));

    const { result } = renderHook(() =>
      useLauncherUpdate({ installBlocked: true }),
    );
    await waitFor(() =>
      expect(result.current.state.phase).toBe("available"),
    );

    await act(async () => {
      result.current.install();
    });

    expect(download).not.toHaveBeenCalled();
    expect(install).not.toHaveBeenCalled();
    expect(result.current.state.phase).toBe("error");
    expect(result.current.state.error).toContain("停止");
  });

  it("keeps a failed manual check retryable without terminating the app", async () => {
    mockedCheck.mockRejectedValueOnce(new Error("network unavailable"));
    mockedCheck.mockResolvedValueOnce(null);

    const { result } = renderHook(() =>
      useLauncherUpdate({ installBlocked: false }),
    );
    await waitFor(() => expect(result.current.state.phase).toBe("error"));
    expect(result.current.state.error).toContain("network unavailable");

    await act(async () => {
      result.current.check();
    });
    await waitFor(() =>
      expect(result.current.state.phase).toBe("up-to-date"),
    );
  });
});
