import { Download, LoaderCircle, RefreshCw } from "lucide-react";
import type { LauncherUpdateController } from "../lib/useLauncherUpdate";

interface LauncherUpdatePanelProps {
  update: LauncherUpdateController;
  gameBlockingInstall: boolean;
}

function formatBytes(bytes: number) {
  if (bytes < 1024 * 1024) return `${Math.max(0, bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function updateStatusText(
  state: LauncherUpdateController["state"],
  gameBlockingInstall: boolean,
) {
  switch (state.phase) {
    case "idle":
      return state.supported
        ? "启动时会自动检查新版本。"
        : "自动更新仅桌面版可用。";
    case "checking":
      return "正在连接 GitHub Releases 检查更新…";
    case "up-to-date":
      return "当前已是最新版本。";
    case "available":
      return gameBlockingInstall
        ? `发现 v${state.availableVersion}，请先停止游戏再安装。`
        : `发现新版本 v${state.availableVersion}，可下载并安装。`;
    case "downloading": {
      const percent =
        state.contentLength && state.contentLength > 0
          ? Math.min(
              100,
              Math.round(
                (state.downloadedBytes / state.contentLength) * 100,
              ),
            )
          : null;
      if (percent !== null) {
        return `正在下载更新 ${percent}%（${formatBytes(state.downloadedBytes)} / ${formatBytes(state.contentLength ?? 0)}）`;
      }
      return state.downloadedBytes > 0
        ? `正在下载更新 ${formatBytes(state.downloadedBytes)}…`
        : "正在准备下载更新…";
    }
    case "downloaded":
      return gameBlockingInstall
        ? `更新 v${state.availableVersion ?? ""} 已下载；请停止游戏后完成安装。`
        : `更新 v${state.availableVersion ?? ""} 已下载，可立即完成安装。`;
    case "installing":
      return "更新已下载，正在启动安装；LUMEN 随后会自动重启。";
    case "error":
      return state.error ?? "更新失败，请稍后重试。";
  }
}

export function LauncherUpdatePanel({
  update,
  gameBlockingInstall,
}: LauncherUpdatePanelProps) {
  const { state } = update;
  const busy =
    state.phase === "checking" ||
    state.phase === "downloading" ||
    state.phase === "installing";
  const installDisabled =
    !state.supported || gameBlockingInstall || busy;
  const canInstall =
    (state.phase === "available" || state.phase === "downloaded") &&
    Boolean(state.availableVersion);
  const progress =
    state.phase === "downloaded" || state.phase === "installing"
      ? 100
      : state.contentLength && state.contentLength > 0
        ? Math.min(
            100,
            (state.downloadedBytes / state.contentLength) * 100,
          )
        : null;

  return (
    <section
      aria-labelledby="launcher-update-title"
      className="mt-4 rounded-[var(--radius-medium)] border border-border bg-sunken p-4"
    >
      <div className="flex items-start justify-between gap-3">
        <div>
          <strong
            id="launcher-update-title"
            className="block text-[13px] font-semibold text-primary"
          >
            应用更新
          </strong>
          <span
            className={`meta mt-1 block leading-5 ${
              state.phase === "error" ? "text-danger" : ""
            }`}
            role={state.phase === "error" ? "alert" : "status"}
          >
            {updateStatusText(state, gameBlockingInstall)}
          </span>
        </div>
        <span className="empty-state-icon size-8 shrink-0">
          {busy ? (
            <LoaderCircle size={15} className="animate-spin" />
          ) : (
            <Download size={15} />
          )}
        </span>
      </div>

      {state.phase === "available" && state.notes && (
        <p className="mt-3 whitespace-pre-line text-[12px] leading-5 text-secondary">
          {state.notes}
        </p>
      )}

      {(state.phase === "downloading" ||
        state.phase === "downloaded" ||
        state.phase === "installing") && (
        <div
          className="progress mt-3"
          role="progressbar"
          aria-label="正在下载 LUMEN 更新"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={
            progress === null ? undefined : Math.round(progress)
          }
        >
          <div
            className="progress-bar launch-progress"
            style={{
              width: `${progress === null ? 12 : Math.max(4, progress)}%`,
            }}
          />
        </div>
      )}

      <div className="mt-3 flex flex-wrap justify-end gap-2">
        <button
          type="button"
          className="button"
          disabled={
            !state.supported || busy || state.phase === "downloaded"
          }
          onClick={update.check}
        >
          <RefreshCw size={13} />
          {state.phase === "error" ? "重新检查" : "检查更新"}
        </button>
        {canInstall && (
          <button
            type="button"
            className="button button-primary"
            disabled={installDisabled}
            onClick={update.install}
          >
            <Download size={13} />
            {gameBlockingInstall
              ? "请先停止游戏"
              : state.phase === "downloaded"
                ? `完成安装 v${state.availableVersion}`
                : `下载并安装 v${state.availableVersion}`}
          </button>
        )}
      </div>
    </section>
  );
}
