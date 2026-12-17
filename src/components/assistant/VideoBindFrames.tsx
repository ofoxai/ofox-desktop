import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ImagePlus } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { MenuSelect } from "@/components/ui/menu-select";
import { assistantErrorKey } from "@/lib/api/assistant";
import { videoCut, type CutFile } from "@/lib/api/videoCut";
import type { ProductionProps } from "./VideoPreview";
import { sourcePhotoUrl } from "./VideoProduct";
import { VideoShotLabel } from "./VideoShotLabel";

const key = "assistant.videoBindFrames.";
type Slot = { id: string; loaded?: boolean };
type Props = Pick<ProductionProps, "scope" | "plan" | "run" | "disabled"> & {
  version: string;
};

export function VideoBindFrames({
  scope,
  plan,
  version,
  disabled,
  run,
}: Props) {
  const { t } = useTranslation();
  const pickerId = useId();
  const [open, setOpen] = useState(false);
  const [images, setImages] = useState<CutFile[]>([]);
  const [slots, setSlots] = useState<Slot[]>([]);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  const [submitting, setSubmitting] = useState(false);
  const revision = useRef(0);
  const busy = pending || disabled || submitting;
  const remaining = slots.filter((slot) => !slot.id).length;
  const ready =
    slots.length === plan.shots.length &&
    slots.every(
      (slot) => slot.loaded && images.some((file) => file.id === slot.id),
    );
  const options = images.map((file, i) => ({
    value: file.id,
    label: i + 1 + " · " + file.name,
    title: file.name,
  }));
  const load = async (index?: number) => {
    const request = ++revision.current;
    setPending(true);
    setError(undefined);
    try {
      const library = await videoCut(scope, {
        action: index === undefined ? "inspect" : "importImage",
      });
      if (revision.current !== request || !library) return;
      const files = library.images ?? [];
      setImages(files);
      const added = files.at(-1);
      setSlots((current) =>
        current.map((slot, i) => {
          if (index === i && added) return { id: added.id };
          return files.some((file) => file.id === slot.id) ? slot : { id: "" };
        }),
      );
    } catch {
      if (revision.current === request) setError(key + "failed");
    } finally {
      if (revision.current === request) setPending(false);
    }
  };
  const changeOpen = (next: boolean) => {
    if (submitting) return;
    setOpen(next);
    revision.current++;
    setImages([]);
    setSlots(plan.shots.map(() => ({ id: "" })));
    if (next) void load();
  };
  const confirm = async () => {
    if (busy || !ready || !open) return;
    const frames = plan.shots.map((shot, i) => ({
      shotId: shot.id,
      attachmentId: slots[i].id,
    }));
    setError(undefined);
    setSubmitting(true);
    try {
      // A successful quote replaces this dialog with the frame review.
      await run({ action: "bindFrames", version, frames });
    } catch (e) {
      setError(assistantErrorKey(e));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={changeOpen}>
      <DialogTrigger asChild>
        <Button variant="secondary" className="w-full" disabled={disabled}>
          <ImagePlus className="size-4" aria-hidden />
          {t(key + "use")}
        </Button>
      </DialogTrigger>
      <DialogContent onEscapeKeyDown={(e) => e.stopPropagation()}>
        <DialogHeader>
          <DialogTitle>{t(key + "title")}</DialogTitle>
          <DialogDescription>{t(key + "hint")}</DialogDescription>
        </DialogHeader>
        <div className="min-h-0 space-y-3 overflow-y-auto px-[18px] py-3 text-ctl [overflow-wrap:anywhere]">
          <p className="font-medium">{plan.title}</p>
          {slots.map(({ id, loaded }, i) => {
            const shot = plan.shots[i];
            const number = i + 1;
            const result = (value?: boolean) =>
              setSlots((current) =>
                current.map((slot, j) =>
                  j === i && slot.id === id ? { id, loaded: value } : slot,
                ),
              );
            return (
              <div
                key={shot.id}
                className="flex gap-3 rounded-ctl border border-line p-3"
              >
                <div className="flex size-20 shrink-0 items-center justify-center rounded-ctl bg-surface">
                  {id && loaded !== false ? (
                    <img
                      key={id}
                      src={sourcePhotoUrl(scope, version, id)}
                      alt={t(key + "frame", { number })}
                      className="size-full object-contain"
                      onLoad={() => result(true)}
                      onError={() => result(false)}
                    />
                  ) : (
                    <ImagePlus className="size-5 text-ink-muted" aria-hidden />
                  )}
                </div>
                <div className="min-w-0 flex-1 space-y-2">
                  <p className="font-medium">
                    {t("assistant.storyboard.shot", { number })} ·{" "}
                    <VideoShotLabel shot={shot} />
                  </p>
                  {options.length > 0 && (
                    <MenuSelect
                      id={pickerId + i}
                      aria-label={t(key + "choose", { number })}
                      placeholder={t("assistant.videoFrame.list")}
                      value={id}
                      options={options}
                      triggerClassName="w-full max-w-full"
                      disabled={busy}
                      onChange={(next) =>
                        setSlots(
                          slots.map((slot, j) =>
                            i === j ? { id: next } : slot,
                          ),
                        )
                      }
                    />
                  )}
                  {loaded === false && (
                    <p role="alert" className="text-danger">
                      {t("assistant.videoPreview.missing")}
                    </p>
                  )}
                  <div className="flex flex-wrap gap-2">
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={disabled || submitting}
                      aria-disabled={pending}
                      className="aria-disabled:opacity-50"
                      aria-label={t(key + "import", { number })}
                      onClick={() => !busy && void load(i)}
                    >
                      {t("assistant.videoFrame.pick")}
                    </Button>
                    {loaded === false && (
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={busy}
                        aria-label={t(key + "reload", { number })}
                        onClick={() => {
                          document.getElementById(pickerId + i)?.focus();
                          result();
                        }}
                      >
                        {t(key + "retry")}
                      </Button>
                    )}
                    {loaded && remaining > 0 && (
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={busy}
                        onClick={() => {
                          document.getElementById(pickerId + i)?.focus();
                          setSlots(
                            slots.map((slot) => (slot.id ? slot : { id })),
                          );
                        }}
                      >
                        {t(key + "reuse")}
                      </Button>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
        <DialogFooter className="flex-wrap">
          {error && (
            <p role="alert" className="w-full text-ctl text-danger">
              {t(error)}
            </p>
          )}
          <p role="status" className="mr-auto text-ctl text-ink-2">
            {pending ||
            submitting ||
            slots.some((slot) => slot.id && slot.loaded === undefined)
              ? t("assistant.videoFrame.loading")
              : remaining
                ? t(key + "remaining", { remaining })
                : ready
                  ? t(key + "ready")
                  : t("assistant.videoPreview.missing")}
          </p>
          <DialogClose asChild>
            <Button variant="ghost" disabled={submitting}>
              {t("common.cancel")}
            </Button>
          </DialogClose>
          <Button disabled={busy || !ready} onClick={confirm}>
            {t(key + "confirm")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
