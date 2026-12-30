// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { previewInstanceMemory } from "../lib/instanceApi";
import { getJavaRuntimes } from "../lib/javaApi";
import { getVanillaManifest } from "../lib/vanillaApi";
import type {
  Instance,
  MemoryResolution,
  VanillaManifest,
  VanillaVersionSummary,
} from "../types";
import { InstanceFormDialog } from "./InstanceDialogs";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

vi.mock("../lib/javaApi", () => ({
  addLocalJavaRuntime: vi.fn(),
  getJavaRuntimes: vi.fn(),
}));

vi.mock("../lib/modApi", () => ({
  listFabricLoaders: vi.fn(),
  listForgeLoaders: vi.fn(),
  listQuiltLoaders: vi.fn(),
}));

vi.mock("../lib/instanceApi", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/instanceApi")>();
  return {
    ...actual,
    previewInstanceMemory: vi.fn(),
  };
});

vi.mock("../lib/vanillaApi", () => ({
  getVanillaManifest: vi.fn(),
}));

function version(
  id: string,
  type: "release" | "snapshot",
  releaseTime: string,
): VanillaVersionSummary {
  return {
    id,
    type,
    releaseTime,
    time: releaseTime,
    sha1: "0".repeat(40),
    complianceLevel: 1,
  };
}

const manifest: VanillaManifest = {
  latestRelease: "26.4.1",
  latestSnapshot: "26.4.1-rc-4",
  fetchedAt: 1,
  fromCache: false,
  versions: [
    version("26.4.1-rc-4", "snapshot", "2026-12-15T12:00:00Z"),
    version("26.4.1", "release", "2026-12-09T12:00:00Z"),
    version("26.4", "release", "2026-11-18T12:00:00Z"),
    version("26.3.1", "release", "2026-10-28T12:00:00Z"),
    version("26.3", "release", "2026-10-06T12:00:00Z"),
    version("26.2", "release", "2026-09-17T12:00:00Z"),
  ],
};

const memoryPreview: MemoryResolution = {
  heapMib: 6144,
  source: "automatic",
  gcArgs: ["-XX:+UseG1GC"],
  warnings: [],
  errors: [],
  snapshot: {
    totalMb: 32768,
    availableMb: 16384,
  },
  modCount: 0,
  workload: "vanilla",
};

function renderCreateDialog(onSubmit = vi.fn().mockResolvedValue(undefined)) {
  render(
    <InstanceFormDialog
      mode="create"
      onClose={vi.fn()}
      onSubmit={onSubmit}
    />,
  );
  return onSubmit;
}

beforeEach(() => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {},
  });
  vi.mocked(getJavaRuntimes).mockResolvedValue([]);
  vi.mocked(getVanillaManifest).mockResolvedValue(manifest);
  vi.mocked(previewInstanceMemory).mockResolvedValue(memoryPreview);
});

afterEach(() => {
  cleanup();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.clearAllMocks();
});

describe("InstanceFormDialog Minecraft versions", () => {
  it("loads recent stable releases from Mojang and defaults new instances to latest", async () => {
    renderCreateDialog();

    expect(getVanillaManifest).toHaveBeenCalledWith(false);
    const input = screen.getByLabelText(/Minecraft 版本/) as HTMLInputElement;
    await waitFor(() => expect(input.value).toBe("26.4.1"));

    expect(
      screen.getByRole("button", { name: "26.4.1" }).getAttribute(
        "aria-pressed",
      ),
    ).toBe("true");
    expect(screen.getByRole("button", { name: "26.4" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "26.3.1" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "26.3" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "1.21.4" })).toBeNull();
    expect(screen.queryByRole("button", { name: "26.4.1-rc-4" })).toBeNull();
  });

  it("keeps a manually typed version and submits it unchanged", async () => {
    let resolveManifest!: (value: VanillaManifest) => void;
    vi.mocked(getVanillaManifest).mockReturnValueOnce(
      new Promise<VanillaManifest>((resolve) => {
        resolveManifest = resolve;
      }),
    );
    const onSubmit = renderCreateDialog();
    const versionInput = screen.getByLabelText(
      /Minecraft 版本/,
    ) as HTMLInputElement;

    fireEvent.change(versionInput, {
      target: { value: "26.4.1-rc-4" },
    });
    resolveManifest(manifest);
    await screen.findByRole("button", { name: "26.4.1" });
    expect(versionInput.value).toBe("26.4.1-rc-4");

    fireEvent.change(screen.getByLabelText(/实例名称/), {
      target: { value: "最新快照测试" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建实例" }));

    await waitFor(() =>
      expect(onSubmit).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "最新快照测试",
          minecraftVersion: "26.4.1-rc-4",
        }),
      ),
    );
  });
});

describe("InstanceFormDialog memory strategy", () => {
  it("defaults new instances to automatic memory without a slider", async () => {
    const onSubmit = renderCreateDialog();
    await screen.findByRole("button", { name: "26.4.1" });
    await screen.findByText(/预计 Java 堆/);
    expect(screen.queryByRole("slider")).toBeNull();
    expect(screen.getByText("自动")).toBeTruthy();
    expect(screen.getByText("6 GB")).toBeTruthy();
    expect(previewInstanceMemory).toHaveBeenCalledWith(
      null,
      expect.objectContaining({
        memoryMb: 0,
        minecraftVersion: "26.4.1",
      }),
    );

    fireEvent.change(screen.getByLabelText(/实例名称/), {
      target: { value: "自动内存测试" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建实例" }));

    await waitFor(() =>
      expect(onSubmit).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "自动内存测试",
          memoryMb: 0,
        }),
      ),
    );
  });

  it("preserves an existing manual memory value without clamping it to the old slider range", async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined);
    const existing: Instance = {
      id: "manual-memory-instance",
      name: "高内存实例",
      minecraftVersion: "26.4.1",
      memoryMb: 24576,
      javaPath: "",
      modLoader: "vanilla",
      modLoaderVersion: "",
      gameDirectory: "C:\\LUMEN\\instances\\manual-memory-instance\\game",
      instanceDirectory: "C:\\LUMEN\\instances\\manual-memory-instance",
      configPath:
        "C:\\LUMEN\\instances\\manual-memory-instance\\instance.json",
      createdAt: 1,
      updatedAt: 1,
    };

    render(
      <InstanceFormDialog
        mode="edit"
        instance={existing}
        onClose={vi.fn()}
        onSubmit={onSubmit}
      />,
    );
    await screen.findByRole("button", { name: "26.4.1" });
    expect(screen.getByText("24 GB")).toBeTruthy();
    expect(screen.queryByRole("slider")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "保存更改" }));
    await waitFor(() =>
      expect(onSubmit).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "高内存实例",
          memoryMb: 24576,
        }),
      ),
    );
  });

  it("shows an explicit low-memory error instead of inventing a fallback heap", async () => {
    vi.mocked(previewInstanceMemory).mockResolvedValueOnce({
      ...memoryPreview,
      heapMib: 0,
      errors: ["当前可用物理内存不足，请关闭其他程序后重试"],
    });

    renderCreateDialog();
    await screen.findByText("不可用");
    expect(
      screen.getByText("当前可用物理内存不足，请关闭其他程序后重试"),
    ).toBeTruthy();
  });

  it("explains when the live preview cannot use the selected Java Runtime", async () => {
    vi.mocked(previewInstanceMemory).mockRejectedValueOnce(
      "预览所用的自定义 Java 路径不可用",
    );

    renderCreateDialog();
    expect(
      await screen.findByText(
        /实时预览暂不可用：预览所用的自定义 Java 路径不可用/,
      ),
    ).toBeTruthy();
  });
});
