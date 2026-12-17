export type MixBus = "music" | "effects" | "narration" | "original" | "master";
export type MixLevel = {
  volume: number;
  muted: boolean;
  fadeInMs: number;
  fadeOutMs: number;
};
export type MixTrack = {
  sourceId: string;
  bus: "music" | "effects" | "narration";
  offsetMs: number;
  level: MixLevel;
};
export type VideoMix = {
  original: MixLevel;
  master: MixLevel;
  tracks: MixTrack[];
};
export const defaultLevel = (volume = 100): MixLevel => ({
  volume,
  muted: false,
  fadeInMs: 0,
  fadeOutMs: 0,
});
export const defaultMix = (): VideoMix => ({
  original: defaultLevel(),
  master: defaultLevel(),
  tracks: [],
});

export type MixChange =
  | { bus: MixBus; action: "softer" | "louder" | "mute" | "unmute" }
  | { bus: MixBus; action: "set"; value: number };

const channels = [
  [
    "music",
    /背景音乐|背景音樂|音乐|音樂|配乐|配樂|音楽|bgm|(?:background )?music/iu,
  ],
  ["effects", /音效|効果音|sound effects?|sfx/iu],
  ["narration", /旁白|ナレーション|narration|voice[- ]?over/iu],
  ["original", /视频原声|原声|原音|元の音声|original (?:audio|sound)/iu],
  ["master", /全部|所有声音|全片|全体|all audio|everything/iu],
] as const;

function instruction(raw: string): MixChange | undefined {
  const text = raw
    .trim()
    .replace(/^(?:please\s+|请(?:帮我)?|帮我)/iu, "")
    .replace(/[。.！!]+$/u, "")
    .trim();
  if (/^(?:静音|全部静音|mute|mute all|ミュート)$/iu.test(text))
    return { bus: "master", action: "mute" };
  if (/^(?:取消静音|恢复声音|unmute|unmute all|ミュート解除)$/iu.test(text))
    return { bus: "master", action: "unmute" };
  const channel = channels.find(([, pattern]) => pattern.test(text));
  if (!channel) return;
  const [bus, pattern] = channel;
  // Match the entire clause. Quoted instructions, negations, questions and
  // requests to generate new media are not local gain changes.
  const cue = text
    .replace(pattern, "@")
    .toLowerCase()
    .replace(/\s+/gu, " ")
    .trim();
  // Require a direction. “调一下” specifies neither softer nor louder.
  const cn = cue
    .replaceAll(" ", "")
    .match(/^(?:把|将)?@的?(?:音量|声音)?再?(.+)$/u)?.[1];
  if (
    (cn &&
      /^(?:(?:调[小低轻]|降低|减小)(?:一?[点些]|一下)?|(?:小|低|轻|弱|安静)一?[点些])$/u.test(
        cn,
      )) ||
    /^@(?:の音量)?を?(?:もう少し|少し)?(?:小さくして|下げて)(?:ください)?$/u.test(
      cue,
    ) ||
    /^(?:(?:lower|reduce|turn down|quieten) (?:the )?@(?: volume)?|turn (?:the )?@ down)(?: a (?:bit|little))?$/u.test(
      cue,
    ) ||
    /^(?:make )?(?:the )?@ (?:a (?:bit|little) )?(?:quieter|softer)$/u.test(cue)
  )
    return { bus, action: "softer" };
  if (
    (cn &&
      /^(?:(?:调[大高响]|提高|增大)(?:一?[点些]|一下)?|[大高响]一?[点些])$/u.test(
        cn,
      )) ||
    /^@(?:の音量)?を?(?:もう少し|少し)?(?:大きくして|上げて)(?:ください)?$/u.test(
      cue,
    ) ||
    /^(?:(?:raise|increase|turn up) (?:the )?@(?: volume)?|turn (?:the )?@ up)(?: a (?:bit|little))?$/u.test(
      cue,
    ) ||
    /^(?:make )?(?:the )?@ (?:a (?:bit|little) )?louder$/u.test(cue)
  )
    return { bus, action: "louder" };
  if (
    /^(?:(?:把|将)?@静音|(?:静音|关闭)@|@をミュート(?:して)?|mute (?:the )?@)$/u.test(
      cue,
    )
  )
    return { bus, action: "mute" };
  if (
    /^(?:@取消静音|(?:恢复|打开)@|@のミュートを解除(?:して)?|unmute (?:the )?@)$/u.test(
      cue,
    )
  )
    return { bus, action: "unmute" };
  const value = cue.match(
    /^(?:(?:把|将)?@(?:的)?(?:音量)?(?:调到|设为|改成|降到)|set (?:the )?@(?: volume)? to |@(?:の音量)?を)\s*(100|[1-9]?\d)\s*[%％](?:に(?:して)?)?$/u,
  );
  if (value) return { bus, action: "set", value: Number(value[1]) };
}

export function splitMixCue(text: string) {
  if (text.length > 1024) return;
  const match = text
    .trim()
    .match(/^(?:([\s\S]+)[,，。；;、\n])?\s*([^,，。；;、\n]+[。]?)$/u);
  if (!match) return;
  const change = instruction(match[2]);
  if (change) return { change, remainder: match[1]?.trim() ?? "" };
}
