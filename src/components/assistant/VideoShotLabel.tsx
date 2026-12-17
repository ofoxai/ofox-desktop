import { useTranslation } from "react-i18next";
import type { AssistantVideoProject } from "@/lib/api/assistant";

type Shot = AssistantVideoProject["shots"][number];

// Local effects use the opening frame. The original composition may describe
// a generated action, so only carry over the purpose and selling point.
export function LocalShotLabel({
  shot,
  frontOnly,
}: {
  shot: Shot;
  frontOnly?: boolean;
}) {
  const { t } = useTranslation();
  if (frontOnly) return t("assistant.videoSources.front");
  return shot.purpose || shot.sellingPoint ? (
    <VideoShotLabel shot={shot} />
  ) : (
    t("assistant.videoFrame.start")
  );
}

/** Older plans used sellingPoint for both narrative and product descriptions. */
export function VideoShotLabel({
  shot,
  heading = false,
}: {
  shot?: Shot;
  heading?: boolean;
}) {
  const { t } = useTranslation();
  const title = shot?.purpose || shot?.sellingPoint || shot?.composition;
  if (!title) return null;
  return (
    <>
      {heading ? (
        <h3 className="mb-2 mt-2.5 text-ui font-semibold text-ink">{title}</h3>
      ) : (
        title
      )}
      {shot?.sellingPoint && shot.sellingPoint !== title && (
        <span className="mb-1 block text-ctl font-normal text-ink-2">
          <span className="mr-2 text-note text-ink-muted">
            {t("assistant.videoScript.sellingPoint")}
          </span>
          <span>{shot.sellingPoint}</span>
        </span>
      )}
    </>
  );
}
