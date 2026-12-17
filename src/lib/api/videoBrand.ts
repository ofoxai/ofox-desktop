import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { TimelineClip } from "@/lib/api/videoCut";

export type Interval = { startFrame: number; endFrame: number };
type Logo = Interval & { sourceId: string; corner: "topLeft" | "topRight" };
export type Cue = Interval & { text: string };
export type Brand = { logo: Logo | null; title: Cue | null; captions: Cue[] };
export type Layer = { brand: Brand };
export type Variants = { cleanId: string; srtId: string };
export function checkBranding(brand: Brand, frames: number, spelling: string) {
  const text = brand.title ? [brand.title, ...brand.captions] : brand.captions;
  const layers = brand.logo ? [brand.logo, ...text] : text;
  if (
    layers.some(
      ({ startFrame, endFrame }) =>
        !Number.isSafeInteger(startFrame) ||
        !Number.isSafeInteger(endFrame) ||
        startFrame < 0 ||
        startFrame >= endFrame ||
        endFrame > frames,
    ) ||
    brand.captions.length > 24 ||
    brand.captions.some(
      (item, i) => i > 0 && item.startFrame < brand.captions[i - 1].endFrame,
    )
  )
    return "timing";
  if (
    text.some(
      (cue) =>
        !cue.text.trim() ||
        Array.from(cue.text).length > 64 ||
        /[\p{Cc}\u2028\u2029<>{}]/u.test(cue.text),
    )
  )
    return "text";
  if (
    spelling.trim() &&
    !text.some((cue) => cue.text.includes(spelling.trim()))
  )
    return "spelling";
}

// Rows use chapter-local milliseconds and may span several shots. Round
// each absolute boundary once so adjacent cues never accumulate drift.
export function scriptCaptions(
  plan: AssistantVideoProject,
  clips: TimelineClip[],
) {
  const rows = plan.script?.rows;
  if (!rows?.some((row) => row.subtitle != null)) return;
  const seconds = plan.shots.reduce((n, shot) => n + shot.duration, 0);
  if (
    (plan.chapter && plan.chapter.seconds !== seconds) ||
    clips.length !== plan.shots.length ||
    new Set(clips.map((clip) => clip.shotId)).size !== clips.length ||
    clips.some(
      (clip, i) =>
        !clip.sourceId ||
        !clip.shotId ||
        clip.shotId !== plan.shots[i].id ||
        clip.startFrame !== 0 ||
        clip.frames !== plan.shots[i].duration * 24,
    )
  )
    return "scriptTimeline";

  const cues: Cue[] = [];
  let cursor = 0;
  for (const { startMs, endMs, subtitle } of rows) {
    if (startMs !== cursor || !Number.isSafeInteger(endMs) || endMs <= startMs)
      return "scriptTimeline";
    cursor = endMs;
    if (subtitle == null) continue;
    if (
      plan.withdrawn?.some(
        (term) =>
          term.trim() && subtitle.toLowerCase().includes(term.toLowerCase()),
      )
    )
      return "scriptWithdrawn";
    cues.push({
      text: subtitle,
      startFrame: Math.round((startMs * 24) / 1000),
      endFrame: Math.round((endMs * 24) / 1000),
    });
  }
  if (cursor !== seconds * 1000) return "scriptTimeline";
  if (
    checkBranding({ logo: null, title: null, captions: cues }, seconds * 24, "")
  )
    return "scriptInvalid";
  return cues;
}

// The host accepts a 576 px wide RGBA atlas with one 80 px row per cue.
// It never passes copy, filenames or font names to a shell or filter parser.
export function drawBrand(brand: Brand) {
  const rows = brand.title ? [brand.title, ...brand.captions] : brand.captions;
  if (!rows.length) return;
  const canvas = document.createElement("canvas");
  canvas.width = 576;
  canvas.height = rows.length * 80;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("canvas");
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  rows.forEach(({ text }, index) => {
    const title = !!brand.title && index === 0;
    const y = index * 80 + 40;
    for (let size = title ? 44 : 34; size >= 18; size -= 2) {
      ctx.font = (title ? "700 " : "600 ") + size + "px system-ui, sans-serif";
      if (ctx.measureText(text).width <= 552) break;
      if (size === 18) throw new Error("length");
    }
    const width = Math.ceil(ctx.measureText(text).width) + 24;
    ctx.fillStyle = "rgba(0,0,0,0.72)";
    ctx.fillRect(Math.floor((576 - width) / 2), y - 32, width, 64);
    ctx.fillStyle = "white";
    ctx.fillText(text, 288, y);
  });
  const png = canvas.toDataURL("image/png");
  if (!png.startsWith("data:image/png;base64,")) throw new Error("canvas");
  return png.split(",")[1];
}
