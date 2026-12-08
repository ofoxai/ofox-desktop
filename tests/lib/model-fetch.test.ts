import { describe, expect, it } from "vitest";
import {
  filterOfoxModelsForAntigravity,
  filterOfoxModelsForOpenCode,
  filterOfoxModelsForWorkBuddy,
  pickWorkBuddyCuratedModels,
  toWorkBuddyModelSelection,
  type FetchedModel,
} from "@/lib/api/model-fetch";

it("leads the WorkBuddy starter set with the newest compatible text model", () => {
  const older = {
    ...model(),
    id: "qwen/qwen-flash",
    pricingPrompt: "0.0000001",
    createdAt: 1,
  };
  const recent = {
    ...model(),
    id: "minimax/minimax-m4",
    pricingPrompt: "0.0000008",
    createdAt: 2,
  };
  const video = {
    ...model(),
    id: "bytedance/seedance",
    outputModalities: ["video"],
    createdAt: 3,
  };
  expect(
    pickWorkBuddyCuratedModels(
      filterOfoxModelsForWorkBuddy([older, recent, video]),
    )[0]?.id,
  ).toBe(recent.id);
});

function model(overrides: Partial<FetchedModel> = {}): FetchedModel {
  return {
    id: "openai/gpt-test",
    name: "GPT Test",
    ownedBy: "openai",
    pricingPrompt: "0.000001",
    supportedEndpoints: ["/v1/chat/completions"],
    supportedParameters: ["tools", "reasoning"],
    inputModalities: ["text", "image"],
    outputModalities: ["text"],
    ...overrides,
  };
}

describe("Antigravity model compatibility", () => {
  it("accepts Gemini text models with missing metadata and excludes incompatible rows", () => {
    const gemini = model({
      id: "google/gemini-2.5-flash",
      supportedEndpoints: null,
      supportedParameters: null,
    });
    expect(
      filterOfoxModelsForAntigravity([
        gemini,
        { ...gemini, supportedEndpoints: ["/v1/chat/completions"] },
        { ...gemini, supportedParameters: ["temperature"] },
        { ...gemini, outputModalities: ["image"] },
        { ...gemini, id: "google/gemini-2.5-flash-image" },
      ]),
    ).toEqual([gemini]);
  });
});

describe("WorkBuddy model compatibility", () => {
  it("keeps only text-output chat models with tool calls", () => {
    const compatible = model();
    const result = filterOfoxModelsForWorkBuddy([
      compatible,
      model({ id: "no-tools", supportedParameters: [] }),
      model({ id: "responses-only", supportedEndpoints: ["/v1/responses"] }),
      model({ id: "image-only", outputModalities: ["image"] }),
    ]);

    expect(result).toEqual([compatible]);
  });

  it("lists Responses-only models for OpenCode but not for WorkBuddy", () => {
    const responsesOnly = model({
      id: "openai/codex",
      supportedEndpoints: ["/v1/responses"],
    });
    const embeddings = model({
      id: "x/embed",
      supportedEndpoints: ["/v1/embeddings"],
    });
    expect(
      filterOfoxModelsForOpenCode([model(), responsesOnly, embeddings]),
    ).toEqual([model(), responsesOnly]);
    expect(filterOfoxModelsForWorkBuddy([responsesOnly])).toEqual([]);
  });

  it("maps catalog capabilities into the native WorkBuddy entry", () => {
    expect(toWorkBuddyModelSelection(model())).toEqual({
      id: "openai/gpt-test",
      name: "GPT Test",
      supportsToolCall: true,
      supportsImages: true,
      supportsReasoning: true,
      supportedEndpoints: ["/v1/chat/completions"],
    });
  });

  it("curates affordable models with capability and vendor diversity", () => {
    const models = [
      model({
        id: "openai/cheap",
        pricingPrompt: "0.1",
        supportedParameters: ["tools"],
      }),
      model({ id: "openai/reasoning", pricingPrompt: "0.2" }),
      model({
        id: "anthropic/vision",
        pricingPrompt: "0.3",
        supportedParameters: ["tools"],
      }),
      model({
        id: "google/other",
        pricingPrompt: "0.4",
        inputModalities: ["text"],
      }),
      model({ id: "free/model", pricingPrompt: "0" }),
    ];

    expect(
      pickWorkBuddyCuratedModels(models, 4).map((item) => item.id),
    ).toEqual([
      "openai/cheap",
      "openai/reasoning",
      "anthropic/vision",
      "google/other",
    ]);
  });
});
