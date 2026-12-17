import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import { VideoCut } from "@/components/assistant/VideoCut";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const authority = {
  sessionId: "sid",
  expectedOwner: "ac",
  expectedGeneration: 8,
};
const plan = {
  title: "Tea",
  shots: [
    {
      id: "one",
      duration: 2,
      camera: "Pan",
      composition: "Front",
      sellingPoint: "Tea",
    },
  ],
};
const library = {
  sources: [{ id: "source", name: "a.mp4" }],
  outputs: [{ id: "output", name: "b.mp4", sourceIds: ["source"] }],
  timeline: {
    version: "v2",
    outputId: "output",
    clips: [{ shotId: "one", sourceId: "source", frames: 48, startFrame: 0 }],
  },
};
it("delivers one timeline through the native picker, keeps modified files and allows retry", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  invoke.mockImplementation(async (command, { request }) =>
    command === "assistant_video_cut"
      ? request.action === "inspect"
        ? library
        : {
            ...library,
            delivery: {
              folder: "Ofox-1234",
              written: 3,
              reused: 2,
              failed: ["logo.png"],
            },
          }
      : null,
  );
  render(<VideoCut authority={authority} messageId="project" plan={plan} />);
  await user.click(
    screen.getByRole("button", { name: i18n.t("assistant.videoCut.toggle") }),
  );
  const button = await screen.findByRole("button", {
    name: "Export source package",
  });
  expect(screen.getByText(/mixed soundtrack/i)).toBeVisible();
  button.focus();
  await user.keyboard("{Enter}");
  expect(invoke).toHaveBeenCalledWith("assistant_video_cut", {
    request: {
      ...authority,
      messageId: "project",
      action: "deliver",
      version: "v2",
      jobId: expect.any(String),
    },
  });
  expect(await screen.findByText(/logo.png/)).toBeVisible();
  expect(screen.getByText(/Ofox-1234/)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Retry missing files" }));
  expect(
    invoke.mock.calls.filter(([, v]) => v?.request?.action === "deliver"),
  ).toHaveLength(2);
});

it("preserves a partial export on completion refresh only for the same project, version and output", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  let current = library;
  invoke.mockImplementation(async (command, { request }) => {
    if (command !== "assistant_video_cut") return null;
    if (request.action === "inspect") return current;
    if (request.action === "deliver")
      return {
        ...current,
        delivery: {
          folder: "Ofox-partial",
          written: 2,
          reused: 0,
          failed: ["logo.png"],
        },
      };
    return null;
  });
  const project = (messageId: string) => (
    <VideoCut authority={authority} messageId={messageId} plan={plan} />
  );
  const { rerender } = render(project("first"));
  const refresh = async (messageId: string) => {
    await act(async () => {
      window.dispatchEvent(
        new CustomEvent("ofox-video-cut-updated", {
          detail: { ...authority, messageId },
        }),
      );
    });
  };
  const deliver = async () => {
    await user.click(
      await screen.findByRole("button", { name: "Export source package" }),
    );
    expect(await screen.findByText(/Ofox-partial/)).toBeVisible();
  };
  await refresh("first");
  await deliver();
  await refresh("first");
  expect(screen.getByText(/Ofox-partial/)).toBeVisible();
  expect(
    screen.getByRole("button", { name: "Retry missing files" }),
  ).toBeEnabled();

  current = { ...library, timeline: { ...library.timeline, version: "v3" } };
  await refresh("first");
  expect(screen.queryByText(/Ofox-partial/)).not.toBeInTheDocument();
  await deliver();
  current = {
    ...current,
    timeline: { ...current.timeline, outputId: "another" },
    outputs: [{ ...current.outputs[0], id: "another" }],
  };
  await refresh("first");
  expect(screen.queryByText(/Ofox-partial/)).not.toBeInTheDocument();
  await deliver();
  rerender(project("second"));
  await refresh("second");
  expect(screen.queryByText(/Ofox-partial/)).not.toBeInTheDocument();
});
