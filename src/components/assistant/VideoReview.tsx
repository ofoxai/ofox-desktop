import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import { videoTimecode } from "./videoTimecode";

const key = "assistant.creativeReview.";

export function VideoReview({
  plan,
  onJump,
}: {
  plan: AssistantVideoProject;
  onJump: (track: "row" | "shot", index: number) => void;
}) {
  const { t } = useTranslation();
  const { creativeReview: report, script } = plan;
  if (!report || !script) return null;
  const offset = (plan.chapter?.offsetSeconds ?? 0) * 1000;
  const blocking = report.findings.some((f) => f.blocking);
  return (
    <details
      open={blocking}
      className="mb-3 rounded-card border border-line bg-card px-3 py-2 text-ctl"
    >
      <summary className="cursor-pointer font-medium text-ink">
        <span>{t(key + "title")}</span>
        {report.findings.length > 0 && (
          <span className={blocking ? "ml-2 text-warn" : "ml-2 text-ink-2"}>
            {t(key + (blocking ? "required" : "optional"))} ·{" "}
            {report.findings.length}
          </span>
        )}
      </summary>
      {!report.findings.length && (
        <p className="mt-1 text-ink-2">{t(key + "clear")}</p>
      )}
      <ul className="mt-1 divide-y divide-line">
        {report.findings.map((f, index) => {
          const row = f.shotId
            ? -1
            : script.rows.findIndex(
                (r) => r.startMs === f.startMs && r.endMs === f.endMs,
              );
          let cursor = 0;
          const shot = plan.shots.findIndex(
            (s) => (cursor += s.duration * 1000) > f.startMs,
          );
          return (
            <li key={index}>
              <Button
                type="button"
                variant="ghost"
                className="h-auto w-full flex-col items-start gap-1 whitespace-normal px-1 py-2 text-left font-normal"
                onClick={() =>
                  row >= 0
                    ? onJump("row", row)
                    : onJump("shot", Math.max(0, shot))
                }
              >
                <span className={f.blocking ? "text-warn" : "text-brand-ink"}>
                  {videoTimecode(f.startMs + offset)} –{" "}
                  {videoTimecode(f.endMs + offset)} ·{" "}
                  {t(key + (f.blocking ? "required" : "optional"))}
                </span>
                <span className="max-w-full text-ink-2">{f.evidence}</span>
                <span>{t(key + f.kind)}</span>
              </Button>
            </li>
          );
        })}
      </ul>
      <p className="mt-1 text-note text-ink-muted">{t(key + "method")}</p>
    </details>
  );
}
