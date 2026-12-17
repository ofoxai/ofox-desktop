import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MenuSelect } from "@/components/ui/menu-select";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
  DialogTrigger,
} from "@/components/ui/dialog";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type {
  ProductReview,
  ProductFacts,
  ProductView,
} from "@/lib/api/videoBudget";
import type { ProductionProps } from "./VideoPreview";
import { VideoShotLabel } from "./VideoShotLabel";

const fields = ["shape", "material", "color", "packaging", "logo"] as const;
const key = "assistant.videoProduct.";

export function sourcePhotoUrl(
  scope: ProductionProps["scope"],
  version: string,
  id: string,
) {
  return assistantMediaUrl(
    scope.sessionId,
    id,
    scope.expectedOwner,
    scope.expectedGeneration,
  ).replace(
    "?",
    `/product/${encodeURIComponent(scope.messageId)}/${encodeURIComponent(version)}?`,
  );
}

export function reviewCopy(product?: ProductReview) {
  return product?.sourcesOnly ? "assistant.videoSources." : key;
}

export function reviewedFront(
  product: ProductReview | undefined,
  shotId: string,
) {
  return product?.verified &&
    product.views.some((view) => view.shotId === shotId && view.frontOnly)
    ? reviewCopy(product) + "front"
    : undefined;
}

function reviewFormCopy(product: ProductReview) {
  return product.sourcesOnly && !product.photos.length
    ? "assistant.videoAngles."
    : reviewCopy(product);
}

// A host review is authoritative, including legacy reviews without a flag.
export function usesSourceCopy(
  plan: ProductionProps["plan"],
  quote = plan.production,
) {
  return quote?.product ? quote.product.sourcesOnly === true : !!plan.script;
}

export function VideoProductFacts({ product }: { product?: ProductReview }) {
  const { t } = useTranslation();
  if (!product?.verified) return null;
  return (
    <div className="space-y-1 rounded-ctl bg-pill p-2 text-sub [overflow-wrap:anywhere]">
      <p className="font-medium">{t(reviewFormCopy(product) + "verified")}</p>
      {fields.map(
        (f) =>
          product.facts[f] && (
            <p key={f}>
              {t(key + f)} · {product.facts[f]}
            </p>
          ),
      )}
    </div>
  );
}

export function VideoProduct({
  product,
  plan,
  scope,
  version,
  disabled,
  run,
}: Omit<ProductionProps, "quote"> & {
  product: ProductReview;
  version: string;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [facts, setFacts] = useState<ProductFacts>(product.facts);
  const [views, setViews] = useState(product.views);
  const [missing, setMissing] = useState(false);
  const [loaded, setLoaded] = useState<Set<string>>(() => new Set());
  const copy = reviewFormCopy(product);
  const front = t(reviewCopy(product) + "front");
  const anglesOnly = product.sourcesOnly && !product.photos.length;
  const edit = t(copy + "edit");
  const unavailable =
    disabled || missing || !product.photos.every((id) => loaded.has(id));
  const patch = (i: number, change: Partial<ProductView>) =>
    setViews((rows) =>
      rows.map((view, j) => (i === j ? { ...view, ...change } : view)),
    );
  const photo = (i: number) => t(key + "photo", { number: i + 1 });
  const save = () => {
    if (unavailable) return;
    setOpen(false);
    void run({ action: "product", version, facts, views });
  };
  if (anglesOnly && !product.required && !product.verified) return null;
  return (
    <div className="space-y-2">
      <VideoProductFacts product={product} />
      {product.required && !product.verified && (
        <p className="text-sub text-brand-ink">{t(copy + "required")}</p>
      )}
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (next) {
            setFacts(product.facts);
            setViews(product.views);
            setMissing(false);
            setLoaded(new Set());
          }
          setOpen(next);
        }}
      >
        <DialogTrigger asChild>
          <Button
            variant={
              product.required && !product.verified ? "primary" : "secondary"
            }
            className={
              product.required && !product.verified ? "w-full" : undefined
            }
            disabled={disabled}
          >
            {edit}
          </Button>
        </DialogTrigger>
        <DialogContent
          className="max-w-lg [overflow-wrap:anywhere]"
          onEscapeKeyDown={(e) => e.stopPropagation()}
        >
          <DialogHeader>
            <DialogTitle>{edit}</DialogTitle>
            <DialogDescription>{t(copy + "help")}</DialogDescription>
          </DialogHeader>
          <div className="min-h-0 space-y-3 overflow-y-auto px-5 py-3 text-ctl">
            {product.photos.length > 0 && (
              <div className="grid grid-cols-3 gap-2">
                {product.photos.map((id, i) => {
                  return (
                    <figure key={id}>
                      <img
                        src={sourcePhotoUrl(scope, version, id)}
                        alt={photo(i)}
                        className="h-24 w-full rounded-ctl bg-surface object-contain"
                        onLoad={() => setLoaded((ids) => new Set(ids).add(id))}
                        onError={() => setMissing(true)}
                      />
                      <figcaption className="text-center text-note text-ink-muted">
                        {photo(i)}
                      </figcaption>
                    </figure>
                  );
                })}
              </div>
            )}
            {missing && (
              <p role="alert" className="text-danger">
                {t("assistant.videoPreview.missing")}
              </p>
            )}
            {!product.sourcesOnly &&
              fields.map((f) => (
                <label key={f} className="block space-y-1">
                  <span>{t(key + f)}</span>
                  <Input
                    maxLength={160}
                    value={facts[f] ?? ""}
                    placeholder={t(key + "unknown")}
                    onChange={(event) =>
                      setFacts({ ...facts, [f]: event.target.value })
                    }
                  />
                </label>
              ))}
            {views.map((view, i) => {
              const allow = product.allowAngle?.includes(view.shotId);
              if (
                !product.sourcesOnly &&
                product.photos.length < 2 &&
                !view.frontOnly &&
                !allow
              )
                return null;
              const label = t(key + "use", { number: i + 1 });
              return (
                <div
                  key={view.shotId}
                  className="space-y-1 border-t border-line pt-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <strong>
                      {t("assistant.storyboard.shot", { number: i + 1 })} ·{" "}
                      <VideoShotLabel shot={plan.shots[i]} />
                    </strong>
                    {product.sourcesOnly && product.photos.length === 1 && (
                      <span className="text-sub text-ink-muted">
                        {photo(0)}
                      </span>
                    )}
                    {product.photos.length > 1 && (
                      <MenuSelect
                        aria-label={label}
                        value={view.imageId ?? ""}
                        options={product.photos.map((id, j) => ({
                          label: photo(j),
                          value: id,
                        }))}
                        onChange={(imageId) =>
                          patch(i, {
                            imageId,
                            frontOnly: view.frontOnly || !!allow,
                          })
                        }
                      />
                    )}
                  </div>
                  {view.frontOnly && (
                    <>
                      <p className="text-sub text-ink-muted">
                        {t(key + "missing")}
                      </p>
                      <p>{front}</p>
                    </>
                  )}
                  {allow && (
                    <Button
                      variant="secondary"
                      size="sm"
                      className="h-auto whitespace-normal py-1"
                      disabled={unavailable}
                      onClick={() => patch(i, { frontOnly: !view.frontOnly })}
                    >
                      {view.frontOnly ? t(key + "evidence") : front}
                    </Button>
                  )}
                </div>
              );
            })}
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button disabled={unavailable} onClick={save}>
              {t(copy + "save")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
