import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import { VideoNarration } from "@/components/assistant/VideoNarration";
import { VideoProduction } from "@/components/assistant/VideoProduction";
import type { VideoBudgetState } from "@/lib/api/videoBudget";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";

const speaker = {
  model: "elevenlabs/eleven_v4",
  voice: "21m00Tcm4TlvDq8ikWAM",
};
const quote: VideoBudgetState = {
  version: "v",
  inputIds: [],
  quotedAt: 0,
  rows: [
    {
      shotId: "s",
      issue: null,
      requestedModel: null,
      selected: {
        model: "clip",
        resolution: "720p",
        aspectRatio: null,
        generateAudio: false,
        costUsd: "0.15",
      },
      options: [],
    },
  ],
  complete: true,
  customLimit: false,
  belowEstimate: false,
  planningUsd: "0",
  previewUsd: "0",
  firstUsd: "0.15",
  videoUsd: "0.15",
  previewModel: null,
  limitUsd: "0.18",
  reserveUsd: "0.03",
  narrators: [speaker],
  review: {
    state: "ready",
    spentUsd: "0",
    frames: [{ shotId: "s", attachmentId: "first" }],
  },
};
const scope = {
  sessionId: "s",
  messageId: "m",
  expectedOwner: "owner",
  expectedGeneration: 1,
};
const plan = {
  title: "Test",
  shots: [
    {
      id: "s",
      duration: 5,
      sellingPoint: "clear",
      composition: "front",
      camera: "pan",
    },
  ],
};

it.each(Object.entries({ zh, en, ja }))(
  "stages an explicit voice and reviews charges before production in %s",
  async (lang, data) => {
    i18n.addResourceBundle(lang, "translation", data, true, true);
    await i18n.changeLanguage(lang);
    const user = userEvent.setup();
    const run = vi.fn(async () => {});
    const key = data.assistant.videoNarration;
    const props = { scope, plan, quote, run, disabled: false };
    const { rerender } = render(<VideoNarration {...props} />);
    await user.click(screen.getByRole("button", { name: key.add }));
    const save = screen.getByRole("button", { name: key.quote });
    expect(save).toBeDisabled();
    await user.type(screen.getByLabelText(key.script), "Welcome in");
    await user.click(save);
    expect(run).toHaveBeenCalledExactlyOnceWith({
      action: "narrate",
      version: "v",
      script: { ...speaker, text: "Welcome in", language: lang, offsetMs: 0 },
    });
    const narration = {
      script: { ...speaker, text: "Welcome in", language: lang, offsetMs: 0 },
      status: "planned",
      estimateUsd: "0.002",
    };
    const next = { ...quote, narration, version: "new", firstUsd: "0.152" };
    rerender(<VideoNarration {...props} quote={next} />);
    await user.click(screen.getByRole("button", { name: key.remove }));
    expect(run).toHaveBeenLastCalledWith({
      action: "narrate",
      version: "new",
      script: null,
    });
    rerender(<VideoProduction {...props} quote={next} />);
    await user.click(
      screen.getByRole("button", {
        name: data.assistant.videoProduction.review,
      }),
    );
    expect(screen.getByRole("dialog")).toHaveTextContent("Welcome in");
    expect(screen.getByRole("dialog")).toHaveTextContent("$0.002");
    expect(screen.getByRole("dialog")).toHaveTextContent("$0.152");
    fireEvent.load(screen.getByRole("img"));
    await user.click(screen.getByRole("button", { name: key.approve }));
    expect(run).toHaveBeenLastCalledWith({
      action: "produceNarrated",
      version: "new",
    });
  },
);

it.each(["unknown", "submitting", "tooLong", "failed"])(
  "does not offer a paid resume or a silent export when narration is %s",
  async (status) => {
    i18n.addResourceBundle("en", "translation", en, true, true);
    await i18n.changeLanguage("en");
    const narration = {
      script: { ...speaker, text: "Welcome in", language: "en", offsetMs: 0 },
      status,
      estimateUsd: "0.002",
    };
    const filming = {
      state: "paused",
      jobs: [
        { shotId: "s", status: "completed", costUsd: "0.15", heldUsd: "0" },
      ],
    };
    render(
      <VideoProduction
        scope={scope}
        plan={plan}
        quote={{ ...quote, narration, filming }}
        run={vi.fn()}
        disabled={false}
      />,
    );
    expect(
      screen.queryByRole("button", { name: en.assistant.videoRecovery.render }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: en.assistant.videoRecovery.resume }),
    ).toBeNull();
  },
);

it("labels narration in remaining costs and hides quote instructions after completion", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const narration = {
    script: { ...speaker, text: "Welcome in", language: "en", offsetMs: 0 },
    status: "completed",
    estimateUsd: "0.002",
    costUsd: "0.002",
  };
  const filming = {
    state: "completed",
    jobs: [{ shotId: "s", status: "completed", costUsd: "0.15", heldUsd: "0" }],
  };
  render(
    <VideoProduction
      scope={scope}
      plan={plan}
      quote={{ ...quote, narration, filming }}
      run={vi.fn()}
      disabled={false}
    />,
  );
  expect(screen.queryByText(en.assistant.videoNarration.when)).toBeNull();
  expect(screen.getByText(en.assistant.videoNarration.remaining)).toBeVisible();
});
