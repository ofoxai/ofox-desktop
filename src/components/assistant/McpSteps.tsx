import { useTranslation } from "react-i18next";
import type { AssistantMcpStep } from "@/lib/api/assistant";
import { LibraryResourceIcon } from "@/components/library/LibraryResourceIcon";

// Discovery can report an unreachable service even on a plain chat turn.
export function visibleMcpSteps(steps: AssistantMcpStep[]) {
  return steps.filter(
    (step) =>
      step.tool ||
      step.status !== "unavailable" ||
      (step.reason && step.reason !== "unavailable"),
  );
}

export function McpSteps({
  steps: allSteps,
  showCostHint = true,
}: {
  steps: AssistantMcpStep[];
  showCostHint?: boolean;
}) {
  const { t } = useTranslation();
  const steps = visibleMcpSteps(allSteps);
  if (!steps.length) return null;
  return (
    <div className="my-2 space-y-1 text-note text-ink-muted">
      <ol aria-label={t("assistant.mcp.steps")} className="space-y-1">
        {steps.map((step) => (
          <li key={step.id} className="flex items-center gap-2">
            <LibraryResourceIcon
              kind="mcp"
              name={step.server ?? step.tool ?? "MCP"}
              recipeId={step.recipeId ?? undefined}
              className="h-4 w-4 shrink-0"
            />
            <span className="min-w-0 break-words">
              {step.server ?? "MCP"}
              {step.tool ? ` · ${step.tool}` : ""}
            </span>
            <span
              className={
                step.status === "failed" || step.status === "unavailable"
                  ? "text-warn"
                  : "text-ink-faint"
              }
            >
              {t(`assistant.mcp.${step.reason ?? step.status}`)}
            </span>
          </li>
        ))}
      </ol>
      {showCostHint && steps.some((step) => step.tool) && (
        <p className="text-ink-faint">{t("assistant.mcp.externalCost")}</p>
      )}
    </div>
  );
}
