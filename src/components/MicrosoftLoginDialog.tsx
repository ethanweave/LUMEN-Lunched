import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Clipboard,
  ClipboardCheck,
  ExternalLink,
  Globe2,
  LoaderCircle,
  RefreshCw,
  ShieldCheck,
  Smartphone,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  cancelMicrosoftDeviceLogin,
  completeMicrosoftBrowserLogin,
  completeMicrosoftDeviceLogin,
  openMicrosoftLoginPage,
  startMicrosoftBrowserLogin,
  startMicrosoftDeviceLogin,
  subscribeMicrosoftAuthProgress,
} from "../lib/accountApi";
import { getErrorMessage } from "../lib/instanceApi";
import type {
  AccountMetadata,
  AccountState,
  BrowserLoginSession,
  DeviceLoginSession,
  MicrosoftAuthProgress,
} from "../types";

interface MicrosoftLoginDialogProps {
  onClose: () => void;
  onAuthenticated: (state: AccountState, account: AccountMetadata) => void;
}

type LoginMode = "browser" | "device";

const authSteps: Array<{
  label: string;
  stages: MicrosoftAuthProgress["stage"][];
  modes?: LoginMode[];
}> = [
  {
    label: "等待在 Microsoft 官方页面完成授权",
    stages: ["waiting_for_user"],
  },
  {
    label: "交换授权码并验证 PKCE",
    stages: ["exchanging_token"],
    modes: ["browser"],
  },
  { label: "获取 Microsoft OAuth Token", stages: ["microsoft_token"] },
  { label: "Xbox Live 与 XSTS 授权", stages: ["xbox_live", "xsts"] },
  { label: "完成 Minecraft Services 身份验证", stages: ["minecraft_auth"] },
  { label: "读取玩家档案并安全保存凭据", stages: ["profile", "saving"] },
];

const secondaryButtonClass =
  "button";

async function copyToClipboard(value: string) {
  try {
    await navigator.clipboard.writeText(value);
    return;
  } catch {
    const textarea = document.createElement("textarea");
    textarea.value = value;
    textarea.style.position = "fixed";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    const copied = document.execCommand("copy");
    textarea.remove();
    if (!copied) throw new Error("复制失败");
  }
}

function formatCountdown(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  const remainder = seconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(remainder).padStart(2, "0")}`;
}

export function MicrosoftLoginDialog({
  onClose,
  onAuthenticated,
}: MicrosoftLoginDialogProps) {
  const [mode, setMode] = useState<LoginMode>("browser");
  const [browserSession, setBrowserSession] =
    useState<BrowserLoginSession | null>(null);
  const [deviceSession, setDeviceSession] =
    useState<DeviceLoginSession | null>(null);
  const [starting, setStarting] = useState(true);
  const [progress, setProgress] = useState<MicrosoftAuthProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [completing, setCompleting] = useState(false);
  const [copied, setCopied] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [expiresAt, setExpiresAt] = useState<number | null>(null);
  const [now, setNow] = useState(Date.now());
  const [browserOpened, setBrowserOpened] = useState(false);
  const [browserOpenError, setBrowserOpenError] = useState<string | null>(null);
  const [openingBrowser, setOpeningBrowser] = useState(false);
  const flowIdRef = useRef<string | null>(null);
  const cancelledRef = useRef(false);
  const startedRef = useRef(false);
  const closedRef = useRef(false);
  const switchingRef = useRef(false);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void subscribeMicrosoftAuthProgress((eventProgress) => {
      if (disposed || eventProgress.flowId !== flowIdRef.current) return;
      setProgress(eventProgress);
      if (eventProgress.error && eventProgress.stage === "failed") {
        startedRef.current = false;
        setError(eventProgress.error);
        setCompleting(false);
      }
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!expiresAt) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [expiresAt]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeDialog();
    };
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  });

  useEffect(() => {
    if (startedRef.current) return;
    void launchFlow("browser");
    // The initial browser flow starts once when the dialog mounts.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function completeFlow(flowId: string, flowMode: LoginMode) {
    try {
      const state =
        flowMode === "browser"
          ? await completeMicrosoftBrowserLogin(flowId)
          : await completeMicrosoftDeviceLogin(flowId);
      if (
        cancelledRef.current ||
        closedRef.current ||
        flowIdRef.current !== flowId
      ) {
        return;
      }
      flowIdRef.current = null;
      setCompleting(false);
      setProgress({
        flowId,
        stage: "completed",
        message: "Microsoft 登录成功，正在返回 LUMEN…",
        error: null,
      });
      const account =
        state.accounts.find((item) => item.id === state.activeAccountId) ?? null;
      if (!account) {
        startedRef.current = false;
        setError("登录已完成，但未找到活动 Minecraft 账号");
        return;
      }
      onAuthenticated(state, account);
    } catch (completionError) {
      if (
        cancelledRef.current ||
        closedRef.current ||
        flowIdRef.current !== flowId
      ) {
        return;
      }
      const message = getErrorMessage(completionError);
      flowIdRef.current = null;
      startedRef.current = false;
      setCompleting(false);
      setError(message);
      setProgress((current) =>
        current ? { ...current, stage: "failed", error: message } : current,
      );
    }
  }

  async function launchFlow(nextMode: LoginMode) {
    if (closedRef.current || startedRef.current) return;
    startedRef.current = true;
    cancelledRef.current = false;
    setMode(nextMode);
    setStarting(true);
    setCompleting(false);
    setBrowserSession(null);
    setDeviceSession(null);
    setProgress(null);
    setError(null);
    setExpiresAt(null);
    setCopied(false);
    setCopiedUrl(false);
    setBrowserOpened(false);
    setBrowserOpenError(null);
    setOpeningBrowser(false);
    try {
      if (nextMode === "browser") {
        const nextSession = await startMicrosoftBrowserLogin();
        if (cancelledRef.current || closedRef.current) {
          void cancelMicrosoftDeviceLogin(nextSession.flowId).catch(
            () => undefined,
          );
          return;
        }
        flowIdRef.current = nextSession.flowId;
        setBrowserSession(nextSession);
        setBrowserOpened(nextSession.browserOpened);
        setBrowserOpenError(nextSession.browserOpenError);
        setStarting(false);
        setCompleting(true);
        setExpiresAt(Date.now() + nextSession.expiresInSeconds * 1000);
        setNow(Date.now());
        setProgress({
          flowId: nextSession.flowId,
          stage: "waiting_for_user",
          message: nextSession.message,
          error: null,
        });
        void completeFlow(nextSession.flowId, "browser");
        return;
      }

      const nextSession = await startMicrosoftDeviceLogin();
      if (cancelledRef.current || closedRef.current) {
        void cancelMicrosoftDeviceLogin(nextSession.flowId).catch(
          () => undefined,
        );
        return;
      }
      flowIdRef.current = nextSession.flowId;
      setDeviceSession(nextSession);
      setStarting(false);
      setCompleting(true);
      setExpiresAt(Date.now() + nextSession.expiresInSeconds * 1000);
      setNow(Date.now());
      setProgress({
        flowId: nextSession.flowId,
        stage: "waiting_for_user",
        message: nextSession.message,
        error: null,
      });
      void openMicrosoftLoginPage(nextSession.flowId)
        .then(() => {
          if (
            !cancelledRef.current &&
            !closedRef.current &&
            flowIdRef.current === nextSession.flowId
          ) {
            setBrowserOpened(true);
          }
        })
        .catch((openError) => {
          if (
            !cancelledRef.current &&
            !closedRef.current &&
            flowIdRef.current === nextSession.flowId
          ) {
            setBrowserOpenError(
              `未能自动打开 Microsoft 登录页：${getErrorMessage(openError)}`,
            );
          }
        });
      void completeFlow(nextSession.flowId, "device");
    } catch (startError) {
      if (cancelledRef.current || closedRef.current) return;
      startedRef.current = false;
      setStarting(false);
      setError(getErrorMessage(startError));
    }
  }

  function abortActiveFlow() {
    cancelledRef.current = true;
    const flowId = flowIdRef.current;
    flowIdRef.current = null;
    if (flowId) void cancelMicrosoftDeviceLogin(flowId).catch(() => undefined);
  }

  function closeDialog() {
    if (closedRef.current) return;
    closedRef.current = true;
    abortActiveFlow();
    onClose();
  }

  async function switchMode(nextMode: LoginMode) {
    if (closedRef.current || switchingRef.current) return;
    switchingRef.current = true;
    startedRef.current = true;
    cancelledRef.current = true;
    const previousFlow = flowIdRef.current;
    flowIdRef.current = null;
    setStarting(true);
    setCompleting(false);
    setError(null);
    setCopiedUrl(false);
    setBrowserOpenError(null);
    setOpeningBrowser(false);
    try {
      if (previousFlow) {
        await cancelMicrosoftDeviceLogin(previousFlow).catch(() => undefined);
      }
      if (closedRef.current) return;
      startedRef.current = false;
      await launchFlow(nextMode);
    } finally {
      switchingRef.current = false;
    }
  }

  function retryLogin() {
    void switchMode(mode);
  }

  async function handleCopyCode() {
    if (!deviceSession) return;
    try {
      await copyToClipboard(deviceSession.userCode);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      setError("无法自动复制，请手动选择并复制登录代码");
    }
  }

  async function handleCopyLoginUrl() {
    const loginUrl =
      mode === "browser"
        ? browserSession?.authorizationUrl
        : deviceSession?.verificationUri;
    if (!loginUrl) return;
    try {
      await copyToClipboard(loginUrl);
      setCopiedUrl(true);
      window.setTimeout(() => setCopiedUrl(false), 1800);
    } catch {
      setBrowserOpenError("无法自动复制链接，请手动选择并复制登录地址");
    }
  }

  async function handleOpenBrowser() {
    const flowId = flowIdRef.current;
    if (!flowId || openingBrowser) return;
    setOpeningBrowser(true);
    setBrowserOpenError(null);
    try {
      await openMicrosoftLoginPage(flowId);
      if (
        !cancelledRef.current &&
        !closedRef.current &&
        flowIdRef.current === flowId
      ) {
        setBrowserOpened(true);
      }
    } catch (openError) {
      if (
        !cancelledRef.current &&
        !closedRef.current &&
        flowIdRef.current === flowId
      ) {
        setBrowserOpenError(`无法打开 Microsoft 登录页：${getErrorMessage(openError)}`);
      }
    } finally {
      if (
        !cancelledRef.current &&
        !closedRef.current &&
        flowIdRef.current === flowId
      ) {
        setOpeningBrowser(false);
      }
    }
  }

  const remainingSeconds = expiresAt
    ? Math.max(0, Math.floor((expiresAt - now) / 1000))
    : 0;
  const visibleAuthSteps = authSteps.filter(
    (step) => !step.modes || step.modes.includes(mode),
  );
  const activeStage = progress?.stage ?? "waiting_for_user";
  const activeStepIndex = visibleAuthSteps.findIndex((step) =>
    step.stages.includes(activeStage),
  );
  const completed = activeStage === "completed";
  const browserOpenFailure =
    browserOpenError ??
    (mode === "browser" && browserSession && !browserOpened
      ? "系统浏览器未能自动打开，请重试打开 Microsoft 官方登录页。"
      : null);
  const loginUrl =
    mode === "browser"
      ? browserSession?.authorizationUrl
      : deviceSession?.verificationUri;
  const fallbackLabel =
    mode === "browser" ? "使用设备代码登录" : "改用网页登录";

  return createPortal(
    <div
      className="modal-backdrop z-[86]"
      role="dialog"
      aria-modal="true"
      aria-labelledby="microsoft-login-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭 Microsoft 登录窗口"
        className="absolute inset-0 cursor-default"
        onClick={closeDialog}
      />

      <div className="modal-panel launch-dialog-enter relative z-10 flex max-h-[calc(100vh-48px)] w-full max-w-[650px] flex-col">
        <div className="modal-header shrink-0">
          <div className="flex min-w-0 items-start gap-4 pr-8">
            <span className="empty-state-icon size-12 shrink-0">
              {mode === "browser" ? (
                <Globe2 size={21} strokeWidth={1.8} />
              ) : (
                <Smartphone size={21} strokeWidth={1.8} />
              )}
            </span>
            <div>
              <h2
                id="microsoft-login-title"
                className="text-[22px] leading-tight font-semibold text-primary"
              >
                登录 Microsoft 账号
              </h2>
              <p className="subtitle mt-1.5 max-w-[480px]">
                {mode === "browser"
                  ? "登录将在系统默认浏览器中完成，授权后自动返回 LUMEN；不会在此窗口要求输入密码。"
                  : "在另一台设备或浏览器中输入一次性代码完成授权，此窗口会自动等待验证结果。"}
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label="关闭 Microsoft 登录窗口"
            onClick={closeDialog}
            className="icon-button"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
        </div>

        {error ? (
          <div className="modal-body min-h-0 flex-1 overflow-y-auto">
            <div className="rounded-[var(--radius-medium)] border border-danger bg-sunken p-4">
              <span className="grid size-10 place-items-center rounded-[var(--radius-small)] border border-border bg-surface text-danger">
                <AlertTriangle size={18} />
              </span>
              <h3 className="mt-3 text-[17px] font-semibold text-primary">
                无法完成 Microsoft 登录
              </h3>
              <p
                role="alert"
                className="mt-2 break-words whitespace-pre-wrap text-[13px] leading-5 text-danger"
              >
                {error}
              </p>
              <p className="field-help">
                错误信息不会包含 Access Token、Refresh Token 或密码。
              </p>
            </div>
            <div className="mt-5 flex flex-wrap items-center justify-between gap-3">
              <button
                type="button"
                onClick={() => void switchMode(mode === "browser" ? "device" : "browser")}
                className={secondaryButtonClass}
              >
                {mode === "browser" ? (
                  <Smartphone size={13} />
                ) : (
                  <Globe2 size={13} />
                )}
                {fallbackLabel}
              </button>
              <div className="flex items-center gap-2.5">
                <button
                  type="button"
                  onClick={closeDialog}
                  className="button"
                >
                  关闭
                </button>
                <button
                  type="button"
                  onClick={retryLogin}
                  className="button button-primary"
                >
                  <RefreshCw size={14} />
                  {mode === "browser" ? "重试网页登录" : "重试设备代码登录"}
                </button>
              </div>
            </div>
          </div>
        ) : starting || (mode === "browser" ? !browserSession : !deviceSession) ? (
          <div className="modal-body flex min-h-[300px] flex-1 flex-col items-center justify-center text-center">
            <span className="empty-state-icon size-14">
              <LoaderCircle size={24} className="animate-spin" />
            </span>
            <strong className="mt-4 text-[15px] font-semibold text-primary">
              {mode === "browser"
                ? "正在创建浏览器登录会话"
                : "正在向 Microsoft 请求设备代码"}
            </strong>
            <span className="meta mt-1.5">
              {mode === "browser"
                ? "即将打开系统默认浏览器中的 Microsoft 官方登录页面…"
                : "即将显示一次性代码与官方登录页面…"}
            </span>
            <button
              type="button"
              onClick={closeDialog}
              className="button mt-5"
            >
              取消
            </button>
          </div>
        ) : (
          <div className="modal-body page-scroll min-h-0 flex-1 overflow-y-auto">
            <div className="border-b border-border pb-4">
              <div className="flex items-center justify-between gap-3">
                <span className="flex items-center gap-2 text-[13px] font-semibold text-primary">
                  {mode === "browser" ? (
                    <Globe2 size={14} />
                  ) : (
                    <Smartphone size={14} />
                  )}
                  {mode === "browser"
                    ? "在系统浏览器中完成 Microsoft 登录"
                    : "在另一台设备或浏览器中完成登录"}
                </span>
                <span
                  className={`badge ${
                    remainingSeconds > 0 ? "" : "badge-danger"
                  }`}
                >
                  {remainingSeconds > 0
                    ? `会话有效 ${formatCountdown(remainingSeconds)}`
                    : "会话可能已过期"}
                </span>
              </div>

              {mode === "browser" ? (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-4 rounded-[var(--radius-medium)] border border-border bg-sunken px-4 py-4">
                  <div className="flex min-w-0 items-center gap-3.5">
                    <span className="relative grid size-11 shrink-0 place-items-center rounded-[var(--radius-medium)] border border-border bg-surface text-secondary">
                      <Globe2 size={20} strokeWidth={1.8} />
                      {browserOpened && (
                        <span className="status-dot status-dot-success absolute -right-0.5 -bottom-0.5 border-2 border-sunken" />
                      )}
                    </span>
                    <div className="min-w-0">
                      <strong className="block text-[14px] font-semibold text-primary">
                        {browserOpened
                          ? "已在浏览器中打开 Microsoft 登录页面"
                          : "等待打开 Microsoft 登录页面"}
                      </strong>
                      <span className="meta mt-1 block">
                        选择 Microsoft 账号并批准登录，完成后会自动更新正版档案。
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleOpenBrowser()}
                    disabled={openingBrowser}
                    className="button button-primary shrink-0"
                  >
                    {openingBrowser ? (
                      <LoaderCircle size={14} className="animate-spin" />
                    ) : (
                      <ExternalLink size={14} />
                    )}
                    {openingBrowser
                      ? "正在打开…"
                      : browserOpened
                        ? "再次打开登录页"
                        : "重试打开浏览器"}
                  </button>
                </div>
              ) : (
                <>
                  <div className="mt-3 flex items-center justify-between gap-3 rounded-[var(--radius-medium)] border border-border bg-sunken px-4 py-3.5">
                    <div>
                      <span className="meta block">
                        一次性代码
                      </span>
                      <strong className="font-code mt-1 block text-[30px] leading-none font-semibold tracking-[0.12em] text-primary">
                        {deviceSession?.userCode}
                      </strong>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleCopyCode()}
                      className={`button shrink-0 ${
                        copied ? "button-primary" : ""
                      }`}
                    >
                      {copied ? (
                        <ClipboardCheck size={14} />
                      ) : (
                        <Clipboard size={14} />
                      )}
                      {copied ? "已复制" : "复制代码"}
                    </button>
                  </div>

                  <div className="mt-3 flex items-center justify-between gap-3">
                    <div className="min-w-0">
                      <span className="meta block">
                        验证页面
                      </span>
                      <span className="font-code mt-1 block break-all text-[13px] text-primary">
                        {deviceSession?.verificationUri}
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleOpenBrowser()}
                      disabled={openingBrowser}
                      className="button button-primary shrink-0"
                    >
                      {openingBrowser ? (
                        <LoaderCircle size={14} className="animate-spin" />
                      ) : (
                        <ExternalLink size={14} />
                      )}
                      {openingBrowser ? "正在打开…" : "打开 Microsoft 登录页"}
                    </button>
                  </div>
                  <p className="meta mt-3">
                    1. 确认页面中的一次性代码一致；2. 选择 Microsoft 账号并批准登录。完成后此窗口会自动继续。
                  </p>
                </>
              )}
            </div>

            {browserOpenFailure && (
              <div
                role="alert"
                className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius-medium)] border border-warning bg-sunken px-3.5 py-3 text-xs leading-5 text-warning"
              >
                <span className="flex min-w-0 flex-1 items-start gap-2">
                  <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                  <span className="min-w-0 break-words">
                    {browserOpenFailure}
                    {loginUrl && (
                      <code className="font-code mt-1 block break-all text-xs text-secondary">
                        {loginUrl}
                      </code>
                    )}
                  </span>
                </span>
                <div className="flex shrink-0 items-center gap-1.5">
                  {loginUrl && (
                    <button
                      type="button"
                      onClick={() => void handleCopyLoginUrl()}
                      className="button min-h-8 shrink-0 px-3 text-xs"
                    >
                      {copiedUrl ? (
                        <ClipboardCheck size={11} />
                      ) : (
                        <Clipboard size={11} />
                      )}
                      {copiedUrl ? "已复制" : "复制链接"}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => void handleOpenBrowser()}
                    disabled={openingBrowser}
                    className="button min-h-8 shrink-0 px-3 text-xs"
                  >
                    {openingBrowser ? (
                      <LoaderCircle size={11} className="animate-spin" />
                    ) : (
                      <ExternalLink size={11} />
                    )}
                    重试打开
                  </button>
                </div>
              </div>
            )}

            <ol className="mt-4 divide-y divide-border overflow-hidden rounded-[var(--radius-medium)] border border-border">
              {visibleAuthSteps.map((step, stepIndex) => {
                const done =
                  completed ||
                  (activeStepIndex >= 0 && stepIndex < activeStepIndex);
                const active =
                  !completed &&
                  activeStepIndex === stepIndex &&
                  !["failed", "cancelled"].includes(activeStage);
                return (
                  <li
                    key={step.label}
                    className={`flex items-center gap-3 px-3.5 py-2.5 ${
                      active ? "bg-sunken" : done ? "" : "text-tertiary"
                    }`}
                  >
                    <span
                      className={`grid size-7 shrink-0 place-items-center rounded-[var(--radius-small)] ${
                        done
                          ? "border border-border bg-surface text-success"
                          : active
                            ? "border border-border bg-surface text-primary"
                            : "border border-border text-tertiary"
                      }`}
                    >
                      {done ? (
                        <Check size={14} strokeWidth={2.4} />
                      ) : active ? (
                        <LoaderCircle size={14} className="animate-spin" />
                      ) : (
                        <span className="size-1.5 rounded-full bg-current" />
                      )}
                    </span>
                    <span
                      className={`min-w-0 flex-1 text-[13px] font-medium ${
                        done || active ? "text-primary" : "text-tertiary"
                      }`}
                    >
                      {step.label}
                    </span>
                    <span className="text-xs text-secondary">
                      {done ? "完成" : active ? "进行中" : "等待"}
                    </span>
                  </li>
                );
              })}
            </ol>

            {progress?.message && (
              <div
                aria-live="polite"
                className="mt-3 flex items-center gap-2 rounded-[var(--radius-small)] border border-border bg-sunken px-3.5 py-2.5 text-xs text-secondary"
              >
                {completing ? (
                  <LoaderCircle size={12} className="shrink-0 animate-spin" />
                ) : (
                  <CheckCircle2 size={12} className="shrink-0 text-success" />
                )}
                <span className="min-w-0 flex-1 truncate">{progress.message}</span>
              </div>
            )}

            <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-border pt-4">
              <span className="flex max-w-[350px] items-start gap-2 text-xs leading-5 text-secondary">
                <ShieldCheck size={14} className="mt-0.5 shrink-0" />
                Microsoft 永远不会要求你在此窗口输入密码。Refresh Token
                将在登录成功后写入 Windows 凭据管理器，不写入日志或配置文件。
              </span>
              <div className="flex shrink-0 items-center gap-2">
                <button
                  type="button"
                  onClick={() => void switchMode(mode === "browser" ? "device" : "browser")}
                  disabled={starting || openingBrowser}
                  className={secondaryButtonClass}
                >
                  {mode === "browser" ? (
                    <Smartphone size={13} />
                  ) : (
                    <Globe2 size={13} />
                  )}
                  {fallbackLabel}
                </button>
                <button
                  type="button"
                  onClick={closeDialog}
                  className="button"
                >
                  取消登录
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body,
  );
}
