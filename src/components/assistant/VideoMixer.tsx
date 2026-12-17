import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Music, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MenuSelect } from "@/components/ui/menu-select";
import { Switch } from "@/components/ui/switch";
import {
  defaultLevel,
  defaultMix,
  type MixLevel,
  type MixTrack,
  type VideoMix,
} from "@/lib/api/videoMix";
import type { CutFile } from "@/lib/api/videoCut";
import { VideoBeat } from "./VideoBeat";

interface Props {
  mix?: VideoMix;
  audio: CutFile[];
  narration?: CutFile;
  cuts?: number[];
  frames: number;
  disabled: boolean;
  onChange: (mix: VideoMix) => void;
  onImport: () => void;
}

// One drag or complete number edits one timeline revision. Keep input focus
// while that revision is being saved and leave Escape available to cancel it.
function MixInput({
  label,
  range = false,
  value,
  max,
  disabled,
  commit,
}: {
  label: string;
  range?: boolean;
  value: number;
  max: number;
  disabled: boolean;
  commit: (value: number) => void;
}) {
  const [draft, setDraft] = useState<string>();
  const finish = () => {
    if (disabled || draft === undefined) return;
    const next = Math.max(0, Math.min(max, Math.floor(Number(draft))));
    setDraft(undefined);
    if (Number.isFinite(next) && next !== value) commit(next);
  };
  const fields = {
    "aria-label": label,
    "aria-disabled": disabled,
    readOnly: disabled,
    min: 0,
    max,
    value: draft ?? value,
    onChange: (e: React.ChangeEvent<HTMLInputElement>) => {
      if (!disabled) setDraft(e.target.value);
    },
    onBlur: finish,
    onKeyDown: (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === "Escape" && draft !== undefined) {
        e.stopPropagation();
        setDraft(undefined);
      }
      if (e.key === "Enter") {
        e.preventDefault();
        finish();
      }
    },
  };
  if (!range)
    return (
      <Input type="number" className="min-w-0 px-1 tabular-nums" {...fields} />
    );
  return (
    <div className="flex items-center gap-2">
      <input
        type="range"
        {...fields}
        className="min-w-0 flex-1 accent-brand"
        onPointerUp={finish}
        onKeyUp={finish}
      />
      <span className="w-10 text-right tabular-nums">{draft ?? value}%</span>
    </div>
  );
}

export function VideoMixer({
  mix = defaultMix(),
  audio,
  narration,
  cuts = [],
  frames,
  disabled,
  onChange,
  onImport,
}: Props) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [chosen, setChosen] = useState("");
  const id = useId();
  const file = audio.find((a) => a.id === chosen) ?? audio.at(-1);
  const length = Math.floor((frames * 1000) / 24);
  const changeTrack = (index: number, patch: Partial<MixTrack>) =>
    onChange({
      ...mix,
      tracks: mix.tracks.map((track, i) =>
        i === index ? { ...track, ...patch } : track,
      ),
    });
  const hasVoice = mix.tracks.some((t) => t.bus === "narration");
  const hasMusic = mix.tracks.some((t) => t.bus === "music");
  const isolate = (musicOnly: boolean) => {
    onChange({
      original: { ...mix.original, muted: musicOnly || mix.original.muted },
      master: { ...mix.master, muted: false },
      tracks: mix.tracks.map((t) => ({
        ...t,
        level: {
          ...t.level,
          muted: musicOnly
            ? t.bus !== "music"
            : t.bus === "narration" || t.level.muted,
        },
      })),
    });
  };
  const add = (bus: MixTrack["bus"]) => {
    if (!file || mix.tracks.length >= 8) return;
    onChange({
      ...mix,
      tracks: [
        ...mix.tracks,
        {
          sourceId: file.id,
          bus,
          offsetMs: 0,
          level: defaultLevel(bus === "music" ? 35 : 65),
        },
      ],
    });
  };
  const timing = (
    label: string,
    field: "fadeIn" | "fadeOut" | "offset",
    value: number,
    max: number,
    change: (time: number) => void,
  ) => (
    <label className="flex min-w-0 flex-1 flex-col gap-1 text-note text-ink-muted">
      {t("assistant.videoMix." + field)}
      <MixInput
        label={label + " · " + t("assistant.videoMix." + field)}
        disabled={disabled}
        max={max}
        value={value}
        commit={change}
      />
    </label>
  );
  const controls = (
    label: string,
    level: MixLevel,
    change: (next: MixLevel) => void,
    index?: number,
  ) => {
    const track = index === undefined ? undefined : mix.tracks[index];
    const limit = Math.min(60000, Math.max(0, length - (track?.offsetMs ?? 0)));
    const mute = label + " · " + t("assistant.videoMix.mute");
    const name = track
      ? track.bus === "narration"
        ? narration?.name
        : audio.find((a) => a.id === track.sourceId)?.name
      : undefined;
    return (
      <div className="min-w-0 space-y-1 rounded-ctl bg-pill p-2" key={label}>
        <div className="flex flex-wrap items-center justify-between gap-1">
          <span className="font-medium text-ink">{label}</span>
          <div className="flex items-center gap-1">
            <span className="text-note">{t("assistant.videoMix.mute")}</span>
            <Switch
              checked={level.muted}
              disabled={disabled}
              aria-label={mute}
              onCheckedChange={(muted) => change({ ...level, muted })}
            />
            {track && (
              <Button
                variant="icon"
                disabled={disabled}
                aria-label={label + " · " + t("assistant.videoMix.remove")}
                onClick={() =>
                  onChange({
                    ...mix,
                    tracks: mix.tracks.filter((_, i) => i !== index),
                  })
                }
              >
                <Trash2 aria-hidden className="h-3 w-3" />
              </Button>
            )}
          </div>
        </div>
        {track && (
          <p className="truncate text-note text-ink-muted" title={name}>
            {name ?? t("assistant.videoMix.unavailable")}
          </p>
        )}
        <MixInput
          range
          label={label + " · " + t("assistant.videoMix.volume")}
          max={100}
          value={level.volume}
          disabled={disabled}
          commit={(volume) => change({ ...level, volume })}
        />
        <div className="flex flex-wrap gap-2">
          {track &&
            index !== undefined &&
            timing(
              label,
              "offset",
              track.offsetMs,
              Math.max(0, length - 1),
              (offsetMs) => changeTrack(index, { offsetMs }),
            )}
          {timing(label, "fadeIn", level.fadeInMs, limit, (fadeInMs) =>
            change({ ...level, fadeInMs }),
          )}
          {timing(label, "fadeOut", level.fadeOutMs, limit, (fadeOutMs) =>
            change({ ...level, fadeOutMs }),
          )}
        </div>
      </div>
    );
  };
  return (
    <section className="min-w-0">
      <Button
        variant="ghost"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        <Music className="h-3.5 w-3.5" aria-hidden />
        {t("assistant.videoMix.toggle")}
        <ChevronDown
          aria-hidden
          className={open ? "h-3 w-3 rotate-180" : "h-3 w-3"}
        />
      </Button>
      <div hidden={!open} id={id} className="min-w-0 space-y-2">
        <p>{t("assistant.videoMix.separate")}</p>
        {narration && !hasVoice && (
          <Button
            variant="secondary"
            disabled={disabled || mix.tracks.length >= 8}
            onClick={() =>
              onChange({
                ...mix,
                tracks: [
                  ...mix.tracks,
                  {
                    sourceId: narration.id,
                    bus: "narration",
                    offsetMs: 0,
                    level: defaultLevel(),
                  },
                ],
              })
            }
          >
            {t("assistant.videoMix.addVoice")}
          </Button>
        )}
        {(hasVoice || hasMusic) && (
          <div className="space-y-1">
            <div className="flex flex-wrap gap-1">
              {hasVoice && (
                <Button
                  variant="secondary"
                  disabled={disabled}
                  onClick={() => isolate(false)}
                >
                  {t("assistant.videoMix.noVoice")}
                </Button>
              )}
              {hasMusic && (
                <Button
                  variant="secondary"
                  disabled={disabled}
                  onClick={() => isolate(true)}
                >
                  {t("assistant.videoMix.musicOnly")}
                </Button>
              )}
            </div>
            <p className="text-note text-ink-muted">
              {t("assistant.videoMix.variantHint")}
            </p>
            {hasVoice && (
              <p className="text-note text-ink-muted">
                {t("assistant.videoMix.duck")}
              </p>
            )}
          </div>
        )}
        {hasMusic && cuts.length > 0 && (
          <VideoBeat
            cuts={cuts}
            tracks={mix.tracks}
            disabled={disabled}
            onAlign={(index, offsetMs) => changeTrack(index, { offsetMs })}
          />
        )}
        <Button variant="secondary" disabled={disabled} onClick={onImport}>
          {t("assistant.videoMix.pick")}
        </Button>
        {file && (
          <>
            <MenuSelect
              value={file.id}
              disabled={disabled}
              onChange={setChosen}
              options={audio.map((f, i) => ({
                value: f.id,
                label: i + 1 + " · " + f.name,
              }))}
              aria-label={t("assistant.videoMix.source")}
            />
            <div className="flex flex-wrap gap-1">
              {(["music", "effects"] as const).map((bus) => (
                <Button
                  key={bus}
                  disabled={disabled || mix.tracks.length >= 8}
                  variant="secondary"
                  onClick={() => add(bus)}
                >
                  {t(
                    bus === "music"
                      ? "assistant.videoMix.addMusic"
                      : "assistant.videoMix.addEffects",
                  )}
                </Button>
              ))}
            </div>
            <p className="text-note text-ink-muted">
              {t("assistant.videoMix.timing")}
            </p>
          </>
        )}
        {controls(t("assistant.videoMix.original"), mix.original, (original) =>
          onChange({ ...mix, original }),
        )}
        {mix.tracks.map((track, index) =>
          controls(
            t("assistant.videoMix." + track.bus) + " " + (index + 1),
            track.level,
            (level) => changeTrack(index, { level }),
            index,
          ),
        )}
        {controls(t("assistant.videoMix.master"), mix.master, (master) =>
          onChange({ ...mix, master }),
        )}
      </div>
    </section>
  );
}
