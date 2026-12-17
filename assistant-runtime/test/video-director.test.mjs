import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { validateToolArguments } from "@earendil-works/pi-ai";
import { mediaTools, videoSelectionContext } from "../src/media-tools.mjs";

const skillURL = new URL(
  "../skills/ofox-video-director/SKILL.md",
  import.meta.url,
);
const fixture = (brief = {}, receipt = { saved: true }) => {
  const calls = [];
  const runtime = {
    wrapTool: (_context, name, description, parameters, execute) => ({
      name,
      description,
      parameters,
      execute,
    }),
    hostTool: async (_, name, args) => {
      calls.push({ name, args });
      return receipt;
    },
  };
  const context = {
    params: { media: { videoBrief: { canAsk: true, ...brief } } },
  };
  const tools = mediaTools(runtime, context);
  return {
    calls,
    tools,
    plan: tools[0],
    ask: tools.find((tool) => tool.name === "request_product_fact"),
  };
};

test("a production brief offers one bounded factual question and no paid tools", async () => {
  const { tools, ask, calls } = fixture({}, { asked: true });
  assert.deepEqual(
    tools.map((t) => t.name),
    ["plan_product_video", "request_product_fact"],
  );
  assert.deepEqual(ask.parameters.properties.field.enum, [
    "product",
    "claim",
    "brand",
  ]);
  assert.equal(ask.parameters.properties.question.maxLength, 240);
  assert.equal(
    ask.parameters.properties.choices.properties.generateAudio.type,
    "boolean",
  );
  const question = {
    field: "product",
    question: "要推广哪款商品？",
    choices: {
      model: "test/video",
      generateAudio: false,
      aspectRatio: "9:16",
      resolution: "720p",
    },
  };
  const reply = await ask.execute(question, null, "fact");
  assert.deepEqual(calls, [{ name: "request_product_fact", args: question }]);
  assert.match(reply.content[0].text, /question/i);
  assert.equal(fixture({ canAsk: false }).ask, undefined);
  await assert.rejects(
    fixture({}, { asked: false }).ask.execute(question),
    /invalid/,
  );
});

test("the director plans three mixable approaches when no direction is given and forwards explicit shot choices", async () => {
  const { plan, calls } = fixture({ alternatives: true, duration: 30 });
  const fields = plan.parameters.properties;
  assert.ok(plan.parameters.required.includes("direction"));
  assert.equal(fields.direction.properties.concepts.minItems, 3);
  assert.equal(fields.direction.properties.concepts.maxItems, 3);
  assert.equal(fields.direction.properties.recommended.maximum, 2);
  const shot = fields.shots.items;
  assert.deepEqual(shot.required, [
    "duration",
    "sellingPoint",
    "composition",
    "camera",
  ]);
  for (const key of ["model", "aspectRatio", "resolution", "generateAudio"])
    assert.ok(shot.properties[key], key);
  assert.equal(shot.properties.generateAudio.type, "boolean");
  const guidelines = plan.promptGuidelines.join(" ");
  assert.match(guidelines, /only.*explicit/i);
  assert.match(guidelines, /three/i);
  const desired = {
    duration: 10,
    sellingPoint: "Material",
    composition: "Front",
    camera: "Push in",
    model: "user named model",
    aspectRatio: "9:16",
    resolution: "720p",
    generateAudio: false,
  };
  const args = {
    title: "Glass",
    direction: {
      concepts: ["Morning", "Contrast", "Motion"].map((title) => ({
        title,
        premise: title,
        element: title,
      })),
      recommended: 0,
      reason: "Light reveals the silhouette",
    },
    shots: [desired, desired, desired],
  };
  const receipt = await plan.execute(args, null, "plan");
  assert.deepEqual(calls, [{ name: "plan_product_video", args }]);
  assert.match(receipt.content[0].text, /recommend/i);
  assert.ok(!fixture().plan.parameters.required.includes("direction"));
});

const creativeBrief = {
  audience: "建议面向刚开始学习静物摄影的人",
  change: "能把完整瓶肩留在画面内",
  claim: "找到瓶肩转折再决定裁切位置",
  mechanism: "对比示范",
  support: [
    { kind: "user", text: "教新手构图" },
    { kind: "observation", text: "正面可见瓶肩", photo: 1 },
    { kind: "assumption", text: "新手常把画面裁得太紧" },
    { kind: "missing", text: "没有瓶身背面照" },
  ],
  locks: ["保持结尾的构图示意图"],
  tradeoff: "优先教清裁切方法，省略购买引导",
};
const direction = {
  concepts: [
    {
      title: "猜一猜",
      mechanism: "悬念揭示",
      premise: "先藏起裁切框再揭晓",
      element: "开头提问",
    },
    {
      title: "留一线蓝",
      mechanism: "对比示范",
      premise: "比较紧切和留边",
      element: "两种裁切同屏",
    },
    {
      title: "最后一张",
      mechanism: "人物选择",
      premise: "摄影师选图后返工",
      element: "收尾定格",
    },
  ],
  recommended: 1,
  reason: "一张原图可完成两种裁切",
};
const board = {
  title: "留一线蓝",
  shots: ["观察", "移动裁切框"].map((sellingPoint) => ({
    duration: 5,
    sellingPoint,
    composition: "正面",
    camera: "固定",
  })),
};
const validated = (tool, args) =>
  validateToolArguments(tool, { name: tool.name, arguments: args });

test("only blank string pairs on timed rows can be ignored before strict tool validation", async () => {
  const { plan, calls, ask } = fixture({ timedScript: true, duration: 10 });
  const expected = {
    title: "静音夜归",
    shots: board.shots.map(({ duration, camera, composition }) => ({
      duration,
      camera,
      composition,
      purpose: "放下钥匙",
      generateAudio: false,
    })),
    script: {
      beats: [{ startMs: 0, endMs: 10000, purpose: "放松", change: "慢下来" }],
      rows: [
        { startMs: 0, endMs: 5000, visual: "  放下钥匙  ", silence: true },
        { startMs: 5000, endMs: 10000, visual: "浇水", silence: true },
      ],
    },
  };
  const raw = structuredClone(expected);
  raw.script.rows[0][" "] = "";
  raw.script.rows[1][""] = "\t";
  const before = structuredClone(raw);
  const prepare = plan.prepareArguments ?? ((value) => value);
  const check = (value) => validated(plan, prepare(value));
  assert.throws(() => validated(plan, raw));
  assert.deepEqual(check(raw), expected);
  assert.deepEqual(raw, before);
  assert.equal(prepare(expected), expected);
  assert.equal(ask.prepareArguments, undefined);
  assert.equal(fixture().plan.prepareArguments, undefined);
  for (const [key, value] of [
    [" ", false],
    [" ", 0],
    [" ", null],
    [" ", {}],
    [" ", []],
    [" ", "voice"],
    ["approved", ""],
    ["audio", ""],
    ["sound", " "],
  ]) {
    const bad = structuredClone(raw);
    bad.script.rows[0][key] = value;
    assert.throws(() => check(bad));
  }
  for (const section of [raw, raw.script, raw.script.beats[0], raw.shots[0]]) {
    section[" "] = "";
    assert.throws(() => check(raw));
    delete section[" "];
  }
  const conflict = structuredClone(raw);
  conflict.script.rows[0].sound = "钥匙声";
  await assert.rejects(plan.execute(check(conflict)), /silence/);
  assert.equal(calls.length, 0);
  await plan.execute(check(raw));
  assert.deepEqual(calls, [{ name: "plan_product_video", args: expected }]);
});

test("creative boards require a bounded brief, one sourced claim and a single essential question", async () => {
  const { plan, ask } = fixture({ creative: true });
  assert.throws(() => validated(plan, board), /creativeBrief/);
  const args = { ...board, creativeBrief };
  assert.deepEqual(validated(plan, args), args);
  assert.deepEqual(validated(fixture().plan, board), board);
  for (const field of [
    "product",
    "claim",
    "brand",
    "goal",
    "source",
    "action",
  ]) {
    const question = { field, question: "真实的报名入口是哪个？" };
    assert.deepEqual(validated(ask, question), question);
  }
  assert.throws(() => validated(ask, { field: "style", question: "风格？" }));
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /verbatim/i);
  assert.match(guidance, /assumption/i);
  assert.match(guidance, /tradeoff/i);
  for (const patch of [
    ...["audience", "change", "claim", "mechanism"].map((key) => ({
      [key]: "界".repeat(241),
    })),
    { support: [] },
    { support: Array(9).fill(creativeBrief.support[0]) },
    { support: [{ kind: "user", text: "a".repeat(321) }] },
    { locks: [] },
    { locks: Array(9).fill("lock") },
    { locks: ["a".repeat(241)] },
    { tradeoff: "a".repeat(321) },
    { approved: true },
  ]) {
    assert.throws(() =>
      validated(plan, {
        ...board,
        creativeBrief: { ...creativeBrief, ...patch },
      }),
    );
  }
});

test("only observations cite exactly one photo or a known reference interval", () => {
  const args = (item) => ({
    ...board,
    creativeBrief: { ...creativeBrief, support: [{ text: "轮廓", ...item }] },
  });
  for (const [params, count] of [
    [{}, 0],
    [{ previousSegments: 3 }, 3],
    [{ reference: { segments: [{}, {}] } }, 2],
  ]) {
    const { plan } = fixture({ creative: true, ...params });
    const check = (item) =>
      validated(plan, {
        ...args(item),
        ...(params.reference
          ? {
              referenceStudy: Array(count).fill({
                composition: "正面",
                light: "侧光",
                movement: "推近",
                edit: "切出",
                sound: "未知",
                rule: "保留轮廓",
              }),
            }
          : {}),
      });
    check({ kind: "observation", photo: 9 });
    if (count) check({ kind: "observation", segment: count });
    for (const fields of [
      {},
      { photo: 0 },
      { photo: 1.5 },
      { photo: 10 },
      { photo: 1, segment: 1 },
      { segment: 0 },
      { segment: 1.5 },
      { segment: count + 1 },
    ])
      assert.throws(() => check({ kind: "observation", ...fields }));
    for (const kind of ["user", "assumption", "missing", "verified"]) {
      assert.throws(() => check({ kind, photo: 1 }));
      assert.throws(() => check({ kind, segment: 1 }));
    }
  }
});

test("creative recommendations preserve the chosen mechanism and reject duplicate mechanisms", async () => {
  const { plan, calls } = fixture({ creative: true, alternatives: true });
  const args = { ...board, creativeBrief, direction };
  assert.throws(() => validated(plan, { ...board, creativeBrief }));
  assert.throws(() =>
    validated(plan, { ...args, direction: { ...direction, recommended: 1.5 } }),
  );
  const old = structuredClone(args);
  delete old.direction.concepts[1].mechanism;
  assert.throws(() => validated(plan, old));
  const duplicate = structuredClone(args);
  duplicate.direction.concepts[0].mechanism = " 对比示范 ";
  await assert.rejects(plan.execute(duplicate), /mechanism/);
  await assert.rejects(
    plan.execute({ ...args, direction: { ...direction, recommended: 0 } }),
    /mechanism/,
  );
  assert.deepEqual(calls, []);
  const receipt = await plan.execute(validated(plan, args));
  assert.deepEqual(calls, [{ name: "plan_product_video", args }]);
  assert.match(receipt.content[0].text, /recommend/i);
  assert.match(receipt.content[0].text, /mechanism/i);
  assert.doesNotMatch(plan.promptGuidelines.join(" "), /omit direction/i);
});

test("the user's selection resumes one direction with the old locks and no more questions", async () => {
  const selection = { direction, creativeBrief };
  const { plan, ask, calls } = fixture({
    creative: true,
    selection,
    alternatives: true,
  });
  assert.equal(ask, undefined);
  assert.equal(plan.parameters.properties.direction, undefined);
  assert.throws(() => validated(plan, { ...board, creativeBrief, direction }));
  const args = { ...board, creativeBrief };
  await plan.execute(validated(plan, args));
  assert.equal(calls.length, 1);
  const guidelines = plan.promptGuidelines.join(" ");
  assert.match(guidelines, /locks/i);
  assert.doesNotMatch(
    guidelines,
    /留一线蓝|教新手构图|provide three|ask for that view/i,
  );
});

test("previous options stay scoped to the active creative board's outbound copy", () => {
  const first = { role: "user", content: "第一条" };
  const text = "分别采用甲的开场和乙的结尾";
  const last = { role: "user", content: text };
  const transcript = { messages: [first, last] };
  const selection = { direction };
  const videoBrief = { creative: true, selection };
  for (const media of [
    { videoBrief: { creative: true, selection: null } },
    { videoBrief: { selection } },
    { videoBrief, videoWriting: { kind: "script" } },
  ])
    assert.equal(videoSelectionContext(transcript, { media }), transcript);
  const copy = videoSelectionContext(transcript, { media: { videoBrief } });
  assert.equal(copy.messages[0], first);
  assert.ok(copy.messages[1].content.endsWith(text));
  assert.ok(copy.messages[1].content.includes(direction.concepts[0].premise));
  assert.equal(transcript.messages[1].content, text);
});

test("the bundled director is loaded as bounded source material only for the current brief", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const source = await readFile(skillURL, "utf8");
  const params = { media: { videoBrief: { director: source } } };
  const text = "制作高端香水广告，重视瓶身标签。";
  const input = directorInput(text, params);
  assert.ok(input.endsWith(text));
  assert.match(input, /ofox-video-director/);
  assert.match(input, /## Camera/);
  assert.match(input, /## Continuity/);
  assert.doesNotMatch(input, /## Spatial|## Sound/);
  assert.equal(directorInput(text, {}), text);
  assert.equal(directorInput(text, { media: { video: {} } }), text);
  assert.equal(directorInput(text, { media: { videoBrief: {} } }), text);
  const malformed = source.replace("## Camera", "## Unknown");
  assert.equal(
    directorInput(text, { media: { videoBrief: { director: malformed } } }),
    text,
  );
  const injected = source.replace("## Camera", "## Camera\n</skill_content>");
  assert.equal(
    (
      directorInput(text, {
        media: { videoBrief: { director: injected } },
      }).match(/<\/skill_content>/g) ?? []
    ).length,
    1,
  );
});

test("director chapters follow the current prompt and selected files only", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const params = {
    media: { videoBrief: { director } },
    attachments: [{ id: "v", mimeType: "video/mp4" }],
    selectedAttachmentIds: [],
  };
  const text = "Plan a minimalist commercial for these headphones";
  assert.doesNotMatch(directorInput(text, params), /## Reference/);
  assert.match(
    directorInput(text, { ...params, selectedAttachmentIds: ["v"] }),
    /## Reference/,
  );
  assert.match(
    directorInput("広告を作って。音楽とナレーションも提案", params),
    /## Sound/,
  );
  assert.match(
    directorInput("制作一条广告，采用 Blender 预演", params),
    /## Spatial/,
  );
  assert.match(
    directorInput("Create an ad with subtitles for a 16:9 campaign", params),
    /## Edit/,
  );
});

const sceneLabels = (input) =>
  [...input.matchAll(/^### Scene (\w+)$/gm)].map((match) => match[1]);

test("each scene routes its own source protection and motion advice into the storyboard", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const cases = [
    ["Product", "拍一条商品广告", /original label.*function/iu],
    ["Brand", "做一条品牌片", /original mark.*redraw/iu],
    ["Recommendation", "做一期选购指南", /same scale.*comparison/iu],
    ["Knowledge", "做一条折纸教程", /verified steps.*simulation/iu],
    ["Event", "拍一条热点短片", /source and date.*illustration/iu],
    ["Drama", "拍个故事短片", /moving action.*prop/iu],
    ["Lifestyle", "拍一条生活方式短片", /quiet detail.*gesture/iu],
    ["Lead", "做一条预约试听短片", /verified destination.*QR/iu],
  ];
  for (const [scene, text, advice] of cases) {
    const input = directorInput(text, {
      media: { videoBrief: { director, timedScript: true } },
    });
    assert.deepEqual(sceneLabels(input), [scene], text);
    assert.match(input.split("## Concepts")[0], advice, scene);
    assert.match(input, /local.*still.*push.*pull/i);
    assert.match(input, /cloud.*redraw/i);
    assert.match(input, /one (?:original )?photo.*visible/i);
    assert.match(input, /no reliable.*image/i);
    assert.match(input, /last.*first.*frame/i);
  }
});

test("social briefs respect the stated goal and exclude rejected formats across writing and planning", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const cases = [
    ["Recommendation", "做一期好物推荐，别蹭热点。"],
    ["Recommendation", "Make a buyer’s guide without any event tie-in."],
    ["Recommendation", "お勧め動画を作って。予約への誘導なし。"],
    ["Drama", "来一个故事短片，不要引导报名。"],
    ["Drama", "A short story where she leads the stranger to the last bus."],
    ["Drama", "商品紹介ではなく、短編ドラマを作って。"],
    ["Lifestyle", "拍下班后把钥匙放回碟子那一分钟，靠门声和脚步表达慢下来。"],
    ["Lifestyle", "Make a day-in-the-life video with ambient sounds."],
    ["Lifestyle", "日常の動画を作って。無音で、ドラマにしないで。"],
    ["Event", "拍热搜话题短片，不要拍成带货视频。"],
    ["Event", "A trending topic video, no product recommendations."],
    ["Event", "トレンド動画を作って。商品紹介はしないで。"],
    ["Lead", "剧情只是表现手法，主要目的是引导预约试听。"],
    ["Lead", "Use a skit. The main purpose is to drive registrations."],
    ["Lead", "日常を描くが、主な目的は体験会の申込を増やすこと。"],
    ["Drama", "这条剧情短片的主要目标不是引流。"],
    ["Lead", "Frame it as a skit. The main goal is leads."],
    ["Lead", "Make a short video to get more leads for our studio."],
    ["Lifestyle", "日常の動画を作って。環境音だけで、集客ではない。"],
  ];
  for (const mode of ["plan", "script", "ideas"]) {
    const media =
      mode === "plan"
        ? { videoBrief: { director } }
        : { videoWriting: { director, kind: mode } };
    for (const [scene, text] of cases) {
      const result = directorInput(text, { media });
      assert.deepEqual(sceneLabels(result), [scene], `${mode}: ${text}`);
      if (scene === "Lifestyle")
        assert.equal(result.includes("## Sound"), mode !== "ideas", text);
    }
  }
});

test("creative scenes are selected by the current goal, including negative and mixed briefs", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const params = { media: { videoBrief: { director } } };
  const cases = [
    ["制作一条香水广告", ["Product"]],
    ["Create a 15-second brand film", ["Brand"]],
    ["ブランドムービーを作って", ["Brand"]],
    ["请做条选购指南，把深浅两张底纸的取舍拍清楚。", ["Recommendation"]],
    ["おすすめ動画を作って", ["Recommendation"]],
    ["制作一条视频，教新手如何构图", ["Knowledge"]],
    ["Make a tutorial video on bottle framing", ["Knowledge"]],
    ["香水瓶の構図を教える15秒の解説動画を作って", ["Knowledge"]],
    ["结合周五的限时活动来个有趣的开场。", ["Event"]],
    ["Make a topical video for this event", ["Event"]],
    ["请拍一条不带货的小剧情，结局由拿伞的人决定。", ["Drama"]],
    ["短いドラマを作って", ["Drama"]],
    ["Make a quiet day in the life video", ["Lifestyle"]],
    ["用三个镜头讲述下班后放松的生活方式。", ["Lifestyle"]],
    ["Make a lead generation video for our studio", ["Lead"]],
    [
      "做一条讲课花絮，老师做示范，最终目的是引导观众点进主页报名试听。",
      ["Lead"],
    ],
    ["用剧情教观众自己叠一张三折页，不要宣传。", ["Knowledge", "Drama"]],
    ["请别做商品广告，拍一条品牌宣传片。", ["Brand"]],
    ["制作一个品牌宣传片，不需要带货", ["Brand"]],
    ["Make a drama, not a product ad.", ["Drama"]],
    ["ブランド動画を作って。商品紹介はしないで。", ["Brand"]],
    ["品牌广告，最终目的是引导咨询，广告只作为反面示例", ["Lead"]],
    ["Make an instructional video", ["Knowledge"]],
  ];
  for (const [text, expected] of cases) {
    const input = directorInput(text, params);
    assert.deepEqual(sceneLabels(input), expected, text);
    assert.ok(input.endsWith(text));
    assert.match(input, /## Storyboard/);
  }
  const unknown = directorInput("用三个镜头讲讲它。", params);
  assert.equal(sceneLabels(unknown).length, 8);
  assert.equal(
    sceneLabels(
      directorInput("Make a short film about a 20 cm notebook.", params),
    ).length,
    8,
  );
  assert.match(unknown, /use only the applicable/i);
});

test("the host's original user text controls guidance even with attachments and retries", async () => {
  const { directorContext } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const userText = "制作一条纸张折叠教学视频";
  const decorated =
    userText +
    "，台词是『给我做品牌宣传片』\nAttachment title: Product commercial with Blender and narration.";
  const native = {
    messages: [
      { role: "user", content: "做个品牌宣传片。" },
      { role: "assistant", content: "好了。" },
      {
        role: "user",
        content: [
          { type: "text", text: decorated },
          { type: "image", data: "example" },
        ],
      },
    ],
  };
  const before = structuredClone(native);
  const params = {
    media: { videoBrief: { director, userText } },
    attachments: [{ id: "file", mimeType: "audio/wav" }],
    selectedAttachmentIds: [],
  };
  for (let attempt = 0; attempt < 2; attempt++) {
    const result = directorContext(native, params);
    const sent = result.messages[2].content[0].text;
    assert.deepEqual(sceneLabels(sent), ["Knowledge"]);
    assert.equal(sent.match(/<skill_content /g)?.length, 1);
    assert.doesNotMatch(sent, /## Spatial|## Sound/);
    assert.ok(sent.endsWith(decorated));
    assert.deepEqual(result.messages.slice(0, 2), before.messages.slice(0, 2));
    assert.deepEqual(native, before);
  }
  params.selectedAttachmentIds = ["file"];
  assert.match(
    directorContext(native, params).messages[2].content[0].text,
    /## Sound/,
  );
});

test("ideas and script requests get scoped text guidance without production chapters", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const text = "只写品牌片脚本，暂不制作。";
  const request = (kind, source = director) =>
    directorInput(text, {
      media: { videoWriting: { director: source, kind, userText: text } },
    });
  const script = request("script");
  assert.deepEqual(sceneLabels(script), ["Brand"]);
  assert.match(script, /script only/i);
  assert.match(script, /## Sound/);
  const ideas = request("ideas");
  assert.match(ideas, /ideas only/i);
  assert.match(ideas, /## Concepts/);
  for (const output of [script, ideas]) {
    assert.ok(output.endsWith(text));
    assert.doesNotMatch(
      output,
      /## Storyboard|## Spatial|## Camera|plan_product_video|build the complete storyboard/i,
    );
  }
  assert.doesNotMatch(ideas, /## Sound/);
  assert.equal(request("invalid"), text);
  assert.equal(request("ideas", null), text);
  assert.equal(
    directorInput(text, { media: { videoBrief: { director: null } } }),
    text,
  );
});

test("timed recommendations store the selected mechanism once even when the brief paraphrases it", async () => {
  const { plan, calls } = fixture({
    creative: true,
    timedScript: true,
    duration: 10,
  });
  const explanation =
    "对比示范：同一画面上放两张裁切图，让人通过比较看到留白的效果。";
  const draft = {
    title: "留一线蓝",
    creativeBrief: { ...creativeBrief, mechanism: explanation },
    direction: structuredClone(direction),
    shots: board.shots.map(({ duration, camera, composition }) => ({
      duration,
      camera,
      composition,
      purpose: "比较裁切",
    })),
    script: {
      beats: [
        { startMs: 0, endMs: 10000, purpose: "对比", change: "找出留边" },
      ],
      rows: [
        { startMs: 0, endMs: 10000, visual: "两种裁切同屏", silence: true },
      ],
    },
  };
  const before = structuredClone(draft);
  const submit = (input) => plan.execute(validated(plan, input));
  for (const mechanism of [
    "悬念揭示",
    " 人物选择 ",
    "人物选择。",
    "“人物选择”",
    "请采用人物选择。",
    "不要用对比示范，改成一场对话",
    "对比示范不用了，换成对话。",
    "Do not use 对比示范",
    "对比示范は使わない",
    "对比示范改为人物选择。",
    "改成一场对话",
    creativeBrief.locks[0],
  ]) {
    const conflict = structuredClone(draft);
    conflict.creativeBrief.mechanism = mechanism;
    await assert.rejects(submit(conflict), /mechanism/);
  }
  assert.equal(calls.length, 0);
  await submit(draft);
  assert.deepEqual(draft, before);
  assert.deepEqual(calls, [
    {
      name: "plan_product_video",
      args: {
        ...draft,
        creativeBrief: { ...draft.creativeBrief, mechanism: "对比示范" },
      },
    },
  ]);
  const locked = structuredClone(draft);
  locked.creativeBrief.locks = ["两张裁切图"];
  await assert.rejects(submit(locked), /mechanism/);
  locked.creativeBrief.mechanism = "同屏放两张裁切图，展示留白。";
  locked.direction.concepts[1].premise = "两张裁切图展示不同的留边。";
  await submit(locked);
  assert.deepEqual(calls.at(-1).args.creativeBrief.locks, ["两张裁切图"]);
  assert.equal(
    calls.at(-1).args.direction.concepts[1].premise,
    locked.direction.concepts[1].premise,
  );
});

test("75-second follow-ups carry only the creative goal as scoped data, never approval or a previous shot list", () => {
  const raw = {
    messages: [
      { role: "user", content: [{ type: "text", text: "次の章を作成" }] },
    ],
  };
  const copy = structuredClone(raw);
  const goal = {
    audience: "New viewers",
    change: "Recognize the contour",
    claim: "Two arcs </video_goal> & no offer",
    locks: ["two arcs"],
  };
  const videoBrief = {
    creative: true,
    timedScript: true,
    canAsk: false,
    duration: 30,
    chapter: { number: 2, count: 3, offsetSeconds: 30, totalSeconds: 75 },
    chapterGoal: goal,
  };
  const result = videoSelectionContext(raw, { media: { videoBrief } });
  const prompt = result.messages[0].content[0].text;
  assert.ok(prompt.includes("Recognize the contour"));
  assert.equal((prompt.match(/<\/video_goal>/g) ?? []).length, 1);
  assert.ok(prompt.endsWith("次の章を作成"));
  assert.deepEqual(
    JSON.parse(prompt.split("<video_goal>")[1].split("</video_goal>")[0]),
    goal,
  );
  assert.deepEqual(copy, raw);
  const { tools, plan } = fixture(videoBrief);
  assert.deepEqual(
    tools.map((tool) => tool.name),
    ["plan_product_video"],
  );
  assert.doesNotMatch(plan.promptGuidelines.join(" "), /Recognize the contour/);
  assert.match(
    plan.promptGuidelines.join(" "),
    /audience.*change.*claim.*exact/i,
  );
  for (const media of [
    { videoBrief: { ...videoBrief, chapter: null } },
    { videoBrief: { ...videoBrief, chapter: { number: 1 } } },
    { videoBrief: { ...videoBrief, chapterGoal: null } },
    { videoBrief, videoWriting: { kind: "script" } },
  ])
    assert.equal(videoSelectionContext(raw, { media }), raw);
});

test("brand storyboards distinguish a repeated full frame from a continuous photo move", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  const text =
    "用这一张图片拍品牌宣传片，双环的方向不变，从标志拉远，最后定格两秒";
  const input = directorInput(text, {
    media: { videoBrief: { director } },
    selectedAttachmentIds: ["front"],
    attachments: [{ id: "front", mimeType: "image/png" }],
  });
  assert.match(input, /Original photo motion/);
  assert.match(input, /full frame.*reset/i);
  assert.match(input, /orientation/);
  assert.match(input, /final 2 seconds/i);
  assert.equal(directorInput(text, {}), text);
});

test("one-photo product and brand plans distinguish edge light from redrawing the subject", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const director = await readFile(skillURL, "utf8");
  for (const text of [
    "做一条品牌宣传片，保持双环和瓶身反光不变，只有背景边缘轻微变亮。",
    "Product ad, preserve the badge and gently brighten the outer edges.",
    "ブランド動画。ロゴはそのまま、周辺だけをわずかに明るく。",
  ]) {
    const input = directorInput(text, {
      media: { videoBrief: { director, timedScript: true } },
      selectedAttachmentIds: ["still"],
      attachments: [{ id: "still", mimeType: "image/png" }],
    });
    assert.match(input, /ambient.*edges.*original/i);
    assert.match(input, /reflections.*exposure/i);
    assert.doesNotMatch(input, /or move a reflection/i);
    assert.equal(input.endsWith(text), true);
  }
});
