import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Crop } from "lucide-react";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import type { Framing } from "@/lib/api/videoCut";

export const sizes = {
  portrait: { width: 720, height: 1280, label: "9∶16" },
  landscape: { width: 1280, height: 720, label: "16∶9" },
  square: { width: 960, height: 960, label: "1∶1" },
};

export function VideoFraming({
  initial,
  canMatchEdges,
  disabled,
  onRender,
}: {
  initial?: Framing;
  canMatchEdges?: boolean;
  disabled: boolean;
  onRender: (frame: Framing) => void;
}) {
  const { t } = useTranslation();
  const w = (key: string) => t("assistant.videoFraming." + key);
  const [open, setOpen] = useState(false);
  const [shape, setShape] = useState(initial?.shape ?? "portrait");
  const [fit, setFit] = useState<Framing["fit"] | "matched">(
    canMatchEdges && initial?.fit === "contain" && initial.matchEdges
      ? "matched"
      : (initial?.fit ?? "safe"),
  );
  const [anchor, setAnchor] = useState(initial?.anchor ?? "center");
  const { width, height } = sizes[shape];
  return (
    <div className="min-w-0 space-y-2">
      <Button
        variant="ghost"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Crop className="h-4 w-4 text-brand-ink" aria-hidden />
        {w("title")}
        <ChevronDown
          className={open ? "h-3 w-3 rotate-180" : "h-3 w-3"}
          aria-hidden
        />
      </Button>
      {open && (
        <div className="min-w-0 space-y-2 rounded-ctl border border-line p-2">
          <div
            className="flex flex-wrap gap-1"
            role="group"
            aria-label={w("aspect")}
          >
            {(["portrait", "landscape", "square"] as const).map((value) => (
              <Button
                key={value}
                variant={shape === value ? "primary" : "secondary"}
                aria-pressed={shape === value}
                disabled={disabled}
                onClick={() => setShape(value)}
              >
                {sizes[value].label}
              </Button>
            ))}
          </div>
          <p className="tabular-nums">
            {width} × {height} · 24 fps
          </p>
          <MenuSelect
            aria-label={w("fit")}
            value={fit}
            disabled={disabled}
            options={
              [
                { value: "safe", label: w("safe") },
                { value: "cover", label: w("cover") },
                { value: "contain", label: w("contain") },
                ...(canMatchEdges
                  ? [{ value: "matched" as const, label: w("matched") }]
                  : []),
              ] as const
            }
            onChange={setFit}
            triggerClassName="w-full"
          />
          {fit === "cover" && (
            <MenuSelect
              aria-label={w("anchor")}
              value={anchor}
              disabled={disabled}
              options={(
                ["center", "left", "right", "top", "bottom"] as const
              ).map((value) => ({ value, label: w(value) }))}
              onChange={setAnchor}
              triggerClassName="w-full"
            />
          )}
          <p>{w(fit + "Hint")}</p>
          <p>{w("quote")}</p>
          <Button
            disabled={disabled}
            onClick={() =>
              onRender({
                shape,
                ...(fit === "matched"
                  ? { fit: "contain" as const, matchEdges: true }
                  : { fit }),
                anchor: fit === "cover" ? anchor : "center",
              })
            }
          >
            {w("export")}
          </Button>
        </div>
      )}
    </div>
  );
}
