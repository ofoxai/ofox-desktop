import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import type { VideoBudgetState } from "@/lib/api/videoBudget";
import { VideoBudget } from "@/components/assistant/VideoBudget";
import { VideoPreview } from "@/components/assistant/VideoPreview";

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
const plan = {
  title: "Glass",
  apex: "ofox.io",
  shots: ["s1", "s2"].map((id) => ({
    id,
    duration: 5,
    composition: "Bottle " + id,
    camera: "Push",
    productionHint: "push" as const,
  })),
};
const quote: VideoBudgetState = {
  version: "one",
  quotedAt: 1000,
  inputIds: [],
  rows: plan.shots.map(({ id }) => ({
    shotId: id,
    selected: null,
    requestedModel: null,
    issue: "noMatch",
    options: [],
  })),
  planningUsd: "0.01",
  previewModel: "test/image",
  previewUsd: "0.04",
  videoUsd: "0",
  firstUsd: "0.05",
  reserveUsd: "0",
  limitUsd: "0.01",
  customLimit: true,
  belowEstimate: true,
  complete: false,
};
const images = [
  { id: "first", name: "Glass.png" },
  { id: "second", name: "Label.png" },
];
const product = {
  required: false,
  verified: false,
  photos: ["first"],
  facts: {},
  views: plan.shots.map(({ id }) => ({
    shotId: id,
    imageId: "first",
    frontOnly: false,
  })),
};
const run = vi.fn().mockResolvedValue(undefined);
const preview = (state: VideoBudgetState = quote) => (
  <VideoPreview
    scope={scope}
    plan={plan}
    quote={state}
    disabled={false}
    run={run}
  />
);
const button = (name: string) => screen.getByRole("button", { name });
const bind = "Use my images";
const confirm = "Confirm opening frames";
beforeEach(async () => {
  HTMLElement.prototype.scrollIntoView = vi.fn();
  invoke.mockReset();
  run.mockClear();
  for (const [language, data] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(language, "translation", data, true, true);
  await i18n.changeLanguage("en");
});

it("uses only explicitly reviewed project images, then offers local motion even without any cloud options", async () => {
  const user = userEvent.setup();
  const frames = [
    { shotId: "s1", attachmentId: "second" },
    { shotId: "s2", attachmentId: "first" },
  ];
  invoke
    .mockResolvedValueOnce({
      ...quote,
      previewModel: null,
      previewUsd: null,
      planningUsd: null,
    })
    .mockResolvedValueOnce({ images: [images[0]] })
    .mockResolvedValueOnce({ images })
    .mockResolvedValueOnce({
      ...quote,
      version: "two",
      previewModel: null,
      previewUsd: "0",
      review: { state: "ready", spentUsd: "0", frames },
    });
  render(<VideoBudget plan={plan} scope={scope} />);
  await user.click(button("Models & budget"));
  await user.click(await screen.findByRole("button", { name: bind }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
    request: { ...scope, action: "inspect" },
  });
  expect(screen.getByText("Shots without images · 2")).toBeInTheDocument();
  expect(button(confirm)).toBeDisabled();
  await user.click(button("Import image for shot 1"));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
    request: { ...scope, action: "importImage" },
  });
  const img = screen.getByAltText("Opening frame for shot 1");
  expect(img.getAttribute("src")).toContain(
    "/sid/second/product/mid/one?owner=owner&generation=5",
  );
  fireEvent.load(img);
  expect(screen.getByText("Shots without images · 1")).toBeInTheDocument();
  await user.click(button("Use for remaining shots"));
  expect(
    screen.getByRole("combobox", { name: "Project image for shot 1" }),
  ).toHaveFocus();
  expect(button(confirm)).toBeDisabled();
  fireEvent.load(screen.getByAltText("Opening frame for shot 2"));
  expect(button(confirm)).toBeEnabled();
  await user.click(
    screen.getByRole("combobox", { name: "Project image for shot 2" }),
  );
  await user.click(screen.getByRole("option", { name: /Glass.png/ }));
  expect(button(confirm)).toBeDisabled();
  fireEvent.load(screen.getByAltText("Opening frame for shot 2"));
  expect(invoke).toHaveBeenCalledTimes(3);
  await user.click(button(confirm));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: { ...scope, version: "one", action: "bindFrames", frames },
  });
  expect(button("Set local motion for shot 1")).toBeEnabled();
  expect(
    screen.getByRole("heading", { name: "Review keyframes" }),
  ).toHaveFocus();
  expect(
    screen.getAllByRole("button", { name: "Edit opening frame" }),
  ).toHaveLength(2);
  expect(button("Review production")).toBeDisabled();
});

it("keeps the selection on a cancelled file picker and can explicitly reuse a single image for every shot", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce({ images: [] })
    .mockResolvedValueOnce({ images })
    .mockResolvedValueOnce(null);
  render(preview());
  await user.click(button(bind));
  await user.click(button("Import image for shot 2"));
  fireEvent.load(screen.getByAltText("Opening frame for shot 2"));
  await user.click(button("Import image for shot 2"));
  await user.click(button("Use for remaining shots"));
  fireEvent.load(screen.getByAltText("Opening frame for shot 1"));
  expect(run).not.toHaveBeenCalled();
  await user.click(button(confirm));
  expect(run).toHaveBeenCalledExactlyOnceWith({
    action: "bindFrames",
    version: "one",
    frames: plan.shots.map(({ id }) => ({
      shotId: id,
      attachmentId: "second",
    })),
  });
});

it("keeps the assignments on a failed bind and retries only when explicitly requested", async () => {
  const user = userEvent.setup();
  const frames = plan.shots.map(({ id }) => ({
    shotId: id,
    attachmentId: "first",
  }));
  invoke
    .mockResolvedValueOnce(quote)
    .mockResolvedValueOnce({ images: [] })
    .mockResolvedValueOnce({ images: [images[0]] })
    .mockRejectedValueOnce("assistant_video_cut_failed")
    .mockResolvedValueOnce({
      ...quote,
      version: "two",
      previewModel: null,
      previewUsd: "0",
      review: { state: "ready", spentUsd: "0", frames },
    });
  render(<VideoBudget plan={plan} scope={scope} />);
  await user.click(button("Models & budget"));
  await user.click(await screen.findByRole("button", { name: bind }));
  await user.click(button("Import image for shot 1"));
  fireEvent.load(screen.getByAltText("Opening frame for shot 1"));
  await user.click(button("Use for remaining shots"));
  fireEvent.load(screen.getByAltText("Opening frame for shot 2"));
  await user.click(button(confirm));
  expect(screen.getByRole("dialog")).toHaveTextContent(
    en.assistant.errors.videoCutFailed,
  );
  expect(screen.getAllByRole("img")).toHaveLength(2);
  expect(invoke).toHaveBeenCalledTimes(4);
  await user.click(button(confirm));
  expect(invoke).toHaveBeenCalledTimes(5);
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: { ...scope, action: "bindFrames", version: "one", frames },
  });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("drops late imports on cancel and discards the dialog when the quote changes", async () => {
  const user = userEvent.setup();
  let finish!: (result: unknown) => void;
  invoke
    .mockResolvedValueOnce({ images: [] })
    .mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    )
    .mockResolvedValueOnce({ images: [] });
  const { rerender } = render(preview());
  await user.click(button(bind));
  await user.click(button("Import image for shot 1"));
  await user.keyboard("{Escape}");
  await waitFor(() => expect(button(bind)).toHaveFocus());
  await user.keyboard("{Enter}");
  finish({ images });
  expect(
    await screen.findByText("Shots without images · 2"),
  ).toBeInTheDocument();
  expect(screen.queryByRole("img")).toBeNull();
  rerender(preview({ ...quote, version: "two" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(run).not.toHaveBeenCalled();
});

it("blocks binding on unreadable frames, unfinished source checks, active reviews or filming", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce({ images: [] })
    .mockResolvedValueOnce({ images });
  const review = { state: "declined" as const, spentUsd: "0", frames: [] };
  const { rerender } = render(preview({ ...quote, review }));
  await user.click(button(bind));
  await user.click(button("Import image for shot 1"));
  fireEvent.load(screen.getByAltText("Opening frame for shot 1"));
  await user.click(button("Use for remaining shots"));
  const failed = screen.getByAltText("Opening frame for shot 2");
  fireEvent.error(failed);
  expect(screen.getByRole("alert")).toHaveTextContent(
    en.assistant.videoPreview.missing,
  );
  expect(button(confirm)).toBeDisabled();
  await user.click(button("Reload image for shot 2"));
  const reloaded = screen.getByAltText("Opening frame for shot 2");
  expect(reloaded).not.toBe(failed);
  expect(reloaded.getAttribute("src")).toBe(failed.getAttribute("src"));
  expect(button(confirm)).toBeDisabled();
  fireEvent.load(reloaded);
  expect(button(confirm)).toBeEnabled();
  expect(invoke).toHaveBeenCalledTimes(2);
  for (const state of [
    { product: { ...product, photos: [], required: true } },
    { review: { ...review, state: "paused" as const } },
    { review: { ...review, spentUsd: "0.01" } },
    {
      review: { ...review, frames: [{ shotId: "s1", attachmentId: "first" }] },
    },
    { filming: { state: "paused", jobs: [] } },
  ]) {
    rerender(preview({ ...quote, ...state }));
    expect(screen.queryByRole("button", { name: bind })).toBeNull();
  }
  expect(run).not.toHaveBeenCalled();
});

it("allows existing originals through missing model and limit checks only for a free local preview", async () => {
  const user = userEvent.setup();
  const { rerender } = render(preview({ ...quote, product }));
  expect(screen.queryByRole("button", { name: bind })).toBeNull();
  expect(button("Review storyboard")).toBeDisabled();
  rerender(preview({ ...quote, product, previewUsd: "0" }));
  expect(button("Review storyboard")).toBeDisabled();
  rerender(preview({ ...quote, product, previewUsd: "0", previewModel: null }));
  await user.click(button("Review storyboard"));
  await user.click(button("Create previews only"));
  expect(run).toHaveBeenCalledWith({ action: "preview", version: "one" });
});
