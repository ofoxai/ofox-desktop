export const TOOL_META: Record<
  string,
  {
    abbr: string;
    label: string;
    color: string;
    /** Official upstream project page shown from discovery and management UI. */
    projectUrl: string;
    projectLinkLabel: "GitHub" | "官网";
    /** Official download page for desktop-only tools without an installer. */
    downloadUrl?: string;
    /**
     * 主页"打开"按钮启动的 CLI 命令。留空表示该工具不支持一键打开
     * （例如 hermes 是 dashboard 服务而不是交互式 CLI，openclaw 走
     * gateway，不需要在终端里跑）。
     */
    cliBin?: string;
    launchKind?: "cli" | "desktopApp";
  }
> = {
  claude: {
    abbr: "CC",
    label: "Claude Code",
    color: "bg-orange-700",
    projectUrl: "https://github.com/anthropics/claude-code",
    projectLinkLabel: "GitHub",
    cliBin: "claude",
  },
  codex: {
    abbr: "Cx",
    label: "Codex",
    color: "bg-neutral-800",
    projectUrl: "https://github.com/openai/codex",
    projectLinkLabel: "GitHub",
    cliBin: "codex",
  },
  chatgpt: {
    abbr: "GP",
    label: "ChatGPT",
    color: "bg-emerald-700",
    projectUrl: "https://chatgpt.com/download/",
    projectLinkLabel: "官网",
    downloadUrl: "https://chatgpt.com/download/",
    launchKind: "desktopApp",
  },
  opencode: {
    abbr: "OC",
    label: "OpenCode",
    color: "bg-emerald-500",
    projectUrl: "https://github.com/anomalyco/opencode",
    projectLinkLabel: "GitHub",
    cliBin: "opencode",
  },
  gemini: {
    abbr: "Ge",
    label: "Gemini",
    color: "bg-blue-500",
    projectUrl: "https://github.com/google-gemini/gemini-cli",
    projectLinkLabel: "GitHub",
    cliBin: "gemini",
  },
  openclaw: {
    abbr: "OCl",
    label: "OpenClaw",
    color: "bg-amber-600",
    projectUrl: "https://github.com/openclaw/openclaw",
    projectLinkLabel: "GitHub",
  },
  hermes: {
    abbr: "He",
    label: "Hermes",
    color: "bg-violet-600",
    projectUrl: "https://github.com/NousResearch/hermes-agent",
    projectLinkLabel: "GitHub",
  },
  dsh: {
    abbr: "DS",
    label: "DeepSeek Harness",
    color: "bg-blue-600",
    projectUrl: "https://github.com/deepseek-ai/deepseek-harness",
    projectLinkLabel: "GitHub",
    cliBin: "dsh",
  },
  pi: {
    abbr: "π",
    label: "Pi",
    color: "bg-orange-600",
    projectUrl: "https://github.com/earendil-works/pi",
    projectLinkLabel: "GitHub",
    cliBin: "pi",
  },
  grok: {
    abbr: "Gk",
    label: "Grok Build",
    color: "bg-neutral-800",
    projectUrl:
      "https://docs.grok.com/build/agents-window/help/getting-started/install",
    projectLinkLabel: "官网",
    cliBin: "grok",
  },
  mcode: {
    abbr: "MM",
    label: "MiniMax Code",
    color: "bg-red-600",
    projectUrl: "https://github.com/MiniMax-AI/minimax-code",
    projectLinkLabel: "GitHub",
    cliBin: "mcode",
  },
  kimi: {
    abbr: "Ki",
    label: "Kimi Code",
    color: "bg-blue-600",
    projectUrl: "https://github.com/MoonshotAI/kimi-code",
    projectLinkLabel: "GitHub",
    cliBin: "kimi",
  },
  omp: {
    abbr: "OM",
    label: "Oh My Pi",
    color: "bg-violet-700",
    projectUrl: "https://github.com/can1357/oh-my-pi",
    projectLinkLabel: "GitHub",
    cliBin: "omp",
  },
  copilot: {
    abbr: "CP",
    label: "GitHub Copilot CLI",
    color: "bg-neutral-800",
    projectUrl: "https://docs.github.com/en/copilot/get-started/cli-quickstart",
    projectLinkLabel: "官网",
    cliBin: "copilot",
  },
  "claude-desktop": {
    abbr: "CD",
    label: "Claude Desktop",
    color: "bg-orange-700",
    projectUrl: "https://claude.com/docs/third-party/claude-desktop/gateway",
    projectLinkLabel: "官网",
    downloadUrl: "https://claude.com/download",
    launchKind: "desktopApp",
  },
  agy: {
    abbr: "AG",
    label: "Antigravity CLI",
    color: "bg-blue-700",
    projectUrl: "https://antigravity.google/docs/install?tab=cli",
    projectLinkLabel: "官网",
    cliBin: "agy",
  },
  "antigravity-app": {
    abbr: "AG",
    label: "Antigravity App",
    color: "bg-blue-700",
    projectUrl: "https://antigravity.google/docs/",
    projectLinkLabel: "官网",
    downloadUrl: "https://antigravity.google/download",
    launchKind: "desktopApp",
  },
  workbuddy: {
    abbr: "WB",
    label: "WorkBuddy",
    color: "bg-cyan-600",
    projectUrl: "https://www.workbuddy.cn/work/",
    projectLinkLabel: "官网",
    downloadUrl: "https://www.workbuddy.cn/work/",
    launchKind: "desktopApp",
  },
};

// Single source of truth for which tools the Ofox UI exposes. Aider and Zed
// were dropped from the bind/manage flows because cc-switch can't proxy
// them today — leaving them in the picker would let users "bind" something
// that quietly does nothing. The backend `AppType` enum still includes
// every kind so old DB rows / migrations stay readable.
// OpenClaw / Hermes 都走 ofox 字段级 patch bind（同 OpenCode），不依赖
// proxy，所以包含进 picker。
export const TOOL_ORDER = [
  "claude",
  "codex",
  "chatgpt",
  "opencode",
  "openclaw",
  "hermes",
  "gemini",
  "workbuddy",
  "dsh",
  "pi",
  "grok",
  "mcode",
  "kimi",
  "omp",
  "copilot",
  "claude-desktop",
  "agy",
  "antigravity-app",
];

/** Tool ids in `TOOL_ORDER`, deduplicated; unknown ids keep their order last. */
export function inToolOrder(ids: Iterable<string>): string[] {
  const rank = (id: string) => {
    const index = TOOL_ORDER.indexOf(id);
    return index < 0 ? TOOL_ORDER.length : index;
  };
  return [...new Set(ids)].sort((a, b) => rank(a) - rank(b));
}

export const BOUND_TOOLS_STORAGE_KEY = "ofox-bound-tools";

export const PROXY_SUPPORTED_TOOLS = ["claude", "codex", "gemini"];

// 哪些工具支持从 cc-switch UI 一键安装。当前 6 个都在 scripts/installer/app/
// steps.py 的 TOOL_STEPS 注册表里——保持两边同步即可。Windows / Linux 实现
// 落地后在此处按平台收紧。
/**
 * 「修复」按钮该做什么：能用安装器装的工具就重装；只有下载页的桌面应用打开下载页；
 * 两者都没有时按钮不可用。
 */
export type RepairAction = "install" | "download" | "none";

export function repairActionFor(toolId: string): RepairAction {
  if (INSTALLABLE_TOOLS.includes(toolId)) return "install";
  if (TOOL_META[toolId]?.downloadUrl) return "download";
  return "none";
}

export const INSTALLABLE_TOOLS: readonly string[] = [
  "claude",
  "codex",
  "chatgpt",
  "gemini",
  "opencode",
  "openclaw",
  "hermes",
  "dsh",
  "pi",
  "grok",
  "mcode",
  "kimi",
  "omp",
  "copilot",
];
