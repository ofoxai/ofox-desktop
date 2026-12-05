import { Button } from "@/components/ui/button";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { TOOL_META, TOOL_ORDER } from "@/config/toolMeta";
import { bindTools } from "@/lib/bindTools";
import { useToolInstall } from "@/hooks/useToolInstall";
import { useToolInstallCapabilities } from "@/hooks/useToolInstallCapabilities";
import {
  getInstallationStatus,
  type ToolInstallationInfo,
} from "@/lib/api/toolUpdates";
import {
  ToolDiscoveryCard,
  type ToolStatus,
} from "@/components/onboarding/ToolDiscoveryCard";
import NodeUpgradeDialog from "@/components/tools/NodeUpgradeDialog";

interface ToolEntry {
  id: string;
  label: string;
  status: ToolStatus;
  version: string | null;
  autoSelectTick: number;
}

interface AddToolsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 已绑定工具——在面板里以 bound 态展示（橙边 + 绿勾，不可点）。 */
  alreadyBound: string[];
  /** 新增绑定成功后回调。返回的是 bindTools succeeded 列表（完整新绑定集）。 */
  onAdded: (newBoundList: string[]) => void;
  onManageBound?: (toolId: string) => void;
}

/** stagger 翻 selected 的相邻间隔（ms）——和 onboarding 保持一致。 */
const STAGGER_INTERVAL_MS = 200;

/**
 * "添加工具"对话框，复用 onboarding ToolDiscoveryCard 的 5 态状态机。
 *
 * 与 onboarding 的差异：
 *   - 已绑工具不过滤，而是以 `bound` 态展示在网格里——给用户"我目前的接入
 *     状态全貌"的视觉，新装/可绑的工具自然就站在尚未绑定的位置上
 *   - bound 态卡片不可点；只读
 *   - 确认按钮统计的是 selected 数（即"本次新绑的"），不含 bound
 *
 * 状态流：
 *   scanning（首屏 6 张占位，让对话框打开瞬间不空）
 *     → bound        // 已在 alreadyBound 集合里
 *     → missing      // 没装
 *     → unselected   // 装了 + 没绑——stagger 候选
 *     → selected     // stagger 翻进来（200ms / 跳过非候选）
 */
export default function AddToolsDialog({
  open,
  onOpenChange,
  alreadyBound,
  onAdded,
  onManageBound,
}: AddToolsDialogProps) {
  const { t } = useTranslation();
  const installableTools = useToolInstallCapabilities();
  const alreadyBoundSet = useMemo(() => new Set(alreadyBound), [alreadyBound]);
  const boundRef = useRef(alreadyBoundSet);
  const submittingRef = useRef(false);

  // 初始 6 张 scanning——对话框打开瞬间不显示空白网格。
  const [entries, setEntries] = useState<ToolEntry[]>(() =>
    TOOL_ORDER.map((id) => ({
      id,
      label: TOOL_META[id].label,
      status: "scanning" as ToolStatus,
      version: null,
      autoSelectTick: 0,
    })),
  );
  const [scanDone, setScanDone] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const timersRef = useRef<ReturnType<typeof setTimeout>[]>([]);
  const scanGeneration = useRef(0);

  useEffect(() => {
    boundRef.current = alreadyBoundSet;
    // A partial result updates parent state. Refresh binding badges without
    // running discovery again or replacing the user's remaining selection.
    setEntries((previous) =>
      previous.map((entry) => {
        if (entry.status === "scanning") return entry;
        if (alreadyBoundSet.has(entry.id)) {
          return {
            ...entry,
            status:
              entry.status === "missing" || entry.status === "boundMissing"
                ? "boundMissing"
                : "bound",
          };
        }
        if (entry.status === "bound" || entry.status === "boundMissing") {
          return {
            ...entry,
            status:
              entry.status === "boundMissing"
                ? "missing"
                : entry.version
                  ? "unselected"
                  : "detectionFailed",
          };
        }
        return entry;
      }),
    );
  }, [alreadyBoundSet]);

  const detect = useCallback(async () => {
    const generation = ++scanGeneration.current;
    setScanDone(false);
    // 把所有 timer 重置一次——detect 可能在用户关-开对话框时重跑。
    timersRef.current.forEach(clearTimeout);
    timersRef.current = [];

    // 重新置 scanning（关-开对话框场景下 entries 还停在上一次的 selected/bound）
    setEntries(
      TOOL_ORDER.map((id) => ({
        id,
        label: TOOL_META[id].label,
        status: "scanning" as ToolStatus,
        version: null,
        autoSelectTick: 0,
      })),
    );

    try {
      const results = await invoke<ToolInstallationInfo[]>(
        "get_tool_versions",
        {
          tools: null,
          wslShellByTool: null,
          includeLatest: false,
        },
      );
      if (generation !== scanGeneration.current) return;
      const byName = new Map(results.map((r) => [r.name, r]));

      // Step 1：scanning → bound / missing / unselected
      const settled: ToolEntry[] = TOOL_ORDER.map((id) => {
        const info = byName.get(id);
        const installationStatus = getInstallationStatus(info);
        const detected = installationStatus === "installed" && !info?.error;
        let status: ToolStatus;
        if (boundRef.current.has(id)) {
          // 已绑工具即便本机检测不到（极少见，比如卸载了 CLI 但配置还在）
          // 也保留 bound 态——用户对"是否已绑"的认知靠 ofox 端，不依赖
          // 本地 CLI 是否仍可用。
          status =
            installationStatus === "notInstalled" ? "boundMissing" : "bound";
        } else if (detected) {
          status = "unselected";
        } else {
          status =
            installationStatus === "notInstalled"
              ? "missing"
              : "detectionFailed";
        }
        return {
          id,
          label: TOOL_META[id].label,
          status,
          version: info?.version ?? null,
          autoSelectTick: 0,
        };
      });
      setEntries(settled);

      // Step 2：stagger 把 unselected 逐个翻 selected。bound/missing 不占 tick。
      const candidateIds = settled
        .filter((e) => e.status === "unselected")
        .map((e) => e.id);
      candidateIds.forEach((id, i) => {
        const t = setTimeout(() => {
          if (generation !== scanGeneration.current) return;
          setEntries((prev) =>
            prev.map((e) =>
              e.id === id && !boundRef.current.has(id)
                ? {
                    ...e,
                    status: "selected",
                    autoSelectTick: e.autoSelectTick + 1,
                  }
                : e,
            ),
          );
        }, i * STAGGER_INTERVAL_MS);
        timersRef.current.push(t);
      });

      // 最后一张卡翻 selected 的瞬间 scanDone=true。无候选时立即就绪。
      const doneT = setTimeout(
        () => {
          if (generation === scanGeneration.current) setScanDone(true);
        },
        Math.max(0, candidateIds.length - 1) * STAGGER_INTERVAL_MS,
      );
      timersRef.current.push(doneT);
    } catch (e) {
      if (generation !== scanGeneration.current) return;
      console.error("[AddToolsDialog] detect failed", e);
      // 失败兜底：保留 bound 显示已绑、其它全 missing，让用户至少看到现状。
      setEntries(
        TOOL_ORDER.map((id) => ({
          id,
          label: TOOL_META[id].label,
          status: boundRef.current.has(id) ? "bound" : "detectionFailed",
          version: null,
          autoSelectTick: 0,
        })),
      );
      setScanDone(true);
    }
  }, []);

  useEffect(() => {
    if (open) {
      void detect();
    }
    return () => {
      scanGeneration.current += 1;
      timersRef.current.forEach(clearTimeout);
      timersRef.current = [];
    };
  }, [open, detect]);

  // An install should add its tool without reselecting other cards.
  const refreshInstalledTool = async (toolId: string) => {
    const generation = scanGeneration.current;
    setEntries((previous) =>
      previous.map((entry) =>
        entry.id === toolId && !boundRef.current.has(toolId)
          ? { ...entry, status: "scanning" }
          : entry,
      ),
    );
    try {
      const rows = await invoke<ToolInstallationInfo[]>("get_tool_versions", {
        tools: [toolId],
        wslShellByTool: null,
        includeLatest: false,
      });
      if (generation !== scanGeneration.current) return;
      const info = rows.find((row) => row.name === toolId);
      const status = getInstallationStatus(info);
      setEntries((previous) =>
        previous.map((entry) => {
          if (entry.id !== toolId) return entry;
          const bound = boundRef.current.has(toolId);
          const ready = status === "installed" && !info?.error;
          return {
            ...entry,
            status: bound
              ? status === "notInstalled"
                ? "boundMissing"
                : "bound"
              : ready
                ? "selected"
                : "detectionFailed",
            version: info?.version ?? null,
            autoSelectTick:
              ready && !bound ? entry.autoSelectTick + 1 : entry.autoSelectTick,
          };
        }),
      );
    } catch (error) {
      if (generation !== scanGeneration.current) return;
      console.error("[AddToolsDialog] post-install detection failed", error);
      setEntries((previous) =>
        previous.map((entry) =>
          entry.id === toolId && !boundRef.current.has(toolId)
            ? { ...entry, status: "detectionFailed" }
            : entry,
        ),
      );
    }
  };

  const {
    installing,
    install,
    error: installError,
    progress: installProgress,
    nodePrompt,
    confirmNodeUpgrade,
    dismissNodePrompt,
  } = useToolInstall((toolId, code) => {
    if (code === 0 && open) {
      void refreshInstalledTool(toolId);
    } else if (code !== 0) {
      console.warn(`[AddToolsDialog] install_tool(${toolId}) exit=${code}`);
    }
  });

  const handleToggle = (id: string) => {
    // scanDone 之前完全不响应——stagger 进行中点击会被下一 tick 覆盖。
    if (!scanDone || submitting) return;
    setEntries((prev) =>
      prev.map((e) => {
        if (e.id !== id) return e;
        if (e.status === "selected") return { ...e, status: "unselected" };
        if (e.status === "unselected") return { ...e, status: "selected" };
        return e; // bound / missing / scanning 不动
      }),
    );
  };

  const selected = entries.filter((e) => e.status === "selected");
  // 候选数 = 未绑且装了的工具——文案"检测到 N 个可绑定"应反映这个口径，
  // 不包含已绑的 bound 卡。
  const candidateCount = entries.filter(
    (e) => e.status === "selected" || e.status === "unselected",
  ).length;
  const isScanning = entries.some((e) => e.status === "scanning");

  const handleConfirm = async () => {
    if (submittingRef.current || selected.length === 0) return;
    submittingRef.current = true;
    setSubmitting(true);
    try {
      const newlySelectedIds = selected.map((e) => e.id);
      const succeeded = await bindTools(newlySelectedIds);
      // 真实成功的"新增"——避免在用户选了 2 个、只成 1 个时谎报。
      const newlySucceeded = succeeded.filter((id) =>
        newlySelectedIds.includes(id),
      );
      if (newlySucceeded.length > 0) {
        toast.success(t("uiCopy.addBound", { value1: newlySucceeded.length }));
      }
      onAdded(succeeded);
      if (newlySucceeded.length === newlySelectedIds.length) {
        onOpenChange(false);
      }
    } catch (e) {
      console.error("[AddToolsDialog] bind failed", e);
      toast.error(t("uiCopy.bindFailed"));
    } finally {
      submittingRef.current = false;
      setSubmitting(false);
    }
  };

  const handleOpenChange = (next: boolean) => {
    if (!submittingRef.current) onOpenChange(next);
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="max-h-[calc(100vh-3rem)] w-[calc(100vw-2rem)] overflow-hidden sm:max-w-[560px]">
        <DialogHeader>
          <DialogTitle>{t("uiCopy.addTools")}</DialogTitle>
          <DialogDescription>
            {isScanning
              ? t("uiCopy.scanningInstalled")
              : candidateCount === 0
                ? t("uiCopy.allBound")
                : t("uiCopy.candidates", { value1: candidateCount })}
          </DialogDescription>
          {entries.some((entry) => entry.status === "boundMissing") && (
            <p className="text-xs text-ink-muted">
              {t("toolLifecycle.boundMissingHint")}
            </p>
          )}
        </DialogHeader>

        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-6 py-6">
          {/* 顶部 pt-2 给绿勾留出溢出空间——勾压在卡片顶边（-top-2），
              网格容器没有额外间距时会被滚动区域裁掉一半。 */}
          <div className="grid grid-cols-2 gap-3 pt-2 sm:grid-cols-3">
            {entries.map((e) => {
              // installing 覆盖 entries 里的 status —— 同 ToolDiscoveryPage。
              // bound 工具理论上不会进 install 流程（按钮也只在 missing 渲染），
              // 但 effective 取代会自然处理。
              const effective: ToolStatus = installing.has(e.id)
                ? "installing"
                : e.status;
              return (
                <ToolDiscoveryCard
                  key={e.id}
                  toolId={e.id}
                  label={e.label}
                  version={e.version}
                  status={effective}
                  autoSelectTick={e.autoSelectTick}
                  progress={installProgress[e.id]}
                  onClick={() => handleToggle(e.id)}
                  onRetry={() => {
                    if (!submittingRef.current) void detect();
                  }}
                  onManageBound={() => {
                    if (submittingRef.current) return;
                    onOpenChange(false);
                    onManageBound?.(e.id);
                  }}
                  onInstall={
                    !submitting && installableTools.includes(e.id)
                      ? () => install(e.id)
                      : undefined
                  }
                />
              );
            })}
          </div>

          {installError && (
            // 安装脚本没起来时唯一的用户可见反馈——同 ToolDiscoveryPage。
            <div
              role="alert"
              className="mt-4 rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger "
            >
              {t("uiCopy.install")}{" "}
              {TOOL_META[installError.toolId]?.label ?? installError.toolId}{" "}
              {t("uiCopy.failed")}
              {installError.message}
            </div>
          )}
        </div>

        <DialogFooter className="bg-background/95 py-4 shadow-[0_-8px_24px_rgba(15,23,42,0.06)] dark:shadow-[0_-8px_24px_rgba(0,0,0,0.24)]">
          <Button
            variant="secondary"
            onClick={() => onOpenChange(false)}
            disabled={submitting}
            className="rounded-md px-4 py-2 text-sm text-ink-muted hover:bg-accent disabled:opacity-50"
          >
            {t("uiCopy.cancel")}
          </Button>
          <Button
            onClick={handleConfirm}
            disabled={selected.length === 0 || submitting || !scanDone}
            variant="primary"
          >
            {submitting
              ? t("uiCopy.binding")
              : !scanDone
                ? t("uiCopy.scanning")
                : t("uiCopy.confirmCount", { value1: selected.length })}
          </Button>
        </DialogFooter>
        <NodeUpgradeDialog
          prompt={nodePrompt}
          onConfirm={() => void confirmNodeUpgrade()}
          onCancel={dismissNodePrompt}
        />
      </DialogContent>
    </Dialog>
  );
}
