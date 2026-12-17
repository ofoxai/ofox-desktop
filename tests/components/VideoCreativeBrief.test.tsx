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
  sessionId: "session",
  expectedOwner: "test",
  expectedGeneration: 1,
};
const brief = {
  audience: "First-time photographers",
  change: "Move the light to reveal the outline.",
  claim: "Glass becomes visible at the edges.",
  mechanism: "Show the same bottle before and after moving the light.",
  support: [
    { kind: "user", text: "Keep <the label> exactly as supplied." },
    { kind: "observation", text: "Blue glass", photo: 2 },
    { kind: "observation", text: "Side light", segment: 1 },
    { kind: "assumption", text: "Viewers use a desk lamp." },
    { kind: "missing", text: "The rear label is unknown." },
  ],
  locks: ["Original label", "One bottle"],
  tradeoff: "Hold on the edge instead of showing the back.",
} satisfies NonNullable<AssistantVideoProject["creativeBrief"]>;
const direction = {
  concepts: ["Glass", "Dawn", "Mist"].map((title, index) => ({
    title,
    premise: "Story " + index,
    mechanism: "Technique " + index,
    element: "Effect " + index,
  })),
  recommended: 1,
  reason: "The edge is recognizable.",
};
const legacy = { title: "Light", shots: [] };
const plan: AssistantVideoProject = {
  ...legacy,
  direction,
  creativeBrief: brief,
  referenceStudy: [
    {
      timing: { startMs: 0, endMs: 1800 },
      observation: {
        composition: "Portrait",
        light: "Dawn",
        movement: "Still",
        edit: "Cut",
        sound: "Quiet",
        rule: "Keep the framing.",
      },
    },
  ],
};

it.each([
  ["zh", zh, "创作简报"],
  ["en", en, "Creative brief"],
  ["ja", ja, "制作ブリーフ"],
] as const)(
  "links evidence to sources and keeps concept choices accessible in %s",
  async (lang, locale, title) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const close = vi.fn();
    const show = (project: AssistantVideoProject) => (
      <div
        onKeyDown={(event) => {
          if (event.key === "Escape") close();
        }}
      >
        <VideoStoryboard plan={project} authority={authority} messageId="m" />
      </div>
    );
    const view = render(show(plan));
    const toggle = screen.getByRole("button", { name: title });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).toHaveTextContent(brief.claim);
    expect(screen.queryByText(brief.audience)).toBeNull();
    await user.tab();
    expect(toggle).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    const labels = locale.assistant.creativeBrief;
    for (const key of [
      "audience",
      "change",
      "claim",
      "mechanism",
      "tradeoff",
    ] as const) {
      expect(screen.getByText(labels[key])).toBeVisible();
      expect(screen.getByText(brief[key])).toBeVisible();
    }
    for (const item of brief.support) {
      const row = screen.getByText(item.text).closest("li")!;
      expect(row).toHaveTextContent(labels[item.kind]);
      if ("photo" in item)
        expect(row).toHaveTextContent(
          locale.assistant.videoProduct.photo.replace("{{number}}", "2"),
        );
      if ("segment" in item)
        expect(row).toHaveTextContent(
          labels.segment.replace("{{number}}", "1"),
        );
    }
    for (const lock of brief.locks)
      expect(screen.getByText(lock)).toBeVisible();
    await user.tab();
    const compare = screen.getByRole("button", {
      name: locale.assistant.directions.compare,
    });
    expect(compare).toHaveFocus();
    await user.keyboard(" ");
    for (const concept of direction.concepts) {
      const row = within(screen.getByText(concept.premise).closest("li")!);
      expect(row.getByText(concept.mechanism)).toBeVisible();
      expect(row.getByText(concept.element)).toBeVisible();
    }
    expect(screen.getByText(locale.assistant.directions.mix)).toBeVisible();
    await user.tab({ shift: true });
    await user.keyboard("{Escape}");
    expect(close).not.toHaveBeenCalled();
    expect(toggle).toHaveFocus();
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(compare).toHaveAttribute("aria-expanded", "true");
    await user.keyboard("{Escape}");
    expect(close).toHaveBeenCalledOnce();
    view.rerender(show(legacy));
    expect(screen.queryByRole("button", { name: title })).toBeNull();
    expect(screen.queryByText(brief.claim)).toBeNull();
  },
);

it("does not present observations with no usable source as verified evidence", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const partial = {
    ...brief,
    tradeoff: undefined,
    locks: [],
    support: [
      { kind: "observation" as const, text: "Missing source", photo: 0 },
    ],
  };
  render(
    <VideoStoryboard
      authority={authority}
      messageId="m"
      plan={{ ...legacy, creativeBrief: partial }}
    />,
  );
  await user.click(screen.getByRole("button", { name: "Creative brief" }));
  const labels = en.assistant.creativeBrief;
  const row = screen.getByText("Missing source").closest("li");
  expect(row).toHaveTextContent(labels.missing);
  expect(row).not.toHaveTextContent(labels.observation);
  expect(screen.queryByText(labels.locks)).toBeNull();
  expect(screen.queryByText(labels.tradeoff)).toBeNull();
});
