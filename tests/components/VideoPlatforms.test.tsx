import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import i18n from "i18next";
import { beforeEach, expect, it, vi } from "vitest";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<typeof import("@tauri-apps/api/core")>()),
  invoke,
}));
const authority = {
  sessionId: "story",
  expectedOwner: "owner",
  expectedGeneration: 2,
};
const master: AssistantVideoProject = {
  apex: "ofox.io",
  title: "留一线蓝",
  creativeBrief: {
    audience: "新手",
    claim: "给主体留边",
    change: "自己检查裁切",
    mechanism: "同屏比较",
    locks: ["结尾保留叶片"],
    support: [{ kind: "user", text: "叶片" }],
  },
  shots: ["瓶子", "叶片"].map((composition, i) => ({
    id: "s" + i,
    composition,
    duration: 5,
    aspectRatio: "9:16",
    camera: "hold",
    purpose: "比较",
  })),
  script: {
    beats: [{ startMs: 0, endMs: 10000, purpose: "示范", change: "试拍" }],
    rows: [
      {
        startMs: 0,
        endMs: 6000,
        visual: "瓶口靠近边框",
        subtitle: "瓶口呢",
        voiceover: "瓶口在哪",
      },
      { startMs: 6000, endMs: 10000, visual: "检查叶尖", silence: true },
    ],
  },
};
const show = (messageId = "storyA", plan = master) => (
  <VideoStoryboard plan={plan} authority={authority} messageId={messageId} />
);
const source = { version: "v1", plan: master, basis: ["a", "b"] };
beforeEach(async () => {
  invoke.mockReset();
  for (const [language, locale] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(language, "translation", locale, true, true);
  await i18n.changeLanguage("zh");
});
it("derives only the selected outlet and saves a local plan without any production action", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce(source);
  render(show());
  const toggle = screen.getByRole("button", { name: "多平台方案" });
  expect(invoke).not.toHaveBeenCalled();
  toggle.focus();
  await user.keyboard("{Enter}");
  const panel = await screen.findByRole("region", { name: "多平台方案" });
  const q = within(panel);
  const channel = await q.findByRole("button", { name: "TikTok" });
  expect(invoke).toHaveBeenCalledWith("assistant_video_platforms", {
    request: { ...authority, messageId: "storyA", action: "inspect" },
  });
  expect(q.queryByRole("button", { name: "保存方案" })).toBeNull();
  await user.click(channel);
  expect(q.getByText("给主体留边")).toBeVisible();
  expect(q.getByText("结尾保留叶片")).toBeVisible();
  expect(q.getByLabelText("封面构思")).not.toHaveValue("");
  fireEvent.change(q.getByLabelText("发布标题"), {
    target: { value: "Check the crop" },
  });
  invoke.mockImplementationOnce(async (_, args) => ({
    ...source,
    version: "v2",
    plan: {
      ...master,
      platforms: [{ draft: args.request.draft, basis: source.basis }],
    },
  }));
  await user.click(q.getByRole("button", { name: "保存方案" }));
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_platforms", {
    request: expect.objectContaining({
      action: "save",
      version: "v1",
      draft: expect.objectContaining({
        channel: "tiktok",
        title: "Check the crop",
      }),
    }),
  });
  await user.keyboard("{Escape}");
  expect(toggle).toHaveFocus();
  expect(toggle).toHaveAttribute("aria-expanded", "false");
  expect(master).not.toHaveProperty("platforms");
});
it("shows no late platform reply after a different storyboard replaces the active one", async () => {
  const user = userEvent.setup();
  let resolve!: (value: unknown) => void;
  invoke.mockReturnValueOnce(
    new Promise((r) => {
      resolve = r;
    }),
  );
  const view = render(show());
  await user.click(screen.getByRole("button", { name: "多平台方案" }));
  view.rerender(show("storyB"));
  resolve(source);
  expect(screen.queryByRole("button", { name: "TikTok" })).toBeNull();
});

it.each([
  ["zh", zh],
  ["ja", ja],
  ["en", en],
] as const)(
  "offers all outlets, independent writing and a script-only adaptation request in %s",
  async (language, locale) => {
    await i18n.changeLanguage(language);
    const { videoPlatforms: k } = locale.assistant;
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce(source);
    render(show());
    await user.click(screen.getByRole("button", { name: k.panel }));
    const region = within(screen.getByRole("region", { name: k.panel }));
    await region.findByRole("button", { name: k.channel.shorts });
    const openers = new Set<string>();
    for (const name of Object.values(k.channel)) {
      await user.click(region.getByRole("button", { name }));
      openers.add((region.getByLabelText(k.hook) as HTMLTextAreaElement).value);
      expect(region.getByLabelText(k.tags)).toHaveValue("#留一线蓝");
      expect(
        (region.getByLabelText(k.caption) as HTMLTextAreaElement).value,
      ).toContain("给主体留边");
      fireEvent.change(region.getByLabelText(k.title), {
        target: { value: name + " v2" },
      });
    }
    expect(openers.size).toBe(11);
    await user.click(region.getByRole("button", { name: k.channel.tiktok }));
    expect(region.getByLabelText(k.title)).toHaveValue("TikTok v2");
    fireEvent.change(region.getByLabelText(k.duration), {
      target: { value: "0" },
    });
    expect(region.getByRole("button", { name: k.save })).toBeDisabled();
    await user.click(region.getByRole("button", { name: k.preserve }));
    expect(region.getByLabelText(k.hook)).toHaveValue("瓶口靠近边框");
    expect(region.getByRole("button", { name: k.save })).toBeEnabled();
    await user.click(region.getByRole("button", { name: k.copy }));
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("copy_text_to_clipboard", {
      text: expect.stringContaining("TikTok v2"),
    });
    expect(invoke.mock.calls[1][1].text).not.toContain("storyA");
    expect(invoke.mock.calls[1][1].text).not.toContain("owner");
  },
);

it("keeps platform changes when a source edits the master and flags revoked copy", async () => {
  const user = userEvent.setup();
  const { newAdaptation } =
    await import("@/components/assistant/platformDraft");
  const draft = {
    ...newAdaptation(master, "xiaohongshu", i18n),
    title: "独立编辑，旧宣传语",
  };
  const plan = {
    ...master,
    platforms: [{ revision: "rev", draft, basis: ["a", "old"] }],
    withdrawn: ["旧宣传语"],
  };
  invoke.mockResolvedValueOnce({ ...source, plan });
  render(show("A", plan));
  await user.click(screen.getByRole("button", { name: "多平台方案" }));
  await user.click(await screen.findByRole("button", { name: "小红书" }));
  expect(screen.getByLabelText("发布标题")).toHaveValue(draft.title);
  expect(screen.getByText(/主版第 2 镜已变更/)).toBeVisible();
  expect(
    screen.getByRole("button", { name: "已核对变化，保存方案" }),
  ).toBeDisabled();
  fireEvent.change(screen.getByLabelText("发布标题"), {
    target: { value: "独立编辑" },
  });
  expect(
    screen.getByRole("button", { name: "已核对变化，保存方案" }),
  ).toBeEnabled();
  expect(screen.getByRole("button", { name: "复制创译要求" })).toBeDisabled();
  invoke.mockResolvedValueOnce({
    ...source,
    plan: {
      ...plan,
      platforms: [
        {
          revision: "v2",
          basis: source.basis,
          draft: { ...draft, title: "独立编辑" },
        },
      ],
    },
  });
  await user.click(
    screen.getByRole("button", { name: "已核对变化，保存方案" }),
  );
  expect(screen.getByRole("button", { name: "复制创译要求" })).toBeEnabled();
  expect(screen.queryByText("待复核")).toBeNull();
});
function quoted(total: string | null = "0.123456789") {
  const plan: AssistantVideoProject = {
    ...master,
    production: {
      version: "q",
      quotedAt: 1700000000000,
      planningUsd: "0.02",
      videoUsd: "0.246913578",
      firstUsd: "0.266913578",
      reserveUsd: "0.0533827156",
      previewUsd: "0",
      previewModel: null,
      inputIds: [],
      limitUsd: "1",
      belowEstimate: false,
      complete: total != null,
      customLimit: false,
      rows: master.shots.map(({ id }) => ({
        shotId: id,
        issue: null,
        requestedModel: null,
        options: [],
        selected: {
          model: "video",
          resolution: "720p",
          aspectRatio: "9:16",
          costUsd: total,
          generateAudio: false,
        },
      })),
    },
  };
  return { ...source, plan };
}

it("requires explicit verification of a different crop and never starts a media job", async () => {
  const user = userEvent.setup();
  const { newAdaptation } =
    await import("@/components/assistant/platformDraft");
  const view = quoted();
  view.plan.platforms = [
    {
      revision: "1",
      basis: view.basis,
      draft: { ...newAdaptation(master, "custom", i18n), ratio: "5:3" },
    },
  ];
  invoke.mockResolvedValueOnce(view);
  render(show("A", view.plan));
  await user.click(screen.getByRole("button", { name: "多平台方案" }));
  await user.click(await screen.findByRole("button", { name: "自定义渠道" }));
  const region = within(screen.getByRole("region", { name: "多平台方案" }));
  expect(region.getAllByText("新增镜头").length).toBe(2);
  await user.click(
    region.getByRole("button", { name: "第 1 镜已核对安全裁切" }),
  );
  expect(region.getAllByText("新增镜头").length).toBe(1);
  expect(region.getByText("本地裁切")).toBeVisible();
  await user.click(
    region.getByRole("button", { name: "第 2 镜已核对安全裁切" }),
  );
  expect(region.getByText("$0")).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
});
it("distinguishes direct reuse, local work, dubbing and an unsafe crop without guessing a price", async () => {
  const { comparePlans } =
    await import("@/components/assistant/adaptationCosts");
  const { newAdaptation, original } =
    await import("@/components/assistant/platformDraft");
  const base = quoted();
  const draft = {
    ...newAdaptation(master, "custom", i18n),
    ...original(master),
  };
  const scenarios = (patch: Partial<typeof draft>) =>
    comparePlans(base, { ...draft, ...patch }).variants[0];
  expect(scenarios({}).segments.map((s) => s.kind)).toEqual(["reuse", "reuse"]);
  expect(scenarios({}).delta).toBe(0n);
  expect(scenarios({ seconds: 8 }).segments.map((s) => s.kind)).toEqual([
    "edit",
    "edit",
  ]);
  const crop = scenarios({ ratio: "5:3" });
  expect(crop.segments.map((s) => s.kind)).toEqual(["new", "new"]);
  expect(crop.delta).toBeNull();
  const safe = scenarios({ ratio: "5:3", safe: ["s0", "s1"] });
  expect(safe.segments.map((s) => s.kind)).toEqual(["crop", "crop"]);
  expect(safe.delta).toBe(0n);
  expect(scenarios({ language: "en" }).segments.map((s) => s.dub)).toEqual([
    true,
    true,
  ]);
  expect(scenarios({ language: "en" }).delta).toBeNull();
  expect(scenarios({ seconds: 15 }).extension).toBe(5);
  expect(scenarios({ seconds: 15 }).delta).toBeNull();
});

it("counts a shared visual only once, keeps unknown and stale work out of totals", async () => {
  const { comparePlans } =
    await import("@/components/assistant/adaptationCosts");
  const { newAdaptation, original } =
    await import("@/components/assistant/platformDraft");
  const { money } = await import("@/components/assistant/videoPricing");
  const base = quoted();
  const draft = {
    ...newAdaptation(master, "xiaohongshu", i18n),
    ...original(master),
    reshoot: ["s0"],
  };
  base.plan.platforms = [{ revision: "1", basis: base.basis, draft }];
  const second = { ...draft, channel: "douyin" as const };
  const result = comparePlans(base, second);
  expect(result.variants.map((v) => v.delta)).toEqual([
    money("0.123456789"),
    0n,
  ]);
  expect(result.variants[1].segments[0].shared).toBe("xiaohongshu");
  expect(result.total).toBe(money("0.390370367"));
  expect(comparePlans(quoted(null), second).total).toBeNull();
  expect(comparePlans(quoted(null), second).variants[0].delta).toBeNull();
  base.plan.platforms[0].basis = ["older", "b"];
  const stale = comparePlans(base, second);
  expect(stale.variants[0].stale).toBe(true);
  expect(stale.variants[1].delta).toBe(money("0.123456789"));
  expect(stale.total).toBeNull();
});
it("reads a changed quote for the same scope and retains unsaved writing", async () => {
  const user = userEvent.setup();
  const next = { ...quoted(), version: "v2" };
  let inspected!: (v: typeof next) => void;
  invoke
    .mockResolvedValueOnce(source)
    .mockResolvedValueOnce(next.plan.production)
    .mockReturnValueOnce(
      new Promise((resolve) => {
        inspected = resolve;
      }),
    );
  render(show());
  await user.click(screen.getByRole("button", { name: "多平台方案" }));
  await user.click(await screen.findByRole("button", { name: "抖音" }));
  const region = within(screen.getByRole("region", { name: "多平台方案" }));
  fireEvent.change(region.getByLabelText("发布标题"), {
    target: { value: "待确认的标题" },
  });
  await user.click(region.getByRole("button", { name: "第 2 镜需另拍" }));
  await user.click(
    screen.getByRole("button", { name: zh.assistant.budget.title }),
  );
  expect(region.queryByText(zh.assistant.videoPlatforms.work)).toBeNull();
  inspected(next);
  expect(await region.findByText("$0.390370367")).toBeVisible();
  expect(region.getByLabelText("发布标题")).toHaveValue("待确认的标题");
  expect(invoke.mock.calls.map(([name]) => name)).toEqual([
    "assistant_video_platforms",
    "assistant_video_budget",
    "assistant_video_platforms",
  ]);
  expect(invoke.mock.calls[2][1].request.action).toBe("inspect");
});
it("displays one current revision quote and forgets it when switching projects", async () => {
  const user = userEvent.setup();
  const plan = {
    ...master,
    revisionImpact: {
      visual: ["s1"],
      neighbors: [],
      voice: false,
      quotes: [{ shotId: "s1", usd: "0.088" }],
      history: [],
    },
  };
  const view = render(show("storyA", plan));
  expect(screen.getAllByText("$0.088")).toHaveLength(1);
  invoke.mockResolvedValueOnce(quoted().plan.production);
  await user.click(
    screen.getByRole("button", { name: zh.assistant.budget.title }),
  );
  await user.click(
    screen.getByRole("button", { name: zh.assistant.budget.title }),
  );
  expect(screen.queryByText("$0.088")).toBeNull();
  expect(screen.getAllByText("$0.123456789")).toHaveLength(1);
  view.rerender(show("storyB", plan));
  expect(screen.getAllByText("$0.088")).toHaveLength(1);
  expect(screen.queryByText("$0.123456789")).toBeNull();
});
it("shares identical dubbing once, only on cues that change, and keeps unquoted totals unknown", async () => {
  const { comparePlans } =
    await import("@/components/assistant/adaptationCosts");
  const { newAdaptation, original } =
    await import("@/components/assistant/platformDraft");
  const view = quoted();
  view.plan.script = {
    beats: [],
    rows: [
      {
        startMs: 0,
        endMs: 5000,
        visual: "近景",
        voiceover: "一",
        subtitle: "一",
      },
      {
        startMs: 5000,
        endMs: 10000,
        visual: "远景",
        voiceover: "二",
        subtitle: "二",
      },
    ],
  };
  const draft = {
    ...newAdaptation(view.plan, "custom", i18n),
    ...original(view.plan),
    speech: "一\n新",
    subtitle: "一\n新",
  };
  view.plan.platforms = [{ revision: "v1", basis: view.basis, draft }];
  const { variants, total } = comparePlans(view, {
    ...draft,
    channel: "douyin",
  });
  expect(variants[0].segments.map((s) => [s.kind, s.dub])).toEqual([
    ["reuse", false],
    ["edit", true],
  ]);
  expect(variants[0].delta).toBeNull();
  expect(variants[1].segments[1].sharedVoice).toBe("custom");
  expect(variants[1].delta).toBe(0n);
  expect(total).toBeNull();
  view.plan.withdrawn = ["近景"];
  expect(comparePlans(view, draft).variants[0].stale).toBe(true);
});
it("displays platform segment times on the same clock as later storyboard chapters", async () => {
  const user = userEvent.setup();
  const plan = {
    ...master,
    chapter: {
      seriesId: "x",
      number: 2,
      count: 2,
      offsetSeconds: 65,
      seconds: 10,
      totalSeconds: 75,
    },
  };
  invoke.mockResolvedValueOnce({ ...source, plan });
  render(show("B", plan));
  await user.click(screen.getByRole("button", { name: "多平台方案" }));
  await user.click(await screen.findByRole("button", { name: "小红书" }));
  const region = within(screen.getByRole("region", { name: "多平台方案" }));
  expect(region.getByText(/01:05 – 01:10/)).toBeVisible();
  expect(region.getByText(/01:10 – 01:15/)).toBeVisible();
});
