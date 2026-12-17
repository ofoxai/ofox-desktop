import { invoke } from "@tauri-apps/api/core";
import type { AssistantVideoProject } from "./assistant";
import type { ProjectScope } from "./videoBudget";
import { ordinal } from "./videoRetake";

export type TextField =
  "visual" | "subtitle" | "dialogue" | "voiceover" | "composition" | "camera";
export type Revision =
  | {
      kind: "replace";
      field: TextField | "opening" | "ending" | "line";
      number?: number;
      row?: number;
      find?: string;
      value: string;
    }
  | { kind: "restore"; id: string }
  | { kind: "withdrawal"; request: { text: string } };
export type Diff = {
  field: TextField;
  index: number;
  before: string;
  after: string;
};
export type DraftEdit = {
  id: string;
  at: number;
  diffs: Diff[];
  withdrawal: boolean;
};
export type RevisionResult = {
  version: string;
  plan: AssistantVideoProject;
  locked: boolean;
  shotIds: string[];
  diffs: Diff[];
};
type Action =
  | { action: "inspect" }
  | {
      action: "preview" | "apply";
      version: string;
      change: Revision;
      confirmLocks?: boolean;
    };
export const projectUpdated = "ofox-video-project-updated";
export async function videoRevision(scope: ProjectScope, action: Action) {
  const result = await invoke<RevisionResult>("assistant_video_revision", {
    request: { ...scope, ...action },
  });
  if (action.action === "apply")
    window.dispatchEvent(new CustomEvent(projectUpdated, { detail: scope }));
  return result;
}

type Replace = Extract<Revision, { kind: "replace" }>;
const targets: Record<string, Replace["field"]> = {
  开头: "opening",
  开场: "opening",
  opening: "opening",
  冒頭: "opening",
  结尾: "ending",
  ending: "ending",
  結末: "ending",
  口播: "voiceover",
  旁白: "voiceover",
  voiceover: "voiceover",
  ナレーション: "voiceover",
  字幕: "subtitle",
  subtitle: "subtitle",
  台词: "dialogue",
  对白: "dialogue",
  dialogue: "dialogue",
  セリフ: "dialogue",
  画面: "visual",
  visual: "visual",
  镜头: "composition",
  镜: "composition",
  shot: "composition",
  カット: "composition",
  运镜: "camera",
  camera: "camera",
  カメラ: "camera",
  句: "line",
  line: "line",
};

function replacement(
  field: Replace["field"],
  raw: string,
  number?: number,
  find?: string,
): Replace | undefined {
  const text = raw.trim();
  const literal = text.match(/^(?:「([^」]+)」|“([^”]+)”|"([^"]+)")[。.]?$/u);
  if (
    !literal &&
    /[?？]|什么|怎么|哪种|先别|先不|不要改|别改|第.{1,4}(?:镜|句|段)|\b(?:don't|instead|what|shot \d+|then change)\b/iu.test(
      text,
    )
  )
    return;
  const value = (literal?.[1] ?? literal?.[2] ?? literal?.[3] ?? text).trim();
  if (
    !value ||
    !field ||
    (number !== undefined && (number < 1 || number > 120))
  )
    return;
  return { kind: "replace", field, number, value, ...(find ? { find } : {}) };
}

/** A single explicit edit. Quoted examples, retakes and compound requests
 * remain separate. The host resolves positions on the reviewed version. */
export function parseVideoRevision(raw: string): Replace | undefined {
  if (raw.length > 1024 || /[\r\n]/u.test(raw)) return;
  const text = raw
    .trim()
    .replace(
      /^(?:请(?:帮我)?|帮我)?(?:保留(?:最后的示意图|结尾)[，,]\s*)?(?:只改一句[，,]\s*)?(?:只把|只将|把|将|只改)?/u,
      "",
    )
    .replace(
      /[,，]\s*(?:其(?:他|余)(?:镜头)?(?:保持)?不变|keep (?:the )?rest unchanged)[。.！!]?$/iu,
      "",
    );
  const phrase = text.match(
    /^(?:「([^」]+)」|“([^”]+)”|"([^"]+)")\s*(?:改成|换成|改为|替换为)\s*(.+)$/u,
  );
  if (phrase)
    return replacement(
      "line",
      phrase[4],
      undefined,
      phrase[1] ?? phrase[2] ?? phrase[3],
    );
  const chinese = text.match(
    /^(开头|开场|结尾|第([一二三四五六七八九十]{1,3}|[1-9]\d?)个?(镜头?|句|段|条))(?:的)?(字幕|旁白|口播|对白|台词|画面|运镜)?[，,]?\s*(?:改成|改为|替换为|换成|修改为|[：:])\s*(.+)$/u,
  );
  if (chinese) {
    const [, part, n, unit, field, value] = chinese;
    const shot = unit?.startsWith("镜");
    if (
      (shot && field && field !== "画面" && field !== "运镜") ||
      (!n && field && part === "结尾")
    )
      return;
    const key = shot && field === "画面" ? "镜" : field || unit || part;
    const edit = replacement(
      targets[key],
      value,
      n ? ordinal(n) : field ? 1 : undefined,
    );
    if (edit && (unit === "段" || (!n && field))) {
      if (key === "运镜") return;
      const { number, ...rest } = edit;
      return { ...rest, row: number };
    }
    return edit;
  }
  const en = text.match(
    /^(?:please )?(?:only )?(?:change|replace|rewrite) (?:only )?(?:the )?(?:(first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth) )?(opening|ending|line|voiceover|subtitle|shot|dialogue|visual|camera)(?: ([1-9]\d?))? (?:to|with) (.+)$/iu,
  );
  if (en && !(en[1] && en[3]))
    return replacement(
      targets[en[2].toLowerCase()],
      en[4],
      en[1] || en[3] ? ordinal(en[1] ?? en[3]) : undefined,
    );
  const ja = text.match(
    /^(?:第?([1-9]\d?))?(冒頭|結末|カット|字幕|ナレーション|セリフ|カメラ)(?:目)?(?:だけ)?を(.+)に(?:変更|差し替え)(?:して|してください)?[。]?$/u,
  );
  if (ja)
    return replacement(
      targets[ja[2]],
      ja[3],
      ja[1] ? Number(ja[1]) : undefined,
    );
}

export type RevisionEvent = {
  scope: ProjectScope;
  change: Revision;
  current: () => boolean;
  done: (applied: boolean) => void;
};

export function presentVideoRevision(
  scope: ProjectScope,
  change: Revision,
  current: () => boolean = () => true,
): Promise<boolean> {
  return new Promise<boolean>((done) => {
    const request = new CustomEvent<RevisionEvent>("ofox-video-revision", {
      cancelable: true,
      detail: { scope, change, current, done },
    });
    if (window.dispatchEvent(request)) done(false);
  });
}
