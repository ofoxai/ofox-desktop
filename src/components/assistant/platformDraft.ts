import type { i18n } from "i18next";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type {
  Channel,
  PlatformDraft,
  PlatformView,
} from "@/lib/api/videoPlatforms";

export const platformKey = "assistant.videoPlatforms.";

export function original(plan: AssistantVideoProject) {
  const rows = plan.script?.rows ?? [];
  return {
    seconds: plan.shots.reduce((total, row) => total + row.duration, 0),
    ratio: "source",
    language: "source",
    hook: rows[0]?.visual ?? plan.shots[0].composition,
    ending: rows.at(-1)?.visual ?? plan.shots.at(-1)!.composition,
    speech: rows
      .flatMap((r) => [r.voiceover, r.dialogue])
      .filter(Boolean)
      .join("\n"),
    subtitle: rows
      .map((r) => r.subtitle)
      .filter(Boolean)
      .join("\n"),
    safe: [] as string[],
    reshoot: [] as string[],
  };
}

export function newAdaptation(
  plan: AssistantVideoProject,
  channel: Channel,
  i18n: i18n,
): PlatformDraft {
  const source = original(plan);
  const subject = plan.creativeBrief!.claim;
  const locale = /[ぁ-んァ-ン]/u.test(subject)
    ? "ja"
    : /\p{Script=Han}/u.test(subject)
      ? "zh"
      : "en";
  const t = i18n.getFixedT(locale);
  const line = t(platformKey + "introLine." + channel);
  const suffix = plan.title.replace(/[^\p{L}\p{N}]/gu, "");
  const tags = [...suffix].slice(0, 28).join("");
  return {
    ...source,
    channel,
    ratio: [
      "douyin",
      "xiaohongshu",
      "kuaishou",
      "tiktok",
      "shorts",
      "reels",
    ].includes(channel)
      ? "9:16"
      : "source",
    hook: line + " · " + source.hook,
    title: plan.title + " · " + line,
    caption: line + "\n" + subject,
    tags: tags ? "#" + tags : "",
    cover: t(platformKey + "suggest", {
      frame: source.hook,
      title: plan.title,
    }),
  };
}
export function changedShots(current: string[], saved?: string[]) {
  if (!saved) return [];
  const indices: number[] = [];
  for (let i = 0; i < Math.max(current.length, saved.length); i++) {
    if (current[i] !== saved[i]) indices.push(i + 1);
  }
  return indices;
}

export function containsWithdrawn(plan: AssistantVideoProject, text: string) {
  return plan.withdrawn?.some(
    (term) => term.trim() && text.toLowerCase().includes(term.toLowerCase()),
  );
}
export function needsReview(
  { plan, basis }: PlatformView,
  draft: PlatformDraft,
) {
  const stored = plan.platforms?.find((v) => v.draft.channel === draft.channel);
  if (changedShots(basis, stored?.basis).length) return true;
  if (!plan.withdrawn?.length) return false;
  // Only current creative fields count. History and the withdrawal log
  // deliberately retain the old words, even after a draft is corrected.
  function revoked(value: unknown): boolean {
    if (typeof value === "string") return !!containsWithdrawn(plan, value);
    return (
      !!value &&
      typeof value === "object" &&
      Object.entries(value).some(
        ([key, part]) =>
          ![
            "kind",
            "id",
            "model",
            "aspectRatio",
            "resolution",
            "channel",
            "ratio",
            "safe",
            "reshoot",
          ].includes(key) && revoked(part),
      )
    );
  }
  return (
    !stored ||
    !!plan.creativeReview?.findings.some((f) => f.blocking) ||
    revoked([
      plan.title,
      plan.shots,
      plan.script,
      plan.direction,
      plan.creativeBrief,
      plan.product,
      draft,
    ])
  );
}
export function validDraft(draft: PlatformDraft) {
  return (
    Number.isSafeInteger(draft.seconds) &&
    draft.seconds >= 1 &&
    draft.seconds <= 86400 &&
    !!draft.language.trim() &&
    (draft.ratio === "source" ||
      /^[1-9]\d{0,4}:[1-9]\d{0,4}$/.test(draft.ratio))
  );
}
