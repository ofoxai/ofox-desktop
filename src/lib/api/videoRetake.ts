import { invoke } from "@tauri-apps/api/core";
import type { ProjectScope } from "./videoBudget";
import { splitMixCue, type MixChange } from "./videoMix";

const numberZh = "零一二三四五六七八九";
const numberEn = [
  "first",
  "second",
  "third",
  "fourth",
  "fifth",
  "sixth",
  "seventh",
  "eighth",
  "ninth",
  "tenth",
];
export function ordinal(value: string) {
  if (/^\d+$/u.test(value)) return Number(value);
  if (numberEn.includes(value.toLowerCase()))
    return numberEn.indexOf(value.toLowerCase()) + 1;
  if (!value.includes("十")) return numberZh.indexOf(value);
  if (!/^[一二三四五六]?十[一二三四五六七八九]?$/u.test(value)) return -1;
  const [tens, ones] = value.split("十");
  return (
    (tens ? numberZh.indexOf(tens) : 1) * 10 +
    (ones ? numberZh.indexOf(ones) : 0)
  );
}

export function parseRetake(raw: string) {
  if (raw.length > 1024 || /[?？]/u.test(raw)) return;
  const cue = splitMixCue(raw);
  const request = (cue?.remainder ?? raw)
    .trim()
    .replace(/[。.！!]+$/u, "")
    .replace(
      /[,，、]\s*(?:其(?:他|余)(?:镜头)?(?:保持)?不变|keep (?:the )?rest unchanged|ほかはそのまま)$/iu,
      "",
    );
  const cn = request.match(
    /^(?:请(?:帮我)?|帮我)?(?:把|将|只把|只将)?(?:只)?(重做|重拍|改|修改|替换)?第([一二三四五六七八九十]{1,3}|[1-9]\d?)个?镜(?:头)?(?:只)?(重做|重拍|改为|改成|换成|修改为|替换为)?(?:[，,：:\s]*(.*))?$/u,
  );
  const en = request.match(
    /^(?:please )?(?:only )?(?:retake|redo|reshoot|change|replace) (?:only )?(?:the )?(?:shot ([1-9]\d?)|(first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth) shot)(?: (?:with|to|using) (.+))?$/iu,
  );
  const ja = request.match(
    /^(?:第)?([一二三四五六七八九十]{1,3}|[1-9]\d?)(?:番目の)?(?:ショット|カット)(?:だけ)?を(?:(.+)に)?(?:変更して|撮り直して|作り直して)(?:ください)?$/u,
  );
  if (!((cn && (cn[1] || cn[3])) || en || ja)) return;
  const number = ordinal(cn?.[2] ?? en?.[1] ?? en?.[2] ?? ja?.[1] ?? "");
  const instruction = (cn?.[4] ?? en?.[3] ?? ja?.[2] ?? "").trim();
  if (
    number < 1 ||
    number > 60 ||
    instruction.length > 400 ||
    /什么好|怎么样|(?:先)?(?:不(?:要|用)|别)(?:改|重拍|重做)|どうすれば|\b(?:what|how) (?:should|do)\b/iu.test(
      instruction,
    ) ||
    /[\r\n]|第.{1,4}(?:镜|ショット|カット)|\bshot\s*\d|^(?:和|及|与|怎么|如何|吗|不|别|不要)|(?:音乐|音效|旁白|字幕|配乐|音楽)|\b(?:music|audio|subtitle)\b/iu.test(
      instruction,
    )
  )
    return;
  if (cn?.[1] && !cn[3] && instruction && !/[,，：:]/u.test(request)) return;
  return { number, instruction, ...(cue ? { change: cue.change } : {}) };
}

export type RetakeIntent = {
  number: number;
  instruction: string;
  change?: MixChange;
};
export type Repair = {
  kind: string;
  frame: number;
  before: number;
  severity: number;
  attempt: number;
  through: number;
  ceilingUsd: string;
  extraUsd: string;
  startFrame: number;
  frames: number;
  start: string;
  end?: string | null;
  resolution: string;
  aspectRatio?: string | null;
  audio: boolean;
  prior?: string | null;
};
export type RetakeOffer = RetakeIntent & {
  repair?: Repair;
  version: string;
  timelineVersion: string;
  shotId: string;
  sourceId: string;
  title: string;
  model: string;
  duration: number;
  costUsd: string;
  totalUsd: string;
  limitUsd: string;
  raise: boolean;
};
export type RetakeRecord = {
  comparison?: {
    score: number;
    severity: number;
    selected: boolean;
    unresolved: boolean;
    next: boolean;
  };
  stopped?: boolean;
  offer: RetakeOffer;
  status: string;
  callId: string;
  costUsd?: string | null;
  outputId?: string | null;
};
export type RetakeEvent = {
  scope: ProjectScope;
  offer: RetakeOffer;
  current: () => boolean;
  done: (submitted: boolean) => void;
};

export function videoRetake<T extends "quote" | "submit">(
  scope: ProjectScope,
  action: T extends "quote"
    ? { action: T; timelineVersion: string } & RetakeIntent
    : { action: T; offer: RetakeOffer; raise: boolean },
) {
  return invoke<T extends "quote" ? RetakeOffer : RetakeRecord>(
    "assistant_video_retake",
    { request: { ...scope, ...action } },
  );
}

export function videoRepair<
  T extends
    | { action: "assess"; timelineVersion: string; number: number }
    | { action: "repair"; offer: RetakeOffer }
    | { action: "stopRepair"; callId: string },
>(scope: ProjectScope, action: T) {
  return invoke<T["action"] extends "assess" ? RetakeOffer : RetakeRecord>(
    "assistant_video_retake",
    { request: { ...scope, ...action } },
  );
}
