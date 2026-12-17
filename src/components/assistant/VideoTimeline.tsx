import { useState, type PointerEvent } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, GripVertical, Scissors } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { CutFile, TimelineClip } from "@/lib/api/videoCut";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import { reviewedFront } from "./VideoProduct";

type Props = {
  plan: AssistantVideoProject;
  clips: TimelineClip[];
  sources: CutFile[];
  disabled: boolean;
  onChange: (clips: TimelineClip[]) => void;
};

// Edit the half-open frame range [start, end). Enter and focus changes
// commit a complete integer, never the intermediate digits while typing.
function FrameInput({
  label,
  value,
  min,
  max,
  disabled,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  disabled: boolean;
  onCommit: (value: number) => void;
}) {
  const [text, setText] = useState(String(value));
  const valid =
    text !== "" && Number.isInteger(+text) && +text >= min && +text <= max;
  return (
    <label className="min-w-0 flex-1 space-y-1">
      <span>{label}</span>
      <Input
        type="number"
        min={min}
        max={max}
        step={1}
        value={text}
        aria-invalid={!valid}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.currentTarget.blur();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setText(String(value));
          }
        }}
        onBlur={() => {
          setText(String(value));
          if (valid && +text !== value) onCommit(+text);
        }}
      />
    </label>
  );
}

function targetAt(e: PointerEvent<HTMLButtonElement>) {
  const row = document
    .elementFromPoint(e.clientX, e.clientY)
    ?.closest<HTMLElement>("[data-cut-row]");
  if (
    !row ||
    row.parentElement !==
      e.currentTarget.closest("[data-cut-row]")?.parentElement
  )
    return;
  return Number(row.dataset.cutRow);
}

export function VideoTimeline({
  plan,
  clips,
  sources,
  disabled,
  onChange,
}: Props) {
  const { t } = useTranslation();
  const [trimming, setTrimming] = useState<string>();
  const [target, setTarget] = useState<number>();
  const reorder = (from: number, to?: number) => {
    if (disabled || to == null || to < 0 || to >= clips.length || from === to)
      return;
    const next = clips.slice();
    next.splice(to, 0, ...next.splice(from, 1));
    onChange(next);
  };
  return (
    <div className="space-y-1.5">
      <p>{t("assistant.videoTimeline.hint")}</p>
      <ol className="space-y-1.5">
        {clips.map((clip, i) => {
          const shot = plan.shots.find((s) => s.id === clip.shotId);
          if (!shot) return null;
          const front = reviewedFront(plan.production?.product, shot.id);
          const number = i + 1;
          const label = t("assistant.storyboard.shot", { number });
          const index = sources.findIndex((s) => s.id === clip.sourceId);
          const name =
            index >= 0
              ? `${index + 1} · ${sources[index].name}`
              : t("assistant.videoCut.choose");
          const expanded = trimming === shot.id;
          const update = (patch: Partial<TimelineClip>) =>
            onChange(
              clips.map((v, j) => {
                if (i !== j) return v;
                const next = { ...v, ...patch };
                if (next.holdFrames && patch.frames != null) {
                  next.holdFrames =
                    Math.min(
                      next.frames,
                      Math.max(
                        0,
                        next.holdFrames +
                          (next.startFrame + next.frames) -
                          (v.startFrame + v.frames),
                      ),
                    ) || undefined;
                }
                return next;
              }),
            );
          const end = clip.startFrame + clip.frames;
          const limit = shot.duration * 24;
          return (
            <li
              data-cut-row={i}
              key={clip.shotId}
              className={
                target === i ? "rounded-ctl ring-2 ring-brand" : undefined
              }
            >
              <div className="flex min-w-0 items-center gap-1">
                <Button
                  variant="icon"
                  aria-disabled={disabled}
                  className="shrink-0 cursor-grab touch-none active:cursor-grabbing"
                  aria-label={t("assistant.videoTimeline.move", { number })}
                  aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                  title={t("assistant.videoTimeline.hint")}
                  onKeyDown={(e) => {
                    if (
                      !e.altKey ||
                      (e.key !== "ArrowUp" && e.key !== "ArrowDown")
                    )
                      return;
                    e.preventDefault();
                    e.stopPropagation();
                    reorder(i, i + (e.key === "ArrowUp" ? -1 : 1));
                  }}
                  onPointerDown={(e) => {
                    if (!disabled && e.button === 0)
                      e.currentTarget.setPointerCapture(e.pointerId);
                  }}
                  onPointerMove={(e) => {
                    if (e.currentTarget.hasPointerCapture(e.pointerId))
                      setTarget(targetAt(e));
                  }}
                  onPointerUp={(e) => {
                    if (e.currentTarget.hasPointerCapture(e.pointerId))
                      reorder(i, targetAt(e));
                    setTarget(undefined);
                  }}
                  onLostPointerCapture={() => setTarget(undefined)}
                >
                  <GripVertical aria-hidden className="h-4 w-4" />
                </Button>
                <span title={label} className="shrink-0 tabular-nums">
                  {number}
                </span>
                <DropdownMenu modal={false}>
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="secondary"
                      disabled={disabled || !sources.length}
                      className="min-w-0 flex-1 justify-between"
                      aria-label={label + " · " + name}
                    >
                      <span className="truncate" title={name}>
                        {name}
                      </span>
                      <ChevronDown aria-hidden className="h-3 w-3 shrink-0" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent
                    className="max-h-64 max-w-[min(310px,calc(100vw-32px))] overflow-auto"
                    onEscapeKeyDown={(e) => e.stopPropagation()}
                  >
                    <DropdownMenuRadioGroup
                      value={clip.sourceId ?? ""}
                      onValueChange={(sourceId) => {
                        if (sourceId !== clip.sourceId)
                          update({
                            sourceId,
                            photoMove: undefined,
                            holdFrames: undefined,
                          });
                      }}
                    >
                      {sources.map((file, index) => (
                        <DropdownMenuRadioItem key={file.id} value={file.id}>
                          <span className="truncate" title={file.name}>
                            {index + 1} · {file.name}
                          </span>
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
                <Button
                  variant="ghost"
                  className="shrink-0 px-1 tabular-nums"
                  aria-expanded={expanded}
                  aria-label={t("assistant.videoTimeline.trim", { number })}
                  title={t("assistant.videoTimeline.trim", { number })}
                  disabled={disabled}
                  onClick={() => setTrimming(expanded ? undefined : shot.id)}
                >
                  <Scissors aria-hidden className="h-3 w-3" />
                  {t("assistant.video.seconds", {
                    count: +(clip.frames / 24).toFixed(2),
                  })}
                </Button>
              </div>
              {clip.photoMove && (
                <p className="text-note text-ink-muted">
                  {clip.photoMove.ambient
                    ? t("assistant.videoRoute.local", {
                        motion: t("assistant.videoRoute.ambient"),
                      })
                    : t(
                        clip.photoMove.peakZoom == null
                          ? "assistant.photoMotion.cut"
                          : "assistant.photoMotion.peak",
                        {
                          from: clip.photoMove.startZoom,
                          peak: clip.photoMove.peakZoom,
                          to: clip.photoMove.endZoom,
                        },
                      )}
                </p>
              )}
              {!!clip.holdFrames && (
                <p className="text-note text-ink-muted">
                  {t("assistant.photoMotion.hold", {
                    seconds: +(clip.holdFrames / 24).toFixed(2),
                  })}
                </p>
              )}
              {expanded && (
                <div className="mt-1 space-y-1 rounded-ctl bg-card-2 p-2">
                  {!clip.photoMove && (
                    <p className="break-words">
                      {front ? t(front) : shot.composition}
                    </p>
                  )}
                  <div className="flex gap-2">
                    <FrameInput
                      key={"a" + clip.startFrame}
                      label={t("assistant.videoTimeline.start")}
                      value={clip.startFrame}
                      min={0}
                      max={end - 1}
                      disabled={disabled}
                      onCommit={(startFrame) =>
                        update({ startFrame, frames: end - startFrame })
                      }
                    />
                    <FrameInput
                      key={"b" + end}
                      label={t("assistant.videoTimeline.end")}
                      value={end}
                      min={clip.startFrame + 1}
                      max={limit}
                      disabled={disabled}
                      onCommit={(v) => update({ frames: v - clip.startFrame })}
                    />
                  </div>
                  <p>{t("assistant.videoTimeline.frames", { limit })}</p>
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
