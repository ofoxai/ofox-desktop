import { Button } from "@/components/ui/button";
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { Check, ExternalLink, LoaderCircle } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { TOOL_META, TOOL_ORDER } from "@/config/toolMeta";
import { bindTools, readBoundTools, unbindTool } from "@/lib/bindTools";
import {
  invalidateInstallInventorySnapshot,
  readInstallInventorySnapshot,
} from "@/lib/api/installCatalog";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { notifyUnbindFailure, notifyUnbindResult } from "@/lib/unbindResult";
import { useToolInstall, type InstallProgress } from "@/hooks/useToolInstall";
import { useToolInstallCapabilities } from "@/hooks/useToolInstallCapabilities";
import {
  getInstallationStatus,
  type ToolInstallationInfo,
} from "@/lib/api/toolUpdates";
import type { ToolStatus } from "@/components/onboarding/ToolDiscoveryCard";
import { ToolBadge } from "@/components/tools/ToolBadge";
import NodeUpgradeDialog from "@/components/tools/NodeUpgradeDialog";
import { Checkbox } from "@/components/ui/checkbox";
import { SearchInput } from "@/components/ui/search-input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { settingsApi } from "@/lib/api";
import { cn } from "@/lib/utils";

interface ToolEntry {
  id: string;
  label: string;
  status: ToolStatus;
  unboundStatus: "unselected" | "missing" | "detectionFailed";
  version: string | null;
}

interface AddToolsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 已绑定工具及解绑前保留的绑定。 */
  alreadyBound: string[];
  /** 完成绑定或解绑后的完整绑定列表。 */
  onBindingsChanged: (newBoundList: string[]) => void;
  onManageBound?: (toolId: string) => void;
}

const FRESH_FOR_MS = 30_000;

const TOOL_SECTIONS = ["available", "bound", "other"] as const;

function canSelect(status: ToolStatus) {
  return status === "selected" || status === "unselected";
}

function toolSection(status: ToolStatus) {
  if (canSelect(status)) return "available";
  return status === "bound" ? "bound" : "other";
}

function toolEntry(
  id: string,
  info: ToolInstallationInfo | undefined,
  bound: boolean,
  installedStatus: "selected" | "unselected",
): ToolEntry {
  const installation = getInstallationStatus(info);
  const unboundStatus =
    installation === "installed" && !info?.error
      ? "unselected"
      : installation === "notInstalled"
        ? "missing"
        : "detectionFailed";
  const status = bound
    ? installation === "notInstalled"
      ? "boundMissing"
      : "bound"
    : unboundStatus === "unselected"
      ? installedStatus
      : unboundStatus;
  return {
    id,
    label: TOOL_META[id].label,
    status,
    unboundStatus,
    version: info?.version ?? null,
  };
}

export default function AddToolsDialog({
  open,
  onOpenChange,
  alreadyBound,
  onBindingsChanged,
  onManageBound,
}: AddToolsDialogProps) {
  const { t } = useTranslation();
  const installableTools = useToolInstallCapabilities();
  const alreadyBoundSet = useMemo(() => new Set(alreadyBound), [alreadyBound]);
  const boundRef = useRef(alreadyBoundSet);
  const submittingRef = useRef(false);

  const [entries, setEntries] = useState<ToolEntry[]>([]);
  const [scanDone, setScanDone] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [unbindSelected, setUnbindSelected] = useState<Set<string>>(
    () => new Set(),
  );
  const [unbindPending, setUnbindPending] = useState<string[]>([]);
  const [section, setSection] = useState<string>("available");
  const [query, setQuery] = useState("");
  const [installedToolId, setInstalledToolId] = useState<string | null>(null);
  const availableTab = useRef<HTMLButtonElement>(null);
  const boundTab = useRef<HTMLButtonElement>(null);
  const unbindButton = useRef<HTMLButtonElement>(null);
  const autoSelect = useRef(true);
  const scanCache = useRef<{
    rows: ToolInstallationInfo[];
    checkedAt: number;
  }>();
  const scanGeneration = useRef(0);
  const initialScan = useRef<Promise<void>>();

  useEffect(() => {
    boundRef.current = alreadyBoundSet;
    // A partial result updates parent state. Refresh binding badges without
    // running discovery again or replacing the user's remaining selection.
    setEntries((previous) =>
      previous.map((entry) => {
        if (alreadyBoundSet.has(entry.id)) {
          return {
            ...entry,
            status:
              entry.unboundStatus === "missing" ? "boundMissing" : "bound",
          };
        }
        if (entry.status === "bound" || entry.status === "boundMissing") {
          return {
            ...entry,
            status: entry.unboundStatus,
          };
        }
        return entry;
      }),
    );
  }, [alreadyBoundSet]);

  const detect = useCallback(async () => {
    const generation = ++scanGeneration.current;
    const cached = scanCache.current;
    const inventory = readInstallInventorySnapshot();
    let seed = cached?.rows;
    let checkedAt = cached?.checkedAt ?? 0;
    // The Tools page already probes the same agents for its installation list.
    if (inventory && inventory.checkedAt > checkedAt) {
      const known = inventory.rows.filter((row) =>
        TOOL_ORDER.includes(row.toolId),
      );
      if (known.length === TOOL_ORDER.length) {
        seed = known.map((row) => {
          const detected = row.bindingProbe ?? row;
          return {
            name: row.toolId,
            version: detected.version ?? null,
            error: detected.error ?? null,
            installationStatus: detected.status,
          };
        });
        checkedAt = inventory.checkedAt;
      }
    }
    const fresh =
      seed && Date.now() - checkedAt < FRESH_FOR_MS ? seed : undefined;
    const byName = new Map(fresh?.map((row) => [row.name, row]));
    setEntries(
      TOOL_ORDER.map((id) => {
        const bound = boundRef.current.has(id);
        const entry = toolEntry(id, byName.get(id), bound, "selected");
        return !bound && !byName.has(id)
          ? { ...entry, status: "scanning" }
          : entry;
      }),
    );
    setScanDone(Boolean(fresh));
    if (fresh) {
      scanCache.current = { checkedAt, rows: fresh };
      return;
    }

    const merge = (
      updates: Map<string, ToolInstallationInfo>,
      complete = false,
    ) => {
      if (generation !== scanGeneration.current) return;
      setEntries((previous) =>
        previous.map((entry) => {
          if (!complete && !updates.has(entry.id)) return entry;
          const selected =
            entry.status === "selected" ||
            (autoSelect.current && entry.status !== "unselected");
          return toolEntry(
            entry.id,
            updates.get(entry.id),
            boundRef.current.has(entry.id),
            selected ? "selected" : "unselected",
          );
        }),
      );
    };
    const partial = new Map<string, ToolInstallationInfo>();
    let settled = false;
    const progress = new Channel<ToolInstallationInfo>((row) => {
      if (settled || generation !== scanGeneration.current) return;
      partial.set(row.name, row);
      merge(new Map([[row.name, row]]));
    });
    try {
      const rows = await invoke<ToolInstallationInfo[]>(
        "discover_tool_picker",
        { progress },
      );
      settled = true;
      if (generation !== scanGeneration.current) return;
      scanCache.current = { rows, checkedAt: Date.now() };
      merge(new Map(rows.map((row) => [row.name, row])), true);
    } catch (error) {
      settled = true;
      console.error("[AddToolsDialog] detect failed", error);
      merge(partial, true);
    } finally {
      if (generation === scanGeneration.current) setScanDone(true);
    }
  }, []);

  useEffect(() => {
    if (open) {
      setQuery("");
      setSection("available");
      setInstalledToolId(null);
      setUnbindPending([]);
      setUnbindSelected(new Set());
      autoSelect.current = true;
      initialScan.current = detect();
    }
    return () => {
      scanGeneration.current += 1;
    };
  }, [open, detect]);

  // Keep re-detection per tool so it cannot overwrite another install result.
  const refreshTool = async (toolId: string, afterInstall: boolean) => {
    const generation = scanGeneration.current;
    await initialScan.current;
    if (generation !== scanGeneration.current) return;
    // A targeted probe supersedes the whole-list inventory. Invalidate only
    // after the opening scan has finished writing its snapshot.
    scanCache.current = undefined;
    invalidateInstallInventorySnapshot();
    setEntries((previous) =>
      previous.map((entry) =>
        entry.id === toolId && !boundRef.current.has(toolId)
          ? { ...entry, status: "scanning" }
          : entry,
      ),
    );
    let info: ToolInstallationInfo | undefined;
    try {
      const rows = await invoke<ToolInstallationInfo[]>("get_tool_versions", {
        tools: [toolId],
        wslShellByTool: null,
        includeLatest: false,
      });
      info = rows.find((row) => row.name === toolId);
    } catch (error) {
      console.error("[AddToolsDialog] tool re-detection failed", error);
    }
    if (generation !== scanGeneration.current) return;
    const refreshed = toolEntry(
      toolId,
      info,
      boundRef.current.has(toolId),
      afterInstall ? "selected" : "unselected",
    );
    if (afterInstall && refreshed.status === "missing") {
      refreshed.status = "detectionFailed";
    }
    setEntries((previous) =>
      previous.map((entry) => (entry.id === toolId ? refreshed : entry)),
    );
    if (afterInstall && refreshed.status === "selected")
      setInstalledToolId(toolId);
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
    if (code === 0) {
      scanCache.current = undefined;
      invalidateInstallInventorySnapshot();
      if (open) void refreshTool(toolId, true);
    } else if (code !== 0) {
      console.warn(`[AddToolsDialog] install_tool(${toolId}) exit=${code}`);
    }
  });

  const handleToggle = (id: string) => {
    if (submittingRef.current) return;
    autoSelect.current = false;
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
  const installedTool = selected.find((entry) => entry.id === installedToolId);
  const search = query.trim().toLowerCase();
  const sections: Record<(typeof TOOL_SECTIONS)[number], ToolEntry[]> = {
    available: [],
    bound: [],
    other: [],
  };
  for (const entry of entries) {
    if (
      (scanDone || entry.status !== "scanning") &&
      `${entry.label} ${entry.id}`.toLowerCase().includes(search)
    ) {
      sections[toolSection(entry.status)].push(entry);
    }
  }
  const availableToSelect = new Set(
    sections.available
      .filter((entry) => entry.status === "unselected")
      .map((entry) => entry.id),
  );
  const updateSelection = (status: "selected" | "unselected") => {
    if (submittingRef.current) return;
    autoSelect.current = false;
    setEntries((previous) =>
      previous.map((entry) => {
        if (!canSelect(entry.status)) return entry;
        if (status === "selected" && !availableToSelect.has(entry.id))
          return entry;
        return { ...entry, status };
      }),
    );
  };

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
      onBindingsChanged(succeeded);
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

  const selectedBindings = entries.filter(
    (entry) =>
      entry.status === "bound" &&
      alreadyBoundSet.has(entry.id) &&
      unbindSelected.has(entry.id),
  );
  const pendingStillBound = unbindPending.every((id) =>
    selectedBindings.some((entry) => entry.id === id),
  );
  useEffect(() => {
    if (!pendingStillBound && !submitting) setUnbindPending([]);
  }, [pendingStillBound, submitting]);
  const visibleBoundToSelect = sections.bound.filter(
    (entry) => !unbindSelected.has(entry.id),
  );
  const toggleUnbind = (id: string) => {
    if (submittingRef.current) return;
    setUnbindSelected((previous) => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleUnbind = async () => {
    if (
      submittingRef.current ||
      unbindPending.length === 0 ||
      !pendingStillBound
    )
      return;
    submittingRef.current = true;
    autoSelect.current = false;
    setSubmitting(true);
    const succeeded = new Set<string>();
    try {
      for (const id of unbindPending) {
        try {
          const report = await unbindTool(id);
          succeeded.add(id);
          notifyUnbindResult(id, TOOL_META[id].label, report, t);
        } catch (error) {
          notifyUnbindFailure(error, t, TOOL_META[id].label);
        }
      }
      if (succeeded.size) {
        setUnbindSelected(
          (previous) =>
            new Set([...previous].filter((id) => !succeeded.has(id))),
        );
        onBindingsChanged(readBoundTools());
      }
    } finally {
      submittingRef.current = false;
      setSubmitting(false);
      setUnbindPending([]);
    }
  };

  const handleOpenChange = (next: boolean) => {
    if (!submittingRef.current) onOpenChange(next);
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="h-[min(600px,calc(100vh-2.5rem))] w-[calc(100vw-2rem)] max-w-[660px] overflow-hidden">
        <DialogHeader className="border-b-0 px-5 pb-3 pt-4">
          <DialogTitle>{t("uiCopy.addTools")}</DialogTitle>
          <DialogDescription>
            {t(
              section === "bound"
                ? "addToolPicker.unbindDescription"
                : "addToolPicker.description",
            )}
          </DialogDescription>
        </DialogHeader>

        <Tabs
          value={section}
          onValueChange={setSection}
          className="flex min-h-0 flex-1 flex-col"
        >
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line-2 px-5 pb-3">
            <TabsList aria-label={t("addToolPicker.sections")} className="h-8">
              {TOOL_SECTIONS.map((value) => (
                <TabsTrigger
                  key={value}
                  ref={
                    value === "available"
                      ? availableTab
                      : value === "bound"
                        ? boundTab
                        : undefined
                  }
                  value={value}
                  className="h-6 min-w-0 gap-1.5 px-2 text-xs text-ink-muted data-[state=active]:bg-card data-[state=active]:text-ink data-[state=inactive]:opacity-100 sm:px-3"
                >
                  {t(`addToolPicker.${value}`)}
                  <span className="tabular-nums text-ink-muted">
                    {sections[value].length}
                  </span>
                </TabsTrigger>
              ))}
            </TabsList>
            <SearchInput
              value={query}
              onChange={setQuery}
              placeholder={t("toolCatalog.search")}
              className="h-8 w-full sm:w-48"
            />
          </div>

          {!scanDone &&
            section !== "bound" &&
            sections[section === "other" ? "other" : "available"].length >
              0 && (
              <p
                role="status"
                className="flex shrink-0 items-center gap-2 px-5 pt-3 text-xs text-ink-muted"
              >
                <LoaderCircle
                  aria-hidden="true"
                  className="h-3.5 w-3.5 motion-safe:animate-spin"
                />
                {t("uiCopy.scanningInstalled")}
              </p>
            )}
          {installError && (
            <div
              role="alert"
              className="mx-5 mt-3 max-h-24 shrink-0 overflow-auto rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger"
            >
              {t("uiCopy.install")}{" "}
              {TOOL_META[installError.toolId]?.label ?? installError.toolId}{" "}
              {t("uiCopy.failed")}
              {installError.message}
            </div>
          )}
          <div
            role="status"
            className={
              installedTool
                ? "flex shrink-0 items-center gap-2 px-5 pt-3 text-xs text-ink-muted"
                : "sr-only"
            }
          >
            {installedTool && (
              <>
                <Check
                  aria-hidden="true"
                  className="h-4 w-4 shrink-0 text-ok"
                />
                {t("addToolPicker.installed", { name: installedTool.label })}
                <Button
                  type="button"
                  size="sm"
                  variant="link"
                  onClick={() => {
                    setQuery("");
                    setSection("available");
                    setInstalledToolId(null);
                    availableTab.current?.focus();
                  }}
                >
                  {t("addToolPicker.viewAvailable")}
                </Button>
              </>
            )}
          </div>
          {TOOL_SECTIONS.map((value) => {
            const visible = sections[value];
            return (
              <TabsContent
                key={value}
                value={value}
                className="mt-0 min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 py-3 data-[state=inactive]:hidden"
              >
                {!scanDone && value !== "bound" && visible.length === 0 ? (
                  <div
                    role="status"
                    className="flex h-full items-center justify-center gap-2 text-sm text-ink-muted"
                  >
                    <LoaderCircle
                      aria-hidden="true"
                      className="h-4 w-4 motion-safe:animate-spin"
                    />
                    {t("uiCopy.scanningInstalled")}
                  </div>
                ) : visible.length === 0 ? (
                  <p className="grid h-full place-items-center text-sm text-ink-muted">
                    {search
                      ? t("toolCatalog.noMatches")
                      : t(`addToolPicker.empty.${value}`)}
                  </p>
                ) : (
                  <ul className="divide-y divide-line-2 overflow-hidden rounded-lg border border-line-2">
                    {visible.map((entry) => (
                      <AddToolRow
                        key={entry.id}
                        entry={entry}
                        status={
                          installing.has(entry.id) ? "installing" : entry.status
                        }
                        progress={installProgress[entry.id]}
                        disabled={submitting}
                        boundChecked={unbindSelected.has(entry.id)}
                        onToggle={() =>
                          value === "bound"
                            ? toggleUnbind(entry.id)
                            : handleToggle(entry.id)
                        }
                        onRetry={() => {
                          if (!submittingRef.current)
                            void refreshTool(entry.id, false);
                        }}
                        onManage={
                          onManageBound &&
                          (() => {
                            if (submittingRef.current) return;
                            onOpenChange(false);
                            onManageBound(entry.id);
                          })
                        }
                        onInstall={
                          installableTools.includes(entry.id)
                            ? () => install(entry.id)
                            : undefined
                        }
                      />
                    ))}
                  </ul>
                )}
              </TabsContent>
            );
          })}
        </Tabs>

        <DialogFooter className="flex-row flex-wrap items-center justify-between gap-x-4 bg-card-2 px-5 py-3 sm:justify-between">
          {section === "bound" ? (
            <div
              role="group"
              aria-label={t("addToolPicker.boundBatchSelection")}
              className="flex items-center gap-1"
            >
              <Button
                type="button"
                variant="ghost"
                disabled={submitting || visibleBoundToSelect.length === 0}
                onClick={() =>
                  setUnbindSelected(
                    (previous) =>
                      new Set([
                        ...previous,
                        ...visibleBoundToSelect.map((entry) => entry.id),
                      ]),
                  )
                }
              >
                {t(
                  search
                    ? "addToolPicker.selectMatches"
                    : "addToolPicker.selectAll",
                )}
              </Button>
              <Button
                type="button"
                variant="ghost"
                disabled={submitting || selectedBindings.length === 0}
                onClick={() => setUnbindSelected(new Set())}
              >
                {t("addToolPicker.clearSelection")}
              </Button>
            </div>
          ) : (
            <div
              role="group"
              aria-label={t("addToolPicker.batchSelection")}
              className="flex items-center gap-1"
            >
              <Button
                type="button"
                variant="ghost"
                disabled={
                  submitting ||
                  section !== "available" ||
                  availableToSelect.size === 0
                }
                onClick={() => updateSelection("selected")}
              >
                {t(
                  search
                    ? "addToolPicker.selectMatches"
                    : "addToolPicker.selectAll",
                )}
              </Button>
              <Button
                type="button"
                variant="ghost"
                disabled={submitting || selected.length === 0}
                onClick={() => updateSelection("unselected")}
              >
                {t("addToolPicker.clearSelection")}
              </Button>
            </div>
          )}
          <div className="ml-auto flex items-center gap-2">
            <Button
              type="button"
              variant="secondary"
              size="lg"
              onClick={() => onOpenChange(false)}
              disabled={submitting}
            >
              {t("uiCopy.cancel")}
            </Button>
            {section === "bound" ? (
              <Button
                ref={unbindButton}
                type="button"
                variant="danger"
                size="lg"
                disabled={submitting || selectedBindings.length === 0}
                onClick={() =>
                  setUnbindPending(selectedBindings.map((entry) => entry.id))
                }
              >
                {t("addToolPicker.unbindCount", {
                  count: selectedBindings.length,
                })}
              </Button>
            ) : (
              <Button
                type="button"
                onClick={handleConfirm}
                disabled={selected.length === 0 || submitting}
                variant="primary"
                size="lg"
              >
                {submitting
                  ? t("uiCopy.binding")
                  : !scanDone && selected.length === 0
                    ? t("uiCopy.scanning")
                    : t("uiCopy.confirmCount", { value1: selected.length })}
              </Button>
            )}
          </div>
        </DialogFooter>
        <ConfirmDialog
          isOpen={unbindPending.length > 0 && (pendingStillBound || submitting)}
          title={t("unbind.confirm")}
          message={t("unbind.generic")}
          details={unbindPending.map((id) => TOOL_META[id].label).join(", ")}
          confirmText={t("unbind.confirm")}
          busy={submitting}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            const button = unbindButton.current;
            (button && !button.disabled ? button : boundTab.current)?.focus();
          }}
          onConfirm={() => void handleUnbind()}
          onCancel={() => setUnbindPending([])}
        />
        <NodeUpgradeDialog
          prompt={nodePrompt}
          onConfirm={() => void confirmNodeUpgrade()}
          onCancel={dismissNodePrompt}
        />
      </DialogContent>
    </Dialog>
  );
}

interface AddToolRowProps {
  entry: ToolEntry;
  status: ToolStatus;
  progress?: InstallProgress;
  disabled: boolean;
  boundChecked: boolean;
  onToggle: () => void;
  onRetry: () => void;
  onManage?: () => void;
  onInstall?: () => void;
}

function AddToolRow({
  entry: { id, label, version },
  status,
  progress,
  disabled,
  boundChecked,
  onToggle,
  onRetry,
  onManage,
  onInstall,
}: AddToolRowProps) {
  const { t } = useTranslation();
  const selectionId = useId();
  const titleId = useId();
  const meta = TOOL_META[id];
  const selectable = canSelect(status) || status === "bound";
  const checked = status === "selected" || (status === "bound" && boundChecked);
  const dimmed = status === "missing" || status === "boundMissing";
  const versionText =
    meta.launchKind === "desktopApp"
      ? [
          t("toolLifecycle.desktopApp"),
          version && `v${version.replace(/^v/, "")}`,
        ]
          .filter(Boolean)
          .join(" · ")
      : version;
  const openExternal = async (url: string) => {
    try {
      await settingsApi.openExternal(url);
    } catch {
      toast.error(t("toolLifecycle.downloadFailed"));
    }
  };

  let detail = versionText ?? t("toolCatalog.installed");
  let action: { label: string; run: () => void } | undefined;
  if (status === "bound" && !version) {
    detail = t("toolLifecycle.bindingRetained");
  } else if (status === "missing") {
    detail = t("toolCatalog.notInstalled");
    action = onInstall
      ? { label: t("uiCopy.install"), run: onInstall }
      : {
          label: t(
            meta.downloadUrl
              ? "uiCopy.downloadTool"
              : "toolLifecycle.upstreamInstructions",
          ),
          run: () => void openExternal(meta.downloadUrl ?? meta.projectUrl),
        };
  } else if (status === "boundMissing") {
    detail = t("toolCatalog.notInstalled");
    if (onManage)
      action = { label: t("toolLifecycle.manageFromHome"), run: onManage };
  } else if (status === "detectionFailed") {
    detail = t("toolLifecycle.detectionFailed");
    action = { label: t("toolLifecycle.retryDetection"), run: onRetry };
  } else if (status === "scanning") {
    detail = t("uiCopy.detecting");
  } else if (status === "installing") {
    detail = progress
      ? `${progress.step}/${progress.total} · ${progress.name}${progress.phase === "waiting" && progress.elapsed !== undefined ? ` · ${progress.elapsed}s` : ""}`
      : t("uiCopy.installing");
  }

  const Information = selectable ? "label" : "div";

  return (
    <li
      className={cn(
        "flex min-h-[44px] items-center gap-2 px-3 transition-colors first:rounded-t-lg last:rounded-b-lg",
        selectable && !disabled && "hover:bg-card-2",
        checked && "bg-brand/5",
      )}
    >
      {selectable && (
        <Checkbox
          id={selectionId}
          aria-labelledby={titleId}
          checked={checked}
          onCheckedChange={onToggle}
          disabled={disabled}
          className="h-4 w-4 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        />
      )}
      <div aria-hidden="true" className="shrink-0">
        <ToolBadge toolId={id} size={30} rounded="md" dimmed={dimmed} />
      </div>
      <Information
        htmlFor={selectable ? selectionId : undefined}
        className={cn(
          "flex min-w-0 flex-1 flex-col justify-center self-stretch py-1",
          selectable && !disabled && "cursor-pointer",
        )}
      >
        <span
          id={titleId}
          className="truncate text-sm font-medium leading-5 text-ink"
          title={label}
        >
          {label}
        </span>
        <span
          className="truncate text-xs leading-4 text-ink-muted"
          title={detail}
        >
          {detail}
        </span>
      </Information>
      {status === "bound" && (
        <Check aria-hidden="true" className="h-4 w-4 shrink-0 text-ok" />
      )}
      {(status === "installing" || status === "scanning") && (
        <LoaderCircle
          aria-hidden="true"
          className="h-4 w-4 shrink-0 text-ink-muted motion-safe:animate-spin"
        />
      )}
      {action && (
        <Button
          type="button"
          size="sm"
          variant={status === "missing" && onInstall ? "secondary" : "ghost"}
          disabled={disabled}
          onClick={action.run}
        >
          {action.label}
        </Button>
      )}
      {(status !== "missing" || onInstall || meta.downloadUrl) && (
        <Button
          type="button"
          variant="icon"
          title={t("toolCatalog.officialFor", { name: label })}
          aria-label={t("toolCatalog.officialFor", { name: label })}
          onClick={() => void openExternal(meta.projectUrl)}
          disabled={disabled}
        >
          <ExternalLink aria-hidden="true" className="h-3.5 w-3.5" />
        </Button>
      )}
    </li>
  );
}
