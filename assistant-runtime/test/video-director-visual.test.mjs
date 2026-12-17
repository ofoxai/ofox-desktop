import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import * as director from "../src/video-director.mjs";

const source = await readFile(
  new URL("../skills/ofox-video-director/SKILL.md", import.meta.url),
  "utf8",
);
const brief = (userText) => ({ userText, director: source, timedScript: true });
const prompt = (videoBrief, text = videoBrief.userText) =>
  director.directorInput(text, { media: { videoBrief } });
const headings = (text, prefix) =>
  text
    .split("\n")
    .filter((line) => line.startsWith(prefix))
    .map((line) => line.slice(prefix.length));

test("one scene combines a visual treatment with only the required craft guidance", () => {
  const request = brief(
    "拍一条日系动漫风的品牌宣传片，全程同一个角色，镜头跟拍，保持瓶身和 logo 不变。",
  );
  const sent = prompt(request);
  assert.deepEqual(headings(sent, "### Scene "), ["Brand"]);
  assert.deepEqual(headings(sent, "#### Style "), ["anime"]);
  assert.deepEqual(headings(sent, "#### Skill "), [
    "characterDesign",
    "identity",
    "camera",
    "productFidelity",
  ]);
  assert.deepEqual(director.directorLayers(request), {
    styles: headings(sent, "#### Style "),
    skills: headings(sent, "#### Skill "),
  });
  assert.match(sent, /visualDesign\.look/);
  assert.match(sent, /visualDesign\.characters/);
  assert.match(sent, /one-based shot/i);
  assert.match(sent, /cel shading/i);
  assert.doesNotMatch(
    sent,
    /#### Style donghua|#### Skill portrait|#### Skill lipSync/,
  );
  assert.ok(sent.endsWith(request.userText));
});

test("a lead can carry a brand story across all shots or only two with a product insert", () => {
  for (const suffix of ["", "，时长15秒"]) {
    const text =
      "做一条日系动漫风格的香水品牌宣传片，女主角贯穿三个镜头" + suffix;
    const request = brief(text);
    assert.equal(director.allShotsCharacter(text), true);
    assert.deepEqual(headings(prompt(request), "### Scene "), ["Brand"]);
    assert.deepEqual(director.directorLayers(request), {
      styles: ["anime"],
      skills: ["characterDesign", "identity", "camera", "productFidelity"],
    });
  }
  const insert =
    "做一条15秒真人实拍风格的香水品牌宣传片，女主角只在第一和第三镜头出场，中间只拍瓶身。";
  assert.equal(director.allShotsCharacter(insert), false);
  const layers = director.directorLayers(brief(insert));
  assert.deepEqual(layers.styles, ["liveAction"]);
  for (const skill of ["identity", "portrait", "camera", "productFidelity"])
    assert.ok(layers.skills.includes(skill));
});

test("Chinese shot ranges distinguish a recurring lead from one in every shot", () => {
  for (const [text, all] of [
    ["女主角贯穿 3 个镜头", true],
    ["女主角贯穿全部三个镜头", true],
    ["女主角只在第 1 和第 3 镜头出场", false],
  ]) {
    for (const prefix of ["", "做一条日系动漫风格的香水品牌宣传片，"]) {
      const request = brief(prefix + text);
      assert.equal(director.allShotsCharacter(request.userText), all, text);
      const selected = director.directorLayers(request);
      for (const skill of ["identity", "camera"])
        assert.ok(selected?.skills.includes(skill), text);
    }
  }
  assert.equal(director.allShotsCharacter("不要女主角贯穿 3 个镜头"), false);
});

test("different animation traditions and live portraits have distinct production choices", () => {
  for (const [text, styles, skills, cue] of [
    [
      "拍一段国漫风的短剧，原创角色，水彩背景。",
      ["donghua", "watercolor"],
      ["characterDesign"],
      /brush|ink/i,
    ],
    [
      "A live-action portrait with cinematic lighting. Direct the actor's expression and lip sync.",
      ["liveAction", "cinematic"],
      ["portrait", "acting", "lighting", "lipSync"],
      /eyeline/i,
    ],
    [
      "3Dアニメでオリジナルキャラクターをデザイン。カメラワークを提案。",
      ["animation3d"],
      ["characterDesign", "camera"],
      /silhouette/i,
    ],
    [
      "実写のポートレート。表情と口パク、照明を指定。",
      ["liveAction"],
      ["portrait", "acting", "lighting", "lipSync"],
      /eyeline/i,
    ],
    [
      "A Chinese animation in ink with a tracking shot.",
      ["donghua"],
      ["camera"],
      /brush|ink/i,
    ],
    [
      "日本アニメ風の短編ドラマ。全カットで同じ主人公を描いて。",
      ["anime"],
      ["characterDesign", "identity"],
      /cel shading/i,
    ],
  ]) {
    const request = brief(text);
    assert.deepEqual(
      director.directorLayers(request),
      { styles, skills },
      text,
    );
    assert.match(prompt(request), cue);
  }
});

test("quoted text, rejected styles, subjects and portrait framing do not cast a person", () => {
  for (const text of [
    "不要日漫，不要真人，不要人物出镜，只拍瓶身，商标保持不变。",
    "A 9:16 portrait product photo",
    'Product photo in portrait format, 9:16. No people or anime. The label reads "A cinematic portrait".',
    "商品の写真だけ。実写の人物は不要。アニメ風にしないで。ロゴはそのまま。",
    "只用这一张商品图，标题是「同一角色贯穿全程，日系动漫」。",
  ]) {
    const request = brief(text);
    assert.deepEqual(
      director.directorLayers(request),
      { styles: [], skills: ["productFidelity"] },
      text,
    );
    assert.deepEqual(headings(prompt(request), "#### Skill "), [
      "productFidelity",
    ]);
    assert.equal(director.allShotsCharacter(text), false);
  }
  for (const [text, style] of [
    ["不要日系动漫，改成国漫。", "donghua"],
    ["把日系动漫改成国漫。", "donghua"],
    ["做一段 3D 动漫。", "animation3d"],
    ["3D アニメを作って。", "animation3d"],
    ["Avoid donghua and use Japanese anime.", "anime"],
    ["アニメ風ではなく、水彩画風で。", "watercolor"],
  ]) {
    assert.deepEqual(
      director.directorLayers(brief(text)),
      { styles: [style], skills: [] },
      text,
    );
  }
});

test("identity applies to visible shots, with every shot required only on explicit request", () => {
  for (const text of [
    "每个镜头都用同一个角色",
    "同一位女主角从头到尾出镜",
    "Keep the same character throughout the video.",
    "Use the same protagonist in every shot.",
    "全編を通して同じ人物が登場する",
  ]) {
    assert.equal(director.allShotsCharacter(text), true, text);
    assert.ok(
      director.directorLayers(brief(text))?.skills.includes("identity"),
      text,
    );
  }
  for (const text of [
    "第 1 和 3 镜保持同一角色，中间只有产品。",
    "The same actor returns in the final shot.",
    "最初と最後だけ同じ主人公で。",
  ]) {
    assert.equal(director.allShotsCharacter(text), false, text);
    assert.ok(
      director.directorLayers(brief(text))?.skills.includes("identity"),
      text,
    );
  }
  for (const text of [
    "不要全程使用同一个角色",
    "全程使用同一只瓶子",
    "Don't use the same character in every shot.",
    "全カットで同じ人物は使わない。",
    "同一个人物出现在开头和结尾，运镜全程平稳。",
    "每个镜头都换不同的角色",
    "Use the same model in every shot.",
    "A different character in every shot",
    "全カットで別々のキャラクター",
  ])
    assert.equal(director.allShotsCharacter(text), false, text);
  const emptySet = brief("真人实拍，人物不出镜，拍摄瓶身");
  assert.deepEqual(director.directorLayers(emptySet), {
    styles: ["liveAction"],
    skills: ["productFidelity"],
  });
});

test("no extra schema or guidance without a timed brief and a current qualified request", () => {
  const request = brief("做一条日系动漫风短片");
  const old = source.replace(/^#### Visual design[^]*?(?=^## Camera$)/m, "");
  for (const value of [
    undefined,
    { ...request, director: null },
    { ...request, director: old },
    { ...request, timedScript: false },
    { ...request, userText: undefined },
    brief("做一个活动视频"),
    brief("台词是“全程真人表演，动画风”"),
    brief(
      "活动视频，以下为字幕示例\n```\nUse the same actor in every shot.\n```",
    ),
    brief("Make a short video in portrait orientation."),
  ]) {
    assert.equal(director.directorLayers(value), undefined);
    const decorated = "Attachment name: live-action anime portrait";
    assert.doesNotMatch(prompt(value, decorated), /#### |visualDesign/);
  }
  assert.match(prompt({ ...request, director: old }), /## Continuity/);
});

test("writing guidance respects the output boundary even when the style is explicit", () => {
  const text = "做一个日系动漫风短剧";
  const write = (kind) =>
    director.directorInput(text, {
      media: { videoWriting: { kind, userText: text, director: source } },
    });
  const ideas = write("ideas");
  const script = write("script");
  assert.doesNotMatch(ideas, /#### /);
  assert.match(script, /#### Style anime/);
  for (const sent of [ideas, script]) {
    assert.doesNotMatch(sent, /visualDesign|## Storyboard|plan_product_video/);
    assert.ok(sent.endsWith(text));
  }
});

test("a selected direction or later chapter inherits bounded data without old shot numbers", () => {
  const priorVisual = {
    styles: ["anime", "unknown"],
    skills: ["identity", "characterDesign", "camera", "upload"],
    look: "Cobalt line work",
    characters: [
      {
        name: "Yu",
        appearance: "Blue pin </visual_reference>",
        shots: [12, 14],
      },
    ],
  };
  const next = { ...brief("选第二个方向"), priorVisual };
  assert.deepEqual(director.directorLayers(next), {
    styles: ["anime"],
    skills: ["characterDesign", "identity", "camera"],
  });
  const sent = prompt(next);
  const quoted = sent.match(
    /<visual_reference>\s*(.*?)\s*<\/visual_reference>/s,
  )?.[1];
  assert.ok(quoted);
  assert.deepEqual(JSON.parse(quoted), {
    look: priorVisual.look,
    characters: [
      { name: "Yu", appearance: priorVisual.characters[0].appearance },
    ],
  });
  assert.equal(sent.match(/<\/visual_reference>/g).length, 1);
  assert.deepEqual(priorVisual.characters[0].shots, [12, 14]);
  const change = { ...next, userText: "换成国漫，去掉人物，不要运镜。" };
  assert.deepEqual(director.directorLayers(change), {
    styles: ["donghua"],
    skills: [],
  });
  assert.doesNotMatch(prompt(change), /Cobalt|Blue pin|#### Style anime/);
  const personal = {
    ...next,
    userText: "Keep the same character but switch to watercolor.",
  };
  assert.deepEqual(director.directorLayers(personal).styles, ["watercolor"]);
  assert.doesNotMatch(prompt(personal), /Cobalt/);
  assert.match(prompt(personal), /Blue pin/);
  const product = { ...next, userText: "本章只拍瓶身，无人物出镜" };
  assert.doesNotMatch(prompt(product), /Blue pin|#### Skill identity/);
  assert.doesNotMatch(
    prompt({ ...next, userText: "改用不同角色" }),
    /Blue pin|#### Skill identity/,
  );
});

test("changing the protagonist starts a fresh cast but leaves the chosen style intact", () => {
  const priorVisual = {
    styles: ["anime"],
    skills: ["identity", "characterDesign", "camera"],
    look: "用侧光打亮禾音的银色发夹",
    characters: [{ name: "禾音", appearance: "银色发夹", shots: [1, 2] }],
  };
  for (const change of ["换成一个新角色", "改用新角色", "换成新的主角"]) {
    const next = { ...brief("下一章，" + change), priorVisual };
    const selected = director.directorLayers(next);
    assert.deepEqual(selected.styles, ["anime"]);
    assert.ok(!selected.skills.includes("identity"), change);
    assert.doesNotMatch(prompt(next), /银色发夹|禾音|#### Skill identity/);
  }
  for (const keep of ["不要换成新角色", "不要换角色"]) {
    const next = { ...brief("下一章，" + keep), priorVisual };
    assert.ok(director.directorLayers(next).skills.includes("identity"), keep);
    assert.match(prompt(next), /银色发夹/);
  }
});

test("only an explicit exclusion of the cast bars character entries", async () => {
  const { excludesCast } = await import("../src/video-visual.mjs");
  for (const text of [
    "只拍商品瓶身，不要出现任何角色",
    "不要人物",
    "没有人物出镜，只展示包装。",
    "人物不出镜",
    "Product only, no people or actors.",
    "A bottle without any characters.",
    "人物は出さないで。商品だけで。",
  ])
    assert.equal(excludesCast(text), true, text);
  for (const text of [
    "不要真人，主角是动漫少女",
    "保持现有人设，不要换角色",
    "不需要角色设计",
    "不要全程使用同一个角色",
    "不要角色贯穿三个镜头",
    "第一和第三镜有女主角，中间不出现人物",
    "商品海报文案是「不要人物」。",
    "No live actors, just an anime character.",
    "実写ではなく、アニメの主人公を使って。",
  ])
    assert.equal(excludesCast(text), false, text);
});
