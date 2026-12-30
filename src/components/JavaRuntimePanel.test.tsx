// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  getJavaRuntimeJob,
  getJavaRuntimes,
  listenJavaInstallProgress,
} from "../lib/javaApi";
import { JavaRuntimePanel } from "./JavaRuntimePanel";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

vi.mock("../lib/javaApi", () => ({
  addLocalJavaRuntime: vi.fn(),
  cancelJavaRuntimeInstall: vi.fn(),
  getJavaRuntimeJob: vi.fn(),
  getJavaRuntimes: vi.fn(),
  listenJavaInstallProgress: vi.fn(),
  removeJavaRuntime: vi.fn(),
  startJavaRuntimeInstall: vi.fn(),
}));

beforeEach(() => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", {
    configurable: true,
    value: {},
  });
  vi.mocked(getJavaRuntimes).mockResolvedValue([]);
  vi.mocked(getJavaRuntimeJob).mockResolvedValue(null);
  vi.mocked(listenJavaInstallProgress).mockResolvedValue(() => {});
});

afterEach(() => {
  cleanup();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.clearAllMocks();
});

describe("JavaRuntimePanel downloadable runtimes", () => {
  it("offers Java 25 required by current Minecraft releases", async () => {
    render(<JavaRuntimePanel instances={[]} onNotify={vi.fn()} />);

    await screen.findByRole("button", { name: "Java 25" });
    for (const major of [8, 17, 21, 25]) {
      expect(screen.getByRole("button", { name: `Java ${major}` })).toBeTruthy();
    }
  });
});
