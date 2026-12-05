import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { toast } from "sonner";
import {
  Loader2,
  Folder,
  Zap,
  CheckCircle2,
  XCircle,
  Wallet,
  Github,
  ExternalLink,
  ChevronDown,
} from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogFooter,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { MenuSelect } from "@/components/ui/menu-select";
import {
  ModelPicker,
  MultiModelPicker,
} from "@/components/model-picker/ModelPicker";
import { cn } from "@/lib/utils";
import { isMac } from "@/lib/platform";
import { settingsApi } from "@/lib/api";
import {
  manageToolApi,
  managedToolId,
  TOOL_PROTOCOL,
  type PingResult,
  type CompatibilityResult,
  type ProtocolHint,
  type WorkBuddyEndpointStatus,
} from "@/lib/api/manageTool";
import {
  fetchOfoxModels,
  filterOfoxModelsByProtocol,
  filterOfoxModelsForAntigravity,
  filterOfoxModelsForOpenCode,
  filterOfoxModelsForWorkBuddy,
  type FetchedModel,
} from "@/lib/api/model-fetch";
import { readBoundTools, unbindTool } from "@/lib/bindTools";
import {
  ofoxBindApi,
  allowsBindingModelEdit,
  type ToolBindingStatus,
  type UnbindReport,
} from "@/lib/api/ofoxBind";
import type { InstallationStatus } from "@/lib/api/toolUpdates";
import { ToolBadge } from "@/components/tools/ToolBadge";
import { TOOL_META } from "@/config/toolMeta";
import { useOfoxApex } from "@/hooks/useOfoxApex";
import { useOfoxAuth } from "@/hooks/useOfoxAuth";
import { isOfoxBillingManager } from "@/lib/api/ofoxAuth";
import { ofoxWalletUrl } from "@/lib/ofoxUrls";
import {
  useModelSelection,
  savedMessageKey,
  useSaveModelSelection,
  filterModelsForNativeTool,
} from "@/hooks/useModelSelection";
import { useUninstallPreview } from "@/hooks/useUninstallPreview";
import type { ToolModelSnapshot } from "@/lib/api/modelSelection";

/** Subset of `ConsolePage`'s `BoundTool` that the dialog actually needs.
 *  Kept structural so we can call it with the full BoundTool object. */
export interface ManageToolTarget {
  id: string;
  abbr: string;
  label: string;
  color: string;
  version: string | null;
  installationKind?: "desktopApp" | "cli";
  installationStatus?: InstallationStatus;
  installationError?: string | null;
}

interface ManageToolDialogProps {
  /** Non-null = dialog is open and managing this tool. Null closes. */
  tool: ManageToolTarget | null;
  onOpenChange: (open: boolean) => void;
  /** Fired after a successful save or successful unbind so ConsolePage can
   *  refresh its list (status pill, monthly tokens, presence after unbind). */
  onChanged?: () => void;
  onUninstall?: () => void;
  /** Controlled dialogs have no Radix Trigger to restore keyboard focus to. */
  returnFocus?: HTMLElement | null;
}

function toolLabels(ids: string[]): string {
  return ids.map((id) => TOOL_META[id]?.label ?? id).join(", ");
}

/** One-line summary of an unbind result for the toast; paths/counts only. */
function describeUnbindResult(
  report: UnbindReport | null,
  t: TFunction,
): string | undefined {
  if (!report) return undefined;
  const parts: string[] = [];
  const changed = report.restoredKeys.length + report.removedKeys.length;
  if (report.sharedKeptBy.length > 0) {
    parts.push(
      t("unbind.resultShared", { others: toolLabels(report.sharedKeptBy) }),
    );
  } else if (report.legacy) {
    parts.push(t("unbind.resultLegacy"));
  } else if (report.alreadyUnbound) {
    parts.push(t("unbind.nothingToRestore"));
  } else if (report.exactFiles.length > 0) {
    parts.push(t("unbind.resultExact"));
  } else if (changed > 0) {
    parts.push(t("unbind.resultRestored", { count: changed }));
  }
  for (const warning of report.warnings) {
    parts.push(
      t(`unbind.warning.${warning.code}`, {
        defaultValue: "",
        keys: report.keptKeys.join(", "),
      }),
    );
  }
  if (report.keptKeys.length > 0)
    parts.push(t("uiCopy.keptChanges", { keys: report.keptKeys.join(", ") }));
  const text = parts.filter(Boolean).join(" ");
  return text || undefined;
}

function arraysEqual(left: string[], right: string[]): boolean {
  return (
    left.length === right.length &&
    left.every((value, index) => value === right[index])
  );
}

/**
 * Manage-bound-tool dialog launched from each row's "管理" button.
 *
 * Scope: per-tool model selection + path display + unbind. We deliberately
 * do NOT expose a provider switcher or API key field — when a tool is
 * "bound" in the OfoxAI sense, the active provider, base URL, and token
 * are managed by `bindTools()` / `ofox_bind_tool` and aren't user-editable
 * here. The model is the one knob users actually need.
 */
/**
 * Folded notes per tool, mostly how to save a model as the default inside the
 * agent itself: Ofox writes the same slot and follows that choice.
 */
const CONFIGURATION_NOTES: Record<string, string[]> = {
  chatgpt: [
    "modelCompatibility.chatgptCodexShared",
    "modelCompatibility.chatgptDefaultHint",
  ],
  claude: ["modelCompatibility.claudeRememberHint"],
  "claude-desktop": ["modelCompatibility.claudeDesktopRelaunch"],
  agy: ["modelCompatibility.agyNextLaunch"],
  codex: ["modelCompatibility.codexRememberHint"],
  gemini: ["modelCompatibility.geminiRememberHint"],
  opencode: ["modelCompatibility.openCodeProtocol"],
  pi: ["modelCompatibility.piRememberHint"],
  hermes: ["modelCompatibility.hermesRememberHint"],
  openclaw: ["modelCompatibility.openClawRememberHint"],
  dsh: ["modelCompatibility.dshRememberHint"],
};

export default function ManageToolDialog({
  tool,
  onOpenChange,
  onChanged,
  onUninstall,
  returnFocus,
}: ManageToolDialogProps) {
  const { t } = useTranslation();
  const open = !!tool;
  const uninstallPending = useRef(false);
  const uninstallPreview = useUninstallPreview(
    tool?.id === "codex" && tool.installationKind === "desktopApp"
      ? "chatgpt"
      : (tool?.id ?? null),
    open && !!onUninstall && tool?.installationStatus !== "notInstalled",
  );
  const snapshotQuery = useModelSelection(tool ? [tool.id] : [], open);
  const saveSelection = useSaveModelSelection();
  const [editSnapshot, setEditSnapshot] = useState<ToolModelSnapshot | null>(
    null,
  );
  const protocol = tool ? TOOL_PROTOCOL[tool.id] : undefined;
  const desktopCodex =
    tool?.id === "codex" && tool.installationKind === "desktopApp";
  // Codex（含 ChatGPT 的 Codex 模式）只能走 Responses，不做流式检测。
  const codexModels = !!tool && managedToolId(tool.id) === "codex";
  const projectUrl = tool ? TOOL_META[tool.id]?.projectUrl : undefined;
  const projectLinkLabel = tool
    ? TOOL_META[tool.id]?.projectLinkLabel
    : undefined;

  // Anchors the model-picker's Popover portal inside the dialog so its
  // CommandList stays scrollable. Radix Dialog wraps its content in
  // `react-remove-scroll` with the content node as the only "scroll shard";
  // any popover portaled to body falls outside the shard and has its wheel
  // events swallowed. Pointing the popover's `container` at this ref puts it
  // back inside the shard.
  // A ref's `.current` does not trigger a render. Keep the portal target in
  // state so the first open cannot accidentally portal to `document.body`.
  const [dialogContentNode, setDialogContentNode] =
    useState<HTMLDivElement | null>(null);

  // --- per-tool state ------------------------------------------------------
  // Reset every time we switch tools so the dialog never shows stale data
  // from a previous open.
  const [filePath, setFilePath] = useState<string | null>(null);
  const [filePathError, setFilePathError] = useState<string | null>(null);
  const [currentModel, setCurrentModel] = useState<string>("");
  const [draftModel, setDraftModel] = useState<string>("");
  const [currentModels, setCurrentModels] = useState<string[]>([]);
  const [protocolHints, setProtocolHints] = useState<ProtocolHint[]>([]);
  const [draftModels, setDraftModels] = useState<string[]>([]);
  // Re-saving an unchanged model is allowed only after the current value was
  // actually read — otherwise an empty draft would wipe the configured model.
  const [currentModelLoaded, setCurrentModelLoaded] = useState(false);
  const [models, setModels] = useState<FetchedModel[]>([]);
  const [modelsLoading, setModelsLoading] = useState(false);
  const [modelsError, setModelsError] = useState(false);
  const modelsRequest = useRef(0);
  const [workBuddyEndpointStatus, setWorkBuddyEndpointStatus] =
    useState<WorkBuddyEndpointStatus | null>(null);
  const [saving, setSaving] = useState(false);
  const [bindingStatus, setBindingStatus] = useState<ToolBindingStatus | null>(
    null,
  );
  const [restoring, setRestoring] = useState(false);
  const [unbindConfirming, setUnbindConfirming] = useState(false);
  const [unbindLoading, setUnbindLoading] = useState(false);
  const returnFocusToUnbind = useRef(false);
  const restoreUnbindFocus = useCallback((node: HTMLButtonElement | null) => {
    if (node && returnFocusToUnbind.current) {
      returnFocusToUnbind.current = false;
      node.focus();
    }
  }, []);
  // What the unbind would restore; null until loaded (or if the preview failed).
  const [unbindPreview, setUnbindPreview] = useState<UnbindReport | null>(null);
  // Connectivity probe — null means "未测试". The backend always resolves
  // with a PingResult, so we never put an exception here.
  const [pingResult, setPingResult] = useState<PingResult | null>(null);
  const [pingLoading, setPingLoading] = useState(false);
  const [compatibilityResults, setCompatibilityResults] = useState<
    CompatibilityResult[]
  >([]);
  const [compatibilityLoading, setCompatibilityLoading] = useState(false);
  const compatibilityRequest = useRef(0);
  const [workBuddyTestModel, setWorkBuddyTestModel] = useState("");
  const [workBuddyTestResult, setWorkBuddyTestResult] =
    useState<CompatibilityResult | null>(null);
  const [workBuddyTestLoading, setWorkBuddyTestLoading] = useState(false);
  const workBuddyTestRequest = useRef(0);
  const configurationReady = bindingStatus?.status === "configured";
  const credentialUnverified = bindingStatus?.status === "credentialUnverified";
  const modelWritable =
    allowsBindingModelEdit(bindingStatus?.status) &&
    editSnapshot?.canWrite !== false;
  const operationBusy =
    saving || restoring || unbindLoading || pingLoading || workBuddyTestLoading;

  // Today's stats (per-tool, midnight-local-time → now). null = 还没加载完。
  // 「今日统计」整段（含 today-stats fetch、loading state、cell renderer）已在
  // 用户要求下移除 —— ConsolePage 顶部 4 张卡 + 列表中「今日数据」列已经覆盖
  // 这部分信息，dialog 里再展示一遍只是冗余。

  // Initial load when the dialog opens for a given tool.
  useEffect(() => {
    if (!tool) return;
    let cancelled = false;

    setFilePath(null);
    setFilePathError(null);
    setCurrentModel("");
    setDraftModel("");
    setCurrentModels([]);
    setDraftModels([]);
    setCurrentModelLoaded(false);
    setEditSnapshot(null);
    setModels([]);
    setModelsLoading(tool.id === "workbuddy");
    setModelsError(false);
    modelsRequest.current += 1;
    setWorkBuddyEndpointStatus(null);
    setSaving(false);
    setBindingStatus(null);
    setRestoring(false);
    setUnbindConfirming(false);
    setUnbindLoading(false);
    setUnbindPreview(null);
    returnFocusToUnbind.current = false;
    setPingResult(null);
    setPingLoading(false);
    setCompatibilityResults([]);
    setCompatibilityLoading(false);
    compatibilityRequest.current += 1;
    setWorkBuddyTestModel("");
    setWorkBuddyTestResult(null);
    setWorkBuddyTestLoading(false);
    workBuddyTestRequest.current += 1;

    const loadPath = async () => {
      try {
        const path = await manageToolApi.getConfigFilePath(tool.id);
        if (!cancelled) setFilePath(path);
      } catch (e) {
        if (!cancelled) setFilePathError(String(e));
      }
    };
    const loadDetails = async () => {
      if (tool.id === "workbuddy") {
        const [catalog, endpoint] = await Promise.allSettled([
          fetchOfoxModels("openai"),
          manageToolApi.getWorkBuddyEndpointStatus(),
        ]);
        if (cancelled) return;
        if (catalog.status === "fulfilled") {
          setModels(filterOfoxModelsForWorkBuddy(catalog.value));
        } else setModelsError(true);
        if (endpoint.status === "fulfilled")
          setWorkBuddyEndpointStatus(endpoint.value);
        setModelsLoading(false);
      } else if (tool.id === "opencode") {
        const hints = await manageToolApi
          .getOpenCodeProtocolHints()
          .catch(() => []);
        if (!cancelled) setProtocolHints(hints);
      }
    };
    void loadPath();
    void loadDetails();

    return () => {
      cancelled = true;
    };
  }, [tool]);

  // Freeze the initial revision while editing. Event refreshes never overwrite a draft.
  useEffect(() => {
    if (!tool || editSnapshot) return;
    const snapshot = snapshotQuery.data?.tools.find(
      (item) => item.toolId === tool.id,
    );
    if (!snapshot) return;
    setEditSnapshot(snapshot);
    setBindingStatus(snapshot.binding);
    if (snapshot.managedSelection.kind === "models") {
      setCurrentModels(snapshot.managedSelection.models);
      setDraftModels(snapshot.managedSelection.models);
    } else {
      setCurrentModel(snapshot.managedSelection.model);
      setDraftModel(snapshot.managedSelection.model);
    }
    setCurrentModelLoaded(true);
  }, [tool, editSnapshot, snapshotQuery.data]);

  // 模型列表在打开窗口时就加载（见下面的 effect），不让用户去点刷新。WorkBuddy
  // 在上面的初始加载里一起取，因为它的当前值要和兼容目录对上。加载失败时在
  // 选择框下面说明并给出「重试」，重试跳过缓存。
  //
  // Codex CLI 强绑 responses 协议（codex_config.rs 里 wire_api="responses"
  // 是硬编码），选到只支持 chat/completions 的模型会导致 CLI 报
  // `wire_api not supported`——按端点二次过滤，UI 层就不给用户选到
  // 不兼容的模型。其他固定 Chat 客户端也按端点过滤。
  // OpenCode 和 WorkBuddy 一样让用户选一组模型（OpenCode 的 `/model` 能在条目里的
  // 模型之间切换）。OpenCode 的协议由后端按每个模型分别检测，界面不单独检测。
  const multiModel = tool?.id === "workbuddy" || tool?.id === "opencode";
  const requiredEndpoint =
    tool && ["codex", "chatgpt", "grok"].includes(tool.id)
      ? "/v1/responses"
      : tool && ["openclaw", "hermes", "kimi", "copilot"].includes(tool.id)
        ? "/v1/chat/completions"
        : undefined;
  const fetchModels = useCallback(
    async (forceRefresh = false) => {
      if (!protocol) return;
      const request = ++modelsRequest.current;
      setModelsLoading(true);
      setModelsError(false);
      try {
        const all = await fetchOfoxModels(protocol, forceRefresh);
        if (request !== modelsRequest.current) return;
        setModels(
          // 能输出文字且带工具调用的模型都能选（含 Claude、Gemini），图片、视频生成
          // 模型不列出来。WorkBuddy 只走 chat；OpenCode chat、responses 都行。
          tool?.id === "agy"
            ? filterOfoxModelsForAntigravity(all)
            : tool?.id === "workbuddy"
              ? filterOfoxModelsForWorkBuddy(all)
              : tool?.id === "pi" || tool?.id === "dsh"
                ? filterModelsForNativeTool(all)
                : multiModel
                  ? filterOfoxModelsForOpenCode(all)
                  : filterOfoxModelsByProtocol(
                      all,
                      protocol,
                      requiredEndpoint,
                    ).filter(
                      (model) =>
                        tool?.id !== "claude-desktop" ||
                        /^(anthropic\/)?claude-(sonnet|opus|haiku)-/.test(
                          model.id,
                        ),
                    ),
        );
      } catch (e) {
        console.error("[ManageToolDialog] fetchOfoxModels failed", e);
        if (request === modelsRequest.current) setModelsError(true);
      } finally {
        if (request === modelsRequest.current) setModelsLoading(false);
      }
    },
    [protocol, requiredEndpoint, multiModel, tool?.id],
  );

  useEffect(() => {
    if (!tool || tool.id === "workbuddy" || desktopCodex) return;
    void fetchModels();
  }, [tool, desktopCodex, fetchModels]);

  const runCompatibility = useCallback(
    async (forceRetest: boolean) => {
      const request = ++compatibilityRequest.current;
      setCompatibilityResults([]);
      const ids = codexModels
        ? []
        : tool?.id === "opencode" && draftModel
          ? [draftModel]
          : draftModel && draftModel !== currentModel
            ? [draftModel]
            : [];
      if (!tool || !configurationReady || ids.length === 0) {
        setCompatibilityLoading(false);
        return;
      }
      setCompatibilityLoading(true);
      const results: CompatibilityResult[] = [];
      for (const id of ids) {
        try {
          results.push(
            await manageToolApi.checkCompatibility(tool.id, id, forceRetest),
          );
        } catch {
          results.push({
            app: tool.id,
            model: id,
            protocol: null,
            status: "inconclusive",
            source: "probe",
            reason: t("modelCompatibility.requestFailed"),
          });
        }
        if (request !== compatibilityRequest.current) return;
        setCompatibilityResults([...results]);
      }
      if (request === compatibilityRequest.current)
        setCompatibilityLoading(false);
    },
    [tool?.id, draftModel, currentModel, codexModels, configurationReady, t],
  );

  useEffect(() => {
    if (multiModel) return;
    void runCompatibility(false);
    return () => {
      compatibilityRequest.current += 1;
    };
  }, [runCompatibility, multiModel]);

  useEffect(() => {
    if (!multiModel || draftModels.includes(workBuddyTestModel)) return;
    workBuddyTestRequest.current += 1;
    setWorkBuddyTestModel(draftModels[0] ?? "");
    setWorkBuddyTestResult(null);
    setWorkBuddyTestLoading(false);
  }, [draftModels, multiModel, workBuddyTestModel]);

  const handleWorkBuddyTest = useCallback(async () => {
    if (
      !tool ||
      !multiModel ||
      !workBuddyTestModel ||
      !configurationReady ||
      operationBusy
    )
      return;
    const request = ++workBuddyTestRequest.current;
    setWorkBuddyTestLoading(true);
    setWorkBuddyTestResult(null);
    try {
      const result = await manageToolApi.checkCompatibility(
        tool.id,
        workBuddyTestModel,
        true,
      );
      if (request === workBuddyTestRequest.current)
        setWorkBuddyTestResult(result);
    } catch {
      if (request === workBuddyTestRequest.current) {
        setWorkBuddyTestResult({
          app: tool.id,
          model: workBuddyTestModel,
          protocol: null,
          status: "inconclusive",
          source: "probe",
          reason: t("modelCompatibility.requestFailed"),
        });
      }
    } finally {
      if (request === workBuddyTestRequest.current)
        setWorkBuddyTestLoading(false);
    }
  }, [
    tool,
    multiModel,
    workBuddyTestModel,
    configurationReady,
    operationBusy,
    t,
  ]);

  const handleOpenFolder = useCallback(async () => {
    if (!tool) return;
    try {
      await settingsApi.openConfigFolder(managedToolId(tool.id));
    } catch (e) {
      toast.error(t("uiCopy.folderFailed", { value1: String(e) }));
    }
  }, [tool]);

  const handleOpenProject = useCallback(async () => {
    if (!projectUrl) return;
    try {
      await settingsApi.openExternal(projectUrl);
    } catch (e) {
      toast.error(t("uiCopy.projectFailed", { value1: String(e) }));
    }
  }, [projectUrl]);

  const isDirty = multiModel
    ? !arraysEqual(draftModels, currentModels)
    : draftModel !== currentModel;

  const handleSave = useCallback(async () => {
    if (!tool || !modelWritable || operationBusy) return;
    const workBuddy = tool.id === "workbuddy";
    if (!isDirty && !currentModelLoaded) return;
    let savedCount = draftModels.length;
    setSaving(true);
    try {
      if (!editSnapshot) return;
      if (multiModel && draftModels.length === 0)
        throw new Error(t("modelExperience.chooseModels"));
      if (
        workBuddy &&
        draftModels.some((id) => !models.some((model) => model.id === id))
      ) {
        throw new Error(t("modelExperience.missingCatalogModels"));
      }
      if (!multiModel && !draftModel.trim()) {
        throw new Error(t("modelExperience.chooseModel"));
      }
      const report = await saveSelection.mutateAsync({
        tool: tool.id,
        selection: multiModel
          ? { kind: "models", models: draftModels }
          : { kind: "single", model: draftModel },
        expectedRevision: editSnapshot.revision,
      });
      setEditSnapshot(report.snapshot);
      if (report.snapshot.managedSelection.kind === "models") {
        setCurrentModels(report.snapshot.managedSelection.models);
        savedCount = report.snapshot.managedSelection.models.length;
      } else setCurrentModel(report.snapshot.managedSelection.model);
      if (report.skipped.length) {
        toast.warning(
          t("modelExperience.skippedModels", {
            names: report.skipped
              .map((item) => `${item.id}: ${item.reason}`)
              .join("; "),
          }),
        );
      }
      toast.success(
        t(
          multiModel ? "modelExperience.modelsSaved" : savedMessageKey(tool.id),
          { count: savedCount },
        ),
      );
      onChanged?.();
      // Close on success — mirrors handleUnbind's收尾 sequence and
      // matches the pattern users expect from a save action. Failures
      // keep the dialog open so the user can fix and retry.
      onOpenChange(false);
    } catch (e) {
      toast.error(t("modelExperience.saveFailed", { error: String(e) }));
    } finally {
      setSaving(false);
    }
  }, [
    tool,
    draftModel,
    currentModel,
    isDirty,
    currentModelLoaded,
    modelWritable,
    operationBusy,
    draftModels,
    models,
    editSnapshot,
    multiModel,
    saveSelection,
    t,
    onChanged,
    onOpenChange,
  ]);

  const handleApplyProtocolHints = useCallback(async () => {
    if (tool?.id !== "opencode" || !modelWritable || operationBusy) return;
    setSaving(true);
    try {
      if (!editSnapshot) return;
      const report = await saveSelection.mutateAsync({
        tool: tool.id,
        selection: { kind: "models", models: currentModels },
        expectedRevision: editSnapshot.revision,
      });
      setEditSnapshot(report.snapshot);
      const saved =
        report.snapshot.managedSelection.kind === "models"
          ? report.snapshot.managedSelection.models
          : report.saved;
      setCurrentModels(saved);
      setDraftModels(saved);
      setProtocolHints(
        await manageToolApi.getOpenCodeProtocolHints().catch(() => []),
      );
      toast.success(t("modelCompatibility.openCodeHintApplied"));
      onChanged?.();
    } catch (e) {
      toast.error(t("modelExperience.saveFailed", { error: String(e) }));
    } finally {
      setSaving(false);
    }
  }, [
    tool?.id,
    modelWritable,
    operationBusy,
    currentModels,
    onChanged,
    t,
    editSnapshot,
    saveSelection,
  ]);

  const probeModel =
    tool?.id === "opencode" ? (draftModels[0] ?? "") : draftModel;

  /**
   * Probe the OfoxAI gateway end-to-end with the currently-drafted model.
   *
   * Pings *draft*, not saved — so the user can vet a model choice before
   * committing it (the bound provider's settings_config is still pointing
   * at whatever was saved last). The backend never rejects on HTTP errors;
   * it folds them into `PingResult.error`, which we render verbatim.
   *
   * Each click runs a fresh request — no caching. Latency varies enough
   * (cold starts, model warm-up) that a stale "✓ 1.2s" is misleading.
   */
  const handlePing = useCallback(async () => {
    if (!tool || !configurationReady || operationBusy) return;
    if (!probeModel) {
      toast.error(t("uiCopy.selectModel"));
      return;
    }
    setPingLoading(true);
    setPingResult(null);
    try {
      const result = await manageToolApi.pingModel(tool.id, probeModel);
      setPingResult(result);
    } catch (e) {
      // Tauri-level failure (invalid app, IPC error, …) — wrap into the same
      // shape so the UI doesn't have to handle two failure paths.
      setPingResult({
        success: false,
        latencyMs: 0,
        statusCode: null,
        error: String(e),
      });
    } finally {
      setPingLoading(false);
    }
  }, [tool, probeModel, configurationReady, operationBusy]);

  const handleRestore = useCallback(async () => {
    if (!tool || bindingStatus?.status !== "missing" || operationBusy) return;
    setRestoring(true);
    try {
      const stillBound = readBoundTools().filter((id) => id !== tool.id);
      await ofoxBindApi.restore(tool.id, stillBound);
      toast.success(t("toolLifecycle.restoreSucceeded", { tool: tool.label }));
      onChanged?.();
      onOpenChange(false);
    } catch (e) {
      toast.error(t("toolLifecycle.restoreFailed", { error: String(e) }));
    } finally {
      setRestoring(false);
    }
  }, [tool, bindingStatus?.status, operationBusy, onChanged, onOpenChange, t]);

  const handleUnbind = useCallback(async () => {
    if (!tool || operationBusy) return;
    if (!unbindConfirming) {
      // First click → arm the confirm state and show what will be restored
      // before the second click commits.
      setUnbindLoading(true);
      try {
        const stillBound = readBoundTools().filter((id) => id !== tool.id);
        setUnbindPreview(await ofoxBindApi.unbindPreview(tool.id, stillBound));
      } catch (e) {
        // A failed preview must not block unbinding; the panel falls back to
        // the generic description.
        console.warn("[ManageToolDialog] unbind preview failed", e);
        setUnbindPreview(null);
      } finally {
        setUnbindLoading(false);
        setUnbindConfirming(true);
      }
      return;
    }
    setUnbindLoading(true);
    try {
      const report = await unbindTool(tool.id);
      const message = t("unbind.success", { tool: tool.label });
      const description = describeUnbindResult(report, t);
      if (report?.legacy) {
        toast.warning(message, { description, duration: 10_000 });
      } else {
        toast.success(message, { description });
      }
      onChanged?.();
      onOpenChange(false);
    } catch (e) {
      toast.error(t("unbind.failed", { error: String(e) }));
      returnFocusToUnbind.current = true;
      setUnbindConfirming(false);
    } finally {
      setUnbindLoading(false);
    }
  }, [tool, unbindConfirming, operationBusy, onChanged, onOpenChange, t]);

  const hasIncompatible = compatibilityResults.some(
    (result) => result.status === "incompatible",
  );
  // 只有确定不兼容才拦保存；查不出结果（余额、鉴权、网络等）照常保存。
  const compatibilityReady =
    multiModel ||
    codexModels ||
    credentialUnverified ||
    (!compatibilityLoading &&
      !hasIncompatible &&
      (!draftModel ||
        draftModel === currentModel ||
        compatibilityResults[0]?.model === draftModel));
  const catalogModelIds = new Set(models.map((model) => model.id));
  const workBuddyMissingIds = draftModels.filter(
    (id) => !catalogModelIds.has(id),
  );
  const workBuddyCatalogReady =
    !modelsLoading &&
    !modelsError &&
    draftModels.length > 0 &&
    workBuddyMissingIds.length === 0;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        ref={setDialogContentNode}
        onCloseAutoFocus={(event) => {
          if (uninstallPending.current) {
            event.preventDefault();
            uninstallPending.current = false;
            onUninstall?.();
          } else if (
            returnFocus?.isConnected &&
            returnFocus.getClientRects().length > 0 &&
            !returnFocus.closest("[hidden], [inert]") &&
            !returnFocus.matches(":disabled, [aria-disabled='true']") &&
            getComputedStyle(returnFocus).visibility === "visible"
          ) {
            event.preventDefault();
            returnFocus.focus({ preventScroll: true });
          }
        }}
        className="w-[calc(100vw-2rem)] max-w-[560px] gap-0 p-0"
        aria-describedby={undefined}
      >
        {tool && (
          <>
            <DialogHeader className="flex-row items-center gap-3 space-y-0 px-5 py-4">
              <ToolBadge toolId={tool.id} size={36} rounded="xl" />
              <div className="min-w-0 flex-1 text-left">
                <DialogTitle className="truncate text-[16px] font-semibold text-ink">
                  {tool.label}
                </DialogTitle>
                <div className="truncate text-[12px] text-ink-muted">
                  {tool.version
                    ? `${TOOL_META[tool.id]?.launchKind === "desktopApp" || tool.installationKind === "desktopApp" ? `${t("toolLifecycle.desktopApp")} · ` : ""}v${tool.version}`
                    : t(
                        tool.installationStatus === "installed"
                          ? "toolLifecycle.versionUnknown"
                          : "toolLifecycle.noInstallationDetected",
                      )}
                </div>
              </div>
              {projectUrl && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => void handleOpenProject()}
                  aria-label={t("uiCopy.viewProject", {
                    value1: tool.label,
                    value2: projectLinkLabel,
                  })}
                  title={t("uiCopy.viewProject", {
                    value1: tool.label,
                    value2: projectLinkLabel,
                  })}
                  className="shrink-0 text-ink-muted"
                >
                  {projectLinkLabel === "GitHub" ? (
                    <Github className="mr-1.5 h-4 w-4" />
                  ) : (
                    <ExternalLink className="mr-1.5 h-4 w-4" />
                  )}
                  {projectLinkLabel}
                </Button>
              )}
            </DialogHeader>

            <div
              hidden={unbindConfirming}
              className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4"
            >
              {snapshotQuery.isError && (
                <div
                  role="alert"
                  className="rounded-md border border-destructive/30 p-3 text-[12px] text-destructive"
                >
                  {t("modelExperience.stateFailed")}{" "}
                  <button
                    type="button"
                    className="underline"
                    onClick={() => void snapshotQuery.refetch()}
                  >
                    {t("modelExperience.retry")}
                  </button>
                </div>
              )}
              {tool.id === "chatgpt" && editSnapshot && (
                <p className="text-[12px] text-ink-muted">
                  {t("modelExperience.observed", {
                    model:
                      editSnapshot.observedSelection.model ||
                      t("modelExperience.unknown"),
                  })}{" "}
                  · {t("modelExperience.writableDefault")}
                </p>
              )}
              {!!editSnapshot?.scopeModels?.length && !currentModel && (
                <p className="text-[12px] text-ink-muted">
                  {t("modelExperience.mixedScopes")}
                </p>
              )}
              {((tool.installationStatus &&
                tool.installationStatus !== "installed") ||
                tool.installationError) && (
                <div
                  role="status"
                  className="rounded-md border border-line bg-muted/20 p-3 text-[12px]"
                >
                  <p>
                    {t(
                      tool.installationStatus === "notInstalled"
                        ? "toolLifecycle.boundNotInstalled"
                        : tool.installationStatus === "installed"
                          ? "toolLifecycle.installationBroken"
                          : "toolLifecycle.detectionFailed",
                    )}
                  </p>
                  {tool.installationError && (
                    <p className="mt-1 break-words text-ink-muted">
                      {tool.installationError}
                    </p>
                  )}
                </div>
              )}
              {!configurationReady && (
                <div
                  role="status"
                  className="space-y-2 rounded-md border border-brand/30 bg-warn-soft p-3 text-[12px] "
                >
                  <p>
                    {t(
                      bindingStatus
                        ? `toolLifecycle.configuration.${bindingStatus.status}`
                        : "toolLifecycle.configuration.loading",
                    )}
                  </p>
                  {bindingStatus?.missingFiles.map((path) => (
                    <code key={path} className="block break-all text-[11px]">
                      {path}
                    </code>
                  ))}
                  {bindingStatus?.modifiedFields.map((field) => (
                    <code key={field} className="block break-all text-[11px]">
                      {field === "current-provider"
                        ? t("toolLifecycle.configuration.currentProvider")
                        : field === "claude-credential-unverified"
                          ? t(
                              "toolLifecycle.configuration.credentialUnverified",
                            )
                          : field}
                    </code>
                  ))}
                  {bindingStatus?.status === "missing" && (
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => void handleRestore()}
                      disabled={operationBusy}
                      variant="primary"
                    >
                      {restoring && (
                        <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                      )}
                      {t(
                        restoring
                          ? "toolLifecycle.restoringBinding"
                          : "toolLifecycle.restoreBinding",
                      )}
                    </Button>
                  )}
                </div>
              )}
              {!!bindingStatus?.envOverrides.length && (
                <div
                  role="status"
                  className="space-y-2 rounded-md border border-brand/30 bg-warn-soft p-3 text-[12px] "
                >
                  <p>
                    {t("toolLifecycle.envOverride.title", { tool: tool.label })}
                  </p>
                  {bindingStatus.envOverrides.map((found) => (
                    <p
                      key={`${found.name}-${found.scope}-${found.location}`}
                      className="flex flex-wrap items-center gap-x-2 text-[11px]"
                    >
                      <code>{found.name}</code>
                      <span className="text-ink-muted">
                        {found.scope === "file"
                          ? found.location
                          : t(`toolLifecycle.envOverride.scope.${found.scope}`)}
                      </span>
                    </p>
                  ))}
                  {bindingStatus.envOverrides.some(
                    (found) => found.scope !== "file",
                  ) && <p>{t("toolLifecycle.envOverride.fixWindows")}</p>}
                  {bindingStatus.envOverrides.some(
                    (found) => found.scope === "file",
                  ) && <p>{t("toolLifecycle.envOverride.fixShell")}</p>}
                </div>
              )}
              {/* ---- Model ---- */}
              <section
                aria-labelledby="manage-model-heading"
                className="space-y-3 rounded-xl border border-line-2 p-4"
              >
                <Label
                  id="manage-model-heading"
                  htmlFor="manage-model"
                  className="block text-[13px]"
                >
                  {t("uiCopy.model")}
                </Label>
                {protocol && !desktopCodex && multiModel ? (
                  <>
                    <MultiModelPicker
                      id="manage-model"
                      selectedIds={draftModels}
                      onChange={setDraftModels}
                      models={models}
                      loading={modelsLoading}
                      onFetch={fetchModels}
                      portalContainer={dialogContentNode}
                      disabled={
                        !modelWritable || !currentModelLoaded || operationBusy
                      }
                      summary={
                        tool.id === "opencode"
                          ? t("modelPicker.availableCount", {
                              count: models.length,
                            })
                          : undefined
                      }
                    />
                    {tool.id === "opencode" &&
                      protocolHints.length > 0 &&
                      !isDirty && (
                        <div className="flex items-center justify-between gap-3 rounded-md border border-warn/30 bg-warn-soft p-3 text-[11px]">
                          <span>
                            {t("modelCompatibility.openCodeHint", {
                              count: protocolHints.length,
                              names: protocolHints
                                .map(
                                  (hint) =>
                                    `${hint.id} → ${
                                      hint.suggested === "responses"
                                        ? "Responses"
                                        : "Chat"
                                    }`,
                                )
                                .join("、"),
                            })}
                          </span>
                          <Button
                            type="button"
                            size="sm"
                            variant="secondary"
                            className="h-7 shrink-0 px-2 text-[11px]"
                            disabled={operationBusy}
                            onClick={() => void handleApplyProtocolHints()}
                          >
                            {t("modelCompatibility.openCodeHintApply")}
                          </Button>
                        </div>
                      )}
                    {workBuddyEndpointStatus &&
                      (workBuddyEndpointStatus.externallyModified ||
                        workBuddyEndpointStatus.configuredUrls.some(
                          (url) => url !== workBuddyEndpointStatus.expectedUrl,
                        )) && (
                        <div className="space-y-1 rounded-md border border-danger/30 bg-muted/20 p-3 text-[11px]">
                          <p className="font-medium">
                            {t(
                              "modelCompatibility.workBuddyConfiguredEndpoint",
                            )}
                          </p>
                          {workBuddyEndpointStatus.configuredUrls.map((url) => (
                            <code
                              key={url}
                              className="block break-all"
                              title={url}
                            >
                              {url}
                            </code>
                          ))}
                          <p className="break-all text-ink-muted">
                            {t("modelCompatibility.workBuddyExpectedEndpoint")}:{" "}
                            {workBuddyEndpointStatus.expectedUrl}
                          </p>
                          <p className="text-danger">
                            {t("modelCompatibility.workBuddyEndpointMismatch")}
                          </p>
                        </div>
                      )}
                    {!modelsLoading && modelsError && (
                      <ModelsLoadError
                        message={
                          tool.id === "workbuddy"
                            ? t("modelCompatibility.workBuddyCatalogFailed")
                            : t("modelCatalog.loadFailed")
                        }
                        onRetry={() => void fetchModels(true)}
                      />
                    )}
                    {tool.id === "workbuddy" &&
                      !modelsLoading &&
                      !modelsError &&
                      workBuddyMissingIds.length > 0 && (
                        <p className="text-[11px] text-danger">
                          {t("modelCompatibility.workBuddyMissingCatalog")}
                        </p>
                      )}
                  </>
                ) : protocol && !desktopCodex ? (
                  <>
                    <ModelPicker
                      id="manage-model"
                      value={draftModel}
                      disabled={
                        !modelWritable || !currentModelLoaded || operationBusy
                      }
                      onChange={setDraftModel}
                      models={models}
                      loading={modelsLoading}
                      onFetch={fetchModels}
                      portalContainer={dialogContentNode}
                    />
                    {!modelsLoading && modelsError && (
                      <ModelsLoadError
                        message={t("modelCatalog.loadFailed")}
                        onRetry={() => void fetchModels(true)}
                      />
                    )}
                  </>
                ) : (
                  <div className="rounded-md border border-dashed border-line px-3 py-2 text-[12px] text-ink-muted">
                    {desktopCodex
                      ? t("modelCompatibility.desktopCodex")
                      : t("uiCopy.noModelManagement")}
                  </div>
                )}
                {/* 只在检查中和确定不兼容时出现；查不出结果的情况（余额、
                    鉴权、网络等）用户没法据此决定，不显示也不拦保存。 */}
                {configurationReady &&
                  isDirty &&
                  !codexModels &&
                  !multiModel &&
                  (compatibilityLoading ? (
                    <p className="flex items-center gap-1.5 text-[12px] text-ink-muted">
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      {t("modelCompatibility.checkingModel")}
                    </p>
                  ) : (
                    compatibilityResults
                      .filter((result) => result.status === "incompatible")
                      .map((result) => (
                        <p
                          key={result.model}
                          className="text-[12px] text-danger"
                        >
                          {t("modelCompatibility.incompatibleModel", {
                            model: result.model,
                            tool: tool.label,
                            reason:
                              result.reason === "output_text.annotations"
                                ? t("modelCompatibility.grokMissingAnnotations")
                                : (result.reason ??
                                  t("modelCompatibility.incompatibleFallback")),
                          })}
                        </p>
                      ))
                  ))}
                {!!CONFIGURATION_NOTES[tool.id] && (
                  <details className="group border-t border-line-2 pt-2.5">
                    <summary className="flex cursor-pointer list-none items-center justify-between gap-2 rounded-sm text-[12px] text-ink-muted outline-none hover:text-ink focus-visible:ring-2 focus-visible:ring-brand [&::-webkit-details-marker]:hidden">
                      {t("toolsManage.configurationNotes")}
                      <ChevronDown
                        aria-hidden="true"
                        className="h-3.5 w-3.5 shrink-0 transition-transform group-open:rotate-180"
                      />
                    </summary>
                    <div className="space-y-2 pt-2.5 text-[12px] leading-relaxed text-ink-muted">
                      {CONFIGURATION_NOTES[tool.id].map((key) => (
                        <p key={key}>{t(key)}</p>
                      ))}
                    </div>
                  </details>
                )}
              </section>

              {/* ---- Config file ---- */}
              <section
                aria-labelledby="manage-config-heading"
                className="space-y-3 rounded-xl border border-line-2 p-4"
              >
                <h3
                  id="manage-config-heading"
                  className="text-[13px] font-medium"
                >
                  {t("uiCopy.configFile")}
                </h3>
                <div className="flex items-center gap-2">
                  <code
                    className={cn(
                      "min-w-0 flex-1 truncate rounded-md bg-muted/40 px-3 py-2 text-[12px]",
                      filePathError ? "text-danger" : "text-ink",
                    )}
                    role={filePathError ? "alert" : undefined}
                    title={filePath ?? filePathError ?? ""}
                  >
                    {filePath ?? filePathError ?? t("uiCopy.loading")}
                  </code>
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={handleOpenFolder}
                  >
                    <Folder className="mr-1 h-3.5 w-3.5" />
                    {isMac() ? t("uiCopy.openFinder") : t("uiCopy.openFolder")}
                  </Button>
                </div>
              </section>

              {/* WorkBuddy checks one chosen stream on demand. Other tools
                  keep their separate, optional 1-token connectivity ping. */}
              {multiModel ? (
                <section
                  aria-labelledby="manage-connection-heading"
                  className="space-y-3 rounded-xl border border-line-2 p-4"
                >
                  <Label
                    id="manage-connection-heading"
                    htmlFor="workbuddy-test-model"
                    className="block text-[13px]"
                  >
                    {t("modelCompatibility.title")}
                  </Label>
                  <div className="flex gap-2">
                    <MenuSelect
                      id="workbuddy-test-model"
                      aria-label={t(
                        tool.id === "opencode"
                          ? "modelCompatibility.openCodeTestModel"
                          : "modelCompatibility.workBuddyTestModel",
                      )}
                      value={workBuddyTestModel}
                      onChange={(value) => {
                        workBuddyTestRequest.current += 1;
                        setWorkBuddyTestModel(value);
                        setWorkBuddyTestResult(null);
                        setWorkBuddyTestLoading(false);
                      }}
                      options={draftModels.map((id) => ({
                        value: id,
                        label: id,
                      }))}
                      placeholder="—"
                      searchable={draftModels.length > 8}
                      searchPlaceholder={t("modelPicker.searchModel")}
                      disabled={draftModels.length === 0}
                      width={262}
                      triggerClassName="min-w-0 max-w-none flex-1"
                    />
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => void handleWorkBuddyTest()}
                      disabled={
                        !configurationReady ||
                        !workBuddyTestModel ||
                        operationBusy
                      }
                    >
                      {workBuddyTestLoading && (
                        <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                      )}
                      {workBuddyTestLoading
                        ? t("modelCompatibility.checking")
                        : t("modelCompatibility.workBuddyTest")}
                    </Button>
                  </div>
                  {workBuddyTestResult && (
                    <div
                      className={cn(
                        "rounded-md border px-3 py-2 text-[12px]",
                        workBuddyTestResult.status === "compatible"
                          ? "border-ok/30 text-ok"
                          : workBuddyTestResult.status === "incompatible"
                            ? "border-danger/30 text-danger"
                            : "border-line text-ink-muted",
                      )}
                    >
                      {workBuddyTestResult.model}:{" "}
                      {workBuddyTestResult.status === "incompatible"
                        ? t(
                            tool.id === "opencode"
                              ? "modelCompatibility.openCodeIncompatible"
                              : "modelCompatibility.workBuddyIncompatible",
                          )
                        : t(`modelCompatibility.${workBuddyTestResult.status}`)}
                      {tool.id === "opencode" &&
                        workBuddyTestResult.status === "compatible" &&
                        workBuddyTestResult.protocol &&
                        ` · ${
                          workBuddyTestResult.protocol === "responses"
                            ? "Responses"
                            : "Chat Completions"
                        }`}
                      {workBuddyTestResult.reason &&
                        ` · ${workBuddyTestResult.reason}`}
                    </div>
                  )}
                </section>
              ) : (
                <section
                  aria-labelledby="manage-connection-heading"
                  className="space-y-3 rounded-xl border border-line-2 p-4"
                >
                  <div className="flex items-center justify-between">
                    <h3
                      id="manage-connection-heading"
                      className="text-[13px] font-medium"
                    >
                      {t("uiCopy.connectivity")}
                    </h3>
                    <Button
                      type="button"
                      size="sm"
                      onClick={handlePing}
                      disabled={
                        !configurationReady ||
                        operationBusy ||
                        !protocol ||
                        !probeModel
                      }
                      className="bg-brand text-brand-on shadow-sm hover:bg-brand disabled:bg-brand disabled:text-brand-on "
                    >
                      {pingLoading ? (
                        <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Zap className="mr-1.5 h-3.5 w-3.5" />
                      )}
                      {pingLoading
                        ? t("uiCopy.checking")
                        : t("uiCopy.checkConnection")}
                    </Button>
                  </div>
                  <PingStatusBox
                    loading={pingLoading}
                    result={pingResult}
                    model={probeModel}
                  />
                </section>
              )}
            </div>

            {unbindConfirming && (
              <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
                <UnbindPreviewPanel preview={unbindPreview} />
              </div>
            )}

            {unbindConfirming ? (
              <DialogFooter className="px-5">
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  autoFocus
                  onClick={() => {
                    returnFocusToUnbind.current = true;
                    setUnbindConfirming(false);
                    setUnbindPreview(null);
                  }}
                  disabled={operationBusy}
                >
                  {t("uiCopy.cancel")}
                </Button>
                <Button
                  type="button"
                  variant="danger"
                  size="sm"
                  onClick={() => void handleUnbind()}
                  disabled={operationBusy}
                >
                  {unbindLoading && (
                    <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                  )}
                  {t("unbind.confirm")}
                </Button>
              </DialogFooter>
            ) : (
              <DialogFooter className="!items-center gap-3 px-5 sm:!justify-between">
                <div className="flex flex-wrap gap-2">
                  <Button
                    ref={restoreUnbindFocus}
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={handleUnbind}
                    disabled={operationBusy || credentialUnverified}
                  >
                    {unbindLoading && (
                      <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                    )}
                    {t("unbind.button")}
                  </Button>
                  {uninstallPreview.available && (
                    <Button
                      variant="dangerGhost"
                      size="sm"
                      disabled={operationBusy}
                      onClick={() => {
                        uninstallPending.current = true;
                        onOpenChange(false);
                      }}
                    >
                      {t("toolUninstall.entry")}
                    </Button>
                  )}
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={() => onOpenChange(false)}
                    disabled={operationBusy}
                  >
                    {t("uiCopy.cancel")}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    onClick={handleSave}
                    disabled={
                      !modelWritable ||
                      operationBusy ||
                      (!isDirty && !currentModelLoaded) ||
                      saving ||
                      !protocol ||
                      !compatibilityReady ||
                      desktopCodex ||
                      (tool.id === "opencode" &&
                        (draftModels.length === 0 || modelsLoading)) ||
                      (tool.id === "workbuddy" && !workBuddyCatalogReady)
                    }
                  >
                    {saving && (
                      <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                    )}
                    {t("uiCopy.save")}
                  </Button>
                </div>
              </DialogFooter>
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

// ---------------------------------------------------------------------------
// PingStatusBox — connectivity result card
// ---------------------------------------------------------------------------
//
// Three visual states reflecting the probe lifecycle:
//   - idle    (loading=false, result=null) → "尚未测试" muted hint
//   - loading                              → spinner + "正在请求 OfoxAI 网关…"
//   - done    (result != null)             → success/failure dot + summary
//
// We deliberately render the *model name* alongside the status so a user who
// has clicked test, then edited the dropdown without re-testing, can see the
// stale result is for an older model and re-run.
interface PingStatusBoxProps {
  loading: boolean;
  result: PingResult | null;
  model: string;
}

/** Plain-language confirmation before unbinding. */
function UnbindPreviewPanel({ preview }: { preview: UnbindReport | null }) {
  const { t } = useTranslation();
  const warningCodes = [
    ...new Set(preview?.warnings.map((warning) => warning.code) ?? []),
  ];
  return (
    <div
      role="note"
      className="space-y-2 rounded-md border border-line bg-muted/30 p-4 text-sub text-ink"
    >
      {preview && preview.sharedKeptBy.length > 0 ? (
        <p>
          {t("unbind.sharedNotice", {
            others: toolLabels(preview.sharedKeptBy),
          })}
        </p>
      ) : preview?.alreadyUnbound ? (
        <p>{t("unbind.nothingToRestore")}</p>
      ) : preview?.legacy ? (
        <p>{t("unbind.legacyNotice")}</p>
      ) : (
        <p>{t("unbind.generic")}</p>
      )}
      {warningCodes.map((code) => (
        <p key={code} className="text-ink-muted">
          {code === "userValueKept"
            ? t("unbind.userChangesKept")
            : t(`unbind.warning.${code}`, { defaultValue: "" })}
        </p>
      ))}
    </div>
  );
}

function PingStatusBox({ loading, result, model }: PingStatusBoxProps) {
  const { t } = useTranslation();
  if (loading) {
    return (
      <div className="flex items-center gap-2 rounded-md border border-line bg-muted/30 px-3 py-2 text-[12px] text-ink-muted">
        <Loader2 className="h-3.5 w-3.5 animate-spin" />
        <span>{t("uiCopy.requestingGateway")}</span>
      </div>
    );
  }
  if (!result) {
    return (
      <div className="text-[12px] text-ink-muted">{t("uiCopy.notTested")}</div>
    );
  }
  if (result.statusCode === 402) return <InsufficientCreditsNotice />;
  if (result.success) {
    return (
      <div className="flex items-center gap-2 rounded-md border border-ok/30 bg-ok-soft px-3 py-2 text-[12px] text-ok ">
        <CheckCircle2 className="h-4 w-4 shrink-0" />
        <span className="flex-1 truncate">
          {t("uiCopy.connectionSuccess", { ms: result.latencyMs })}
          {model && <span className="ml-1 text-ink-muted">· {model}</span>}
        </span>
      </div>
    );
  }
  return (
    <div className="flex items-start gap-2 rounded-md border border-danger/30 bg-danger-soft px-3 py-2 text-[12px] text-danger ">
      <XCircle className="mt-0.5 h-4 w-4 shrink-0" />
      <div className="min-w-0 flex-1">
        <div className="font-medium">{t("uiCopy.connectionFailed")}</div>
        <div className="mt-0.5 break-words text-[11.5px] text-danger ">
          {result.error || t("uiCopy.unknownError")}
        </div>
      </div>
    </div>
  );
}

/**
 * 余额不足（HTTP 402）时不显示网关原文，直接说清原因：owner / admin 给出按当前
 * 地区打开钱包的「去充值」，member 没有充值权限，请他联系管理员。
 */
function InsufficientCreditsNotice() {
  const { t } = useTranslation();
  const { apex } = useOfoxApex();
  const { status, isLoading } = useOfoxAuth();
  const canTopUp = isOfoxBillingManager(status?.user);
  const openWallet = () =>
    void settingsApi
      .openExternal(ofoxWalletUrl(apex))
      .catch(() => toast.error(t("notifications.openLinkFailed")));

  return (
    <div className="flex items-start gap-2 rounded-md border border-brand/30 bg-warn-soft px-3 py-2 text-[12px] text-brand ">
      <Wallet className="mt-0.5 h-4 w-4 shrink-0" />
      <div className="min-w-0 flex-1">
        <div className="font-medium">
          {t("connectivity.insufficientCreditsTitle")}
        </div>
        <div className="mt-0.5 text-[11.5px] text-brand ">
          {t("connectivity.insufficientCreditsHint")}
          {!isLoading && !canTopUp && ` ${t("connectivity.askAdminToTopUp")}`}
        </div>
      </div>
      {canTopUp && (
        <Button
          type="button"
          size="sm"
          onClick={openWallet}
          className="shrink-0 bg-brand text-brand-on hover:bg-brand"
        >
          {t("connectivity.topUp")}
        </Button>
      )}
    </div>
  );
}

/** 模型列表加载失败时的说明和「重试」（跳过缓存重新拉取）。 */
function ModelsLoadError({
  message,
  onRetry,
}: {
  message: string;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  return (
    <p className="flex items-center gap-2 text-[11px] text-danger">
      <span>{message}</span>
      <button
        type="button"
        onClick={onRetry}
        className="font-medium underline underline-offset-2 hover:text-danger"
      >
        {t("modelCatalog.retry")}
      </button>
    </p>
  );
}
