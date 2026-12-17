import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { ProjectScope } from "@/lib/api/videoBudget";
import type { Timeline } from "@/lib/api/videoCut";
import { videoQuality, type QualityReview } from "@/lib/api/videoQuality";
import { ReviewControls } from "./VideoCutPreview";
import { VideoRepair } from "./VideoRepair";
import { VideoQualityReview } from "./VideoQualityReview";

type Props = {
  scope: ProjectScope;
  timeline: Timeline;
  auto: boolean;
  sourcesOnly?: boolean;
  onRepair?: () => void;
  onTrim?: (clips: Timeline["clips"]) => void;
  disabled?: boolean;
};
type Shot = QualityReview["reports"][number];
type Photo = Shot["references"][number];
type Evidence = {
  id: string;
  frame: number;
  photo?: Photo;
  before?: { frame: number; label: "beforeCut" | "holdStart" };
};

const sourceLabels = new Set([
  "refs.product",
  "manual.productDetails",
  "manual.noProduct",
  "issues.appearance",
  "issues.product",
]);

function clock(frame: number) {
  const ms = Math.round((frame * 1000) / 24);
  const two = (v: number) => String(v).padStart(2, "0");
  return (
    two(Math.floor(ms / 60000)) +
    ":" +
    two(Math.floor(ms / 1000) % 60) +
    "." +
    String(ms % 1000).padStart(3, "0")
  );
}

function ReferencePhoto({ src, label }: { src: string; label: string }) {
  const { t } = useTranslation();
  const [origin, setOrigin] = useState<string>();
  const action = t("assistant.videoQuality.magnify");
  return (
    <figure className="min-w-0 flex-1">
      <Button
        variant="ghost"
        className="block h-60 w-full cursor-zoom-in overflow-hidden rounded-ctl bg-surface p-0 aria-pressed:cursor-zoom-out"
        aria-pressed={!!origin}
        aria-label={action}
        onClick={(event) => {
          if (origin) return setOrigin(undefined);
          const { left, top, width, height } =
            event.currentTarget.getBoundingClientRect();
          setOrigin(
            event.detail && width && height
              ? `${((event.clientX - left) * 100) / width}% ${((event.clientY - top) * 100) / height}%`
              : "center",
          );
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape" && origin) {
            event.stopPropagation();
            setOrigin(undefined);
          }
        }}
      >
        <img
          src={src}
          alt={label}
          className="h-full w-full object-contain"
          style={
            origin
              ? { transform: "scale(3)", transformOrigin: origin }
              : undefined
          }
        />
      </Button>
      <figcaption>
        {label} · {origin ? "3×" : action}
      </figcaption>
    </figure>
  );
}

export function VideoQuality(props: Props) {
  const { sessionId, messageId, expectedOwner, expectedGeneration } =
    props.scope;
  const key = JSON.stringify([
    expectedOwner,
    expectedGeneration,
    sessionId,
    messageId,
    props.timeline.version,
    props.timeline.outputId,
    props.timeline.clips,
  ]);
  return <Review key={key} {...props} />;
}

function Review({
  scope,
  timeline,
  auto,
  sourcesOnly,
  onRepair,
  onTrim,
  disabled,
}: Props) {
  const { t } = useTranslation();
  const k = "assistant.videoQuality.";
  const label = (name: string) =>
    sourcesOnly && sourceLabels.has(name) ? k + "sources." + name : k + name;
  const [quality, setQuality] = useState<QualityReview>();
  const [started, start] = useState(auto ? 1 : 0);
  const [busy, setBusy] = useState(auto);
  const [failed, setFailed] = useState(false);
  const [evidence, seek] = useState<Evidence>();
  const player = useRef<HTMLVideoElement>(null);
  const { sessionId, messageId, expectedOwner, expectedGeneration } = scope;
  const { version, outputId } = timeline;
  const sources = JSON.stringify(
    timeline.clips.map((c) => [c.shotId, c.sourceId]),
  );
  const src = (id: string) =>
    assistantMediaUrl(sessionId, id, expectedOwner, expectedGeneration);
  const reference = (row: Shot) =>
    row.references.find(
      (r) => r.kind === "product" && !!quality?.budgetVersion,
    ) ?? row.references.find((r) => r.kind === "opening");
  const photoUrl = (photo: Photo) => {
    const url = src(photo.id);
    if (photo.kind !== "product") return url;
    if (!quality?.budgetVersion) return undefined;
    const [base, query] = url.split("?");
    return (
      base +
      "/product/" +
      encodeURIComponent(messageId) +
      "/" +
      encodeURIComponent(quality.budgetVersion) +
      "?" +
      query
    );
  };
  function reviewCut(frame: number) {
    if (!outputId) return;
    const boundary =
      frame > 0 &&
      quality?.review?.issues.some(
        (issue) =>
          issue.frame === frame &&
          (issue.kind === "jump" || issue.kind === "light"),
      );
    seek({
      id: outputId,
      frame,
      before: boundary ? { frame: frame - 1, label: "beforeCut" } : undefined,
    });
  }
  useEffect(() => {
    if (!started) return;
    let live = true;
    // Deferring also coalesces the StrictMode probe into a single local scan.
    const timer = setTimeout(() => {
      void videoQuality(
        { sessionId, messageId, expectedOwner, expectedGeneration },
        version,
      )
        .then((value) => {
          if (!live) return;
          if (
            value.version !== version ||
            value.outputId !== outputId ||
            JSON.stringify(value.reports.map((r) => [r.shotId, r.sourceId])) !==
              sources
          )
            throw new Error("stale");
          setQuality(value);
        })
        .catch(() => {
          if (live) setFailed(true);
        })
        .finally(() => {
          if (live) setBusy(false);
        });
    }, 0);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [
    sessionId,
    messageId,
    expectedOwner,
    expectedGeneration,
    version,
    started,
    outputId,
    sources,
  ]);
  useEffect(() => {
    if (evidence && player.current) {
      if (!player.current.paused) player.current.pause();
      if (player.current.readyState > 0)
        player.current.currentTime = (evidence.frame + 0.5) / 24;
      player.current.focus();
    }
  }, [evidence]);
  return (
    <section className="min-w-0 space-y-2 rounded-ctl border border-line p-2 text-sub text-ink-2 [overflow-wrap:anywhere]">
      <div className="flex flex-wrap items-center justify-between gap-1">
        <h4 className="font-medium">{t(k + "title")}</h4>
        <Button
          variant="secondary"
          disabled={busy || disabled}
          onClick={() => {
            seek(undefined);
            setQuality(undefined);
            setBusy(true);
            setFailed(false);
            start((n) => n + 1);
          }}
        >
          {t(k + "run")}
        </Button>
      </div>
      {busy && <p role="status">{t(k + "checking")}</p>}
      {failed && (
        <p role="alert" className="text-danger">
          {t(k + "failed")}
        </p>
      )}
      {quality && (
        <>
          <p role="status">
            {t(k + "summary", {
              count: quality.reports.length,
              flagged: quality.reports.filter((r) => r.issues.length).length,
            })}
          </p>
          {evidence && (
            <div
              role="group"
              aria-label={t(k + "compare")}
              className="space-y-1"
            >
              <div className="flex gap-1 text-center text-note">
                {evidence.photo && (
                  <ReferencePhoto
                    key={evidence.id + ":" + evidence.frame}
                    src={photoUrl(evidence.photo)!}
                    label={t(label("refs." + evidence.photo.kind))}
                  />
                )}
                {evidence.before && (
                  <figure className="min-w-0 flex-1">
                    <video
                      key={evidence.before.frame}
                      src={src(evidence.id)}
                      aria-label={t(k + evidence.before.label)}
                      preload="metadata"
                      muted
                      playsInline
                      className="h-60 w-full rounded-ctl bg-surface object-contain"
                      onLoadedMetadata={(e) => {
                        e.currentTarget.currentTime =
                          (evidence.before!.frame + 0.5) / 24;
                      }}
                    />
                    <figcaption>
                      {t(k + evidence.before.label)} ·{" "}
                      {clock(evidence.before.frame)}
                    </figcaption>
                  </figure>
                )}
                <figure className="min-w-0 flex-1">
                  <video
                    key={evidence.id + ":" + evidence.frame}
                    tabIndex={0}
                    ref={player}
                    aria-label={t(k + "evidence")}
                    playsInline
                    preload="metadata"
                    className="h-60 w-full rounded-ctl bg-surface object-contain focus-visible:ring-2 focus-visible:ring-brand"
                    src={src(evidence.id)}
                    onLoadedMetadata={(e) => {
                      e.currentTarget.currentTime = (evidence.frame + 0.5) / 24;
                    }}
                  />
                  <figcaption>
                    {t(k + (evidence.id === outputId ? "cut" : "raw"))} ·{" "}
                    {clock(evidence.frame)}
                  </figcaption>
                </figure>
              </div>
              <ReviewControls
                key={evidence.id + ":" + evidence.frame}
                player={player}
              />
              {evidence.photo && !sourcesOnly && (
                <p className="text-note text-ink-muted">
                  {t(k + "compareMark")}
                </p>
              )}
            </div>
          )}
          {quality.outputId && (
            <VideoQualityReview
              review={quality.review}
              disabled={disabled}
              onRepair={onRepair}
              onSeek={reviewCut}
            />
          )}
          {quality.reports.map((row, index) => (
            <details
              key={row.shotId}
              open={row.issues.length > 0 || !row.frames}
              className="space-y-1 border-t border-line pt-1.5"
            >
              <summary className="cursor-pointer font-medium">
                {t("assistant.storyboard.shot", { number: index + 1 })} ·{" "}
                {t(
                  k +
                    (row.severity >= 2
                      ? "serious"
                      : row.severity === 1
                        ? "review"
                        : !row.frames
                          ? "manualTitle"
                          : "none"),
                )}
              </summary>
              {row.references.length > 0 && (
                <div className="grid grid-cols-3 gap-1">
                  {row.references.map((r) => {
                    const ref = photoUrl(r);
                    if (!ref) return null;
                    return (
                      <figure key={r.kind}>
                        <img
                          alt={t(label("refs." + r.kind))}
                          className="h-20 w-full rounded-ctl bg-surface object-contain"
                          src={ref}
                        />
                        <figcaption className="text-center text-note">
                          {t(label("refs." + r.kind))}
                          {r.difference != null && (
                            <>
                              <br />
                              {t(k + "delta", { value: r.difference })}
                            </>
                          )}
                        </figcaption>
                      </figure>
                    );
                  })}
                </div>
              )}
              {reference(row) && (outputId || row.frames > 0) && (
                <Button
                  variant="secondary"
                  className="h-auto whitespace-normal"
                  onClick={() =>
                    seek({
                      id: outputId ?? row.sourceId,
                      frame: outputId
                        ? timeline.clips
                            .slice(0, index + 1)
                            .reduce((n, clip) => n + clip.frames, 0) - 1
                        : row.frames - 1,
                      photo: reference(row),
                    })
                  }
                >
                  {t(k + "compareLast")}
                </Button>
              )}
              {row.issues.map((i) => {
                const id = i.cut ? quality.outputId : row.sourceId;
                return (
                  <div key={String(i.cut) + i.kind} className="space-y-1">
                    <Button
                      variant="ghost"
                      disabled={!id}
                      className="tabular-nums text-brand-ink"
                      onClick={() =>
                        id &&
                        seek({
                          id,
                          frame: i.frame,
                          ...(i.kind === "hold" && i.compareFrame != null
                            ? {
                                before: {
                                  frame: i.compareFrame,
                                  label: "holdStart",
                                },
                              }
                            : { photo: reference(row) }),
                        })
                      }
                    >
                      {t(k + (i.cut ? "cut" : "raw"))} · {clock(i.frame)}
                    </Button>
                    <p>{t(label("issues." + i.kind), { value: i.value })}</p>
                    {i.patch && (
                      <p>
                        {t(k + "patch", {
                          x: Math.round((i.patch[0] * 100) / 96),
                          y: Math.round((i.patch[1] * 100) / 96),
                        })}
                      </p>
                    )}
                  </div>
                );
              })}
              {quality.outputId && (
                <VideoRepair
                  scope={scope}
                  index={index}
                  timeline={timeline}
                  disabled={disabled}
                  onTrim={onTrim}
                  issues={row.issues}
                />
              )}
              <p className="font-medium">{t(k + "manualTitle")}</p>
              <ul className="list-disc ps-4 text-note">
                {row.manual.map((name) => (
                  <li key={name}>{t(label("manual." + name))}</li>
                ))}
              </ul>
            </details>
          ))}
        </>
      )}
    </section>
  );
}
