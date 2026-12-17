import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { ProjectScope } from "@/lib/api/videoBudget";
import type { Timeline } from "@/lib/api/videoCut";
import type { QualityReview } from "@/lib/api/videoQuality";
import {
  videoRepair,
  type Repair,
  type RetakeEvent,
  type RetakeOffer,
  type RetakeRecord,
} from "@/lib/api/videoRetake";

const key = "assistant.videoRepair.";
type Props = {
  scope: ProjectScope;
  timeline: Timeline;
  index: number;
  issues: QualityReview["reports"][number]["issues"];
  disabled?: boolean;
  onTrim?: (clips: Timeline["clips"]) => void;
};
export function VideoRepair({
  scope,
  timeline,
  index,
  issues,
  disabled,
  onTrim,
}: Props) {
  const { t } = useTranslation();
  const active = useRef(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(false);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const clip = timeline.clips[index];
  const visible = issues.filter(
    (i) =>
      !i.cut &&
      i.frame >= clip.startFrame &&
      i.frame < clip.startFrame + clip.frames,
  );
  const edge = visible.find(
    (i) =>
      (i.kind === "flicker" &&
        (i.frame - clip.startFrame < 5 ||
          clip.startFrame + clip.frames - i.frame <= 5)) ||
      (i.kind === "short" && clip.startFrame + clip.frames - i.frame <= 6),
  );
  if (edge && onTrim && clip.frames > 12) {
    const head = edge.kind === "flicker" && edge.frame - clip.startFrame < 5;
    const frames = head
      ? edge.frame - clip.startFrame + 1
      : clip.startFrame +
        clip.frames -
        edge.frame -
        (edge.kind === "short" ? 1 : 0);
    if (frames > 0)
      return (
        <Button
          className="h-auto whitespace-normal"
          variant="secondary"
          disabled={disabled}
          onClick={() =>
            onTrim(
              timeline.clips.map((c, i) =>
                i === index
                  ? {
                      ...c,
                      frames: c.frames - frames,
                      startFrame: c.startFrame + (head ? frames : 0),
                    }
                  : c,
              ),
            )
          }
        >
          {t(key + "trim", { frames })}
        </Button>
      );
  }
  if (
    clip.photoMove ||
    !visible.some((i) =>
      ["shape", "appearance", "camera", "drift", "short"].includes(i.kind),
    )
  )
    return null;
  async function assess() {
    setBusy(true);
    setFailure(false);
    try {
      const offer = await videoRepair(scope, {
        action: "assess",
        timelineVersion: timeline.version,
        number: index + 1,
      });
      if (!active.current) return;
      const grant = offer.repair;
      if (
        !grant ||
        offer.raise ||
        offer.number !== index + 1 ||
        offer.timelineVersion !== timeline.version ||
        offer.shotId !== clip.shotId ||
        offer.sourceId !== clip.sourceId ||
        grant.startFrame !== clip.startFrame ||
        grant.frames !== clip.frames ||
        grant.through > 2 ||
        grant.attempt < 1 ||
        grant.attempt > grant.through ||
        !visible.some((i) => i.kind === grant.kind)
      )
        throw new Error("stale");
      const event = new CustomEvent<RetakeEvent>("ofox-video-retake", {
        cancelable: true,
        detail: {
          scope,
          offer,
          current: () => active.current,
          done: () => {
            if (active.current) setBusy(false);
          },
        },
      });
      if (window.dispatchEvent(event)) throw new Error("closed");
    } catch {
      if (active.current) {
        setFailure(true);
        setBusy(false);
      }
    }
  }
  return (
    <>
      <Button
        variant="secondary"
        disabled={disabled || busy}
        onClick={() => void assess()}
      >
        {t(key + "assess")}
      </Button>
      {failure && (
        <p role="alert" className="text-danger">
          {t(key + "failed")}
        </p>
      )}
    </>
  );
}

export function RepairApproval({
  offer,
  repair,
  checked,
  onChange,
  busy,
}: {
  offer: RetakeOffer;
  repair: Repair;
  checked: boolean;
  onChange: (v: boolean) => void;
  busy: boolean;
}) {
  const { t } = useTranslation();
  return (
    <>
      <p>
        {t(key + "issue", {
          frame: repair.frame + 1,
          kind: t(key + repair.kind),
        })}
      </p>
      <ul className="space-y-1">
        {[1, 2]
          .filter((n) => n >= repair.attempt && n <= repair.through)
          .map((n) => (
            <li key={n}>
              {t(key + "step", {
                attempt: n,
                step: t(key + "steps." + repair.kind + n),
              })}
            </li>
          ))}
      </ul>
      <p>{t(key + "how")}</p>
      <p className="font-medium">
        {t(key + "price", {
          cost: "$" + offer.costUsd,
          extra: "$" + repair.extraUsd,
          total: "$" + repair.ceilingUsd,
          limit: "$" + offer.limitUsd,
        })}
      </p>
      <label className="flex items-center gap-2">
        <Switch
          disabled={busy}
          checked={checked}
          onCheckedChange={onChange}
          aria-label={t(key + "confirm")}
        />
        {t(key + "confirm")}
      </label>
    </>
  );
}

export function RepairProgress({
  scope,
  item,
  busy,
  onStop,
}: {
  scope: ProjectScope;
  item: RetakeRecord;
  busy: boolean;
  onStop: () => void;
}) {
  const { t } = useTranslation();
  const { offer, comparison, stopped, outputId } = item;
  const repair = offer.repair!;
  const running =
    !!comparison?.next ||
    item.status === "submitting" ||
    item.status === "queued";
  return (
    <div
      className="space-y-1 text-sub text-ink-2 [overflow-wrap:anywhere]"
      role="status"
    >
      <p>
        {t(key + "running", { number: offer.number, attempt: repair.attempt })}
      </p>
      {stopped && <p>{t(key + "stopped")}</p>}
      {!stopped &&
        (running ||
          item.status === "downloadFailed" ||
          item.status === "queryPaused") &&
        repair.attempt < repair.through && (
          <Button
            variant="secondary"
            disabled={busy || item.status === "submitting"}
            onClick={onStop}
          >
            {t(key + "stop")}
          </Button>
        )}
      {!running && comparison && (
        <>
          <p>{t(key + (comparison.selected ? "improved" : "kept"))}</p>
          <p>
            {t(key + "score", {
              beforeLevel: repair.severity,
              afterLevel: comparison.severity,
              before: repair.before,
              after: comparison.score,
            })}
          </p>
        </>
      )}
      {!running && (!comparison || comparison.unresolved) && (
        <p className="font-medium">
          {t(key + "remaining", {
            number: offer.number,
            kind: t(key + repair.kind),
          })}
        </p>
      )}
      {!stopped && !running && !comparison && item.status === "paused" && (
        <p>{t(key + "failed")}</p>
      )}
      {outputId && (
        <details>
          <summary className="cursor-pointer">{t(key + "candidate")}</summary>
          <video
            controls
            playsInline
            className="max-h-52 w-full"
            preload="none"
            src={assistantMediaUrl(
              scope.sessionId,
              outputId,
              scope.expectedOwner,
              scope.expectedGeneration,
            )}
          />
        </details>
      )}
    </div>
  );
}
