import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import { http, HttpResponse } from "msw";
import i18n from "i18next";
import zh from "@/i18n/locales/zh.json";
import AddToolsDialog from "@/components/console/AddToolsDialog";
import { bindTools, unbindTool, readBoundTools } from "@/lib/bindTools";
import { TOOL_ORDER } from "@/config/toolMeta";
import { server } from "../msw/server";
import type { ToolInstallationInfo } from "@/lib/api/toolUpdates";
import * as tauri from "@tauri-apps/api/core";
import { useState } from "react";
import { toast } from "sonner";
import {
  getInstallInventory,
  invalidateInstallInventorySnapshot,
} from "@/lib/api/installCatalog";

const installer = vi.hoisted(() => ({
  install: vi.fn(),
  onDone: null as ((toolId: string, code: number) => void) | null,
}));

vi.mock("@/lib/bindTools", () => ({
  bindTools: vi.fn(),
  unbindTool: vi.fn(),
  readBoundTools: vi.fn(),
}));
vi.mock("@/hooks/useToolInstall", () => ({
  useToolInstall: (onDone: (toolId: string, code: number) => void) => {
    installer.onDone = onDone;
    return {
      installing: new Set(),
      install: installer.install,
      error: null,
      progress: {},
    };
  },
}));
vi.mock("@/hooks/useToolInstallCapabilities", () => ({
  useToolInstallCapabilities: () => [
    "claude",
    "grok",
    "mcode",
    "kimi",
    "omp",
    "copilot",
  ],
}));

beforeAll(() => i18n.addResourceBundle("zh", "translation", zh, true, true));
beforeEach(() => vi.mocked(bindTools).mockReset());
afterEach(() => {
  vi.restoreAllMocks();
  invalidateInstallInventorySnapshot();
});

function scan(overrides: Record<string, Partial<ToolInstallationInfo>>) {
  server.use(
    http.post(
      /http:\/\/tauri\.local\/(get_tool_versions|discover_tool_picker)$/,
      () =>
        HttpResponse.json(
          TOOL_ORDER.map((name) => ({
            name,
            version: null,
            error: null,
            installationStatus: "notInstalled",
            ...overrides[name],
          })),
        ),
    ),
  );
}

function selectTab(name: RegExp) {
  const tab = screen.getByRole("tab", { name });
  fireEvent.mouseDown(tab, { button: 0, ctrlKey: false });
}

describe("AddToolsDialog binding lifecycle", () => {
  it("shows bound tools while the first version scan is still pending", async () => {
    const invoke = vi
      .spyOn(tauri, "invoke")
      .mockReturnValue(new Promise(() => {}));
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    selectTab(/^已绑定/);
    expect(screen.getByText("WorkBuddy")).toBeVisible();
  });

  it("shows a discovered tool before the slow scan ends and respects a clear selection", async () => {
    const claude: ToolInstallationInfo = {
      name: "claude",
      version: "1",
      error: null,
    };
    const codex: ToolInstallationInfo = {
      name: "codex",
      version: "1",
      error: null,
    };
    let finish!: (rows: ToolInstallationInfo[]) => void;
    let publish!: (row: ToolInstallationInfo) => void;
    vi.spyOn(tauri, "invoke").mockImplementation((_command, args) => {
      publish = (
        args as { progress: { onmessage: (row: ToolInstallationInfo) => void } }
      ).progress.onmessage;
      return new Promise((resolve) => {
        finish = resolve;
      });
    });
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    act(() => publish(claude));
    expect(screen.getByRole("checkbox", { name: "Claude Code" })).toBeChecked();
    expect(screen.getByRole("button", { name: "确认（1）" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));
    await act(async () => finish([claude, codex]));
    expect(screen.getByRole("checkbox", { name: "Codex" })).not.toBeChecked();
    expect(screen.getByRole("button", { name: "确认（0）" })).toBeDisabled();
  });

  it("opens again from the completed discovery instead of scanning twice", async () => {
    const invoke = vi
      .spyOn(tauri, "invoke")
      .mockResolvedValue([{ name: "claude", version: "1", error: null }]);
    const props = {
      alreadyBound: [],
      onBindingsChanged: vi.fn(),
      onOpenChange: vi.fn(),
    };
    const view = render(<AddToolsDialog open {...props} />);
    expect(
      await screen.findByRole("checkbox", { name: "Claude Code" }),
    ).toBeChecked();
    view.rerender(<AddToolsDialog open={false} {...props} />);
    view.rerender(<AddToolsDialog open {...props} />);
    expect(screen.getByRole("checkbox", { name: "Claude Code" })).toBeChecked();
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("reuses binding evidence from the installation inventory for desktop-only Codex", async () => {
    server.use(
      http.post("http://tauri.local/get_install_catalog_inventory", () =>
        HttpResponse.json(
          TOOL_ORDER.map((toolId) => ({
            toolId,
            status: "notInstalled",
            ...(toolId === "codex"
              ? {
                  bindingProbe: {
                    status: "installed",
                    version: "1",
                    error: null,
                  },
                }
              : {}),
          })),
        ),
      ),
    );
    await getInstallInventory();
    const invoke = vi.spyOn(tauri, "invoke");
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    expect(screen.getByRole("checkbox", { name: "Codex" })).toBeChecked();
    expect(invoke).not.toHaveBeenCalledWith(
      "discover_tool_picker",
      expect.anything(),
    );
  });

  it("confirms a batch unbind and keeps failed tools selected for retry", async () => {
    scan({
      claude: { installationStatus: "installed", version: "1.0" },
      codex: { installationStatus: "installed", version: "1.0" },
    });
    vi.mocked(unbindTool)
      .mockResolvedValueOnce(null)
      .mockRejectedValueOnce(new Error("restore failed"));
    vi.mocked(readBoundTools).mockReturnValue(["codex"]);
    function Parent() {
      const [bound, setBound] = useState(["claude", "codex"]);
      return (
        <AddToolsDialog
          open
          alreadyBound={bound}
          onBindingsChanged={setBound}
          onOpenChange={vi.fn()}
        />
      );
    }
    render(<Parent />);
    selectTab(/^已绑定/);
    fireEvent.click(
      await screen.findByRole("checkbox", { name: "Claude Code" }),
    );
    fireEvent.click(screen.getByRole("checkbox", { name: "Codex" }));
    fireEvent.click(screen.getByRole("button", { name: "解除绑定（2）" }));
    expect(unbindTool).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "确认解除绑定" }));
    await waitFor(() => expect(unbindTool).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(
        screen.queryByRole("checkbox", { name: "Claude Code" }),
      ).not.toBeInTheDocument(),
    );
    expect(screen.getByRole("checkbox", { name: "Codex" })).toBeChecked();
    expect(screen.getByRole("button", { name: "解除绑定（1）" })).toBeEnabled();
  });

  it("explains a Claude Desktop ownership conflict without displaying the internal code", async () => {
    scan({ "claude-desktop": { installationStatus: "installed" } });
    vi.mocked(unbindTool).mockRejectedValue(
      "claude_desktop_credential_unverified",
    );
    const errorToast = vi.spyOn(toast, "error").mockImplementation(() => "");
    render(
      <AddToolsDialog
        open
        alreadyBound={["claude-desktop"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    selectTab(/^已绑定/);
    fireEvent.click(
      await screen.findByRole("checkbox", { name: "Claude Desktop" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "解除绑定（1）" }));
    fireEvent.click(screen.getByRole("button", { name: "确认解除绑定" }));
    await waitFor(() =>
      expect(errorToast).toHaveBeenCalledWith(
        expect.stringContaining(
          "无法确认 Claude Desktop 的网关配置仍由 Ofox 管理",
        ),
      ),
    );
    expect(errorToast.mock.calls.flat().join()).not.toContain(
      "claude_desktop_credential_unverified",
    );
  });

  it("clears and restores the batch selection without submitting bound or unavailable tools", async () => {
    scan({
      claude: { installationStatus: "installed", version: "1.0" },
      codex: { installationStatus: "installed", version: "1.0" },
      workbuddy: { installationStatus: "installed", version: "5.0" },
      gemini: { installationStatus: "unknown", error: "shell unavailable" },
    });
    vi.mocked(bindTools).mockResolvedValue(["workbuddy", "claude", "codex"]);
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    const clear = await screen.findByRole("button", { name: "取消全选" });
    await waitFor(() => expect(clear).toBeEnabled());
    fireEvent.click(clear);
    expect(screen.getByRole("button", { name: "确认（0）" })).toBeDisabled();

    fireEvent.change(screen.getByRole("searchbox", { name: "搜索工具" }), {
      target: { value: "codex" },
    });
    expect(
      screen.queryByRole("checkbox", { name: "Claude Code" }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "全选结果" }));
    expect(screen.getByRole("checkbox", { name: "Codex" })).toBeChecked();
    expect(screen.getByRole("button", { name: "确认（1）" })).toBeEnabled();
    fireEvent.change(screen.getByRole("searchbox", { name: "搜索工具" }), {
      target: { value: "" },
    });
    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    fireEvent.click(screen.getByRole("button", { name: "确认（2）" }));
    await waitFor(() =>
      expect(bindTools).toHaveBeenCalledWith(["claude", "codex"]),
    );
  });

  it("moves a confirmed missing OpenClaw to other tools and excludes it from batch unbind", async () => {
    let finish!: (rows: ToolInstallationInfo[]) => void;
    vi.spyOn(tauri, "invoke").mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const manage = vi.fn();
    const close = vi.fn();
    render(
      <AddToolsDialog
        open
        alreadyBound={["openclaw", "hermes"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={close}
        onManageBound={manage}
      />,
    );
    selectTab(/^已绑定/);
    fireEvent.click(screen.getByRole("checkbox", { name: "OpenClaw" }));
    fireEvent.click(screen.getByRole("button", { name: "解除绑定（1）" }));
    expect(screen.getByRole("button", { name: "确认解除绑定" })).toBeVisible();
    await act(async () =>
      finish([
        {
          name: "openclaw",
          installationStatus: "notInstalled",
          version: null,
          error: null,
        },
        {
          name: "hermes",
          installationStatus: "installed",
          version: "1.0",
          error: null,
        },
      ]),
    );
    expect(
      screen.queryByRole("button", { name: "确认解除绑定" }),
    ).not.toBeInTheDocument();
    const boundTab = screen.getByRole("tab", { name: /^已绑定\s*1$/ });
    await waitFor(() => expect(boundTab).toHaveFocus());
    expect(screen.getByRole("checkbox", { name: "Hermes" })).toBeVisible();
    expect(screen.queryByText("OpenClaw")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "解除绑定（0）" }),
    ).toBeDisabled();

    selectTab(/^其他工具/);
    const row = screen.getByText("OpenClaw").closest("li")!;
    expect(within(row).getByText("未安装")).toBeVisible();
    expect(within(row).queryByRole("checkbox")).not.toBeInTheDocument();
    fireEvent.click(within(row).getByRole("button", { name: "在主页配置" }));
    expect(manage).toHaveBeenCalledWith("openclaw");
    expect(close).toHaveBeenCalledWith(false);
    expect(bindTools).not.toHaveBeenCalled();
  });

  it("selects the newly installed CLI without reselecting another tool", async () => {
    const codex = { installationStatus: "installed" as const, version: "1.0" };
    scan({ codex });
    vi.mocked(bindTools).mockResolvedValue(["omp"]);
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    const initial = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(initial).toBeEnabled());
    fireEvent.click(screen.getByRole("checkbox", { name: "Codex" }));
    selectTab(/^其他工具/);
    const row = screen.getByText("Oh My Pi").closest("li") as HTMLElement;
    await waitFor(() =>
      expect(within(row).getByRole("button", { name: "安装" })).toBeEnabled(),
    );
    fireEvent.click(within(row).getByRole("button", { name: "安装" }));
    expect(installer.install).toHaveBeenCalledWith("omp");
    scan({ codex, omp: { installationStatus: "installed", version: "2.0" } });
    act(() => installer.onDone?.("omp", 0));
    const viewAvailable = await screen.findByRole("button", {
      name: "查看可绑定工具",
    });
    expect(screen.getByRole("status")).toHaveTextContent(
      "已安装并勾选 Oh My Pi",
    );
    fireEvent.click(viewAvailable);
    expect(screen.getByRole("checkbox", { name: "Oh My Pi" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Codex" })).not.toBeChecked();

    const confirm = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(confirm).toBeEnabled());
    fireEvent.click(confirm);
    await waitFor(() => expect(bindTools).toHaveBeenCalledWith(["omp"]));
  });

  it("submits only newly selected tools and returns the merged retained list", async () => {
    scan({ claude: { installationStatus: "installed", version: "1.0" } });
    vi.mocked(bindTools).mockResolvedValue(["workbuddy", "claude"]);
    const added = vi.fn();
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={added}
        onOpenChange={vi.fn()}
      />,
    );
    const confirm = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(confirm).toBeEnabled());
    fireEvent.click(confirm);
    await waitFor(() => expect(bindTools).toHaveBeenCalledWith(["claude"]));
    expect(added).toHaveBeenCalledWith(["workbuddy", "claude"]);
  });

  it("keeps the dialog open when only unrelated previous bindings are retained", async () => {
    scan({ claude: { installationStatus: "installed", version: "1.0" } });
    vi.mocked(bindTools).mockResolvedValue(["workbuddy"]);
    const close = vi.fn();
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={close}
      />,
    );
    const confirm = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(confirm).toBeEnabled());
    fireEvent.click(confirm);
    await waitFor(() => expect(bindTools).toHaveBeenCalledWith(["claude"]));
    await waitFor(() => expect(confirm).toBeEnabled());
    expect(close).not.toHaveBeenCalledWith(false);
  });

  it("preserves successful additions without closing after a partial failure", async () => {
    scan({
      claude: { installationStatus: "installed", version: "1.0" },
      codex: { installationStatus: "installed", version: "1.0" },
    });
    vi.mocked(bindTools).mockResolvedValue(["workbuddy", "claude"]);
    const added = vi.fn();
    const close = vi.fn();
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={added}
        onOpenChange={close}
      />,
    );
    const confirm = await screen.findByRole("button", { name: "确认（2）" });
    await waitFor(() => expect(confirm).toBeEnabled());
    fireEvent.click(confirm);
    await waitFor(() =>
      expect(added).toHaveBeenCalledWith(["workbuddy", "claude"]),
    );
    expect(close).not.toHaveBeenCalledWith(false);
  });

  it("retains the user's deselection when successful additions update parent state", async () => {
    scan({
      claude: { installationStatus: "installed", version: "1.0" },
      codex: { installationStatus: "installed", version: "1.0" },
      gemini: { installationStatus: "installed", version: "1.0" },
    });
    vi.mocked(bindTools).mockResolvedValue(["workbuddy", "claude"]);
    function Parent() {
      const [bound, setBound] = useState(["workbuddy"]);
      return (
        <AddToolsDialog
          open
          alreadyBound={bound}
          onBindingsChanged={setBound}
          onOpenChange={vi.fn()}
        />
      );
    }
    render(<Parent />);
    const first = await screen.findByRole("button", { name: "确认（3）" });
    await waitFor(() => expect(first).toBeEnabled());
    fireEvent.click(screen.getByRole("checkbox", { name: "Gemini" }));
    fireEvent.click(screen.getByRole("button", { name: "确认（2）" }));
    await waitFor(() =>
      expect(
        screen.queryByRole("checkbox", { name: "Claude Code" }),
      ).not.toBeInTheDocument(),
    );
    const retry = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(retry).toBeEnabled());
    fireEvent.click(retry);
    await waitFor(() => expect(bindTools).toHaveBeenCalledTimes(2));
    expect(vi.mocked(bindTools).mock.calls[1][0]).toEqual(["codex"]);
  });

  it("does not navigate or dismiss while a binding is still pending", async () => {
    scan({ claude: { installationStatus: "installed", version: "1.0" } });
    let finish!: (tools: string[]) => void;
    vi.mocked(bindTools).mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const manage = vi.fn();
    const close = vi.fn();
    render(
      <AddToolsDialog
        open
        alreadyBound={["workbuddy"]}
        onBindingsChanged={vi.fn()}
        onOpenChange={close}
        onManageBound={manage}
      />,
    );
    const confirm = await screen.findByRole("button", { name: "确认（1）" });
    await waitFor(() => expect(confirm).toBeEnabled());
    fireEvent.click(confirm);
    selectTab(/^其他工具/);
    expect(screen.getByRole("button", { name: "在主页配置" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "在主页配置" }));
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(manage).not.toHaveBeenCalled();
    expect(close).not.toHaveBeenCalledWith(false);
    await act(async () => finish(["workbuddy"]));
  });

  it("does not label an uncertain scan as uninstalled or offer installation", async () => {
    scan({
      codex: { installationStatus: "unknown", error: "shell unavailable" },
    });
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    selectTab(/^其他工具/);
    await screen.findByText("检测失败");
    const row = screen.getByText("Codex").closest("li") as HTMLElement;
    expect(within(row).getByRole("button", { name: "重新检测" })).toBeVisible();
    expect(
      within(row).queryByRole("button", { name: "安装" }),
    ).not.toBeInTheDocument();
    expect(within(row).queryByText("未安装")).not.toBeInTheDocument();
  });

  it("keeps a new install selected while another tool is being re-detected", async () => {
    const missingOmp: ToolInstallationInfo = {
      name: "omp",
      version: null,
      error: null,
      installationStatus: "notInstalled",
    };
    const unknownCodex: ToolInstallationInfo = {
      name: "codex",
      version: null,
      error: null,
      installationStatus: "unknown",
    };
    let finishRetry!: (rows: ToolInstallationInfo[]) => void;
    const invoke = vi
      .spyOn(tauri, "invoke")
      .mockResolvedValueOnce([missingOmp, unknownCodex])
      .mockReturnValueOnce(
        new Promise((resolve) => {
          finishRetry = resolve;
        }),
      )
      .mockResolvedValueOnce([
        { ...missingOmp, version: "2.0", installationStatus: "installed" },
      ]);
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    selectTab(/^其他工具/);
    const codex = (await screen.findByText("Codex")).closest("li")!;
    fireEvent.click(within(codex).getByRole("button", { name: "重新检测" }));
    act(() => installer.onDone?.("omp", 0));
    await act(async () => finishRetry([missingOmp, unknownCodex]));
    expect(invoke).toHaveBeenNthCalledWith(
      2,
      "get_tool_versions",
      expect.objectContaining({ tools: ["codex"] }),
    );
    selectTab(/^可绑定/);
    expect(
      await screen.findByRole("checkbox", { name: "Oh My Pi" }),
    ).toBeChecked();
    expect(screen.getByRole("button", { name: "确认（1）" })).toBeEnabled();
  });

  it("uses upstream instructions when this host cannot install a missing CLI", async () => {
    scan({});
    render(
      <AddToolsDialog
        open
        alreadyBound={[]}
        onBindingsChanged={vi.fn()}
        onOpenChange={vi.fn()}
      />,
    );
    await screen.findByText("暂无可绑定的工具");
    selectTab(/^其他工具/);
    const row = screen.getByText("Codex").closest("li") as HTMLElement;
    expect(within(row).getByRole("button", { name: "安装说明" })).toBeVisible();
    expect(
      within(row).queryByRole("button", { name: "安装" }),
    ).not.toBeInTheDocument();
  });

  it("ignores a late scan from a previous opening instead of reselecting a cancelled tool", async () => {
    const current = TOOL_ORDER.map((name): ToolInstallationInfo => ({
      name,
      version: ["claude", "codex"].includes(name) ? "1.0" : null,
      error: null,
      installationStatus: ["claude", "codex"].includes(name)
        ? "installed"
        : "notInstalled",
    }));
    let finishFirst!: (tools: ToolInstallationInfo[]) => void;
    const firstScan = new Promise<ToolInstallationInfo[]>((resolve) => {
      finishFirst = resolve;
    });
    const invoke = vi
      .spyOn(tauri, "invoke")
      .mockReturnValueOnce(firstScan)
      .mockResolvedValueOnce(current);
    const props = {
      alreadyBound: [] as string[],
      onBindingsChanged: vi.fn(),
      onOpenChange: vi.fn(),
    };
    const view = render(<AddToolsDialog open {...props} />);
    await waitFor(() => expect(invoke).toHaveBeenCalledOnce());
    view.rerender(<AddToolsDialog open={false} {...props} />);
    view.rerender(<AddToolsDialog open {...props} />);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "确认（2）" })).toBeEnabled(),
    );
    fireEvent.click(screen.getByRole("checkbox", { name: "Codex" }));
    await act(async () => finishFirst(current));
    expect(screen.getByRole("button", { name: "确认（1）" })).toBeEnabled();
    vi.mocked(bindTools).mockResolvedValue(["claude"]);
    fireEvent.click(screen.getByRole("button", { name: "确认（1）" }));
    await waitFor(() => expect(bindTools).toHaveBeenCalledWith(["claude"]));
  });
});
