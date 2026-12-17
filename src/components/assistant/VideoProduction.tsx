import { useState } from "react";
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
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { ProductionProps } from "./VideoPreview";
import { VideoApprovalFrames } from "./VideoApprovalFrames";
import { VideoGuide } from "./VideoGuide";
import { NarrationSummary } from "./VideoNarration";
import { Price } from "./VideoEstimate";
import { displayUsd, money } from "./videoPricing";

export function VideoProduction({
  scope,
  quote,
  plan,
  generations,
  blockProduction,
  disabled,
  run,
}: ProductionProps & { blockProduction?: boolean }) {
  const { t } = useTranslation();
  const [approvedVersion, setApprovedVersion] = useState<string>();
  const [missing, setMissing] = useState<string>();
  const [loaded, setLoaded] = useState<Set<string>>(() => new Set());
  const { review, filming, version } = quote;
  if (!review) return null;
  const allVisible = review.frames.every(
    (f, i) => loaded.has(i + "-0") && (!f.endId || loaded.has(i + "-1")),
  );
  const jobs = filming?.jobs ?? [];
  const retakes = quote.retakes ?? [];
  const unknown = quote.rows
    .slice(jobs.length)
    .find((r) => r.selected?.costUsd === null);
  const alternative = unknown?.options.find((o) => o.costUsd != null);
  const outstanding =
    jobs.some(
      (j) =>
        (!j.heldUsd ||
          !["submitting", "queued", "running", "downloading"].includes(
            j.status,
          )) &&
        j.costUsd == null,
    ) ||
    quote.narration?.status === "unknown" ||
    retakes.some(
      (r) => r.costUsd == null && !["submitting", "queued"].includes(r.status),
    );
  const partialSpend = outstanding || quote.planningUsd == null;
  const spent =
    money(quote.planningUsd) +
    money(review.spentUsd) +
    money(quote.narration?.costUsd) +
    retakes.reduce((s, r) => s + money(r.costUsd), 0n) +
    jobs.reduce((s, j) => s + money(j.costUsd), 0n);
  const held =
    retakes.reduce(
      (s, r) => s + (r.costUsd == null ? money(r.offer.costUsd) : 0n),
      0n,
    ) +
    jobs.reduce((s, j) => s + money(j.heldUsd), 0n) +
    (quote.narration?.status === "submitting"
      ? money(quote.narration.estimateUsd)
      : 0n);
  const left = money(quote.limitUsd) - spent - held;
  const remaining =
    quote.rows
      .filter((r) => !jobs.some((j) => j.shotId === r.shotId))
      .reduce((s, r) => s + money(r.selected?.costUsd), 0n) +
    (quote.narration?.status === "planned"
      ? money(quote.narration.estimateUsd)
      : 0n);
  const staleRouting =
    quote.rows.some((row) => row.localMotion) &&
    plan.shots.some((shot, index) => {
      const row = quote.rows[index],
        frame = review.frames[index];
      return (
        row?.shotId !== shot.id ||
        frame?.shotId !== shot.id ||
        !frame.attachmentId ||
        !!(row.localMotion && frame.endId)
      );
    });
  const unavailable =
    staleRouting ||
    disabled ||
    (!!quote.narration &&
      (!quote.complete || quote.narration.status !== "planned")) ||
    (!quote.complete && (!unknown || !quote.rows.every((r) => r.selected))) ||
    quote.belowEstimate ||
    remaining > left ||
    review.frames.length !== plan.shots.length;
  const key = "assistant.videoProduction.";
  const recovery = "assistant.videoRecovery.";
  const last = jobs.at(-1);
  const active = last && ["submitting", "queued"].includes(last.status);
  // The budget reserves one shot at a time. Only refine its display with
  // the current reply's media event. Receipts and controls stay host-owned.
  const live =
    active && last.callId
      ? generations?.find(
          (g) =>
            g.kind === "video" &&
            g.apex === plan.apex &&
            g.toolCallId === last.callId &&
            ["queued", "in_progress", "downloading"].includes(g.status),
        )
      : undefined;
  const retry = last && ["downloadFailed", "queryPaused"].includes(last.status);
  const allDone =
    jobs.length === plan.shots.length &&
    jobs.every((j) => j.status === "completed");
  const nextCloud = quote.rows.findIndex(
    (row, index) => index >= jobs.length && !row.localMotion,
  );
  const nextShot = quote.rows[jobs.length]?.selected;
  const canResumeVoice =
    !quote.narration ||
    (!unknown &&
      (quote.narration.status === "completed" ||
        (quote.narration.status === "planned" && remaining <= left)));
  const once = t(recovery + "once", {
    number: nextCloud + 1,
    model: quote.rows[nextCloud]?.selected?.model,
  });
  const expenses = (
    <dl className="grid grid-cols-[1fr_auto] gap-x-2 gap-y-1 text-ctl tabular-nums [&>dd]:text-right">
      <dt>{t(key + (partialSpend && spent > 0n ? "knownSpend" : "spent"))}</dt>
      <dd>
        {partialSpend && spent === 0n ? (
          t("assistant.videoPricing.unknown")
        ) : (
          <Price value={spent} />
        )}
      </dd>
      <dt>{t(key + "held")}</dt>
      <dd>
        {outstanding ? (
          t("assistant.videoPricing.unknown")
        ) : (
          <Price value={held} />
        )}
      </dd>
      <dt>{t(key + "left")}</dt>
      <dd>
        {partialSpend ? (
          t("assistant.videoPricing.unknown")
        ) : (
          <Price value={left} />
        )}
      </dd>
      <dt>
        {t(
          quote.narration
            ? "assistant.videoNarration.remaining"
            : key + "planned",
        )}
      </dt>
      <dd>
        {unknown ? (
          t("assistant.videoPricing.unknown")
        ) : (
          <Price value={remaining} />
        )}
      </dd>
      <dt>{t("assistant.budget.limit")}</dt>
      <dd>
        <Price value={quote.limitUsd} exact={quote.customLimit} />
      </dd>
    </dl>
  );
  const guide = (
    <VideoGuide
      key={JSON.stringify([
        scope.expectedOwner,
        scope.expectedGeneration,
        scope.sessionId,
        scope.messageId,
        plan.apex,
        version,
      ])}
      scope={scope}
      plan={plan}
      quote={quote}
      disabled={unavailable}
      run={run}
      expenses={expenses}
    />
  );
  if (filming)
    return (
      <div className="space-y-2">
        {guide}
        <h4 className="font-medium">{t(key + "progress")}</h4>
        {quote.narration && (
          <NarrationSummary value={quote.narration} scope={scope} />
        )}
        <p role="status">
          {t("assistant.videoAssembly.progress", {
            done: jobs.filter((j) => j.status === "completed").length,
            total: plan.shots.length,
          })}
        </p>
        {filming.state === "assembling" && (
          <p>{t("assistant.videoAssembly.assembling")}</p>
        )}
        {["cancelled", "cancelling"].includes(filming.state) && (
          <p role="status">{t(recovery + filming.state)}</p>
        )}
        {filming.state === "paused" && (
          <p role="status">
            {t(
              active
                ? recovery + "pending"
                : outstanding && !retry
                  ? recovery + "unknown"
                  : key + "paused",
            )}
          </p>
        )}
        {filming.outputId && (
          <>
            <p>{t("assistant.videoAssembly.completed")}</p>
            <video
              controls
              playsInline
              preload="metadata"
              className="max-h-80 w-full rounded-ctl"
              src={assistantMediaUrl(
                scope.sessionId,
                filming.outputId,
                scope.expectedOwner,
                scope.expectedGeneration,
              )}
            />
            <p className="text-sub text-ink-muted">
              {t("assistant.videoAssembly.details")}
            </p>
          </>
        )}
        {expenses}
        <ol>
          {jobs.map((j) => (
            <li key={j.shotId}>
              {t("assistant.storyboard.shot", {
                number: plan.shots.findIndex((s) => s.id === j.shotId) + 1,
              })}{" "}
              ·{" "}
              {j === last && live
                ? t("assistant.video.status." + live.status)
                : t(
                    ([
                      "downloadFailed",
                      "queryPaused",
                      "unknown",
                      "stopped",
                      "failed",
                    ].includes(j.status)
                      ? recovery
                      : key) + j.status,
                  )}
              {j === last && live?.submittedAt && (
                <span className="tabular-nums">
                  {" · "}
                  {t("assistant.video.seconds", {
                    count: Math.max(
                      0,
                      Math.floor((Date.now() - live.submittedAt) / 1000),
                    ),
                  })}
                </span>
              )}
              {j.callId?.startsWith("local-") ? (
                <span className="tabular-nums">
                  {" "}
                  · {t("assistant.videoRoute.localDone")}
                </span>
              ) : (
                j.costUsd != null && (
                  <span className="tabular-nums" title={"$" + j.costUsd}>
                    {" · "}
                    {t("assistant.videoPricing.reported", {
                      cost: displayUsd(j.costUsd),
                    })}
                  </span>
                )
              )}
              {j.guide && (
                <span className="ms-2 text-sub text-ink-muted">
                  {t("assistant.videoGuide.loaded", { name: "Blender" })}
                </span>
              )}
            </li>
          ))}
        </ol>
        {filming.state === "paused" &&
          !!unknown &&
          !quote.narration &&
          !active &&
          !retry && (
            <div role="alert" className="text-note text-brand-ink">
              <p>{t("assistant.videoPricing.exception")}</p>
              {alternative && (
                <p>
                  {t("assistant.videoPricing.alternative", {
                    model: alternative.model,
                    cost: alternative.costUsd,
                  })}
                </p>
              )}
            </div>
          )}
        {!["completed", "cancelled"].includes(filming.state) && (
          <div className="flex flex-wrap gap-1">
            {filming.state === "paused" ? (
              retry || active ? (
                <Button
                  disabled={disabled}
                  onClick={() => void run({ action: "resume", version })}
                >
                  {t(
                    recovery +
                      (last?.status === "downloadFailed"
                        ? "download"
                        : "query"),
                  )}
                </Button>
              ) : last?.status === "completed" &&
                canResumeVoice &&
                (!outstanding || (allDone && !quote.narration)) ? (
                <Button
                  disabled={
                    disabled ||
                    blockProduction ||
                    (!allDone && (remaining > left || !nextShot))
                  }
                  onClick={() =>
                    void run({
                      action: unknown ? "resumeOnce" : "resume",
                      version,
                    })
                  }
                >
                  {unknown
                    ? once
                    : t(
                        recovery +
                          (allDone && quote.narration?.status !== "planned"
                            ? "render"
                            : "resume"),
                      )}
                </Button>
              ) : null
            ) : (
              !["cancelling", "narrating"].includes(filming.state) && (
                <Button
                  disabled={disabled}
                  onClick={() => void run({ action: "pause", version })}
                >
                  {t(recovery + "pause")}
                </Button>
              )
            )}
            {filming.state !== "narrating" && (
              <Button
                variant="ghost"
                disabled={disabled}
                onClick={() => void run({ action: "cancel", version })}
              >
                {t(recovery + "cancel")}
              </Button>
            )}
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => void run({ action: "quote" })}
            >
              {t(recovery + "check")}
            </Button>
          </div>
        )}
      </div>
    );
  const decide = (approve: boolean) => {
    setApprovedVersion(undefined);
    if (approvedVersion === version)
      void run({
        action: approve
          ? quote.narration
            ? "produceNarrated"
            : unknown
              ? "produceOnce"
              : "produce"
          : "declineVideo",
        version,
      });
  };
  return (
    <>
      {guide}
      {staleRouting && (
        <p role="alert" className="text-brand-ink">
          {t("assistant.videoCut.stale")}
        </p>
      )}
      <Button
        className="w-full"
        disabled={unavailable}
        onClick={() => {
          setMissing(undefined);
          setLoaded(new Set());
          setApprovedVersion(version);
        }}
      >
        {t(key + "review")}
      </Button>
      <Dialog
        open={approvedVersion === version}
        onOpenChange={(open) => {
          if (!open) setApprovedVersion(undefined);
        }}
      >
        <DialogContent onEscapeKeyDown={(e) => e.stopPropagation()}>
          <DialogHeader>
            <DialogTitle>{t(key + "title")}</DialogTitle>
            <DialogDescription>{t(key + "info")}</DialogDescription>
          </DialogHeader>
          <ol className="min-h-0 space-y-3 overflow-y-auto px-[18px] py-3 text-ctl [overflow-wrap:anywhere]">
            {quote.narration && (
              <li role="presentation">
                <NarrationSummary value={quote.narration} scope={scope} />
              </li>
            )}
            <VideoApprovalFrames
              scope={scope}
              quote={quote}
              plan={plan}
              onError={() => setMissing(version)}
              onLoad={(id) =>
                setLoaded((previous) => new Set(previous).add(id))
              }
            />
          </ol>
          <div className="space-y-2 border-t border-line-2 px-[18px] py-3">
            {expenses}
            {unknown && (
              <div className="text-note text-brand-ink" role="alert">
                <p>{t("assistant.videoPricing.exception")}</p>
                {alternative && (
                  <p>
                    {t("assistant.videoPricing.alternative", {
                      model: alternative.model,
                      cost: alternative.costUsd,
                    })}
                  </p>
                )}
              </div>
            )}
            {quote.planningUsd == null && (
              <p className="text-note text-brand-ink">
                {t("assistant.budget.partial")}
              </p>
            )}
            {missing === version && (
              <p role="alert">{t("assistant.videoPreview.missing")}</p>
            )}
          </div>
          <DialogFooter>
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => decide(false)}
            >
              {t(key + "decline")}
            </Button>
            <Button
              disabled={unavailable || missing === version || !allVisible}
              onClick={() => decide(true)}
            >
              {unknown
                ? once
                : t(
                    quote.narration
                      ? "assistant.videoNarration.approve"
                      : key + "accept",
                  )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}
