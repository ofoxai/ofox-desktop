import { describe, expect, it } from "vitest";
import { parseVideoRevision } from "@/lib/api/videoRevision";

describe("local video revision", () => {
  it.each([
    ["保留最后的示意图，把开头改成反问", "opening", "反问", undefined],
    ["只改开头，改成「瓶肩去哪了？」", "opening", "瓶肩去哪了？", undefined],
    ["只把第二句旁白改成“保留一线蓝”。", "voiceover", "保留一线蓝", 2],
    [
      "把第三镜画面改成逆光下的瓶子，其他保持不变",
      "composition",
      "逆光下的瓶子",
      3,
    ],
    ["第三镜改成水滴慢动作", "composition", "水滴慢动作", 3],
    ["Change only the first subtitle to “See it?”", "subtitle", "See it?", 1],
    [
      "Replace shot 3 with a locked-off pan",
      "composition",
      "a locked-off pan",
      3,
    ],
    ["第2カットを「夕焼け」に変更", "composition", "夕焼け", 2],
    ["冒頭を「よく見て」に変更", "opening", "よく見て", undefined],
  ] as const)("recognizes %s", (text, field, value, number) => {
    expect(parseVideoRevision(text)).toEqual({
      kind: "replace",
      field,
      value,
      number,
    });
  });
  it("preserves user-quoted phrases and rejects ambiguity", () => {
    expect(parseVideoRevision("只改一句，把「旧词」换成「新词」")).toEqual({
      kind: "replace",
      field: "line",
      find: "旧词",
      value: "新词",
    });
    for (const text of [
      "第三镜怎么改？",
      "重拍第三镜",
      "请翻译：把开头改成夏天",
      "Change shot 2 to what?",
      "第2镜改成雪，第三镜改成树",
      "只改开头，先别改",
      "改成英文版",
      "把第一版开头改成星空",
      "开头改成什么好",
      "第二句改成哪种风格？",
    ])
      expect(parseVideoRevision(text), text).toBeUndefined();
  });
});

import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import i18n from "i18next";
import { beforeEach, vi } from "vitest";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoRevision } from "@/components/assistant/VideoRevision";
import { useVideoEdit } from "@/components/assistant/useVideoEdit";
import { presentVideoRevision } from "@/lib/api/videoRevision";
import type {
  AssistantMessage,
  AssistantVideoProject,
} from "@/lib/api/assistant";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const scope = {
  sessionId: "s",
  messageId: "m",
  expectedGeneration: 1,
  expectedOwner: "o",
};
const plan: AssistantVideoProject = {
  apex: "ofox.ai",
  title: "Dawn",
  shots: ["a", "b", "c"].map((id) => ({
    id,
    duration: 5,
    composition: id,
    camera: "pan",
  })),
};
const changes = [
  { index: 1, field: "composition" as const, before: "b", after: "雨滴" },
];
const inspected = {
  version: "v1",
  plan,
  diffs: [],
  locked: false,
  shotIds: [],
};
const proposal = { ...inspected, locked: true, diffs: changes, shotIds: ["b"] };
beforeEach(() => invoke.mockReset());
it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "previews a local statement, cancels, confirms locks, and never resubmits in %s",
  async (lang, locale) => {
    i18n.addResourceBundle(lang, "translation", locale, true, true);
    await i18n.changeLanguage(lang);
    let answer: Promise<boolean> | undefined;
    function Editor() {
      const edit = useVideoEdit(
        [
          { id: "m", videoProject: plan, status: "completed" },
        ] as AssistantMessage[],
        "ofox.ai",
      );
      return (
        <>
          <button
            onClick={() => {
              edit.selectVideoProject(scope, true);
              answer = edit.handleVideoEdit(
                "第三镜改成雨滴",
                scope,
                false,
                () => true,
              );
            }}
          >
            Edit
          </button>
          <VideoRevision plan={plan} scope={scope} />
        </>
      );
    }
    const user = userEvent.setup();
    render(<Editor />);
    const open = async () => {
      invoke.mockResolvedValueOnce(inspected).mockResolvedValueOnce(proposal);
      await user.click(screen.getByText("Edit"));
      await screen.findByText("雨滴");
      expect(screen.getByRole("dialog")).toHaveTextContent("Dawn");
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_revision", {
        request: {
          ...scope,
          action: "preview",
          version: "v1",
          change: {
            kind: "replace",
            field: "composition",
            number: 3,
            value: "雨滴",
          },
        },
      });
    };
    await open();
    await user.keyboard("{Escape}");
    expect(await answer).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(2);
    await open();
    const apply = screen.getByRole("button", {
      name: locale.assistant.videoRevision.unlock,
    });
    let finish!: (value: unknown) => void;
    invoke.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    await user.dblClick(apply);
    expect(invoke).toHaveBeenCalledTimes(5);
    expect(invoke.mock.calls[4][1].request).toMatchObject({
      action: "apply",
      confirmLocks: true,
      version: "v1",
    });
    await act(async () => finish({ ...proposal, version: "v2" }));
    expect(await answer).toBe(true);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  },
);
it("rejects late preview after switching projects and keeps previous withdrawn drafts read only", async () => {
  const history = [
    { id: "i1", at: 1, diffs: changes, withdrawal: false },
    { id: "i2", at: 2, diffs: [], withdrawal: true },
  ];
  const v = render(
    <VideoRevision scope={scope} plan={{ ...plan, editHistory: history }} />,
  );
  expect(
    screen.queryByRole("button", { name: ja.assistant.videoRevision.restore }),
  ).toBeNull();
  let finish!: (result: unknown) => void;
  invoke.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  let answer!: Promise<boolean>;
  act(() => {
    answer = presentVideoRevision(scope, { kind: "restore", id: "i1" });
  });
  v.rerender(
    <VideoRevision scope={{ ...scope, messageId: "m2" }} plan={plan} />,
  );
  await act(async () => finish(inspected));
  expect(await answer).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("targets a script row independently from the ordinal of a spoken line", () => {
  expect(parseVideoRevision("第2段旁白改成「慢一点」")).toEqual({
    kind: "replace",
    field: "voiceover",
    row: 2,
    value: "慢一点",
  });
  expect(parseVideoRevision("第二句旁白改成「慢一点」")).toEqual({
    kind: "replace",
    field: "voiceover",
    number: 2,
    value: "慢一点",
  });
});

it("uses the same whole-film timecodes as the script for later chapters", () => {
  const chapter: AssistantVideoProject = {
    ...plan,
    chapter: {
      seriesId: "series",
      count: 2,
      number: 2,
      offsetSeconds: 60,
      seconds: 15,
      totalSeconds: 75,
    },
    script: {
      beats: [],
      rows: [{ startMs: 0, endMs: 15000, visual: "now" }],
    },
    editHistory: [
      {
        id: "e1",
        withdrawal: false,
        at: 1,
        diffs: [{ field: "visual", index: 0, before: "then", after: "now" }],
      },
    ],
  };
  render(<VideoRevision scope={scope} plan={chapter} />);
  expect(screen.getByText(/01:00\.000 – 01:15\.000/)).toBeInTheDocument();
});
