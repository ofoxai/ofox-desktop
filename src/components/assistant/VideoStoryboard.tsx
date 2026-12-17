import { useCallback, useState } from "react";
import { RevisionImpact } from "./RevisionImpact";
import { VideoWithdrawal } from "./VideoWithdrawal";
import { useTranslation } from "react-i18next";
import { Clapperboard } from "lucide-react";
import type {
  AssistantGeneration,
  AssistantVideoProject,
} from "@/lib/api/assistant";
import type { ProjectScope, VideoBudgetState } from "@/lib/api/videoBudget";
import { VideoBudget } from "./VideoBudget";
import { VideoCreativeBrief } from "./VideoCreativeBrief";
import { VideoCut } from "./VideoCut";
import { VideoDirections } from "./VideoDirections";
import { VideoReferenceStudy } from "./VideoReference";
import { VideoPlatforms } from "./VideoPlatforms";
import { VideoRevision } from "./VideoRevision";
import { VideoSequence } from "./VideoSequence";
import { videoTimecode } from "./videoTimecode";

function timecode(seconds: number) {
  return videoTimecode(seconds * 1000, false);
}

export function VideoStoryboard({
  plan,
  generations,
  authority,
  messageId,
  onRevealBudget,
}: {
  plan: AssistantVideoProject;
  generations?: AssistantGeneration[];
  authority: Omit<ProjectScope, "messageId">;
  messageId: string;
  onRevealBudget?: () => void;
}) {
  const { t } = useTranslation();
  const budgetKey = JSON.stringify([
    authority.expectedOwner,
    authority.expectedGeneration,
    authority.sessionId,
    messageId,
    plan.apex,
    plan.editHistory?.at(-1)?.id,
  ]);
  const [observed, setObserved] = useState<{
    key: string;
    quote: VideoBudgetState;
  }>();
  const observeQuote = useCallback(
    (quote?: VideoBudgetState) =>
      setObserved(quote && { key: budgetKey, quote }),
    [budgetKey],
  );
  // The budget panel receives review changes before the chat snapshot does.
  // Show the host's decision without rewriting the editable storyboard.
  const reviewed =
    observed?.key === budgetKey
      ? { ...plan, production: observed.quote }
      : plan;
  const [edited, setEdited] = useState<{
    key: string;
    timeline: AssistantVideoProject["timeline"];
  }>();
  const editKey = JSON.stringify([budgetKey, plan.timeline?.version]);
  const onTimeline = useCallback(
    (timeline: AssistantVideoProject["timeline"]) =>
      setEdited({ key: editKey, timeline }),
    [editKey],
  );
  const director = plan.directorVersion;
  const total = plan.shots.reduce((sum, shot) => sum + shot.duration, 0);
  const chapter = plan.chapter;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-3">
      <div className="mb-3 flex items-center gap-2 text-sub text-ink-2">
        <Clapperboard aria-hidden className="h-4 w-4 text-brand-ink" />
        <span>
          {t("assistant.storyboard.summary", { total: plan.shots.length })}
        </span>
        <span className="ml-auto tabular-nums">{timecode(total)}</span>
      </div>
      {chapter && (
        <div className="mb-3 space-y-1 text-note text-ink-muted">
          <p className="font-medium tabular-nums text-ink">
            {t("assistant.videoChapters.position", {
              index: chapter.number,
              total: chapter.count,
            })}{" "}
            · {timecode(chapter.offsetSeconds)} –{" "}
            {timecode(chapter.offsetSeconds + total)} /{" "}
            {timecode(chapter.totalSeconds)}
          </p>
          <p>{t("assistant.videoChapters.scope")}</p>
          {chapter.number < chapter.count && (
            <p>{t("assistant.videoChapters.next")}</p>
          )}
        </div>
      )}
      {director && (
        <div className="mb-3 text-note text-ink-muted">
          {/^[a-f0-9]{64}$/.test(director.digest) && (
            <p title={director.digest}>
              {director.revision
                ? t("assistant.directorVersion.signed", {
                    revision: director.revision,
                  })
                : t("assistant.directorVersion.bundled")}{" "}
              · {director.digest.slice(0, 10)}
            </p>
          )}
          {director.notice && (
            <p role="status" className="text-warn">
              {t(`assistant.directorVersion.${director.notice}`)}
            </p>
          )}
        </div>
      )}
      {plan.creativeBrief && <VideoCreativeBrief brief={plan.creativeBrief} />}
      {plan.direction && <VideoDirections direction={plan.direction} />}
      {plan.referenceStudy?.length ? (
        <VideoReferenceStudy rows={plan.referenceStudy} />
      ) : null}
      {plan.apex && (
        <VideoRevision plan={plan} scope={{ ...authority, messageId }} />
      )}
      <VideoWithdrawal plan={plan} scope={{ ...authority, messageId }} />
      {!plan.apex && <RevisionImpact plan={plan} quote={plan.production} />}
      <VideoSequence plan={reviewed} />
      {plan.apex && plan.creativeBrief && plan.script && (
        <VideoPlatforms
          observedQuote={reviewed.production?.version ?? ""}
          key={JSON.stringify([
            authority.expectedOwner,
            authority.expectedGeneration,
            authority.sessionId,
            messageId,
            plan.apex,
            plan.creativeBrief,
            plan.timeline?.version,
            plan.withdrawn,
            plan.script,
            plan.shots,
          ])}
          scope={{ ...authority, messageId }}
        />
      )}
      {plan.apex && (
        <>
          <VideoBudget
            key={budgetKey}
            scope={{ ...authority, messageId }}
            plan={
              edited?.key === editKey
                ? { ...plan, timeline: edited.timeline }
                : plan
            }
            generations={generations}
            onQuote={observeQuote}
            onRevealBudget={onRevealBudget}
          />
          <VideoCut
            onTimeline={onTimeline}
            authority={authority}
            messageId={messageId}
            plan={reviewed}
          />
        </>
      )}
    </div>
  );
}
