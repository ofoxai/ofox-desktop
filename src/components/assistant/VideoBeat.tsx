import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import type { MixTrack } from "@/lib/api/videoMix";

// Keep reviewed clip boundaries. Move only the chosen music cue, in ms,
// so a downbeat is under the selected cut on the 24 fps timeline.
export function VideoBeat({
  cuts,
  tracks,
  disabled,
  onAlign,
}: {
  cuts: number[];
  tracks: MixTrack[];
  disabled: boolean;
  onAlign: (i: number, offset: number) => void;
}) {
  const { t } = useTranslation();
  const k = "assistant.videoMix.";
  const [tempo, setTempo] = useState("120");
  const [hit, setHit] = useState("0");
  const [selected, setSelected] = useState("");
  const [cut, setCut] = useState("");
  const music = tracks.flatMap((track, i) =>
    track.bus === "music"
      ? [{ value: String(i), label: t(k + "music") + " " + (i + 1) }]
      : [],
  );
  const options = cuts.map((frame, i) => ({
    value: String(frame),
    label: t(k + "cutAt", { number: i + 2, time: (frame / 24).toFixed(2) }),
  }));
  const track = Number(
    music.find((m) => m.value === selected)?.value ?? music[0]?.value,
  );
  const frame = Number(
    options.find((m) => m.value === cut)?.value ?? options[0]?.value,
  );
  const bpm = Number(tempo),
    first = Number(hit);
  const available = (frame * 1000) / 24 - first;
  const period = 60_000 / bpm;
  const offset = Math.round(
    available - period * Math.floor(available / period),
  );
  const valid =
    !!hit &&
    Number.isInteger(first) &&
    first >= 0 &&
    bpm >= 30 &&
    bpm <= 300 &&
    available >= 0 &&
    Number.isFinite(offset);
  return (
    <div className="space-y-2 rounded-ctl border border-line p-2">
      <p>{t(k + "beat")}</p>
      {music.length > 1 && (
        <MenuSelect
          disabled={disabled}
          triggerClassName="w-full"
          aria-label={t(k + "music")}
          options={music}
          value={String(track)}
          onChange={setSelected}
        />
      )}
      <MenuSelect
        disabled={disabled}
        triggerClassName="w-full"
        aria-label={t(k + "beat")}
        options={options}
        value={String(frame)}
        onChange={setCut}
      />
      <div className="grid grid-cols-2 gap-1">
        <label>
          BPM
          <Input
            type="number"
            value={tempo}
            disabled={disabled}
            min={30}
            max={300}
            onChange={(e) => setTempo(e.target.value)}
          />
        </label>
        <label>
          {t(k + "firstBeat")}
          <Input
            type="number"
            value={hit}
            disabled={disabled}
            min={0}
            onChange={(e) => setHit(e.target.value)}
          />
        </label>
      </div>
      <p className="text-note text-ink-muted">
        {valid ? t(k + "beatOffset", { time: offset }) : t(k + "beatError")}
      </p>
      <Button
        variant="secondary"
        disabled={disabled || !valid}
        onClick={() => onAlign(track, offset)}
      >
        {t(k + "align")}
      </Button>
    </div>
  );
}
