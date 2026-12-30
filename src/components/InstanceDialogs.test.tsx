// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getJavaRuntimes } from "../lib/javaApi";
import { getVanillaManifest } from "../lib/vanillaApi";
import type { VanillaManifest, VanillaVersionSummary } from "../types";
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
