import {
  render,
  screen,
  within,
  waitFor,
  fireEvent,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, it, expect, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<typeof import("@tauri-apps/api/core")>()),
  invoke,
}));
const authority = {
  sessionId: "sid",
  expectedOwner: "owner",
  expectedGeneration: 5,
};
const plan = {
  title: "Glass",
  apex: "ofox.ai",
  shots: [
    {
      id: "s",
      duration: 10,
      sellingPoint: "Pure",
      composition: "Side view",
      camera: "Pan",
      model: "incompatible",
    },
  ],
};
const option = {
  model: "good/video",
  resolution: "720p",
  aspectRatio: "9:16",
  generateAudio: false,
  costUsd: "10",
};
const row = {
  shotId: "s",
  requestedModel: "incompatible",
  selected: null,
  issue: "duration",
  options: [option],
};
const quote = {
  version: "one",
  firstUsd: "0",
  reserveUsd: "0",
  limitUsd: "0",
  complete: false,
  rows: [row],
  previewUsd: "0",
  images: [],
  quotedAt: 1000,
};
const valid = {
  ...quote,
  version: "two",
  firstUsd: "10",
  reserveUsd: "2",
  limitUsd: "12",
  complete: true,
  rows: [{ ...row, issue: null, selected: option }],
};
beforeEach(async () => {
  invoke.mockReset();
  for (const [language, data] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(language, "translation", data, true, true);
  await i18n.changeLanguage("en");
});
it("requires an explicit model switch for the affected shot and explains a lower cap before saving it", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce(quote)
    .mockResolvedValueOnce(valid)
    .mockResolvedValueOnce({ ...valid, version: "three", limitUsd: "9" });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  expect(invoke).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText("incompatible")).toBeVisible();
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: { ...authority, messageId: "mid", action: "quote" },
  });
  await user.click(screen.getByRole("button", { name: /good\/video/ }));
  const dialog = screen.getByRole("dialog");
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.keyboard("{Escape}");
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(dialog).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /good\/video/ }));
  await user.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Switch this shot",
    }),
  );
  expect(await screen.findByText("$10")).toBeVisible();
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "switch",
      version: "one",
      shotId: "s",
      model: "good/video",
    },
  });
  expect(
    screen.queryByRole("textbox", { name: "Budget limit (USD)" }),
  ).toBeNull();
  await user.click(screen.getByRole("button", { name: "Adjust limit" }));
  const limit = screen.getByRole("textbox", { name: "Budget limit (USD)" });
  expect(limit).toHaveValue("12");
  await user.clear(limit);
  await user.type(limit, "9");
  expect(screen.getByRole("status")).toHaveTextContent(
    /below the first estimate/i,
  );
  expect(invoke).toHaveBeenCalledTimes(2);
  await user.click(screen.getByRole("button", { name: "Save limit" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
      request: {
        ...authority,
        messageId: "mid",
        action: "limit",
        version: "two",
        limitUsd: "9",
      },
    }),
  );
});
it("never offers a project from a reply with no recorded region for paid work", () => {
  render(
    <VideoStoryboard
      plan={{ ...plan, apex: undefined }}
      authority={authority}
      messageId="legacy"
    />,
  );
  expect(screen.queryByRole("button", { name: "Models & budget" })).toBeNull();
});

it("viewing the saved budget keeps its version, only deliberate repricing requests a refresh", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue(valid);
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  const open = screen.getByRole("button", { name: "Models & budget" });
  await user.click(open);
  await screen.findByText("$10");
  await user.click(open);
  await user.click(open);
  await screen.findByText("$10");
  await user.click(screen.getByRole("button", { name: "Refresh prices" }));
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "refresh",
      version: "two",
    },
  });
});

it("reviews the entire storyboard and confirms previews separately from production", async () => {
  const user = userEvent.setup();
  invoke
    .mockResolvedValueOnce({
      ...valid,
      previewUsd: "0.02",
      previewModel: "test/image",
    })
    .mockResolvedValueOnce({
      ...valid,
      version: "review",
      review: {
        state: "ready",
        spentUsd: "0.02",
        frames: [{ shotId: "s", attachmentId: "first" }],
      },
    });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(
    await screen.findByRole("button", { name: "Review storyboard" }),
  );
  const dialog = screen.getByRole("dialog");
  for (const text of ["Glass", "Pure", "Side view", "Pan", "$0.02", "$12"])
    expect(dialog).toHaveTextContent(text);
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(
    within(dialog).getByRole("button", { name: "Create previews only" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "preview",
      version: "two",
    },
  });
  expect(await screen.findByRole("img", { name: /Shot 1/ })).toHaveAttribute(
    "src",
    expect.stringContaining("/sid/first?owner=owner&generation=5"),
  );
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("summarizes estimates in both approvals but keeps precise values and the saved limit", async () => {
  const user = userEvent.setup();
  const estimate = {
    ...valid,
    planningUsd: "0.01253777",
    videoUsd: "0.264",
    firstUsd: "0.27653777",
    limitUsd: "0.3012345",
    customLimit: true,
    rows: [{ ...row, issue: null, selected: { ...option, costUsd: "0.264" } }],
  };
  invoke.mockResolvedValueOnce(estimate).mockResolvedValueOnce({
    ...estimate,
    version: "preview",
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "first" }],
    },
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText("$0.3012345")).toBeVisible();
  await user.click(
    await screen.findByRole("button", { name: "Review storyboard" }),
  );
  const preview = within(screen.getByRole("dialog"));
  expect(preview.getByText(/Limit \$0\.3012345/)).toBeVisible();
  expect(preview.getByText(/≈\$0\.2765/)).toHaveAttribute(
    "title",
    expect.stringContaining("$0.27653777"),
  );
  await user.click(
    preview.getByRole("button", { name: "Create previews only" }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Review production" }),
  );
  const modal = within(screen.getByRole("dialog"));
  expect(modal.getByText("≈$0.0125")).toHaveAttribute("title", "$0.01253777");
  expect(modal.getByText("≈$0.2887")).toHaveAttribute("title", "$0.28869673");
  expect(modal.getByText("$0.3012345")).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("shows media progress only for the matching active video call and keeps terminal receipts authoritative", async () => {
  const user = userEvent.setup();
  const current = {
    ...valid,
    planningUsd: "0.01253777",
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "a" }],
    },
  };
  const job = {
    shotId: "s",
    callId: "mine",
    status: "queued",
    heldUsd: "0.088",
  };
  invoke
    .mockResolvedValueOnce({
      ...current,
      filming: { state: "queued", jobs: [job] },
    })
    .mockResolvedValueOnce({
      ...current,
      filming: {
        state: "completed",
        jobs: [
          { ...job, status: "completed", heldUsd: "0", costUsd: "0.0886165" },
        ],
      },
    });
  const fixture = (
    status: "queued" | "in_progress" | "downloading",
    apex = plan.apex,
  ) => {
    const record = {
      kind: "video" as const,
      toolCallId: "mine",
      apex,
      model: option.model,
      params: { duration: 10, resolution: "720p" },
      status,
      inputIds: [],
      outputs: [],
      cost: null,
    };
    return (
      <VideoStoryboard
        plan={plan}
        authority={authority}
        messageId="mid"
        generations={[
          {
            ...record,
            toolCallId: "other",
            status: "downloading",
            apex: plan.apex,
          },
          record,
        ]}
      />
    );
  };
  const { rerender } = render(fixture("in_progress", "ofox.io"));
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/Shot 1 · Submitted/)).toBeVisible();
  rerender(fixture("queued"));
  expect(screen.getByText(/Shot 1 · Queued/)).toBeVisible();
  rerender(fixture("in_progress"));
  expect(screen.getByText(/Shot 1 · Generating/)).toBeVisible();
  rerender(fixture("downloading"));
  expect(screen.getByText(/Shot 1 · Downloading/)).toBeVisible();
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/Shot 1 · Completed/)).toHaveTextContent(
    "Provider reported ≈$0.0886",
  );
  expect(screen.getByTitle("$0.0886165")).toBeVisible();
});

it("requires a new, separate approval for the current frames and spending limit", async () => {
  const user = userEvent.setup();
  const ready = {
    ...valid,
    planningUsd: "0.01",
    videoUsd: "10",
    previewUsd: "0.02",
    review: {
      state: "ready",
      spentUsd: "0.02",
      frames: [{ shotId: "s", attachmentId: "a" }],
    },
  };
  invoke
    .mockResolvedValueOnce(ready)
    .mockResolvedValueOnce({ ...ready, version: "declined" })
    .mockResolvedValueOnce({
      ...ready,
      filming: {
        state: "queued",
        jobs: [{ shotId: "s", status: "queued", heldUsd: "10" }],
      },
    });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  const open = await screen.findByRole("button", { name: "Review production" });
  await user.click(open);
  const confirmation = screen.getByRole("dialog");
  expect(confirmation).toHaveTextContent("$11.97");
  expect(confirmation).toHaveTextContent("$0.03");
  expect(confirmation).toHaveTextContent("$10");
  expect(within(confirmation).getByRole("img")).toBeVisible();
  expect(
    within(confirmation).getByRole("button", {
      name: "Approve video production",
    }),
  ).toBeDisabled();
  await user.click(
    within(confirmation).getByRole("button", { name: "Keep editing" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "declineVideo",
      version: "two",
    },
  });
  await user.click(open);
  fireEvent.load(within(screen.getByRole("dialog")).getByRole("img"));
  await user.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Approve video production",
    }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "produce",
      version: "declined",
    },
  });
  expect(
    screen.queryByRole("button", { name: "Review production" }),
  ).toBeNull();
});

it("shows a completed automatic cut without another approval or a new job", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue({
    ...valid,
    videoUsd: "10",
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "first" }],
    },
    filming: {
      state: "completed",
      outputId: "cut",
      jobs: [
        {
          shotId: "s",
          status: "completed",
          costUsd: "9.5",
          heldUsd: "0",
          outputId: "clip",
        },
      ],
    },
  });
  const { container } = render(
    <VideoStoryboard plan={plan} authority={authority} messageId="mid" />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText("Your first cut is ready")).toBeVisible();
  expect(container.querySelector("video")).toHaveAttribute(
    "src",
    expect.stringContaining("/sid/cut?owner=owner&generation=5"),
  );
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(
    screen.queryByRole("button", { name: "Approve video production" }),
  ).toBeNull();
});

it("requires a single-request exception for an unpriced shot and explains a price change", async () => {
  const user = userEvent.setup();
  const next = {
    ...valid,
    complete: false,
    videoUsd: "0",
    priceChange: { previousUsd: "0.3", currentUsd: "1", deltaUsd: "0.7" },
    rows: [
      { ...row, selected: { ...option, model: "other/video", costUsd: null } },
    ],
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "first" }],
    },
  };
  invoke
    .mockResolvedValueOnce(next)
    .mockResolvedValueOnce({ ...next, filming: { state: "paused", jobs: [] } });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/price changed/i)).toHaveTextContent(
    /difference is unknown/i,
  );
  await user.click(screen.getByRole("button", { name: "Review production" }));
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent(/cannot guarantee/i);
  expect(dialog).toHaveTextContent("good/video");
  fireEvent.load(within(dialog).getByRole("img"));
  await user.click(
    within(dialog).getByRole("button", {
      name: /approve only shot 1.*other\/video/i,
    }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "produceOnce",
      version: "two",
    },
  });
});

it("offers measured guidance for a matching shot while keeping a requested model until approved", async () => {
  const user = userEvent.setup();
  const mini = {
    ...option,
    model: "bytedance/seedance-2.0-mini",
    resolution: "480p",
    costUsd: "0.088",
  };
  const water = { ...mini, model: "alibaba/happywan", costUsd: "0.25" };
  const matching = {
    ...plan,
    shots: [
      {
        ...plan.shots[0],
        duration: 5,
        composition: "Macro detail of a water droplet on glass",
      },
    ],
  };
  invoke.mockResolvedValue({
    ...valid,
    rows: [
      {
        ...row,
        selected: mini,
        requestedModel: mini.model,
        options: [mini, water],
      },
    ],
  });
  render(
    <VideoStoryboard plan={matching} authority={authority} messageId="mid" />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/172.22/)).toHaveTextContent("HappyWan");
  expect(screen.getByText(/172.22/)).toHaveTextContent("$0.25");
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(
    screen.getByRole("button", { name: /Compare with HappyWan/ }),
  );
  expect(screen.getByRole("dialog")).toHaveTextContent(water.model);
  await user.keyboard("{Escape}");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("pauses a queued project and retries a saved download without production approval", async () => {
  const user = userEvent.setup();
  const job = { shotId: "s", status: "queued", heldUsd: "0.1" };
  const q = {
    ...valid,
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "pic" }],
    },
    filming: { state: "queued", jobs: [job] },
  };
  invoke
    .mockResolvedValueOnce(q)
    .mockResolvedValueOnce({
      ...q,
      version: "held",
      filming: {
        state: "paused",
        jobs: [{ ...job, status: "downloadFailed" }],
      },
    })
    .mockResolvedValueOnce(q);
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(
    await screen.findByRole("button", { name: "Pause production" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "pause",
      version: "two",
    },
  });
  await user.click(
    await screen.findByRole("button", { name: "Retry download only" }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "resume",
      version: "held",
    },
  });
});

it("lets the user cancel a slow initial submission and ignores its late acknowledgement", async () => {
  const user = userEvent.setup();
  const ready = {
    ...valid,
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "pic" }],
    },
  };
  const jobs = [{ shotId: "s", status: "submitting", heldUsd: "10" }];
  let finish!: (v: unknown) => void;
  invoke
    .mockResolvedValueOnce(ready)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce({
      ...ready,
      version: "inflight",
      filming: { state: "submitting", jobs },
    })
    .mockResolvedValue({
      ...ready,
      version: "stopped",
      filming: { state: "cancelling", jobs },
    });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(
    await screen.findByRole("button", { name: "Review production" }),
  );
  fireEvent.load(within(screen.getByRole("dialog")).getByRole("img"));
  await user.click(
    screen.getByRole("button", { name: "Approve video production" }),
  );
  await user.click(
    await screen.findByRole(
      "button",
      { name: "Cancel production" },
      { timeout: 1800 },
    ),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "cancel",
      version: "inflight",
    },
  });
  finish({ ...ready, filming: { state: "queued", jobs } });
  expect(
    await screen.findByText(/Remote cancellation is unconfirmed/),
  ).toBeVisible();
});

it("never treats a missing terminal receipt as a confirmed reservation or remaining balance", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...valid,
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "pic" }],
    },
    filming: {
      state: "paused",
      jobs: [{ shotId: "s", status: "unknown", heldUsd: "0.15" }],
    },
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText("Available budget")).toBeVisible();
  for (const name of [
    "Estimated spend",
    "Available budget",
    "Reserved for active jobs",
  ])
    expect(screen.getByText(name).nextElementSibling).toHaveTextContent(
      "Unconfirmed",
    );
  expect(
    screen.queryByRole("button", { name: /approve remaining costs/i }),
  ).toBeNull();
});

it("labels chapter scope and keeps absolute timecodes without requesting production", () => {
  const chapter = {
    seriesId: "project",
    number: 2,
    count: 3,
    offsetSeconds: 30,
    totalSeconds: 75,
    seconds: 30,
  };
  render(
    <VideoStoryboard
      plan={{
        ...plan,
        chapter,
        shots: [...plan.shots, { ...plan.shots[0], id: "next", duration: 20 }],
      }}
      authority={authority}
      messageId="mid"
    />,
  );
  expect(screen.getByText(/Chapter 2 of 3/)).toBeVisible();
  expect(screen.getByText("00:30 – 00:40")).toBeVisible();
  expect(screen.getByText("00:40 – 01:00")).toBeVisible();
  expect(screen.getByText(/next chapter/i)).toBeVisible();
  expect(invoke).not.toHaveBeenCalled();
});

it("compares the saved default with a same-spec quote, and reprices all shots only on confirmation", async () => {
  const user = userEvent.setup();
  const old = { ...option, model: "bytedance/seedance-2.5", costUsd: "1.156" };
  const cheap = {
    ...option,
    model: "bytedance/seedance-2.0-mini",
    costUsd: "0.189",
  };
  const shots = ["a", "b", "c"].map((id) => ({
    ...plan.shots[0],
    id,
    model: undefined,
    duration: 5,
  }));
  const saved = {
    ...valid,
    planningUsd: "0.0937837",
    videoUsd: "3.468",
    firstUsd: "3.5617837",
    limitUsd: "4.27414044",
    reserveUsd: "0.71235674",
    customLimit: false,
    previewModel: null,
    rows: shots.map((s) => ({
      ...valid.rows[0],
      shotId: s.id,
      requestedModel: old.model,
      selected: old,
      options: [
        { ...cheap, model: "unknown", costUsd: null },
        { ...cheap, model: "low", resolution: "480p", costUsd: "0.01" },
        cheap,
        old,
      ],
    })),
  };
  invoke.mockResolvedValueOnce(saved).mockResolvedValueOnce({
    ...saved,
    version: "three",
    videoUsd: "0.567",
    firstUsd: "0.6607837",
    rows: saved.rows.map((r) => ({
      ...r,
      requestedModel: cheap.model,
      selected: cheap,
    })),
  });
  const video = { ...plan, shots, defaults: { model: old.model } };
  render(
    <VideoStoryboard plan={video} authority={authority} messageId="mid" />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(
    (await screen.findAllByText(/Conversation default/)).length,
  ).toBeGreaterThan(0);
  expect(screen.getAllByText(/\$0.2312.*5/)).toHaveLength(3);
  expect(screen.getByText(/≈\$3.56/)).toHaveAttribute("title", "$3.5617837");
  expect(screen.getByText(/\$2.901/)).toBeVisible();
  expect(screen.getByText(/\$0.567/)).toBeVisible();
  const compare = screen.getByRole("button", { name: /Compare all shots/ });
  await user.click(compare);
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent("seedance-2.0-mini");
  expect(dialog).toHaveTextContent("$3.468");
  expect(dialog).toHaveTextContent("$0.567");
  await user.keyboard("{Escape}");
  expect(invoke).toHaveBeenCalledTimes(1);
  await user.click(compare);
  await user.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Switch all and reprice",
    }),
  );
  expect(invoke).toHaveBeenLastCalledWith("assistant_video_budget", {
    request: {
      ...authority,
      messageId: "mid",
      action: "switchAll",
      version: "two",
      model: cheap.model,
    },
  });
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: /Compare all shots/ }),
    ).toBeNull(),
  );
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps exact amounts and includes voice in the breakdown without claiming a fixed custom reserve", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...valid,
    videoUsd: "10",
    planningUsd: "0.000001",
    firstUsd: "10.020001",
    reserveUsd: "0.979999",
    limitUsd: "11",
    customLimit: true,
    narration: {
      script: {
        text: "hi",
        language: "en",
        model: "voice",
        voice: "one",
        offsetMs: 0,
      },
      estimateUsd: "0.02",
      status: "planned",
    },
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText("$0.000001")).toBeVisible();
  expect(screen.getByText("$0.02", { selector: "dd span" })).toBeVisible();
  expect(screen.queryByText(/20%/)).toBeNull();
  await user.click(screen.getByRole("button", { name: "Adjust limit" }));
  expect(
    screen.getByRole("textbox", { name: "Budget limit (USD)" }),
  ).toHaveValue("11");
});

it("shows actual headroom after a frame edit instead of a stale automatic reserve", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...valid,
    firstUsd: "11",
    videoUsd: "10",
    previewUsd: "1",
    reserveUsd: "1",
    planningUsd: "0",
    customLimit: false,
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await screen.findByText("$11");
  expect(screen.queryByText(/20%/)).toBeNull();
});

it("does not advertise an unpriced shot as a free video", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...quote,
    videoUsd: "0",
    planningUsd: "0.01",
    firstUsd: "0.01",
    previewUsd: null,
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  const label = await screen.findByText("Video");
  expect(label.nextElementSibling).not.toHaveTextContent("$0");
  expect(label.nextElementSibling).toHaveTextContent("—");
});

it("keeps an unsaved limit when returning to the same budget from chat", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue(valid);
  const props = { plan, authority, messageId: "mid" };
  const ui = render(<VideoStoryboard {...props} />);
  const toggle = screen.getByRole("button", { name: "Models & budget" });
  await user.click(toggle);
  await user.click(await screen.findByRole("button", { name: "Adjust limit" }));
  const field = () =>
    screen.getByRole("textbox", { name: "Budget limit (USD)" });
  await user.clear(field());
  await user.type(field(), "12.345");
  await user.click(toggle);
  const onRevealBudget = vi.fn();
  ui.rerender(<VideoStoryboard {...props} onRevealBudget={onRevealBudget} />);
  await waitFor(() => expect(onRevealBudget).toHaveBeenCalled());
  expect(field()).toHaveValue("12.345");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("attributes each estimate to its project region and never rolls an unconfirmed planning cost into the available balance", async () => {
  const user = userEvent.setup();
  const ready = {
    ...valid,
    videoUsd: "10",
    planningUsd: null,
    review: {
      state: "ready",
      spentUsd: "0",
      frames: [{ shotId: "s", attachmentId: "first" }],
    },
  };
  invoke.mockResolvedValueOnce(ready);
  const ui = render(
    <VideoStoryboard plan={plan} authority={authority} messageId="mid" />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/ofox\.ai/)).toBeVisible();
  expect(screen.getByText("Planning chat (unconfirmed)")).toBeVisible();
  expect(screen.queryByText("Planning chat (included)")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Review production" }));
  const modal = within(screen.getByRole("dialog"));
  for (const name of ["Estimated spend", "Available budget"])
    expect(modal.getByText(name).nextElementSibling).toHaveTextContent(
      "Unconfirmed",
    );
  expect(
    modal.getByText("Remaining video estimate").nextElementSibling,
  ).toHaveTextContent("$10");
  ui.rerender(
    <VideoStoryboard
      plan={{ ...plan, apex: "ofox.io" }}
      authority={{ ...authority, expectedGeneration: 6 }}
      messageId="mid"
    />,
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText(/ofox\.ai/)).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
  invoke.mockResolvedValueOnce({ ...ready, planningUsd: "0.04" });
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(await screen.findByText(/ofox\.io/)).toBeVisible();
  expect(screen.getByText("Planning chat (included)")).toBeVisible();
});

it("drops a pending single-shot change instead of applying it to a replacement quote", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce(quote).mockResolvedValueOnce({
    ...valid,
    version: "new",
    priceChange: { previousUsd: "0", currentUsd: "10", deltaUsd: "10" },
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  await user.click(await screen.findByRole("button", { name: /good\/video/ }));
  expect(screen.getByRole("dialog")).toBeVisible();
  fireEvent(
    window,
    new CustomEvent("ofox-video-retake-updated", {
      detail: { ...authority, messageId: "mid" },
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.getByText(/\$10/, { selector: "[role=alert]" })).toBeVisible();
  expect(invoke.mock.calls.map(([, args]) => args.request.action)).toEqual([
    "quote",
    "quote",
  ]);
});

it("reviews the timed script before approving a preview, Escape and reopening never resubmit it", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...valid,
    planningUsd: "0.01",
    previewUsd: "0.02",
    previewModel: "test/image",
  });
  const script = {
    beats: [{ startMs: 0, endMs: 10000, purpose: "Test", change: "Contrast" }],
    rows: [
      {
        startMs: 0,
        endMs: 10000,
        visual: "One frame",
        voiceover: "Use the whole frame.",
        subtitle: "Look at both sides.",
      },
    ],
  };
  render(
    <VideoStoryboard
      plan={{ ...plan, script }}
      authority={authority}
      messageId="mid"
    />,
  );
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  const review = await screen.findByRole("button", {
    name: "Review storyboard",
  });
  await user.click(review);
  const dialog = screen.getByRole("dialog");
  const scriptToggle = dialog.querySelector("summary");
  expect(scriptToggle).not.toBeNull();
  await user.click(scriptToggle!);
  expect(within(dialog).getByText("One frame")).toBeVisible();
  expect(dialog).toHaveTextContent("Use the whole frame.");
  expect(dialog).toHaveTextContent("Look at both sides.");
  expect(dialog).toHaveTextContent("00:00.000");
  expect(dialog).toHaveTextContent("00:10.000");
  await user.keyboard("{Escape}");
  await user.click(review);
  await user.keyboard("{Escape}");
  expect(invoke.mock.calls.map(([, args]) => args.request.action)).toEqual([
    "quote",
  ]);
});

it("keeps known charges and in-flight reservations visible when the planning receipt is missing", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValueOnce({
    ...valid,
    planningUsd: null,
    videoUsd: "10",
    review: {
      state: "ready",
      spentUsd: "0.04",
      frames: [{ shotId: "s", attachmentId: "a" }],
    },
    filming: {
      state: "queued",
      jobs: [{ shotId: "s", status: "queued", heldUsd: "10" }],
    },
  });
  render(<VideoStoryboard plan={plan} authority={authority} messageId="mid" />);
  await user.click(screen.getByRole("button", { name: "Models & budget" }));
  expect(
    (await screen.findByText("Known spend")).nextElementSibling,
  ).toHaveTextContent("$0.04");
  expect(
    screen.getByText("Reserved for active jobs").nextElementSibling,
  ).toHaveTextContent("$10");
  expect(
    screen.getByText("Available budget").nextElementSibling,
  ).toHaveTextContent("Unconfirmed");
});

it.each(["Review production", "Review storyboard"])(
  "blocks %s when a local draft would prevent assembly",
  async (label) => {
    const user = userEvent.setup();
    invoke.mockResolvedValueOnce(
      label === "Review storyboard"
        ? { ...valid, previewModel: "test/image", previewUsd: "0.02" }
        : {
            ...valid,
            review: {
              state: "ready",
              spentUsd: "0",
              frames: [{ shotId: "s", attachmentId: "first" }],
            },
          },
    );
    const draft = {
      version: "local",
      outputId: null,
      clips: [{ shotId: "s", sourceId: "x", startFrame: 1, frames: 200 }],
    };
    render(
      <VideoStoryboard
        plan={{ ...plan, timeline: draft }}
        authority={authority}
        messageId="mid"
      />,
    );
    await user.click(screen.getByRole("button", { name: "Models & budget" }));
    expect(await screen.findByRole("button", { name: label })).toBeDisabled();
    expect(screen.getByText(/Restore the full photo version/)).toBeVisible();
    expect(invoke).toHaveBeenCalledTimes(1);
  },
);
