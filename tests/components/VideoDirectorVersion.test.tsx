import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoStoryboard } from "@/components/assistant/VideoStoryboard";
import type { AssistantVideoProject } from "@/lib/api/assistant";
const authority = {
  sessionId: "s",
  expectedOwner: "owner",
  expectedGeneration: 1,
};
const digest = "ab".repeat(32);
const display = (
  directorVersion?: AssistantVideoProject["directorVersion"],
) => (
  <VideoStoryboard
    messageId="m"
    authority={authority}
    plan={{ title: "Test", shots: [], directorVersion }}
  />
);
it.each(Object.entries({ zh, en, ja }))(
  "shows pinned version and a conflict without exposing signed bytes in %s",
  async (lang, data) => {
    i18n.addResourceBundle(lang, "translation", data, true, true);
    await i18n.changeLanguage(lang);
    const { rerender } = render(display({ revision: 4, digest }));
    expect(screen.getByTitle(digest)).toHaveTextContent("4");
    expect(screen.getByTitle(digest)).toHaveTextContent(digest.slice(0, 10));
    rerender(display({ revision: 2, digest, notice: "fallback" }));
    expect(screen.getByRole("status")).toHaveTextContent(
      data.assistant.directorVersion.fallback,
    );
    rerender(display({ revision: 0, digest: "", notice: "conflict" }));
    expect(screen.getByRole("status")).toHaveTextContent(
      data.assistant.directorVersion.conflict,
    );
    rerender(display({ revision: 4, digest, notice: "unavailable" }));
    expect(screen.getByRole("status")).toHaveTextContent(
      data.assistant.directorVersion.unavailable,
    );
    rerender(display());
    expect(screen.queryByRole("status")).toBeNull();
  },
);
