import {
  render,
  screen,
  waitFor,
  fireEvent,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoQuality } from "@/components/assistant/VideoQuality";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "o",
  expectedGeneration: 1,
};
const timeline = {
  version: "t",
  outputId: "cut",
  clips: [{ sourceId: "raw", shotId: "sh", startFrame: 2, frames: 100 }],
};
const data = {
  version: "t",
  budgetVersion: "q",
  outputId: "cut",
  reports: [
    {
      shotId: "sh",
      sourceId: "raw",
      frames: 120,
      manual: ["lettering", "productDetails"],
      severity: 2,
      issues: [
        {
          kind: "lettering",
          value: 25,
          severity: 1,
          frame: 48,
          patch: [12, 30],
          cut: false,
        },
        { kind: "flicker", value: 30, severity: 2, frame: 72, cut: true },
      ],
      references: [
        { kind: "product", id: "a", difference: 2 },
        { kind: "opening", id: "b", difference: 5 },
      ],
    },
  ],
};
beforeEach(() => invoke.mockReset());

it("compares a local photo move only with its authorized photo, without inventing a pixel score", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const local = {
    ...data,
    reports: [
      {
        ...data.reports[0],
        frames: 0,
        sourceId: "photo",
        issues: [],
        references: [{ id: "photo", kind: "product" }],
      },
    ],
  };
  invoke
    .mockResolvedValueOnce(local)
    .mockResolvedValueOnce({ ...local, budgetVersion: null });
  render(
    <VideoQuality
      scope={scope}
      timeline={{
        ...timeline,
        clips: [{ ...timeline.clips[0], sourceId: "photo" }],
      }}
      auto
    />,
  );
  const compare = await screen.findByRole("button", {
    name: "Compare last frame",
  });
  expect(screen.queryByText(/Mean luma/)).toBeNull();
  await user.click(compare);
  expect(
    screen.getByLabelText<HTMLVideoElement>("Inspect evidence").src,
  ).toContain("/cut?");
  expect(
    screen
      .getAllByRole("img")
      .every((el) => el.getAttribute("src")?.includes("/photo/product/m/q?")),
  ).toBe(true);
  await user.click(
    screen.getByRole("button", { name: en.assistant.videoQuality.run }),
  );
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  await screen.findByText(en.assistant.videoQuality.manual.lettering);
  expect(
    screen.queryByRole("button", { name: "Compare last frame" }),
  ).toBeNull();
  expect(screen.queryByRole("img")).toBeNull();
});

it("compares the selected frame with its own approved photo and clears stale evidence", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce(data);
  const { rerender } = render(
    <VideoQuality scope={scope} timeline={timeline} auto />,
  );
  await user.click(await screen.findByRole("button", { name: /00:02.000/ }));
  const proof = screen.getByRole("group", { name: "Compare frames" });
  expect(
    within(proof)
      .getByRole("img", { name: "Product photo" })
      .getAttribute("src"),
  ).toContain("/a/product/m/q?");
  expect(
    within(proof).getByLabelText("Inspect evidence").getAttribute("src"),
  ).toContain("/raw?");
  expect(within(proof).getByText(/logo shape/i)).toBeVisible();
  const magnify = within(proof).getByRole("button", { name: "Magnify photo" });
  magnify.focus();
  await user.keyboard("{Enter}");
  expect(magnify).toHaveAttribute("aria-pressed", "true");
  await user.keyboard("{Escape}");
  expect(magnify).toHaveAttribute("aria-pressed", "false");
  await user.click(magnify);
  expect(magnify).toHaveAttribute("aria-pressed", "true");
  await user.click(screen.getByRole("button", { name: "Compare last frame" }));
  expect(
    within(proof).getByRole("button", { name: "Magnify photo" }),
  ).toHaveAttribute("aria-pressed", "false");
  const player = screen.getByLabelText<HTMLVideoElement>("Inspect evidence");
  expect(player.src).toContain("/cut?");
  expect(player.controls).toBe(false);
  expect(
    within(proof).getByRole("slider", { name: en.assistant.videoFraming.seek }),
  ).toBeVisible();
  fireEvent.loadedMetadata(player);
  expect(player.currentTime).toBeCloseTo(99.5 / 24);
  expect(player).toHaveFocus();
  rerender(
    <VideoQuality
      scope={{ ...scope, expectedGeneration: 2 }}
      timeline={timeline}
      auto={false}
    />,
  );
  expect(screen.queryByRole("group", { name: "Compare frames" })).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("seeks both sides of a cut and the exact start of a flagged hold in the exported timeline", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...data,
    review: {
      audio: "aligned",
      captions: "none",
      issues: [{ kind: "jump", shot: 2, frame: 100, value: 42 }],
    },
    reports: [
      data.reports[0],
      {
        ...data.reports[0],
        shotId: "other",
        sourceId: "otherSrc",
        references: [],
        issues: [
          {
            kind: "hold",
            frame: 212,
            compareFrame: 172,
            value: 7,
            cut: true,
            severity: 1,
          },
        ],
      },
    ],
  });
  render(
    <VideoQuality
      scope={scope}
      timeline={{
        ...timeline,
        clips: [
          ...timeline.clips,
          { shotId: "other", sourceId: "otherSrc", startFrame: 0, frames: 120 },
        ],
      }}
      auto
    />,
  );
  const check = (name: string, frame: number) => {
    const player = screen.getByLabelText<HTMLVideoElement>(name);
    expect(player.src).toContain("/cut?");
    fireEvent.loadedMetadata(player);
    expect(player.currentTime).toBeCloseTo((frame + 0.5) / 24);
  };
  await user.click(await screen.findByRole("button", { name: /4.17/ }));
  check("Before cut", 99);
  check("Inspect evidence", 100);
  await user.click(screen.getByRole("button", { name: /00:08.833/ }));
  check("Start of hold", 172);
  check("Inspect evidence", 212);
  expect(screen.queryByLabelText("Before cut")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
});
it.each([
  ["zh", zh],
  ["en", en],
  ["ja", ja],
] as const)(
  "shows local analysis, manual checks, and seeks within the right clip in %s",
  async (lang, locale) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const labels = locale.assistant.videoQuality;
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce(data);
    const view = render(
      <VideoQuality scope={scope} timeline={timeline} auto />,
    );
    expect(
      await screen.findByText(labels.manual.lettering, { exact: false }),
    ).toBeVisible();
    expect(invoke).toHaveBeenCalledWith("assistant_video_quality", {
      request: { ...scope, version: "t" },
    });
    expect(screen.getAllByRole("img")).toHaveLength(2);
    expect(
      screen.getByRole("img", { name: labels.refs.product }),
    ).toBeVisible();
    const refs = screen.getAllByRole("img").map((i) => i.getAttribute("src"));
    expect(refs.some((r) => r?.includes("/product/m/q?"))).toBe(true);
    for (const [seconds, id] of [
      [2, "raw"],
      [3, "cut"],
    ] as const) {
      await user.click(
        screen.getByRole("button", {
          name: new RegExp("00:0" + seconds + "\\.000"),
        }),
      );
      const player = view.container.querySelector("video")!;
      expect(player.src).toContain("/" + id + "?");
      fireEvent.loadedMetadata(player);
      expect(player.currentTime).toBeCloseTo(seconds + 0.5 / 24);
    }
    expect(invoke).toHaveBeenCalledTimes(1);
  },
);
it.each([
  ["zh", zh, "原图"],
  ["en", en, "Source photo"],
  ["ja", ja, "元画像"],
] as const)(
  "uses source labels in quality checks without changing photo access in %s",
  async (lang, locale, sourceName) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    const row = data.reports[0];
    invoke.mockResolvedValueOnce({
      ...data,
      reports: [
        {
          ...row,
          issues: ["product", "appearance"].map((kind) => ({
            ...row.issues[0],
            kind,
          })),
        },
        {
          ...row,
          shotId: "other",
          sourceId: "raw2",
          manual: ["noProduct"],
          references: [],
          issues: [],
        },
      ],
    });
    render(
      <VideoQuality
        scope={scope}
        timeline={{
          ...timeline,
          clips: [
            ...timeline.clips,
            { ...timeline.clips[0], shotId: "other", sourceId: "raw2" },
          ],
        }}
        auto
        sourcesOnly
      />,
    );
    const labels = locale.assistant.videoQuality;
    const photo = await screen.findByRole("img", { name: sourceName });
    expect(photo.getAttribute("src")).toContain("/product/m/q?");
    expect(
      screen.getByText(labels.sources.manual.productDetails),
    ).toBeVisible();
    const noPhoto = screen.getByText(labels.sources.manual.noProduct);
    await userEvent.click(
      noPhoto.closest("details")!.querySelector("summary")!,
    );
    expect(noPhoto).toBeVisible();
    for (const issue of ["appearance", "product"] as const)
      expect(
        screen.getByText(
          labels.sources.issues[issue].replace("{{value}}", "25"),
        ),
      ).toBeVisible();
    expect(screen.getByText(labels.manual.lettering)).toBeVisible();
    expect(screen.queryByText(labels.refs.product)).toBeNull();
  },
);
it("ignores edited or stale revisions and can retry locally", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const labels = en.assistant.videoQuality;
  invoke
    .mockResolvedValueOnce({ ...data, version: "older" })
    .mockResolvedValueOnce(data);
  const v = render(<VideoQuality scope={scope} timeline={timeline} auto />);
  expect(await screen.findByRole("alert")).toHaveTextContent(labels.failed);
  expect(screen.queryByRole("img")).toBeNull();
  await user.click(screen.getByRole("button", { name: labels.run }));
  await waitFor(() => expect(screen.getAllByRole("img")).toHaveLength(2));
  v.rerender(
    <VideoQuality
      scope={scope}
      timeline={{ ...timeline, clips: [...timeline.clips] }}
      auto
    />,
  );
  await new Promise((resolve) => setTimeout(resolve, 25));
  expect(invoke).toHaveBeenCalledTimes(2);
  v.rerender(
    <VideoQuality
      scope={scope}
      timeline={{ ...timeline, outputId: "changed" }}
      auto={false}
    />,
  );
  expect(screen.queryByRole("img")).toBeNull();
  v.rerender(
    <VideoQuality
      scope={scope}
      timeline={{ ...timeline, version: "t2" }}
      auto={false}
    />,
  );
  expect(screen.queryByRole("img")).toBeNull();
});
