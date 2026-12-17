import { render, screen } from "@testing-library/react";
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
const identity = {
  expectedOwner: "owner",
  expectedGeneration: 3,
  apex: "ofox.ai",
};
beforeEach(async () => {
  invoke.mockReset();
  for (const [language, data] of Object.entries({ en, zh, ja }))
    i18n.addResourceBundle(language, "translation", data, true, true);
  await i18n.changeLanguage("en");
});
it.each([
  ["zh", "存为视频模板"],
  ["en", "Save as video template"],
  ["ja", "動画テンプレートとして保存"],
])(
  "keeps the budget without offering template creation in %s",
  async (language, saveLabel) => {
    await i18n.changeLanguage(language);
    const plan = {
      apex: identity.apex,
      title: "Glass",
      shots: [
        {
          id: "first",
          duration: 5,
          sellingPoint: "Glass",
          composition: "Front",
          camera: "Push in",
        },
      ],
    };
    render(
      <VideoStoryboard
        authority={{ ...identity, sessionId: "s" }}
        messageId="m"
        plan={plan}
      />,
    );
    expect(
      screen.getByRole("button", { name: i18n.t("assistant.budget.title") }),
    ).toBeVisible();
    expect(screen.queryByRole("button", { name: saveLabel })).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  },
);
