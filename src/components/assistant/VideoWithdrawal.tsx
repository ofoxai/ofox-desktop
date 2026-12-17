import { useTranslation } from "react-i18next";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { ProjectScope } from "@/lib/api/videoBudget";
import { presentVideoRevision } from "@/lib/api/videoRevision";
import { Button } from "@/components/ui/button";
const k = "assistant.evidenceEdit.";
export function WithdrawalEffects({ plan }: { plan: AssistantVideoProject }) {
  const { t } = useTranslation();
  const last = plan.withdrawalLog?.at(-1);
  if (!last) return null;
  return (
    <section className="mb-2 space-y-1 rounded-ctl border border-line p-2.5 text-ctl [overflow-wrap:anywhere]">
      <h4 className="font-medium text-ink">
        {t(k + "impact")} · {last.source}
      </h4>
      <ul className="divide-y divide-line">
        {last.spots.map((spot, i) => (
          <li key={i} className="py-1">
            <span className="text-ink-muted">
              {t(k + spot.field, { number: spot.index + 1 })}
            </span>{" "}
            · {spot.sample}
          </li>
        ))}
      </ul>
      <p className="text-note text-ink-muted">{t(k + "check")}</p>
    </section>
  );
}
export function VideoWithdrawal({
  plan,
  scope,
}: {
  plan: AssistantVideoProject;
  scope: ProjectScope;
}) {
  const { t } = useTranslation();
  const sources =
    plan.creativeBrief?.support.filter(
      (item) => item.kind === "user" || item.kind === "observation",
    ) ?? [];
  return (
    <>
      <WithdrawalEffects plan={plan} />
      {!!sources.length && plan.apex && (
        <details className="mb-3 rounded-card border border-line bg-card p-3 text-ctl">
          <summary className="cursor-pointer font-medium text-ink">
            {t(k + "title")}
          </summary>
          <p className="my-2 text-note text-ink-muted">{t(k + "desc")}</p>
          {sources.map((item, i) => (
            <div
              key={i}
              className="flex flex-wrap items-center justify-between gap-2 py-1"
            >
              <span className="min-w-0 [overflow-wrap:anywhere]">
                {item.text}
              </span>
              <Button
                size="sm"
                variant="ghost"
                aria-label={t(k + "choose") + " · " + item.text}
                onClick={() =>
                  void presentVideoRevision(scope, {
                    kind: "withdrawal",
                    request: { text: item.text },
                  })
                }
              >
                {t(k + "choose")}
              </Button>
            </div>
          ))}
        </details>
      )}
    </>
  );
}
