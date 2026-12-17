import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoPreview } from "@/components/assistant/VideoPreview";
import type { VideoBudgetState } from "@/lib/api/videoBudget";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "owner",
  expectedGeneration: 4,
};
const plan = {
  title: "Bottle",
  shots: ["a", "b"].map((id) => ({
    id,
    duration: 3,
    sellingPoint: id,
    composition: "front",
    camera: "dolly",
  })),
};
const quote: VideoBudgetState = {
  version: "v1",
  quotedAt: 0,
  inputIds: [],
  rows: [],
  planningUsd: "0.01",
  videoUsd: "1",
  previewUsd: "0.04",
  previewModel: "old",
  firstUsd: "1.05",
  reserveUsd: "0.21",
  limitUsd: "1.26",
  customLimit: false,
  belowEstimate: false,
  complete: true,
  review: {
    state: "ready",
    spentUsd: "0.04",
    frames: [
      { shotId: "a", attachmentId: "front", endId: "back" },
      { shotId: "b", attachmentId: "hero" },
    ],
  },
};
beforeEach(async () => {
  invoke.mockReset();
  for (const [lang, locale] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(lang, "translation", locale, true, true);
  await i18n.changeLanguage("en");
});
const run = vi.fn().mockResolvedValue(undefined);
const ui = (q = quote) => (
  <VideoPreview
    scope={scope}
    plan={plan}
    quote={q}
    disabled={false}
    run={run}
  />
);
it("shows all opening and end frames and requires a current explicit approval for a single regeneration", async () => {
  run.mockClear();
  const user = userEvent.setup();
  const view = render(ui());
  expect(screen.getAllByRole("img")).toHaveLength(3);
  expect(screen.getAllByRole("img")[1].getAttribute("src")).toContain("/back?");
  const panel = within(screen.getAllByRole("figure")[1]);
  await user.click(panel.getByRole("button", { name: "Edit opening frame" }));
  const offer = {
    version: "v1",
    shotId: "b",
    edge: "start",
    model: "image/test",
    costUsd: "0.02",
    totalUsd: "1.07",
    limitUsd: "1.26",
    overLimit: false,
  };
  invoke.mockResolvedValueOnce(offer);
  const dialog = () => within(screen.getByRole("dialog"));
  await user.click(dialog().getByRole("button", { name: "Price one frame" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_frame_quote", {
    request: { ...scope, version: "v1", edge: "start", shotId: "b" },
  });
  expect(await dialog().findByText(/image\/test/)).toBeVisible();
  expect(run).not.toHaveBeenCalled();
  view.rerender(ui({ ...quote, version: "v2" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(run).not.toHaveBeenCalled();
  await user.click(panel.getByRole("button", { name: "Edit opening frame" }));
  invoke.mockResolvedValueOnce({ ...offer, version: "v2", overLimit: true });
  await user.click(dialog().getByRole("button", { name: "Price one frame" }));
  expect(
    await dialog().findByRole("button", { name: "Generate this frame" }),
  ).toBeDisabled();
  await user.keyboard("{Escape}");
  await user.click(panel.getByRole("button", { name: "Edit opening frame" }));
  const updated = { ...offer, version: "v2", openingId: "hero" };
  invoke.mockResolvedValueOnce(updated);
  await user.click(dialog().getByRole("button", { name: "Price one frame" }));
  expect(dialog().getByText(/send the opening frame/i)).toBeVisible();
  await user.click(
    await dialog().findByRole("button", { name: "Generate this frame" }),
  );
  expect(run).toHaveBeenCalledOnce();
  expect(run).toHaveBeenCalledWith({
    action: "frame",
    version: "v2",
    edit: {
      shotId: "b",
      edge: "start",
      source: { action: "generate", offer: updated },
    },
  });
});

it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "prevents duplicate frame IDs, imports a replacement and removes an end via keyboard in %s",
  async (lang, locale) => {
    run.mockClear();
    await i18n.changeLanguage(lang);
    const strings = locale.assistant.videoFrame;
    const user = userEvent.setup();
    render(ui());
    const press = async (name: string) => {
      const button = screen.getByRole("button", { name });
      button.focus();
      await user.keyboard("{Enter}");
    };
    await press(strings.addEnd);
    invoke.mockResolvedValueOnce({
      images: [{ id: "hero", name: "Hero.png" }],
    });
    await press(strings.list);
    expect(
      screen.getByRole("button", { name: strings.replace }),
    ).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent(
      locale.assistant.errors.videoFrameDuplicate,
    );
    expect(run).not.toHaveBeenCalled();
    invoke.mockResolvedValueOnce({ images: [{ id: "new", name: "New.jpg" }] });
    await press(strings.pick);
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: { ...scope, action: "importImage" },
    });
    await press(strings.replace);
    expect(run).toHaveBeenCalledWith({
      action: "frame",
      version: "v1",
      edit: {
        shotId: "b",
        edge: "end",
        source: { action: "replace", attachmentId: "new" },
      },
    });
    await press(strings.editEnd);
    await press(strings.remove);
    expect(run).toHaveBeenLastCalledWith({
      action: "frame",
      version: "v1",
      edit: { shotId: "a", edge: "end", source: { action: "remove" } },
    });
  },
);
it("closes all frame editing controls once filming starts", async () => {
  const user = userEvent.setup();
  const v = render(ui());
  await user.click(screen.getByRole("button", { name: "Add end frame" }));
  v.rerender(ui({ ...quote, filming: { state: "queued", jobs: [] } }));
  expect(screen.queryByRole("dialog")).toBeNull();
  const { editStart, editEnd, addEnd } = en.assistant.videoFrame;
  for (const name of [editStart, editEnd, addEnd])
    expect(screen.queryByRole("button", { name })).toBeNull();
  expect(screen.getAllByRole("img")).toHaveLength(3);
});

it("rejects an offer naming a different private opening even on the current shot", async () => {
  run.mockClear();
  const user = userEvent.setup();
  render(ui());
  const shot = within(screen.getAllByRole("figure")[1]);
  await user.click(shot.getByRole("button", { name: "Edit opening frame" }));
  const panel = within(screen.getByRole("dialog"));
  invoke.mockResolvedValueOnce({
    version: "v1",
    shotId: "b",
    edge: "start",
    openingId: "front",
    model: "image/test",
    costUsd: "0.02",
    totalUsd: "1.07",
    limitUsd: "1.26",
    overLimit: false,
  });
  await user.click(panel.getByRole("button", { name: "Price one frame" }));
  expect(await panel.findByRole("alert")).toHaveTextContent(
    en.assistant.videoFrame.failed,
  );
  expect(
    panel.queryByRole("button", { name: "Generate this frame" }),
  ).toBeNull();
  expect(run).not.toHaveBeenCalled();
});
