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
  "flex h-10 items-center justify-center gap-2 rounded-[13px] border border-white/10 bg-white/[0.035] px-4 text-[10px] font-semibold text-white/58 transition hover:bg-white/[0.075] hover:text-white disabled:cursor-wait disabled:opacity-45";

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
      className="launch-overlay fixed inset-0 z-[86] grid place-items-center px-5 py-5"
      role="dialog"
      aria-modal="true"
      aria-labelledby="microsoft-login-title"
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label="关闭 Microsoft 登录窗口"
        className="absolute inset-0 cursor-default bg-[#020807]/80 backdrop-blur-[12px]"
        onClick={closeDialog}
      />

      <div className="launch-dialog-enter view-scroll relative max-h-[calc(100vh-36px)] w-full max-w-[650px] overflow-y-auto rounded-[30px] border border-white/13 bg-[#081410]/96 shadow-[0_42px_140px_rgba(0,0,0,.74),inset_0_1px_0_rgba(255,255,255,.1)] backdrop-blur-[34px]">
        <div className="relative overflow-hidden border-b border-white/[0.07] px-6 pt-6 pb-5">
          <div className="pointer-events-none absolute -top-24 -right-16 size-64 rounded-full bg-[#55dca8]/10 blur-[80px]" />
          <div className="pointer-events-none absolute -bottom-20 -left-12 size-52 rounded-full bg-[#b8ff80]/[0.065] blur-[70px]" />
          <button
            type="button"
            aria-label="关闭 Microsoft 登录窗口"
            onClick={closeDialog}
            className="absolute top-5 right-5 z-10 grid size-9 place-items-center rounded-full border border-white/11 bg-black/24 text-white/58 transition hover:bg-white/10 hover:text-white"
          >
            <X size={16} strokeWidth={1.8} />
          </button>
          <div className="relative flex items-start gap-4 pr-12">
            <span className="grid size-[52px] shrink-0 place-items-center rounded-[18px] border border-[#c8ff96]/18 bg-[#a8f57a]/8 text-[#d2ffa2] shadow-[0_16px_36px_rgba(0,0,0,.25)]">
              {mode === "browser" ? (
                <Globe2 size={23} strokeWidth={1.7} />
              ) : (
                <Smartphone size={23} strokeWidth={1.7} />
              )}
            </span>
            <div>
              <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.18em] text-[#c8fb98]/72">
                <span className="size-1.5 rounded-full bg-[#b8ff7f] shadow-[0_0_9px_#b8ff7f]" />
                {mode === "browser"
                  ? "MICROSOFT OAUTH / BROWSER PKCE"
                  : "MICROSOFT OAUTH / DEVICE CODE"}
              </div>
              <h2
                id="microsoft-login-title"
                className="mt-1.5 text-[24px] leading-tight font-semibold tracking-[-0.03em] text-white"
              >
                连接 Microsoft 账号
              </h2>
              <p className="mt-1.5 max-w-[470px] text-[10px] leading-5 text-white/42">
                {mode === "browser"
                  ? "登录将在系统默认浏览器中完成，授权后会自动返回 LUMEN；不会在此窗口要求输入密码。"
                  : "在另一台设备或浏览器中输入一次性代码完成授权，此窗口会自动等待验证结果。"}
              </p>
            </div>
          </div>
        </div>

        {error ? (
          <div className="px-6 pt-5 pb-6">
            <div className="rounded-[20px] border border-[#ff9585]/18 bg-[#ff7d6c]/[0.065] p-5">
              <span className="grid size-11 place-items-center rounded-[15px] bg-[#ff7d6c]/12 text-[#ffb2a7]">
                <AlertTriangle size={20} />
              </span>
              <h3 className="mt-3.5 text-[17px] font-semibold tracking-[-0.02em] text-white">
                无法完成 Microsoft 登录
              </h3>
              <p
                role="alert"
                className="mt-2 whitespace-pre-wrap text-[10px] leading-5 text-[#ffc7be]"
              >
                {error}
              </p>
              <p className="mt-2 text-[9px] leading-4 text-white/32">
                登录错误不会包含或显示任何 Access Token、Refresh Token 或密码。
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
                  className="h-11 rounded-[15px] border border-white/10 bg-white/[0.035] px-5 text-[11px] font-semibold text-white/64 transition hover:bg-white/[0.075] hover:text-white"
                >
                  关闭
                </button>
                <button
                  type="button"
                  onClick={retryLogin}
                  className="flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] transition hover:bg-[#c9ff98]"
                >
                  <RefreshCw size={14} />
                  {mode === "browser" ? "重试网页登录" : "重试设备代码登录"}
                </button>
              </div>
            </div>
          </div>
        ) : starting || (mode === "browser" ? !browserSession : !deviceSession) ? (
          <div className="flex h-[320px] flex-col items-center justify-center px-6 text-center">
            <span className="relative grid size-16 place-items-center rounded-[22px] border border-[#c8ff96]/16 bg-[#a8f57a]/7 text-[#d0ffa0]">
              <LoaderCircle size={27} className="animate-spin" />
              <span className="absolute -inset-1 rounded-[25px] border border-[#b8ff80]/12" />
            </span>
            <strong className="mt-4 text-[15px] font-semibold text-white/90">
              {mode === "browser"
                ? "正在创建浏览器登录会话"
                : "正在向 Microsoft 请求设备代码"}
            </strong>
            <span className="mt-1.5 text-[10px] text-white/38">
              {mode === "browser"
                ? "即将打开系统默认浏览器中的 Microsoft 官方登录页面…"
                : "即将显示一次性代码与官方登录页面…"}
            </span>
            <button
              type="button"
              onClick={closeDialog}
              className="mt-5 h-10 rounded-[13px] border border-white/10 bg-white/[0.035] px-5 text-[10px] font-semibold text-white/54 transition hover:bg-white/[0.075] hover:text-white"
            >
              取消
            </button>
          </div>
        ) : (
          <div className="px-6 pt-5 pb-6">
            <div className="rounded-[20px] border border-[#c8ff96]/14 bg-gradient-to-br from-[#a8f57a]/[0.075] to-[#4bc9a1]/[0.025] p-4">
              <div className="flex items-center justify-between gap-3">
                <span className="flex items-center gap-2 text-[9px] font-bold tracking-[0.15em] text-[#c9fb98]/72">
                  {mode === "browser" ? (
                    <Globe2 size={13} />
                  ) : (
                    <Smartphone size={13} />
                  )}
                  {mode === "browser"
                    ? "在系统浏览器中完成 Microsoft 登录"
                    : "在另一台设备或浏览器中完成登录"}
                </span>
                <span
                  className={`rounded-full border px-2.5 py-1 font-display text-[8px] font-bold ${
                    remainingSeconds > 0
                      ? "border-white/9 bg-black/18 text-white/48"
                      : "border-[#ff9b8c]/18 bg-[#ff7d6c]/8 text-[#ffb8ae]"
                  }`}
                >
                  {remainingSeconds > 0
                    ? `会话有效 ${formatCountdown(remainingSeconds)}`
                    : "会话可能已过期"}
                </span>
              </div>

              {mode === "browser" ? (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-4 rounded-[16px] border border-white/10 bg-[#04100c]/58 px-4 py-4">
                  <div className="flex min-w-0 items-center gap-3.5">
                    <span className="relative grid size-12 shrink-0 place-items-center rounded-[15px] border border-[#c8ff96]/14 bg-[#a8f57a]/8 text-[#d0ffa0]">
                      <Globe2 size={21} strokeWidth={1.7} />
                      <span className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-2 border-[#081410] bg-[#b8ff80]" />
                    </span>
                    <div className="min-w-0">
                      <strong className="block text-[12px] font-semibold text-white/88">
                        {browserOpened
                          ? "已在浏览器中打开 Microsoft 登录页面"
                          : "等待打开 Microsoft 登录页面"}
                      </strong>
                      <span className="mt-1 block text-[9px] leading-4 text-white/38">
                        请选择 Microsoft 账号并批准登录。授权完成后会自动返回
                        LUMEN 并更新正版档案。
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleOpenBrowser()}
                    disabled={openingBrowser}
                    className="flex h-10 shrink-0 items-center gap-2 rounded-[13px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-60"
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
                  <div className="mt-3 flex items-center justify-between gap-3 rounded-[16px] border border-white/10 bg-[#04100c]/58 px-4 py-3.5">
                    <div>
                      <span className="block text-[8px] font-bold tracking-[0.13em] text-white/28">
                        ONE-TIME CODE
                      </span>
                      <strong className="mt-1 block font-display text-[31px] leading-none font-bold tracking-[0.13em] text-white">
                        {deviceSession?.userCode}
                      </strong>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleCopyCode()}
                      className={`flex h-10 shrink-0 items-center gap-2 rounded-[13px] border px-3.5 text-[10px] font-semibold transition ${
                        copied
                          ? "border-[#c8ff96]/24 bg-[#a8f57a]/12 text-[#d4ffa7]"
                          : "border-white/10 bg-white/[0.045] text-white/62 hover:bg-white/[0.085] hover:text-white"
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
                      <span className="block text-[8px] font-bold tracking-[0.12em] text-white/28">
                        OFFICIAL VERIFICATION PAGE
                      </span>
                      <span className="mt-1 block truncate font-mono text-[10px] text-[#d6ffb0]">
                        {deviceSession?.verificationUri}
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleOpenBrowser()}
                      disabled={openingBrowser}
                      className="flex h-10 shrink-0 items-center gap-2 rounded-[13px] bg-[#b8ff80] px-4 text-[10px] font-bold text-[#0a1b13] transition hover:-translate-y-0.5 hover:bg-[#c9ff98] disabled:cursor-wait disabled:opacity-60"
                    >
                      {openingBrowser ? (
                        <LoaderCircle size={14} className="animate-spin" />
                      ) : (
                        <ExternalLink size={14} />
                      )}
                      {openingBrowser ? "正在打开…" : "打开 Microsoft 登录页"}
                    </button>
                  </div>
                  <p className="mt-2.5 text-[9px] leading-4 text-white/38">
                    1. 确认页面中的一次性代码一致；2. 选择 Microsoft 账号并批准登录。
                    完成后此窗口会自动继续。
                  </p>
                </>
              )}
            </div>

            {browserOpenFailure && (
              <div
                role="alert"
                className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-[15px] border border-[#ffcd86]/18 bg-[#ffbd75]/[0.06] px-3.5 py-3 text-[9px] leading-4 text-[#ffd9a8]"
              >
                <span className="flex min-w-0 flex-1 items-start gap-2">
                  <AlertTriangle size={13} className="mt-0.5 shrink-0" />
                  <span className="min-w-0 break-words">
                    {browserOpenFailure}
                    {loginUrl && (
                      <code className="mt-1 block truncate font-mono text-[8px] text-white/38">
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
                      className="flex h-8 shrink-0 items-center gap-1.5 rounded-[10px] border border-white/10 bg-black/18 px-2.5 text-[8px] font-semibold text-white/58 transition hover:bg-black/30 hover:text-white"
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
                    className="flex h-8 shrink-0 items-center gap-1.5 rounded-[10px] border border-[#ffcd86]/18 bg-black/18 px-2.5 text-[8px] font-semibold text-[#ffe0b7] transition hover:bg-black/30 disabled:opacity-45"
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

            <div className="mt-4 grid gap-1.5">
              {visibleAuthSteps.map((step, stepIndex) => {
                const done =
                  completed ||
                  (activeStepIndex >= 0 && stepIndex < activeStepIndex);
                const active =
                  !completed &&
                  activeStepIndex === stepIndex &&
                  !["failed", "cancelled"].includes(activeStage);
                return (
                  <div
                    key={step.label}
                    className={`flex items-center gap-3 rounded-[14px] border px-3.5 py-2.5 transition duration-300 ${
                      active
                        ? "border-white/11 bg-white/[0.055]"
                        : done
                          ? "border-transparent bg-transparent"
                          : "border-transparent bg-transparent opacity-35"
                    }`}
                  >
                    <span
                      className={`grid size-7 shrink-0 place-items-center rounded-[10px] ${
                        done
                          ? "bg-[#b7ff7f]/13 text-[#ceff9d]"
                          : active
                            ? "bg-white/[0.07] text-white/82"
                            : "bg-white/[0.035] text-white/34"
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
                    <span className="min-w-0 flex-1 text-[10px] font-medium text-white/74">
                      {step.label}
                    </span>
                    <span className="text-[8px] font-semibold tracking-[0.08em] text-white/32">
                      {done ? "完成" : active ? "进行中" : "等待"}
                    </span>
                  </div>
                );
              })}
            </div>

            {progress?.message && (
              <div
                aria-live="polite"
                className="mt-2.5 flex items-center gap-2 rounded-[13px] border border-white/[0.065] bg-black/16 px-3.5 py-2.5 text-[9px] text-white/42"
              >
                {completing ? (
                  <LoaderCircle size={12} className="shrink-0 animate-spin" />
                ) : (
                  <CheckCircle2 size={12} className="shrink-0 text-[#c9ff99]" />
                )}
                <span className="min-w-0 flex-1 truncate">{progress.message}</span>
              </div>
            )}

            <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.07] pt-4">
              <span className="flex max-w-[350px] items-start gap-2 text-[8px] leading-4 text-white/28">
                <ShieldCheck size={13} className="mt-0.5 shrink-0 text-[#c9ff99]" />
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
                  className="h-10 rounded-[13px] border border-white/10 bg-white/[0.035] px-4 text-[10px] font-semibold text-white/58 transition hover:bg-white/[0.075] hover:text-white"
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
