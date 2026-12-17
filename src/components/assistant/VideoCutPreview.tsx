import { useEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Download, Play, Pause } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { sizes } from "./VideoFraming";
import type { CutAuthority, CutLibrary } from "@/lib/api/videoCut";
import { assistantMediaUrl } from "@/lib/api/assistant";

type Props = {
  authority: CutAuthority;
  library: CutLibrary;
  disabled: boolean;
  onSave: (attachmentId: string) => void;
  onRestore: (attachmentId: string) => void;
};

// Review controls stay outside the picture. Native playback controls would
// cover low captions and product details on short landscape previews.
export function ReviewControls({
  player,
}: {
  player: RefObject<HTMLVideoElement>;
}) {
  const { t } = useTranslation();
  const [playing, setPlaying] = useState(false);
  const [frame, setFrame] = useState(0);
  const [last, setLast] = useState(0);
  useEffect(() => {
    const video = player.current;
    if (!video) return;
    const refresh = () => {
      setPlaying(!video.paused);
      setLast(
        Number.isFinite(video.duration)
          ? Math.max(0, Math.round(video.duration * 24) - 1)
          : 0,
      );
      // Browsers report 1/24 s as 0.041666 after a seek.
      setFrame(Math.floor(video.currentTime * 24 + 0.0001));
    };
    const events = [
      "timeupdate",
      "loadedmetadata",
      "play",
      "pause",
      "seeked",
      "ended",
    ];
    refresh();
    for (const name of events) video.addEventListener(name, refresh);
    return () => {
      for (const name of events) video.removeEventListener(name, refresh);
    };
  }, [player]);
  return (
    <div className="flex min-w-0 items-center gap-2">
      <Button
        variant="icon"
        className="shrink-0"
        aria-label={t(
          playing
            ? "assistant.videoFraming.pause"
            : "assistant.videoFraming.play",
        )}
        onClick={() => {
          const video = player.current;
          if (!video) return;
          if (video.paused) void video.play().catch(() => setPlaying(false));
          else video.pause();
        }}
      >
        {playing ? (
          <Pause aria-hidden className="h-3.5 w-3.5" />
        ) : (
          <Play aria-hidden className="h-3.5 w-3.5" />
        )}
      </Button>
      <input
        type="range"
        aria-label={t("assistant.videoFraming.seek")}
        className="min-w-0 flex-1 accent-brand"
        min={0}
        max={last}
        step={1}
        value={Math.min(last, frame)}
        onChange={(e) => {
          const video = player.current;
          if (!video) return;
          video.pause();
          const next = e.currentTarget.valueAsNumber;
          setFrame(next);
          video.currentTime = next / 24;
        }}
      />
      <span className="tabular-nums">
        {Math.min(last, frame)}/{last}
      </span>
    </div>
  );
}

export function VideoCutPreview({
  authority,
  library,
  disabled,
  onSave,
  onRestore,
}: Props) {
  const { t } = useTranslation();
  const { sessionId, expectedOwner, expectedGeneration } = authority;
  const { outputs, timeline } = library;
  const [primary, setPrimary] = useState(
    timeline?.outputId ?? outputs.at(-1)?.id,
  );
  const [comparison, setComparison] = useState<string>();
  const [guide, setGuide] = useState(false);
  const preview = useRef<HTMLVideoElement>(null);
  const secondary = useRef<HTMLVideoElement>(null);
  const current = outputs.find((f) => f.id === primary);
  if (!current) return null;
  const player = (output: CutLibrary["outputs"][number], second: boolean) => {
    const number = outputs.indexOf(output) + 1;
    const extra = library.variants?.[output.id];
    const { width, height, label } =
      sizes[library.layouts?.[output.id]?.shape ?? "portrait"];
    const aspectRatio = width + " / " + height;
    const brand =
      !second && timeline?.outputId === output.id
        ? timeline.layer?.brand
        : undefined;
    const marks = brand
      ? [
          ...(brand.logo
            ? [{ ...brand.logo, text: t("assistant.videoBrand.logo") }]
            : []),
          ...(brand.title ? [brand.title] : []),
          ...brand.captions,
        ].sort((a, b) => a.startFrame - b.startFrame)
      : [];
    return (
      <div key={output.id} className="min-w-0 space-y-2">
        <div
          className="relative mx-auto w-full"
          style={{ aspectRatio, maxWidth: (288 * width) / height }}
        >
          <video
            style={{ aspectRatio }}
            ref={second ? secondary : preview}
            aria-label={
              second
                ? t("assistant.videoTimeline.comparison", { number })
                : t("assistant.videoCut.preview")
            }
            controls={!guide}
            preload="metadata"
            playsInline
            className="block h-full w-full rounded-ctl bg-black"
            src={assistantMediaUrl(
              sessionId,
              output.id,
              expectedOwner,
              expectedGeneration,
            )}
          />
          {guide && (
            <span
              aria-hidden
              className="pointer-events-none absolute inset-[10%] border border-dashed border-white ring-1 ring-black/40"
            />
          )}
        </div>
        {guide && <ReviewControls player={second ? secondary : preview} />}
        <p className="text-note tabular-nums">
          {label} · {width} × {height}
        </p>
        <div className="flex flex-wrap items-center justify-center gap-2">
          <DropdownMenu modal={false}>
            <DropdownMenuTrigger asChild>
              <Button
                variant="secondary"
                disabled={disabled || outputs.length < 2}
              >
                {t("assistant.videoCut.version", { number })}
                <ChevronDown aria-hidden className="h-3 w-3" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              className="max-h-64 overflow-auto"
              onEscapeKeyDown={(e) => e.stopPropagation()}
            >
              <DropdownMenuRadioGroup
                value={output.id}
                onValueChange={(id) => {
                  if (second) setComparison(id);
                  else setPrimary(id);
                }}
              >
                {outputs.map((file, i) => (
                  <DropdownMenuRadioItem
                    key={file.id}
                    value={file.id}
                    disabled={file.id === (second ? primary : comparison)}
                  >
                    {t("assistant.videoCut.version", { number: i + 1 })}
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
          <Button
            variant="secondary"
            disabled={disabled}
            onClick={() => onSave(output.id)}
          >
            <Download aria-hidden className="h-3 w-3" />
            {t(
              extra
                ? "assistant.videoBrand.captions"
                : "assistant.videoCut.save",
            )}
          </Button>
          {extra && (
            <>
              <Button
                variant="secondary"
                disabled={disabled}
                onClick={() => onSave(extra.cleanId)}
              >
                {t("assistant.videoBrand.clean")}
              </Button>
              <Button
                variant="secondary"
                disabled={disabled}
                onClick={() => onSave(extra.srtId)}
              >
                {t("assistant.videoBrand.srt")}
              </Button>
            </>
          )}
          {timeline?.outputId !== output.id && (
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => onRestore(output.id)}
            >
              {t("assistant.videoTimeline.restore", { number })}
            </Button>
          )}
        </div>
        {marks.length > 0 && (
          <div className="max-h-28 space-y-1 overflow-auto rounded-ctl bg-card-2 p-1">
            <p>{t("assistant.videoBrand.inspect")}</p>
            {marks.map(({ text, startFrame }, index) => (
              <Button
                key={index}
                variant="ghost"
                className="w-full justify-start"
                title={text}
                onClick={() => {
                  if (preview.current) {
                    preview.current.currentTime = startFrame / 24;
                    preview.current.focus({ preventScroll: true });
                  }
                }}
              >
                <span className="shrink-0 tabular-nums">
                  {t("assistant.video.seconds", {
                    count: +(startFrame / 24).toFixed(2),
                  })}
                </span>
                <span className="truncate">{text}</span>
              </Button>
            ))}
          </div>
        )}
      </div>
    );
  };
  const compared = outputs.find((f) => f.id === comparison);
  return (
    <div className="sticky top-2 min-w-0 self-start space-y-2 text-center">
      <Button
        variant="pill"
        aria-pressed={guide}
        onClick={() => setGuide(!guide)}
      >
        {t("assistant.videoFraming.guide")}
      </Button>
      {guide && (
        <p>
          <strong>{t("assistant.videoFraming.margin")}</strong> ·{" "}
          {t("assistant.videoFraming.inspect")}
        </p>
      )}
      {outputs.length > 1 && (
        <Button
          variant="pill"
          aria-pressed={!!compared}
          disabled={disabled}
          onClick={() =>
            setComparison(
              compared
                ? undefined
                : (outputs[outputs.indexOf(current) - 1] ?? outputs[1]).id,
            )
          }
        >
          {t(
            compared
              ? "assistant.videoTimeline.close"
              : "assistant.videoTimeline.compare",
          )}
        </Button>
      )}
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,145px),1fr))] gap-2">
        {player(current, false)}
        {compared && player(compared, true)}
      </div>
      {timeline && !timeline.outputId && (
        <p>{t("assistant.videoTimeline.draft")}</p>
      )}
    </div>
  );
}
