import { act, render } from "@testing-library/react";
import {
  QueryClient,
  QueryClientProvider,
  QueryObserver,
} from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { useLibraryPreload } from "@/hooks/useLibraryPreload";
import { libraryApi, type LibraryData } from "@/lib/api/library";
import { settingsApi } from "@/lib/api/settings";
import {
  libraryListOptions,
  librarySummaryOptions,
} from "@/lib/query/libraryQueries";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("shows the preloaded library on a late first visit while refreshing stale data", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("requestIdleCallback", (callback: IdleRequestCallback) =>
    window.setTimeout(
      () => callback({ didTimeout: false, timeRemaining: () => 5 }),
      0,
    ),
  );
  vi.stubGlobal("cancelIdleCallback", window.clearTimeout);
  const settings = { showInTray: true, minimizeToTrayOnClose: true };
  vi.spyOn(settingsApi, "get").mockResolvedValue(settings);
  const summary = { instructions: 1, mcp: 5, skills: 2 };
  const saved: LibraryData = {
    epoch: 1,
    instructions: [
      { id: "a", name: "Saved", content: "Original", revision: 1 },
    ],
    operations: [],
  };
  const summaryRead = vi
    .spyOn(libraryApi, "summary")
    .mockResolvedValue(summary);
  const listRead = vi.spyOn(libraryApi, "list").mockResolvedValue(saved);
  const client = new QueryClient();
  function Preload() {
    useLibraryPreload(true);
    return null;
  }
  const view = render(
    <QueryClientProvider client={client}>
      <Preload />
    </QueryClientProvider>,
  );
  const stops: (() => void)[] = [];
  try {
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(listRead).toHaveBeenCalledExactlyOnceWith("instructions");
    expect(client.getQueryData(librarySummaryOptions.queryKey)).toEqual(
      summary,
    );
    expect(
      client.getQueryData(
        libraryListOptions("instructions", settings).queryKey,
      ),
    ).toEqual(saved);

    // No Library view has subscribed during this long stay on another page.
    await act(() => vi.advanceTimersByTimeAsync(6 * 60_000));
    let finishSummary!: (value: typeof summary) => void;
    let finishList!: (value: LibraryData) => void;
    summaryRead.mockImplementation(
      () => new Promise((resolve) => (finishSummary = resolve)),
    );
    listRead.mockImplementation(
      () => new Promise((resolve) => (finishList = resolve)),
    );
    const countObserver = new QueryObserver(client, librarySummaryOptions);
    const listObserver = new QueryObserver(
      client,
      libraryListOptions("instructions", settings),
    );
    stops.push(countObserver.subscribe(() => undefined));
    stops.push(listObserver.subscribe(() => undefined));
    expect(countObserver.getCurrentResult().data).toEqual(summary);
    expect(listObserver.getCurrentResult().data).toEqual(saved);
    expect(listObserver.getCurrentResult().isPending).toBe(false);
    expect(listObserver.getCurrentResult().isFetching).toBe(true);

    const refreshed = { ...saved, epoch: 2 };
    await act(async () => {
      finishSummary({ ...summary, instructions: 2 });
      finishList(refreshed);
    });
    expect(listObserver.getCurrentResult().data).toEqual(refreshed);
    expect(countObserver.getCurrentResult().data?.instructions).toBe(2);
    expect(listRead.mock.calls).toEqual([["instructions"], ["instructions"]]);
  } finally {
    stops.forEach((stop) => stop());
    view.unmount();
    client.clear();
  }
});
