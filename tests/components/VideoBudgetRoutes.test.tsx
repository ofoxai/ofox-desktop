import { render, screen, within, fireEvent } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, it, expect, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoBudget } from "@/components/assistant/VideoBudget";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<typeof import("@tauri-apps/api/core")>()),
  invoke,
}));
const scope = {
  sessionId: "sid",
  messageId: "mid",
  expectedOwner: "owner",
  expectedGeneration: 5,
};
const choice = {
  model: "chosen/video",
  resolution: "480p",
  aspectRatio: "9:16",
  generateAudio: false,
  costUsd: "0.09",
};
const plan = {
  title: "Glass",
  apex: "ofox.io",
  shots: ["s1", "s2"].map((id, i) => ({
    id,
    model: choice.model,
    duration: 5,
    composition: "Bottle",
    camera: "Push",
    productionHint: i === 0 ? ("push" as const) : ("cloud" as const),
  })),
};
const rows = plan.shots.map(({ id }) => ({
  shotId: id,
  requestedModel: choice.model,
  selected: choice,
  options: [choice, { ...choice, model: "other/video", costUsd: "0.02" }],
}));
const review = {
  state: "ready",
  spentUsd: "0.02",
  frames: rows.map(({ shotId }) => ({
    shotId,
    attachmentId: "frame-" + shotId,
  })),
};
const quote = {
  version: "one",
  firstUsd: "0.2",
  reserveUsd: "0.04",
  limitUsd: "0.24",
  complete: true,
  videoUsd: "0.18",
  rows,
  planningUsd: "0",
  previewUsd: "0.02",
  previewModel: "test/image",
  quotedAt: 1000,
};
const motion = { kind: "push", zoom: 125, x: 50, y: 50 };
const ambient = { kind: "ambient", zoom: 100, x: 50, y: 50 };
const local = {
  ...rows[0],
  localMotion: motion,
  selected: {
    ...choice,
    model: "local/photo-motion",
    resolution: "source",
    costUsd: "0",
  },
};
const mixed = {
  ...quote,
  version: "two",
  review,
  rows: [local, rows[1]],
  videoUsd: "0.09",
  firstUsd: "0.11",
};
beforeEach(async () => {
  invoke.mockReset();
  for (const [language, data] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(language, "translation", data, true, true);
  await i18n.changeLanguage("en");
});

async function openBudget() {
  const user = userEvent.setup();
  render(<VideoBudget plan={plan} scope={scope} />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  return user;
}

it("keeps explicit models until a recommendation is applied, and restores just that shot on request", async () => {
  const ready = { ...quote, review };
  invoke
    .mockResolvedValueOnce(ready)
    .mockResolvedValueOnce(mixed)
    .mockResolvedValueOnce(ready);
  const user = await openBudget();
  expect(screen.getAllByText(/chosen\/video · 480p/)).toHaveLength(2);
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(
    screen.getByRole("button", { name: "Use suggestion · Push in" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...scope,
      version: "one",
      action: "route",
      shotId: "s1",
      motion,
    },
  });
  expect(screen.queryByText(/local\/photo-motion/)).toBeNull();
  expect(
    screen.queryByRole("button", { name: /Blender motion for shot 1/ }),
  ).toBeNull();
  expect(screen.getAllByRole("button", { name: "Add end frame" })).toHaveLength(
    1,
  );
  await user.click(screen.getByRole("button", { name: "Restore cloud model" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...scope,
      version: "two",
      action: "route",
      shotId: "s1",
      motion: null,
    },
  });
});

it("lets the user tune a source photo before review, including focus by keyboard", async () => {
  const before = {
    ...quote,
    previewModel: null,
    previewUsd: "0",
    product: {
      photos: ["photo"],
      views: rows.map(({ shotId }) => ({
        shotId,
        imageId: "photo",
        frontOnly: true,
      })),
      facts: {},
      required: true,
      verified: true,
    },
  };
  invoke.mockResolvedValue(before);
  const user = await openBudget();
  const edit = screen.getByRole("button", {
    name: "Set local motion for shot 1",
  });
  await user.click(edit);
  await user.keyboard("{Escape}");
  expect(edit).toHaveFocus();
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(edit);
  const dialog = within(screen.getByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: "Pull back" }));
  expect(dialog.getByRole("img")).toHaveAttribute(
    "src",
    expect.stringContaining(
      "/sid/photo/product/mid/one?owner=owner&generation=5",
    ),
  );
  dialog.getByRole("button", { name: /Pick a focal point/ }).focus();
  await user.keyboard("{ArrowRight}");
  expect(dialog.getByRole("slider", { name: "Horizontal focus" })).toHaveValue(
    "51",
  );
  fireEvent.change(dialog.getByRole("slider", { name: "Magnification" }), {
    target: { value: "160" },
  });
  await user.click(dialog.getByRole("button", { name: "Apply to this shot" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...scope,
      version: "one",
      action: "route",
      shotId: "s1",
      motion: { kind: "pull", zoom: 160, x: 51, y: 50 },
    },
  });
});

it("applies a suggested local edge glow only after a click and reviews it without a zoom", async () => {
  invoke.mockResolvedValueOnce({ ...quote, review }).mockResolvedValueOnce({
    ...mixed,
    rows: [{ ...local, localMotion: ambient }, rows[1]],
  });
  const user = userEvent.setup();
  render(
    <VideoBudget
      plan={{
        ...plan,
        shots: [{ ...plan.shots[0], productionHint: "ambient" }, plan.shots[1]],
      }}
      scope={scope}
    />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(screen.getAllByText(/chosen\/video · 480p/)).toHaveLength(2);
  await user.click(
    screen.getByRole("button", { name: "Use suggestion · Edge glow" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...scope,
      version: "one",
      action: "route",
      shotId: "s1",
      motion: ambient,
    },
  });
  await user.click(screen.getByRole("button", { name: "Review production" }));
  const modal = screen.getByRole("dialog");
  expect(modal).toHaveTextContent("Local · Edge glow");
  expect(modal).toHaveTextContent(en.assistant.videoRoute.ambientDetail);
  expect(modal).not.toHaveTextContent("Zoom 100%");
  expect(modal).toHaveTextContent("Cloud · chosen/video");
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("clears zoom and focus for edge glow and restores valid defaults on leaving it", async () => {
  invoke.mockResolvedValue({ ...quote, review });
  const user = await openBudget();
  await user.click(
    screen.getByRole("button", { name: "Set local motion for shot 1" }),
  );
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.change(dialog.getByRole("slider", { name: "Magnification" }), {
    target: { value: "180" },
  });
  fireEvent.change(dialog.getByRole("slider", { name: "Vertical focus" }), {
    target: { value: "28" },
  });
  const glow = dialog.getByRole("button", { name: "Edge glow" });
  glow.focus();
  await user.keyboard("{Enter}");
  expect(glow).toHaveAttribute("aria-pressed", "true");
  expect(dialog.queryByRole("slider")).toBeNull();
  expect(
    dialog.queryByRole("button", { name: /Pick a focal point/ }),
  ).toBeNull();
  expect(dialog.getByText(en.assistant.videoRoute.ambientDetail)).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "Pull back" }));
  expect(dialog.getByRole("slider", { name: "Magnification" })).toHaveValue(
    "125",
  );
  expect(dialog.getByRole("slider", { name: "Vertical focus" })).toHaveValue(
    "50",
  );
  await user.click(glow);
  await user.click(dialog.getByRole("button", { name: "Apply to this shot" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...scope,
      version: "one",
      action: "route",
      shotId: "s1",
      motion: ambient,
    },
  });
});

it("points both motion guides and the single-request exception to the next cloud shot", async () => {
  invoke.mockResolvedValue({
    ...mixed,
    complete: false,
    rows: [local, { ...rows[1], selected: { ...choice, costUsd: null } }],
  });
  const user = await openBudget();
  expect(
    screen.getByRole("button", { name: "Use Blender motion for shot 2" }),
  ).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Review production" }));
  const dialog = within(screen.getByRole("dialog"));
  dialog.getAllByRole("img").forEach((frame) => fireEvent.load(frame));
  await user.click(
    dialog.getByRole("button", { name: /approve only shot 2.*chosen\/video/i }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: { ...scope, version: "two", action: "produceOnce" },
  });
});

it.each([
  ["zh", zh],
  ["en", en],
  ["ja", ja],
] as const)(
  "distinguishes aligned from misaligned local cuts in %s",
  async (lang, locale) => {
    await i18n.changeLanguage(lang);
    const project = {
      ...mixed,
      review: {
        ...review,
        frames: review.frames.map((f) => ({ ...f, attachmentId: "same" })),
      },
    };
    const pull = {
      ...local,
      shotId: "s2",
      localMotion: { ...motion, kind: "pull" },
    };
    invoke
      .mockResolvedValueOnce({ ...project, rows: [local, pull] })
      .mockResolvedValueOnce({
        ...project,
        version: "three",
        rows: [local, { ...pull, localMotion: { ...pull.localMotion, x: 10 } }],
      });
    const user = userEvent.setup();
    const { container } = render(<VideoBudget plan={plan} scope={scope} />);
    const open = screen.getByRole("button", {
      name: locale.assistant.budget.title,
    });
    await user.click(open);
    expect(container).toHaveTextContent(
      i18n.t("assistant.videoRoute.aligned", { from: 1, to: 2 }),
    );
    expect(screen.queryByRole("button", { name: /Blender/ })).toBeNull();
    await user.click(open);
    await user.click(open);
    expect(container).toHaveTextContent(
      i18n.t("assistant.videoRoute.jump", { from: 1, to: 2 }),
    );
    expect(container).not.toHaveTextContent("assistant.videoRoute");
    expect(container).not.toHaveTextContent("local/photo-motion");
  },
);

it.each([
  ["AI frames pending", quote],
  [
    "end frame",
    {
      ...quote,
      review: {
        ...review,
        frames: review.frames.map((f) => ({ ...f, endId: "end" })),
      },
    },
  ],
  ["incomplete review", { ...quote, review: { ...review, state: "paused" } }],
])("keeps local motion unavailable for %s", async (_, value) => {
  invoke.mockResolvedValue(value);
  await openBudget();
  expect(screen.getAllByText(/chosen\/video · 480p/)).toHaveLength(2);
  expect(
    screen.queryByRole("button", { name: /Use suggestion|Set local motion/ }),
  ).toBeNull();
});

it("reviews local and cloud routes, cost, frame and mixed edit risk before submitting", async () => {
  invoke.mockResolvedValue(mixed);
  const user = await openBudget();
  await user.click(screen.getByRole("button", { name: "Review production" }));
  const modal = screen.getByRole("dialog");
  expect(modal).toHaveTextContent("Local · Push in");
  expect(modal).toHaveTextContent("Cloud · chosen/video");
  expect(modal).toHaveTextContent("125%");
  expect(modal).toHaveTextContent(/cut from shot 1 to 2/i);
  expect(modal).toHaveTextContent(/\$0\.09/);
  expect(modal).not.toHaveTextContent("local/photo-motion");
  const [a, b] = within(modal).getAllByRole("img");
  expect(a).toHaveAttribute(
    "src",
    expect.stringContaining("/sid/frame-s1?owner=owner&generation=5"),
  );
  const approve = within(modal).getByRole("button", {
    name: "Approve video production",
  });
  fireEvent.load(b);
  expect(approve).toBeDisabled();
  fireEvent.load(a);
  expect(approve).toBeEnabled();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("keeps local work separate from provider receipts and locks routes after production starts", async () => {
  invoke.mockResolvedValue({
    ...mixed,
    filming: {
      state: "completed",
      jobs: [
        {
          shotId: "s1",
          callId: "local-1",
          status: "completed",
          costUsd: "0",
          heldUsd: "0",
        },
        {
          shotId: "s2",
          callId: "remote",
          status: "completed",
          costUsd: "0.09",
          heldUsd: "0",
        },
      ],
    },
  });
  await openBudget();
  expect(
    screen.queryByRole("button", { name: /Restore cloud|Set local motion/ }),
  ).toBeNull();
  expect(screen.getByText(/Shot 1 · Completed/)).toHaveTextContent(/Local/);
  expect(screen.getAllByText(/Provider reported/)).toHaveLength(1);
  expect(screen.getByText(/Provider reported/)).toHaveTextContent("$0.09");
});

it("keeps cloud guidance visible even without source photos", async () => {
  invoke.mockResolvedValue(quote);
  await openBudget();
  expect(
    screen.getByText(en.assistant.videoRoute.recommendCloud),
  ).toBeVisible();
  expect(screen.getByText(/finish the opening frame preview/)).toBeVisible();
});

it.each([
  ["reordered opening frames", [...review.frames].reverse()],
  [
    "unexpected end frame",
    [{ ...review.frames[0], endId: "end" }, review.frames[1]],
  ],
])("blocks a stale mixed approval with %s", async (_, frames) => {
  invoke.mockResolvedValue({ ...mixed, review: { ...review, frames } });
  await openBudget();
  expect(
    screen.getByRole("button", { name: "Review production" }),
  ).toBeDisabled();
  expect(
    screen.getByRole("button", { name: "Use Blender motion for shot 2" }),
  ).toBeDisabled();
});

it("shows the selected local motion instead of promising a generated camera move on the storyboard and first review", async () => {
  const { VideoStoryboard } =
    await import("@/components/assistant/VideoStoryboard");
  const first = {
    ...mixed,
    review: undefined,
    previewModel: null,
    previewUsd: "0",
    product: {
      photos: ["photo"],
      views: rows.map(({ shotId }) => ({
        shotId,
        imageId: "photo",
        frontOnly: false,
      })),
      facts: {},
      required: false,
      verified: true,
    },
  };
  invoke.mockResolvedValue(first);
  const user = userEvent.setup();
  render(
    <VideoStoryboard
      plan={{
        ...plan,
        script: {
          beats: [],
          rows: [
            {
              startMs: 0,
              endMs: 6000,
              visual: "Orbit the bottle",
              subtitle: "Glass",
              silence: true,
            },
          ],
        },
        shots: [
          {
            ...plan.shots[0],
            purpose: "Introduce the mark",
            sellingPoint: "Two gold rings",
            camera: "Dramatic orbit",
          },
          { ...plan.shots[1], camera: "Reveal the background" },
        ],
      }}
      authority={scope}
      messageId={scope.messageId}
    />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(screen.queryByText("Dramatic orbit")).toBeNull();
  expect(screen.queryByText("Quote AI keyframes")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Review storyboard" }));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("Local · Push in");
  expect(dialog).toHaveTextContent("Introduce the mark");
  expect(dialog).toHaveTextContent("Two gold rings");
  expect(dialog).not.toHaveTextContent("Dramatic orbit");
  const script = dialog.querySelector("details");
  expect(script).not.toHaveTextContent("Orbit the bottle");
  expect(script).toHaveTextContent("Local · Push in");
  expect(script).toHaveTextContent("Reveal the background");
  expect(script).toHaveTextContent("Glass");
  expect(dialog).toHaveTextContent("Cloud · chosen/video");
});
