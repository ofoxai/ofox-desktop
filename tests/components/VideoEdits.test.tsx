import { render, screen } from "@testing-library/react";
import { it, expect } from "vitest";
import i18n from "i18next";
import zh from "@/i18n/locales/zh.json";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";

const fixture = {
  apex: "ofox.ai" as const,
  title: "项目",
  shots: ["a", "b", "c"].map((id) => ({
    id,
    duration: 5,
    camera: "固定",
    composition: "画面",
  })),
  creativeBrief: {
    audience: "观众",
    claim: "示范",
    change: "看懂",
    mechanism: "对照",
    support: [{ kind: "user" as const, text: "红色杯子" }],
  },
};
async function show(props: object) {
  i18n.addResourceBundle("zh", "translation", zh, true, true);
  await i18n.changeLanguage("zh");
  render(
    <VideoStoryboard
      authority={{ sessionId: "s", expectedOwner: "o", expectedGeneration: 1 }}
      messageId="m"
      plan={{ ...fixture, ...props }}
    />,
  );
}
it("lists withdrawn evidence with affected fields and retained independent versions", async () => {
  await show({
    withdrawn: ["蓝纸反光"],
    withdrawalLog: [
      {
        source: "蓝纸反光",
        spots: [
          { field: "subtitle", index: 1, sample: "看蓝纸反光" },
          { field: "platform", index: 0, sample: "TikTok" },
        ],
      },
    ],
  });
  expect(screen.getByText(/看蓝纸反光/)).toBeVisible();
  expect(screen.getByText(/TikTok/)).toBeVisible();
});
it.each([fixture.apex, undefined])(
  "reports only affected work and leaves unknown recording prices unresolved for %s",
  async (apex) => {
    await show({
      apex,
      revisionImpact: {
        visual: ["b"],
        neighbors: ["a", "c"],
        voice: true,
        quotes: [{ shotId: "b", usd: "0.088" }],
        history: [],
      },
    });
    expect(screen.getByText(/\$0.088/)).toBeVisible();
    expect(screen.getByText(/录音需另行估价/)).toBeVisible();
  },
);
it("prices only a matching new voice script and separates prior spending from the current ceiling", async () => {
  const { RevisionImpact } =
    await import("@/components/assistant/RevisionImpact");
  await i18n.changeLanguage("zh");
  const plan = {
    ...fixture,
    script: {
      beats: [],
      rows: [
        { startMs: 0, endMs: 3000, visual: "纸张", voiceover: "新版开场" },
        { startMs: 3000, endMs: 5000, visual: "纹理", voiceover: "不变的结尾" },
      ],
    },
    revisionImpact: {
      visual: [],
      neighbors: [],
      voice: true,
      speechRows: [0],
      quotes: [],
      history: [
        {
          quotedAt: 1,
          originalIds: ["first"],
          costs: ["0.72"],
          planningUsd: null,
        },
      ],
    },
  };
  const display = (text: string) => (
    <RevisionImpact
      plan={plan}
      quote={{
        rows: [],
        narration: {
          estimateUsd: "0.008",
          status: "planned",
          script: {
            model: "speech",
            voice: "voice",
            language: "zh",
            offsetMs: 0,
            text,
          },
        },
      }}
    />
  );
  const { rerender } = render(display("旧版开场"));
  expect(screen.queryByText(/0\.008/)).toBeNull();
  expect(screen.getByText(/第 1 段/)).toBeVisible();
  expect(screen.getByText(/本版预算上限/)).toBeVisible();
  rerender(display("新版开场"));
  expect(screen.getByText(/0\.008/)).toBeVisible();
  expect(screen.queryByText(/另行估价/)).toBeNull();
});
it("uses purpose, legacy selling point, then composition on every shot label", async () => {
  const { VideoShotLabel } =
    await import("@/components/assistant/VideoShotLabel");
  const shot = fixture.shots[0];
  const view = render(
    <VideoShotLabel
      heading
      shot={{ ...shot, purpose: "展示肩线", sellingPoint: "深蓝色" }}
    />,
  );
  expect(screen.getByRole("heading", { name: "展示肩线" })).toBeVisible();
  expect(screen.getByText("深蓝色")).toBeVisible();
  view.rerender(
    <VideoShotLabel heading shot={{ ...shot, sellingPoint: "深蓝色" }} />,
  );
  expect(screen.getByRole("heading", { name: "深蓝色" })).toBeVisible();
  view.rerender(<VideoShotLabel heading shot={shot} />);
  expect(screen.getByRole("heading", { name: "画面" })).toBeVisible();
});
