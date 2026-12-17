import { useEffect, useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { LibraryPage } from "@/components/library/LibraryPage";
import { ShellProvider, useShell } from "@/components/shell/ShellContext";
import { InteractionScope } from "@/components/ui/interaction-scope";
import { libraryApi } from "@/lib/api/library";
import { assistantApi, type VideoProjectLibrary } from "@/lib/api/assistant";

const profile = vi.hoisted(() => ({ owner: "one", apex: "ofox.ai" }));
vi.mock("@/hooks/useOfoxApex", () => ({
  useOfoxApex: () => ({ apex: profile.apex, isLoading: false }),
}));
vi.mock("@/hooks/useOfoxAccount", () => ({
  useOfoxAccount: () => ({ user: { id: profile.owner } }),
}));
vi.mock("@/components/library/LibrarySection", () => ({
  LibrarySection: () => null,
}));
vi.mock("@/components/library/ResourcePackDialog", () => ({
  ResourcePackDialog: () => null,
}));
vi.mock("@/components/library/LibraryScenarioWizard", () => ({
  LibraryScenarioWizard: () => null,
}));
function Probe() {
  const shell = useShell();
  useEffect(() => shell.setActive("library"), [shell.setActive]);
  return (
    <output data-testid="action">
      {JSON.stringify(shell.assistantLocation)}
    </output>
  );
}
function Fixture({ signedIn = true, active = true }) {
  const [client] = useState(() => new QueryClient());
  return (
    <QueryClientProvider client={client}>
      <ShellProvider openSettings={() => {}}>
        <InteractionScope active={active}>
          <LibraryPage projectsEnabled={signedIn} />
        </InteractionScope>
        <Probe />
      </ShellProvider>
    </QueryClientProvider>
  );
}
const saved: VideoProjectLibrary = {
  owner: "one",
  generation: 1,
  apex: "ofox.ai",
  unreadable: 0,
  projects: [
    {
      sessionId: "chat",
      messageId: "reply",
      title: "Rain scent",
      chapter: { number: 2, count: 4 },
      shotCount: 3,
      duration: 30,
      createdAt: 100,
    },
    {
      sessionId: "chat",
      messageId: "other",
      title: "Daylight",
      shotCount: 2,
      duration: 15,
      createdAt: 200,
    },
  ],
};
let auth: (state: "expired" | "restored") => void;
beforeEach(async () => {
  window.innerWidth = 900;
  profile.owner = saved.owner;
  profile.apex = saved.apex;
  vi.spyOn(libraryApi, "summary").mockResolvedValue({
    instructions: 0,
    skills: 0,
    mcp: 0,
  });
  vi.spyOn(assistantApi, "onAuthChange").mockImplementation(async (cb) => {
    auth = cb;
    return () => {};
  });
  vi.spyOn(assistantApi, "listVideoProjects").mockResolvedValue(saved);
  for (const [locale, translation] of Object.entries({ en, zh, ja })) {
    i18n.addResourceBundle(locale, "translation", translation, true, true);
  }
  await i18n.changeLanguage("en");
});
afterEach(() => {
  window.innerWidth = 1024;
  vi.restoreAllMocks();
});
const open = async () =>
  userEvent.click(
    await screen.findByRole("tab", { name: i18n.t("library.tabs.projects") }),
  );
it.each(["zh", "en", "ja"])(
  "uses keyboard navigation to locate one saved project in %s",
  async (locale) => {
    await i18n.changeLanguage(locale);
    render(<Fixture />);
    expect(assistantApi.listVideoProjects).not.toHaveBeenCalled();
    await open();
    const row = await screen.findByRole("button", { name: /Rain scent/ });
    expect(row).toHaveTextContent("30");
    expect(row).toHaveTextContent(
      i18n.t("assistant.videoChapters.position", { index: 2, total: 4 }),
    );
    expect(row).toHaveTextContent("3");
    expect(screen.getByRole("button", { name: /Daylight/ })).toBeVisible();
    row.focus();
    await userEvent.keyboard("{Enter}");
    expect(JSON.parse(screen.getByTestId("action").textContent!)).toEqual({
      request: expect.any(Number),
      project: {
        owner: "one",
        generation: 1,
        apex: "ofox.ai",
        sessionId: "chat",
        messageId: "reply",
      },
    });
  },
);
it("drops old project rows immediately on account, apex, expiry or panel changes", async () => {
  const ui = render(<Fixture />);
  await open();
  expect(await screen.findByText("Rain scent")).toBeVisible();
  profile.owner = "two";
  vi.mocked(assistantApi.listVideoProjects).mockResolvedValue({
    ...saved,
    owner: "two",
    projects: [],
  });
  ui.rerender(<Fixture />);
  expect(screen.queryByText("Rain scent")).toBeNull();
  await screen.findByText(en.library.projects.empty);
  profile.apex = "ofox.io";
  vi.mocked(assistantApi.listVideoProjects).mockResolvedValue({
    ...saved,
    owner: "two",
    apex: "ofox.io",
  });
  ui.rerender(<Fixture />);
  expect(await screen.findByText("Rain scent")).toBeVisible();
  act(() => auth("expired"));
  expect(screen.queryByText("Rain scent")).toBeNull();
  act(() => auth("restored"));
  expect(await screen.findByText("Rain scent")).toBeVisible();
  ui.rerender(<Fixture active={false} />);
  expect(screen.queryByText("Rain scent")).toBeNull();
  ui.rerender(<Fixture signedIn={false} />);
  await waitFor(() =>
    expect(
      screen.queryByRole("tab", { name: en.library.tabs.projects }),
    ).toBeNull(),
  );
});
it("rejects late list reads after switching accounts and distinguishes unreadable history from no projects", async () => {
  let finish!: (value: VideoProjectLibrary) => void;
  vi.mocked(assistantApi.listVideoProjects)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce({
      ...saved,
      owner: "two",
      unreadable: 1,
      projects: [],
    });
  const ui = render(<Fixture />);
  await open();
  await waitFor(() => expect(finish).toBeDefined());
  profile.owner = "two";
  ui.rerender(<Fixture />);
  await screen.findByRole("alert");
  await act(async () => finish(saved));
  expect(screen.queryByText("Rain scent")).toBeNull();
  expect(screen.queryByText(en.library.projects.empty)).toBeNull();
});
it("refuses data from a different region and can retry a failed scan", async () => {
  vi.mocked(assistantApi.listVideoProjects).mockResolvedValueOnce({
    ...saved,
    apex: "ofox.io",
  });
  render(<Fixture />);
  await open();
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(screen.queryByText("Rain scent")).toBeNull();
  await userEvent.click(
    screen.getByRole("button", { name: en.library.projects.retry }),
  );
  expect(await screen.findByText("Rain scent")).toBeVisible();
});
