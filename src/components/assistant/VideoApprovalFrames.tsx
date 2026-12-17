import { useTranslation } from "react-i18next";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { ProductionProps } from "./VideoPreview";
import { VideoProductFacts, reviewCopy } from "./VideoProduct";
import { MotionDetail, RouteTransition, routeName } from "./VideoRoute";

export function VideoApprovalFrames({
  scope,
  quote,
  plan,
  onError,
  onLoad,
}: Pick<ProductionProps, "scope" | "quote" | "plan"> & {
  onError: () => void;
  onLoad: (key: string) => void;
}) {
  const { t } = useTranslation();
  const { review } = quote;
  const key = "assistant.videoProduction.";
  if (!review) return null;
  return (
    <>
      {quote.product?.verified && (
        <li role="presentation">
          <VideoProductFacts product={quote.product} />
        </li>
      )}
      {quote.rows.some((row) => row.localMotion) && (
        <li role="presentation" className="space-y-1 text-sub text-ink-muted">
          <p>{t("assistant.videoRoute.explain")}</p>
          {quote.rows.some((row) => row.localMotion?.kind === "push") && (
            <p>{t("assistant.videoRoute.continuity")}</p>
          )}
        </li>
      )}
      {review.frames.map((f, i) => {
        const shot = plan.shots[i],
          row = quote.rows[i],
          c = row?.selected;
        const name = t(key + "order", {
          number: i + 1,
          model: routeName(t, row),
          seconds: shot.duration,
        });
        return (
          <li key={f.shotId} className="flex items-start gap-2">
            {[f.attachmentId, f.endId].map(
              (id, k) =>
                id && (
                  <img
                    key={k}
                    className="h-20 w-16 rounded-ctl bg-surface object-contain"
                    src={assistantMediaUrl(
                      scope.sessionId,
                      id,
                      scope.expectedOwner,
                      scope.expectedGeneration,
                    )}
                    alt={
                      k
                        ? t(key + "end")
                        : name + " · " + t("assistant.videoFrame.start")
                    }
                    onError={() => onError()}
                    onLoad={() => onLoad(i + "-" + k)}
                  />
                ),
            )}
            <div className="min-w-0 flex-1">
              <strong>{name}</strong>
              {row?.localMotion ? (
                <MotionDetail motion={row.localMotion} />
              ) : (
                <p>
                  {quote.product?.views[i]?.frontOnly
                    ? t(reviewCopy(quote.product) + "front")
                    : shot.composition + " · " + shot.camera}
                </p>
              )}
              <p className="text-sub text-ink-muted">
                {[
                  row?.localMotion
                    ? t("assistant.videoFrame.start")
                    : c?.resolution,
                  c?.aspectRatio,
                  t(key + (c?.generateAudio ? "audio" : "mute")),
                  c?.costUsd == null
                    ? t("assistant.videoPricing.unknown")
                    : "$" + c.costUsd,
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
              <RouteTransition quote={quote} index={i} />
            </div>
          </li>
        );
      })}
    </>
  );
}
