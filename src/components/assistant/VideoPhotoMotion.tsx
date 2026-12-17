import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { CutAuthority, CutFile, PhotoSettings } from "@/lib/api/videoCut";

const key = "assistant.photoMotion.";
const bound = (value: number) => Math.max(0, Math.min(100, Math.round(value)));

type Point = Pick<PhotoSettings, "x" | "y">;

export function VideoPhotoFocus({
  point: { x, y },
  setPoint,
  disabled,
  children,
}: {
  point: Point;
  setPoint: (value: Point) => void;
  disabled: boolean;
  children: React.ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      aria-label={t(key + "focus", { x, y })}
      disabled={disabled}
      className="relative inline-block max-w-full overflow-hidden rounded-ctl align-middle focus-visible:ring-2 focus-visible:ring-brand-ink"
      onClick={(e) => {
        if (!e.detail) {
          setPoint({ x: 50, y: 50 });
          return;
        }
        const box = e.currentTarget.getBoundingClientRect();
        if (!box.width || !box.height) return;
        setPoint({
          x: bound(((e.clientX - box.left) * 100) / box.width),
          y: bound(((e.clientY - box.top) * 100) / box.height),
        });
      }}
      onKeyDown={(e) => {
        if (
          !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)
        )
          return;
        e.preventDefault();
        setPoint({
          x: bound(
            x + (e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0),
          ),
          y: bound(
            y + (e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0),
          ),
        });
      }}
    >
      {children}
      <span
        aria-hidden
        className="pointer-events-none absolute h-4 w-4 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white ring-1 ring-black"
        style={{ left: x + "%", top: y + "%" }}
      />
    </button>
  );
}

export function VideoPhotoMotion({
  authority,
  messageId,
  source,
  version,
  disabled,
  onCreate,
}: {
  authority: CutAuthority;
  messageId: string;
  source: CutFile;
  version?: string;
  disabled: boolean;
  onCreate: (settings: PhotoSettings) => void;
}) {
  const { t } = useTranslation();
  const [pushIn, setPushIn] = useState(false);
  const [zoom, setZoom] = useState(225);
  const [{ x, y }, setPoint] = useState({ x: 50, y: 50 });
  const [base, query] = assistantMediaUrl(
    authority.sessionId,
    source.id,
    authority.expectedOwner,
    authority.expectedGeneration,
  ).split("?");
  const [unavailable, setUnavailable] = useState(false);
  const focus = t(key + "focus", { x, y });
  return (
    <div className="min-w-0 space-y-2 rounded-ctl border border-line bg-card-2 p-3">
      <h4 className="break-all font-medium text-ink">{source.name}</h4>
      <p>{t(key + "description")}</p>
      <div className="text-center">
        <VideoPhotoFocus
          point={{ x, y }}
          setPoint={setPoint}
          disabled={disabled}
        >
          {version && !unavailable ? (
            <img
              className="block max-h-44 max-w-full"
              alt=""
              src={
                base +
                "/product/" +
                encodeURIComponent(messageId) +
                "/" +
                encodeURIComponent(version) +
                "?" +
                query
              }
              onError={() => {
                setUnavailable(true);
              }}
            />
          ) : (
            <span
              aria-hidden
              className="block h-24 w-40 rounded-ctl border border-dashed border-line bg-surface"
            >
              <span className="absolute inset-x-0 top-1/2 border-t border-line" />
              <span className="absolute inset-y-0 left-1/2 border-l border-line" />
            </span>
          )}
        </VideoPhotoFocus>
        {(!version || unavailable) && (
          <p className="text-note text-ink-muted">{t(key + "noPreview")}</p>
        )}
        <p className="text-note text-ink-muted">{focus}</p>
      </div>
      <div className="flex flex-wrap gap-1">
        {[false, true].map((push) => (
          <Button
            key={String(push)}
            variant={pushIn === push ? "secondary" : "ghost"}
            size="sm"
            disabled={disabled}
            aria-pressed={pushIn === push}
            onClick={() => setPushIn(push)}
          >
            {t(key + (push ? "push" : "reveal"))}
          </Button>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-1">
        <span>{t(key + "zoom")}</span>
        {[150, 225, 300].map((z) => (
          <Button
            key={z}
            variant={zoom === z ? "secondary" : "ghost"}
            size="sm"
            disabled={disabled}
            aria-pressed={zoom === z}
            onClick={() => setZoom(z)}
          >
            {z / 100}×
          </Button>
        ))}
      </div>
      <Button
        disabled={disabled}
        onClick={() => onCreate({ pushIn, zoom, x, y })}
      >
        {t(key + "create")}
      </Button>
    </div>
  );
}
