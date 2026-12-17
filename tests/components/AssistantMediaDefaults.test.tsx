import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "i18next";
import {
  MediaDefaultsFields,
  generationModel,
} from "@/components/assistant/MediaDefaultsFields";
import type { AssistantModel } from "@/lib/api/assistant";
import en from "@/i18n/locales/en.json";

beforeEach(async () => {
  Element.prototype.scrollIntoView = vi.fn();
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
});

const image = {
  id: "image/test",
  name: "Image",
  shortName: "Image",
  kind: "image",
  image: {
    generations: true,
    edits: true,
    n: true,
    sizes: ["1024x1024"],
    qualities: [],
    perImagePrice: "0.02",
    tokenPricing: null,
  },
} as unknown as AssistantModel;
const video = {
  id: "video/test",
  name: "Video",
  shortName: "Video",
  kind: "video",
  video: {
    modes: ["t2v"],
    resolutions: ["480p", "720p"],
    defaultResolution: "480p",
    minDuration: 4,
    maxDuration: 6,
    supportsAudio: true,
    aspectRatios: ["16:9"],
    fromPricePerSecond: "0.02",
  },
} as unknown as AssistantModel;
const speech = {
  id: "speech/test",
  name: "Speech",
  shortName: "Speech",
  kind: "speech",
  audio: {
    suggestedVoices: ["Kore", "Puck"],
    responseFormats: ["wav", "pcm"],
    defaultFormat: "wav",
  },
} as unknown as AssistantModel;
const models = [image, video, speech];

it("offers only the parameters the image model lists", async () => {
  render(
    <MediaDefaultsFields
      kind="image"
      models={models}
      value={{}}
      onChange={() => {}}
    />,
  );
  expect(screen.getByRole("combobox", { name: "Size" })).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "Quality" })).toBeNull();
  await userEvent.click(screen.getByRole("combobox", { name: "Images" }));
  expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual([
    "1",
    "2",
    "3",
    "4",
  ]);
});

it("labels the per-second catalog price in video preferences and explains tiered storyboard quotes", async () => {
  render(
    <MediaDefaultsFields
      kind="video"
      models={models}
      value={{ model: "video/test" }}
      onChange={() => {}}
    />,
  );
  const picker = screen.getByRole("combobox", { name: "Model" });
  await userEvent.click(picker);
  expect(screen.getByRole("option")).toHaveTextContent("Catalog $0.02/s");
  expect(screen.getByText(/Storyboard estimates use/)).toBeVisible();
  await userEvent.keyboard("{Escape}");
  expect(picker).toHaveFocus();
});

it("limits video durations to the model's range and keeps sound on by default", async () => {
  const onChange = vi.fn();
  render(
    <MediaDefaultsFields
      kind="video"
      models={models}
      value={{ model: "video/test" }}
      onChange={onChange}
    />,
  );
  expect(screen.getByRole("switch", { name: "Sound" })).toBeChecked();
  await userEvent.click(screen.getByRole("combobox", { name: "Duration" }));
  expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual([
    "Default",
    "4 s",
    "5 s",
    "6 s",
  ]);
  await userEvent.click(screen.getByRole("option", { name: "5 s" }));
  expect(onChange).toHaveBeenCalledWith({ model: "video/test", duration: 5 });
});

it("never offers raw PCM for speech", async () => {
  render(
    <MediaDefaultsFields
      kind="speech"
      models={models}
      value={{}}
      onChange={() => {}}
    />,
  );
  await userEvent.click(screen.getByRole("combobox", { name: "Format" }));
  expect(screen.queryByRole("option", { name: "pcm" })).toBeNull();
  expect(screen.getByRole("option", { name: "wav" })).toBeVisible();
});

it("starts another model from its own parameters", async () => {
  const onChange = vi.fn();
  const second = {
    ...image,
    id: "image/second",
    name: "Second",
    shortName: "Second",
  };
  render(
    <MediaDefaultsFields
      kind="image"
      models={[...models, second]}
      value={{ model: "image/test", size: "1024x1024" }}
      onChange={onChange}
    />,
  );
  await userEvent.click(screen.getByRole("combobox", { name: "Model" }));
  await userEvent.click(screen.getByRole("option", { name: /Second/ }));
  expect(onChange).toHaveBeenCalledWith({ model: "image/second" });
});

it("falls back to the first usable model when the chosen one is gone", () => {
  expect(generationModel(models, "image", "gone")?.id).toBe("image/test");
  expect(generationModel(models, "speech")?.id).toBe("speech/test");
  expect(generationModel([], "video")).toBeUndefined();
});

it("starts images on gpt-image-2 and videos on Wan 3.0 while nothing is chosen", () => {
  const as = (id: string, of: AssistantModel) =>
    ({ ...of, id }) as AssistantModel;
  const catalog = [
    as("google/gemini-2.5-flash-image", image),
    as("openai/gpt-image-2", image),
    as("alibaba/happyhorse-1.0", video),
    as("alibaba/wan-3.0", video),
  ];
  expect(generationModel(catalog, "image")?.id).toBe("openai/gpt-image-2");
  expect(generationModel(catalog, "video")?.id).toBe("alibaba/wan-3.0");
  // A choice still wins.
  expect(generationModel(catalog, "video", "alibaba/happyhorse-1.0")?.id).toBe(
    "alibaba/happyhorse-1.0",
  );
});

describe("speech models and voices", () => {
  const tts = (
    id: string,
    family: "gemini-tts" | "elevenlabs-tts",
    pricing: Record<string, string | null>,
  ) =>
    ({
      id,
      name: id,
      shortName: id,
      kind: "speech",
      audio: {
        family,
        responseFormats: ["wav", "mp3"],
        defaultFormat: "wav",
        voiceKind: family === "gemini-tts" ? "name" : "id",
        suggestedVoices:
          family === "gemini-tts" ? ["Kore", "Puck"] : ["21m00Tcm4TlvDq8ikWAM"],
        instructions: false,
        prompt: false,
        language: true,
        wordTimestamps: false,
        pricing: {
          unit: family === "gemini-tts" ? "tokens" : "characters",
          inputAudioPerSecond: null,
          inputTextPerCharacter: null,
          inputTextPerMillion: null,
          inputAudioPerMillion: null,
          outputTextPerMillion: null,
          outputAudioPerMillion: null,
          ...pricing,
        },
      },
      inputPricePerMillion: "0",
      outputPricePerMillion: "0",
    }) as unknown as AssistantModel;
  const gemini = tts("google/tts", "gemini-tts", {
    inputTextPerMillion: "0.5",
    outputAudioPerMillion: "10",
  });
  const eleven = tts("elevenlabs/eleven_v4", "elevenlabs-tts", {
    inputTextPerCharacter: "0.00008",
  });

  it("prices each speech model by how it is billed", async () => {
    render(
      <MediaDefaultsFields
        kind="speech"
        models={[gemini, eleven]}
        value={{ model: "google/tts" }}
        onChange={() => {}}
      />,
    );
    await userEvent.click(screen.getByRole("combobox", { name: "Model" }));
    const [first, second] = screen.getAllByRole("option");
    expect(first).toHaveTextContent("In $0.5 · audio $10/M");
    expect(second).toHaveTextContent("$0.08/1K chars");
    expect(second).not.toHaveTextContent("$0 / $0");
  });

  it("takes a voice the list does not have, in the form the model accepts", async () => {
    const onChange = vi.fn();
    render(
      <MediaDefaultsFields
        kind="speech"
        models={[gemini]}
        value={{ model: "google/tts" }}
        onChange={onChange}
      />,
    );
    await userEvent.click(screen.getByRole("combobox", { name: "Voice" }));
    const search = screen.getByRole("combobox", {
      name: "Search or type a voice name",
    });
    await userEvent.type(search, "Charon");
    await userEvent.click(screen.getByRole("option", { name: "Use “Charon”" }));
    expect(onChange).toHaveBeenCalledWith({
      model: "google/tts",
      voice: "Charon",
    });
  });

  it("offers no ElevenLabs voice that is not a voice ID", async () => {
    render(
      <MediaDefaultsFields
        kind="speech"
        models={[eleven]}
        value={{ model: "elevenlabs/eleven_v4" }}
        onChange={() => {}}
      />,
    );
    await userEvent.click(screen.getByRole("combobox", { name: "Voice" }));
    const search = screen.getByRole("combobox", {
      name: "Search or paste a voice ID",
    });
    await userEvent.type(search, "Rachel");
    expect(screen.queryByRole("option", { name: /Use/ })).toBeNull();
    await userEvent.clear(search);
    await userEvent.type(search, "pNInz6obpgDQGcFmaJgB");
    expect(
      screen.getByRole("option", { name: "Use “pNInz6obpgDQGcFmaJgB”" }),
    ).toBeInTheDocument();
  });
});

it("lets Nano Banana choose its native resolution and aspect ratio", async () => {
  const banana = {
    ...image,
    id: "google/gemini-nano-banana-3",
    image: {
      ...image.image!,
      sizes: [],
      n: false,
      resolutions: ["1K", "2K", "4K"],
      nativeFormats: ["jpeg", "png"],
      aspectRatios: ["1:1", "16:9"],
    },
  };
  const onChange = vi.fn();
  render(
    <MediaDefaultsFields
      kind="image"
      models={[banana]}
      value={{ model: banana.id }}
      onChange={onChange}
    />,
  );
  await userEvent.click(screen.getByRole("combobox", { name: "Resolution" }));
  await userEvent.click(screen.getByRole("option", { name: "4K" }));
  expect(onChange).toHaveBeenCalledWith({ model: banana.id, resolution: "4K" });
  expect(screen.getByText(/JPEG \/ PNG/)).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "Format" })).toBeNull();
  expect(screen.getByRole("combobox", { name: "Aspect ratio" })).toBeVisible();
});

it("only offers SVG for text to image, with one image and a billing notice", async () => {
  const gpt = {
    ...image,
    id: "openai/gpt-image-2.6-flare",
    image: {
      ...image.image!,
      outputFormats: ["png", "jpeg", "webp", "gif", "svg"],
    },
  };
  const onChange = vi.fn();
  const { rerender } = render(
    <MediaDefaultsFields
      kind="image"
      models={[gpt]}
      value={{ model: gpt.id, n: 3 }}
      onChange={onChange}
    />,
  );
  await userEvent.click(screen.getByRole("combobox", { name: "Format" }));
  await userEvent.click(screen.getByRole("option", { name: "SVG" }));
  expect(onChange).toHaveBeenCalledWith(
    expect.objectContaining({ outputFormat: "svg", n: 1 }),
  );
  rerender(
    <MediaDefaultsFields
      kind="image"
      models={[gpt]}
      value={{ model: gpt.id, outputFormat: "svg" }}
      onChange={onChange}
    />,
  );
  expect(screen.queryByRole("combobox", { name: "Images" })).toBeNull();
  expect(screen.getByText(/billed separately/i)).toBeVisible();
  rerender(
    <MediaDefaultsFields
      kind="image"
      models={[gpt]}
      value={{ model: gpt.id }}
      onChange={onChange}
      editing
    />,
  );
  await userEvent.click(screen.getByRole("combobox", { name: "Format" }));
  expect(screen.queryByRole("option", { name: "SVG" })).toBeNull();
  expect(screen.getByRole("option", { name: "GIF" })).toBeVisible();
});

it("accepts custom pixels with keyboard input and rejects illegal dimensions", async () => {
  const user = userEvent.setup();
  const customize = {
    ...image,
    image: {
      ...image.image!,
      customSize: {
        minPixels: 655360,
        maxPixels: 8294400,
        step: 16,
        maxSide: 3840,
        maxRatio: 3,
      },
    },
  };
  const onChange = vi.fn();
  render(
    <MediaDefaultsFields
      kind="image"
      models={[customize]}
      value={{}}
      onChange={onChange}
    />,
  );
  const size = screen.getByRole("combobox", { name: "Size" });
  await user.click(size);
  const search = screen.getByRole("combobox", { name: /Enter width/ });
  for (const invalid of ["1000x1000", "768x768", "4096x1024", "3200x1024"]) {
    await user.type(search, invalid);
    expect(screen.queryByRole("option", { name: invalid })).toBeNull();
    await user.clear(search);
  }
  await user.type(search, "1920×1088{Enter}");
  expect(onChange).toHaveBeenCalledWith({ size: "1920x1088" });
  expect(size).toHaveFocus();
  await user.click(size);
  await user.type(
    screen.getByRole("combobox", { name: /Enter width/ }),
    "1024 × 1024{Enter}",
  );
  expect(onChange).toHaveBeenLastCalledWith({ size: "1024x1024" });
});

it("limits changes to editable models when regenerating with an image", async () => {
  const textOnly = {
    ...image,
    id: "qwen/qwen-image-3.0",
    name: "Qwen",
    shortName: "Qwen",
    image: { ...image.image!, edits: false },
  };
  const onChange = vi.fn();
  render(
    <MediaDefaultsFields
      kind="image"
      editing
      models={[image, textOnly]}
      value={{ model: textOnly.id }}
      onChange={onChange}
    />,
  );
  const picker = screen.getAllByRole("combobox")[0];
  expect(picker).toHaveTextContent("Qwen");
  expect(screen.getByText(/choose a model that can edit/i)).toBeVisible();
  await userEvent.click(picker);
  expect(screen.queryByRole("option", { name: /Qwen/ })).toBeNull();
  await userEvent.click(screen.getByRole("option", { name: /Image/ }));
  expect(onChange).toHaveBeenCalledWith({ model: image.id });
});

it("displays fixed outputs without offering unsupported format changes", () => {
  const fixed = {
    ...image,
    image: { ...image.image!, nativeFormats: ["jpeg"] },
  };
  const { rerender } = render(
    <MediaDefaultsFields
      kind="image"
      models={[fixed]}
      value={{}}
      onChange={() => {}}
    />,
  );
  expect(screen.getByText(/JPEG/)).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "Format" })).toBeNull();
  rerender(
    <MediaDefaultsFields
      kind="video"
      models={[video]}
      value={{}}
      onChange={() => {}}
    />,
  );
  expect(screen.getByText(/MP4/)).toBeVisible();
  expect(screen.getByRole("combobox", { name: "Resolution" })).toBeVisible();
  expect(screen.getByRole("combobox", { name: "Aspect ratio" })).toBeVisible();
});
