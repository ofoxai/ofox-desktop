import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoPreview } from "@/components/assistant/VideoPreview";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";
import type { VideoBudgetState } from "@/lib/api/videoBudget";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<typeof import("@tauri-apps/api/core")>()),
  invoke,
}));

const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "o",
  expectedGeneration: 1,
};
const plan = {
  title: "Bottles",
  shots: ["a", "b"].map((id, i) => ({
    id,
    duration: 4,
    sellingPoint: "Hero",
    composition: i ? "reveal the back label" : "front",
    camera: "dolly",
  })),
};
const product = {
  photos: ["first", "second"],
  facts: { material: "glass", logo: "ONDE" },
  verified: false,
  required: true,
  views: [
    { shotId: "a", imageId: "second", frontOnly: false },
    { shotId: "b", imageId: "first", frontOnly: true },
  ],
};
const quote = {
  version: "q",
  quotedAt: 0,
  inputIds: product.photos,
  rows: [],
  planningUsd: "0.01",
  videoUsd: "1",
  previewModel: null,
  previewUsd: "0",
  firstUsd: "1.01",
  reserveUsd: "0.20",
  limitUsd: "1.21",
  customLimit: false,
  belowEstimate: false,
  complete: true,
  product,
};

const lesson = {
  title: "Make a paper crane",
  script: {
    beats: [
      { startMs: 0, endMs: 8000, purpose: "Fold", change: "Learn a fold" },
    ],
    rows: [
      { startMs: 0, endMs: 8000, visual: "Fold the paper", silence: true },
    ],
  },
  shots: plan.shots.map((shot, i) => ({
    ...shot,
    sellingPoint: undefined,
    purpose: i ? "Finish the wings" : "Make a crease",
  })),
};
const sources = { ...product, facts: {}, sourcesOnly: true };
const frames = {
  state: "ready" as const,
  frames: plan.shots.map(({ id }) => ({
    shotId: id,
    attachmentId: "frame-" + id,
  })),
  spentUsd: "0",
};

it("shows confirmed views in the storyboard, AV rows, preview and trim even before reopening", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const w = en.assistant;
  const rows = [
    { startMs: 0, endMs: 4000, visual: "Read the label", silence: true },
    {
      startMs: 4000,
      endMs: 8000,
      visual: "Turn to the back",
      subtitle: "Blue",
    },
  ];
  const project = {
    ...plan,
    apex: "ofox.ai",
    script: { ...lesson.script, rows },
  };
  const show = (messageId: string) => (
    <VideoStoryboard authority={scope} messageId={messageId} plan={project} />
  );
  invoke
    .mockResolvedValueOnce(quote)
    .mockResolvedValueOnce({
      ...quote,
      version: "reviewed",
      product: { ...product, verified: true },
    })
    .mockResolvedValueOnce({ sources: [], outputs: [] });
  const view = render(show("m"));
  const shot = () => screen.getByRole("listitem", { name: "Shot 2" });
  await user.click(screen.getByRole("button", { name: w.budget.title }));
  expect(shot()).toHaveTextContent("reveal the back label");
  await user.click(
    await screen.findByRole("button", { name: w.videoProduct.edit }),
  );
  const review = within(screen.getByRole("dialog"));
  review.getAllByRole("img").forEach((el) => fireEvent.load(el));
  await user.click(review.getByRole("button", { name: w.videoProduct.save }));
  expect(shot()).toHaveTextContent(w.videoProduct.front);
  expect(shot()).not.toHaveTextContent("reveal the back label");
  expect(shot()).not.toHaveTextContent("dolly");
  await user.click(screen.getByRole("button", { name: w.videoScript.title }));
  expect(screen.getByText("Read the label")).toBeVisible();
  expect(screen.getByText("Blue")).toBeVisible();
  expect(screen.queryByText("Turn to the back")).toBeNull();
  await user.click(screen.getByRole("button", { name: w.videoPreview.title }));
  const preview = screen.getByRole("dialog");
  expect(preview).not.toHaveTextContent("Turn to the back");
  expect(preview).toHaveTextContent("Blue");
  await user.keyboard("{Escape}");
  await user.click(screen.getByRole("button", { name: w.videoCut.toggle }));
  await user.click(await screen.findByRole("button", { name: "Trim shot 2" }));
  expect(screen.queryByText("reveal the back label")).toBeNull();
  expect(project.shots[1].composition).toBe("reveal the back label");
  expect(project.script.rows[1].visual).toBe("Turn to the back");
  view.rerender(show("another"));
  expect(shot()).toHaveTextContent("reveal the back label");
  expect(shot()).not.toHaveTextContent(w.videoProduct.front);
});

it("keeps a cross-cut line in sync across reviewed and original shots, including reopened source-only projects", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const w = en.assistant;
  const show = (frontOnly: boolean) => (
    <VideoStoryboard
      authority={scope}
      messageId={scope.messageId}
      plan={{
        ...lesson,
        production: {
          ...quote,
          product: {
            ...sources,
            verified: true,
            views: [sources.views[0], { ...sources.views[1], frontOnly }],
          },
        },
      }}
    />
  );
  const view = render(show(true));
  await user.click(screen.getByRole("button", { name: w.videoScript.title }));
  const row = screen.getByRole("listitem", { name: "Segment 1" });
  expect(row).toHaveTextContent("front · dolly");
  expect(row).toHaveTextContent(w.videoSources.front);
  expect(row).not.toHaveTextContent(w.videoProduct.front);
  expect(row).toHaveTextContent(w.videoScript.silence);
  view.rerender(show(false));
  expect(row).toHaveTextContent("Fold the paper");
  expect(row).not.toHaveTextContent(w.videoSources.front);
});

it.each([
  ["en", en, "Review source photos"],
  ["zh", zh, "核对原图"],
  ["ja", ja, "元画像を確認"],
] as const)(
  "checks source photos and angles through both approvals without product fields in %s",
  async (lang, data, title) => {
    i18n.addResourceBundle(lang, "translation", data, true, true);
    await i18n.changeLanguage(lang);
    const w = data.assistant;
    const user = userEvent.setup();
    const run = vi.fn();
    const show = (value: VideoBudgetState) => (
      <VideoPreview
        plan={lesson}
        scope={scope}
        quote={value}
        run={run}
        disabled={false}
      />
    );
    const view = render(show({ ...quote, product: sources }));
    const edit = screen.getByRole("button", { name: title });
    expect(screen.queryByText(w.videoProduct.edit)).toBeNull();
    expect(screen.queryByText(w.videoPreview.local)).toBeNull();
    expect(screen.getByText(w.videoSources.local)).toBeVisible();
    expect(screen.getByText(w.videoSources.required)).toBeVisible();
    expect(
      screen.queryByRole("button", { name: w.videoPreview.title }),
    ).toBeNull();
    edit.focus();
    await user.keyboard("{Enter}");
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.queryByRole("textbox")).toBeNull();
    const images = dialog.getAllByRole("img");
    expect(images[0].getAttribute("src")).toContain("/s/first/product/m/q?");
    const map = dialog.getAllByRole("combobox");
    expect(map[0]).toHaveTextContent(
      w.videoProduct.photo.replace("{{number}}", "2"),
    );
    expect(map[1]).toHaveTextContent(
      w.videoProduct.photo.replace("{{number}}", "1"),
    );
    expect(dialog.getByText(w.videoSources.front)).toBeVisible();
    const save = dialog.getByRole("button", { name: w.videoSources.save });
    fireEvent.load(images[0]);
    expect(save).toBeDisabled();
    fireEvent.load(images[1]);
    await user.click(save);
    expect(run).toHaveBeenCalledExactlyOnceWith({
      action: "product",
      version: quote.version,
      facts: {},
      views: sources.views,
    });
    const checked = {
      ...quote,
      version: "approved",
      product: { ...sources, verified: true },
    };
    view.rerender(
      show({
        ...checked,
        generateFrames: true,
        previewModel: "model",
        previewUsd: "0.1",
      }),
    );
    expect(
      screen.getByRole("button", { name: w.videoPreview.useLocal }),
    ).toBeVisible();
    view.rerender(show(checked));
    await user.click(
      screen.getByRole("button", { name: w.videoPreview.title }),
    );
    const preview = screen.getByRole("dialog");
    expect(preview).toHaveTextContent(w.videoSources.verified);
    expect(preview).toHaveTextContent(w.videoSources.local);
    expect(preview).toHaveTextContent(w.videoSources.front);
    expect(preview).not.toHaveTextContent("reveal the back label");
    await user.keyboard("{Escape}");
    view.rerender(show({ ...checked, review: frames }));
    expect(screen.getAllByRole("figure")[1]).toHaveTextContent(
      w.videoSources.front,
    );
    await user.click(
      screen.getByRole("button", { name: w.videoProduction.review }),
    );
    const approval = screen.getByRole("dialog");
    expect(approval).toHaveTextContent(w.videoSources.verified);
    expect(approval).toHaveTextContent(w.videoSources.front);
    expect(approval).not.toHaveTextContent("reveal the back label");
    expect(
      within(approval).getByRole("button", { name: w.videoProduction.accept }),
    ).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(run).toHaveBeenCalledOnce();
  },
);

it("resets an angle confirmation when rebinding the shot to a different photo", async () => {
  HTMLElement.prototype.scrollIntoView = vi.fn();
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const run = vi.fn();
  const { videoProduct, videoSources } = en.assistant;
  render(
    <VideoPreview
      scope={scope}
      quote={{ ...quote, product: { ...sources, allowAngle: ["b"] } }}
      plan={{ ...lesson, title: "Brand motion" }}
      disabled={false}
      run={run}
    />,
  );
  await user.click(screen.getByRole("button", { name: videoSources.edit }));
  const dialog = within(screen.getByRole("dialog"));
  dialog.getAllByRole("img").forEach((image) => fireEvent.load(image));
  await user.click(dialog.getByRole("button", { name: videoProduct.evidence }));
  expect(dialog.queryByText(videoProduct.missing)).toBeNull();
  await user.click(dialog.getAllByRole("combobox")[1]);
  await user.click(await screen.findByRole("option", { name: "Photo 2" }));
  expect(dialog.getByText(videoProduct.missing)).toBeVisible();
  await user.click(dialog.getByRole("button", { name: videoSources.save }));
  expect(run).toHaveBeenCalledExactlyOnceWith({
    action: "product",
    version: "q",
    facts: {},
    views: [
      sources.views[0],
      { shotId: "b", imageId: "second", frontOnly: true },
    ],
  });
});

it("keeps older host decisions and never promotes an unverified source to production", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const run = vi.fn();
  const show = (q: VideoBudgetState) => (
    <VideoPreview
      plan={lesson}
      scope={scope}
      quote={q}
      run={run}
      disabled={false}
    />
  );
  const view = render(show({ ...quote, product: { ...product, facts: {} } }));
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoProduct.edit }),
  );
  expect(
    screen.getByRole("textbox", { name: en.assistant.videoProduct.shape }),
  ).toBeVisible();
  await user.keyboard("{Escape}");
  view.rerender(
    show({ ...quote, version: "new", product: sources, review: frames }),
  );
  expect(
    screen.queryByRole("button", { name: en.assistant.videoProduction.review }),
  ).toBeNull();
  expect(
    screen.getByRole("button", { name: "Review source photos" }),
  ).toBeVisible();
  expect(run).not.toHaveBeenCalled();
});

it("keeps a front-view restriction without photos and avoids claiming photo reuse for an original brand script", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const run = vi.fn();
  const show = (q: VideoBudgetState) => (
    <VideoPreview
      plan={{ ...lesson, title: "Brand motion" }}
      scope={scope}
      quote={q}
      run={run}
      disabled={false}
    />
  );
  const empty = { ...quote, inputIds: [], product: undefined };
  const view = render(show(empty));
  expect(screen.queryByText(en.assistant.videoPreview.local)).toBeNull();
  expect(
    screen.queryByRole("button", { name: en.assistant.videoProduct.edit }),
  ).toBeNull();
  const views = sources.views.map((v) => ({ ...v, imageId: null }));
  const ai = {
    ...empty,
    generateFrames: true,
    previewModel: "model",
    previewUsd: "0.1",
  };
  const w = en.assistant;
  view.rerender(show(ai));
  expect(
    screen.queryByRole("button", { name: w.videoPreview.useLocal }),
  ).toBeNull();
  const reference = {
    ...ai,
    inputIds: ["clip"],
    product: { ...sources, photos: [], views },
  };
  view.rerender(show(reference));
  expect(
    screen.queryByRole("button", { name: w.videoPreview.useLocal }),
  ).toBeNull();
  expect(screen.getByText(w.videoAngles.required)).toBeVisible();
  await user.click(screen.getByRole("button", { name: w.videoAngles.edit }));
  const dialog = within(screen.getByRole("dialog"));
  expect(dialog.getByText(w.videoAngles.help)).toBeVisible();
  expect(dialog.getByText(en.assistant.videoSources.front)).toBeVisible();
  expect(dialog.queryByRole("textbox")).toBeNull();
  expect(
    dialog.queryByRole("button", { name: en.assistant.videoProduct.evidence }),
  ).toBeNull();
  expect(run).not.toHaveBeenCalled();
  await user.click(dialog.getByRole("button", { name: w.videoAngles.save }));
  expect(run).toHaveBeenCalledExactlyOnceWith({
    action: "product",
    version: "q",
    facts: {},
    views,
  });
  view.rerender(
    show({
      ...reference,
      version: "checked",
      product: { ...reference.product, verified: true },
    }),
  );
  expect(screen.getByText(w.videoAngles.verified)).toBeVisible();
  expect(screen.queryByText(w.videoSources.verified)).toBeNull();
});

it("keeps the shot's narrative purpose in product review, preview approval and frame captions", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const run = vi.fn();
  const purpose = "Reveal the contour";
  const withPurpose = {
    ...plan,
    shots: [
      { ...plan.shots[0], purpose, sellingPoint: undefined },
      plan.shots[1],
    ],
  };
  const renderPreview = (
    q: React.ComponentProps<typeof VideoPreview>["quote"],
  ) => (
    <VideoPreview
      scope={scope}
      plan={withPurpose}
      quote={q}
      disabled={false}
      run={run}
    />
  );
  const ui = render(renderPreview(quote));
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoProduct.edit }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent(purpose);
  await user.keyboard("{Escape}");
  const verified = {
    ...quote,
    version: "verified",
    product: { ...product, verified: true },
  };
  ui.rerender(renderPreview(verified));
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoPreview.title }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent(purpose);
  await user.keyboard("{Escape}");
  ui.rerender(
    renderPreview({
      ...verified,
      review: {
        state: "paused",
        spentUsd: "0",
        frames: [{ shotId: "a", attachmentId: "image" }],
      },
    }),
  );
  expect(screen.getByRole("figure")).toHaveTextContent(purpose);
  expect(run).not.toHaveBeenCalled();
});

it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "confirms editable facts before preview and preserves the front-facing revision in %s",
  async (lang, locale) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const w = locale.assistant.videoProduct;
    const run = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    const ui = (q: typeof quote) => (
      <VideoPreview
        plan={plan}
        scope={scope}
        quote={q}
        run={run}
        disabled={false}
      />
    );
    const v = render(ui(quote));
    const preview = () =>
      screen.getByRole("button", { name: locale.assistant.videoPreview.title });
    expect(
      screen.queryByRole("button", {
        name: locale.assistant.videoPreview.title,
      }),
    ).toBeNull();
    const edit = screen.getByRole("button", { name: w.edit });
    edit.focus();
    await user.keyboard("{Enter}");
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getAllByRole("img")[1].getAttribute("src")).toContain(
      "/s/second/product/m/q?",
    );
    expect(dialog.getByText(w.front)).toBeVisible();
    const save = dialog.getByRole("button", { name: w.save });
    expect(save).toBeDisabled();
    fireEvent.load(dialog.getAllByRole("img")[0]);
    expect(save).toBeDisabled();
    fireEvent.load(dialog.getAllByRole("img")[1]);
    expect(save).toBeEnabled();
    const field = dialog.getByRole("textbox", { name: w.material });
    await user.clear(field);
    await user.type(field, "frosted glass");
    expect(run).not.toHaveBeenCalled();
    await user.click(dialog.getByRole("button", { name: w.save }));
    const facts = { ...product.facts, material: "frosted glass" };
    expect(run).toHaveBeenCalledWith({
      action: "product",
      version: "q",
      facts,
      views: product.views,
    });
    v.rerender(
      ui({
        ...quote,
        version: "r",
        product: { ...product, verified: true, facts },
      }),
    );
    await user.click(preview());
    expect(screen.queryByText(/reveal the back label/)).toBeNull();
    expect(screen.getByRole("dialog")).toHaveTextContent(w.front);
    expect(screen.getByRole("dialog")).toHaveTextContent("frosted glass");
    expect(run).toHaveBeenCalledOnce();
  },
);
