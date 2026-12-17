import { Fragment, useState } from "react";
import { useTranslation } from "react-i18next";
import { Film } from "lucide-react";
import { Button } from "@/components/ui/button";
import { videoTimecode } from "./videoTimecode";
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
import type {
  AssistantAttachment,
  AssistantModel,
  AssistantSendRequest,
  AssistantVideoProject,
} from "@/lib/api/assistant";

export function VideoReferenceAction({
  files,
  model,
  disabled,
  hasBrief,
  incompatible,
  onConfirm,
}: {
  files: AssistantAttachment[];
  model?: AssistantModel;
  disabled: boolean;
  hasBrief: boolean;
  incompatible: boolean;
  onConfirm: (
    consent: NonNullable<AssistantSendRequest["videoReference"]>,
  ) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const video = files.find((f) => f.mimeType === "video/mp4");
  if (!video) return null;
  if (
    !model?.supportsImages ||
    model.tools === false ||
    (model.kind ?? "chat") !== "chat"
  )
    return (
      <p className="mt-1 text-note text-warn">
        {t("assistant.referenceVideo.vision")}
      </p>
    );
  if (
    incompatible ||
    files.length > 8 ||
    files.some(
      (f) =>
        f !== video &&
        !["image/jpeg", "image/png", "image/webp"].includes(f.mimeType),
    )
  )
    return (
      <p className="mt-1 text-note text-warn">
        {t("assistant.referenceVideo.materials")}
      </p>
    );
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      <Dialog open={open && !disabled && hasBrief} onOpenChange={setOpen}>
        <DialogTrigger asChild>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={disabled || !hasBrief}
          >
            <Film aria-hidden className="h-3.5 w-3.5" />
            {t("assistant.referenceVideo.action")}
          </Button>
        </DialogTrigger>
        <DialogContent className="max-w-md [overflow-wrap:anywhere]">
          <DialogHeader>
            <DialogTitle>{t("assistant.referenceVideo.action")}</DialogTitle>
            <DialogDescription>
              {t("assistant.referenceVideo.description", { name: video.name })}
            </DialogDescription>
          </DialogHeader>
          <p className="px-5 text-ctl leading-relaxed text-ink-2">
            {t("assistant.referenceVideo.transfer", { model: model.name })}
          </p>
          <p className="px-5 py-3 text-ctl leading-relaxed text-ink-muted">
            {t("assistant.referenceVideo.rights")}
          </p>
          <DialogFooter>
            <DialogClose asChild>
              <Button type="button" variant="secondary">
                {t("common.cancel")}
              </Button>
            </DialogClose>
            <Button
              type="button"
              disabled={disabled || !hasBrief}
              onClick={() => {
                setOpen(false);
                onConfirm({ attachmentId: video.id, modelId: model.id });
              }}
            >
              {t("assistant.referenceVideo.confirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <p className="text-note text-ink-muted">
        {t(
          hasBrief
            ? "assistant.referenceVideo.hint"
            : "assistant.referenceVideo.brief",
        )}
      </p>
    </div>
  );
}

const fields = [
  "composition",
  "light",
  "movement",
  "edit",
  "sound",
  "rule",
] as const;

export function VideoReferenceStudy({
  rows,
}: {
  rows: NonNullable<AssistantVideoProject["referenceStudy"]>;
}) {
  const { t } = useTranslation();
  return (
    <details className="mb-3 rounded-card border border-line bg-card p-3 [overflow-wrap:anywhere]">
      <summary className="cursor-pointer rounded-ctl text-ctl font-medium text-ink focus-visible:outline-brand">
        {t("assistant.referenceVideo.summary", { total: rows.length })}
      </summary>
      <p className="mt-2 text-note leading-relaxed text-ink-muted">
        {t("assistant.referenceVideo.uncertainty")}
      </p>
      <ol className="divide-y divide-line">
        {rows.map(({ timing, observation }, index) => (
          <li key={timing.startMs} className="py-3 last:pb-0">
            <div className="mb-2 flex flex-wrap gap-x-2 gap-y-1 text-note tabular-nums text-ink-muted">
              <span className="font-medium text-ink">
                {t("assistant.creativeBrief.segment", { number: index + 1 })}
              </span>
              <span className="font-medium text-brand-ink">
                {videoTimecode(timing.startMs)} – {videoTimecode(timing.endMs)}
              </span>
              <span>
                {timing.rmsDb == null
                  ? t("assistant.referenceVideo.noTrack")
                  : timing.rmsDb + " dBFS"}
              </span>
              {timing.peakMs != null && (
                <span>
                  {t("assistant.referenceVideo.peak", {
                    time: videoTimecode(timing.peakMs),
                  })}
                </span>
              )}
            </div>
            <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-ctl leading-relaxed text-ink-2">
              {fields.map((key) => (
                <Fragment key={key}>
                  <dt className="text-ink-muted">
                    {t("assistant.referenceVideo." + key)}
                  </dt>
                  <dd
                    className={
                      key === "rule" ? "font-medium text-ink" : undefined
                    }
                  >
                    {observation[key]}
                  </dd>
                </Fragment>
              ))}
            </dl>
          </li>
        ))}
      </ol>
    </details>
  );
}
