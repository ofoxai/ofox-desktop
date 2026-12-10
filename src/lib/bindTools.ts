import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { toast } from "sonner";
import i18n from "@/i18n";
import { BOUND_TOOLS_STORAGE_KEY } from "@/config/toolMeta";
import { settingsApi } from "@/lib/api";
import { manageToolApi } from "@/lib/api/manageTool";
import type { UnbindReport } from "@/lib/api/ofoxBind";
import { launchErrorMessage } from "@/lib/launchErrors";
import {
  fetchOfoxModels,
  filterOfoxModelsForWorkBuddy,
  pickWorkBuddyCuratedModels,
  toWorkBuddyModelSelection,
  type WorkBuddyModelSelection,
} from "@/lib/api/model-fetch";

/**
 * Mirror the bound-tools list into `AppSettings.boundTools` so the Rust
 * background loops (specifically `services::tool_health`) can know which
 * tools to probe without coupling to the frontend's localStorage.
 *
 * Best-effort: failures only log + swallow. The localStorage write is the
 * primary source of truth for the UI; the settings mirror is a hint for
 * the backend, and missing it just means the next health-check round
 * sees an empty list (no probes, no harm).
 *
 * Always emits `ofox-prefs-updated` afterwards so the health-check loop
 * can wake up from a long sleep when the bound set changes.
 */
async function mirrorBoundToolsToSettings(tools: string[]): Promise<void> {
  try {
    await settingsApi.saveBoundTools(tools);
    await emit("ofox-prefs-updated");
  } catch (e) {
    // Swallow — local UI behavior is already correct via localStorage.
    console.warn("[bindTools] mirrorBoundToolsToSettings failed", e);
  }
}

/**
 * 走"ofox 直写"路径 bind 的工具：调 `ofox_bind_tool` —— 后端拿 sk-of-
 * API key（keychain 命中 / 否则调 `/openapi/api-keys` 签发）→ 直接把真
 * Token 写进工具配置文件、baseURL 指 ofox gateway，**绕开** proxy takeover。
 *
 * 6 工具全部走直写：Claude / Codex / Gemini / OpenCode / OpenClaw / Hermes。
 * Gemini 走 `env.GEMINI_API_KEY` + `GOOGLE_GEMINI_BASE_URL`，CLI 支持这条
 * 第三方走法（其 Google OAuth 是另一条独立分支，跟我们无关）。
 *
 * `chatgpt` 也在集合里：ChatGPT App 的 Codex 模式与 codex CLI 共用
 * `~/.codex/config.toml`。后端把两者记为同一份配置的两个绑定方——只绑 ChatGPT
 * 也会配置 `~/.codex`，两个都解绑后才还原。Chat/Work 使用 OpenAI 登录态，不受影响。
 *
 * Keep this in sync with `commands/ofox_auth.rs::ofox_provider_for`.
 */
const OFOX_AUTO_BIND_TOOLS: ReadonlySet<string> = new Set([
  "claude",
  "codex",
  "chatgpt",
  "gemini",
  "opencode",
  "openclaw",
  "hermes",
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
]);

async function selectWorkBuddyDefaults(): Promise<WorkBuddyModelSelection[]> {
  const all = await fetchOfoxModels("openai");
  const compatible = filterOfoxModelsForWorkBuddy(all);
  if (compatible.length === 0) {
    throw new Error("暂无同时支持文本、工具调用和 chat/completions 的模型");
  }
  const existingIds = await manageToolApi
    .getWorkBuddyManagedModels()
    .catch(() => []);
  const existing = existingIds
    .map((id) => compatible.find((model) => model.id === id))
    .filter((model): model is (typeof compatible)[number] => !!model);
  const selected =
    existing.length > 0 ? existing : pickWorkBuddyCuratedModels(compatible);
  return selected.map(toWorkBuddyModelSelection);
}

/**
 * Bind new tools and merge successful additions into the existing bound set.
 *
 * Single source of truth for "what does binding a tool *do*?" — both the
 * Onboarding flow (first-time bind) and the in-Console "+ 添加" dialog
 * (incremental bind) go through here. Keeping them aligned matters because
 * MainApp.tsx's reconciliation useEffect treats `boundTools ∩ PROXY_SUPPORTED`
 * as locked-on; if a path skips the bind call, the user sees the "已锁定"
 * badge but the proxy is silently off (or worse, pointing at the official
 * provider which has no base_url and 400s at request time).
 *
 * Per-tool behavior：所有 6 个 ofox-supported 工具走 `ofox_bind_tool` —— 切换
 * active provider 到 ofox-<tool>、从 keychain 取或经 /openapi/api-keys 签发
 * sk-of- API key、备份 + 字段级 patch 写盘。**无 proxy takeover**。集合外的工具
 * （例如未来加新工具但还没走通 ofox 路径）跳过。
 *
 * 历史 PROXY_SUPPORTED_TOOLS gate 已经移除——它原本是用来过滤"走 proxy
 * takeover 的工具"，但 ofox 改造后 bind 完全绕开 proxy，把 OpenCode/OpenClaw/
 * Hermes 这些 multi-provider 容器型工具也错挡在外。现在统一用
 * OFOX_AUTO_BIND_TOOLS 作为唯一 gate。
 *
 * Existing bindings are never rewritten here: their files may have been
 * deliberately deleted, and restoring them requires an explicit action.
 * Returns the complete retained binding set, including successful additions.
 */
export async function bindTools(tools: string[]): Promise<string[]> {
  const existing = new Set(readBoundTools());
  const succeeded: string[] = [];
  const failed: { tool: string; reason?: string }[] = [];
  for (const tool of new Set(tools)) {
    if (existing.has(tool)) continue;
    if (!OFOX_AUTO_BIND_TOOLS.has(tool)) {
      // 非 ofox 接管类工具——本流程不操作其后端状态，视为成功记下来。
      succeeded.push(tool);
      continue;
    }
    try {
      const modelSelections =
        tool === "workbuddy" ? await selectWorkBuddyDefaults() : undefined;
      await invoke("ofox_bind_tool", { app: tool, modelSelections });
      succeeded.push(tool);
      if (tool === "claude-desktop") {
        toast.info(i18n.t("modelCompatibility.claudeDesktopRelaunch"));
      }
    } catch (e) {
      console.error(`[bindTools] bind ${tool} failed`, e);
      // 后端的错误（例如 Pi/dsh 的「请先升级」）本来就是写给用户看的。
      const reason =
        typeof e === "string" ? e : e instanceof Error ? e.message : undefined;
      failed.push({
        tool,
        reason: reason?.startsWith("ANTIGRAVITY_APP_")
          ? launchErrorMessage(reason, i18n.t)
          : reason?.trim() || undefined,
      });
    }
  }

  if (failed.length > 0) {
    // 让用户知道哪些工具没绑上、为什么——之前只说「可重试或检查登录态」，
    // 版本过旧这类要用户动手的原因看不到。主流程仍然继续，已成功的工具会
    // 被正常持久化。
    const reasons = failed
      .filter((item) => item.reason)
      .map((item) => `${item.tool}: ${item.reason}`);
    toast.error(
      i18n.t("toolLifecycle.bindFailed", {
        tools: failed.map((item) => item.tool).join("、"),
      }),
      reasons.length ? { description: reasons.join("\n") } : undefined,
    );
  }

  const retained = Array.from(new Set([...readBoundTools(), ...succeeded]));
  localStorage.setItem(BOUND_TOOLS_STORAGE_KEY, JSON.stringify(retained));
  // Mirror to backend after the bind round-trip so the settings.json 镜像
  // 也只看到已成功的工具——避免 health loop 去探一个根本没 bind 的 app。
  void mirrorBoundToolsToSettings(retained);

  // 再 emit 一次 prefs-updated，唤醒 tool_health loop —— ofox_bind_tool 已
  // 完成、active provider 切到 ofox-<app>，health check 才能读到正确的
  // model。mirrorBoundToolsToSettings 内部也会 emit 一次（两次 emit 由订阅
  // 方节流去重）。
  void emit("ofox-prefs-updated");
  return retained;
}

/** Tools currently marked bound in this renderer (localStorage). */
export function readBoundTools(): string[] {
  const raw = localStorage.getItem(BOUND_TOOLS_STORAGE_KEY);
  return raw ? (JSON.parse(raw) as string[]) : [];
}

/**
 * Inverse of {@link bindTools} for a single tool — used by the manage dialog's
 * "解除绑定" button.
 *
 * The backend restores the tool's pre-Ofox connection setup (provider, base URL,
 * key, model) and keeps everything else (MCP, skills, plugins). `stillBound`
 * lets it keep `~/.codex` while the other of Codex / ChatGPT is still bound.
 *
 * The bound list changes only after the backend succeeds: on failure the tool
 * stays bound, the dialog stays open and the user can retry.
 */
export async function unbindTool(app: string): Promise<UnbindReport | null> {
  const stillBound = readBoundTools().filter((id) => id !== app);

  const report = OFOX_AUTO_BIND_TOOLS.has(app)
    ? await invoke<UnbindReport>("ofox_unbind_tool", { app, stillBound })
    : null;

  if (
    report?.warnings?.some((warning) => warning.code === "recordCleanupFailed")
  ) {
    throw new Error(i18n.t("unbind.warning.recordCleanupFailed"));
  }

  localStorage.setItem(BOUND_TOOLS_STORAGE_KEY, JSON.stringify(stillBound));
  await mirrorBoundToolsToSettings(stillBound);
  return report;
}

/** The backend already unbound the tool; never run unbind a second time. */
export async function forgetUninstalledTool(
  tool: string,
  result: import("./api/toolUninstall").UninstallResult,
): Promise<void> {
  if (!result.unbind && result.status !== "removed") return;
  const retained = readBoundTools().filter((id) => id !== tool);
  localStorage.setItem(BOUND_TOOLS_STORAGE_KEY, JSON.stringify(retained));
  await mirrorBoundToolsToSettings(retained);
}
