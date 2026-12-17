import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type {
  BudgetRow,
  LocalMotion,
  VideoBudgetState,
} from "@/lib/api/videoBudget";
import type { ProductionProps } from "./VideoPreview";
import { sourcePhotoUrl } from "./VideoProduct";
import { VideoPhotoFocus } from "./VideoPhotoMotion";
import {
  defaultLocalMotion,
  usesZoom,
  VideoRouteEditor,
} from "./VideoRouteEditor";

const key = "assistant.videoRoute.";

export function routeName(t: TFunction, row?: BudgetRow) {
  if (row?.localMotion)
    return t(key + "local", { motion: t(key + row.localMotion.kind) });
  return row?.selected
    ? t(key + "cloud", { model: row.selected.model })
    : undefined;
}

export function MotionDetail({ motion }: { motion: LocalMotion }) {
  const { t } = useTranslation();
  if (motion.kind === "still") return null;
  return (
    <p className="text-note tabular-nums text-ink-muted">
      {motion.kind === "ambient"
        ? t(key + "ambientDetail")
        : t(key + "detail", { zoom: motion.zoom, x: motion.x, y: motion.y })}
    </p>
  );
}

// A reviewed frame is authoritative even when the project also has photos.
// Never reselect the original after the user edits or generates a keyframe.
function source(quote: VideoBudgetState, shotId: string) {
  const { review, product } = quote;
  if (review && review.state !== "declined") {
    if (review.state !== "ready") return;
    const frame = review.frames.find((f) => f.shotId === shotId);
    return frame?.endId ? undefined : frame?.attachmentId;
  }
  if (!product || quote.generateFrames || quote.previewModel) return;
  const id =
    product.views.find((view) => view.shotId === shotId)?.imageId ??
    (product.photos.length === 1 ? product.photos[0] : undefined);
  return id && product.photos.includes(id) ? id : undefined;
}

export function RouteTransition({
  quote,
  index,
}: {
  quote: VideoBudgetState;
  index: number;
}) {
  const { t } = useTranslation();
  const from = quote.rows[index],
    to = quote.rows[index + 1];
  if (!from || !to || (!from.localMotion && !to.localMotion)) return null;
  let transition = "mixed";
  if (from.localMotion && to.localMotion) {
    const a = from.localMotion,
      b = to.localMotion;
    if (source(quote, from.shotId) !== source(quote, to.shotId)) {
      transition = "different";
    } else if (b.kind === "pull") {
      transition =
        a.kind === "push" && a.zoom === b.zoom && a.x === b.x && a.y === b.y
          ? "aligned"
          : "jump";
    } else return null;
  }
  return (
    <p
      className={
        transition === "aligned"
          ? "text-note text-ink-muted"
          : "text-note text-brand-ink"
      }
    >
      {t(key + transition, {
        from: index + 1,
        to: index + 2,
      })}
    </p>
  );
}

export function VideoRoute({
  scope,
  quote,
  plan,
  index,
  disabled,
  run,
}: ProductionProps & { index: number }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [missing, setMissing] = useState(false);
  const { shotId, localMotion, requestedModel } = quote.rows[index];
  const hint = plan.shots[index]?.productionHint;
  const suggested = hint && hint !== "cloud" ? hint : undefined;
  const initial = localMotion ?? defaultLocalMotion(suggested ?? "still");
  const [draft, setDraft] = useState(initial);
  const id = source(quote, shotId);
  if (quote.filming) return null;
  if (!id && !localMotion && hint !== "cloud") {
    if (!suggested) return null;
    const end = quote.review?.frames.some(
      (f) => f.shotId === shotId && f.endId,
    );
    return (
      <p className="text-note text-ink-muted">
        {t(key + (end ? "end" : "needsFrame"), { motion: t(key + suggested) })}
      </p>
    );
  }
  const { version } = quote;
  const title = t(key + "edit", { number: index + 1 });
  const photo = open && id && (
    <img
      className="block max-h-44 max-w-full rounded-ctl"
      src={
        quote.review?.state === "ready"
          ? assistantMediaUrl(
              scope.sessionId,
              id,
              scope.expectedOwner,
              scope.expectedGeneration,
            )
          : sourcePhotoUrl(scope, version, id)
      }
      alt={t("assistant.videoFrame.start")}
      onError={() => setMissing(true)}
    />
  );
  const apply = (motion: LocalMotion | null) => {
    if (disabled) return;
    setOpen(false);
    void run({ action: "route", version, shotId, motion });
  };
  return (
    <div className="space-y-1">
      {localMotion && requestedModel && (
        <p className="text-note text-ink-muted">
          {t(key + "saved", { model: requestedModel })}
        </p>
      )}
      {hint === "cloud" && !localMotion && (
        <p className="text-note text-ink-muted">{t(key + "recommendCloud")}</p>
      )}
      <div className="flex flex-wrap gap-1">
        {suggested && suggested !== localMotion?.kind && id && (
          <Button
            size="sm"
            variant="secondary"
            disabled={disabled}
            onClick={() => apply(defaultLocalMotion(suggested))}
          >
            {t(key + "suggestion", { motion: t(key + suggested) })}
          </Button>
        )}
        {id && (
          <Dialog
            open={open}
            onOpenChange={(value) => {
              if (value) {
                setDraft(initial);
                setMissing(false);
              }
              setOpen(value);
            }}
          >
            <DialogTrigger asChild>
              <Button
                size="sm"
                variant="ghost"
                disabled={disabled}
                aria-label={title}
              >
                {t(key + (localMotion ? "adjust" : "choose"))}
              </Button>
            </DialogTrigger>
            <DialogContent
              className="flex max-h-[85vh] max-w-md flex-col [overflow-wrap:anywhere]"
              onEscapeKeyDown={(e) => e.stopPropagation()}
            >
              <DialogHeader>
                <DialogTitle>{title}</DialogTitle>
                <DialogDescription>{t(key + "explain")}</DialogDescription>
              </DialogHeader>
              <div className="min-h-0 space-y-2 overflow-y-auto px-5 py-3 text-ctl">
                {missing ? (
                  <p role="alert">{t("assistant.videoPreview.missing")}</p>
                ) : (
                  <div className="flex justify-center">
                    {usesZoom(draft.kind) ? (
                      <VideoPhotoFocus
                        disabled={disabled}
                        point={draft}
                        setPoint={(point) => setDraft({ ...draft, ...point })}
                      >
                        {photo}
                      </VideoPhotoFocus>
                    ) : (
                      photo
                    )}
                  </div>
                )}
                <VideoRouteEditor
                  motion={draft}
                  onChange={setDraft}
                  disabled={disabled}
                />
              </div>
              <DialogFooter>
                <Button variant="ghost" onClick={() => setOpen(false)}>
                  {t("assistant.budget.cancel")}
                </Button>
                <Button
                  disabled={disabled || missing}
                  onClick={() => apply(draft)}
                >
                  {t(key + "apply")}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        )}
        {localMotion && (
          <Button
            variant="secondary"
            size="sm"
            disabled={disabled}
            onClick={() => apply(null)}
          >
            {t(key + "restore")}
          </Button>
        )}
      </div>
    </div>
  );
}
