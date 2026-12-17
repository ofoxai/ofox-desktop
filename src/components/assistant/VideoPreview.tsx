import { useLayoutEffect, useRef, useState } from "react";
import { VideoProduction } from "./VideoProduction";
import { MotionDetail, RouteTransition, routeName } from "./VideoRoute";
import { VideoFrameEditor } from "./VideoFrameEditor";
import { VideoBindFrames } from "./VideoBindFrames";
import {
  VideoProduct,
  VideoProductFacts,
  reviewCopy,
  usesSourceCopy,
} from "./VideoProduct";
import { LocalShotLabel, VideoShotLabel } from "./VideoShotLabel";
import { ScriptColumns } from "./VideoSequence";
import { videoTimecode } from "./videoTimecode";
import { displayUsd } from "./videoPricing";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogHeader,
  DialogFooter,
} from "@/components/ui/dialog";
import {
  assistantMediaUrl,
  type AssistantGeneration,
  type AssistantVideoProject,
} from "@/lib/api/assistant";
import type {
  ProjectScope,
  BudgetAction,
  VideoBudgetState,
} from "@/lib/api/videoBudget";

export interface ProductionProps {
  scope: ProjectScope;
  plan: AssistantVideoProject;
  generations?: AssistantGeneration[];
  quote: VideoBudgetState;
  disabled: boolean;
  run: (action: BudgetAction) => Promise<void>;
}

function Still({
  scope,
  id,
  alt,
}: {
  scope: ProjectScope;
  id: string;
  alt: string;
}) {
  const { t } = useTranslation();
  const [missing, setMissing] = useState(false);
  return missing ? (
    <p role="alert">{t("assistant.videoPreview.missing")}</p>
  ) : (
    <img
      className="max-h-48 w-full rounded-ctl bg-surface object-contain"
      alt={alt}
      src={assistantMediaUrl(
        scope.sessionId,
        id,
        scope.expectedOwner,
        scope.expectedGeneration,
      )}
      onError={() => setMissing(true)}
    />
  );
}

export function VideoPreview({
  scope,
  plan,
  generations,
  quote,
  disabled,
  run,
}: ProductionProps) {
  const { t } = useTranslation();
  const [confirm, setConfirm] = useState<string>();
  const { review, version } = quote;
  const focusAfterBinding = useRef(false);
  const reviewHeading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    if (!disabled && focusAfterBinding.current) {
      focusAfterBinding.current = false;
      reviewHeading.current?.focus();
    }
  }, [disabled, review]);
  const needsProduct = quote.product?.required && !quote.product.verified;
  const selected = plan.direction?.concepts[plan.direction.recommended];
  const tl = plan.timeline;
  const brand = tl?.layer?.brand;
  const withdrawn =
    brand &&
    plan.withdrawn?.some(
      (term) =>
        term.trim() &&
        [brand.title, ...brand.captions].some((cue) =>
          cue?.text.toLowerCase().includes(term.toLowerCase()),
        ),
    );
  const conflict =
    !!tl &&
    (!quote.filming || quote.filming.state === "paused") &&
    (!!withdrawn ||
      !tl.outputId ||
      tl.clips.length !== plan.shots.length ||
      tl.clips.some(
        (c, i) =>
          !c.photoMove ||
          c.shotId !== plan.shots[i].id ||
          c.startFrame !== 0 ||
          c.frames !== plan.shots[i].duration * 24,
      ) ||
      (!!quote.narration &&
        (tl.mix?.tracks.filter((t) => t.bus !== "narration").length ?? 0) >=
          8));
  const local = quote.previewModel == null && quote.previewUsd === "0";
  const hasLocalShots = quote.rows.some((row) => row.localMotion);
  const front = t(reviewCopy(quote.product) + "front");
  const hasPhotos = !!quote.product?.photos.length;
  const localText = !hasPhotos
    ? t("assistant.videoSources.free")
    : usesSourceCopy(plan, quote)
      ? t("assistant.videoSources.local")
      : t("assistant.videoPreview.local");
  const blocked = plan.creativeReview?.findings.some((f) => f.blocking);
  const canBind =
    !needsProduct &&
    !hasPhotos &&
    !hasLocalShots &&
    !quote.filming &&
    (!review ||
      (review.state === "declined" &&
        !review.frames.length &&
        review.spentUsd === "0")) &&
    plan.shots.length > 0 &&
    plan.shots.length === quote.rows.length &&
    plan.shots.every((shot, i) => shot.id === quote.rows[i].shotId);
  const withinBudget =
    !(quote.previewModel && (blocked || conflict)) &&
    (quote.complete ||
      (quote.previewUsd != null && quote.rows.every((row) => row.selected))) &&
    !quote.belowEstimate;
  const authorized =
    !disabled && !needsProduct && ((local && hasPhotos) || withinBudget);
  const close = (accept: boolean) => {
    setConfirm(undefined);
    if (confirm === version)
      void run({ action: accept ? "preview" : "declinePreview", version });
  };
  const summary = (exact: boolean) => {
    const amount = (value: string | null) =>
      value == null
        ? t("assistant.videoPricing.unknown")
        : exact
          ? "$" + value
          : displayUsd(value);
    return t("assistant.videoPreview.price", {
      preview: amount(quote.previewUsd),
      first: amount(quote.firstUsd),
      limit: quote.customLimit ? "$" + quote.limitUsd : amount(quote.limitUsd),
    });
  };
  if (review && review.state !== "declined" && (!needsProduct || quote.filming))
    return (
      <section className="space-y-2 border-t border-line pt-3">
        <h3 className="text-ui font-medium" ref={reviewHeading} tabIndex={-1}>
          {t("assistant.videoPreview." + review.state)}
        </h3>
        <p className="text-sub text-ink-muted">
          {t("assistant.videoPreview.spent", { cost: "$" + review.spentUsd })}
        </p>
        {review.frames.map((frame) => {
          const i = plan.shots.findIndex((shot) => shot.id === frame.shotId);
          const label = t("assistant.storyboard.shot", { number: i + 1 });
          return (
            <figure key={frame.shotId} className="space-y-1">
              <figcaption>
                {label} ·{" "}
                {quote.rows[i]?.localMotion ? (
                  routeName(t, quote.rows[i])
                ) : quote.product?.views[i]?.frontOnly ? (
                  front
                ) : (
                  <VideoShotLabel shot={plan.shots[i]} />
                )}
              </figcaption>
              <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,135px),1fr))] gap-2">
                {(["start", "end"] as const).map((edge) => {
                  const file =
                    edge === "start" ? frame.attachmentId : frame.endId;
                  if (!file) return null;
                  const position = t("assistant.videoFrame." + edge);
                  return (
                    <div className="space-y-1" key={edge}>
                      <Still
                        key={file}
                        scope={scope}
                        id={file}
                        alt={label + " · " + position}
                      />
                      <p className="text-center text-note text-ink-muted">
                        {position}
                      </p>
                    </div>
                  );
                })}
              </div>
              {review.state === "ready" &&
                !quote.filming &&
                (quote.rows[i]?.localMotion ? (
                  <p className="text-note text-ink-muted">
                    {t("assistant.videoRoute.locked")}
                  </p>
                ) : (
                  <VideoFrameEditor
                    key={JSON.stringify([
                      scope.expectedOwner,
                      scope.expectedGeneration,
                      scope.sessionId,
                      scope.messageId,
                      version,
                    ])}
                    scope={scope}
                    version={version}
                    label={label}
                    shotId={frame.shotId}
                    startId={frame.attachmentId}
                    endId={frame.endId}
                    disabled={disabled}
                    blockGeneration={conflict}
                    run={run}
                  />
                ))}
            </figure>
          );
        })}
        {review.state === "ready" && conflict && (
          <p role="alert" className="text-danger">
            {t("assistant.errors.videoExistingEdit")}
          </p>
        )}
        {review.state === "ready" && (
          <VideoProduction
            scope={scope}
            plan={plan}
            generations={generations}
            quote={quote}
            blockProduction={conflict}
            disabled={disabled || ((conflict || !!blocked) && !quote.filming)}
            run={run}
          />
        )}
      </section>
    );
  return (
    <section className="space-y-2 border-t border-line pt-3">
      {review?.state === "declined" && (
        <p role="status">{t("assistant.videoPreview.declined")}</p>
      )}
      {local && <p>{localText}</p>}
      {quote.previewModel && conflict && (
        <p role="alert" className="text-danger">
          {t("assistant.errors.videoExistingEdit")}
        </p>
      )}
      {quote.product && (
        <VideoProduct
          key={version}
          product={quote.product}
          plan={plan}
          scope={scope}
          version={version}
          disabled={disabled}
          run={run}
        />
      )}
      {hasPhotos && hasLocalShots && (
        <p className="text-note text-ink-muted">
          {t("assistant.videoRoute.locked")}
        </p>
      )}
      {hasPhotos && !hasLocalShots && (local || quote.generateFrames) && (
        <Button
          variant="ghost"
          disabled={disabled}
          onClick={() =>
            void run({
              action: "frameMode",
              version,
              generate: !quote.generateFrames,
            })
          }
        >
          {t(
            "assistant.videoPreview." +
              (quote.generateFrames ? "useLocal" : "useAI"),
          )}
        </Button>
      )}
      {canBind && (
        <VideoBindFrames
          key={JSON.stringify([
            scope.sessionId,
            scope.messageId,
            scope.expectedOwner,
            scope.expectedGeneration,
            version,
          ])}
          scope={scope}
          plan={plan}
          version={version}
          disabled={disabled}
          run={(action) => {
            focusAfterBinding.current = true;
            return run(action);
          }}
        />
      )}
      {!needsProduct && (
        <Button
          className="w-full"
          disabled={!authorized}
          onClick={() => setConfirm(version)}
        >
          {t("assistant.videoPreview.title")}
        </Button>
      )}
      <Dialog
        open={confirm === version}
        onOpenChange={(open) => {
          if (!open) setConfirm(undefined);
        }}
      >
        <DialogContent
          className="flex max-h-[85vh] flex-col"
          onEscapeKeyDown={(e) => e.stopPropagation()}
        >
          <DialogHeader>
            <DialogTitle>{t("assistant.videoPreview.review")}</DialogTitle>
            <DialogDescription>
              {t("assistant.videoPreview.info")}
            </DialogDescription>
          </DialogHeader>
          <div className="min-h-0 space-y-3 overflow-y-auto px-[18px] py-3 text-ctl [overflow-wrap:anywhere]">
            <h3 className="text-ui font-medium">{plan.title}</h3>
            <VideoProductFacts product={quote.product} />
            {selected && (
              <p>
                {selected.title} · {selected.premise}
              </p>
            )}
            {plan.script && (
              <details>
                <summary className="cursor-pointer font-medium">
                  {t("assistant.videoScript.rows")}
                </summary>
                <ol className="divide-y divide-line">
                  {plan.script.rows.map((row) => {
                    const offset = (plan.chapter?.offsetSeconds ?? 0) * 1000;
                    return (
                      <li key={row.startMs} className="py-2">
                        <span className="text-note tabular-nums text-ink-muted">
                          {videoTimecode(offset + row.startMs)} –{" "}
                          {videoTimecode(offset + row.endMs)}
                        </span>
                        <ScriptColumns
                          row={row}
                          plan={plan}
                          production={quote}
                        />
                      </li>
                    );
                  })}
                </ol>
              </details>
            )}
            {plan.shots.map((shot, i) => (
              <div className="border-t border-line pt-2" key={shot.id}>
                <strong>
                  {t("assistant.storyboard.shot", { number: i + 1 })} ·{" "}
                  {quote.rows[i]?.localMotion ? (
                    <LocalShotLabel
                      shot={shot}
                      frontOnly={quote.product?.views[i]?.frontOnly}
                    />
                  ) : quote.product?.views[i]?.frontOnly ? (
                    front
                  ) : (
                    <VideoShotLabel shot={shot} />
                  )}
                </strong>
                {!quote.rows[i]?.localMotion &&
                  !quote.product?.views[i]?.frontOnly && (
                    <p>
                      {shot.composition} · {shot.camera}
                    </p>
                  )}
                {quote.product?.views[i]?.imageId && (
                  <p className="text-sub text-ink-muted">
                    {t("assistant.videoProduct.photo", {
                      number:
                        quote.product.photos.indexOf(
                          quote.product.views[i].imageId!,
                        ) + 1,
                    })}
                  </p>
                )}
                <p className="text-sub text-ink-muted">
                  {t("assistant.video.seconds", { count: shot.duration })} ·{" "}
                  {routeName(t, quote.rows[i])}
                  {quote.rows[i]?.selected?.costUsd != null &&
                    " · $" + quote.rows[i].selected.costUsd}
                </p>
                {quote.rows[i]?.localMotion && (
                  <MotionDetail motion={quote.rows[i].localMotion} />
                )}
                <RouteTransition quote={quote} index={i} />
              </div>
            ))}
          </div>
          <div className="space-y-1 border-t border-line-2 bg-surface px-[18px] py-3 text-ctl">
            <p>{local ? localText : quote.previewModel}</p>
            <p className="font-medium tabular-nums" title={summary(true)}>
              {summary(false)}
            </p>
            {(!quote.complete || quote.planningUsd == null) && (
              <p className="text-note text-brand-ink">
                {t("assistant.budget.partial")}
              </p>
            )}
          </div>
          <DialogFooter>
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => close(false)}
            >
              {t("assistant.videoPreview.decline")}
            </Button>
            <Button disabled={!authorized} onClick={() => close(true)}>
              {t("assistant.videoPreview.accept")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
