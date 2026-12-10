import type { TFunction } from "i18next";
import { toast } from "sonner";
import { TOOL_META } from "@/config/toolMeta";
import type { UnbindReport } from "@/lib/api/ofoxBind";

export function toolLabels(ids: string[]): string {
  return ids.map((id) => TOOL_META[id]?.label ?? id).join(", ");
}

export function isClaudeUnbindOwnershipError(error: unknown): boolean {
  return (
    (error instanceof Error ? error.message : String(error)) ===
    "claude_desktop_credential_unverified"
  );
}

export function notifyUnbindFailure(
  error: unknown,
  t: TFunction,
  toolLabel?: string,
) {
  const reason = isClaudeUnbindOwnershipError(error)
    ? t("unbind.claudeDesktopOwnershipChanged")
    : String(error);
  toast.error(
    t("unbind.failed", {
      error: toolLabel ? `${toolLabel}: ${reason}` : reason,
    }),
  );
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

export function notifyUnbindResult(
  toolId: string,
  label: string,
  report: UnbindReport | null,
  t: TFunction,
) {
  const message = t("unbind.success", { tool: label });
  const summary = describeUnbindResult(report, t);
  const restartHint =
    toolId === "antigravity-app"
      ? t("unbind.antigravityAppQuit")
      : toolId === "claude-desktop"
        ? t("unbind.claudeDesktopQuit")
        : undefined;
  const description =
    [summary, restartHint].filter(Boolean).join("\n") || undefined;
  if (report?.legacy) {
    toast.warning(message, { description, duration: 10_000 });
  } else {
    toast.success(message, { description });
  }
}
