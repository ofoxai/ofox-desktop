import { useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { MenuSelect } from "@/components/ui/menu-select";
import { Switch } from "@/components/ui/switch";
import { assistantMediaUrl } from "@/lib/api/assistant";
import { videoCut, type BlenderPreview } from "@/lib/api/videoCut";
import type { ProductionProps } from "./VideoPreview";
import { VideoApprovalFrames } from "./VideoApprovalFrames";
import { usesSourceCopy } from "./VideoProduct";

type Take = BlenderPreview & { digest: string };

// Mounted for one budget revision only. Closing clears consent, and a
// different take must play before the user can approve it.
export function VideoGuide({
  scope,
  quote,
  plan,
  disabled,
  run,
  expenses,
}: ProductionProps & { expenses: ReactNode }) {
  const { t } = useTranslation();
  const key = "assistant.videoGuide.";
  const confirmation = usesSourceCopy(plan, quote)
    ? "assistant.videoSources."
    : key;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [takes, setTakes] = useState<Take[]>([]);
  const [chosen, setChosen] = useState<string>();
  const [playing, setPlaying] = useState<string>();
  const [consent, setConsent] = useState(false);
  const [views, setViews] = useState(false);
  const [loaded, setLoaded] = useState(new Set<string>());
  const [missing, setMissing] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const { filming, review, version } = quote;
  const { apex } = plan;
  if (
    !review ||
    review.state !== "ready" ||
    !apex ||
    quote.narration ||
    quote.retakes?.length
  )
    return null;
  const jobs = filming?.jobs ?? [];
  if (filming && filming.state !== "paused") return null;
  if (
    jobs.some(
      (j) => j.status !== "completed" || !j.outputId || j.costUsd == null,
    )
  ) {
    return jobs.at(-1)?.guide ? (
      <p role="alert">{t(key + "uncertain")}</p>
    ) : null;
  }
  const i = quote.rows.findIndex(
    (row, index) => index >= jobs.length && !row.localMotion,
  );
  const shot = plan.shots[i];
  const choice = quote.rows[i]?.selected;
  if (
    !shot ||
    !choice ||
    quote.product?.views[i]?.frontOnly ||
    (quote.product?.required && !quote.product.verified)
  )
    return null;
  const take = takes.find((v) => v.id === chosen) ?? takes.at(-1);
  const visible = review.frames.every(
    (f, i) => loaded.has(i + "-0") && (!f.endId || loaded.has(i + "-1")),
  );
  const changesView =
    take &&
    (take.scene.camera !== "push" || take.scene.model?.motion === "spin");
  const playable =
    !!take && visible && !missing && playing === take.id && !disabled;
  const ready = playable && (!changesView || views);
  const reset = (id?: string) => {
    setConsent(false);
    setViews(false);
    setMissing(false);
    setPlaying(undefined);
    setChosen(id);
  };
  const inspect = async () => {
    if (!choice.supportsGuide) {
      setError(t(key + "unsupported"));
      return;
    }
    setBusy(true);
    setError(undefined);
    reset();
    setLoaded(new Set());
    try {
      const library = await videoCut(scope, { action: "inspect" });
      const previews =
        library?.previews?.filter(
          (p): p is Take =>
            p.shotId === shot.id &&
            p.seconds === shot.duration &&
            !!p.digest &&
            /^[a-f0-9]{64}$/.test(p.digest),
        ) ?? [];
      if (!previews.length) setError(t(key + "empty"));
      setTakes(previews);
    } catch {
      setError(t("assistant.videoPreview.missing"));
    } finally {
      setBusy(false);
    }
  };
  const close = () => {
    setTakes([]);
    reset();
  };
  const approve = () => {
    if (!consent || !take || !ready) return;
    close();
    void run({
      action: "produceGuided",
      version,
      guide: {
        previewId: take.id,
        shotId: shot.id,
        model: choice.model,
        apex,
        digest: take.digest,
        ...(changesView ? { confirmViews: views } : {}),
        acceptUnknownCost: true,
      },
    });
  };
  return (
    <div className="space-y-2">
      {quote.guideRefused && <p role="alert">{t(key + "refused")}</p>}
      <Button
        ref={trigger}
        variant="secondary"
        className="w-full"
        disabled={disabled || busy}
        onClick={() => void inspect()}
      >
        {t(key + "open", { number: i + 1 })}
      </Button>
      {error && <p role="alert">{error}</p>}
      <Dialog
        open={!!take}
        onOpenChange={(v) => {
          if (!v) close();
        }}
      >
        <DialogContent
          onEscapeKeyDown={(e) => e.stopPropagation()}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            trigger.current?.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{t(key + "title")}</DialogTitle>
            <DialogDescription>
              {t(key + "explain", { apex })}
            </DialogDescription>
          </DialogHeader>
          {take && (
            <div className="min-h-0 space-y-3 overflow-y-auto px-[18px] py-3 text-ctl [overflow-wrap:anywhere]">
              <strong>
                {t(key + "selected", {
                  number: i + 1,
                  model: choice.model,
                  seconds: shot.duration,
                })}
              </strong>
              <MenuSelect
                aria-label={t(key + "choose")}
                value={take.id}
                onChange={reset}
                options={takes.map((p) => ({
                  value: p.id,
                  label:
                    p.name +
                    " · " +
                    t("assistant.videoPrevis." + p.scene.camera),
                }))}
                triggerClassName="w-full max-w-none"
              />
              <video
                key={take.id}
                aria-label={t(key + "choose")}
                src={assistantMediaUrl(
                  scope.sessionId,
                  take.id,
                  scope.expectedOwner,
                  scope.expectedGeneration,
                )}
                playsInline
                controls
                preload="auto"
                className="max-h-48 w-full rounded-ctl bg-surface object-contain"
                onLoadedData={() => setPlaying(take.id)}
                onError={() => setMissing(true)}
              />
              <h4 className="font-medium">{t(key + "baseline")}</h4>
              <ol className="space-y-2">
                <VideoApprovalFrames
                  scope={scope}
                  quote={quote}
                  plan={plan}
                  onLoad={(id) => setLoaded((prev) => new Set(prev).add(id))}
                  onError={() => setMissing(true)}
                />
              </ol>
              <dl className="grid grid-cols-[1fr_auto] gap-x-2 gap-y-1 tabular-nums">
                {(
                  [
                    ["planning", quote.planningUsd],
                    ["preview", quote.previewUsd],
                    ["video", quote.videoUsd],
                    ["first", quote.firstUsd],
                    ["reserve", quote.reserveUsd],
                  ] as const
                ).map(([name, amount]) => (
                  <div className="contents" key={name}>
                    <dt>{t("assistant.budget." + name)}</dt>
                    <dd>
                      {amount == null
                        ? t("assistant.videoPricing.unknown")
                        : "$" + amount}
                    </dd>
                  </div>
                ))}
              </dl>
              {expenses}
              {(quote.planningUsd == null || !quote.complete) && (
                <p>{t("assistant.budget.partial")}</p>
              )}
            </div>
          )}
          <div className="space-y-2 border-t border-line-2 px-[18px] py-2 text-ctl">
            {missing && (
              <p role="alert">{t("assistant.videoPreview.missing")}</p>
            )}
            <p className="text-brand-ink">{t(key + "unknown")}</p>
            {changesView && (
              <label className="flex items-center gap-2">
                <Switch
                  aria-label={t(confirmation + "views")}
                  checked={views}
                  disabled={!playable}
                  onCheckedChange={(v) => {
                    setViews(v);
                    setConsent(false);
                  }}
                />
                {t(confirmation + "views")}
              </label>
            )}
            <label className="flex items-center gap-2">
              <Switch
                aria-label={t(confirmation + "check")}
                checked={consent}
                disabled={!ready}
                onCheckedChange={setConsent}
              />
              {t(confirmation + "check")}
            </label>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={close}>
              {t("assistant.videoProduction.decline")}
            </Button>
            <Button disabled={!ready || !consent} onClick={approve}>
              {t(key + "submit")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
