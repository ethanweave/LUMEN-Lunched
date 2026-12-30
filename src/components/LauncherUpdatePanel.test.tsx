// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LauncherUpdateController } from "../lib/useLauncherUpdate";
import { LauncherUpdatePanel } from "./LauncherUpdatePanel";

function controller(
  patch: Partial<LauncherUpdateController["state"]> = {},
): LauncherUpdateController {
  return {
    state: {
      phase: "available",
      supported: true,
      currentVersion: "1.2.0",
      availableVersion: "1.3.0",
      releasedAt: "2027-01-02T00:00:00Z",
      notes: "修复启动与下载可靠性问题。",
      downloadedBytes: 0,
      contentLength: null,
      error: null,
      ...patch,
    },
    check: vi.fn(),
    install: vi.fn(),
  };
}

afterEach(cleanup);

describe("LauncherUpdatePanel", () => {
  it("shows release notes and installs an available update only after click", () => {
    const update = controller();
    render(
      <LauncherUpdatePanel
        update={update}
        gameBlockingInstall={false}
      />,
    );

    expect(screen.getByText("发现新版本 v1.3.0，可下载并安装。")).toBeTruthy();
    expect(screen.getByText("修复启动与下载可靠性问题。")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "下载并安装 v1.3.0" }),
    );
    expect(update.install).toHaveBeenCalledOnce();
    expect(update.check).not.toHaveBeenCalled();
  });

  it("blocks installer launch while a game is active", () => {
    render(
      <LauncherUpdatePanel
        update={controller()}
        gameBlockingInstall
      />,
    );

    expect(
      screen.getByText("发现 v1.3.0，请先停止游戏再安装。"),
    ).toBeTruthy();
    const button = screen.getByRole("button", {
      name: "请先停止游戏",
    }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
  });

  it("renders bounded download progress", () => {
    render(
      <LauncherUpdatePanel
        update={controller({
          phase: "downloading",
          downloadedBytes: 50,
          contentLength: 200,
        })}
        gameBlockingInstall={false}
      />,
    );

    expect(screen.getByText(/正在下载更新 25%/)).toBeTruthy();
    expect(
      screen
        .getByRole("progressbar")
        .getAttribute("aria-valuenow"),
    ).toBe("25");
  });

  it("keeps a downloaded update ready for a later safe install", () => {
    const update = controller({
      phase: "downloaded",
      downloadedBytes: 200,
      contentLength: 200,
    });
    render(
      <LauncherUpdatePanel
        update={update}
        gameBlockingInstall={false}
      />,
    );

    expect(
      screen.getByText("更新 v1.3.0 已下载，可立即完成安装。"),
    ).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "检查更新" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    fireEvent.click(
      screen.getByRole("button", { name: "完成安装 v1.3.0" }),
    );
    expect(update.install).toHaveBeenCalledOnce();
  });

  it("offers a manual retry after an update error", () => {
    const update = controller({
      phase: "error",
      error: "安装更新失败：签名无效",
    });
    render(
      <LauncherUpdatePanel
        update={update}
        gameBlockingInstall={false}
      />,
    );

    expect(screen.getByRole("alert").textContent).toContain("签名无效");
    fireEvent.click(screen.getByRole("button", { name: "重新检查" }));
    expect(update.check).toHaveBeenCalledOnce();
  });
});
