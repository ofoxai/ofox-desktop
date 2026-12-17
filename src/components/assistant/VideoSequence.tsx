import { useId, useLayoutEffect, useRef, useState } from "react";
import { ChevronDown, Frame, Video } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type {
  AssistantVideoProject,
  AssistantVideoScript,
} from "@/lib/api/assistant";
import { VideoReview } from "./VideoReview";
import { VideoVisualDirection, visibleDirection } from "./VideoVisualDirection";
import { reviewedFront } from "./VideoProduct";
import { LocalShotLabel, VideoShotLabel } from "./VideoShotLabel";
import { MotionDetail, routeName } from "./VideoRoute";
import { videoTimecode } from "./videoTimecode";

const key = "assistant.videoScript.";
const tracks = ["beat", "row", "shot"] as const;
type Track = (typeof tracks)[number];
type Interval = { startMs: number; endMs: number };

// Touching a cut is not an overlap. A line crossing a cut is still one line.
function overlaps(a: Interval, b: Interval) {
  return a.startMs < b.endMs && b.startMs < a.endMs;
}

export function ScriptColumns({
  row,
  plan,
  production = plan.production,
}: {
  row: AssistantVideoScript["rows"][number];
  plan: AssistantVideoProject;
  production?: AssistantVideoProject["production"];
}) {
  const { t } = useTranslation();
  // A script line may cross a cut. Keep the original audio and captions,
  // but describe approved views and local effects instead of scripted motion.
  let endMs = 0;
  const covered = plan.shots.flatMap((shot, index) => {
    const startMs = endMs;
    endMs += shot.duration * 1000;
    if (!overlaps(row, { startMs, endMs })) return [];
    const route = production?.rows?.find((r) => r.shotId === shot.id);
    const front = reviewedFront(production?.product, shot.id);
    const visual = route?.localMotion ? routeName(t, route) : front && t(front);
    return [{ shot, index, visual }];
  });
  return (
    <div className="mt-2 grid grid-cols-2 divide-x divide-line text-ctl leading-relaxed text-ink-2">
      <div className="space-y-1 pr-2.5">
        <h5 className="text-note font-medium text-ink-muted">
          {t(key + "visual")}
        </h5>
        {covered.some(({ visual }) => visual) ? (
          covered.map(({ shot, index, visual }) => (
            <p className="whitespace-pre-wrap" key={shot.id}>
              {covered.length > 1 && (
                <span className="mr-1.5 text-note text-ink-muted">
                  {t("assistant.storyboard.shot", { number: index + 1 })}
                </span>
              )}
              {visual ?? shot.composition + " · " + shot.camera}
            </p>
          ))
        ) : (
          <p className="whitespace-pre-wrap">{row.visual}</p>
        )}
        {row.subtitle && (
          <p className="whitespace-pre-wrap">
            <span className="mr-1.5 text-note text-ink-muted">
              {t(key + "subtitle")}
            </span>
            {row.subtitle}
          </p>
        )}
      </div>
      <div className="space-y-1 pl-2.5">
        <h5 className="text-note font-medium text-ink-muted">
          {t(key + "audio")}
        </h5>
        {(["dialogue", "voiceover", "sound"] as const).map(
          (field) =>
            row[field] && (
              <p className="whitespace-pre-wrap" key={field}>
                <span className="mr-1.5 text-note text-ink-muted">
                  {t(key + field)}
                </span>
                {row[field]}
              </p>
            ),
        )}
        {row.silence && <p>{t(key + "silence")}</p>}
      </div>
    </div>
  );
}

export function VideoSequence({ plan }: { plan: AssistantVideoProject }) {
  const { t } = useTranslation();
  const { script } = plan;
  const visual = visibleDirection(plan);
  const id = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [jump, setJump] = useState<{ id: string }>();
  const offset = (plan.chapter?.offsetSeconds ?? 0) * 1000;
  let endMs = 0;
  const ranges = {
    beat: script?.beats ?? [],
    row: script?.rows ?? [],
    shot: plan.shots.map(({ duration }) => {
      const startMs = endMs;
      endMs += duration * 1000;
      return { startMs, endMs };
    }),
  };

  // Wait for the disclosure to open before handing focus to a script entry.
  useLayoutEffect(() => {
    if (jump) document.getElementById(jump.id)?.focus();
  }, [jump]);

  function label(track: Track, index: number) {
    return t(track === "shot" ? "assistant.storyboard.shot" : key + track, {
      number: index + 1,
    });
  }
  function target(track: Track, index: number) {
    return {
      id: id + "-" + track + "-" + index,
      "aria-label": label(track, index),
      tabIndex: -1,
    };
  }
  function timing(track: Track, index: number) {
    const { startMs, endMs } = ranges[track][index];
    const time = (ms: number) => videoTimecode(offset + ms, track !== "shot");
    return (
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-note tabular-nums text-ink-muted">
        <span className="rounded-ctl bg-brand-soft px-1.5 py-0.5 font-medium text-brand-ink">
          {label(track, index)}
        </span>
        <span>
          {time(startMs)} – {time(endMs)}
        </span>
        {track === "shot" && (
          <span className="ml-auto">
            {t("assistant.video.seconds", {
              count: plan.shots[index].duration,
            })}
          </span>
        )}
      </div>
    );
  }
  function links(from: Track, index: number) {
    if (!script) return null;
    const source = ranges[from][index];
    return (
      <div className="mt-1 flex flex-wrap gap-1">
        {tracks.map(
          (track) =>
            track !== from &&
            ranges[track].map((interval, i) => {
              if (!overlaps(source, interval)) return null;
              const destination = target(track, i);
              return (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="text-note text-brand-ink"
                  key={destination.id}
                  aria-controls={destination.id}
                  onClick={() => {
                    setOpen(true);
                    setJump({ id: destination.id });
                  }}
                >
                  {destination["aria-label"]}
                </Button>
              );
            }),
        )}
      </div>
    );
  }
  return (
    <div
      className="min-w-0 [overflow-wrap:anywhere]"
      onKeyDown={(event) => {
        if (!open || event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
        toggle.current?.focus();
      }}
    >
      {visual && (
        <VideoVisualDirection
          direction={visual}
          shotTarget={(number) => target("shot", number - 1)}
        />
      )}
      <VideoReview
        plan={plan}
        onJump={(track, index) => {
          setOpen(true);
          setJump({ id: target(track, index).id });
        }}
      />
      {script && (
        <section className="mb-3 rounded-card border border-line bg-card">
          <h3>
            <Button
              type="button"
              ref={toggle}
              variant="ghost"
              className="h-auto w-full justify-between whitespace-normal px-3 py-2.5 text-left font-medium text-ink"
              aria-expanded={open}
              aria-controls={id}
              onClick={() => setOpen(!open)}
            >
              {t(key + "title")}
              <ChevronDown
                aria-hidden
                className={open ? "h-3.5 w-3.5 rotate-180" : "h-3.5 w-3.5"}
              />
            </Button>
          </h3>
          <div id={id} hidden={!open} className="px-3 pb-2">
            <p className="mb-3 text-note leading-relaxed text-ink-muted">
              {t(key + "timing")}
            </p>
            <h4 className="text-ctl font-medium text-ink">
              {t(key + "beats")}
            </h4>
            <ol className="divide-y divide-line">
              {script.beats.map((beat, index) => (
                <li
                  key={beat.startMs}
                  {...target("beat", index)}
                  className="rounded-ctl py-2 text-ctl"
                >
                  {timing("beat", index)}
                  <p className="mt-1.5 font-medium text-ink">{beat.purpose}</p>
                  <p className="text-ink-2">
                    <span className="mr-1.5 text-note text-ink-muted">
                      {t(key + "change")}
                    </span>
                    {beat.change}
                  </p>
                  {links("beat", index)}
                </li>
              ))}
            </ol>
            <h4 className="mt-2 text-ctl font-medium text-ink">
              {t(key + "rows")}
            </h4>
            <ol className="divide-y divide-line">
              {script.rows.map((row, index) => (
                <li
                  key={row.startMs}
                  {...target("row", index)}
                  className="rounded-ctl py-2"
                >
                  {timing("row", index)}
                  <ScriptColumns row={row} plan={plan} />
                  {(plan.creativeReview?.speechMs[index] ?? 0) > 0 && (
                    <p className="mt-1 text-note text-ink-muted">
                      {t("assistant.creativeReview.timing", {
                        seconds: (
                          (plan.creativeReview?.speechMs[index] ?? 0) / 1000
                        ).toFixed(2),
                        available: ((row.endMs - row.startMs) / 1000).toFixed(
                          2,
                        ),
                      })}
                    </p>
                  )}
                  {links("row", index)}
                </li>
              ))}
            </ol>
          </div>
        </section>
      )}
      <ol className="space-y-2">
        {plan.shots.map((shot, index) => {
          const front = reviewedFront(plan.production?.product, shot.id);
          const route = plan.production?.rows?.find(
            (row) => row.shotId === shot.id,
          );
          const cast = visual?.characters
            .filter((character) => character.shots.includes(index + 1))
            .map((character) => character.name);
          return (
            <li
              key={shot.id}
              {...((script || visual) && target("shot", index))}
              className="rounded-card border border-line bg-card p-3"
            >
              {timing("shot", index)}
              {!!cast?.length && (
                <p className="mt-1.5 text-note text-ink-2">
                  <span className="mr-2 text-ink-muted">
                    {t("assistant.visualDirection.cast")}
                  </span>
                  {cast.join(" · ")}
                </p>
              )}
              {route?.localMotion ? (
                <>
                  <h3 className="mt-2.5 text-ui font-semibold text-ink">
                    {routeName(t, route)}
                  </h3>
                  <MotionDetail motion={route.localMotion} />
                  <LocalShotLabel shot={shot} frontOnly={!!front} />
                </>
              ) : front ? (
                <h3 className="mt-2.5 text-ui font-semibold text-ink">
                  {t(front)}
                </h3>
              ) : (
                <>
                  <VideoShotLabel shot={shot} heading />
                  <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-ctl leading-relaxed text-ink-2">
                    <dt className="flex items-baseline gap-1.5 text-ink-muted">
                      <Frame aria-hidden className="h-3 w-3 self-start mt-1" />
                      {t("assistant.storyboard.composition")}
                    </dt>
                    <dd>{shot.composition}</dd>
                    <dt className="flex items-baseline gap-1.5 text-ink-muted">
                      <Video aria-hidden className="h-3 w-3 self-start mt-1" />
                      {t("assistant.storyboard.camera")}
                    </dt>
                    <dd>{shot.camera}</dd>
                  </dl>
                </>
              )}
              {links("shot", index)}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
