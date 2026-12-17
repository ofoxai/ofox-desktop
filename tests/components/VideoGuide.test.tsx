import { render, screen, fireEvent, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import { VideoPreview } from "@/components/assistant/VideoPreview";
import { VideoBudget } from "@/components/assistant/VideoBudget";
import type { VideoBudgetState } from "@/lib/api/videoBudget";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const words = en.assistant.videoGuide;
const authority = {
  sessionId: "sid",
  expectedOwner: "me",
  expectedGeneration: 4,
  messageId: "mid",
};
const plan = {
  title: "Travel",
  apex: "ofox.io",
  shots: ["a", "b"].map((id) => ({
    id,
    sellingPoint: "Glass",
    camera: "Push",
    composition: "Portrait",
    duration: 5,
  })),
};
const review = {
  state: "ready" as const,
  frames: plan.shots.map((s) => ({
    shotId: s.id,
    attachmentId: s.id + "-frame",
  })),
  spentUsd: "0.1",
};
const quote = (supportsGuide = true): VideoBudgetState => ({
  version: "ver",
  rows: plan.shots.map((shot) => ({
    shotId: shot.id,
    selected: {
      model: "demo",
      resolution: "480p",
      aspectRatio: "9:16",
      generateAudio: false,
      costUsd: "0.25",
      supportsGuide,
    },
    options: [],
    issue: null,
    requestedModel: null,
  })),
  planningUsd: "0.12",
  videoUsd: "0.5",
  firstUsd: "0.72",
  limitUsd: "1",
  reserveUsd: "0.28",
  previewModel: null,
  previewUsd: "0.1",
  inputIds: [],
  quotedAt: 1,
  customLimit: true,
  belowEstimate: false,
  complete: true,
  review,
});
const preview = {
  id: "prev",
  name: "take.mp4",
  shotId: "a",
  seconds: 5,
  scene: { shape: "bottle", camera: "push" },
  digest: "a".repeat(64),
};
const run = vi.fn();
function mount(q = quote()) {
  return render(
    <VideoPreview
      scope={authority}
      quote={q}
      plan={plan}
      disabled={false}
      run={run}
    />,
  );
}
beforeEach(async () => {
  HTMLElement.prototype.scrollIntoView = vi.fn();
  invoke.mockReset().mockResolvedValue({
    previews: [preview, { ...preview, shotId: "b", id: "other" }],
    sources: [],
    outputs: [],
  });
  run.mockReset();
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
});
it("requires an explicit local take and all reviewed images before a single unknown-price reference request", async () => {
  const user = userEvent.setup();
  mount();
  const button = screen.getByRole("button", {
    name: "Use Blender motion for shot 1",
  });
  expect(invoke).not.toHaveBeenCalled();
  await user.click(button);
  expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
    request: { ...authority, action: "inspect" },
  });
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.getByText(/ofox.io/)).toBeVisible();
  expect(dialog.getByText(words.unknown)).toBeVisible();
  const send = dialog.getByRole("button", { name: words.submit });
  expect(send).toBeDisabled();
  const player = dialog.getByLabelText(words.choose, { selector: "video" });
  expect(player.getAttribute("src")).toContain("/prev?");
  fireEvent.loadedData(player);
  const imgs = dialog.getAllByRole("img");
  expect(imgs).toHaveLength(2);
  fireEvent.load(imgs[0]);
  expect(send).toBeDisabled();
  fireEvent.load(imgs[1]);
  await user.click(dialog.getByRole("switch", { name: words.check }));
  expect(run).not.toHaveBeenCalled();
  await user.click(send);
  expect(run).toHaveBeenCalledExactlyOnceWith({
    action: "produceGuided",
    version: "ver",
    guide: {
      shotId: "a",
      previewId: "prev",
      model: "demo",
      apex: "ofox.io",
      digest: preview.digest,
      acceptUnknownCost: true,
    },
  });
});
it("cannot approve unsupported video references or a different shot's preview", async () => {
  const user = userEvent.setup();
  const ui = mount(quote(false));
  const button = () =>
    screen.getByRole("button", { name: "Use Blender motion for shot 1" });
  await user.click(button());
  expect(await screen.findByText(words.unsupported)).toBeVisible();
  expect(invoke).not.toHaveBeenCalled();
  ui.unmount();
  invoke.mockResolvedValueOnce({ previews: [{ ...preview, shotId: "b" }] });
  mount();
  await user.click(button());
  expect(await screen.findByText(words.empty)).toBeVisible();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(run).not.toHaveBeenCalled();
});
it("requires fresh consent after changing takes and closes the review on a version change", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    previews: [
      preview,
      { ...preview, id: "two", name: "two.mp4", digest: "b".repeat(64) },
    ],
  });
  const view = mount();
  await user.click(
    screen.getByRole("button", { name: "Use Blender motion for shot 1" }),
  );
  const dialog = within(await screen.findByRole("dialog"));
  const player = () =>
    dialog.getByLabelText(words.choose, { selector: "video" });
  fireEvent.loadedData(player());
  dialog.getAllByRole("img").forEach((el) => fireEvent.load(el));
  const check = () => dialog.getByRole("switch", { name: words.check });
  await user.click(check());
  expect(check()).toBeChecked();
  await user.click(dialog.getByRole("combobox", { name: words.choose }));
  await user.click(await screen.findByRole("option", { name: /^take.mp4/ }));
  expect(player().getAttribute("src")).toContain("/prev?");
  expect(check()).not.toBeChecked();
  expect(check()).toBeDisabled();
  fireEvent.loadedData(player());
  expect(check()).toBeEnabled();
  view.rerender(
    <VideoPreview
      scope={authority}
      quote={{ ...quote(), version: "new" }}
      plan={plan}
      disabled={false}
      run={run}
    />,
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(run).not.toHaveBeenCalled();
});
it("allows only the next shot after a settled receipt and leaves an uncertain request blocked", () => {
  const guide = {
    shotId: "a",
    previewId: "prev",
    digest: preview.digest,
    model: "demo",
    apex: "ofox.io",
    acceptUnknownCost: true as const,
  };
  const completed = {
    guide,
    status: "completed",
    shotId: "a",
    costUsd: "0.25",
    heldUsd: "0",
    outputId: "out",
  };
  const q = { ...quote(), filming: { state: "paused", jobs: [completed] } };
  const view = mount(q);
  expect(
    screen.getByRole("button", { name: "Use Blender motion for shot 2" }),
  ).toBeEnabled();
  expect(
    screen.getByText(words.loaded.replace("{{name}}", "Blender")),
  ).toBeVisible();
  view.unmount();
  mount({
    ...q,
    filming: {
      state: "paused",
      jobs: [{ ...completed, costUsd: null, status: "paused", outputId: null }],
    },
  });
  expect(
    screen.queryByRole("button", { name: /Use Blender motion/ }),
  ).toBeNull();
  expect(screen.getByText(words.uncertain)).toBeVisible();
  expect(run).not.toHaveBeenCalled();
});
it.each([
  ["orbit", "still"],
  ["crane", "still"],
  ["push", "spin"],
])(
  "requires real product views when the %s take includes %s",
  async (camera, motion) => {
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce({
      previews: [
        { ...preview, scene: { shape: "model", camera, model: { motion } } },
      ],
    });
    mount();
    await user.click(
      screen.getByRole("button", { name: "Use Blender motion for shot 1" }),
    );
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.loadedData(
      dialog.getByLabelText(words.choose, { selector: "video" }),
    );
    dialog.getAllByRole("img").forEach((el) => fireEvent.load(el));
    const confirm = dialog.getByRole("switch", { name: words.check });
    expect(confirm).toBeDisabled();
    await user.click(dialog.getByRole("switch", { name: words.views }));
    await user.click(confirm);
    await user.click(dialog.getByRole("button", { name: words.submit }));
    expect(run).toHaveBeenCalledWith(
      expect.objectContaining({
        guide: expect.objectContaining({ confirmViews: true }),
      }),
    );
  },
);
it("asks about visible source angles for a lesson while retaining both motion confirmations", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    previews: [{ ...preview, scene: { shape: "box", camera: "orbit" } }],
  });
  const lesson = {
    ...plan,
    script: {
      beats: [
        {
          startMs: 0,
          endMs: 10000,
          purpose: "Show depth",
          change: "Notice the shadows",
        },
      ],
      rows: [
        { startMs: 0, endMs: 10000, visual: "Light the box", silence: true },
      ],
    },
    shots: plan.shots.map((s) => ({
      ...s,
      sellingPoint: undefined,
      purpose: "Find the shadow",
    })),
  };
  const product = {
    facts: {},
    sourcesOnly: true,
    photos: ["first"],
    verified: true,
    required: true,
    views: plan.shots.map((s) => ({
      shotId: s.id,
      imageId: "first",
      frontOnly: false,
    })),
  };
  render(
    <VideoPreview
      scope={authority}
      quote={{ ...quote(), product }}
      plan={lesson}
      disabled={false}
      run={run}
    />,
  );
  await user.click(
    screen.getByRole("button", { name: "Use Blender motion for shot 1" }),
  );
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.queryByText(words.views)).toBeNull();
  fireEvent.loadedData(
    dialog.getByLabelText(words.choose, { selector: "video" }),
  );
  dialog.getAllByRole("img").forEach((el) => fireEvent.load(el));
  const labels = en.assistant.videoSources;
  const confirm = dialog.getByRole("switch", { name: labels.check });
  expect(confirm).toBeDisabled();
  await user.click(dialog.getByRole("switch", { name: labels.views }));
  expect(confirm).toBeEnabled();
  expect(dialog.getByRole("button", { name: words.submit })).toBeDisabled();
  expect(run).not.toHaveBeenCalled();
});
it("offers cancellation during a guided POST only after the next reservation replaces the previous pause", async () => {
  const user = userEvent.setup();
  const completed = {
    status: "completed",
    shotId: "a",
    costUsd: "0.25",
    heldUsd: "0",
    outputId: "out",
  };
  const q = { ...quote(), filming: { state: "paused", jobs: [completed] } };
  const jobs = [completed, { status: "submitting", shotId: "b", heldUsd: "" }];
  const state = {
    ...q,
    version: "waiting",
    filming: { state: "submitting", jobs },
  };
  let finish!: (v: unknown) => void;
  invoke
    .mockReset()
    .mockResolvedValueOnce(q)
    .mockResolvedValueOnce({ previews: [{ ...preview, shotId: "b" }] })
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce(q)
    .mockResolvedValueOnce(state)
    .mockResolvedValue({
      ...state,
      version: "stop",
      filming: { state: "cancelling", jobs },
    });
  render(<VideoBudget scope={authority} plan={plan} />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(
    await screen.findByRole("button", {
      name: "Use Blender motion for shot 2",
    }),
  );
  const dialog = within(await screen.findByRole("dialog"));
  fireEvent.loadedData(
    dialog.getByLabelText(words.choose, { selector: "video" }),
  );
  dialog.getAllByRole("img").forEach((el) => fireEvent.load(el));
  await user.click(dialog.getByRole("switch", { name: words.check }));
  await user.click(dialog.getByRole("button", { name: words.submit }));
  await screen.findByText(/Submitting/, {}, { timeout: 2600 });
  await user.click(screen.getByRole("button", { name: "Cancel production" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: { ...authority, action: "cancel", version: "waiting" },
  });
  finish(state);
  expect(
    await screen.findByText(/Remote cancellation is unconfirmed/),
  ).toBeVisible();
});
