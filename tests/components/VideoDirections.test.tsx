import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { it, expect } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoDirections } from "@/components/assistant/VideoDirections";

const direction = {
  concepts: ["Glass", "Dawn", "Mist"].map((title, index) => ({
    title,
    premise: "Story " + index,
    element: "Effect " + index,
  })),
  recommended: 1,
  reason: "A reflection reveals the bottle's edge.",
};

it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "shows a recommendation and opens all mixable elements by keyboard in %s",
  async (language, locale) => {
    i18n.addResourceBundle(language, "translation", locale, true, true);
    await i18n.changeLanguage(language);
    const user = userEvent.setup();
    const ui = render(<VideoDirections direction={direction} />);
    expect(screen.getByText(direction.reason)).toBeVisible();
    expect(screen.getByText(/Dawn/)).toBeVisible();
    expect(screen.queryByText("Story 2")).toBeNull();
    const button = screen.getByRole("button", {
      name: locale.assistant.directions.compare,
    });
    button.focus();
    await user.keyboard("{Enter}");
    expect(button).toHaveAttribute("aria-expanded", "true");
    for (const concept of direction.concepts) {
      expect(screen.getByText(concept.premise)).toBeVisible();
      expect(screen.getByText(concept.element)).toBeVisible();
    }
    expect(screen.getByText(locale.assistant.directions.mix)).toBeVisible();
    await user.keyboard(" ");
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(button).toHaveFocus();
    ui.rerender(
      <VideoDirections direction={{ ...direction, recommended: 4 }} />,
    );
    expect(screen.queryByText(direction.reason)).toBeNull();
  },
);
