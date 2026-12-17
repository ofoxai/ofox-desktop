import type { AssistantVideoProject } from "@/lib/api/assistant";
import type {
  Channel,
  PlatformDraft,
  PlatformView,
} from "@/lib/api/videoPlatforms";
import {
  containsWithdrawn,
  needsReview,
  original,
  validDraft,
} from "./platformDraft";
import { money } from "./videoPricing";

function price(raw?: string | null) {
  return raw != null && /^\d+(?:\.\d{1,28})?$/.test(raw) ? money(raw) : null;
}

function matches(left: string, right: string | undefined | null) {
  if (left === "source") return true;
  if (!right) return false;
  const [a, b] = left.split(":").map(Number);
  const [c, d] = right.split(":").map(Number);
  return a > 0 && b > 0 && c > 0 && d > 0 && a * d === b * c;
}

// Use the original chapter clock. A speech cue crossing a cut is one piece
// of work, even though the overlap must be visible beside both shots.
function sourceSegments(plan: AssistantVideoProject) {
  let end = 0;
  let spoken = 0,
    captioned = 0;
  const span = (line: string | undefined, voice: boolean) =>
    !line ? [] : line.split("\n").map(() => (voice ? spoken++ : captioned++));
  const rows = plan.script!.rows.map((row) => ({
    ...row,
    speechLines: [...span(row.voiceover, true), ...span(row.dialogue, true)],
    subtitleLines: span(row.subtitle, false),
  }));
  return plan.shots.map((shot) => {
    const start = end;
    end += shot.duration * 1000;
    const cues = rows.filter((row) => row.startMs < end && row.endMs > start);
    const text = [
      shot.composition,
      shot.sellingPoint,
      shot.purpose,
      shot.camera,
      ...cues.flatMap((r) => [
        r.visual,
        r.voiceover,
        r.dialogue,
        r.subtitle,
        r.sound,
      ]),
    ].join("\n");
    const choice = plan.production?.rows.find((row) => row.shotId === shot.id);
    return {
      id: shot.id,
      start,
      end,
      ratio:
        choice?.selected?.aspectRatio ??
        shot.aspectRatio ??
        plan.defaults?.aspectRatio,
      cost:
        choice?.issue || plan.production?.generateFrames
          ? null
          : price(choice?.selected?.costUsd),
      revoked: !!containsWithdrawn(plan, text),
      speechLines: cues.flatMap((r) => r.speechLines),
      subtitleLines: cues.flatMap((r) => r.subtitleLines),
    };
  });
}
// If an author inserts/deletes lines we cannot infer their new timing.
// Otherwise compare only the cues that actually overlap each shot.
function edits(before: string, after: string, translate: boolean) {
  const a = before.split("\n"),
    b = after.split("\n");
  return (indices: number[]) => {
    if (!before && after) return true;
    if (!indices.length) return false;
    return (
      translate || a.length !== b.length || indices.some((i) => a[i] !== b[i])
    );
  };
}

// Count the master once. New visual work is shared only when the shot, crop
// and actual retake instructions match. Unknown work never becomes a zero.
export function comparePlans(view: PlatformView, current: PlatformDraft) {
  const { plan } = view;
  const master = original(plan);
  const quote = plan.production;
  const sources = sourceSegments(plan);
  const saved = plan.platforms ?? [];
  const variants = saved.map((v) =>
    v.draft.channel === current.channel ? current : v.draft,
  );
  if (!variants.includes(current)) variants.push(current);
  const seen = new Map<string, Channel>();
  const recordings = new Map<string, Channel>();
  const base =
    quote?.complete && quote.planningUsd != null ? price(quote.firstUsd) : null;
  let total = base;
  const results = variants.map((draft) => {
    const stale = !validDraft(draft) || needsReview(view, draft);
    const extension = Math.max(0, draft.seconds - master.seconds);
    const retime = draft.seconds < master.seconds;
    const translating = draft.language !== "source";
    const record =
      !!(draft.speech || quote?.narration) &&
      (translating || draft.speech !== master.speech);
    const voice = edits(master.speech, draft.speech, translating);
    const subtitle = edits(master.subtitle, draft.subtitle, translating);
    const voiceKey = JSON.stringify([
      draft.seconds,
      draft.language,
      draft.speech,
    ]);
    const sharedVoice = record && !stale ? recordings.get(voiceKey) : undefined;
    if (record && !stale && !sharedVoice)
      recordings.set(voiceKey, draft.channel);
    let delta: bigint | null =
      stale || extension || (record && !sharedVoice) ? null : 0n;
    const segments = sources.map((row, index) => {
      const first = index === 0,
        last = index === sources.length - 1;
      const textEdit =
        (first && draft.hook !== master.hook) ||
        (last && draft.ending !== master.ending) ||
        subtitle(row.subtitleLines) ||
        (!draft.speech && !!master.speech && !!row.speechLines.length);
      const mismatch = !matches(draft.ratio, row.ratio);
      const safe = mismatch && draft.safe.includes(row.id);
      const shoot = draft.reshoot.includes(row.id) || (mismatch && !safe);
      const kind = shoot
        ? "new"
        : safe
          ? "crop"
          : retime || textEdit
            ? "edit"
            : "reuse";
      const dub = record && (!master.speech || voice(row.speechLines));
      let shared: Channel | undefined;
      let cost: bigint | null = 0n;
      if (shoot) {
        const work = JSON.stringify([
          row.id,
          mismatch ? draft.ratio : "source",
          first ? draft.hook : "",
          last ? draft.ending : "",
        ]);
        cost = stale || mismatch ? null : row.cost;
        shared = stale ? undefined : seen.get(work);
        if (!shared && !stale) seen.set(work, draft.channel);
        if (cost === null) delta = null;
        else if (!shared && delta !== null) delta += cost;
      }
      return {
        ...row,
        kind,
        dub,
        sharedVoice: dub ? sharedVoice : undefined,
        shared,
        cost,
        mismatch,
        safe,
      };
    });
    total = total === null || delta === null ? null : total + delta;
    return {
      channel: draft.channel,
      stale,
      segments,
      extension,
      delta,
      record,
    };
  });
  return { variants: results, total, base };
}
