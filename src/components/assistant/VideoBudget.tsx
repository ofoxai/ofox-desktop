import { useState, useRef, useEffect, useLayoutEffect } from "react";
import { useTranslation } from "react-i18next";
import { Calculator, ChevronDown, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { VideoEstimate, Price } from "./VideoEstimate";
import { RevisionImpact } from "./RevisionImpact";
import { perSecond } from "./videoPricing";
import { VideoPreview } from "./VideoPreview";
import { VideoNarration } from "./VideoNarration";
import { VideoTrial } from "./VideoTrial";
import {
  MotionDetail,
  RouteTransition,
  VideoRoute,
  routeName,
} from "./VideoRoute";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogHeader,
  DialogFooter,
} from "@/components/ui/dialog";
import {
  assistantErrorKey,
  type AssistantGeneration,
  type AssistantVideoProject,
} from "@/lib/api/assistant";
import {
  videoBudget,
  type BudgetAction,
  type ProjectScope,
  type ShotChoice,
  type VideoBudgetState,
} from "@/lib/api/videoBudget";

function usd(value?: string | null) {
  return value == null ? "—" : "$" + value;
}
function label(option: ShotChoice) {
  return [
    option.model,
    option.resolution,
    option.aspectRatio,
    usd(option.costUsd),
  ]
    .filter(Boolean)
    .join(" · ");
}
// Decimal comparison keeps a sub-cent estimate from rounding into a larger cap.
function compare(a: string, b: string) {
  const [ai, ad = ""] = a.split("."),
    [bi, bd = ""] = b.split(".");
  const scale = Math.max(ad.length, bd.length);
  const integer = (i: string, d: string) => BigInt(i + d.padEnd(scale, "0"));
  return integer(ai, ad) - integer(bi, bd);
}

export function VideoBudget({
  scope,
  plan,
  generations,
  onRevealBudget,
  onQuote,
}: {
  onQuote?: (quote?: VideoBudgetState) => void;
  onRevealBudget?: () => void;
  scope: ProjectScope;
  plan: AssistantVideoProject;
  generations?: AssistantGeneration[];
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const scrollToBudget = useRef(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const editLimit = useRef<HTMLButtonElement>(null);
  const [editing, setEditing] = useState(false);
  const restoreLimitFocus = useRef(false);
  const finishEdit = () => {
    restoreLimitFocus.current = true;
    setEditing(false);
  };
  useLayoutEffect(() => {
    if (!editing && restoreLimitFocus.current) {
      restoreLimitFocus.current = false;
      editLimit.current?.focus();
    }
  }, [editing]);
  const [quote, setQuote] = useState<VideoBudgetState | undefined>(
    plan.production,
  );
  useLayoutEffect(() => {
    onQuote?.(quote);
  }, [quote, onQuote]);
  const [cap, setCap] = useState(plan.production?.limitUsd ?? "");
  const [pending, setPending] = useState(false);
  const running = useRef<BudgetAction | null>(null);
  const [error, setError] = useState<string>();
  const [proposal, setChange] = useState<{
    index: number;
    choice: ShotChoice;
    version: string;
  }>();
  const change = proposal?.version === quote?.version ? proposal : undefined;
  const run = async (action: BudgetAction) => {
    if (running.current) return;
    running.current = action;
    setPending(true);
    setError(undefined);
    // The host reserves an ID before the first POST. Show its controls
    // even if the submit command is still waiting for a response.
    let timer: ReturnType<typeof setTimeout> | undefined;
    async function observeSubmission() {
      if (running.current !== action) return;
      try {
        const saved = await videoBudget(scope, { action: "quote" });
        if (running.current !== action) return;
        if (
          saved.filming &&
          (action.action !== "produceGuided" ||
            saved.version !== action.version)
        ) {
          setQuote(saved);
          setCap(saved.limitUsd);
          running.current = null;
          setPending(false);
          return;
        }
      } catch {
        // The outstanding command owns its error and is never retried.
      }
      if (running.current === action)
        timer = setTimeout(observeSubmission, 1000);
    }
    if (
      ["produce", "produceOnce", "produceNarrated", "produceGuided"].includes(
        action.action,
      )
    )
      timer = setTimeout(observeSubmission, 500);
    try {
      const next = await videoBudget(scope, action);
      if (running.current !== action) return;
      setQuote(next);
      setCap(next.limitUsd);
      if (action.action === "limit") finishEdit();
    } catch (e) {
      if (running.current === action) {
        // The binding dialog keeps its draft and shows the error in place.
        if (action.action === "bindFrames") throw e;
        setError(assistantErrorKey(e));
      }
    } finally {
      clearTimeout(timer);
      if (running.current === action) {
        running.current = null;
        setPending(false);
      }
    }
  };
  const { sessionId, messageId, expectedOwner, expectedGeneration } = scope;
  useEffect(
    () => () => {
      running.current = null;
    },
    [sessionId, messageId, expectedOwner, expectedGeneration],
  );
  useEffect(() => {
    if (!open) return;
    const updated = (event: Event) => {
      const value = (event as CustomEvent<ProjectScope>).detail;
      if (
        value?.sessionId === sessionId &&
        value.messageId === messageId &&
        value.expectedOwner === expectedOwner &&
        value.expectedGeneration === expectedGeneration
      ) {
        void run({ action: "quote" });
      }
    };
    window.addEventListener("ofox-video-retake-updated", updated);
    return () =>
      window.removeEventListener("ofox-video-retake-updated", updated);
  }, [sessionId, messageId, expectedOwner, expectedGeneration, open]);
  useEffect(() => {
    if (!onRevealBudget) return;
    const frame = requestAnimationFrame(() => {
      if (!open) {
        setOpen(true);
        if (!editing) void run({ action: "quote" });
      }
      toggle.current?.focus();
      scrollToBudget.current = !open || pending;
      if (!scrollToBudget.current)
        toggle.current?.scrollIntoView?.({ block: "start" });
      onRevealBudget();
    });
    return () => cancelAnimationFrame(frame);
  }, [onRevealBudget, open, pending, editing]);
  useEffect(() => {
    if (open && !pending && scrollToBudget.current) {
      scrollToBudget.current = false;
      if (document.activeElement === toggle.current)
        toggle.current?.scrollIntoView?.({ block: "start" });
    }
  }, [open, pending]);
  const state = quote?.filming?.state;
  const canRevise =
    state === "paused" &&
    quote?.filming?.jobs.every(
      (j) => j.status === "completed" && j.costUsd != null,
    );
  useEffect(() => {
    if (
      !open ||
      !state ||
      (![
        "queued",
        "running",
        "submitting",
        "narrating",
        "assembling",
        "cancelling",
      ].includes(state) &&
        !(
          state === "paused" &&
          quote?.filming?.jobs.some((j) =>
            ["queued", "submitting"].includes(j.status),
          )
        ))
    )
      return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      if (disposed) return;
      try {
        if (!running.current) {
          const next = await videoBudget(
            { sessionId, messageId, expectedOwner, expectedGeneration },
            { action: "quote" },
          );
          if (!disposed && !running.current) {
            setQuote(next);
            setError(undefined);
            if (next.filming?.state === "completed")
              window.dispatchEvent(
                new CustomEvent("ofox-video-cut-updated", {
                  detail: {
                    sessionId,
                    messageId,
                    expectedOwner,
                    expectedGeneration,
                  },
                }),
              );
          }
        }
      } catch (error) {
        if (!disposed) setError(assistantErrorKey(error));
      }
      if (!disposed) timer = setTimeout(refresh, 2000);
    }
    timer = setTimeout(refresh, 2000);
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, [
    sessionId,
    messageId,
    expectedOwner,
    expectedGeneration,
    open,
    state,
    quote?.version,
  ]);
  const valid =
    cap === quote?.limitUsd || /^\d{1,18}(?:\.\d{1,10})?$/.test(cap);
  const impact =
    quote && valid && compare(cap, quote.firstUsd) < 0
      ? "below"
      : quote && valid && compare(cap, quote.limitUsd) < 0
        ? "lower"
        : null;
  return (
    <section className="mt-3 min-w-0 rounded-card border border-line bg-card p-3 [overflow-wrap:anywhere]">
      <RevisionImpact plan={plan} quote={quote} />
      <Button
        variant="ghost"
        ref={toggle}
        aria-expanded={open}
        className="w-full justify-start"
        onClick={() => {
          scrollToBudget.current = !open;
          if (!open && !editing) void run({ action: "quote" });
          setOpen(!open);
        }}
      >
        <Calculator className="h-4 w-4" aria-hidden />
        {t("assistant.budget.title")}
        <ChevronDown aria-hidden className="ml-auto h-4 w-4" />
      </Button>
      {open && (
        <>
          {pending && (
            <p className="text-sub text-ink-muted">
              {t("assistant.budget.pricing")}
            </p>
          )}
          {error && (
            <p role="alert" className="text-ctl text-ink">
              {t(error)}
            </p>
          )}
          {quote && (
            <div className="space-y-3 pt-2 text-ctl">
              {quote.priceChange && (
                <p className="text-brand-ink" role="alert">
                  {t(
                    !quote.complete || quote.priceChange.partial
                      ? "assistant.videoRecovery.partial"
                      : "assistant.videoPricing.changed",
                    {
                      before: quote.priceChange.previousUsd,
                      after: quote.priceChange.currentUsd,
                      delta: quote.priceChange.deltaUsd,
                    },
                  )}
                </p>
              )}
              <VideoEstimate
                key={"estimate-" + quote.version}
                apex={plan.apex}
                quote={quote}
                disabled={pending || editing}
                onSwitch={(model) =>
                  void run({
                    action: "switchAll",
                    version: quote.version,
                    model,
                  })
                }
              >
                <div className="space-y-2 border-t border-line pt-2">
                  {!editing && (
                    <div className="flex flex-wrap items-center justify-between gap-1">
                      <span>{t("assistant.budget.limit")}</span>
                      <strong className="tabular-nums">
                        <Price
                          value={quote.limitUsd}
                          exact={quote.customLimit}
                        />
                      </strong>
                    </div>
                  )}
                  {(!quote.filming || canRevise) &&
                    (editing ? (
                      <form
                        className="space-y-2"
                        onSubmit={(event) => {
                          event.preventDefault();
                          if (valid && cap !== quote.limitUsd)
                            void run({
                              action: "limit",
                              version: quote.version,
                              limitUsd: cap,
                            });
                        }}
                      >
                        <label className="block">
                          {t("assistant.budget.limit")}
                          <Input
                            autoFocus
                            inputMode="decimal"
                            value={cap}
                            disabled={pending}
                            onChange={(event) => setCap(event.target.value)}
                            aria-invalid={!valid}
                            className="mt-1"
                            onKeyDown={(event) => {
                              if (event.key === "Escape") {
                                event.preventDefault();
                                event.stopPropagation();
                                setCap(quote.limitUsd);
                                finishEdit();
                              }
                            }}
                          />
                        </label>
                        {!valid && (
                          <p role="alert">{t("assistant.budget.invalid")}</p>
                        )}
                        <div className="flex flex-wrap gap-1">
                          <Button
                            type="submit"
                            disabled={
                              !valid || cap === quote.limitUsd || pending
                            }
                          >
                            {t("assistant.budget.save")}
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            disabled={pending}
                            onClick={() => {
                              setCap(quote.limitUsd);
                              finishEdit();
                            }}
                          >
                            {t("assistant.budget.cancel")}
                          </Button>
                        </div>
                      </form>
                    ) : (
                      <div className="flex flex-wrap gap-1">
                        <Button
                          ref={editLimit}
                          variant="secondary"
                          disabled={pending}
                          onClick={() => setEditing(true)}
                        >
                          {t("assistant.budget.adjust")}
                        </Button>
                        {!quote.filming && (
                          <Button
                            variant="ghost"
                            disabled={pending}
                            onClick={() =>
                              void run({
                                action: "refresh",
                                version: quote.version,
                              })
                            }
                          >
                            <RefreshCw aria-hidden className="h-3 w-3" />
                            {t("assistant.budget.refresh")}
                          </Button>
                        )}
                      </div>
                    ))}
                  {impact && (
                    <p role="status" className="text-sub text-brand-ink">
                      {t("assistant.budget." + impact)}
                    </p>
                  )}
                </div>
              </VideoEstimate>
              {!quote.filming &&
              (quote.product?.photos.length ||
                quote.review?.state === "ready") ? (
                <p className="text-sub text-ink-muted">
                  {t("assistant.videoRoute.explain")}
                </p>
              ) : null}
              {quote.rows.map((row, index) => {
                const shot = plan.shots[index];
                const rate =
                  row.selected &&
                  perSecond(row.selected.costUsd, shot?.duration);
                const options = row.options.filter(
                  (o) => o.model !== row.selected?.model,
                );
                return (
                  <div
                    className="space-y-1 border-t border-line pt-2"
                    key={row.shotId}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <strong>
                        {t("assistant.storyboard.shot", { number: index + 1 })}
                      </strong>
                      <span className="text-note text-ink-muted">
                        {t("assistant.video.seconds", {
                          count: plan.shots[index]?.duration ?? 0,
                        })}
                      </span>
                    </div>
                    {row.localMotion ? (
                      <>
                        <p className="font-medium">
                          {routeName(t, row)} · {t("assistant.budget.silent")} ·
                          $0
                        </p>
                        <MotionDetail motion={row.localMotion} />
                      </>
                    ) : row.selected ? (
                      <>
                        <p className="font-medium tabular-nums">
                          {label(row.selected)}
                        </p>
                        <p className="text-note text-ink-muted">
                          {t(
                            row.selected.generateAudio
                              ? "assistant.budget.sound"
                              : "assistant.budget.silent",
                          )}{" "}
                          ·{" "}
                          {t(
                            row.requestedModel &&
                              !shot?.model &&
                              row.requestedModel === plan.defaults?.model
                              ? "assistant.budget.inherited"
                              : row.requestedModel
                                ? "assistant.budget.specific"
                                : "assistant.budget.recommended",
                          )}
                        </p>
                        {rate && (
                          <p className="text-note text-ink-muted tabular-nums">
                            {t("assistant.budget.rate", {
                              rate,
                              duration: shot.duration,
                            })}
                          </p>
                        )}
                      </>
                    ) : (
                      <>
                        <p>{row.requestedModel}</p>
                        <p className="text-brand-ink">
                          {t("assistant.budget." + (row.issue ?? "noMatch"))}
                        </p>
                      </>
                    )}
                    <VideoRoute
                      key={quote.version}
                      scope={scope}
                      quote={quote}
                      plan={plan}
                      index={index}
                      disabled={pending || editing}
                      run={run}
                    />
                    <RouteTransition quote={quote} index={index} />
                    {!quote.filming &&
                      !row.localMotion &&
                      !quote.product?.views[index]?.frontOnly && (
                        <VideoTrial
                          shot={plan.shots[index]}
                          row={row}
                          disabled={pending || editing}
                          compare={(choice) =>
                            setChange({ index, choice, version: quote.version })
                          }
                        />
                      )}
                    {row.selected?.costUsd === null && (
                      <p>{t("assistant.budget.unknown")}</p>
                    )}
                    {!row.localMotion &&
                      (!quote.filming ||
                        (canRevise && index >= quote.filming.jobs.length)) &&
                      options.length > 0 && (
                        <details open={!row.selected}>
                          <summary className="cursor-pointer text-sub text-ink-muted">
                            {t("assistant.budget.other")}
                          </summary>
                          <div className="mt-1 max-h-44 space-y-1 overflow-auto">
                            {options.map((choice) => (
                              <Button
                                key={choice.model}
                                variant="secondary"
                                disabled={pending || editing}
                                className="h-auto min-h-7 w-full justify-start whitespace-normal break-all text-left"
                                onClick={() =>
                                  setChange({
                                    choice,
                                    index,
                                    version: quote.version,
                                  })
                                }
                              >
                                {label(choice)}
                              </Button>
                            ))}
                          </div>
                        </details>
                      )}
                  </div>
                );
              })}
              {!quote.filming && (
                <VideoNarration
                  key={"narration-" + quote.version}
                  scope={scope}
                  plan={plan}
                  quote={quote}
                  disabled={pending || editing || cap !== quote.limitUsd}
                  run={run}
                />
              )}
              <VideoPreview
                scope={scope}
                plan={plan}
                generations={generations}
                quote={quote}
                disabled={pending || editing || cap !== quote.limitUsd}
                run={run}
              />
              <Dialog
                open={!!change}
                onOpenChange={(v) => {
                  if (!v) setChange(undefined);
                }}
              >
                {change && (
                  <DialogContent onEscapeKeyDown={(e) => e.stopPropagation()}>
                    <DialogHeader>
                      <DialogTitle>{t("assistant.budget.switch")}</DialogTitle>
                      <DialogDescription>
                        {t("assistant.budget.confirm", {
                          number: change.index + 1,
                          model: label(change.choice),
                        })}
                      </DialogDescription>
                    </DialogHeader>
                    <DialogFooter>
                      <Button
                        variant="ghost"
                        onClick={() => setChange(undefined)}
                      >
                        {t("assistant.budget.cancel")}
                      </Button>
                      <Button
                        disabled={pending}
                        onClick={() => {
                          setChange(undefined);
                          void run({
                            action: "switch",
                            version: change.version,
                            shotId: quote.rows[change.index].shotId,
                            model: change.choice.model,
                          });
                        }}
                      >
                        {t("assistant.budget.accept")}
                      </Button>
                    </DialogFooter>
                  </DialogContent>
                )}
              </Dialog>
            </div>
          )}
        </>
      )}
    </section>
  );
}
