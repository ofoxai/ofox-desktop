import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";
import type { AssistantVideoProject } from "@/lib/api/assistant";

const plan: AssistantVideoProject = {
  title: "The radio",
  shots: ["arrival", "signal", "fade"].map((id) => ({
    id,
    duration: 5,
    purpose: id,
    composition: "A workshop",
    camera: "Push in",
  })),
};
const visualDirection = {
  styles: ["donghua", "cinematic"],
  skills: ["characterDesign", "lighting", "lipSync"],
  look: "Single soft light from the left",
  characters: [
    { name: "Lin", appearance: "Round glasses", shots: [1, 3] },
    { name: "Aria", appearance: "Blue coat", shots: [2, 3] },
  ],
};
const board = (project: AssistantVideoProject) => (
  <VideoStoryboard
    authority={{
      sessionId: "test",
      expectedOwner: "owner",
      expectedGeneration: 1,
    }}
    messageId="project"
    plan={project}
  />
);

it.each([
  ["en", en, "Visual direction", "Chinese animation", "Character design"],
  ["zh", zh, "视觉指导", "国漫", "角色设计"],
  ["ja", ja, "ビジュアル演出", "中国アニメ", "キャラクターデザイン"],
] as const)(
  "shows only the planned cast of each shot and navigates without a script in %s",
  async (lang, data, title, style, skill) => {
    i18n.addResourceBundle(lang, "translation", data, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const close = vi.fn();
    render(
      <div
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        {board({ ...plan, visualDirection })}
      </div>,
    );
    const toggle = screen.getByRole("button", { name: new RegExp(title) });
    expect(toggle).toHaveTextContent(style);
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText(visualDirection.look)).toBeNull();
    const shot = (n: number) =>
      data.assistant.storyboard.shot.replace("{{number}}", String(n));
    const entry = (n: number) =>
      screen.getByRole("listitem", { name: shot(n) });
    expect(entry(1)).toHaveTextContent("Lin");
    expect(entry(1)).not.toHaveTextContent("Aria");
    expect(entry(2)).toHaveTextContent("Aria");
    expect(entry(2)).not.toHaveTextContent("Lin");
    expect(entry(3)).toHaveTextContent("Aria");
    expect(entry(3)).toHaveTextContent("Lin");
    toggle.focus();
    await user.keyboard("{Enter}");
    const detail = document.getElementById(
      toggle.getAttribute("aria-controls")!,
    )!;
    expect(detail).toHaveTextContent(skill);
    expect(detail).toHaveTextContent(visualDirection.look);
    expect(detail).toHaveTextContent("Round glasses");
    expect(detail).toHaveTextContent("Blue coat");
    const links = within(detail).getAllByRole("button");
    expect(links.map((button) => button.textContent)).toEqual([
      shot(1),
      shot(3),
      shot(2),
      shot(3),
    ]);
    links[1].focus();
    await user.keyboard("{Enter}");
    expect(entry(3)).toHaveFocus();
    links[0].focus();
    await user.keyboard("{Escape}");
    expect(toggle).toHaveFocus();
    expect(close).not.toHaveBeenCalled();
    expect(screen.queryByText("Round glasses")).toBeNull();
  },
);

it("omits legacy, empty or unknown guidance and never shows withdrawn or out-of-range cast data", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const { rerender } = render(board(plan));
  const toggle = () =>
    screen.queryByRole("button", { name: /Visual direction/ });
  expect(toggle()).toBeNull();
  rerender(
    board({
      ...plan,
      visualDirection: { ...visualDirection, styles: [], skills: [] },
    }),
  );
  expect(toggle()).toBeNull();
  expect(screen.queryByText("Aria")).toBeNull();
  rerender(
    board({
      ...plan,
      visualDirection: {
        styles: ["unknown"],
        skills: ["constructor"],
        look: " ",
      },
    }),
  );
  expect(toggle()).toBeNull();
  const visible = {
    ...visualDirection,
    styles: ["anime", "anime", "unknown"],
    skills: ["identity", "removed"],
    characters: [
      ...visualDirection.characters,
      { name: "Invalid", appearance: "Invalid role", shots: [0, 4, 1.2] },
      { name: "Sol", appearance: "Black suit", shots: [3, 2, 2, 0] },
    ],
  };
  rerender(board({ ...plan, visualDirection: visible }));
  await user.click(screen.getByRole("button", { name: /Visual direction/ }));
  expect(screen.getByText("Blue coat")).toBeVisible();
  rerender(
    board({
      ...plan,
      visualDirection: visible,
      withdrawn: ["soft LIGHT", "GLASSES", "aria"],
    }),
  );
  expect(document.body).not.toHaveTextContent(
    /Lin|Aria|Round glasses|Blue coat|soft light|Invalid role|unknown|removed/,
  );
  expect(screen.getByText("Black suit")).toBeVisible();
  const labels = within(
    document.getElementById(toggle()!.getAttribute("aria-controls")!)!,
  ).getAllByRole("button");
  expect(labels.map((button) => button.textContent)).toEqual([
    "Shot 2",
    "Shot 3",
  ]);
});

it("uses the existing shot targets without opening the script or interfering with its navigation", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const interval = { startMs: 0, endMs: 15000 };
  render(
    board({
      ...plan,
      visualDirection,
      script: {
        beats: [
          {
            ...interval,
            purpose: "Receive a message",
            change: "The signal fades",
          },
        ],
        rows: [{ ...interval, visual: "Window", silence: true }],
      },
    }),
  );
  const script = screen.getByRole("button", {
    name: "Story beats and AV script",
  });
  await user.click(screen.getByRole("button", { name: /Visual direction/ }));
  await user.click(screen.getByRole("button", { name: "Aria · Shot 2" }));
  expect(script).toHaveAttribute("aria-expanded", "false");
  const shot = screen.getByRole("listitem", { name: "Shot 2" });
  expect(shot).toHaveFocus();
  await user.click(within(shot).getByRole("button", { name: "Beat 1" }));
  expect(script).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByRole("listitem", { name: "Beat 1" })).toHaveFocus();
});
