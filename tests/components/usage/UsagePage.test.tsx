import { useEffect } from "react";
import {
  act,
  render,
  screen,
  waitFor,
  fireEvent,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "i18next";
import zh from "@/i18n/locales/zh.json";
import { queryClient } from "@/lib/query/queryClient";
import { ShellProvider, useShell } from "@/components/shell/ShellContext";
import { PageSubnav } from "../../utils/pageSubnav";
import { UsagePage } from "@/components/usage-overview/UsagePage";
import type { OfoxAccount } from "@/hooks/useOfoxAccount";
import type { UsageOverview } from "@/lib/api/usageOverview";
import { sessionAnalyticsFixture } from "./sessionAnalyticsFixture";
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  openExternal: vi.fn(),
  apex: "ofox.io",
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@/lib/api", () => ({
  settingsApi: { openExternal: mocks.openExternal },
}));
vi.mock("@/hooks/useOfoxApex", () => ({
  useOfoxApex: () => ({ apex: mocks.apex }),
}));
const user = {
  name: "Ada",
  email: "a@example.test",
  org_id: "a",
  avatar_url: null,
  role: "owner" as const,
  balance: { balance: 20 },
};
const account = {
  user,
  retrying: false,
  retryAttempt: 0,
  loadFailed: false,
  balanceRefreshing: false,
  loadUser: vi.fn(),
  retryUser: vi.fn(),
  refreshBalance: vi.fn(),
} as OfoxAccount;
const totals = {
  requests: 10,
  inputTokens: 1000,
  outputTokens: 200,
  cacheReadTokens: 3000,
  cacheWriteTokens: 50,
  totalTokens: 1200,
  cacheHitRate: 0.75,
  costUsd: 0.02,
};
const overview: UsageOverview = {
  period: "7d",
  start: 1791907200000,
  end: 1791993600000,
  granularity: "day",
  totals,
  series: [{ start: 1791907200000, ...totals }],
  byTool: [{ appType: "claude", ...totals }],
  byModel: [
    { model: "unknown-model", appTypes: ["claude"], priced: false, ...totals },
  ],
  lastSyncedAt: 1791993600000,
  unsupportedTools: ["hermes", "pi", "dsh"],
};
const assistantTotals = {
  inputTokens: 0,
  outputTokens: 0,
  estimatedCostUsd: "0",
  searchCount: 0,
  searchCostUsd: "0",
  usageCoverage: "complete",
};
function Refresh() {
  const shell = useShell();
  useEffect(() => shell.setActive("usage"), [shell.setActive]);
  return (
    <>
      <button onClick={() => void shell.refresh()}>refresh-page</button>
      <button onClick={() => shell.setActive("tools")}>hide-page</button>
      <button onClick={() => shell.setActive("usage")}>show-page</button>
    </>
  );
}
function Page({
  value = account,
  bound = ["claude", "pi"],
  sidebar = false,
}: {
  value?: OfoxAccount;
  bound?: string[];
  /** Render the wide window's sidebar sub-page tabs too. */
  sidebar?: boolean;
}) {
  return (
    <ShellProvider openSettings={() => undefined}>
      <Refresh />
      <UsagePage account={value} boundTools={bound} />
      {sidebar && <PageSubnav page="usage" />}
    </ShellProvider>
  );
}

it("refreshes only local statistics when there is no authenticated account", async () => {
  render(<Page value={{ ...account, user: null }} />);
  await screen.findAllByText("1.2K");
  mocks.invoke.mockClear();
  fireEvent.click(screen.getByText("refresh-page"));
  await waitFor(() =>
    expect(
      mocks.invoke.mock.calls.some(([name]) => name === "get_usage_overview"),
    ).toBe(true),
  );
  const commands = mocks.invoke.mock.calls.map(([name]) => name);
  expect(commands).toContain("sync_session_usage");
  expect(commands).not.toContain("ofox_refresh_user_info");
  expect(commands).not.toContain("ofox_get_spending");
  expect(commands).not.toContain("ofox_get_balance_trend");
});
beforeEach(() => {
  queryClient.clear();
  localStorage.clear();
  mocks.invoke.mockReset();
  mocks.apex = "ofox.io";
  mocks.openExternal.mockReset().mockResolvedValue(undefined);
  i18n.addResourceBundle("zh", "translation", zh, true, true);
  mocks.invoke.mockImplementation(async (command: string, args: unknown) => {
    if (command === "get_usage_overview")
      return { ...overview, ...(args as object) };
    if (command === "ofox_get_balance_trend")
      return { points: [], daysLeft: null, perDay: null, runsOutAt: null };
    if (command === "ofox_get_spending")
      return { forbidden: false, monthlyUsedUsd: 5, monthlyLimitUsd: 50 };
    if (command === "ofox_refresh_user_info") return user;
    if (command === "sync_session_usage") return {};
    if (command === "assistant_usage_summary") return assistantTotals;
    throw new Error(command);
  });
});
it("publishes consecutive successful balance samples to the shared account", async () => {
  queryClient.setQueryData(["ofoxUser"], user);
  const normal = mocks.invoke.getMockImplementation()!;
  let amount = 20;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "ofox_refresh_user_info"
      ? Promise.resolve({ ...user, balance: { balance: --amount } })
      : normal(command, ...args),
  );
  render(<Page />);
  const balance = () =>
    queryClient.getQueryData<typeof user>(["ofoxUser"])?.balance.balance;
  await waitFor(() => expect(balance()).toBe(19));
  fireEvent.click(screen.getByText("refresh-page"));
  await waitFor(() => expect(balance()).toBe(18));
});
describe("UsagePage", () => {
  it("uses the app calendar for custom dates and applies the selected local days", async () => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (command: string, args: any) => {
      if (command === "get_usage_capabilities")
        return { queryVersion: 1, sources: [] };
      if (command === "get_usage_overview")
        return {
          ...overview,
          appliedQuery: args.query,
          queryFingerprint: "calendar-query",
          snapshotVersion: "calendar-snapshot",
        };
      return normal(command, args);
    });
    const user = userEvent.setup();
    render(<Page />);
    await user.click(await screen.findByRole("radio", { name: "自定义" }));
    const start = screen.getByLabelText("开始日期");
    const end = screen.getByLabelText("结束日期");
    expect(start).toHaveAttribute("type", "text");
    expect(end).toHaveAttribute("type", "text");
    await user.clear(start);
    await user.paste("2026-10-01");
    await user.clear(end);
    await user.paste("2026-10-21");
    await user.click(
      screen.getByRole("button", { name: "为结束日期选择日期" }),
    );
    await user.click(screen.getByRole("button", { name: /2026年10月25日/ }));
    expect(end).toHaveValue("2026-10-25");
    await user.click(screen.getByRole("button", { name: "应用日期" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "get_usage_overview",
        expect.objectContaining({
          query: expect.objectContaining({
            startMs: new Date(2026, 9, 1).getTime(),
            endMs: new Date(2026, 9, 26).getTime(),
          }),
        }),
      ),
    );
    expect(screen.queryByLabelText("开始日期")).not.toBeInTheDocument();
    await user.click(screen.getByRole("radio", { name: "自定义" }));
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-10-01");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-10-25");
    const calls = mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_usage_overview",
    ).length;
    await user.clear(screen.getByLabelText("结束日期"));
    await user.paste("2026-09-30");
    await user.click(screen.getByRole("button", { name: "应用日期" }));
    expect(screen.getByRole("alert")).toHaveTextContent(
      "结束日期不得早于开始日期",
    );
    expect(
      mocks.invoke.mock.calls.filter(
        ([command]) => command === "get_usage_overview",
      ),
    ).toHaveLength(calls);
    await user.click(screen.getByRole("button", { name: "取消" }));
    await user.click(screen.getByRole("radio", { name: "自定义" }));
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-10-25");
  });

  it.each([
    ["明细", "≈$4.41"],
    ["会话分析", "≈$3.25"],
  ])(
    "keeps the overview-only header estimate out of the priced %s page",
    async (tab, price) => {
      const normal = mocks.invoke.getMockImplementation()!;
      const known = (value: string) => ({
        knownCostUsd: value,
        availability: "known" as const,
        unpricedModelIds: [],
        unpricedRecordCount: 0,
        additionalUnitsUnsupported: false,
      });
      mocks.invoke.mockImplementation(async (command: string, args: any) => {
        if (command === "get_usage_capabilities")
          return {
            queryVersion: 1,
            requestSnapshots: true,
            csv: true,
            projectFilter: true,
            sessionAnalytics: true,
            sessionProjectFilter: true,
            sources: [],
          };
        const fixture = sessionAnalyticsFixture();
        const receipt = {
          appliedQuery: args?.query,
          queryFingerprint: "known-query",
          snapshotVersion: "known-snapshot",
          coverage: fixture.coverage,
        };
        if (command === "get_usage_overview")
          return {
            ...overview,
            ...receipt,
            totals: { ...totals, estimate: known("2.00") },
            options: fixture.options,
          };
        if (command === "get_session_usage_analytics")
          return {
            ...fixture,
            ...receipt,
            pricingCoverage: { ...fixture.pricingCoverage, apex: mocks.apex },
            totals: { ...fixture.totals, estimate: known("3.25") },
          };
        if (command === "get_request_logs")
          return {
            ...receipt,
            requestFilters: args.requestFilters ?? {},
            snapshotId: "known-request-snapshot",
            total: 44,
            page: args.page,
            pageSize: args.pageSize,
            summary: {
              ...totals,
              requests: 44,
              inputTokens: 100000,
              outputTokens: 4331,
              totalTokens: 104331,
              estimate: known("4.41"),
            },
            trend: { granularity: "day", series: [] },
            measurements: {
              statusSamples: 0,
              failedSamples: 0,
              failureRate: null,
              latencySamples: 0,
              avgLatencyMs: null,
              firstTokenSamples: 0,
              avgFirstTokenMs: null,
              generationSpeedSamples: 0,
              avgGenerationTokensPerSecond: null,
            },
            data: Array.from({ length: 20 }, (_, index) => ({
              requestId: `header-fixture-${index}`,
              providerId: "fixture",
              appType: "claude",
              model: "fixture-model",
              costMultiplier: "1",
              inputTokens: 1000,
              outputTokens: 200,
              cacheReadTokens: 0,
              cacheCreationTokens: 0,
              inputCostUsd: "0",
              outputCostUsd: "0",
              cacheReadCostUsd: "0",
              cacheCreationCostUsd: "0",
              totalCostUsd: "0",
              isStreaming: false,
              latencyMs: 0,
              statusCode: 0,
              createdAt: 1791993600,
              dataSource: "session_log",
              currentEstimate: known("0.10"),
            })),
          };
        return normal(command, args);
      });
      render(<Page />);
      const header = screen.getByRole("radiogroup", {
        name: "时间范围",
      }).parentElement!;
      expect(await within(header).findByText("≈$2.00")).toBeVisible();
      await userEvent.click(screen.getByRole("tab", { name: tab }));
      const panel = screen.getByRole("tabpanel", { name: tab });
      expect(
        await within(panel).findByText(price, { exact: false }),
      ).toBeVisible();
      expect(within(header).queryByText("按 API 单价估算")).toBeNull();
      expect(within(header).queryByText("—")).toBeNull();
      await userEvent.click(screen.getByRole("tab", { name: "概览" }));
      expect(await within(header).findByText("≈$2.00")).toBeVisible();
      expect(within(header).getByTitle("按 API 单价估算")).toBeVisible();
    },
  );

  it("shares exact tool filters and one frozen interval between overview and requests", async () => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (command: string, args: any) => {
      if (command === "get_usage_capabilities")
        return {
          queryVersion: 1,
          requestSnapshots: true,
          csv: true,
          projectFilter: false,
          sources: [],
        };
      const receipt = {
        appliedQuery: args?.query,
        queryFingerprint: "query",
        snapshotVersion: "version",
        coverage: {
          state: "complete",
          reasons: [],
          timeBasis: "eventTime",
          detailStartMs: null,
          detailEndMs: null,
          aggregateOnly: false,
          excludedRollupDays: 0,
          sourceIds: [],
        },
      };
      if (command === "get_usage_overview")
        return {
          ...overview,
          ...receipt,
          options: {
            toolIds: ["claude", "opencode"],
            modelIds: ["unknown-model"],
            sourceIds: [],
          },
        };
      if (command === "get_request_logs")
        return {
          ...receipt,
          snapshotId: "frozen",
          requestFilters: args.requestFilters ?? {},
          data: [],
          total: 0,
          page: args.page,
          pageSize: args.pageSize,
        };
      return normal(command, args);
    });
    render(<Page />);
    await screen.findByText("unknown-model");
    await userEvent.click(screen.getByRole("combobox", { name: "工具筛选" }));
    await userEvent.click(screen.getByRole("option", { name: "OpenCode" }));
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(
        mocks.invoke.mock.calls.some(
          ([name, args]) =>
            name === "get_usage_overview" &&
            args?.query?.toolIds[0] === "opencode",
        ),
      ).toBe(true),
    );
    const overviewQuery = mocks.invoke.mock.calls
      .filter(([name]) => name === "get_usage_overview")
      .at(-1)![1].query;
    await userEvent.click(screen.getByRole("tab", { name: "明细" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "get_request_logs",
        expect.objectContaining({ query: overviewQuery, page: 0 }),
      ),
    );
  });
  it("shows KPIs, separate cache and unknown price, refreshes a balance sample on first visit", async () => {
    render(<Page />);
    expect(await screen.findByText("75%", { exact: false })).toBeVisible();
    expect(screen.getAllByText("1.2K").length).toBeGreaterThan(0);
    expect(screen.getAllByText("≈$0.020").length).toBeGreaterThan(0);
    expect(screen.getByText("—")).toBeVisible();
    expect(screen.getByText(/以下工具尚无分时用量统计/)).toHaveTextContent(
      "Pi",
    );
    expect(screen.getByText(/以下工具尚无分时用量统计/)).not.toHaveTextContent(
      "Hermes",
    );
    expect(mocks.invoke).toHaveBeenCalledWith("ofox_refresh_user_info");
    expect(screen.queryByText(/后用完/)).toBeNull();
    expect(screen.getByText(/本月已用/)).toHaveTextContent("$5.00 / $50.00");
  });
  it("changes and persists the period and refreshes through the shell", async () => {
    localStorage.setItem("ofox.usagePeriod", "7d");
    render(<Page />);
    await screen.findByText("unknown-model");
    fireEvent.click(screen.getByRole("radio", { name: "30 天" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("get_usage_overview", {
        period: "30d",
      }),
    );
    expect(localStorage.getItem("ofox.usagePeriod")).toBe("30d");
    fireEvent.click(screen.getByText("refresh-page"));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("sync_session_usage"),
    );
  });
  it("hides and restores model rows without changing totals", async () => {
    render(<Page />);
    await screen.findByText("unknown-model");
    await userEvent.click(
      screen.getByRole("button", { name: "unknown-model 操作" }),
    );
    await userEvent.click(screen.getByRole("menuitem", { name: "隐藏" }));
    expect(
      JSON.parse(localStorage.getItem("ofox.usageHidden.models")!),
    ).toEqual(["unknown-model"]);
    expect(screen.queryByText("unknown-model")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "1 个已隐藏" }));
    fireEvent.click(screen.getByRole("button", { name: "显示 unknown-model" }));
    expect(screen.getByText("unknown-model")).toBeVisible();
  });
  it.each(["ofox.ai", "ofox.io"])(
    "composes wallet and detail links for %s",
    async (apex) => {
      mocks.apex = apex;
      render(<Page />);
      await screen.findByText("unknown-model");
      fireEvent.click(screen.getByRole("button", { name: "充值" }));
      fireEvent.click(
        screen.getByRole("button", { name: /在网页查看详细用量/ }),
      );
      expect(mocks.openExternal).toHaveBeenCalledWith(
        `https://app.${apex}/manage/wallet`,
      );
      expect(mocks.openExternal).toHaveBeenCalledWith(
        `https://app.${apex}/dashboard`,
      );
    },
  );
  it("keeps balance and a web link when an old backend lacks overview", async () => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
      command === "get_usage_overview"
        ? Promise.reject("Command get_usage_overview not found")
        : normal(command, ...args),
    );
    render(<Page />);
    expect(await screen.findByText("本地用量暂不可用")).toBeVisible();
    expect(screen.getByText("$20.00")).toBeVisible();
    expect(
      screen.getByRole("button", { name: /在网页查看详细用量/ }),
    ).toBeVisible();
  });
  it("does not reuse account A balance history for account B", async () => {
    const normal = mocks.invoke.getMockImplementation()!;
    let release!: (v: unknown) => void;
    mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
      command === "ofox_get_balance_trend"
        ? new Promise((r) => {
            release = r;
          })
        : normal(command, ...args),
    );
    const view = render(<Page />);
    await waitFor(() => expect(release).toBeTypeOf("function"));
    const releaseA = release;
    const b = {
      ...account,
      user: {
        ...user,
        org_id: "b",
        email: "b@example.test",
        balance: { balance: 90 },
      },
    };
    view.rerender(<Page value={b} />);
    releaseA({ points: [], daysLeft: 123, perDay: 1, runsOutAt: Date.now() });
    await waitFor(() => expect(screen.queryByText(/123 天后用完/)).toBeNull());
  });
});

it("keeps honest empty and refresh-failure states", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "get_usage_overview"
      ? Promise.resolve({
          ...overview,
          totals: {
            requests: 0,
            inputTokens: 0,
            outputTokens: 0,
            cacheReadTokens: 0,
            cacheWriteTokens: 0,
            totalTokens: 0,
            cacheHitRate: 0,
            costUsd: 0,
          },
          byTool: [],
          byModel: [],
          series: [],
        })
      : command === "sync_session_usage"
        ? Promise.reject("offline sync")
        : normal(command, ...args),
  );
  render(<Page />);
  expect(await screen.findByText("该时间范围内暂无用量")).toBeVisible();
  fireEvent.click(screen.getByText("refresh-page"));
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "刷新本机数据" }),
    ).toHaveAttribute("title", zh.usagePage.refreshFailed),
  );
  expect(screen.queryByText("Error: offline sync")).toBeNull();
  expect(screen.getByText("$20.00")).toBeVisible();
});

it("shows usage tools independently of bindings and counts ChatGPT under Codex", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "get_usage_overview"
      ? Promise.resolve({ ...overview, unsupportedTools: ["chatgpt"] })
      : command === "get_usage_capabilities"
        ? Promise.resolve({ queryVersion: 1, sources: [] })
        : normal(command, ...args),
  );
  render(<Page bound={["hermes", "chatgpt", "claude"]} />);
  const menu = await screen.findByRole("combobox", { name: "工具筛选" });
  await waitFor(() => expect(menu).toBeEnabled());
  await userEvent.click(menu);
  await waitFor(() =>
    expect(
      screen
        .getAllByRole("option")
        .map((option) => option.getAttribute("aria-label")),
    ).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode",
      "OpenClaw",
      "Hermes",
      "Gemini",
      "WorkBuddy",
      "DeepSeek Harness",
      "Pi",
    ]),
  );
  expect(screen.queryByText(/以下工具尚无分时用量统计/)).toBeNull();
});

it("uses the native reader capabilities when offering tool filters", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "get_usage_capabilities"
      ? Promise.resolve({
          queryVersion: 1,
          sources: [
            { toolId: "codex", usageSupported: true },
            { toolId: "grok", usageSupported: false },
            { toolId: "future-reader", usageSupported: true },
          ],
        })
      : normal(command, ...args),
  );
  render(<Page bound={["grok"]} />);
  const menu = await screen.findByRole("combobox", { name: "工具筛选" });
  await userEvent.click(menu);
  expect(
    await screen.findByRole("option", { name: "future-reader" }),
  ).toBeVisible();
  expect(screen.getByRole("option", { name: "Codex" })).toBeVisible();
  expect(screen.queryByRole("option", { name: "Grok Build" })).toBeNull();
  expect(screen.queryByRole("option", { name: "Hermes" })).toBeNull();
});

it("keeps usage tool filters after unbinding when the initial reads fail", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) => {
    if (command === "get_usage_capabilities")
      return Promise.resolve({
        queryVersion: 1,
        requestSnapshots: true,
        sources: [],
      });
    if (command === "get_usage_overview" || command === "get_request_logs")
      return Promise.reject(new Error("read failed"));
    return normal(command, ...args);
  });
  render(<Page bound={["hermes", "dsh"]} />);
  fireEvent.click(await screen.findByRole("tab", { name: "明细" }));
  const menu = await screen.findByRole("combobox", { name: "工具筛选" });
  await waitFor(() => expect(menu).toBeEnabled());
  await userEvent.click(menu);
  await waitFor(() =>
    expect(
      screen
        .getAllByRole("option")
        .map((option) => option.getAttribute("aria-label")),
    ).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode",
      "OpenClaw",
      "Hermes",
      "Gemini",
      "WorkBuddy",
      "DeepSeek Harness",
      "Pi",
    ]),
  );
});

it("shows hours only with a forecast and reads millisecond chart timestamps", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "ofox_get_balance_trend"
      ? Promise.resolve({
          points: [
            { at: 1791907200000, amount: 22 },
            { at: 1791993600000, amount: 20 },
          ],
          daysLeft: 0.5,
          perDay: 2,
          runsOutAt: 1792036800000,
        })
      : normal(command, ...args),
  );
  render(<Page />);
  expect(await screen.findByText(/约 12 小时后用完/)).toBeVisible();
  const stamp = new Date(overview.series[0].start).toLocaleString("zh", {
    month: "short",
    day: "numeric",
  });
  expect(
    screen.getAllByText(stamp).some((element) => !element.closest("details")),
  ).toBe(true);
});

it("uses a newer shared balance after the tools page refreshed it", async () => {
  const view = render(<Page />);
  await screen.findByText("unknown-model");
  view.rerender(
    <Page
      value={{ ...account, user: { ...user, balance: { balance: 10 } } }}
    />,
  );
  expect(screen.getByText("$10.00")).toBeVisible();
  expect(screen.queryByText("$20.00")).toBeNull();
});

it("separates same-organization users with missing email by stable id", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  let calls = 0;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "ofox_get_balance_trend"
      ? Promise.resolve({
          points: [],
          perDay: 1,
          runsOutAt: Date.now(),
          daysLeft: ++calls === 1 ? 123 : null,
        })
      : normal(command, ...args),
  );
  const one = { ...account, user: { ...user, id: "user-a", email: null } };
  const two = { ...account, user: { ...user, id: "user-b", email: null } };
  const view = render(<Page value={one} />);
  expect(await screen.findByText(/123 天后用完/)).toBeVisible();
  view.rerender(<Page value={two} />);
  await waitFor(() => expect(screen.queryByText(/123 天后用完/)).toBeNull());
});

it("does not claim an extra hour when the balance is exhausted", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
    command === "ofox_get_balance_trend"
      ? Promise.resolve({
          points: [],
          daysLeft: 0,
          perDay: 1,
          runsOutAt: Date.now(),
        })
      : normal(command, ...args),
  );
  render(<Page />);
  await screen.findByText("unknown-model");
  expect(screen.queryByText(/小时后用完/)).toBeNull();
});

it("stops automatic local refresh after leaving the visible page and never polls balance", async () => {
  const intervalSpy = vi.spyOn(window, "setInterval");
  const clearSpy = vi.spyOn(window, "clearInterval");
  try {
    render(<Page />);
    await screen.findByText("unknown-model");
    const timerIndex = intervalSpy.mock.calls.findIndex(
      (call) => call[1] === 30_000,
    );
    expect(timerIndex).toBeGreaterThanOrEqual(0);
    const tick = intervalSpy.mock.calls[timerIndex][0] as () => void;
    mocks.invoke.mockClear();
    tick();
    await waitFor(() =>
      expect(
        mocks.invoke.mock.calls.filter(
          ([name]) => name === "get_usage_overview",
        ).length,
      ).toBeGreaterThan(0),
    );
    expect(mocks.invoke).not.toHaveBeenCalledWith("sync_session_usage");
    expect(
      mocks.invoke.mock.calls.some(([name]) => name.startsWith("ofox_")),
    ).toBe(false);
    fireEvent.click(screen.getByText("hide-page"));
    expect(clearSpy).toHaveBeenCalledWith(
      intervalSpy.mock.results[timerIndex].value,
    );
    mocks.invoke.mockClear();
    tick();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(mocks.invoke).not.toHaveBeenCalled();
  } finally {
    intervalSpy.mockRestore();
    clearSpy.mockRestore();
  }
});

it("loads filter options when returning directly to a saved request tab", async () => {
  localStorage.setItem("ofox.usageTab", "requests");
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation(async (command: string, args: any) => {
    if (command === "get_usage_capabilities")
      return {
        queryVersion: 1,
        requestSnapshots: true,
        csv: true,
        projectFilter: false,
        sources: [],
      };
    const receipt = {
      appliedQuery: args?.query,
      queryFingerprint: "query",
      snapshotVersion: "version",
    };
    if (command === "get_usage_overview")
      return {
        ...overview,
        ...receipt,
        options: {
          toolIds: ["opencode"],
          modelIds: ["long-model"],
          sourceIds: ["opencode_session"],
        },
      };
    if (command === "get_request_logs")
      return {
        ...receipt,
        snapshotId: "snapshot",
        requestFilters: args.requestFilters ?? {},
        data: [],
        total: 0,
        page: 0,
        pageSize: 20,
      };
    return normal(command, args);
  });
  render(<Page />);
  await screen.findByText("当前条件下没有可读的请求明细");
  await userEvent.click(screen.getByRole("combobox", { name: "模型筛选" }));
  expect(
    await screen.findByRole("option", { name: "long-model" }),
  ).toBeVisible();
});

it("shows nonzero usage buckets even when an aggregate has no request count", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, args: unknown) =>
    command === "get_usage_overview"
      ? Promise.resolve({ ...overview, totals: { ...totals, requests: 0 } })
      : normal(command, args),
  );
  render(<Page />);
  expect(await screen.findByText("unknown-model")).toBeVisible();
  expect(screen.queryByText("还没有用量记录")).toBeNull();
  expect(screen.getAllByText("1.2K").length).toBeGreaterThan(0);
});

it("bounds the overview project ranking and keeps paths, filtering, hiding and restoration available", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  const projects = Array.from({ length: 60 }, (_, index) => ({
    ...totals,
    id: `project-${index}`,
    label: `project-${index}${index === 0 ? "很长的中文项目名称".repeat(12) : ""}`,
    path: `/workspace/long-parent-${index}/project-${index}`,
  }));
  mocks.invoke.mockImplementation(async (command: string, args: any) => {
    if (command === "get_usage_capabilities")
      return {
        queryVersion: 1,
        requestSnapshots: true,
        csv: true,
        projectFilter: true,
        sources: [],
      };
    if (command === "get_usage_overview")
      return {
        ...overview,
        appliedQuery: args.query,
        queryFingerprint: "query",
        snapshotVersion: "overview-rank",
        byProject: projects,
        options: {
          toolIds: ["claude"],
          modelIds: ["unknown-model"],
          sourceIds: [],
          projects,
        },
      };
    return normal(command, args);
  });
  render(<Page />);
  const heading = await screen.findByRole("heading", { name: "项目排行" });
  const card = heading.parentElement!.parentElement!;
  expect(
    within(card).getAllByRole("button", {
      name: /^project-\d+(?:很长的中文项目名称)*$/,
    }),
  ).toHaveLength(6);
  expect(within(card).queryByText(projects[0].path)).toBeNull();
  const first = within(card).getByRole("button", { name: projects[0].label });
  expect(first).toHaveAttribute(
    "title",
    `${projects[0].label}\n${projects[0].path}`,
  );
  await userEvent.click(first);
  await waitFor(() =>
    expect(
      mocks.invoke.mock.calls.some(
        ([command, args]) =>
          command === "get_usage_overview" &&
          args.query.projectIds?.[0] === "project-0",
      ),
    ).toBe(true),
  );
  await userEvent.click(
    within(card).getByRole("button", { name: "显示更多（剩余 54）" }),
  );
  expect(
    within(card).getAllByRole("button", {
      name: /^project-\d+(?:很长的中文项目名称)*$/,
    }),
  ).toHaveLength(56);
  await userEvent.click(
    within(card).getByRole("button", { name: "project-1 操作" }),
  );
  await userEvent.click(screen.getByRole("menuitem", { name: "隐藏" }));
  expect(within(card).queryByRole("button", { name: "project-1" })).toBeNull();
  await userEvent.click(
    within(card).getByRole("button", { name: "1 个已隐藏" }),
  );
  await userEvent.click(
    within(card).getByRole("button", { name: "显示 project-1" }),
  );
  expect(within(card).getByRole("button", { name: "project-1" })).toBeVisible();
});

it("can still refresh after development StrictMode replays its mount effects", async () => {
  const { StrictMode } = await import("react");
  render(
    <StrictMode>
      <Page />
    </StrictMode>,
  );
  await screen.findByText("unknown-model");
  mocks.invoke.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "刷新本机数据" }));
  await waitFor(() =>
    expect(mocks.invoke).toHaveBeenCalledWith("sync_session_usage"),
  );
});

it.each([true, false])(
  "automatic refresh uses a local-only capability (%s) and keeps manual pricing/account refresh explicit",
  async (localRefresh) => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (command: string, args: any) => {
      if (command === "get_usage_capabilities")
        return {
          queryVersion: 1,
          requestSnapshots: true,
          csv: true,
          projectFilter: false,
          localRefresh,
          sources: [],
        };
      if (command === "get_usage_overview")
        return {
          ...overview,
          appliedQuery: args.query,
          queryFingerprint: "query",
          snapshotVersion: "snapshot",
        };
      if (command === "refresh_local_usage") return {};
      return normal(command, args);
    });
    const timers = vi.spyOn(window, "setInterval");
    try {
      render(<Page />);
      await screen.findByText("unknown-model");
      const index = timers.mock.calls.findIndex((call) => call[1] === 30_000);
      expect(index).toBeGreaterThanOrEqual(0);
      const tick = timers.mock.calls[index][0] as () => void;
      mocks.invoke.mockClear();
      tick();
      await waitFor(() =>
        expect(
          mocks.invoke.mock.calls.some(
            ([name]) => name === "get_usage_overview",
          ),
        ).toBe(true),
      );
      const automatic = mocks.invoke.mock.calls.map(([name]) => name);
      expect(automatic).not.toContain("sync_session_usage");
      expect(automatic.includes("refresh_local_usage")).toBe(localRefresh);
      expect(automatic.some((name) => name.startsWith("ofox_"))).toBe(false);
      mocks.invoke.mockClear();
      fireEvent.click(screen.getByText("refresh-page"));
      await waitFor(() =>
        expect(mocks.invoke).toHaveBeenCalledWith("sync_session_usage"),
      );
      await waitFor(() =>
        expect(mocks.invoke).toHaveBeenCalledWith("ofox_refresh_user_info"),
      );
    } finally {
      timers.mockRestore();
    }
  },
);

it("keeps a filtered overview unchanged when an automatic refresh fails during a native rebuild", async () => {
  localStorage.setItem("ofox.usageRefreshSeconds", "5");
  const normal = mocks.invoke.getMockImplementation()!;
  let failRefresh!: (error: Error) => void;
  mocks.invoke.mockImplementation((command: string, args: any) => {
    if (command === "get_usage_capabilities")
      return Promise.resolve({
        queryVersion: 1,
        requestSnapshots: false,
        projectFilter: false,
        localRefresh: true,
        nativeRebuild: true,
        sources: [],
      });
    if (command === "get_usage_rebuild_progress")
      return Promise.resolve({
        operationId: "automatic-rebuild",
        state: "running",
        completedSources: 0,
        totalSources: 901,
        errorCode: null,
      });
    if (command === "get_usage_overview")
      return Promise.resolve({
        ...overview,
        appliedQuery: args.query,
        queryFingerprint: "query",
        snapshotVersion: "snapshot",
        options: { toolIds: ["claude", "codex"], modelIds: [], sourceIds: [] },
      });
    if (command === "refresh_local_usage")
      return new Promise((_, reject) => {
        failRefresh = reject;
      });
    return normal(command, args);
  });
  const timers = vi.spyOn(window, "setInterval");
  try {
    render(<Page />);
    const menu = await screen.findByRole("combobox", { name: "工具筛选" });
    await waitFor(() => expect(menu).toBeEnabled());
    await userEvent.click(menu);
    const claude = await screen.findByRole("option", { name: "Claude Code" });
    fireEvent.click(claude);
    await waitFor(() =>
      expect(claude).toHaveAttribute("aria-selected", "true"),
    );
    await userEvent.keyboard("{Escape}");
    await screen.findByText("unknown-model");
    expect(screen.queryByText(/正在重建 Codex 本机统计/)).toBeNull();

    const tick = timers.mock.calls.find(
      (call) => call[1] === 5_000,
    )![0] as () => void;
    tick();
    await waitFor(() => expect(failRefresh).toBeTypeOf("function"));
    expect(
      screen.getByRole("combobox", { name: "工具筛选" }),
    ).toHaveTextContent("Claude Code");
    expect(screen.queryByText(/正在重建 Codex 本机统计/)).toBeNull();
    await act(async () => failRefresh(new Error("background read failed")));
    expect(screen.queryByText(/部分数据刷新失败/)).toBeNull();
    expect(screen.getByText("unknown-model")).toBeVisible();
  } finally {
    timers.mockRestore();
  }
});

it("publishes a fresh filtered overview only after the background read completes", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation((command: string, args: any) => {
    if (command === "get_usage_capabilities")
      return Promise.resolve({
        queryVersion: 1,
        requestSnapshots: false,
        projectFilter: false,
        localRefresh: true,
        sources: [],
      });
    if (command === "get_usage_overview")
      return Promise.resolve({
        ...overview,
        appliedQuery: args.query,
        queryFingerprint: "query",
        snapshotVersion: "old",
        options: { toolIds: ["claude", "codex"], modelIds: [], sourceIds: [] },
      });
    if (command === "refresh_local_usage") return Promise.resolve({});
    return normal(command, args);
  });
  const timers = vi.spyOn(window, "setInterval");
  try {
    render(<Page />);
    const menu = await screen.findByRole("combobox", { name: "工具筛选" });
    await waitFor(() => expect(menu).toBeEnabled());
    await userEvent.click(menu);
    const claude = await screen.findByRole("option", { name: "Claude Code" });
    fireEvent.click(claude);
    await waitFor(() =>
      expect(claude).toHaveAttribute("aria-selected", "true"),
    );
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.getAllByText("1.2K").length).toBeGreaterThan(0),
    );

    let release!: (value: unknown) => void;
    mocks.invoke.mockImplementation((command: string, args: any) =>
      command === "get_usage_overview"
        ? new Promise((resolve) => {
            release = (value) =>
              resolve({
                ...(value as object),
                appliedQuery: args.query,
              });
          })
        : command === "refresh_local_usage"
          ? Promise.resolve({})
          : normal(command, args),
    );
    const tick = timers.mock.calls.find(
      (call) => call[1] === 30_000,
    )![0] as () => void;
    tick();
    await waitFor(() => expect(release).toBeTypeOf("function"));
    expect(screen.getAllByText("1.2K")[0]).toBeVisible();
    expect(
      screen.getByRole("combobox", { name: "工具筛选" }),
    ).toHaveTextContent("Claude Code");
    expect(screen.queryByText(/正在更新筛选结果/)).toBeNull();

    await act(async () =>
      release({
        ...overview,
        totals: { ...totals, totalTokens: 7200 },
        queryFingerprint: "query",
        snapshotVersion: "new",
      }),
    );
    await waitFor(() => expect(screen.getAllByText("7.2K")[0]).toBeVisible());
    expect(
      screen.getByRole("combobox", { name: "工具筛选" }),
    ).toHaveTextContent("Claude Code");
    expect(screen.queryByText(/正在更新筛选结果/)).toBeNull();
  } finally {
    timers.mockRestore();
  }
});

it("publishes local statistics even when the parallel account refresh fails", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  let synced = false;
  let failAccount!: (reason: Error) => void;
  let fail = false;
  mocks.invoke.mockImplementation((command: string, args: any) => {
    if (command === "get_usage_capabilities")
      return Promise.resolve({
        queryVersion: 1,
        localRefresh: true,
        sources: [],
      });
    if (command === "get_usage_overview")
      return Promise.resolve({
        ...overview,
        totals: { ...totals, totalTokens: synced ? 2400 : 1200 },
        appliedQuery: args.query,
        queryFingerprint: "fixture",
        snapshotVersion: synced ? "new" : "old",
      });
    if (command === "sync_session_usage") {
      synced = true;
      return Promise.resolve({});
    }
    if (command === "ofox_get_spending" && fail)
      return new Promise((_, reject) => {
        failAccount = reject;
      });
    return normal(command, args);
  });
  render(<Page />);
  await screen.findAllByText("1.2K");
  mocks.invoke.mockClear();
  fail = true;
  fireEvent.click(screen.getByText("refresh-page"));
  // A slow account endpoint must not delay local publication either.
  await screen.findAllByText("2.4K");
  await act(async () => failAccount(new Error("account endpoint offline")));
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "刷新本机数据" }),
    ).toHaveAttribute("title", zh.usagePage.refreshFailed),
  );
  expect(
    mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_usage_overview",
    ),
  ).toHaveLength(1);
});

describe("the Ofox assistant's usage", () => {
  const withTotals = (totals: object | Promise<never>) => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
      command === "assistant_usage_summary"
        ? Promise.resolve(totals)
        : normal(command, ...args),
    );
  };
  const summaryReads = () =>
    mocks.invoke.mock.calls.filter(
      ([name]) => name === "assistant_usage_summary",
    ).length;

  it("shows every conversation's tokens, cost and search charges between the balance and the local history", async () => {
    withTotals({
      inputTokens: 12_000,
      outputTokens: 3_400,
      estimatedCostUsd: "1.25",
      searchCount: 3,
      searchCostUsd: "0.042",
      usageCoverage: "complete",
    });
    render(<Page />);
    const card = await screen.findByRole("region", { name: "Ofox 助手" });
    expect(await within(card).findByText("12K")).toBeVisible();
    expect(within(card).getByText("3.4K")).toBeVisible();
    expect(within(card).getByText("≈$1.25")).toBeVisible();
    expect(within(card).getByText("3")).toBeVisible();
    expect(within(card).getByText("≈$0.042")).toBeVisible();
    expect(card).toHaveTextContent("包含回收站中的对话。");
    const balance = screen.getByRole("region", { name: "Ofox 余额" });
    const history = screen.getByText("本机历史");
    expect(
      balance.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      card.compareDocumentPosition(history) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("never shows an incomplete cost as a sum or as zero", async () => {
    withTotals({
      inputTokens: 800,
      outputTokens: 0,
      estimatedCostUsd: null,
      searchCount: 0,
      searchCostUsd: null,
      usageCoverage: "incomplete",
    });
    render(<Page />);
    const card = await screen.findByRole("region", { name: "Ofox 助手" });
    expect(await within(card).findByText("成本无法确定")).toBeVisible();
    expect(card).not.toHaveTextContent("$");
  });

  it("is left out, and not read, while no account is signed in", async () => {
    render(<Page value={{ ...account, user: null }} />);
    await screen.findAllByText("1.2K");
    expect(screen.queryByRole("region", { name: "Ofox 助手" })).toBeNull();
    expect(summaryReads()).toBe(0);
  });

  it("says quietly when the totals can't be read", async () => {
    withTotals(Promise.reject("assistant_storage_unavailable"));
    render(<Page />);
    const card = await screen.findByRole("region", { name: "Ofox 助手" });
    expect(
      await within(card).findByText("暂时无法读取助手用量，请刷新后重试。"),
    ).toBeVisible();
    expect(within(card).queryByRole("alert")).toBeNull();
    expect(card).not.toHaveTextContent("包含回收站");
  });

  it("never shows one account's totals for another", async () => {
    const normal = mocks.invoke.getMockImplementation()!;
    let releaseA!: (totals: object) => void;
    mocks.invoke.mockImplementation((command: string, ...args: unknown[]) =>
      command === "assistant_usage_summary" && !releaseA
        ? new Promise((resolve) => {
            releaseA = resolve;
          })
        : normal(command, ...args),
    );
    const view = render(<Page />);
    await waitFor(() => expect(releaseA).toBeTypeOf("function"));
    const b = {
      ...account,
      user: { ...user, org_id: "b", email: "b@example.test" },
    };
    view.rerender(<Page value={b} />);
    await waitFor(() => expect(summaryReads()).toBe(2));
    await act(async () =>
      releaseA({ ...assistantTotals, inputTokens: 987_000 }),
    );
    const card = screen.getByRole("region", { name: "Ofox 助手" });
    expect(card).not.toHaveTextContent("987K");
  });

  it("reads the totals again each time the overview is shown, and on a manual refresh", async () => {
    render(<Page />);
    await screen.findByRole("region", { name: "Ofox 助手" });
    await waitFor(() => expect(summaryReads()).toBe(1));
    fireEvent.click(screen.getByText("hide-page"));
    fireEvent.click(screen.getByText("show-page"));
    await waitFor(() => expect(summaryReads()).toBe(2));
    fireEvent.click(screen.getByText("refresh-page"));
    await waitFor(() => expect(summaryReads()).toBe(3));
  });
});

describe("usage sub-pages in the sidebar of a wide window", () => {
  beforeEach(() => {
    window.innerWidth = 1512;
  });
  afterEach(() => {
    window.innerWidth = 1024;
  });
  const capable = (more: Record<string, unknown>) => {
    const normal = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (command: string, args: any) =>
      command === "get_usage_capabilities"
        ? { queryVersion: 1, sources: [], ...more }
        : normal(command, args),
    );
  };
  const subPages = () =>
    within(screen.getByRole("tablist", { name: "usage sub-pages" }))
      .getAllByRole("tab")
      .map((tab) => tab.textContent);

  it("publishes 概览 / 明细 / 会话分析 when supported", async () => {
    capable({ requestSnapshots: true, sessionAnalytics: true });
    render(<Page sidebar />);
    await waitFor(() =>
      expect(subPages()).toEqual(["概览", "明细", "会话分析"]),
    );
    expect(screen.getByRole("tab", { name: "明细" })).toHaveAttribute(
      "aria-controls",
      "usage-requests-panel",
    );
  });

  it("omits 明细 when requests are unsupported", async () => {
    capable({ requestSnapshots: false, sessionAnalytics: true });
    render(<Page sidebar />);
    await waitFor(() => expect(subPages()).toEqual(["概览", "会话分析"]));
  });

  it("titles the page by its sub-page, with the refresh interval and refresh in the title row", async () => {
    capable({ requestSnapshots: true, sessionAnalytics: true });
    render(<Page sidebar />);
    const header = await waitFor(() =>
      document.querySelector<HTMLElement>("[data-page-header]")!,
    );
    expect(
      within(header).getByRole("heading", {
        level: 1,
        name: zh.pages.usage.overview.title,
      }),
    ).toBeVisible();
    expect(
      within(header).getByRole("combobox", { name: "刷新周期" }),
    ).toBeVisible();
    expect(
      within(header).getByRole("button", { name: "刷新本机数据" }),
    ).toBeVisible();
    await waitFor(() => expect(subPages()).toContain("会话分析"));
    await userEvent.click(screen.getByRole("tab", { name: "会话分析" }));
    expect(
      within(header).getByRole("heading", {
        level: 1,
        name: zh.pages.usage.sessions.title,
      }),
    ).toBeVisible();
  });

  it("follows a located session into 会话分析 in the sidebar", async () => {
    capable({ requestSnapshots: true, sessionAnalytics: true });
    function Locate() {
      const shell = useShell();
      return (
        <button onClick={() => shell.locateUsage("codex:abc")}>locate</button>
      );
    }
    render(
      <ShellProvider openSettings={() => undefined}>
        <Refresh />
        <Locate />
        <UsagePage account={account} boundTools={["claude"]} />
        <PageSubnav page="usage" />
      </ShellProvider>,
    );
    await waitFor(() => expect(subPages()).toContain("会话分析"));
    fireEvent.click(screen.getByText("locate"));
    await waitFor(() =>
      expect(screen.getByRole("tab", { name: "会话分析" })).toHaveAttribute(
        "aria-selected",
        "true",
      ),
    );
  });
});

it("shows an overview placeholder immediately and replaces it with ready data", async () => {
  const normal = mocks.invoke.getMockImplementation()!;
  let release!: (value: unknown) => void;
  mocks.invoke.mockImplementation((command: string, args: any) =>
    command === "get_usage_overview" && !release
      ? new Promise((resolve) => {
          release = resolve;
        })
      : normal(command, args),
  );
  render(<Page />);
  expect(
    screen.getByRole("status", { name: zh.pages.usage.loading }),
  ).toBeVisible();
  expect(screen.queryByTestId("fox-bar")).toBeNull();
  await waitFor(() => expect(release).toBeTypeOf("function"));
  await act(async () => release(await normal("get_usage_overview", {})));
  await screen.findAllByText("1.2K");
  expect(
    screen.queryByRole("status", { name: zh.pages.usage.loading }),
  ).toBeNull();
});

it.each([true, false])(
  "rolls today's query over without collection or a manual refresh (query backend: %s)",
  async (modern) => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 9, 21, 23, 59, 59));
    try {
      localStorage.setItem("ofox.usageRefreshSeconds", "0");
      localStorage.setItem("ofox.usagePeriod", "today");
      const normal = mocks.invoke.getMockImplementation()!;
      mocks.invoke.mockImplementation(async (command: string, args: any) => {
        if (command === "get_usage_capabilities")
          return modern ? { queryVersion: 1, sources: [] } : {};
        if (command === "get_usage_overview")
          return {
            ...overview,
            appliedQuery: args.query,
            queryFingerprint: "calendar-query",
            snapshotVersion: "calendar-snapshot",
          };
        return normal(command, args);
      });
      render(<Page />);
      await waitFor(() =>
        expect(
          mocks.invoke.mock.calls.some(
            ([name]) => name === "get_usage_overview",
          ),
        ).toBe(true),
      );
      const before = mocks.invoke.mock.calls.filter(
        ([name]) => name === "get_usage_overview",
      ).length;
      vi.setSystemTime(new Date(2026, 9, 22, 0, 0, 1));
      fireEvent.focus(window);
      if (modern) {
        await waitFor(() =>
          expect(mocks.invoke).toHaveBeenCalledWith(
            "get_usage_overview",
            expect.objectContaining({
              query: expect.objectContaining({
                startMs: new Date(2026, 9, 22).getTime(),
                endMs: Date.now(),
              }),
            }),
          ),
        );
      } else {
        await waitFor(() =>
          expect(
            mocks.invoke.mock.calls.filter(
              ([name]) => name === "get_usage_overview",
            ).length,
          ).toBeGreaterThan(before),
        );
        const since = mocks.invoke.mock.calls
          .slice(
            mocks.invoke.mock.calls.findIndex(
              ([name]) => name === "get_usage_overview",
            ) + 1,
          )
          .map(([name]) => name);
        expect(since).not.toContain("sync_session_usage");
      }
    } finally {
      vi.useRealTimers();
    }
  },
);

it("retries a legacy new-day read after hiding the page discards its reply", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 9, 21, 23, 59, 59));
  try {
    localStorage.setItem("ofox.usageRefreshSeconds", "0");
    localStorage.setItem("ofox.usagePeriod", "today");
    const normal = mocks.invoke.getMockImplementation()!;
    let reads = 0;
    let finish!: (value: UsageOverview) => void;
    mocks.invoke.mockImplementation(async (command: string, args: any) => {
      if (command === "get_usage_capabilities") return {};
      if (command === "get_usage_overview") {
        reads++;
        if (reads === 2)
          return new Promise<UsageOverview>((resolve) => {
            finish = resolve;
          });
        return {
          ...overview,
          totals: { ...totals, totalTokens: reads === 1 ? 1200 : 7200 },
        };
      }
      return normal(command, args);
    });
    render(<Page />);
    await screen.findAllByText("1.2K");
    vi.setSystemTime(new Date(2026, 9, 22, 0, 0, 1));
    fireEvent.focus(window);
    await waitFor(() => expect(reads).toBe(2));
    fireEvent.click(screen.getByText("hide-page"));
    await act(async () =>
      finish({ ...overview, totals: { ...totals, totalTokens: 5000 } }),
    );
    fireEvent.click(screen.getByText("show-page"));
    await waitFor(() => expect(reads).toBe(3));
    expect(await screen.findAllByText("7.2K")).not.toHaveLength(0);
  } finally {
    vi.useRealTimers();
  }
});
