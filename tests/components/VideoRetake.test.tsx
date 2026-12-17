import { render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { parseRetake } from "@/lib/api/videoRetake";
import { VideoRetake } from "@/components/assistant/VideoRetake";
import { useVideoEdit } from "@/components/assistant/useVideoEdit";
import type { AssistantMessage } from "@/lib/api/assistant";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

it("scopes the retake to one explicit position and separates audio edits", () => {
  const music = { bus: "music", action: "softer" };
  expect(
    parseRetake("第三个镜头改成水滴慢动作，其他保持不变，音乐再轻一点"),
  ).toEqual({ number: 3, instruction: "水滴慢动作", change: music });
  expect(parseRetake("只改第三镜")).toEqual({ number: 3, instruction: "" });
  expect(parseRetake("请把第十二镜换成落日")).toEqual({
    number: 12,
    instruction: "落日",
  });
  expect(
    parseRetake("Redo shot 3 with slow water drops, lower the music"),
  ).toEqual({ number: 3, instruction: "slow water drops", change: music });
  expect(
    parseRetake("3番目のショットを水滴のスローモーションに変更して"),
  ).toEqual({ number: 3, instruction: "水滴のスローモーション" });
  for (const text of [
    "音乐再轻一点",
    "第三镜怎么样？",
    "不要重做第3镜",
    "只改第三镜和第四镜",
    "重拍第63镜",
    "第三个镜头改成水滴，第二镜改为湖面",
    "make an ad with 3 shots",
    "how to redo shot 3",
    "Do not change shot 3",
    "第3案を採用",
    "第3镜改成什么好？",
    "第3镜改成什么好",
    "请重拍第二镜，先不要改",
    "第十十镜改成落日",
    "第3镜改成水滴，另把第四个镜头删掉",
  ])
    expect(parseRetake(text)).toBeUndefined();
});

const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "o",
  expectedGeneration: 1,
};
const clips = ["c", "a", "b"].map((shotId) => ({
  shotId,
  sourceId: shotId + "-original",
  startFrame: 0,
  frames: 120,
}));
const offer = {
  version: "q",
  timelineVersion: "r",
  shotId: "b",
  sourceId: "b-original",
  number: 3,
  title: "Bottle",
  model: "test/video",
  duration: 5,
  costUsd: "0.15",
  totalUsd: "0.60",
  limitUsd: "0.54",
  raise: true,
  instruction: "水滴慢动作",
  change: { bus: "music", action: "softer" },
};
const messages = [
  {
    id: "m",
    status: "completed",
    videoProject: { apex: "ofox.ai", shots: [...clips].reverse() },
  },
] as unknown as AssistantMessage[];
beforeEach(() => invoke.mockReset());
it.each([
  ["downloadFailed", "download"],
  ["queryPaused", "query"],
] as const)(
  "recovers %s after restart by resuming the same job with no new generation",
  async (status, key) => {
    i18n.addResourceBundle("en", "translation", en, true, true);
    await i18n.changeLanguage("en");
    const latest = {
      offer: { ...offer, change: undefined },
      status,
      callId: "retake-1",
      costUsd: "0.15",
    };
    render(<VideoRetake scope={scope} initial={latest} />);
    const user = userEvent.setup();
    invoke
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({ retakes: [{ ...latest, status: "completed" }] });
    await user.click(
      screen.getByRole("button", { name: en.assistant.videoRecovery[key] }),
    );
    expect(invoke).toHaveBeenNthCalledWith(1, "assistant_resume_video", {
      request: { ...scope, toolCallId: latest.callId },
    });
    await screen.findByText(
      en.assistant.videoRetake.completed,
      {},
      { timeout: 3000 },
    );
    expect(invoke).toHaveBeenCalledTimes(2);
  },
);
it.each([
  ["en", en],
  ["ja", ja],
  ["zh", zh],
] as const)(
  "shows changed shot, local audio and explicit fee before a single submission in %s",
  async (lang, locale) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const w = locale.assistant.videoRetake;
    let result: Promise<boolean> | undefined;
    function App() {
      const { selectVideoProject, handleVideoEdit } = useVideoEdit(
        messages,
        "ofox.ai",
      );
      return (
        <>
          <button
            onClick={() => {
              selectVideoProject(scope);
              result = handleVideoEdit(
                "第三个镜头改成水滴慢动作，其他保持不变，音乐再轻一点",
                scope,
                false,
                () => true,
              );
            }}
          >
            ask
          </button>
          <VideoRetake scope={scope} />
        </>
      );
    }
    const ask = async () => {
      invoke
        .mockResolvedValueOnce({ timeline: { version: "r", clips } })
        .mockResolvedValueOnce(offer);
      await user.click(screen.getByText("ask"));
      const dialog = await screen.findByRole("dialog");
      expect(dialog).toHaveTextContent("Bottle");
      expect(dialog).toHaveTextContent("$0.15");
      expect(dialog).toHaveTextContent("$0.60");
      expect(dialog).toHaveTextContent(
        { en: "unpriced planning", ja: "未確定の企画費", zh: "未定价的策划费" }[
          lang
        ],
      );
      expect(dialog).toHaveTextContent(w.mix);
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_retake", {
        request: {
          ...scope,
          action: "quote",
          timelineVersion: "r",
          number: 3,
          instruction: offer.instruction,
          change: offer.change,
        },
      });
    };
    render(<App />);
    await ask();
    await user.keyboard("{Escape}");
    expect(await result).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(2);
    await ask();
    invoke.mockResolvedValueOnce({ ...offer, status: "completed" });
    await user.click(screen.getByRole("button", { name: w.raise }));
    await waitFor(() =>
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_retake", {
        request: { ...scope, action: "submit", offer, raise: true },
      }),
    );
    expect(await result).toBe(true);
    expect(invoke).toHaveBeenCalledTimes(5);
  },
);

it("uses confirmed retake costs, holds a queued job and marks uncertain cost as pending", async () => {
  const { VideoProduction } =
    await import("@/components/assistant/VideoProduction");
  await i18n.changeLanguage("en");
  const plan = {
    title: "Review",
    shots: [
      {
        id: "a",
        duration: 5,
        sellingPoint: "Cup",
        composition: "front",
        camera: "hold",
      },
    ],
  };
  const props = { scope, plan, disabled: false, run: vi.fn() };
  const initial = {
    version: "q",
    quotedAt: 1,
    rows: [],
    inputIds: [],
    planningUsd: "0.01",
    videoUsd: "0.15",
    previewUsd: "0.02",
    previewModel: "image",
    firstUsd: "0.18",
    limitUsd: "1",
    reserveUsd: "0.82",
    customLimit: false,
    belowEstimate: false,
    complete: true,
    review: {
      state: "ready" as const,
      spentUsd: "0.02",
      frames: [{ shotId: "a", attachmentId: "a" }],
    },
    filming: {
      state: "completed",
      jobs: [
        { shotId: "a", status: "completed", heldUsd: "0", costUsd: "0.15" },
      ],
    },
  };
  const take = {
    offer: { ...offer, change: undefined },
    status: "completed",
    costUsd: "0.11",
    callId: "1",
  };
  const pending = { ...take, callId: "2", status: "queued", costUsd: null };
  const view = render(
    <VideoProduction
      {...props}
      quote={{ ...initial, retakes: [take, pending] }}
    />,
  );
  expect(screen.getByText("$0.29")).toBeVisible();
  expect(screen.getByText("$0.56")).toBeVisible();
  view.rerender(
    <VideoProduction
      {...props}
      quote={{ ...initial, retakes: [take, { ...pending, status: "paused" }] }}
    />,
  );
  expect(screen.getAllByText(en.assistant.videoPricing.unknown)).toHaveLength(
    2,
  );
});

it("requires an unambiguous visible choice before local edits, even after a branch change", async () => {
  const twin = { ...messages[0], id: "newer" };
  const { result, rerender } = renderHook(
    (entries) => useVideoEdit(entries, "ofox.ai"),
    { initialProps: [...messages, twin] },
  );
  result.current.selectVideoProject(scope, false);
  expect(
    await result.current.handleVideoEdit(
      "音乐再轻一点",
      scope,
      false,
      () => true,
    ),
  ).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  result.current.selectVideoProject(scope, true);
  rerender([twin]);
  expect(
    await result.current.handleVideoEdit(
      "音乐再轻一点",
      scope,
      false,
      () => true,
    ),
  ).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});

it("does not request a cloud retake quote for a local shot after reordering", async () => {
  invoke.mockResolvedValueOnce({
    timeline: {
      version: "r",
      clips: clips.map((clip, i) =>
        i === 2
          ? {
              ...clip,
              photoMove: { startZoom: 100, endZoom: 125, x: 50, y: 50 },
            }
          : clip,
      ),
    },
  });
  const { result } = renderHook(() => useVideoEdit(messages, "ofox.ai"));
  result.current.selectVideoProject(scope);
  expect(
    await result.current.handleVideoEdit(
      "Redo shot 3 with slow water drops, lower the music",
      scope,
      false,
      () => true,
    ),
  ).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
    request: { ...scope, action: "inspect" },
  });
});
