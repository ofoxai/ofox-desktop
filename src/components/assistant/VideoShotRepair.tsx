import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { CutLibrary, CutOperation } from "@/lib/api/videoCut";
import { VideoRouteEditor, defaultLocalMotion } from "./VideoRouteEditor";

export function VideoShotRepair({
  library,
  disabled,
  onRender,
}: {
  library: CutLibrary;
  disabled: boolean;
  onRender: (action: Extract<CutOperation, { action: "replacePhoto" }>) => void;
}) {
  const { t } = useTranslation();
  const k = "assistant.photoRepair.";
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState<string>();
  const [motion, setMotion] = useState(() => defaultLocalMotion("still"));
  const timeline = library.timeline;
  if (!timeline?.outputId) return null;
  const choices = timeline.clips.flatMap(({ shotId }, index) => {
    const id = library.repairSources?.[shotId];
    const source = id && library.sources.find((file) => file.id === id);
    return source ? [{ shotId, number: index + 1, source }] : [];
  });
  if (!choices.length) return null;
  const shot = choices.find((c) => c.shotId === selected);
  return (
    <div className="min-w-0 space-y-2">
      <Button
        type="button"
        size="sm"
        variant="secondary"
        disabled={disabled}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {t(k + "title")}
      </Button>
      {open && (
        <div className="min-w-0 space-y-2 rounded-ctl border border-line p-2">
          <p className="text-note text-ink-muted">{t(k + "help")}</p>
          <div
            className="flex flex-wrap gap-1"
            role="group"
            aria-label={t(k + "choose")}
          >
            {choices.map((c) => (
              <Button
                type="button"
                size="sm"
                className="max-w-full"
                key={c.shotId}
                variant={selected === c.shotId ? "secondary" : "ghost"}
                disabled={disabled}
                aria-pressed={selected === c.shotId}
                onClick={() => {
                  if (selected !== c.shotId)
                    setMotion(defaultLocalMotion("still"));
                  setSelected(c.shotId);
                }}
              >
                <span className="truncate">
                  {t(k + "shot", { number: c.number, name: c.source.name })}
                </span>
              </Button>
            ))}
          </div>
          {shot && (
            <>
              <VideoRouteEditor
                repair
                motion={motion}
                onChange={setMotion}
                disabled={disabled}
              />
              <Button
                type="button"
                size="sm"
                disabled={disabled}
                onClick={() =>
                  onRender({
                    action: "replacePhoto",
                    jobId: crypto.randomUUID(),
                    version: timeline.version,
                    shotId: shot.shotId,
                    sourceId: shot.source.id,
                    motion,
                  })
                }
              >
                {t(k + "render")}
              </Button>
            </>
          )}
        </div>
      )}
    </div>
  );
}
