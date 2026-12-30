// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  cancelModpackOperation,
  updateModpack,
} from "../lib/modpackApi";
import type {
  InstalledModpack,
  ModpackUpdateInfo,
  ModpackUpdateResult,
} from "../types";
import { ModpackUpdateDialog } from "./ModpackDialogs";

vi.mock("../lib/instanceApi", () => ({
  getErrorMessage: (error: unknown) =>
    error instanceof Error ? error.message : String(error),
}));

vi.mock("../lib/modpackApi", () => ({
  cancelModpackOperation: vi.fn(),
  getModrinthModpack: vi.fn(),
  getModrinthModpackVersions: vi.fn(),
  importModpackArchive: vi.fn(),
  inspectModrinthModpackVersion: vi.fn(),
  installModrinthModpack: vi.fn(),
  updateModpack: vi.fn(),
}));

const mockedCancelModpackOperation = vi.mocked(cancelModpackOperation);
const mockedUpdateModpack = vi.mocked(updateModpack);

const pack: InstalledModpack = {
  instanceId: "instance-1",
  instanceName: "Test Pack",
  projectId: "project-1",
  versionId: "version-1",
  slug: "test-pack",
  title: "Test Pack",
  versionNumber: "1.0.0",
  minecraftVersion: "1.21.1",
  loader: "fabric",
  loaderVersion: "0.16.10",
  iconUrl: null,
  source: "modrinth",
  installedAt: 1,
  updatedAt: 1,
  fileCount: 1,
  totalBytes: 1,
};

const info: ModpackUpdateInfo = {
  instanceId: pack.instanceId,
  instanceName: pack.instanceName,
  projectId: pack.projectId,
  currentVersionId: pack.versionId,
  currentVersionNumber: pack.versionNumber,
  latestVersionId: "version-2",
  latestVersionNumber: "2.0.0",
  latestVersionType: "release",
  updateAvailable: true,
  gameVersions: ["1.21.1"],
  loaders: ["fabric"],
  datePublished: "2026-01-01T00:00:00Z",
  error: null,
};

const result: ModpackUpdateResult = {
  pack: { ...pack, versionId: "version-2", versionNumber: "2.0.0" },
  backupPath: null,
  addedFiles: 0,
  updatedFiles: 1,
  removedFiles: 0,
  preservedFiles: 0,
  warnings: [],
};

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function renderDialog() {
  return render(
    <ModpackUpdateDialog
      pack={pack}
      info={info}
      progress={null}
      isRunning={false}
      onResetProgress={vi.fn()}
      onClose={vi.fn()}
      onUpdated={vi.fn()}
    />,
  );
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("ModpackUpdateDialog cancellation state", () => {
  it("resets after the cancelled operation settles so an update can be retried", async () => {
    const firstUpdate = deferred<ModpackUpdateResult>();
    const retryUpdate = deferred<ModpackUpdateResult>();
    mockedUpdateModpack
      .mockReturnValueOnce(firstUpdate.promise)
      .mockReturnValueOnce(retryUpdate.promise);
    mockedCancelModpackOperation.mockResolvedValue(true);
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", { name: /确认更新/ }),
    );
    await waitFor(() =>
      expect(mockedUpdateModpack).toHaveBeenCalledTimes(1),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "取消操作" }),
    );
    await waitFor(() =>
      expect(mockedCancelModpackOperation).toHaveBeenCalledTimes(1),
    );
    const cancellingButton = await screen.findByRole("button", {
      name: "正在取消…",
    });
    expect((cancellingButton as HTMLButtonElement).disabled).toBe(true);

    firstUpdate.reject(new Error("update interrupted"));
    await waitFor(() =>
      expect(
        (
          screen.getByRole("button", {
            name: /确认更新/,
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false),
    );
    expect(
      screen.queryByRole("button", { name: "正在取消…" }),
    ).toBeNull();

    fireEvent.click(
      screen.getByRole("button", { name: /确认更新/ }),
    );
    await waitFor(() =>
      expect(mockedUpdateModpack).toHaveBeenCalledTimes(2),
    );
    retryUpdate.reject(new Error("second update interrupted"));
    await screen.findByText("second update interrupted");
  });

  it("releases the cancel button when no active operation was cancelled", async () => {
    const update = deferred<ModpackUpdateResult>();
    mockedUpdateModpack.mockReturnValueOnce(update.promise);
    mockedCancelModpackOperation.mockResolvedValue(false);
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", { name: /确认更新/ }),
    );
    await waitFor(() =>
      expect(mockedUpdateModpack).toHaveBeenCalledTimes(1),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "取消操作" }),
    );
    await waitFor(() => {
      const cancelButton = screen.getByRole("button", {
        name: "取消操作",
      }) as HTMLButtonElement;
      expect(cancelButton.disabled).toBe(false);
    });

    update.resolve(result);
    await waitFor(() =>
      expect(
        (
          screen.getByRole("button", {
            name: /确认更新/,
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false),
    );
  });

  it("shows a cancel failure and re-enables cancellation", async () => {
    const update = deferred<ModpackUpdateResult>();
    mockedUpdateModpack.mockReturnValueOnce(update.promise);
    mockedCancelModpackOperation.mockRejectedValue(
      new Error("cancel request failed"),
    );
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", { name: /确认更新/ }),
    );
    await waitFor(() =>
      expect(mockedUpdateModpack).toHaveBeenCalledTimes(1),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "取消操作" }),
    );
    await screen.findByText("cancel request failed");
    const cancelButton = screen.getByRole("button", {
      name: "取消操作",
    }) as HTMLButtonElement;
    expect(cancelButton.disabled).toBe(false);

    update.reject(new Error("update interrupted"));
    await screen.findByText("update interrupted");
  });
});
