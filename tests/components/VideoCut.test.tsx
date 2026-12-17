import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoCut } from "@/components/assistant/VideoCut";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const authority = {
  sessionId: "conversation",
  expectedOwner: "me",
  expectedGeneration: 5,
};
const plan = {
  title: "Citrus",
  shots: ["a", "b"].map((id) => ({
    id,
    duration: 2,
    camera: "Dolly",
    composition: "Backlit",
    sellingPoint: "Glass",
  })),
};
const scope = { ...authority, messageId: "project" };
const files = {
  sources: [
    { id: "one", name: "Morning.mp4" },
    { id: "two", name: "Night.mp4" },
  ],
  outputs: [{ id: "old", name: "cut-1.mp4", sourceIds: ["two", "one"] }],
};
const component = (expectedOwner = "me") => (
  <VideoCut
    authority={{ ...authority, expectedOwner }}
    messageId="project"
    plan={plan}
  />
);

beforeEach(async () => {
  invoke.mockReset();
  await i18n.changeLanguage("en");
});
describe("local rough cut", () => {
  it.each([
    ["en", en],
    ["zh", zh],
    ["ja", ja],
  ] as const)(
    "renders locally and saves the preview via the native dialog in %s",
    async (language, messages) => {
      const user = userEvent.setup();
      i18n.addResourceBundle(language, "translation", messages, true, true);
      await i18n.changeLanguage(language);
      const words = messages.assistant.videoCut;
      invoke
        .mockResolvedValueOnce(files)
        .mockResolvedValueOnce({
          ...files,
          timeline: {
            version: "draft",
            clips: plan.shots.map((shot) => ({
              shotId: shot.id,
              sourceId: "one",
              startFrame: 0,
              frames: 48,
            })),
            outputId: null,
          },
        })
        .mockResolvedValueOnce({
          ...files,
          outputs: [
            ...files.outputs,
            { id: "new", name: "cut-2.mp4", sourceIds: ["one", "one"] },
          ],
        })
        .mockResolvedValueOnce(true);
      render(component());
      expect(invoke).not.toHaveBeenCalled();
      await user.tab();
      expect(screen.getByRole("button", { name: words.toggle })).toHaveFocus();
      await user.keyboard("{Enter}");
      expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
        request: { ...scope, action: "inspect" },
      });
      const first = await screen.findByRole("button", { name: /Night.mp4/ });
      first.focus();
      await user.keyboard("{Enter}");
      const item = await screen.findByRole("menuitemradio", {
        name: /Morning.mp4/,
      });
      item.focus();
      await user.keyboard("{Enter}");
      await user.click(screen.getByRole("button", { name: words.render }));
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
        request: {
          ...scope,
          action: "assemble",
          jobId: expect.any(String),
          version: "draft",
        },
      });
      const player = screen.getByLabelText(words.preview);
      expect(player.getAttribute("src")).toContain(
        "conversation/new?owner=me&generation=5",
      );
      await user.click(screen.getByRole("button", { name: words.save }));
      expect(invoke).toHaveBeenLastCalledWith("assistant_save_media", {
        request: { ...authority, attachmentId: "new" },
      });
      expect(await screen.findByRole("status")).toHaveTextContent(words.saved);
    },
  );
  it("keeps the previous copy during failure and cancellation, revokes a stale project", async () => {
    const user = userEvent.setup();
    const words = en.assistant.videoCut;
    i18n.addResourceBundle("en", "translation", en, true, true);
    let finish!: (response: typeof files) => void;
    invoke
      .mockResolvedValueOnce(files)
      .mockRejectedValueOnce("assistant_video_cut_failed")
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            finish = resolve;
          }),
      )
      .mockResolvedValueOnce(null);
    const ui = render(component());
    await user.click(screen.getByRole("button", { name: words.toggle }));
    const renderButton = await screen.findByRole("button", {
      name: words.render,
    });
    await user.click(renderButton);
    expect(await screen.findByRole("alert")).toHaveTextContent(words.failed);
    expect(screen.getByLabelText(words.preview).getAttribute("src")).toContain(
      "/old?",
    );
    await user.click(renderButton);
    const { jobId } = invoke.mock.lastCall![1].request;
    await user.click(screen.getByRole("button", { name: words.cancel }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: { ...scope, action: "cancel", jobId },
    });
    expect(screen.getByLabelText(words.preview).getAttribute("src")).toContain(
      "/old?",
    );
    ui.rerender(component("other"));
    await act(async () => finish(files));
    await waitFor(() =>
      expect(screen.queryByLabelText(words.preview)).toBeNull(),
    );
  });

  it("distinguishes identically named clips and keeps assignments when refreshing or cancelling import", async () => {
    const user = userEvent.setup();
    i18n.addResourceBundle("en", "translation", en, true, true);
    const words = en.assistant.videoCut;
    const sources = files.sources.map((file) => ({
      ...file,
      name: "generated.mp4",
    }));
    const initial = { ...files, sources };
    invoke
      .mockResolvedValueOnce(initial)
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce({
        ...initial,
        sources: [...sources, { id: "three", name: "Fresh.mp4" }],
      });
    render(component());
    await user.click(screen.getByRole("button", { name: words.toggle }));
    expect(
      await screen.findByRole("button", { name: /Shot 1 · 2 · generated.mp4/ }),
    ).toBeVisible();
    await user.click(screen.getByRole("button", { name: words.pick }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: { ...scope, action: "import" },
    });
    await user.click(screen.getByRole("button", { name: words.retry }));
    await user.click(
      screen.getByRole("button", { name: /Shot 1 · 2 · generated.mp4/ }),
    );
    expect(
      await screen.findByRole("menuitemradio", { name: /Fresh.mp4/ }),
    ).toBeVisible();
    await user.keyboard("{Escape}");
    expect(screen.getByLabelText(words.preview).getAttribute("src")).toContain(
      "/old?",
    );
  });
});

describe("timeline edits", () => {
  it("autosaves a reordered, trimmed sequence and restores a compared export without generating", async () => {
    const user = userEvent.setup();
    i18n.addResourceBundle("en", "translation", en, true, true);
    const clips = [
      { shotId: "a", sourceId: "one", startFrame: 0, frames: 48 },
      { shotId: "b", sourceId: "two", startFrame: 0, frames: 48 },
    ];
    const prior = {
      ...files,
      outputs: [
        ...files.outputs,
        { id: "cut2", name: "cut-2.mp4", sourceIds: ["one", "two"] },
      ],
      timeline: { version: "v2", clips, outputId: "cut2" },
    };
    const edited = {
      ...prior,
      timeline: { version: "v3", clips: [clips[1], clips[0]], outputId: null },
    };
    const trimmed = {
      ...prior,
      timeline: {
        version: "v4",
        clips: [{ ...clips[1], startFrame: 12, frames: 36 }, clips[0]],
        outputId: null,
      },
    };
    invoke
      .mockResolvedValueOnce(prior)
      .mockResolvedValueOnce(edited)
      .mockResolvedValueOnce(trimmed)
      .mockResolvedValueOnce({
        ...prior,
        timeline: { version: "v5", clips, outputId: "old" },
      });
    render(component());
    await user.click(screen.getByRole("button", { name: "Local rough cut" }));
    const grip = await screen.findByRole("button", { name: "Move shot 2" });
    grip.focus();
    await user.keyboard("{Alt>}{ArrowUp}{/Alt}");
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        action: "edit",
        version: "v2",
        clips: edited.timeline.clips,
      },
    });
    await user.click(screen.getByRole("button", { name: "Trim shot 1" }));
    const start = screen.getByRole("spinbutton", { name: "First frame" });
    await user.clear(start);
    await user.type(start, "12{Enter}");
    await waitFor(() =>
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
        request: {
          ...scope,
          action: "edit",
          version: "v3",
          clips: trimmed.timeline.clips,
        },
      }),
    );
    await user.click(screen.getByRole("button", { name: "Compare cuts" }));
    expect(document.querySelectorAll("video")).toHaveLength(2);
    await user.click(screen.getByRole("button", { name: "Restore cut 1" }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        action: "restore",
        version: "v4",
        attachmentId: "old",
      },
    });
    expect(
      screen.getByLabelText("Rough cut preview").getAttribute("src"),
    ).toContain("/old?");
    expect(invoke).toHaveBeenCalledTimes(4);
  });
});

it("refreshes and expands a locally remixed cut only for the same active project", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  invoke.mockResolvedValueOnce(files);
  render(component());
  const update = (detail: typeof scope) =>
    act(() => {
      window.dispatchEvent(
        new CustomEvent("ofox-video-cut-updated", { detail }),
      );
    });
  update({ ...scope, expectedGeneration: scope.expectedGeneration + 1 });
  update({ ...scope, messageId: "other" });
  expect(invoke).not.toHaveBeenCalled();
  update(scope);
  expect(await screen.findByLabelText("Rough cut preview")).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("jumps to burnt-in text and saves the corresponding clean MP4 and SRT", async () => {
  const user = userEvent.setup();
  i18n.addResourceBundle("en", "translation", en, true, true);
  const words = en.assistant.videoBrand;
  const clips = plan.shots.map((s) => ({
    shotId: s.id,
    sourceId: "one",
    startFrame: 0,
    frames: 48,
  }));
  const captions = [{ text: "Fresh", startFrame: 12, endFrame: 48 }];
  invoke
    .mockResolvedValueOnce({
      ...files,
      variants: { old: { cleanId: "clean", srtId: "srt" } },
      timeline: {
        version: "branded",
        clips,
        outputId: "old",
        layer: { brand: { logo: null, title: null, captions } },
      },
    })
    .mockResolvedValue(true);
  render(component());
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  await user.click(await screen.findByRole("button", { name: /Fresh/ }));
  expect(
    (screen.getByLabelText(en.assistant.videoCut.preview) as HTMLVideoElement)
      .currentTime,
  ).toEqual(0.5);
  for (const [name, attachmentId] of [
    [words.clean, "clean"],
    [words.srt, "srt"],
  ]) {
    await user.click(screen.getByRole("button", { name }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_save_media", {
      request: { ...authority, attachmentId },
    });
  }
  expect(await screen.findByRole("status")).toHaveTextContent(words.saved);
});

it("makes out-of-range layer timing visible before a shortened cut is rendered", async () => {
  const user = userEvent.setup();
  i18n.addResourceBundle("en", "translation", en, true, true);
  const clips = plan.shots.map((s) => ({
    shotId: s.id,
    sourceId: "one",
    startFrame: 0,
    frames: 12,
  }));
  const captions = [{ text: "Fresh", startFrame: 12, endFrame: 48 }];
  invoke.mockResolvedValueOnce({
    ...files,
    timeline: {
      version: "shorter",
      clips,
      outputId: null,
      layer: { brand: { logo: null, title: null, captions } },
    },
  });
  render(component());
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(
    en.assistant.videoBrand.timing,
  );
  expect(
    screen.getByRole("button", { name: en.assistant.videoCut.render }),
  ).toBeDisabled();
  expect(
    screen.getByRole("button", { name: en.assistant.videoBrand.title }),
  ).toBeEnabled();
});
it("adapts an existing cut locally, displays the right aspect and lets the user check the safe area", async () => {
  const user = userEvent.setup();
  i18n.addResourceBundle("en", "translation", en, true, true);
  const clips = plan.shots.map((s) => ({
    shotId: s.id,
    sourceId: "one",
    startFrame: 0,
    frames: 48,
  }));
  const before = {
    ...files,
    timeline: { version: "old", clips, outputId: "old" },
  };
  const framing = { shape: "landscape", fit: "safe", anchor: "center" };
  const after = {
    ...files,
    outputs: [
      ...files.outputs,
      { id: "wide", name: "wide.mp4", sourceIds: ["one", "one"] },
    ],
    layouts: { wide: framing },
    timeline: { version: "new", clips, outputId: "wide", framing },
  };
  invoke.mockResolvedValueOnce(before).mockResolvedValueOnce(after);
  render(component());
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Reframe video" }),
  );
  await user.click(screen.getByRole("button", { name: "16∶9" }));
  await user.click(screen.getByRole("button", { name: "Export new framing" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
    request: {
      ...scope,
      action: "reframe",
      jobId: expect.any(String),
      version: "old",
      framing,
    },
  });
  const player = screen.getByLabelText(en.assistant.videoCut.preview);
  expect(player).toHaveStyle({ aspectRatio: "1280 / 720" });
  await user.click(screen.getByRole("button", { name: "Check safe area" }));
  expect(screen.getByText("10% margin")).toBeVisible();
  expect(player).not.toHaveAttribute("controls");
  expect(screen.getByRole("button", { name: "Play preview" })).toBeVisible();
  expect(screen.getByRole("slider", { name: "Review frame" })).toBeVisible();
  act(() => {
    Object.defineProperty(player, "duration", { value: 4 });
    (player as HTMLVideoElement).currentTime = 0.041666;
    player.dispatchEvent(new Event("seeked"));
  });
  expect(screen.getByRole("slider", { name: "Review frame" })).toHaveValue("1");
  await user.click(screen.getByRole("button", { name: "Check safe area" }));
  expect(player).toHaveAttribute("controls");
  expect(invoke).toHaveBeenCalledTimes(2);
});

describe("restoring cut framing", () => {
  beforeEach(() => {
    const previous = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = vi.fn();
    return () => {
      HTMLElement.prototype.scrollIntoView = previous;
    };
  });
  it("keeps the restored framing mode with black bars", async () => {
    const user = userEvent.setup();
    i18n.addResourceBundle("en", "translation", en, true, true);
    const clips = plan.shots.map((s) => ({
      shotId: s.id,
      sourceId: "one",
      startFrame: 0,
      frames: 48,
    }));
    const framing = { shape: "square", fit: "contain", anchor: "center" };
    invoke.mockResolvedValueOnce({
      ...files,
      layouts: { old: framing },
      timeline: { version: "restored", clips, outputId: "old", framing },
    });
    render(component());
    await user.click(
      screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Reframe video" }),
    );
    expect(screen.getByLabelText("Framing")).toHaveTextContent(
      "Fit with black bars",
    );
    await user.click(screen.getByLabelText("Framing"));
    expect(await screen.findAllByRole("option")).toHaveLength(3);
  });

  it.each([true, false])(
    "preserves mixed-cut edge matching or explicitly turns it off on re-export (initial matching %s)",
    async (matched) => {
      const user = userEvent.setup();
      i18n.addResourceBundle("en", "translation", en, true, true);
      const words = en.assistant.videoFraming;
      const clips = plan.shots.map((shot, i) => ({
        shotId: shot.id,
        sourceId: i ? "one" : "photo",
        startFrame: 0,
        frames: 48,
        photoMove: i
          ? undefined
          : { startZoom: 100, endZoom: 100, x: 50, y: 50 },
      }));
      const plain = { shape: "portrait", fit: "contain", anchor: "center" };
      const matching = { ...plain, matchEdges: true };
      const framing = matched ? matching : plain;
      const library = {
        ...files,
        sources: [...files.sources, { id: "photo", name: "glass.png" }],
        canMatchEdges: true,
        timeline: { version: "mixed", clips, outputId: "old", framing },
      };
      invoke.mockResolvedValue(library);
      render(component());
      await user.click(
        screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
      );
      await user.click(
        await screen.findByRole("button", { name: words.title }),
      );
      const menu = screen.getByLabelText(words.fit);
      expect(menu).toHaveTextContent(
        matched ? "Match the source photo" : words.contain,
      );
      if (matched) {
        expect(screen.getByText(words.matchedHint)).toBeVisible();
        await user.click(screen.getByRole("button", { name: words.export }));
        expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
          request: {
            ...scope,
            action: "reframe",
            version: "mixed",
            jobId: expect.any(String),
            framing: matching,
          },
        });
      }
      await user.click(menu);
      await user.click(
        await screen.findByRole("option", {
          name: matched ? words.contain : "Match the source photo",
        }),
      );
      expect(
        screen.getByText(matched ? words.containHint : words.matchedHint),
      ).toBeVisible();
      await user.click(screen.getByRole("button", { name: words.export }));
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
        request: {
          ...scope,
          action: "reframe",
          version: "mixed",
          jobId: expect.any(String),
          framing: matched ? plain : matching,
        },
      });
    },
  );
});

describe("single-photo brand sequence", () => {
  beforeEach(() => {
    i18n.addResourceBundle("en", "translation", en, true, true);
  });
  const brand = {
    ...plan,
    inputIds: ["photo"],
    shots: plan.shots.map((s) => ({ ...s, photo: 1, generateAudio: false })),
  };
  const photoFiles = {
    ...files,
    sources: [...files.sources, { id: "photo", name: "front.png" }],
    logos: [{ id: "photo", name: "front.png" }],
  };

  it("keeps one usable motion panel beside quality review when a completed project refreshes", async () => {
    const user = userEvent.setup();
    const production = {
      version: "current-quote",
      quotedAt: 1,
      inputIds: brand.inputIds,
      rows: [],
      planningUsd: null,
      videoUsd: "0.264",
      previewUsd: "0",
      previewModel: null,
      firstUsd: "0.264",
      reserveUsd: "0",
      limitUsd: "0.30",
      customLimit: true,
      belowEstimate: false,
      complete: true,
      filming: { state: "completed", jobs: [], outputId: "old" },
    };
    const timeline = {
      version: "original",
      outputId: "old",
      clips: brand.shots.map((shot, i) => ({
        shotId: shot.id,
        sourceId: files.outputs[0].sourceIds[i],
        startFrame: 0,
        frames: 48,
      })),
    };
    invoke.mockImplementation(async (cmd, { request }) =>
      cmd === "assistant_video_cut" && request.action === "inspect"
        ? { ...photoFiles, timeline }
        : null,
    );
    const panel = (version: string) => (
      <VideoCut
        plan={{ ...brand, production: { ...production, version } }}
        authority={authority}
        messageId="project"
      />
    );
    const view = render(panel(production.version));
    const toggle = screen.getByRole("button", {
      name: "Original photo motion",
    });
    await user.click(toggle);
    const button = () =>
      screen.getAllByRole("button", { name: "Create local version" });
    await screen.findByText(/front.png/);
    expect(button()).toHaveLength(1);
    view.rerender(panel("updated-quote"));
    expect(button()).toHaveLength(1);
    await user.click(toggle);
    expect(
      screen.queryByRole("button", { name: "Create local version" }),
    ).toBeNull();
    await user.click(toggle);
    expect(button()).toHaveLength(1);
    await user.click(
      screen.getByRole("button", { name: "Push in and pull back" }),
    );
    await user.click(screen.getByRole("button", { name: "3×" }));
    await user.click(button()[0]);
    const cuts = invoke.mock.calls.filter(
      ([cmd, args]) =>
        cmd === "assistant_video_cut" && args.request.action === "photoCut",
    );
    expect(cuts).toHaveLength(1);
    expect(cuts[0][1].request).toMatchObject({
      version: "original",
      sourceId: "photo",
      pushIn: true,
      zoom: 300,
    });
  });

  it("shows the photo movement in trim instead of the original generated shot description", async () => {
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce({
      ...photoFiles,
      timeline: {
        version: "local",
        outputId: null,
        clips: [
          {
            shotId: "a",
            sourceId: "photo",
            startFrame: 0,
            frames: 48,
            photoMove: { startZoom: 225, endZoom: 100, x: 50, y: 50 },
          },
          { shotId: "b", sourceId: "two", startFrame: 0, frames: 48 },
        ],
      },
    });
    render(<VideoCut plan={brand} authority={authority} messageId="project" />);
    await user.click(
      screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Trim shot 1" }),
    );
    expect(screen.getByText("Photo zoom 225% → 100%")).toBeVisible();
    expect(screen.queryByText("Backlit")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Trim shot 2" }));
    expect(screen.getByText("Backlit")).toBeVisible();
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("offers a continuous local version without a paid generation, with keyboard controls", async () => {
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce(photoFiles).mockResolvedValueOnce(null);
    render(<VideoCut plan={brand} authority={authority} messageId="project" />);
    const open = screen.getByRole("button", { name: "Original photo motion" });
    open.focus();
    await user.keyboard("{Enter}");
    expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
      request: { ...scope, action: "inspect" },
    });
    expect(await screen.findByText(/front.png/)).toBeVisible();
    expect(invoke).toHaveBeenCalledTimes(1);
    await user.click(
      screen.getByRole("button", { name: "Push in and pull back" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Create local version" }),
    );
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        action: "photoCut",
        jobId: expect.any(String),
        version: null,
        sourceId: "photo",
        pushIn: true,
        zoom: 225,
        x: 50,
        y: 50,
      },
    });
  });

  it("allows an off-centre original before any quote, without suggesting missing video files", async () => {
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce(photoFiles).mockResolvedValueOnce(null);
    render(<VideoCut plan={brand} authority={authority} messageId="project" />);
    await user.click(
      screen.getByRole("button", { name: "Original photo motion" }),
    );
    const picker = await screen.findByRole("button", {
      name: /Pick a focal point/,
    });
    picker.focus();
    await user.keyboard("{ArrowLeft}{ArrowUp}");
    expect(
      screen.getByRole("button", { name: /Horizontal 49%, vertical 49%/ }),
    ).toHaveFocus();
    expect(
      screen.queryByText(/Choose media for shots/),
    ).not.toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: "Create local version" }),
    );
    expect(invoke.mock.lastCall?.[1].request).toMatchObject({
      action: "photoCut",
      x: 49,
      y: 49,
    });
  });

  it("keeps other projects and multi-photo layouts out of single-photo motion", () => {
    render(
      <VideoCut
        plan={{ ...brand, inputIds: ["photo", "two"] }}
        authority={authority}
        messageId="project"
      />,
    );
    expect(
      screen.queryByRole("button", { name: "Original photo motion" }),
    ).not.toBeInTheDocument();
  });
});

it("repairs a single reordered shot using the timeline revision and no cloud action", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  const user = userEvent.setup();
  const photo = { id: "front", name: "front.png" };
  invoke.mockResolvedValue({
    ...files,
    sources: [...files.sources, photo],
    logos: [photo],
    repairSources: { a: "front", b: "front" },
    timeline: {
      version: "saved",
      outputId: "old",
      clips: ["b", "a"].map((shotId) => ({
        shotId,
        sourceId: "two",
        startFrame: 0,
        frames: 48,
      })),
    },
  });
  render(
    <VideoCut
      authority={authority}
      messageId="project"
      plan={{ ...plan, inputIds: ["front"] }}
    />,
  );
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  const repair = await screen.findByRole("button", {
    name: "Repair one shot locally",
  });
  repair.focus();
  await user.keyboard("{Enter}");
  await user.click(screen.getByRole("button", { name: "Shot 2 · front.png" }));
  await user.click(
    screen.getByRole("button", { name: "Render a new version" }),
  );
  expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
    request: {
      ...scope,
      jobId: expect.any(String),
      action: "replacePhoto",
      sourceId: "front",
      version: "saved",
      shotId: "a",
      motion: { kind: "still", zoom: 100, x: 50, y: 50 },
    },
  });
});

it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "distinguishes edge glow from zoom and offers local edge glow repairs in %s",
  async (language, messages) => {
    i18n.addResourceBundle(language, "translation", messages, true, true);
    await i18n.changeLanguage(language);
    const user = userEvent.setup();
    const photo = { id: "source", name: "label.png" };
    invoke.mockResolvedValueOnce({
      ...files,
      sources: [...files.sources, photo],
      repairSources: { a: photo.id },
      timeline: {
        version: "saved",
        outputId: "old",
        clips: [
          {
            shotId: "a",
            sourceId: photo.id,
            startFrame: 0,
            frames: 48,
            photoMove: {
              startZoom: 100,
              peakZoom: 165,
              endZoom: 100,
              x: 50,
              y: 50,
            },
          },
          {
            shotId: "b",
            sourceId: photo.id,
            startFrame: 0,
            frames: 48,
            photoMove: {
              startZoom: 100,
              endZoom: 100,
              x: 50,
              y: 50,
              ambient: true,
            },
          },
        ],
      },
    });
    render(component());
    await user.click(
      screen.getByRole("button", { name: messages.assistant.videoCut.toggle }),
    );
    await user.click(
      await screen.findByRole("button", {
        name: messages.assistant.photoRepair.title,
      }),
    );
    const choices = within(
      screen.getByRole("group", {
        name: messages.assistant.photoRepair.choose,
      }),
    );
    await user.click(choices.getByRole("button", { name: /label\.png/ }));
    expect.soft(screen.queryByText(/100% → 165% → 100%/)).toBeVisible();
    expect(screen.queryByText(/100% → 100%/)).toBeNull();
    const words = messages.assistant.videoRoute;
    expect(
      screen.getByText(
        i18n.t("assistant.videoRoute.local", { motion: words.ambient }),
      ),
    ).toBeVisible();
    const warning = i18n.t("assistant.photoRepair.checkCuts");
    expect(
      screen.queryByText(messages.assistant.videoRoute.continuity),
    ).toBeNull();
    expect(screen.getByText(warning)).toBeVisible();
    await user.click(
      screen.getByRole("button", { name: messages.assistant.videoRoute.push }),
    );
    expect(screen.getByText(warning)).toBeVisible();
    expect(
      screen.queryByText(messages.assistant.videoRoute.continuity),
    ).toBeNull();
    expect(invoke).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: words.ambient }));
    expect(screen.getByText(words.ambientDetail)).toBeVisible();
    expect(screen.queryByRole("slider", { name: words.zoom })).toBeNull();
    expect(screen.getByText(warning)).toBeVisible();
    invoke.mockResolvedValueOnce(files);
    await user.click(
      screen.getByRole("button", {
        name: messages.assistant.photoRepair.render,
      }),
    );
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        version: "saved",
        jobId: expect.any(String),
        action: "replacePhoto",
        sourceId: photo.id,
        shotId: "a",
        motion: { kind: "ambient", zoom: 100, x: 50, y: 50 },
      },
    });
  },
);

it("imports only the chapter's script subtitles into an editable, unreviewed draft", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  const user = userEvent.setup();
  const clips = plan.shots.map(({ id }) => ({
    shotId: id,
    sourceId: "one",
    startFrame: 0,
    frames: 48,
  }));
  invoke.mockResolvedValueOnce({
    ...files,
    timeline: { version: "v1", outputId: null, clips },
  });
  const rows = [
    { startMs: 0, endMs: 1234, visual: "Glass", voiceover: "Voice only" },
    {
      startMs: 1234,
      endMs: 3333,
      visual: "Label",
      silence: true,
      subtitle: "Two rings",
    },
    {
      startMs: 3333,
      endMs: 4000,
      visual: "End",
      silence: true,
      subtitle: "Citrus",
    },
  ];
  render(
    <VideoCut
      authority={authority}
      messageId="project"
      plan={{
        ...plan,
        chapter: {
          seriesId: "series",
          number: 2,
          count: 2,
          offsetSeconds: 30,
          seconds: 4,
          totalSeconds: 34,
        },
        script: {
          beats: [
            { startMs: 0, endMs: 4000, purpose: "Reveal", change: "Glass" },
          ],
          rows,
        },
      }}
    />,
  );
  const words = en.assistant.videoBrand;
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  await user.click(await screen.findByRole("button", { name: words.title }));
  await user.click(screen.getByRole("switch", { name: words.review }));
  const submit = screen.getByRole("button", { name: words.render });
  expect(submit).toBeEnabled();
  const load = screen.getByRole("button", {
    name: "Import captions from script",
  });
  load.focus();
  await user.keyboard("{Enter}");
  expect(submit).toBeDisabled();
  expect(screen.getByRole("switch", { name: words.review })).not.toBeChecked();
  const first = screen.getByRole("textbox", { name: "Caption 1" });
  expect(first).toHaveValue("Two rings");
  expect(screen.getByLabelText("Caption 1 · First frame")).toHaveValue(30);
  expect(screen.getByLabelText("Caption 1 · End (exclusive)")).toHaveValue(80);
  expect(screen.getByLabelText("Caption 2 · First frame")).toHaveValue(80);
  expect(screen.getByLabelText("Caption 2 · End (exclusive)")).toHaveValue(96);
  expect(screen.getByRole("textbox", { name: "Caption 2" })).toHaveValue(
    "Citrus",
  );
  expect(screen.queryByLabelText("Caption 3")).not.toBeInTheDocument();
  expect(load).toBeDisabled();
  await user.type(first, " edited");
  expect(first).toHaveValue("Two rings edited");
  expect(rows[1].subtitle).toBe("Two rings");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("offers a local still import when a cloud preview stops, with no automatic retry", async () => {
  const user = userEvent.setup();
  i18n.addResourceBundle("en", "translation", en, true, true);
  const production = {
    review: { state: "paused" as const, spentUsd: "0.02", frames: [] },
    version: "quote",
    quotedAt: 0,
    inputIds: [],
    rows: [],
    planningUsd: null,
    videoUsd: "1",
    previewUsd: "0.04",
    previewModel: "stills",
    firstUsd: "1.04",
    reserveUsd: "0",
    limitUsd: "1.04",
    customLimit: false,
    belowEstimate: false,
    complete: true,
  };
  invoke
    .mockResolvedValueOnce({ sources: [], outputs: [] })
    .mockResolvedValueOnce({
      sources: [{ id: "new", name: "Poster.png" }],
      outputs: [],
    });
  const view = render(
    <VideoCut
      authority={authority}
      messageId="project"
      plan={{ ...plan, production }}
    />,
  );
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoCut.toggle }),
  );
  const local = /import a still for this cut/i;
  await user.click(await screen.findByRole("button", { name: local }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
    request: { ...scope, action: "importImage" },
  });
  expect(invoke).toHaveBeenCalledTimes(2);
  view.rerender(component());
  expect(screen.queryByRole("button", { name: local })).toBeNull();
});
