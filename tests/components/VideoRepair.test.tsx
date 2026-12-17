import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoRetake } from "@/components/assistant/VideoRetake";
import { VideoRepair } from "@/components/assistant/VideoRepair";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "o",
  expectedGeneration: 1,
};
const clip = { shotId: "a", sourceId: "original", startFrame: 0, frames: 120 };
const timeline = { clips: [clip], outputId: "cut", version: "t" };
const offer = {
  timelineVersion: "t",
  version: "q",
  shotId: "a",
  sourceId: "original",
  title: "Glass",
  model: "clip/model",
  duration: 5,
  number: 1,
  raise: false,
  costUsd: "0.15",
  totalUsd: "0.61",
  limitUsd: "1",
  instruction: "",
  repair: {
    kind: "camera",
    frame: 119,
    startFrame: 0,
    frames: 120,
    before: 20000,
    severity: 2,
    attempt: 1,
    through: 2,
    extraUsd: "0.3",
    ceilingUsd: "0.76",
    resolution: "720p",
    aspectRatio: "1:1",
    audio: false,
    start: "begin",
    end: null,
    prior: null,
  },
};
const issue = {
  kind: "camera",
  frame: 119,
  patch: null,
  cut: false,
  severity: 2,
  value: 0,
};
const props = { scope, timeline, index: 0, issues: [issue] };
const queued = { callId: "retake-1", offer, status: "queued" };
beforeEach(() => invoke.mockReset());
it.each([
  ["zh", zh],
  ["en", en],
  ["ja", ja],
] as const)(
  "requires explicit consent, permits stopping and binds the exact local evidence in %s",
  async (lang, locale) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const w = locale.assistant.videoRepair;
    const user = userEvent.setup();
    render(
      <>
        <VideoRetake scope={scope} />
        <VideoRepair {...props} />
      </>,
    );
    invoke.mockResolvedValueOnce(offer);
    await user.click(screen.getByRole("button", { name: w.assess }));
    expect(invoke).toHaveBeenCalledWith("assistant_video_retake", {
      request: { ...scope, action: "assess", number: 1, timelineVersion: "t" },
    });
    const d = await screen.findByRole("dialog");
    for (const text of [
      "clip/model",
      "720p",
      "$0.15",
      "$0.3",
      "$0.76",
      w.steps.camera1,
      w.steps.camera2,
    ])
      expect(d).toHaveTextContent(text);
    const authorize = screen.getByRole("button", { name: w.authorize });
    expect(authorize).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(invoke).toHaveBeenCalledTimes(1);
    invoke
      .mockResolvedValueOnce(offer)
      .mockResolvedValueOnce(queued)
      .mockResolvedValueOnce({ ...queued, stopped: true });
    await user.click(screen.getByRole("button", { name: w.assess }));
    await user.click(await screen.findByRole("switch"));
    await user.click(screen.getByRole("button", { name: w.authorize }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_retake", {
      request: { ...scope, action: "repair", offer },
    });
    await user.click(await screen.findByRole("button", { name: w.stop }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_retake", {
      request: { ...scope, action: "stopRepair", callId: queued.callId },
    });
    await screen.findByText(w.stopped);
  },
);
it("trims a visible edge flash locally, without authorizing a remote call or dropping the other shots", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup(),
    onTrim = vi.fn();
  const clips = [
    { ...clip, startFrame: 10, frames: 90 },
    { ...clip, shotId: "b" },
  ];
  render(
    <VideoRepair
      {...props}
      timeline={{ ...timeline, clips }}
      onTrim={onTrim}
      issues={[
        { ...issue, kind: "flicker", frame: 12 },
        { ...issue, frame: 15 },
      ]}
    />,
  );
  expect(
    screen.queryByRole("button", { name: en.assistant.videoRepair.assess }),
  ).toBeNull();
  await user.click(screen.getByRole("button"));
  expect(onTrim).toHaveBeenCalledWith([
    { ...clips[0], startFrame: 13, frames: 87 },
    clips[1],
  ]);
  expect(invoke).not.toHaveBeenCalled();
});
it("ignores cut-only evidence, discarded frames and non-visual issues", () => {
  render(
    <VideoRepair
      {...props}
      issues={[
        { ...issue, frame: 120 },
        { ...issue, cut: true },
        { ...issue, kind: "audio" },
      ]}
    />,
  );
  expect(screen.queryByRole("button")).toBeNull();
});
it("follows a linked second attempt on restart until comparison finishes, without resubmitting", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const comparison = {
    selected: false,
    score: 21000,
    severity: 2,
    unresolved: true,
    next: true,
  };
  const first = { ...queued, status: "paused", comparison };
  const second = {
    ...first,
    callId: "retake-2",
    comparison: { ...comparison, next: false },
    offer: {
      ...offer,
      repair: { ...offer.repair, attempt: 2, prior: first.callId },
    },
  };
  invoke.mockResolvedValueOnce({ retakes: [first, second] });
  render(<VideoRetake scope={scope} initial={first} />);
  await waitFor(
    () => expect(screen.getByText(en.assistant.videoRepair.kept)).toBeVisible(),
    { timeout: 3000 },
  );
  expect(screen.getByText(/21000/)).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
});
it("reports a remaining camera issue even when the new take is a measurable improvement", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const item = {
    ...queued,
    status: "completed",
    comparison: {
      score: 19000,
      severity: 2,
      selected: true,
      unresolved: true,
      next: false,
    },
  };
  render(<VideoRetake scope={scope} initial={item} />);
  expect(screen.getByText(en.assistant.videoRepair.improved)).toBeVisible();
  expect(screen.getByText(/Camera movement/)).toBeVisible();
  expect(
    screen.queryByRole("button", { name: en.assistant.videoRepair.stop }),
  ).toBeNull();
});

it("never offers a paid repair on a local photo clip", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const photoMove = { startZoom: 100, endZoom: 125, x: 50, y: 50 };
  render(
    <VideoRepair
      {...props}
      timeline={{ ...timeline, clips: [{ ...clip, photoMove }] }}
    />,
  );
  expect(screen.queryByRole("button")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});
