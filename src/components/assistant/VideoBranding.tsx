import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Captions, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MenuSelect } from "@/components/ui/menu-select";
import { Switch } from "@/components/ui/switch";
import type { CutFile } from "@/lib/api/videoCut";
import {
  checkBranding,
  drawBrand,
  type Brand,
  type Cue,
  type Interval,
  type scriptCaptions,
} from "@/lib/api/videoBrand";

type Props = {
  initial?: Brand;
  script?: ReturnType<typeof scriptCaptions>;
  revision?: string;
  logos: CutFile[];
  frames: number;
  disabled: boolean;
  onImport: () => void;
  onRender: (brand: Brand, atlas?: string) => void;
};
const empty: Brand = { logo: null, title: null, captions: [] };

function Timing({
  layer,
  label,
  frames,
  disabled,
  onChange,
}: {
  layer: Interval;
  label: string;
  frames: number;
  disabled: boolean;
  onChange: (layer: Interval) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex min-w-0 items-end gap-2">
      {(["startFrame", "endFrame"] as const).map((key) => {
        const name = t(
          key === "startFrame"
            ? "assistant.videoTimeline.start"
            : "assistant.videoTimeline.end",
        );
        return (
          <label key={key} className="min-w-0 flex-1 space-y-1">
            <span>{name}</span>
            <Input
              type="number"
              disabled={disabled}
              aria-label={label + " · " + name}
              min={key === "startFrame" ? 0 : 1}
              max={key === "startFrame" ? frames - 1 : frames}
              value={Number.isNaN(layer[key]) ? "" : layer[key]}
              onChange={(e) =>
                onChange({ ...layer, [key]: e.currentTarget.valueAsNumber })
              }
            />
          </label>
        );
      })}
    </div>
  );
}

export function VideoBranding({
  initial = empty,
  script,
  revision = "initial",
  logos,
  frames,
  disabled,
  onImport,
  onRender,
}: Props) {
  const { t } = useTranslation();
  const w = (key: string) => t("assistant.videoBrand." + key);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(initial);
  const [reviewedFor, setReviewedFor] = useState<string>();
  const reviewed = reviewedFor === revision;
  const setReviewed = (value: boolean) =>
    setReviewedFor(value ? revision : undefined);
  const [spelling, setSpelling] = useState("");
  const [error, setError] = useState<string>();
  const [preview, setPreview] = useState<string>();
  const edit = (patch: Partial<Brand>) => {
    setReviewed(false);
    setError(undefined);
    setPreview(undefined);
    setDraft((previous) => ({ ...previous, ...patch }));
  };
  const problem = checkBranding(draft, frames, spelling);
  const { logo, title, captions } = draft;
  const importing = useRef(false);
  const focusImported = (input: HTMLInputElement | null) => {
    if (input && importing.current) {
      importing.current = false;
      input.focus();
    }
  };
  const importProblem =
    typeof script === "string"
      ? script
      : captions.length
        ? "scriptExisting"
        : undefined;
  const timing = { startFrame: 0, endFrame: frames };
  const startFrame = captions.at(-1)?.endFrame ?? 0;
  const review = (value: boolean) => {
    try {
      setPreview(value ? drawBrand(draft) : undefined);
      setReviewed(value);
      setError(undefined);
    } catch {
      setReviewed(false);
      setError("width");
    }
  };
  const update = (index: number, patch: Partial<Cue>) =>
    edit({
      captions: captions.map((c, i) => (i === index ? { ...c, ...patch } : c)),
    });
  return (
    <div className="min-w-0 space-y-2">
      <Button
        variant="ghost"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Captions aria-hidden className="h-4 w-4 text-brand-ink" />
        {w("title")}
        <ChevronDown
          aria-hidden
          className={open ? "h-3 w-3 rotate-180" : "h-3 w-3"}
        />
      </Button>
      {open && (
        <div className="min-w-0 space-y-3 rounded-ctl border border-line p-2">
          <p>{t("assistant.videoBrand.info", { frames })}</p>
          <div className="flex min-w-0 flex-wrap items-center gap-1">
            <MenuSelect
              aria-label={w("logo")}
              value={logo?.sourceId ?? ""}
              triggerClassName="min-w-0 max-w-full flex-1"
              disabled={disabled}
              onChange={(sourceId) =>
                edit({
                  logo: sourceId
                    ? { ...timing, corner: "topRight", ...logo, sourceId }
                    : null,
                })
              }
              options={[
                { value: "", label: w("noLogo") },
                ...logos.map((f, i) => ({
                  label: i + 1 + " · " + f.name,
                  value: f.id,
                })),
              ]}
            />
            <Button variant="secondary" disabled={disabled} onClick={onImport}>
              {w("import")}
            </Button>
          </div>
          {logo && (
            <div className="space-y-2">
              <MenuSelect
                aria-label={w("corner")}
                value={logo.corner}
                disabled={disabled}
                options={
                  [
                    { value: "topLeft", label: w("left") },
                    { value: "topRight", label: w("right") },
                  ] as const
                }
                onChange={(corner) => edit({ logo: { ...logo, corner } })}
              />
              <Timing
                layer={logo}
                label={w("logo")}
                frames={frames}
                disabled={disabled}
                onChange={(time) => edit({ logo: { ...logo, ...time } })}
              />
            </div>
          )}
          <label className="block space-y-1">
            <span>{w("copy")}</span>
            <Input
              spellCheck
              maxLength={64}
              disabled={disabled}
              value={title?.text ?? ""}
              onChange={(e) =>
                edit({
                  title: e.target.value
                    ? { ...timing, ...title, text: e.target.value }
                    : null,
                })
              }
            />
          </label>
          {title && (
            <Timing
              layer={title}
              label={w("copy")}
              frames={frames}
              disabled={disabled}
              onChange={(time) => edit({ title: { ...title, ...time } })}
            />
          )}
          {script && (
            <div className="space-y-1">
              <Button
                variant="secondary"
                disabled={disabled || !!importProblem}
                onClick={() => {
                  if (captions.length || !Array.isArray(script)) return;
                  importing.current = true;
                  edit({ captions: script });
                }}
              >
                {w("scriptImport")}
              </Button>
              <p className="text-note text-ink-muted">
                {w(importProblem ?? "scriptHint")}
              </p>
            </div>
          )}
          {captions.map((cue, index) => {
            const label = t("assistant.videoBrand.cue", { number: index + 1 });
            return (
              <div className="space-y-1 rounded-ctl bg-card-2 p-2" key={index}>
                <div className="flex items-center justify-between">
                  <span>{label}</span>
                  <Button
                    variant="icon"
                    disabled={disabled}
                    aria-label={label + " · " + w("delete")}
                    onClick={() =>
                      edit({ captions: captions.filter((_, i) => index !== i) })
                    }
                  >
                    <Trash2 aria-hidden className="h-3.5 w-3.5" />
                  </Button>
                </div>
                <Input
                  ref={index === 0 ? focusImported : undefined}
                  aria-label={label}
                  spellCheck
                  maxLength={64}
                  disabled={disabled}
                  value={cue.text}
                  onChange={(e) => update(index, { text: e.target.value })}
                />
                <Timing
                  layer={cue}
                  label={label}
                  frames={frames}
                  disabled={disabled}
                  onChange={(time) => update(index, time)}
                />
              </div>
            );
          })}
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              disabled={
                disabled || captions.length >= 24 || !(startFrame < frames)
              }
              onClick={() =>
                edit({
                  captions: [
                    ...captions,
                    {
                      text: "",
                      startFrame,
                      endFrame: Math.min(frames, startFrame + 48),
                    },
                  ],
                })
              }
            >
              {w("add")}
            </Button>
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => {
                edit(empty);
                setSpelling("");
              }}
            >
              {w("clear")}
            </Button>
          </div>
          <label className="block space-y-1">
            <span>{w("match")}</span>
            <Input
              disabled={disabled}
              value={spelling}
              maxLength={64}
              onChange={(e) => {
                setSpelling(e.target.value);
                setReviewed(false);
              }}
            />
          </label>
          <p>{w("manual")}</p>
          {(problem || error) && (
            <p role="alert" className="text-danger">
              {w(problem ?? error ?? "text")}
            </p>
          )}
          <div className="flex items-center gap-2">
            <Switch
              checked={reviewed}
              aria-label={w("review")}
              disabled={disabled || !!problem}
              onCheckedChange={review}
            />
            <span>{w("review")}</span>
          </div>
          {reviewed && preview && (
            <img
              alt={w("proof")}
              src={"data:image/png;base64," + preview}
              className="w-full rounded-ctl"
            />
          )}
          <Button
            disabled={disabled || !!problem || !reviewed}
            onClick={() => onRender(draft, preview)}
          >
            {w("render")}
          </Button>
        </div>
      )}
    </div>
  );
}
