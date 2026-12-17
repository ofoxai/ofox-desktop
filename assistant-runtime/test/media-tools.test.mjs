import test from "node:test";
import assert from "node:assert/strict";
import { validateToolArguments } from "@earendil-works/pi-ai";
import { mediaTools } from "../src/media-tools.mjs";

const MEDIA = {
  image: {
    model: "openai/gpt-image-2",
    models: ["openai/gpt-image-2", "google/gemini-3-pro-image"],
    sizes: ["1024x1024", "1536x1024"],
    qualities: ["low", "high"],
    edits: true,
    several: true,
    maxImages: 4,
  },
  video: {
    model: "bytedance/seedance-2.5",
    models: ["bytedance/seedance-2.5"],
    modes: ["t2v", "i2v", "v2v"],
    resolutions: ["480p", "720p"],
    aspectRatios: ["16:9", "9:16"],
    minDuration: 4,
    maxDuration: 30,
    audio: true,
  },
  speech: {
    model: "elevenlabs/eleven_v4",
    models: ["elevenlabs/eleven_v4"],
    voices: ["21m00Tcm4TlvDq8ikWAM"],
    style: false,
  },
  hints: [],
};

function fixture(media = MEDIA, reply = () => ({ status: "completed" })) {
  const calls = [];
  const runtime = {
    hostTool: async (context, name, args, signal, toolCallId) => {
      calls.push({ name, args, toolCallId });
      return reply(name, args);
    },
    wrapTool: (context, name, description, parameters, execute) => ({
      name,
      description,
      parameters,
      execute: (id, args, signal) => execute(args, signal, id),
    }),
  };
  return { calls, tools: mediaTools(runtime, { params: { media } }) };
}

const tool = (tools, name) => tools.find((t) => t.name === name);

test("a tutorial storyboard must not require a product or a sales claim", () => {
  const { tools } = fixture({ videoBrief: { duration: 15, canAsk: true } });
  const plan = tool(tools, "plan_product_video");
  const guidance = plan.promptGuidelines.join(" ");
  assert.doesNotMatch(guidance, /this turn is for a product ad/i);
  assert.match(guidance, /narrative purpose/i);
  assert.match(guidance, /without a product/i);
  assert.doesNotMatch(plan.description, /product ad storyboard/i);
});

test("writing only a script or ideas never exposes generation or storyboard tools", () => {
  for (const kind of ["script", "ideas"]) {
    const media = {
      ...MEDIA,
      hints: ["video", "image", "speech"],
      videoWriting: { kind },
    };
    assert.deepEqual(fixture(media).tools, []);
    assert.deepEqual(
      fixture({ ...media, videoBrief: { timedScript: true } }).tools,
      [],
    );
  }
});

const lesson = {
  title: "一张纸分三折",
  shots: ["明确难题", "示范方法", "检验结果"].map((purpose) => ({
    duration: 5,
    purpose,
    composition: "侧光，手部特写",
    camera: "俯拍，沿折痕切到侧面",
  })),
  script: {
    beats: [
      {
        startMs: 0,
        endMs: 2400,
        purpose: "提出问题",
        change: "想知道如何等分",
      },
      { startMs: 2400, endMs: 8500, purpose: "对比方向", change: "认出 S 形" },
      { startMs: 8500, endMs: 13200, purpose: "对齐", change: "学会调节纸边" },
      { startMs: 13200, endMs: 15000, purpose: "检验", change: "能自行复查" },
    ],
    rows: [
      {
        startMs: 0,
        endMs: 1400,
        visual: "摊开一张纸",
        dialogue: "三折怎么分？",
      },
      {
        startMs: 1400,
        endMs: 11250,
        visual: "卷成 S 形并对齐边缘",
        voiceover: "两头反着卷，调到两边一样齐。",
        sound: "纸张摩擦",
      },
      {
        startMs: 11250,
        endMs: 15000,
        visual: "展开，示意折痕",
        subtitle: "看看三段一样宽吗",
        silence: true,
      },
    ],
  },
};

function timedFixture(extra = {}) {
  const { calls, tools } = fixture(
    { ...MEDIA, videoBrief: { timedScript: true, ...extra } },
    () => ({ saved: true }),
  );
  const plan = tools[0];
  const execute = async (args) =>
    plan.execute(
      "lesson",
      validateToolArguments(plan, { name: plan.name, arguments: args }),
    );
  return { calls, plan, execute };
}

test("shot production suggestions survive validation without changing user choices or authorizing media", async () => {
  const { calls, plan, execute } = timedFixture({ duration: 15 });
  const draft = structuredClone(lesson);
  Object.assign(draft.shots[0], { photo: 1, productionHint: "push" });
  Object.assign(draft.shots[1], {
    photo: 2,
    productionHint: "cloud",
    model: MEDIA.video.model,
    aspectRatio: "9:16",
    resolution: "480p",
    generateAudio: false,
  });
  Object.assign(draft.shots[2], { photo: 3, productionHint: "still" });
  const expected = structuredClone(draft);
  const result = await execute(draft);
  assert.deepEqual(calls, [
    { name: "plan_product_video", args: expected, toolCallId: "lesson" },
  ]);
  const receipt = result.content[0].text;
  assert.match(receipt, /suggestions/i);
  assert.match(receipt, /cloud.*until.*(select|choose).*local/i);
  assert.match(receipt, /review.*quote/i);
  assert.match(receipt, /no media was generated/i);
  assert.match(receipt, /quote is not approval/i);
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /productionHint/);
  assert.match(guidance, /explicit.*model.*cloud/i);
  assert.match(guidance, /never.*cloud.*local/i);
  assert.match(guidance, /without.*(image|photo).*omit productionHint/i);
  assert.match(guidance, /separate end frame/i);
  draft.shots[0].productionHint = "pull";
  delete draft.shots[2].productionHint;
  await execute(draft);
  assert.equal(calls[1].args.shots[0].productionHint, "pull");
  assert.equal("productionHint" in calls[1].args.shots[2], false);
});

test("cloud-only suggestions never claim local savings or a verified source", async () => {
  const { execute, calls } = timedFixture();
  const draft = structuredClone(lesson);
  draft.shots[1].productionHint = "cloud";
  const result = await execute(draft);
  assert.deepEqual(calls[0].args, draft);
  const receipt = result.content[0].text;
  assert.match(receipt, /cloud.*redraw/i);
  assert.doesNotMatch(receipt, /local moves|original photo motion/i);
  assert.match(receipt, /quote is not approval/i);
});

test("a protected mark can use a local edge light without changing a requested cloud shot", async () => {
  const { execute, plan, calls } = timedFixture({ duration: 15 });
  const story = {
    title: "Twin rings",
    product: { logo: "Two vertically overlapping gold rings" },
    shots: ["ambient", "cloud", "still"].map((productionHint, i) => ({
      photo: 1,
      duration: 5,
      purpose: ["Establish the mark", "Background motion", "Recall"][i],
      composition: "Centered label, empty margins",
      camera: ["Brighten edges and return", "Move clouds only", "Hold"][i],
      productionHint,
      model: MEDIA.video.model,
      generateAudio: false,
    })),
    script: {
      beats: [
        {
          startMs: 0,
          endMs: 15000,
          purpose: "Recall",
          change: "Recognize the rings",
        },
      ],
      rows: [{ startMs: 0, endMs: 15000, visual: "Bottle", silence: true }],
    },
  };
  const expected = structuredClone(story);
  const { content } = await execute(story);
  assert.deepEqual(calls, [
    { name: "plan_product_video", args: expected, toolCallId: "lesson" },
  ]);
  assert.match(content[0].text, /edges.*(?:mask|isolate|detect)/i);
  assert.match(content[0].text, /cloud.*until.*local/i);
  assert.match(content[0].text, /quote is not approval/i);
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /ambient.*edges.*return/i);
  assert.match(guidance, /(?:mark|subject).*edges.*still/i);
  assert.match(guidance, /explicit.*cloud.*shot/i);
  assert.match(guidance, /display name.*only the ID/i);
});

test("only storyboard shots accept a closed set of suggestions", async () => {
  const { calls, execute } = timedFixture();
  for (const value of ["pan", "local", "CLOUD", "", { approved: true }]) {
    const draft = structuredClone(lesson);
    draft.shots[0].productionHint = value;
    await assert.rejects(execute(draft));
  }
  await assert.rejects(execute({ ...lesson, productionHint: "cloud" }));
  assert.deepEqual(calls, []);
  const { tools } = fixture({ videoBrief: { canAsk: true } });
  const legacy = tool(tools, "plan_product_video").parameters.properties;
  const request = tool(tools, "request_product_fact").parameters.properties;
  assert.equal(legacy.shots.items.properties.productionHint, undefined);
  assert.equal(request.choices.properties.productionHint, undefined);
});

test("a timed script can span shots and beats, preserve silent subtitles and omit the product", async () => {
  const { calls, plan, execute } = timedFixture({
    duration: 15,
    chapter: { number: 3, count: 3, offsetSeconds: 60, totalSeconds: 75 },
  });
  const receipt = await execute(lesson);
  assert.deepEqual(calls, [
    { name: "plan_product_video", args: lesson, toolCallId: "lesson" },
  ]);
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /verbatim/i);
  assert.match(guidance, /locks/i);
  assert.match(guidance, /milliseconds/i);
  assert.match(guidance, /without a product/i);
  assert.doesNotMatch(guidance, /creativeBrief\.support/i);
  assert.doesNotMatch(guidance, /narrative purpose in sellingPoint/i);
  assert.match(receipt.content[0].text, /planned/i);
  const withProduct = structuredClone(lesson);
  withProduct.product = { color: "浅色" };
  withProduct.shots[0].sellingPoint = "浅色纸面";
  await execute(withProduct);
});

test("only the timed script protocol replaces mandatory selling points with shot purpose", async () => {
  for (const timedScript of [undefined, false, null, "true"]) {
    const {
      tools: [plan],
    } = fixture({ videoBrief: { timedScript } });
    const fields = plan.parameters.properties;
    assert.equal(fields.script, undefined);
    assert.ok(fields.shots.items.required.includes("sellingPoint"));
    assert.equal(fields.shots.items.properties.purpose, undefined);
  }
  const { plan, calls, execute } = timedFixture();
  assert.ok(plan.parameters.required.includes("script"));
  assert.ok(
    plan.parameters.properties.shots.items.required.includes("purpose"),
  );
  for (const mutate of [
    (p) => delete p.script,
    (p) => delete p.shots[1].purpose,
    (p) => (p.shots[1].purpose = " "),
    (p) => (p.shots[1].sellingPoint = " "),
    (p) => (p.shots[1].camera = " "),
    (p) => (p.shots[1].composition = " "),
    (p) => (p.shots[1].purpose = "纸".repeat(241)),
    (p) => (p.shots[0].duration = 1.5),
    (p) => (p.shots[0].duration = 5.5),
    (p) => (p.shots[0].photo = 1.5),
    (p) => (p.script.rows[0].measured = true),
    (p) => (p.script.beats[0].id = "supplied"),
    (p) => (p.script.beats[0].purpose = "p".repeat(241)),
    (p) => (p.script.beats[0].change = "p".repeat(241)),
    (p) => (p.script.rows[0].startMs = 0.5),
    (p) => (p.script.beats[0].endMs += 0.5),
    (p) => (p.script.rows[0].visual = "图".repeat(501)),
    (p) => (p.script.rows[0].dialogue = "字".repeat(321)),
    (p) => (p.script.rows[1].voiceover = "字".repeat(321)),
    (p) => (p.script.rows[1].sound = "字".repeat(241)),
    (p) => (p.script.rows[2].subtitle = "字".repeat(241)),
    (p) => (p.script.rows[2].subtitle = " "),
    (p) => (p.script.rows[1].voiceover = "\n"),
  ]) {
    const bad = structuredClone(lesson);
    mutate(bad);
    await assert.rejects(execute(bad), String(mutate));
  }
  assert.deepEqual(calls, []);
});

test("a lesson maps each shot to its own original image without inventing merchandise", async () => {
  const { plan, execute, calls } = timedFixture({ creative: true });
  const draft = {
    ...lesson,
    creativeBrief: {
      audience: "折纸新手",
      change: "能检查三段是否均匀",
      claim: "反向卷起两端再对齐",
      mechanism: "步骤示范",
      support: [{ kind: "observation", photo: 2, text: "两端卷成 S 形" }],
    },
    shots: lesson.shots.map((shot, i) => ({ ...shot, photo: i + 1 })),
  };
  await execute(draft);
  assert.deepEqual(calls[0].args, draft);
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /each shot.*photo.*one-based.*original image/i);
  assert.match(guidance, /defaults to the first image/i);
  assert.match(
    guidance,
    /omit photo only when no original images are attached/i,
  );
  assert.doesNotMatch(
    guidance,
    /each shot that uses a still|no original image is used/i,
  );
  assert.match(guidance, /lesson.*brand film.*omit product and sellingPoint/i);
  assert.match(guidance, /exclude video study panels/i);
  assert.doesNotMatch(guidance, /relevant product still/i);
});

test("a brand film preserves authorized artwork and a quiet ending even with a reference video", () => {
  const { plan } = timedFixture({
    creative: true,
    reference: { segments: [{}] },
  });
  const guidance = plan.promptGuidelines.join(" ");
  assert.match(guidance, /original (?:artwork|mark|logo)/i);
  assert.match(guidance, /exact (?:brand )?spelling/i);
  assert.match(guidance, /no (?:CTA|call to action)/i);
  assert.match(guidance, /front-facing/i);
  assert.match(guidance, /visible/i);
  assert.match(guidance, /never evidence.*brand/i);
  assert.doesNotMatch(guidance, /for the user's product|advertised product/i);
});

test("both script tracks independently cover the whole chapter with no overlaps or gaps", async () => {
  const { plan, execute, calls } = timedFixture();
  for (const track of ["rows", "beats"]) {
    const fields = plan.parameters.properties.script.properties[track];
    assert.equal(fields.minItems, 1);
    assert.equal(fields.maxItems, 120);
    for (const mutate of [
      (parts) => parts.splice(0),
      (parts) => parts.unshift(...Array(120).fill(parts[0])),
      (parts) => (parts[0].startMs = 60000),
      (parts) => parts[1].startMs--,
      (parts) => parts[1].startMs++,
      (parts) => (parts[1].endMs = parts[1].startMs),
      (parts) => parts.at(-1).endMs--,
    ]) {
      const bad = structuredClone(lesson);
      mutate(bad.script[track]);
      await assert.rejects(execute(bad));
    }
  }
  assert.deepEqual(calls, []);
  await assert.rejects(timedFixture({ duration: 14 }).execute(lesson));
  await execute(lesson);
  assert.equal(calls.length, 1);
});

test("a row must specify an audio cue or intentional silence, never both", async () => {
  const { execute, calls } = timedFixture();
  const row = {
    startMs: 0,
    endMs: 15000,
    visual: "示意折痕",
    subtitle: "检查三折",
  };
  const check = (audio) =>
    execute({
      ...lesson,
      script: { ...lesson.script, rows: [{ ...row, ...audio }] },
    });
  for (const audio of [
    {},
    { silence: false },
    { voiceover: " " },
    { dialogue: "一句话", silence: true },
    { sound: "风", silence: true },
    { voiceover: "听", silence: true },
  ])
    await assert.rejects(check(audio));
  assert.deepEqual(calls, []);
  await check({ silence: true });
  await check({ silence: false, sound: "折纸声" });
  assert.equal(calls.length, 2);
});

test("ad planning replaces even explicit media hints with one text-only storyboard tool", async () => {
  const { tools, calls } = fixture(
    { ...MEDIA, hints: ["video", "image"], videoBrief: { duration: 30 } },
    () => ({ saved: true, duration: 30, shots: 3 }),
  );
  assert.deepEqual(
    tools.map((t) => t.name),
    ["plan_product_video"],
  );
  const [plan] = tools;
  assert.match(plan.promptGuidelines.join(" "), /30 seconds/);
  assert.match(plan.promptGuidelines.join(" "), /unseen/i);
  assert.equal(plan.parameters.properties.shots.minItems, 2);
  const args = {
    title: "Perfume",
    shots: Array.from({ length: 3 }, () => ({
      duration: 10,
      sellingPoint: "Bottle",
      composition: "Front view",
      camera: "Push in",
    })),
  };
  const result = await plan.execute("boards", args);
  assert.deepEqual(calls, [
    { name: "plan_product_video", args, toolCallId: "boards" },
  ]);
  assert.match(result.content[0].text, /storyboard/i);
});

test("both storyboard paths defer budget questions to the workspace even after the tool call", async () => {
  for (const alternatives of [false, true]) {
    const {
      tools: [plan],
    } = fixture(
      { ...MEDIA, videoBrief: { duration: 15, alternatives } },
      () => ({ saved: true }),
    );
    const result = await plan.execute(
      "boards",
      alternatives ? { direction: {} } : {},
    );
    for (const text of [
      plan.promptGuidelines.join(" "),
      result.content[0].text,
    ]) {
      assert.match(text, /Models & budget/i);
      assert.match(text, /do not.*(?:prices|cost figures)/i);
    }
  }
});

test("each generation tool exists only when the run has a model for it", () => {
  assert.deepEqual(
    fixture().tools.map((t) => t.name),
    ["generate_image", "generate_video", "generate_speech"],
  );
  const { tools } = fixture({ image: MEDIA.image, hints: [] });
  assert.deepEqual(
    tools.map((t) => t.name),
    ["generate_image"],
  );
  assert.deepEqual(fixture({ hints: [] }).tools, []);
});

test("a generation call goes to the host with the model's own arguments", async () => {
  const { calls, tools } = fixture(MEDIA, () => ({
    status: "completed",
    model: "openai/gpt-image-2",
    files: [{ id: "file-1", name: "generated-1.png", mimeType: "image/png" }],
    estimatedCostUsd: "0.04",
  }));
  const result = await tool(tools, "generate_image").execute("call-1", {
    prompt: "a red fox",
    size: "1024x1024",
  });
  assert.deepEqual(calls, [
    {
      name: "generate_image",
      args: { prompt: "a red fox", size: "1024x1024" },
      toolCallId: "call-1",
    },
  ]);
  assert.match(result.content[0].text, /file-1/);
  assert.doesNotMatch(result.content[0].text, /base64|data:/);
  assert.equal(result.details.files[0].id, "file-1");
});

test("a queued video tells the model not to submit it again", async () => {
  const { tools } = fixture(MEDIA, () => ({
    status: "queued",
    model: "bytedance/seedance-2.5",
    estimatedCostUsd: "0.5",
  }));
  const result = await tool(tools, "generate_video").execute("call-2", {
    prompt: "waves",
    material_ids: ["a"],
    material_use: "frames",
  });
  assert.match(result.content[0].text, /queued|being generated/i);
  assert.match(result.content[0].text, /not .*again/i);
});

test("schemas offer the defaults' choices and the guidelines keep the user's words", () => {
  const { tools } = fixture();
  const image = tool(tools, "generate_image");
  assert.deepEqual(image.parameters.properties.size.enum, MEDIA.image.sizes);
  assert.equal(image.parameters.properties.n.maximum, 4);
  assert.deepEqual(image.parameters.required, ["prompt"]);
  const video = tool(tools, "generate_video");
  assert.equal(video.parameters.properties.duration.minimum, 4);
  assert.equal(video.parameters.properties.duration.maximum, 30);
  assert.deepEqual(video.parameters.properties.material_use.enum, [
    "auto",
    "frames",
    "reference",
  ]);
  const guidelines = tools.flatMap((t) => t.promptGuidelines ?? []).join(" ");
  assert.match(guidelines, /only the parameters the user/i);
  assert.match(guidelines, /faithful|do not add/i);
  assert.match(guidelines, /openai\/gpt-image-2/);
});

test("a model without a style option offers no style argument", () => {
  const { tools } = fixture();
  assert.equal(
    tool(tools, "generate_speech").parameters.properties.style,
    undefined,
  );
  const styled = fixture({
    ...MEDIA,
    speech: { ...MEDIA.speech, style: true },
  });
  assert.ok(tool(styled.tools, "generate_speech").parameters.properties.style);
});

test("a diagram of steps or structure is Mermaid, not the image model", () => {
  const prompt = (media) =>
    fixture(media)
      .tools.flatMap((t) => t.promptGuidelines ?? [])
      .join(" ");
  const withImages = prompt(MEDIA);
  assert.match(
    withImages,
    /flowchart[^.]*mermaid block[^.]*not generate_image/i,
  );
  assert.match(
    withImages,
    /only when the user asks for a picture[^.]*turned on image generation/i,
  );
  // Without an image model there is nothing to tell apart.
  assert.doesNotMatch(prompt({ video: MEDIA.video, hints: [] }), /mermaid/i);
});

test("a chip tells the model what the user is about to ask for", () => {
  const { tools } = fixture({ ...MEDIA, hints: ["video"] });
  const guidelines = tools.flatMap((t) => t.promptGuidelines ?? []).join(" ");
  assert.match(guidelines, /turned on video generation/i);
});

test("an edit with more than one image is refused by the schema", () => {
  const { tools } = fixture();
  assert.equal(
    tool(tools, "generate_image").parameters.properties.image_ids.maxItems,
    1,
  );
});

test("image tool exposes the host's format, resolution and ratio choices", () => {
  const { tools } = fixture({
    image: {
      ...MEDIA.image,
      outputFormats: ["png", "svg"],
      resolutions: ["1K", "4K"],
      aspectRatios: ["1:1", "16:9"],
    },
    hints: [],
  });
  const fields = tool(tools, "generate_image").parameters.properties;
  assert.deepEqual(fields.output_format.enum, ["png", "svg"]);
  assert.deepEqual(fields.resolution.enum, ["1K", "4K"]);
  assert.deepEqual(fields.aspect_ratio.enum, ["1:1", "16:9"]);
});

test("explicitly named models can use capabilities beyond the default model", () => {
  const { tools } = fixture({
    image: {
      ...MEDIA.image,
      several: false,
      resolutions: ["1K"],
      choices: {
        customSize: true,
        resolutions: ["1K", "4K"],
        qualities: ["low", "high", "max"],
        several: true,
      },
    },
    hints: [],
  });
  const fields = tool(tools, "generate_image").parameters.properties;
  assert.deepEqual(fields.resolution.enum, ["1K", "4K"]);
  assert.ok(fields.quality.enum.includes("max"));
  assert.equal(fields.size.enum, undefined);
  assert.equal(fields.n.maximum, MEDIA.image.maxImages);
});

test("storyboard proposes only observed product facts and one real source photo per shot", async () => {
  const {
    tools: [plan],
    calls,
  } = fixture({ ...MEDIA, videoBrief: {} }, () => ({ saved: true }));
  const fields = plan.parameters.properties;
  assert.deepEqual(Object.keys(fields.product?.properties ?? {}), [
    "shape",
    "material",
    "color",
    "packaging",
    "logo",
  ]);
  assert.equal(fields.product.additionalProperties, false);
  assert.equal(fields.shots.items.properties.photo.minimum, 1);
  assert.equal(fields.shots.items.properties.photo.maximum, 9);
  assert.match(plan.promptGuidelines.join(" "), /brand guidelines/i);
  assert.match(plan.promptGuidelines.join(" "), /front-facing/i);
  const shot = {
    duration: 5,
    sellingPoint: "bottle",
    composition: "front",
    camera: "locked",
  };
  const args = {
    title: "Fragrance",
    product: { material: "frosted glass", logo: "ONDE" },
    shots: [
      { ...shot, photo: 2 },
      { ...shot, photo: 1 },
    ],
  };
  await plan.execute("evidence", args);
  assert.deepEqual(calls[0].args, args);
});

test("chapter requests bound the storyboard and leave all earlier shots intact", () => {
  const { tools } = fixture({
    videoBrief: {
      duration: 30,
      chapter: { number: 2, count: 3, offsetSeconds: 30, totalSeconds: 75 },
    },
  });
  const instructions = tools[0].promptGuidelines.join(" ");
  assert.match(instructions, /chapter 2 of 3/i);
  assert.match(instructions, /30s to 60s of 75s/);
  assert.match(instructions, /exactly 30 seconds/);
  assert.deepEqual(
    tools.map((t) => t.name),
    ["plan_product_video"],
  );
});

test("timed plans keep withdrawn claims out of visuals and distinguish silent delivery from legibility on mute", () => {
  const { plan } = timedFixture({ creative: true, canAsk: true });
  const guide = plan.promptGuidelines.join(" ");
  assert.match(guide, /withdrawn.*(?:subtitle|caption).*shot/i);
  assert.match(guide, /fully silent.*generateAudio.*false/i);
  assert.match(guide, /source.*date.*uncertain/i);
  assert.match(guide, /required link.*request_product_fact/i);
  assert.match(guide, /fiction.*personal experience/i);
  assert.match(guide, /choice.*consequence/i);
});

test("the trusted director composes style and craft, maps one lead across shots and grants no extra tools", async () => {
  const { readFile } = await import("node:fs/promises");
  const director = await readFile(
    new URL("../skills/ofox-video-director/SKILL.md", import.meta.url),
    "utf8",
  );
  const userText = "做一条日系动漫风格的香水品牌宣传片，女主角贯穿三个镜头";
  const { plan, calls, execute } = timedFixture({ director, userText });
  assert.ok(plan.parameters.properties.visualDesign);
  assert.equal(plan.parameters.properties.visualDirection, undefined);
  const lead = {
    name: "澄",
    appearance: "黑色短发，琥珀耳钉，白衬衣",
    shots: [1, 2, 3],
  };
  const draft = (characters) => ({
    ...lesson,
    visualDesign: { look: "薄荷蓝赛璐璐色块", characters },
  });
  await assert.rejects(
    execute({
      ...draft([{ ...lead, shots: [1, 2] }]),
      shots: [lesson.shots[0], { ...lesson.shots[1], duration: 10 }],
    }),
  );
  await assert.rejects(execute(lesson));
  for (const people of [
    [],
    [lead, lead],
    [{ ...lead, shots: [1, 2] }],
    [{ ...lead, shots: [1, 1, 3] }],
    [{ ...lead, shots: [1, 2, 4] }],
  ])
    await assert.rejects(execute(draft(people)));
  assert.equal(calls.length, 0);
  await execute(draft([lead]));
  assert.equal(calls.length, 1);
  const { args } = calls[0];
  assert.equal(args.visualDesign, undefined);
  assert.deepEqual(args.visualDirection.characters, [lead]);
  assert.deepEqual(args.visualDirection.styles, ["anime"]);
  assert.equal(args.visualDirection.look, "薄荷蓝赛璐璐色块");
  for (const skill of ["identity", "camera", "productFidelity"])
    assert.ok(args.visualDirection.skills.includes(skill));
  assert.deepEqual(args.shots, lesson.shots);
  for (const options of [
    { userText },
    { director, userText: "拍一条折纸教学视频" },
  ]) {
    const ordinary = timedFixture(options);
    assert.equal(ordinary.plan.parameters.properties.visualDesign, undefined);
    await ordinary.execute(lesson);
    assert.equal(ordinary.calls[0].args.visualDirection, undefined);
  }
});

test("an explicit cast exclusion and a two-shot appearance list survive model errors", async () => {
  const { readFile } = await import("node:fs/promises");
  const director = await readFile(
    new URL("../skills/ofox-video-director/SKILL.md", import.meta.url),
    "utf8",
  );
  const actor = { name: "苏", appearance: "黑发，白色丝巾", shots: [1, 2] };
  const preview = (character) => ({
    ...lesson,
    visualDesign: { look: "暖白窗光", characters: [character] },
  });
  const empty = timedFixture({
    director,
    userText: "只拍商品瓶身，不要出现任何角色",
  });
  assert.equal(
    empty.plan.parameters.properties.visualDesign?.properties.characters,
    undefined,
  );
  await assert.rejects(empty.execute(preview(actor)));
  assert.equal(empty.calls.length, 0);
  const portrait = timedFixture({
    director,
    userText:
      "做一条真人实拍品牌片，女主角只在第 1 和第 3 镜头出场，中间只拍瓶身。",
  });
  await assert.rejects(portrait.execute(preview(actor)));
  const two = preview({ ...actor, shots: [1, 3] });
  two.visualDesign.characters.push({
    name: "乙",
    appearance: "黑色卷发",
    shots: [2],
  });
  await assert.rejects(portrait.execute(two));
  const separate = timedFixture({
    director,
    userText: "女主角只在第一和第三镜头出场，第二镜有配角。",
  });
  await separate.execute(two);
  await portrait.execute(preview({ ...actor, shots: [1, 3] }));
  assert.equal(portrait.calls.length, 1);
  const next = timedFixture({
    director,
    userText: "下一章，主角保持一致",
    priorVisual: {
      styles: ["anime"],
      skills: ["identity"],
      characters: [actor],
    },
  });
  await assert.rejects(next.execute(lesson));
});
