import { useTranslation } from "react-i18next";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { VideoBudgetState } from "@/lib/api/videoBudget";
const k = "assistant.revisionCosts.";
export function RevisionImpact({
  plan,
  quote,
}: {
  plan: AssistantVideoProject;
  quote?: Pick<VideoBudgetState, "narration" | "rows">;
}) {
  const { t } = useTranslation();
  const impact = plan.revisionImpact;
  if (!impact) return null;
  const changed = impact.speechRows ?? [];
  const lines = changed.flatMap((index) => {
    const row = plan.script?.rows[index];
    return [row?.voiceover, row?.dialogue].filter(Boolean);
  });
  const narration = quote?.narration;
  // Whole-film and manually entered narration may be unrelated to the edit.
  const recording =
    lines.length &&
    narration?.status === "planned" &&
    lines.join("\n") === narration.script.text
      ? narration.estimateUsd
      : undefined;
  const number = (id: string) =>
    (plan.timeline?.clips ?? plan.shots).findIndex(
      (s) => ("shotId" in s ? s.shotId : s.id) === id,
    ) + 1;
  return (
    <section className="mb-2 space-y-1 rounded-ctl border border-line p-2.5 text-ctl [overflow-wrap:anywhere]">
      <h4 className="font-medium text-ink">{t(k + "title")}</h4>
      {!impact.visual.length && <p>{t(k + "local")}</p>}
      {impact.quotes.map((line) => {
        const usd = quote
          ? quote.rows.find((r) => r.shotId === line.shotId)?.selected?.costUsd
          : line.usd;
        return (
          <p
            key={line.shotId}
            className="flex items-center justify-between gap-2"
          >
            <span>{t(k + "shot", { number: number(line.shotId) })}</span>
            <span className="tabular-nums">
              {usd == null ? t(k + "unknown") : "$" + usd}
            </span>
          </p>
        );
      })}
      {impact.voice && (
        <p className="text-warn">
          {changed.length > 0 &&
            t(k + "lines", { rows: changed.map((i) => i + 1).join(", ") })}{" "}
          {recording != null
            ? t(k + "recording", { usd: recording })
            : t(k + "voice")}
        </p>
      )}
      {impact.neighbors.length > 0 && (
        <p>
          {t(k + "neighbors", {
            shots: impact.neighbors.map(number).join(", "),
          })}
        </p>
      )}
      <p className="text-note text-ink-muted">{t(k + "total")}</p>
      {impact.history.some((h) => h.costs.length > 0) && (
        <p>{t(k + "ceiling")}</p>
      )}
      {impact.history.length > 0 && (
        <details>
          <summary className="cursor-pointer text-brand-ink">
            {t(k + "prior", { count: impact.history.length })}
          </summary>
          {impact.history.map((h, i) => (
            <p key={i} className="tabular-nums">
              {new Date(h.quotedAt).toLocaleString()} ·{" "}
              {t(k + "outputs", { count: h.originalIds.length })} ·{" "}
              {h.costs.map((v) => "$" + v).join(" + ") || "—"}
            </p>
          ))}
        </details>
      )}
    </section>
  );
}
