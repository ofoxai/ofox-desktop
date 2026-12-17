import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
  DialogHeader,
  DialogFooter,
} from "@/components/ui/dialog";
import {
  videoFrameQuote,
  type FrameSource,
  type FrameOffer,
  type FrameEdge,
} from "@/lib/api/videoBudget";
import { videoCut, type CutFile } from "@/lib/api/videoCut";
import type { ProductionProps } from "./VideoPreview";

type Props = Pick<ProductionProps, "scope" | "run" | "disabled"> & {
  label: string;
  blockGeneration?: boolean;
  version: string;
  shotId: string;
  startId: string;
  endId?: string | null;
};

export function VideoFrameEditor({
  scope,
  version,
  shotId,
  label,
  blockGeneration,
  startId,
  endId,
  disabled,
  run,
}: Props) {
  const { t } = useTranslation();
  const [edge, setEdge] = useState<FrameEdge>();
  const [offer, setOffer] = useState<FrameOffer>();
  const [images, setImages] = useState<CutFile[]>();
  const [choice, setChoice] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState(false);
  const revision = useRef(0);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const hasEnd = !!endId;
  const duplicate = choice === (edge === "start" ? endId : startId);
  const title = (position: FrameEdge) =>
    t(
      "assistant.videoFrame." +
        (position === "start" ? "editStart" : hasEnd ? "editEnd" : "addEnd"),
    );
  const close = () => {
    revision.current++;
    setPending(false);
    setEdge(undefined);
    setOffer(undefined);
    setImages(undefined);
    setChoice("");
    setError(false);
  };
  const load = async (action: "pick" | "list" | "quote") => {
    if (!edge || pending || disabled) return;
    const request = ++revision.current;
    setPending(true);
    setError(false);
    setOffer(undefined);
    setImages(undefined);
    setChoice("");
    try {
      if (action === "quote") {
        const price = await videoFrameQuote(scope, version, shotId, edge);
        if (
          price.version !== version ||
          price.edge !== edge ||
          (price.openingId != null && price.openingId !== startId) ||
          price.shotId !== shotId
        )
          throw new Error("stale");
        if (revision.current === request) setOffer(price);
      } else {
        const library = await videoCut(scope, {
          action: action === "pick" ? "importImage" : "inspect",
        });
        if (!library || revision.current !== request) return;
        const files = library.images ?? [];
        setImages(files);
        setChoice(files.at(-1)?.id ?? "");
      }
    } catch {
      if (revision.current === request) setError(true);
    } finally {
      if (revision.current === request) setPending(false);
    }
  };
  const apply = (source: FrameSource) => {
    if (!edge || disabled || pending) return;
    close();
    void run({ action: "frame", version, edit: { shotId, edge, source } });
  };
  return (
    <div className="flex flex-wrap justify-center gap-1">
      {(["start", "end"] as const).map((position) => (
        <Button
          key={position}
          type="button"
          disabled={disabled}
          size="sm"
          variant="secondary"
          onClick={(event) => {
            trigger.current = event.currentTarget;
            setEdge(position);
          }}
        >
          {title(position)}
        </Button>
      ))}
      <Dialog
        open={!!edge}
        onOpenChange={(open) => {
          if (!open) close();
        }}
      >
        <DialogContent
          className="max-w-md [overflow-wrap:anywhere]"
          onEscapeKeyDown={(event) => event.stopPropagation()}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            trigger.current?.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {label} · {title(edge ?? "start")}
            </DialogTitle>
            <DialogDescription>
              {t("assistant.videoFrame.hint")}
            </DialogDescription>
          </DialogHeader>
          <div className="min-h-0 space-y-3 overflow-y-auto px-5 py-3 text-ctl text-ink-2">
            <div className="flex flex-wrap gap-2">
              {(["pick", "list", "quote"] as const).map((action) => (
                <Button
                  key={action}
                  variant="secondary"
                  disabled={pending || disabled}
                  onClick={() => void load(action)}
                >
                  {t("assistant.videoFrame." + action)}
                </Button>
              ))}
            </div>
            {error && (
              <p role="alert" className="text-danger">
                {t("assistant.videoFrame.failed")}
              </p>
            )}
            {pending && (
              <p role="status">{t("assistant.videoFrame.loading")}</p>
            )}
            {images &&
              (images.length ? (
                <MenuSelect
                  aria-label={t("assistant.videoFrame.choose")}
                  value={choice}
                  options={images.map((file, i) => ({
                    value: file.id,
                    label: i + 1 + " · " + file.name,
                    title: file.name,
                  }))}
                  triggerClassName="w-full max-w-full"
                  onChange={setChoice}
                />
              ) : (
                <p role="status">{t("assistant.videoFrame.empty")}</p>
              ))}
            {duplicate && (
              <p role="alert" className="text-danger">
                {t("assistant.errors.videoFrameDuplicate")}
              </p>
            )}
            {offer && (
              <div className="space-y-1 rounded-ctl bg-pill p-2">
                <p>
                  {t("assistant.videoFrame.cost", {
                    model: offer.model,
                    cost: "$" + offer.costUsd,
                  })}
                </p>
                <p>
                  {t("assistant.videoFrame.total", {
                    total: "$" + offer.totalUsd,
                    limit: "$" + offer.limitUsd,
                  })}
                </p>
                {offer.openingId && (
                  <p>{t("assistant.videoFrame.sendOpening")}</p>
                )}
                {offer.overLimit && (
                  <p role="alert" className="text-danger">
                    {t("assistant.videoFrame.limit")}
                  </p>
                )}
              </div>
            )}
          </div>
          <DialogFooter>
            {edge === "end" && hasEnd && !offer && !images && (
              <Button
                variant="dangerGhost"
                disabled={disabled || pending}
                onClick={() => apply({ action: "remove" })}
              >
                {t("assistant.videoFrame.remove")}
              </Button>
            )}
            <Button variant="secondary" onClick={close}>
              {t("common.cancel")}
            </Button>
            {images?.some((f) => f.id === choice) && (
              <Button
                disabled={pending || disabled || duplicate}
                onClick={() =>
                  apply({ action: "replace", attachmentId: choice })
                }
              >
                {t("assistant.videoFrame.replace")}
              </Button>
            )}
            {offer && (
              <Button
                disabled={
                  pending || disabled || blockGeneration || offer.overLimit
                }
                onClick={() => apply({ action: "generate", offer })}
              >
                {t("assistant.videoFrame.confirm")}
              </Button>
            )}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
