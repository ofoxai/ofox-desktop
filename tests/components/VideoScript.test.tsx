import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import ja from "@/i18n/locales/ja.json";
import zh from "@/i18n/locales/zh.json";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";
import type { AssistantVideoProject } from "@/lib/api/assistant";

const authority = {
  sessionId: "s",
  expectedOwner: "test",
  expectedGeneration: 1,
};
const plan: AssistantVideoProject = {
  title: "Why do shadows move?",
  chapter: {
    seriesId: "series",
    number: 3,
    count: 3,
    offsetSeconds: 60,
    seconds: 15,
    totalSeconds: 75,
  },
  shots: ["Ask a question", "Demonstrate", "Invite a prediction"].map(
    (purpose, i) => ({
      id: "scene-" + (20 - i),
      duration: 5,
      purpose,
      composition: "A lamp lights one side of a paper crane.",
      camera: "Lock the frame and cut on movement.",
    }),
  ),
  script: {
    beats: [
      {
        startMs: 0,
        endMs: 7500,
        purpose: "Set up a puzzle",
        change: "Expect the crane to move.",
      },
      {
        startMs: 7500,
        endMs: 10000,
        purpose: "Reveal the trick",
        change: "Notice the moving light.",
      },
      {
        startMs: 10000,
        endMs: 15000,
        purpose: "Try it again",
        change: "Predict the new shadow.",
      },
    ],
    rows: [
      {
        startMs: 0,
        endMs: 2000,
        visual: "A still crane",
        dialogue: "Did it move?",
        sound: "Paper rustles.",
      },
      {
        startMs: 2000,
        endMs: 8001,
        visual: "The light moves left.",
        voiceover: "Watch the shadow travel to the right.",
        subtitle: "Left to right",
      },
      {
        startMs: 8001,
        endMs: 10000,
        visual: "Hold on the shadow.",
        silence: true,
      },
      {
        startMs: 10000,
        endMs: 15000,
        visual: "Reverse the light.",
        sound: "A click",
      },
    ],
  },
};

it.each([
  ["zh", zh, "节拍与视听脚本"],
  ["en", en, "Story beats and AV script"],
  ["ja", ja, "ビートと映像・音声台本"],
] as const)(
  "navigates all overlaps in a chapter with no product in %s",
  async (lang, locale, title) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const close = vi.fn();
    render(
      <div
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <VideoStoryboard authority={authority} messageId="m" plan={plan} />
      </div>,
    );
    const toggle = screen.getByRole("button", { name: title });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText("00:15")).toBeVisible();
    expect(screen.getByRole("heading", { name: "Demonstrate" })).toBeVisible();
    const labels = locale.assistant.videoScript;
    const label = (s: string, n: number) => s.replace("{{number}}", String(n));
    const shot = (n: number) => label(locale.assistant.storyboard.shot, n);
    const beat = (n: number) => label(labels.beat, n);
    const row = (n: number) => label(labels.row, n);
    const entry = (name: string) => screen.getByRole("listitem", { name });
    const goto = async (from: string, name: string) => {
      const button = within(entry(from)).getByRole("button", { name });
      button.focus();
      await user.keyboard("{Enter}");
      expect(entry(name)).toHaveFocus();
    };
    const links = (from: string) =>
      within(entry(from))
        .getAllByRole("button")
        .map((el) => el.textContent);
    expect(links(shot(2))).toEqual([beat(1), beat(2), row(2), row(3)]);
    await goto(shot(2), row(2));
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText(labels.timing)).toBeVisible();
    expect(entry(row(2))).toHaveTextContent("01:02.000 – 01:08.001");
    expect(entry(beat(1))).toHaveTextContent("01:00.000 – 01:07.500");
    expect(entry(shot(2))).toHaveTextContent("01:05 – 01:10");
    expect(
      screen.getAllByText("Watch the shadow travel to the right."),
    ).toHaveLength(1);
    for (const field of ["visual", "audio", "voiceover", "subtitle"] as const) {
      expect(entry(row(2))).toHaveTextContent(labels[field]);
    }
    expect(entry(row(2))).toHaveTextContent("Left to right");
    expect(entry(row(1))).toHaveTextContent("Did it move?");
    expect(entry(row(1))).toHaveTextContent("Paper rustles.");
    expect(entry(row(3))).toHaveTextContent(labels.silence);
    expect(entry(row(4))).not.toHaveTextContent(labels.silence);
    expect(links(row(2))).toEqual([beat(1), beat(2), shot(1), shot(2)]);
    await goto(row(2), beat(2));
    expect(entry(beat(2))).toHaveTextContent("Notice the moving light.");
    expect(links(beat(2))).toEqual([row(2), row(3), shot(2)]);
    await goto(beat(2), shot(2));
    await goto(shot(2), beat(1));
    await goto(beat(1), row(2));
    await goto(row(2), shot(1));
    expect(links(shot(3))).toEqual([beat(3), row(4)]);
    await user.keyboard("{Escape}");
    expect(toggle).toHaveFocus();
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(close).not.toHaveBeenCalled();
    await user.keyboard(" ");
    expect(entry(row(2))).toBeVisible();
    await user.keyboard("{Escape}{Escape}");
    expect(close).toHaveBeenCalledOnce();
  },
);

it("keeps product evidence separate from purpose and renders old shots without a script", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const shot = { ...plan.shots[0], sellingPoint: "Visible folds" };
  const show = (purpose?: string) => (
    <VideoStoryboard
      authority={authority}
      messageId="m"
      plan={{ title: plan.title, shots: [{ ...shot, purpose }] }}
    />
  );
  const { rerender } = render(show("Show the craft"));
  expect(screen.getByRole("heading", { name: "Show the craft" })).toBeVisible();
  expect(screen.getByText("Visible folds")).toBeVisible();
  expect(screen.queryByRole("button")).toBeNull();
  rerender(show());
  expect(screen.getByRole("heading", { name: "Visible folds" })).toBeVisible();
  expect(screen.queryByText("Show the craft")).toBeNull();
  expect(screen.queryByRole("button")).toBeNull();
});

it.each([
  ["zh", zh, "创意复核"],
  ["en", en, "Creative review"],
  ["ja", ja, "クリエイティブ確認"],
] as const)(
  "locates a blocking cross-cut line and marks estimates in %s",
  async (lang, locale, title) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const draft = {
      ...plan,
      creativeReview: {
        visualRequired: true,
        speechMs: [1200, 9700, 0, 0],
        findings: [
          {
            kind: "overrun" as const,
            startMs: 2000,
            endMs: 8001,
            evidence: "Watch the shadow",
            blocking: true,
          },
          {
            kind: "hook" as const,
            startMs: 0,
            endMs: 2000,
            evidence: "Did it move?",
            blocking: false,
          },
        ],
      },
    };
    render(
      <VideoStoryboard authority={authority} messageId="r" plan={draft} />,
    );
    expect(screen.getByText(title)).toBeVisible();
    const issue = screen.getByRole("button", { name: /01:02.000.*01:08.001/ });
    expect(issue).toHaveTextContent("Watch the shadow");
    await user.click(issue);
    expect(document.activeElement).toHaveTextContent("Watch the shadow travel");
    expect(document.activeElement).toHaveTextContent("9.70");
    await user.keyboard("{Escape}");
    expect(screen.getByText(title)).toBeVisible();
  },
);
