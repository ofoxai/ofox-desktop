import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { VideoQualityReviewData } from "@/lib/api/videoQualityReview";

export function VideoQualityReview({
  review,
  onSeek,
  onRepair,
  disabled,
}: {
  review?: VideoQualityReviewData;
  onSeek: (frame: number) => void;
  onRepair?: () => void;
  disabled?: boolean;
}) {
  const { t } = useTranslation();
  const k = "assistant.videoReview.";
  if (!review) return <p>{t(k + "unavailable")}</p>;
  const repair = review.issues.some(
    (item) => item.kind === "audio" || item.kind === "subtitle",
  );
  return (
    <section className="space-y-2 rounded-ctl border border-line p-2 [overflow-wrap:anywhere]">
      <h5 className="font-medium text-ink">{t(k + "title")}</h5>
      <p>
        {t(k + "sound")} · {t(k + review.audio)}
        <br />
        {t(k + "captions")} · {t(k + review.captions)}
      </p>
      {review.issues.length === 0 &&
        review.audio === "aligned" &&
        (review.captions === "aligned" || review.captions === "none") && (
          <p>{t(k + "clear")}</p>
        )}
      {review.issues.map((issue, i) => (
        <div key={i} className="space-y-1">
          <Button variant="secondary" onClick={() => onSeek(issue.frame)}>
            {t(k + "seek", {
              shot: issue.shot,
              seconds: (issue.frame / 24).toFixed(2),
            })}
          </Button>
          <p>{t(k + issue.kind, { value: issue.value })}</p>
        </div>
      ))}
      {repair && onRepair && (
        <Button
          className="h-auto whitespace-normal"
          disabled={disabled}
          variant="secondary"
          onClick={onRepair}
        >
          {t(k + "repair")}
        </Button>
      )}
      <p className="text-note text-ink-muted">{t(k + "manualCheck")}</p>
    </section>
  );
}
