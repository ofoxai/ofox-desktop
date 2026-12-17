import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi, onTestFinished } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoCut } from "@/components/assistant/VideoCut";

const { invoke, openExternal } = vi.hoisted(() => ({
  invoke: vi.fn(),
  openExternal: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@/lib/api/settings", () => ({ settingsApi: { openExternal } }));
const authority = {
  sessionId: "conversation",
  expectedOwner: "me",
  expectedGeneration: 5,
};
const plan = {
  title: "Glass",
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
  sources: [{ id: "original", name: "Original.mp4" }],
  outputs: [
    { id: "old", name: "cut-1.mp4", sourceIds: ["original", "original"] },
  ],
};
beforeEach(async () => {
  invoke.mockReset().mockResolvedValueOnce(files);
  openExternal.mockReset();
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
});
async function open(title: string, cut: string) {
  const user = userEvent.setup();
  render(<VideoCut authority={authority} plan={plan} messageId="project" />);
  await user.click(screen.getByRole("button", { name: cut }));
  (await screen.findByRole("button", { name: title })).focus();
  await user.keyboard("{Enter}");
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(openExternal).not.toHaveBeenCalled();
  return user;
}

describe("local Blender camera studies", () => {
  it.each([
    ["en", en],
    ["zh", zh],
    ["ja", ja],
  ] as const)(
    "keeps review and export available if skipped, installation fails or resources are insufficient in %s",
    async (language, messages) => {
      i18n.addResourceBundle(language, "translation", messages, true, true);
      await i18n.changeLanguage(language);
      const { videoCut: cut, videoPrevis: w } = messages.assistant;
      const user = await open(w.title, cut.toggle);
      expect(screen.getByText(w.scope)).toBeVisible();
      invoke
        .mockResolvedValueOnce({ ...files, blender: "missing" })
        .mockResolvedValueOnce({ ...files, blender: "limited" });
      openExternal.mockRejectedValueOnce(new Error("private path"));
      await user.click(screen.getByRole("button", { name: w.detect }));
      expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
        request: { ...scope, action: "blenderStatus" },
      });
      await user.click(await screen.findByRole("button", { name: w.install }));
      expect(openExternal).toHaveBeenCalledWith(
        "https://www.blender.org/download/",
      );
      expect(await screen.findByText(w.installFailed)).toBeVisible();
      expect(screen.queryByText(/private path/)).toBeNull();
      await user.click(screen.getByRole("button", { name: w.detect }));
      expect(await screen.findByText(w.limited)).toBeVisible();
      await user.click(screen.getByRole("button", { name: w.skip }));
      expect(screen.getByRole("button", { name: w.title })).toHaveFocus();
      expect(screen.getByLabelText(cut.preview).getAttribute("src")).toContain(
        "/old?",
      );
      expect(screen.getByRole("button", { name: cut.render })).toBeEnabled();
      expect(invoke).toHaveBeenCalledTimes(3);
    },
  );
  it("publishes a private preview only on request and uses a separate timeline edit to replace a shot", async () => {
    const { videoCut: cut, videoPrevis: w } = en.assistant;
    const preview = {
      id: "prev",
      name: "previs-1.mp4",
      shotId: "a",
      seconds: 2,
      scene: { camera: "orbit", shape: "bottle" },
    };
    const result = {
      ...files,
      previews: [preview],
      sources: [...files.sources, preview],
    };
    invoke
      .mockResolvedValueOnce({ ...files, blender: "4.5.18" })
      .mockResolvedValueOnce(result)
      .mockResolvedValueOnce(result);
    const user = await open(w.title, cut.toggle);
    await user.click(screen.getByRole("button", { name: w.detect }));
    await user.click(await screen.findByRole("button", { name: w.render }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        action: "previs",
        shotId: "a",
        jobId: expect.any(String),
        scene: { camera: "orbit", shape: "bottle" },
      },
    });
    expect(screen.getByLabelText(w.player).getAttribute("src")).toContain(
      "/prev?owner=me&generation=5",
    );
    expect(screen.getByLabelText(cut.preview).getAttribute("src")).toContain(
      "/old?",
    );
    await user.click(screen.getByRole("button", { name: w.use }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        action: "edit",
        version: null,
        clips: [
          { shotId: "a", sourceId: "prev", startFrame: 0, frames: 48 },
          { shotId: "b", sourceId: "original", startFrame: 0, frames: 48 },
        ],
      },
    });
  });

  it("follows the edited timeline order when choosing a shot", async () => {
    const { videoCut: cut, videoPrevis: w } = en.assistant;
    const reordered = {
      ...files,
      timeline: {
        version: "edited",
        outputId: null,
        clips: ["b", "a"].map((shotId) => ({
          shotId,
          sourceId: "original",
          startFrame: 0,
          frames: 48,
        })),
      },
    };
    invoke
      .mockReset()
      .mockResolvedValueOnce(reordered)
      .mockResolvedValueOnce({ ...reordered, blender: "4.5.18" })
      .mockResolvedValueOnce(reordered);
    const user = await open(w.title, cut.toggle);
    await user.click(screen.getByRole("button", { name: w.detect }));
    await user.click(await screen.findByRole("button", { name: w.render }));
    expect(invoke.mock.lastCall?.[1].request.shotId).toBe("b");
  });

  it("takes OBJ geometry only from the native picker and reviews the rendered mesh before applying", async () => {
    const previous = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = vi.fn();
    onTestFinished(() => {
      HTMLElement.prototype.scrollIntoView = previous;
    });
    const { videoCut: cut, videoPrevis: w, videoModel: m } = en.assistant;
    const mesh = {
      id: "mesh",
      name: "Sample.obj",
      vertices: 5,
      faces: 5,
      extent: [2, 2, 3],
    };
    const scene = {
      shape: "model",
      camera: "orbit",
      model: {
        id: "mesh",
        lighting: "studio",
        axis: "z",
        material: "steel",
        motion: "drop",
      },
    };
    const preview = { id: "p", name: "P.mp4", shotId: "a", seconds: 2, scene };
    const library = { ...files, models: [mesh] };
    invoke
      .mockResolvedValueOnce({ ...files, blender: "4.5.18" })
      .mockRejectedValueOnce("assistant_video_model_invalid")
      .mockResolvedValueOnce(library)
      .mockResolvedValueOnce({
        ...library,
        previews: [preview],
        sources: [...files.sources, preview],
      })
      .mockResolvedValueOnce(library);
    const user = await open(w.title, cut.toggle);
    await user.click(screen.getByRole("button", { name: w.detect }));
    await user.click(screen.getByRole("combobox", { name: w.shape }));
    await user.click(await screen.findByRole("option", { name: m.model }));
    const picker = await screen.findByRole("button", { name: m.import });
    await user.click(picker);
    expect(await screen.findByText(m.invalid)).toBeVisible();
    await user.click(picker);
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: { ...scope, action: "importModel" },
    });
    expect(
      await screen.findByText(/5 vertices.*5 faces.*2 × 2 × 3/),
    ).toBeVisible();
    await user.click(screen.getByRole("combobox", { name: m.motion }));
    await user.click(await screen.findByRole("option", { name: m.drop }));
    await user.click(screen.getByRole("button", { name: m.render }));
    expect(invoke).toHaveBeenLastCalledWith("assistant_video_cut", {
      request: {
        ...scope,
        jobId: expect.any(String),
        action: "previs",
        shotId: "a",
        scene,
      },
    });
    const apply = await screen.findByRole("button", { name: w.use });
    expect(apply).toBeDisabled();
    await user.click(screen.getByRole("switch", { name: m.review }));
    await user.click(apply);
    expect(
      invoke.mock.lastCall?.[1].request.clips.map(
        (x: { sourceId: string }) => x.sourceId,
      ),
    ).toEqual(["p", "original"]);
  });
});
