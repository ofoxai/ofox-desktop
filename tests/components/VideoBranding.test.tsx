import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoBranding } from "@/components/assistant/VideoBranding";
import {
  checkBranding,
  scriptCaptions,
  type Brand,
} from "@/lib/api/videoBrand";

const draft: Brand = {
  logo: { sourceId: "logo", corner: "topRight", startFrame: 0, endFrame: 12 },
  title: { text: "OFox", startFrame: 0, endFrame: 24 },
  captions: [{ text: "Fast", startFrame: 12, endFrame: 36 }],
};
it("rejects unsafe timecodes, overlapping subtitles and misspelled brand names", () => {
  expect(checkBranding(draft, 48, "OFox")).toBeUndefined();
  expect(checkBranding(draft, 24, "")).toBe("timing");
  expect(
    checkBranding(
      { ...draft, captions: [...draft.captions, ...draft.captions] },
      48,
      "",
    ),
  ).toBe("timing");
  expect(checkBranding(draft, 48, "Ofox")).toBe("spelling");
  expect(
    checkBranding(
      {
        ...draft,
        captions: [{ text: "Hello\n2", startFrame: 0, endFrame: 24 }],
      },
      48,
      "",
    ),
  ).toBe("text");
});
it.each([
  ["zh", zh],
  ["en", en],
  ["ja", ja],
] as const)(
  "requires visual review before rendering and supports a clean version in %s",
  async (language, messages) => {
    i18n.addResourceBundle(language, "translation", messages, true, true);
    await i18n.changeLanguage(language);
    const words = messages.assistant.videoBrand;
    const user = userEvent.setup(),
      onRender = vi.fn();
    render(
      <VideoBranding
        initial={{ ...draft, title: null, captions: [] }}
        logos={[{ id: "logo", name: "mark.png" }]}
        disabled={false}
        frames={48}
        onImport={() => {}}
        onRender={onRender}
      />,
    );
    await user.click(screen.getByRole("button", { name: words.title }));
    const submit = screen.getByRole("button", { name: words.render });
    expect(submit).toBeDisabled();
    await user.click(screen.getByRole("switch", { name: words.review }));
    expect(submit).toBeEnabled();
    await user.click(screen.getByRole("button", { name: words.clear }));
    expect(submit).toBeDisabled();
    await user.click(screen.getByRole("switch", { name: words.review }));
    await user.click(submit);
    expect(onRender).toHaveBeenCalledWith(
      { logo: null, title: null, captions: [] },
      undefined,
    );
  },
);

it("withdraws the layer review if the timeline is reordered at the same length", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const props = {
    initial: { logo: draft.logo, title: null, captions: [] },
    logos: [{ id: "logo", name: "mark.png" }],
    frames: 48,
    disabled: false,
    onImport: vi.fn(),
    onRender: vi.fn(),
  };
  const ui = render(<VideoBranding {...props} revision="a" />);
  const words = en.assistant.videoBrand;
  await user.click(screen.getByRole("button", { name: words.title }));
  await user.click(screen.getByRole("switch", { name: words.review }));
  expect(screen.getByRole("button", { name: words.render })).toBeEnabled();
  ui.rerender(<VideoBranding {...props} revision="b" />);
  expect(screen.getByRole("button", { name: words.render })).toBeDisabled();
});

const board = {
  title: "Script",
  shots: ["a", "b"].map((id) => ({
    id,
    duration: 1,
    composition: "Window",
    camera: "Still",
  })),
};
const original = board.shots.map(({ id }) => ({
  shotId: id,
  sourceId: "one",
  startFrame: 0,
  frames: 24,
}));
const row = {
  startMs: 0,
  endMs: 2000,
  visual: "Window",
  subtitle: "Blue sky",
  silence: true,
};
const script = { beats: [], rows: [row] };

it("keeps older and voice-only scripts out of caption import", () => {
  expect(scriptCaptions(board, original)).toBeUndefined();
  const rows = [{ ...row, subtitle: undefined, voiceover: "Voice" }];
  expect(
    scriptCaptions({ ...board, script: { ...script, rows } }, original),
  ).toBeUndefined();
});

it("refuses to shift script captions onto reordered or trimmed cuts or another chapter", () => {
  const plan = { ...board, script };
  for (const clips of [
    [...original].reverse(),
    original.slice(1),
    [{ ...original[0], frames: 18 }, original[1]],
    [original[0], { ...original[1], startFrame: 1 }],
    [original[0], { ...original[1], sourceId: null }],
  ])
    expect(scriptCaptions(plan, clips)).toBe("scriptTimeline");
  const chapter = {
    seriesId: "s",
    number: 1,
    count: 2,
    offsetSeconds: 0,
    seconds: 4,
    totalSeconds: 8,
  };
  expect(scriptCaptions({ ...plan, chapter }, original)).toBe("scriptTimeline");
  for (const rows of [
    [{ ...row, endMs: 1500 }],
    [
      { ...row, endMs: 500 },
      { ...row, startMs: 550 },
    ],
    [
      { ...row, endMs: 800 },
      { ...row, startMs: 750 },
    ],
  ])
    expect(
      scriptCaptions({ ...plan, script: { ...script, rows } }, original),
    ).toBe("scriptTimeline");
});

it("rejects the whole import on a withdrawn line, bad copy, sub-frame cue or count overflow", () => {
  expect(
    scriptCaptions({ ...board, script, withdrawn: ["SKY"] }, original),
  ).toBe("scriptWithdrawn");
  const read = (rows: (typeof row)[]) =>
    scriptCaptions({ ...board, script: { ...script, rows } }, original);
  for (const subtitle of ["", "x".repeat(65), "a\nb", "<script>"])
    expect(read([{ ...row, subtitle }])).toBe("scriptInvalid");
  expect(
    read([
      { ...row, endMs: 1 },
      { ...row, startMs: 1 },
    ]),
  ).toBe("scriptInvalid");
  const many = Array.from({ length: 25 }, (_, i) => ({
    ...row,
    startMs: i * 80,
    endMs: (i + 1) * 80,
  }));
  expect(read(many)).toBe("scriptInvalid");
  expect(read([{ ...row, subtitle: "🎥".repeat(64) }])).toEqual([
    { text: "🎥".repeat(64), startFrame: 0, endFrame: 48 },
  ]);
});

it.each([
  ["zh", zh],
  ["en", en],
  ["ja", ja],
] as const)(
  "preserves existing captions and other layers until the user explicitly edits them in %s",
  async (language, messages) => {
    i18n.addResourceBundle(language, "translation", messages, true, true);
    await i18n.changeLanguage(language);
    const words = messages.assistant.videoBrand;
    const user = userEvent.setup();
    const props = {
      initial: draft,
      logos: [{ id: "logo", name: "art.png" }],
      frames: 48,
      disabled: false,
      onImport: vi.fn(),
      onRender: vi.fn(),
    };
    const cues = scriptCaptions({ ...board, script }, original);
    const ui = render(<VideoBranding {...props} script={cues} />);
    await user.click(screen.getByRole("button", { name: words.title }));
    const load = screen.getByRole("button", { name: words.scriptImport });
    expect(load).toBeDisabled();
    expect(screen.getByDisplayValue("Fast")).toBeInTheDocument();
    const name = words.cue.replace("{{number}}", "1");
    await user.click(
      screen.getByRole("button", { name: name + " · " + words.delete }),
    );
    ui.rerender(<VideoBranding {...props} script="scriptTimeline" />);
    expect(load).toBeDisabled();
    expect(screen.getByText(words.scriptTimeline)).toBeInTheDocument();
    ui.rerender(<VideoBranding {...props} script={cues} />);
    expect(load).toBeEnabled();
    await user.click(load);
    expect(screen.getByDisplayValue("Blue sky")).toHaveFocus();
    expect(screen.getByDisplayValue("OFox")).toBeInTheDocument();
    expect(screen.getByText(/art\.png/)).toBeInTheDocument();
    expect(load).toBeDisabled();
    expect(props.onRender).not.toHaveBeenCalled();
  },
);
