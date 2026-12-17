import {
  act,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { AssistantPage } from "@/components/assistant/AssistantPage";
import { PRESENTATION_STYLES } from "@/lib/assistantPresentationStyles";
import { chipNotes } from "../utils/chipNotes";
import { useAssistant } from "@/components/assistant/useAssistant";
import { ShellProvider, useShell } from "@/components/shell/ShellContext";
import { InteractionScope } from "@/components/ui/interaction-scope";
import type {
  AssistantAttachment,
  AssistantBootstrap,
  AssistantEvent,
  AssistantMessage,
  AssistantModel,
  AssistantRunEvent,
  AssistantRunRef,
  AssistantSession,
  AssistantSessionDetail,
  AssistantSessionList,
} from "@/lib/api/assistant";

const previewMocks = vi.hoisted(() => ({
  manifest: vi.fn(),
  page: vi.fn(),
  html: vi.fn(),
}));
vi.mock("@/lib/api/assistantPreview", async (original) => ({
  ...(await original<typeof import("@/lib/api/assistantPreview")>()),
  assistantPreviewApi: previewMocks,
}));

const mocks = vi.hoisted(() => ({
  bootstrap: vi.fn(),
  localChanges: vi.fn(),
  restoreLocalChanges: vi.fn(),
  setPermission: vi.fn(),
  respondApproval: vi.fn(),
  listSessions: vi.fn(),
  listSkills: vi.fn(),
  createSession: vi.fn(),
  createLocalDiagnostic: vi.fn(),
  getSession: vi.fn(),
  updateSession: vi.fn(),
  deleteSession: vi.fn(),
  exportMarkdown: vi.fn(),
  usageSummary: vi.fn(),
  backup: vi.fn(),
  restore: vi.fn(),
  pickAttachments: vi.fn(),
  send: vi.fn(),
  notify: vi.fn(),
  quoteMedia: vi.fn(),
  cancelVideo: vi.fn(),
  resumeVideo: vi.fn(),
  saveMedia: vi.fn(),
  speech: vi.fn(),
  synthesize: vi.fn(),
  regenerateMedia: vi.fn(),
  transcribe: vi.fn(),
  pickAudio: vi.fn(),
  stop: vi.fn(),
  forkSession: vi.fn(),
  compact: vi.fn(),
  getPreferences: vi.fn(),
  setPreferences: vi.fn(),
  setSearchProvider: vi.fn(),
  subscribe: vi.fn(),
  onAuthChange: vi.fn(),
  onDrag: vi.fn(),
  onDrop: vi.fn(),
  listener: undefined as ((event: AssistantEvent) => void) | undefined,
  auth: undefined as ((state: "expired" | "restored") => void) | undefined,
}));
vi.mock("@/lib/api/assistant", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/assistant")>()),
  assistantApi: mocks,
}));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: mocks.notify,
}));
vi.mock("@/lib/api/settings", () => ({
  settingsApi: { openExternal: vi.fn() },
}));
// `toast(...)` itself is the notice with an action (the undo after a move to
// the trash); the kinds hang off it.
const toasts = vi.hoisted(() =>
  Object.assign(vi.fn(), {
    success: vi.fn(),
    warning: vi.fn(),
    error: vi.fn(),
  }),
);
vi.mock("sonner", () => ({ toast: toasts }));

const session: AssistantSession = {
  id: "session-a",
  title: "My conversation",
  titleSource: "auto",
  assistantId: "ofox",
  capabilities: [],
  modelId: "balanced",
  webSearch: false,
  draft: "",
  draftAttachmentIds: [],
  createdAt: 1,
  updatedAt: 1,
  deletedAt: null,
  pinnedAt: null,
  activeRun: null,
};
const model = (id: string, name: string): AssistantModel => ({
  id,
  name,
  contextWindow: 128_000,
  maxOutputTokens: 16_000,
  supportsImages: false,
  inputModalities: ["text"],
  supportedEndpoints: ["chat/completions"],
  inputPricePerMillion: null,
  outputPricePerMillion: null,
  pricing: {},
  cost: { input: null, output: null, cacheRead: null, cacheWrite: null },
  pricingKnown: false,
});
const capabilities: AssistantBootstrap = {
  owner: "a".repeat(64),
  authorityGeneration: 1,
  runtime: { available: true, reason: null, version: "test" },
  models: [model("balanced", "Balanced model"), model("fast", "Fast model")],
  defaultModelId: "balanced",
  modelUnavailableReason: null,
  key: { status: "ready" },
  search: {
    available: true,
    unitPriceUsd: "0.014",
    model: "openai/gpt-5-nano",
  },
};
let current: AssistantSessionDetail;
const speechModel: AssistantModel = {
  ...model("google/gemini-3.8-flash-tts", "Gemini TTS"),
  kind: "speech",
  audio: {
    family: "gemini-tts",
    suggestedVoices: ["Kore", "Puck"],
    responseFormats: ["wav", "pcm"],
    defaultFormat: "wav",
    voiceKind: "name",
    pricing: { unit: "tokens" },
  } as unknown as NonNullable<AssistantModel["audio"]>,
};
const listOf = (
  sessions: AssistantSession[],
  unreadable: AssistantSessionList["unreadable"] = [],
  trashCount = 0,
): AssistantSessionList => ({
  sessions,
  unreadable,
  trashCount,
  matches: {},
});

function page(enabled = true) {
  return (
    <ShellProvider openSettings={() => undefined}>
      <AssistantPage enabled={enabled} />
    </ShellProvider>
  );
}
async function openConversation() {
  render(page());
  await userEvent.click(
    await screen.findByRole("button", { name: /My conversation/ }),
  );
  await screen.findByRole("combobox", { name: "Choose model" });
  await waitFor(() =>
    expect(screen.getByRole("textbox", { name: "Message" })).toBeEnabled(),
  );
}
const composer = () =>
  screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
/** Open the search behind its icon button and type into it. */
async function searchFor(text: string) {
  await userEvent.click(
    screen.getByRole("button", { name: "Search conversations" }),
  );
  await userEvent.type(
    screen.getByRole("searchbox", { name: "Search conversations" }),
    text,
  );
}
/** Pick an entry of the sidebar footer's More actions menu once it can run. */
async function chooseFromMenu(name: string, confirmBackup = true) {
  await userEvent.click(
    screen.getByRole("button", { name: i18n.t("assistant.moreActions") }),
  );
  const item = await screen.findByRole("menuitem", { name });
  await waitFor(() =>
    expect(item).not.toHaveAttribute("aria-disabled", "true"),
  );
  await userEvent.click(item);
  if (confirmBackup && name === i18n.t("assistant.backupMenu")) {
    await userEvent.click(
      await screen.findByRole("button", {
        name: i18n.t("assistant.createBackup"),
      }),
    );
  }
}
/** A trashed conversation is restored from the centred notice where the composer was. */
const restoreButton = () => screen.getByRole("button", { name: "Restore" });
const conversationMenuButton = () =>
  screen.getByRole("button", { name: "Conversation actions" });
/** Open the header's menu for the conversation, unless it already is. */
async function openConversationMenu() {
  const trigger = await screen.findByRole("button", {
    name: "Conversation actions",
  });
  if (trigger.getAttribute("aria-expanded") !== "true")
    await userEvent.click(trigger);
  return screen.findByRole("menu");
}
/** Pick an entry of the header's menu once it can run. */
async function chooseFromConversationMenu(name: string) {
  await openConversationMenu();
  const item = await screen.findByRole("menuitem", { name });
  await waitFor(() =>
    expect(item).not.toHaveAttribute("aria-disabled", "true"),
  );
  await userEvent.click(item);
}
/** The composer's "+": files, generation, web search and local config. */
const plusButton = () =>
  screen.getByRole("button", { name: "Add content or a feature" });
/** The entry `name` of the composer's "+" menu, with the menu open. */
async function plusItem(name: string | RegExp) {
  if (plusButton().getAttribute("aria-expanded") !== "true")
    await userEvent.click(plusButton());
  return screen.findByRole("menuitem", { name });
}
/** Pick an entry of the composer's "+" menu once it can run. */
async function choosePlus(name: string | RegExp) {
  const item = await plusItem(name);
  await waitFor(() =>
    expect(item).not.toHaveAttribute("aria-disabled", "true"),
  );
  await userEvent.click(item);
}
/** The conversation's rename field, once its title has been double-clicked. */
async function startRename() {
  await userEvent.dblClick(screen.getByRole("heading", { level: 1 }));
  return screen.findByRole("textbox", { name: "Conversation title" });
}
/** Each toast shown so far: its kind, then its title and description lines. */
const toasted = () =>
  (["success", "warning"] as const).flatMap((kind) =>
    toasts[kind].mock.calls.map(([title, options]) => ({
      kind,
      lines: [
        title,
        ...(options?.description ? options.description.split("\n") : []),
      ],
    })),
  );

afterEach(() => vi.unstubAllEnvs());

it("audio insertion preserves the newest draft and rejects a changed selection", async () => {
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
  act(() => hook.result.current.select(session.id));
  await waitFor(() =>
    expect(hook.result.current.detail?.session.id).toBe(session.id),
  );
  let target: Awaited<ReturnType<typeof hook.result.current.prepareAudio>>;
  await act(async () => {
    target = await hook.result.current.prepareAudio();
  });
  expect(target!).not.toBeNull();
  act(() => hook.result.current.setDraft("新写的内容"));
  act(() =>
    expect(hook.result.current.insertAudioDraft(target!, "识别结果")).toBe(
      true,
    ),
  );
  expect(hook.result.current.draft).toBe("新写的内容\n识别结果");
  act(() => hook.result.current.select(null));
  act(() =>
    expect(hook.result.current.insertAudioDraft(target!, "迟到结果")).toBe(
      false,
    ),
  );
  expect(mocks.send).not.toHaveBeenCalled();
});

it.each(["transcription", "speech"])(
  "audio state events (%s) hold a run without a phantom chat bubble and reject another authority",
  async (kind) => {
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    act(() => hook.result.current.select(session.id));
    await waitFor(() =>
      expect(hook.result.current.detail?.session.id).toBe(session.id),
    );
    const payload = {
      type: "audio_state",
      sessionId: session.id,
      runId: "audio-run",
      operationId: "audio-op",
      data: {
        owner: capabilities.owner,
        generation: capabilities.authorityGeneration,
        running: true,
        updatedAt: 2,
        result: {
          operationId: "audio-op",
          runId: "audio-run",
          kind,
          model: "audio-model",
          status: "submitting",
          audio: { text: null },
        },
        usage: {},
      },
    } as unknown as AssistantEvent;
    act(() => mocks.listener?.(structuredClone(payload)));
    expect(hook.result.current.run?.runId).toBe("audio-run");
    expect(hook.result.current.stream).toBeNull();
    expect(hook.result.current.detail?.messages).toEqual([]);
    const wrong = structuredClone(payload) as typeof payload;
    if (wrong.type === "audio_state") {
      wrong.data.owner = "other";
      wrong.data.running = false;
    }
    act(() => mocks.listener?.(wrong));
    expect(hook.result.current.run?.runId).toBe("audio-run");
    if (payload.type === "audio_state") {
      payload.data.running = false;
      payload.data.result.status = "completed";
      payload.data.result.audio.text = "完成";
    }
    act(() => mocks.listener?.(structuredClone(payload)));
    expect(hook.result.current.run).toBeNull();
    expect(hook.result.current.detail?.audioOperations?.[0].audio.text).toBe(
      "完成",
    );
    // A duplicate terminal event must not replace the already accepted result.
    if (payload.type === "audio_state")
      payload.data.result.audio.text = "重复的旧结果";
    act(() => mocks.listener?.(structuredClone(payload)));
    expect(hook.result.current.detail?.audioOperations?.[0].audio.text).toBe(
      "完成",
    );
  },
);

it("audio completion preserves a newer chat run and its usage", async () => {
  current.session.activeRun = { runId: "new-chat", operationId: "new-op" };
  current.usage = { estimatedCostUsd: "2" };
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.run?.runId).toBe("new-chat"));
  act(() =>
    mocks.listener?.({
      type: "audio_state",
      sessionId: session.id,
      runId: "old-audio",
      operationId: "old-op",
      data: {
        owner: capabilities.owner,
        generation: 1,
        running: false,
        updatedAt: 1,
        result: {
          operationId: "old-op",
          runId: "old-audio",
          kind: "transcription",
          model: "openai/gpt-transcribe",
          status: "completed",
          audio: { text: "识别结果" },
        },
        usage: { estimatedCostUsd: "1" },
      },
    } as unknown as AssistantEvent),
  );
  expect(hook.result.current.run?.runId).toBe("new-chat");
  expect(hook.result.current.detail?.session.audioOnly).toBeUndefined();
  expect(hook.result.current.detail?.usage).toEqual({ estimatedCostUsd: "2" });
  expect(hook.result.current.detail?.audioOperations?.[0].audio.text).toBe(
    "识别结果",
  );
});

it("audio entry opens only when dedicated transcription models are available", async () => {
  mocks.bootstrap.mockResolvedValue({
    ...capabilities,
    audioModels: [
      {
        ...model("openai/gpt-transcribe", "GPT Transcribe"),
        kind: "transcription",
        audio: {
          pricing: { unit: "seconds", inputAudioPerSecond: "0.000075" },
        },
      },
    ],
  });
  render(page());
  await userEvent.click(
    await screen.findByRole("button", { name: "Voice input" }),
  );
  expect(
    await screen.findByRole("dialog", { name: "Voice input" }),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: "Record" })).toBeEnabled();
  expect(mocks.send).not.toHaveBeenCalled();
});

it("offers speech generation in the + menu instead of a composer button", async () => {
  mocks.bootstrap.mockResolvedValue({
    ...capabilities,
    audioModels: [speechModel],
  });
  await openConversation();
  expect(screen.queryByRole("button", { name: "Generate speech" })).toBeNull();
  expect(await plusItem("Generate speech")).not.toHaveAttribute(
    "aria-disabled",
    "true",
  );
});

it("reads a completed reply aloud at once with the remembered voice, without a dialog", async () => {
  mocks.bootstrap.mockResolvedValue({
    ...capabilities,
    audioModels: [speechModel],
    rememberedModels: { speech: speechModel.id },
    speechPreferences: { [speechModel.id]: { voice: "Puck", format: "wav" } },
  });
  const play = vi
    .spyOn(window.HTMLMediaElement.prototype, "play")
    .mockResolvedValue(undefined);
  mocks.synthesize.mockResolvedValue({
    operationId: "op",
    runId: "run",
    kind: "speech",
    model: speechModel.id,
    params: {},
    outputs: ["audio-1"],
    status: "completed",
    cost: null,
    audio: { pricing: { unit: "tokens" } },
  });
  current.messages = [
    {
      id: "read-reply",
      role: "assistant",
      content: "A completed reply",
      status: "completed",
      createdAt: 1,
      runId: "read-run",
    },
  ];
  await openConversation();
  await userEvent.click(screen.getByRole("button", { name: "Read aloud" }));
  await waitFor(() => expect(play).toHaveBeenCalled());
  expect(mocks.synthesize).toHaveBeenCalledWith(
    expect.objectContaining({
      sessionId: "session-a",
      modelId: speechModel.id,
      input: "A completed reply",
      voice: "Puck",
      responseFormat: "wav",
      sourceMessageId: "read-reply",
    }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(mocks.send).not.toHaveBeenCalled();
  play.mockRestore();
});

beforeEach(async () => {
  Element.prototype.scrollIntoView = vi.fn();
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  current = {
    session: { ...session },
    messages: [],
    attachments: [],
    usage: {},
  };
  mocks.bootstrap.mockResolvedValue(capabilities);
  mocks.localChanges.mockResolvedValue([]);
  mocks.restoreLocalChanges.mockResolvedValue([]);
  mocks.setPermission.mockImplementation(async (r) => r.mode);
  mocks.respondApproval.mockResolvedValue(undefined);
  mocks.getPreferences.mockResolvedValue({
    instructions: "",
    autoTitle: true,
    notifyOnFinish: true,
  });
  mocks.setSearchProvider.mockImplementation(async (r) => r.provider);
  mocks.listSessions.mockImplementation(async () => listOf([current.session]));
  mocks.listSkills.mockResolvedValue([]);
  mocks.createSession.mockImplementation(async () => current.session);
  mocks.getSession.mockImplementation(async () => current);
  mocks.updateSession.mockImplementation(async (patch) => {
    current = { ...current, session: { ...current.session, ...patch } };
    return current.session;
  });
  mocks.deleteSession.mockResolvedValue(undefined);
  mocks.exportMarkdown.mockResolvedValue(true);
  mocks.backup.mockResolvedValue({ sessions: 1, skipped: 0 });
  mocks.restore.mockResolvedValue({
    imported: 1,
    skipped: 0,
    conflicts: 0,
    warning: null,
  });
  mocks.usageSummary.mockResolvedValue({
    inputTokens: 0,
    outputTokens: 0,
    estimatedCostUsd: "0",
    usageCoverage: "complete",
    searchCount: 0,
  });
  mocks.pickAttachments.mockResolvedValue([]);
  mocks.send.mockResolvedValue({ runId: "unused", operationId: "unused" });
  mocks.stop.mockResolvedValue(undefined);
  mocks.forkSession.mockReset();
  mocks.compact.mockReset().mockImplementation(async (request) => ({
    runId: request.runId,
    operationId: request.operationId,
  }));
  mocks.subscribe.mockImplementation(async (listener) => {
    mocks.listener = listener;
    return () => undefined;
  });
  mocks.onAuthChange.mockImplementation(async (callback) => {
    mocks.auth = callback;
    return () => undefined;
  });
  mocks.onDrag.mockResolvedValue(() => undefined);
  mocks.onDrop.mockResolvedValue(() => undefined);
  mocks.saveMedia.mockReset().mockResolvedValue(true);
  mocks.speech.mockReset();
  mocks.transcribe.mockReset();
  mocks.pickAudio.mockReset();
});

describe("signed out", () => {
  it("keeps the page free of assistant refresh and loading, and only asks to sign in", async () => {
    const login = vi.fn();
    function RefreshControl() {
      const shell = useShell();
      return (
        <>
          <button onClick={() => shell.setActive("assistant")}>
            Open assistant
          </button>
          <button
            disabled={!shell.canRefresh}
            onClick={() => void shell.refresh()}
          >
            Refresh assistant
          </button>
        </>
      );
    }
    render(
      <ShellProvider openSettings={() => undefined}>
        <RefreshControl />
        <AssistantPage enabled={false} onLoginRequested={login} />
      </ShellProvider>,
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Open assistant" }),
    );
    expect(
      screen.getByRole("button", { name: "Refresh assistant" }),
    ).toBeDisabled();
    expect(
      screen.queryByRole("textbox", { name: "Message" }),
    ).not.toBeInTheDocument();
    await userEvent.click(
      screen.getByRole("button", { name: "Sign in to Ofox" }),
    );
    expect(login).toHaveBeenCalledOnce();
    expect(mocks.bootstrap).not.toHaveBeenCalled();
    expect(mocks.listSessions).not.toHaveBeenCalled();
    expect(mocks.subscribe).not.toHaveBeenCalled();
  });
});

describe("starting a conversation", () => {
  it.each([
    [
      "Summarize content",
      "Please summarize the following content, highlight the key points, and list any action items:\n\n",
    ],
    [
      "Polish writing",
      "Please polish the following text to make it clearer and more natural:\n\n",
    ],
    [
      "Explain a question",
      "Please explain the following question in plain language and give an example:\n\n",
    ],
  ])(
    "uses the %s starter to prepare an editable draft without sending or creating a conversation",
    async (label, prompt) => {
      mocks.listSessions.mockResolvedValue(listOf([]));
      render(page());
      await userEvent.click(await screen.findByRole("button", { name: label }));
      expect(composer()).toHaveValue(prompt);
      expect(composer()).toHaveFocus();
      expect(composer().selectionStart).toBe(prompt.length);
      expect(
        screen.queryByRole("button", { name: label }),
      ).not.toBeInTheDocument();
      expect(mocks.send).not.toHaveBeenCalled();
      expect(mocks.createSession).not.toHaveBeenCalled();
    },
  );

  it("preserves an existing draft without offering starters that could replace it", async () => {
    current.session.draft = "Existing private writing";
    await openConversation();
    expect(composer()).toHaveValue("Existing private writing");
    expect(
      screen.queryByRole("button", { name: "Summarize content" }),
    ).not.toBeInTheDocument();
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("lets the user choose a catalog model before the first conversation exists", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [{ id: "other/model", name: "Available model" }],
      defaultModelId: null,
    });
    mocks.createSession.mockImplementation(async (request) => {
      if (!request.modelId) throw new Error("assistant_choose_model");
      return { ...session, modelId: request.modelId };
    });
    render(page());
    const model = await screen.findByRole("combobox", { name: "Choose model" });
    await userEvent.click(model);
    await userEvent.click(
      await screen.findByRole("option", { name: /Available model/ }),
    );
    await userEvent.type(composer(), "First question");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    // Picked, not the default shown: the host remembers it even while some
    // models are missing.
    await waitFor(() =>
      expect(mocks.createSession).toHaveBeenCalledWith({
        modelId: "other/model",
        modelPicked: true,
        webSearch: false,
      }),
    );
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
  });

  it("creates a conversation with the default model from the sidebar button", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    const create = await screen.findByRole("button", {
      name: "New conversation",
    });
    await waitFor(() => expect(create).toBeEnabled());
    await userEvent.click(create);
    await waitFor(() =>
      expect(mocks.createSession).toHaveBeenCalledWith({
        modelId: "balanced",
        webSearch: false,
      }),
    );
  });

  it("says the first message creates the assistant's own API key", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      key: { status: "missing" },
    });
    render(page());
    expect(
      await screen.findByText(
        "Your first message creates a dedicated Ofox API key for the assistant.",
      ),
    ).toBeVisible();
  });
});

describe("the composer's controls", () => {
  const footer = () => composer().closest("footer") as HTMLElement;

  it("grows with a draft up to 160px and shrinks after clearing or resizing", async () => {
    let contentHeight = 60;
    const proto = HTMLTextAreaElement.prototype;
    const original = Object.getOwnPropertyDescriptor(proto, "scrollHeight");
    Object.defineProperty(proto, "scrollHeight", {
      configurable: true,
      get: () => contentHeight,
    });
    try {
      await openConversation();
      expect(composer()).toHaveStyle({ height: "76px" });
      contentHeight = 320;
      fireEvent.change(composer(), {
        target: { value: "Long draft\n".repeat(30) },
      });
      expect(composer()).toHaveStyle({ height: "160px" });
      contentHeight = 120;
      fireEvent(window, new Event("resize"));
      expect(composer()).toHaveStyle({ height: "120px" });
      contentHeight = 60;
      fireEvent.change(composer(), { target: { value: "" } });
      expect(composer()).toHaveStyle({ height: "76px" });
    } finally {
      if (original) Object.defineProperty(proto, "scrollHeight", original);
      else Reflect.deleteProperty(proto, "scrollHeight");
    }
  });

  it("sends with an icon-only button whose tooltip names the Enter key", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    const send = screen.getByRole("button", { name: "Send" });
    expect(send).toHaveTextContent("");
    expect(send).toHaveClass("rounded-full");
    act(() => send.focus());
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Send (Enter)",
    );
  });

  it("shows the Send tooltip on hover while Send is disabled", async () => {
    await openConversation();
    const send = screen.getByRole("button", { name: "Send" });
    expect(send).toBeDisabled();
    // A disabled button takes no pointer events: the wrapper around it is
    // what the pointer lands on and what opens the tooltip.
    const wrapper = send.parentElement as HTMLElement;
    expect(wrapper).toHaveAttribute("data-state", "closed");
    await userEvent.hover(wrapper);
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Send (Enter)",
    );
  });

  it("says nothing about keys or progress in text under the composer", async () => {
    await openConversation();
    expect(within(footer()).queryByText(/Shift\+Enter/)).toBeNull();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    expect(within(footer()).queryByText("Replying…")).toBeNull();
  });

  it("stops a reply with an icon-only button whose tooltip says Stop", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    const stop = await screen.findByRole("button", { name: "Stop" });
    expect(stop).toHaveTextContent("");
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    act(() => stop.focus());
    expect(await screen.findByRole("tooltip")).toHaveTextContent("Stop");
  });
});

describe("the empty state", () => {
  const starters = [
    "Summarize content",
    "Polish writing",
    "Explain a question",
  ];

  it("offers the starters in one row while the composer can take a question", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    expect(await screen.findByText("How can I help?")).toBeVisible();
    await waitFor(() => expect(composer()).toBeEnabled());
    const buttons = starters.map((name) =>
      screen.getByRole("button", { name }),
    );
    expect(new Set(buttons.map((button) => button.parentElement)).size).toBe(1);
    for (const button of buttons) expect(button).toHaveClass("rounded-full");
  });

  it("offers the Claude Code check where the assistant can read this computer's configuration", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      localConfigDefinition: {
        id: "local_config",
        version: 1,
        recommendedModel: capabilities.models[1].id,
        suitableModels: [],
      },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: "Check Claude Code setup" }),
    );
    expect(composer()).toHaveValue(
      "Check the Claude Code configuration on my computer for problems, and tell me how to fix any you find.",
    );
  });

  it("is a title, one row of starters and one line, with no brand icon", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    const title = await screen.findByRole("heading", {
      level: 2,
      name: "How can I help?",
    });
    await waitFor(() => expect(composer()).toBeEnabled());
    const empty = title.parentElement as HTMLElement;
    expect(empty.querySelector("svg")).toBeNull();
    expect(
      [...empty.children].map((child) => child.tagName.toLowerCase()),
    ).toEqual(["h2", "div", "p"]);
  });

  it("introduces the assistant's file, web and local tool options in one line", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    expect(
      await screen.findByText(
        "Attach files for the assistant to read, turn on web search for current information, or ask it to check an AI tool on this computer.",
      ),
    ).toBeVisible();
    expect(screen.queryByText(/Start a new conversation/)).toBeNull();
    expect(screen.queryByText(/Ask questions, write, translate/)).toBeNull();
  });

  it.each([
    [
      "en",
      "Attach files for the assistant to read, turn on web search for current information, or ask it to check an AI tool on this computer.",
    ],
    [
      "zh",
      "你可以添加文件、开启联网搜索最新信息，也可以请助手检查这台电脑上的 AI 工具。",
    ],
    [
      "ja",
      "ファイルを添付したり、Web 検索をオンにして最新情報を探したり、このコンピュータの AI ツールの確認をアシスタントに頼んだりできます。",
    ],
  ])("says it in %s", async (language, line) => {
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    i18n.addResourceBundle("ja", "translation", ja, true, true);
    await i18n.changeLanguage(language);
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    expect(await screen.findByText(line)).toBeVisible();
  });

  it("says the assistant's key is made with the first message only while the conversation is empty", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      key: { status: "missing" },
    });
    current.messages = [
      { id: "q", role: "user", content: "Old question", createdAt: 1 },
    ];
    await openConversation();
    await screen.findByText("Old question");
    expect(
      screen.queryByText(
        "Your first message creates a dedicated Ofox API key for the assistant.",
      ),
    ).toBeNull();
  });

  it.each([
    [
      "there are no models",
      () =>
        mocks.bootstrap.mockResolvedValue({
          ...capabilities,
          models: [],
          defaultModelId: null,
        }),
    ],
    [
      "the runtime is unavailable",
      () =>
        mocks.bootstrap.mockResolvedValue({
          ...capabilities,
          runtime: { available: false, reason: null, version: null },
        }),
    ],
    [
      "the page can't follow runs",
      () => mocks.subscribe.mockRejectedValue("assistant_storage_unavailable"),
    ],
  ])(
    "offers no starters, when %s and the composer is disabled",
    async (_, setUp) => {
      mocks.listSessions.mockResolvedValue(listOf([]));
      setUp();
      render(page());
      expect(await screen.findByText("How can I help?")).toBeVisible();
      // Let the capabilities and the event subscription settle.
      await waitFor(() => expect(mocks.bootstrap).toHaveBeenCalled());
      await act(async () => undefined);
      expect(composer()).toBeDisabled();
      for (const name of starters)
        expect(screen.queryByRole("button", { name })).toBeNull();
    },
  );
});

describe("history", () => {
  it("searches conversations through the backend filter", async () => {
    render(page());
    await screen.findByRole("button", { name: /My conversation/ });
    await searchFor("notes");
    await waitFor(() =>
      expect(mocks.listSessions).toHaveBeenLastCalledWith(false, "notes"),
    );
  });

  it("shows a damaged conversation as a row that says it can't be read and cannot be opened", async () => {
    mocks.listSessions.mockResolvedValue(
      listOf(
        [session],
        [{ id: "damaged-session", error: "assistant_invalid_session" }],
      ),
    );
    render(page());
    const list = await screen.findByRole("list", { name: "Conversations" });
    const damaged = await within(list).findByText("Can't be read");
    const row = damaged.closest("li")!;
    expect(within(row).queryByRole("button")).toBeNull();
    expect(row).toHaveTextContent(
      "This conversation's saved file is damaged and can't be opened.",
    );
    expect(list).not.toHaveTextContent("assistant_invalid_session");
    await userEvent.click(damaged);
    expect(mocks.getSession).not.toHaveBeenCalled();
  });

  it("renames the open conversation in place of its title, and Enter saves it", async () => {
    await openConversation();
    const title = await startRename();
    expect(title).toHaveValue("My conversation");
    expect(title).toHaveFocus();
    expect(screen.queryByRole("dialog")).toBeNull();
    await userEvent.clear(title);
    await userEvent.type(title, "Trip plan{Enter}");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith({
        sessionId: "session-a",
        title: "Trip plan",
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      }),
    );
    expect(
      await screen.findByRole("heading", { level: 1, name: "Trip plan" }),
    ).toBeVisible();
    expect(
      screen.queryByRole("textbox", { name: "Conversation title" }),
    ).toBeNull();
    await waitFor(() => expect(conversationMenuButton()).toHaveFocus());
  });

  it("shows a title generated after the reply in the list and the header", async () => {
    await openConversation();
    const other: AssistantSession = {
      ...session,
      id: "session-b",
      title: "Other conversation",
    };
    mocks.listSessions.mockResolvedValue(listOf([current.session, other]));
    await searchFor("conversation");
    await screen.findByRole("button", { name: /Other conversation/ });
    // The title's own event: it follows the turn's run_end, under no run.
    act(() =>
      mocks.listener?.({
        sessionId: "session-a",
        runId: "title-job",
        operationId: "title-job",
        type: "session",
        data: { session: { ...current.session, title: "Kyoto Trip Plan" } },
      }),
    );
    expect(
      await screen.findByRole("heading", { level: 1, name: "Kyoto Trip Plan" }),
    ).toBeVisible();
    const list = screen.getByRole("list", { name: "Conversations" });
    expect(
      within(list).getByRole("button", { name: /Kyoto Trip Plan/ }),
    ).toBeVisible();
    // Another conversation's title changes only its own row.
    act(() =>
      mocks.listener?.({
        sessionId: "session-b",
        runId: "other-title-job",
        operationId: "other-title-job",
        type: "session",
        data: { session: { ...other, title: "Osaka Food Tour" } },
      }),
    );
    expect(
      await within(list).findByRole("button", { name: /Osaka Food Tour/ }),
    ).toBeVisible();
    expect(
      screen.getByRole("heading", { level: 1, name: "Kyoto Trip Plan" }),
    ).toBeVisible();
  });

  it("renames from the conversation menu, with the title ready to be replaced", async () => {
    await openConversation();
    await chooseFromConversationMenu("Rename");
    const title = (await screen.findByRole("textbox", {
      name: "Conversation title",
    })) as HTMLInputElement;
    await waitFor(() => expect(title).toHaveFocus());
    expect(title.selectionStart).toBe(0);
    expect(title.selectionEnd).toBe("My conversation".length);
  });

  describe("renaming in place", () => {
    const saved = () =>
      mocks.updateSession.mock.calls.filter(([patch]) => "title" in patch);

    it("drops the edit with Escape, without leaving the page", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.type(title, " draft");
      // A prevented keydown is one the app's own Escape handling skips.
      expect(fireEvent.keyDown(title, { key: "Escape" })).toBe(false);
      expect(
        await screen.findByRole("heading", {
          level: 1,
          name: "My conversation",
        }),
      ).toBeVisible();
      expect(saved()).toHaveLength(0);
      await waitFor(() => expect(conversationMenuButton()).toHaveFocus());
    });

    it("saves what was typed when the field is left", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.clear(title);
      await userEvent.type(title, "Left behind");
      await userEvent.click(composer());
      await waitFor(() =>
        expect(mocks.updateSession).toHaveBeenCalledWith(
          expect.objectContaining({ title: "Left behind" }),
        ),
      );
      await screen.findByRole("heading", { level: 1, name: "Left behind" });
      // Leaving is the user's choice of where to go: focus stays there.
      expect(composer()).toHaveFocus();
    });

    it("trims the title, and sends it once however it is confirmed", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.clear(title);
      await userEvent.type(title, "  Padded  {Enter}");
      await userEvent.click(composer());
      await screen.findByRole("heading", { level: 1, name: "Padded" });
      expect(saved()).toHaveLength(1);
      expect(saved()[0][0]).toMatchObject({ title: "Padded" });
    });

    it("sends nothing for a title left as it was", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.type(title, "{Enter}");
      await screen.findByRole("heading", { level: 1, name: "My conversation" });
      expect(saved()).toHaveLength(0);
    });

    it("never saves a blank title: Enter keeps the field, leaving restores the title", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.clear(title);
      await userEvent.type(title, "   {Enter}");
      expect(title).toBeVisible();
      expect(title).toHaveFocus();
      await userEvent.click(composer());
      await screen.findByRole("heading", { level: 1, name: "My conversation" });
      expect(saved()).toHaveLength(0);
    });

    it("keeps a title to 120 characters", async () => {
      await openConversation();
      expect(await startRename()).toHaveAttribute("maxlength", "120");
    });

    it("leaves the Enter that confirms an input method candidate to the method", async () => {
      await openConversation();
      const title = await startRename();
      await userEvent.type(title, "x");
      fireEvent.keyDown(title, { key: "Enter", keyCode: 229 });
      fireEvent.keyDown(title, { key: "Escape", keyCode: 229 });
      expect(title).toBeVisible();
      expect(saved()).toHaveLength(0);
    });

    it("stays open with what was typed when Enter's save is refused, and Escape then drops it", async () => {
      mocks.updateSession.mockRejectedValueOnce(
        "assistant_storage_unavailable",
      );
      await openConversation();
      const title = await startRename();
      await userEvent.type(title, "!{Enter}");
      expect(await screen.findByRole("alert")).toBeVisible();
      expect(title).toBeVisible();
      expect(title).toHaveValue("My conversation!");
      await userEvent.keyboard("{Escape}");
      await screen.findByRole("heading", { level: 1, name: "My conversation" });
    });

    it("ends the edit when the user leaves a field whose save is refused", async () => {
      mocks.updateSession.mockRejectedValueOnce(
        "assistant_storage_unavailable",
      );
      await openConversation();
      const title = await startRename();
      await userEvent.type(title, "!");
      await userEvent.click(composer());
      expect(await screen.findByRole("alert")).toBeVisible();
      await screen.findByRole("heading", { level: 1, name: "My conversation" });
    });

    it("starts only for a conversation that is open and not in the trash", async () => {
      render(page());
      await screen.findByRole("button", { name: /My conversation/ });
      await userEvent.dblClick(screen.getByRole("heading", { level: 1 }));
      expect(
        screen.queryByRole("textbox", { name: "Conversation title" }),
      ).toBeNull();
    });
  });

  it("switches the model of an open conversation", async () => {
    await openConversation();
    await userEvent.click(
      screen.getByRole("combobox", { name: "Choose model" }),
    );
    await userEvent.click(
      await screen.findByRole("option", { name: /Fast model/ }),
    );
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith({
        sessionId: "session-a",
        modelId: "fast",
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      }),
    );
  });
});

describe("the model picker", () => {
  it("says a model's context window in compact units beside its prices, and both in full in its tooltip", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [
        {
          ...model("balanced", "Balanced model"),
          contextWindow: 128_000,
          inputPricePerMillion: "0.28",
          outputPricePerMillion: "0.42",
        },
        { ...model("fast", "Fast model"), contextWindow: 1_048_576 },
      ],
    });
    await openConversation();
    await userEvent.click(
      screen.getByRole("combobox", { name: "Choose model" }),
    );
    const balanced = await screen.findByRole("option", {
      name: /Balanced model/,
    });
    expect(within(balanced).getByText("128K · $0.28 / $0.42")).toBeVisible();
    expect(balanced).toHaveAttribute(
      "title",
      "Balanced model\nContext 128K tokens · Input $0.28 / output $0.42 per million tokens",
    );
    expect(
      within(screen.getByRole("option", { name: /Fast model/ })).getByText(
        "1M",
      ),
    ).toBeVisible();
    expect(document.body).not.toHaveTextContent("128000");
  });

  it.each([
    ["zh", "上下文 128K Token"],
    ["ja", "コンテキスト 128K トークン"],
  ])("words the context window in %s", async (language, expected) => {
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    i18n.addResourceBundle("ja", "translation", ja, true, true);
    expect(
      i18n.getFixedT(language)("assistant.contextWindow", { tokens: "128K" }),
    ).toBe(expected);
  });
});

describe("errors", () => {
  it.each([
    ["assistant_signing_out", "zh", "正在退出账号，已停止接受新的助手任务。"],
    [
      "assistant_signing_out",
      "en",
      "Signing out. New assistant tasks are no longer accepted.",
    ],
    [
      "assistant_signing_out",
      "ja",
      "ログアウト中です。新しいアシスタントタスクの受付を停止しました。",
    ],
    ["assistant_sign_in_required", "zh", "请先登录 Ofox 再使用助手。"],
    [
      "assistant_unknown_apex",
      "en",
      "The selected Ofox region isn't recognized. Choose a region in Settings and try again.",
    ],
    [
      "assistant_invalid_session",
      "ja",
      "この会話の保存ファイルが破損しているため開けません。",
    ],
    [
      "assistant_key_storage_unavailable",
      "en",
      "The assistant's API key couldn't be read or saved on this computer. Make sure the system credential store is available, then try again.",
    ],
    [
      "assistant_key_unavailable",
      "zh",
      "没能创建助手的 API Key，请检查网络后重试。",
    ],
    [
      // A blocked turn never reached the model: it can only be sent again.
      "assistant_vision_model_required",
      "zh",
      "此模型无法读取图片。请选择能读取图片的模型，然后再发一次这条消息。",
    ],
    [
      "assistant_vision_model_required",
      "en",
      "This model can't read images. Choose a model that can read images, then send the message again.",
    ],
    [
      "assistant_vision_model_required",
      "ja",
      "このモデルは画像を読み取れません。画像を読み取れるモデルを選んでから、メッセージをもう一度送信してください。",
    ],
  ])(
    "localizes the command error %s in %s",
    async (code, language, expected) => {
      // A command rejects with the bare code.
      mocks.send.mockRejectedValueOnce(code);
      await openConversation();
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await act(async () => {
        await i18n.changeLanguage(language);
      });
      await userEvent.type(
        screen.getByRole("textbox", { name: i18n.t("assistant.message") }),
        "Test question",
      );
      await userEvent.click(
        screen.getByRole("button", { name: i18n.t("assistant.send") }),
      );
      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent(expected);
      expect(alert).not.toHaveTextContent("assistant_");
      expect(
        screen.getByRole("textbox", { name: i18n.t("assistant.message") }),
      ).toHaveValue("Test question");
    },
  );

  it("falls back to one generic localized message for an unknown code and never shows it", async () => {
    mocks.send.mockRejectedValueOnce("assistant_brand_new_failure");
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(
      "The assistant ran into a problem. Please try again.",
    );
    expect(document.body).not.toHaveTextContent("assistant_brand_new_failure");
  });

  it.each([
    [
      "assistant_insufficient_balance",
      "en",
      "Your Ofox balance is too low for this reply. Top up your account, then try again.",
    ],
    ["assistant_rate_limited", "zh", "请求太频繁了，请稍等片刻再试。"],
    [
      "assistant_network_error",
      "ja",
      "Ofox のモデルサービスとの接続に失敗したか、接続が途中で切れました。もう一度お試しください。",
    ],
    [
      "assistant_key_rejected",
      "en",
      "Ofox didn't accept the assistant's API key. Wait a few minutes and try again. If it keeps happening, sign out and sign in again.",
    ],
    [
      "assistant_model_unavailable",
      "en",
      "This model isn't available right now. Choose another model.",
    ],
    [
      "assistant_search_outcome_unknown",
      "zh",
      "无法确认网页搜索是否已执行，回复已停止。这次搜索可能已经计费，因此不会自动重试。如仍需要回答，请重新发送消息。",
    ],
  ])(
    "explains the run failure %s in %s by its code, never with the provider's text",
    async (code, language, expected) => {
      await openConversation();
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await act(async () => {
        await i18n.changeLanguage(language);
      });
      await userEvent.type(
        screen.getByRole("textbox", { name: i18n.t("assistant.message") }),
        "Hello",
      );
      await userEvent.click(
        screen.getByRole("button", { name: i18n.t("assistant.send") }),
      );
      await screen.findByRole("button", { name: i18n.t("assistant.stop") });
      const sent = mocks.send.mock.calls[0][0];
      const provider = 'upstream said {"type":"insufficient_credits"}';
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "error",
          data: { code, message: provider },
        }),
      );
      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent(expected);
      expect(document.body).not.toHaveTextContent(provider);
      expect(document.body).not.toHaveTextContent(code);
    },
  );

  it("shows no error for a reply the user stopped", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await userEvent.click(await screen.findByRole("button", { name: "Stop" }));
    const sent = mocks.send.mock.calls[0][0];
    // A stop ends with run_end alone: the host sends no error for it.
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "run_end",
        data: { stopped: true, status: "stopped" },
      }),
    );
    expect(await screen.findByRole("button", { name: "Send" })).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("preserves a draft after a failed send", async () => {
    mocks.send.mockRejectedValueOnce(new Error("Provider unavailable"));
    await openConversation();
    await userEvent.type(composer(), "Read this please");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("alert");
    expect(composer()).toHaveValue("Read this please");
    expect(mocks.send).toHaveBeenCalledWith(
      expect.objectContaining({
        sessionId: "session-a",
        text: "Read this please",
        attachmentIds: [],
      }),
    );
  });

  it("says why the model list is unavailable, in words", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [],
      defaultModelId: null,
      modelUnavailableReason: "assistant_catalog_unavailable",
    });
    render(page());
    const status = await screen.findByText(/Models are unavailable/);
    expect(status).toHaveTextContent(
      "The model list couldn't be loaded. Check your connection and try again.",
    );
    expect(document.body).not.toHaveTextContent("assistant_catalog");
  });

  it("explains an unavailable runtime and does not simulate a working assistant", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [],
      runtime: { available: false, reason: "/private/path/node is missing" },
    });
    render(page());
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Assistant runtime unavailable",
    );
    expect(screen.queryByText(/private\/path/)).not.toBeInTheDocument();
    expect(composer()).toBeDisabled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(mocks.send).not.toHaveBeenCalled();
  });
});

describe("internal records", () => {
  it("never renders assistant_request records and shows progress as a typing state", async () => {
    current = {
      ...current,
      session: {
        ...session,
        activeRun: { runId: "run-a", operationId: "op-a" },
      },
      messages: [
        { id: "q", role: "user", content: "Question", createdAt: 1 },
        // Written by an older build; the host itself saves only user and
        // assistant messages.
        {
          id: "internal",
          role: "tool",
          content: "assistant_request",
          createdAt: 2,
        } as unknown as AssistantMessage,
        {
          id: "reply",
          role: "assistant",
          content: "",
          status: "streaming",
          createdAt: 3,
        },
      ],
      // A detail written by an older build may still carry its run ledger.
      ...({
        operations: [
          { id: "op-a", title: "assistant_request", status: "running" },
        ],
      } as object),
    };
    await openConversation();
    expect(await screen.findByText("Working on your request")).toBeVisible();
    act(() => {
      // Event types this build does not know are ignored.
      mocks.listener?.({
        sessionId: "session-a",
        runId: "run-a",
        operationId: "op-a",
        type: "operation",
        data: {
          operation: { id: "op-a", title: "assistant_request" },
        },
      } as unknown as AssistantEvent);
      mocks.listener?.({
        sessionId: "session-a",
        runId: "run-a",
        operationId: "op-a",
        type: "tool_start",
        data: { name: "assistant_request" },
      } as unknown as AssistantEvent);
    });
    expect(screen.getByText("Question")).toBeVisible();
    expect(document.body).not.toHaveTextContent("assistant_request");
  });
});

describe("running a reply", () => {
  it("keeps Full auto questions compact before and after a PPT checklist in the same conversation", async () => {
    current.permissionMode = "fullAuto";
    current.session.capabilities = [{ id: "local_config", version: 1 }];
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.send.mockImplementation(async (request) => ({
      runId: request.runId,
      operationId: request.operationId,
    }));
    await openConversation();
    expect(
      screen.getByRole("combobox", { name: "Permission" }),
    ).toHaveTextContent("Full auto");

    const taskProgress = () =>
      screen.queryAllByRole("region", { name: "Task progress" });
    const startTurn = async (prompt: string, messageId: string) => {
      fireEvent.change(composer(), { target: { value: prompt } });
      fireEvent.click(screen.getByRole("button", { name: "Send" }));
      await screen.findByRole("button", { name: "Stop" });
      const { runId, operationId, sessionId } = mocks.send.mock.lastCall![0];
      expect(sessionId).toBe(session.id);
      const emit = (event: AssistantRunEvent) =>
        act(() =>
          mocks.listener?.({ sessionId, runId, operationId, ...event }),
        );
      emit({ type: "run_start", data: { messageId, webSearch: false } });
      const finish = async (
        content: string,
        progress?: AssistantMessage["taskProgress"],
      ) => {
        const reply: AssistantMessage = {
          id: messageId,
          role: "assistant",
          content,
          createdAt: 1_000,
          completedAt: 7_000,
          status: "completed",
          runId,
          ...(progress ? { taskProgress: progress } : {}),
        };
        current.messages.push(reply);
        emit({ type: "message", data: { message: reply } });
        emit({
          type: "run_end",
          data: { stopped: false, status: "completed" },
        });
        await screen.findByRole("button", { name: "Send" });
      };
      return { emit, finish };
    };

    const simple = await startTurn(
      "Which is the official hosted version?",
      "simple",
    );
    expect(taskProgress()).toHaveLength(0);
    expect(screen.getByText("Working on your request")).toBeVisible();
    simple.emit({
      type: "text_delta",
      data: { messageId: "simple", delta: "Choose Hosted." },
    });
    expect(await screen.findByText("Choose Hosted.")).toBeVisible();
    expect(screen.queryByText("Working on your request")).toBeNull();
    expect(taskProgress()).toHaveLength(0);
    await simple.finish("Choose Hosted.");

    await choosePlus("PPT styles");
    const style = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(style).getByRole("radio", { name: "Cartesian" }),
    );
    await userEvent.click(
      within(style).getByRole("button", { name: "Use this style" }),
    );
    const deck = await startTurn("Make a three-slide deck about Fizzy", "deck");
    expect(mocks.send.mock.lastCall![0]).toMatchObject({
      presentationStyleId: "cartesian",
    });
    deck.emit({
      type: "task_plan",
      data: {
        steps: [
          { step: "Organize the slides", status: "in_progress" },
          { step: "Build and review the deck", status: "pending" },
        ],
      },
    });
    expect(
      within(taskProgress()[0]).getByRole("list", { name: "Task steps" }),
    ).toHaveTextContent("Organize the slides");
    expect(taskProgress()[0]).toHaveTextContent("0/2");
    const steps = [
      { step: "Organize the slides", status: "completed" },
      { step: "Build and review the deck", status: "completed" },
    ] as const;
    deck.emit({ type: "task_plan", data: { steps: [...steps] } });
    expect(taskProgress()[0]).toHaveTextContent("2/2");
    await deck.finish("The deck is ready.", {
      startedAt: 1_000,
      steps: [...steps],
    });
    const [summary] = taskProgress();
    expect(summary).toHaveTextContent("2/2");
    expect(
      within(summary).queryByRole("list", { name: "Task steps" }),
    ).toBeNull();

    const date = await startTurn("What is today's date?", "date");
    expect(taskProgress()).toEqual([summary]);
    expect(screen.getByText("Working on your request")).toBeVisible();
    date.emit({
      type: "text_delta",
      data: { messageId: "date", delta: "Today is November 19." },
    });
    expect(await screen.findByText("Today is November 19.")).toBeVisible();
    expect(screen.queryByText("Working on your request")).toBeNull();
    expect(taskProgress()).toEqual([summary]);
  });

  it("reopens a saved plan as a folded summary with its original elapsed time", async () => {
    current.messages = [
      {
        id: "saved-plan",
        role: "assistant",
        content: "The draft is ready.",
        createdAt: 89_000,
        completedAt: 91_000,
        status: "completed",
        taskProgress: {
          startedAt: 1_000,
          steps: [
            { step: "Create draft", status: "completed" },
            { step: "Review draft", status: "pending" },
          ],
        },
      },
    ];
    await openConversation();
    const progress = screen.getByRole("region", { name: "Task progress" });
    expect(progress).toHaveTextContent("1/2");
    expect(progress).toHaveTextContent("Elapsed 1m 30s");
    expect(
      within(progress).queryByRole("list", { name: "Task steps" }),
    ).toBeNull();
    await userEvent.click(within(progress).getByRole("button"));
    expect(
      within(progress).getByRole("list", { name: "Task steps" }),
    ).toHaveTextContent("Review draft");
    expect(progress.querySelector(".animate-spin")).toBeNull();
    expect(
      screen
        .getByText("The draft is ready.")
        .compareDocumentPosition(progress) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("omits historical progress for a simple chat with an empty plan", async () => {
    current.messages = [
      {
        id: "greeting",
        role: "assistant",
        content: "Hello!",
        createdAt: 1,
        completedAt: 2,
        status: "completed",
        taskProgress: { startedAt: 1, steps: [] },
      },
    ];
    await openConversation();
    expect(screen.getByText("Hello!")).toBeVisible();
    expect(screen.queryByRole("region", { name: "Task progress" })).toBeNull();
  });

  it.each(["error", "stopped"] as const)(
    "keeps one progress summary when a retryable %s turn is redrawn",
    async (status) => {
      current.messages = [
        {
          id: "question",
          runId: "deck",
          role: "user",
          content: "Make a deck",
          createdAt: 1,
        },
        {
          id: "reply",
          runId: "deck",
          role: "assistant",
          content: "",
          status,
          createdAt: 2,
          completedAt: 12,
          taskProgress: {
            startedAt: 2,
            steps: [{ step: "Plan the deck", status: "in_progress" }],
          },
        },
      ];
      await openConversation();
      await userEvent.type(composer(), "next");
      expect(
        screen.getAllByRole("region", { name: "Task progress" }),
      ).toHaveLength(1);
      expect(screen.getAllByRole("button", { name: "Retry" })).toHaveLength(1);
    },
  );

  it("sends with Enter, keeps focus in the composer, and returns focus after Stop", async () => {
    await openConversation();
    await userEvent.click(composer());
    await userEvent.keyboard("Hello{Enter}");
    const stop = await screen.findByRole("button", { name: "Stop" });
    await waitFor(() => expect(composer()).toHaveFocus());
    // Focus opens the button's tooltip.
    act(() => stop.focus());
    await userEvent.keyboard("{Enter}");
    expect(mocks.stop).toHaveBeenCalledOnce();
    await waitFor(() => expect(composer()).toHaveFocus());
  });

  it("reaches the model picker from the keyboard", async () => {
    await openConversation();
    const picker = screen.getByRole("combobox", { name: "Choose model" });
    picker.focus();
    await userEvent.keyboard("{Enter}");
    expect(
      await screen.findByRole("option", { name: /Fast model/ }),
    ).toBeVisible();
  });

  it("continues a saved in-flight reply as one message when returning to a running conversation", async () => {
    current = {
      ...current,
      session: {
        ...session,
        activeRun: { runId: "resumed-run", operationId: "resumed-operation" },
      },
      messages: [
        {
          id: "running-reply",
          role: "assistant",
          content: "Saved prefix",
          status: "streaming",
          createdAt: 1,
        },
      ],
    };
    await openConversation();
    await screen.findByText("Saved prefix");
    act(() =>
      mocks.listener?.({
        sessionId: "session-a",
        runId: "resumed-run",
        operationId: "resumed-operation",
        type: "text_delta",
        data: { delta: " and live tail", messageId: "reply" },
      }),
    );
    expect(await screen.findByText("Saved prefix and live tail")).toBeVisible();
  });

  it("ignores stale events and stops only the currently displayed run", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() => {
      mocks.listener?.({
        ...sent,
        operationId: "old-operation",
        type: "text_delta",
        data: { delta: "STALE REPLY", messageId: "reply" },
      });
      mocks.listener?.({
        ...sent,
        sessionId: "another-session",
        type: "text_delta",
        data: { delta: "WRONG SESSION", messageId: "reply" },
      });
      mocks.listener?.({
        ...sent,
        type: "text_delta",
        data: { delta: "Current reply", messageId: "reply" },
      });
    });
    expect(await screen.findByText("Current reply")).toBeVisible();
    expect(screen.queryByText("STALE REPLY")).not.toBeInTheDocument();
    expect(screen.queryByText("WRONG SESSION")).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(mocks.stop).toHaveBeenCalledWith(
      "session-a",
      sent.runId,
      sent.operationId,
    );
  });

  it("replaces the streamed reply with the saved transcript when the run ends", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "text_delta",
        data: { delta: "Hi", messageId: "reply" },
      }),
    );
    current = {
      ...current,
      messages: [
        { id: "u", role: "user", content: "Hello", createdAt: 1 },
        {
          id: "a",
          role: "assistant",
          content: "Hi there",
          status: "completed",
          createdAt: 2,
        },
      ],
    };
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "run_end",
        data: { stopped: false, status: "completed" },
      }),
    );
    expect(await screen.findByText("Hi there")).toBeVisible();
    expect(await screen.findByRole("button", { name: "Send" })).toBeVisible();
    expect(screen.queryByText("Working on your request")).toBeNull();
  });

  it("keeps original messages visible while submitting an edited version", async () => {
    current = {
      ...current,
      messages: [
        {
          id: "original",
          role: "user",
          content: "Original question",
          createdAt: 1,
          nativeEntryId: "entry-original",
          runId: "run-original",
        },
      ],
    };
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", { name: "Edit and resend" }),
    );
    const editor = screen.getByRole("textbox", { name: "Edit and resend" });
    fireEvent.change(editor, { target: { value: "Updated question" } });
    await userEvent.click(screen.getByRole("button", { name: "Resend" }));
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          editMessageId: "original",
          text: "Updated question",
        }),
      ),
    );
    expect(screen.getByText("Original question")).toBeVisible();
  });

  it.each(["error", "stopped"] as const)(
    "regenerates an empty %s response while retaining the composer draft",
    async (status) => {
      current.messages = [
        { id: "question", role: "user", content: "Question", createdAt: 1 },
        {
          id: "response",
          role: "assistant",
          content: "",
          createdAt: 2,
          status,
          nativeEntryId: "entry-response",
          runId: "run-response",
        },
      ];
      await openConversation();
      await userEvent.type(composer(), "Unsent draft");
      await userEvent.click(screen.getByRole("button", { name: "Regenerate" }));
      await waitFor(() =>
        expect(mocks.send).toHaveBeenCalledWith(
          expect.objectContaining({
            regenerateMessageId: "response",
            text: "",
            attachmentIds: [],
          }),
        ),
      );
      expect(composer()).toHaveValue("Unsent draft");
    },
  );
});

describe("a turn that failed before the model kept it", () => {
  const failedTurn = (status: "error" | "stopped" = "error") => {
    current = {
      ...current,
      messages: [
        {
          id: "lost-question",
          role: "user",
          content: "The lost question",
          createdAt: 1,
          status: "completed",
          nativeEntryId: null,
          runId: "lost-run",
        },
        {
          id: "lost-reply",
          role: "assistant",
          content: "",
          createdAt: 2,
          status,
          nativeEntryId: null,
          runId: "lost-run",
        },
      ],
    };
  };

  it("asks again for the failed reply with its question's words, keeping the draft", async () => {
    failedTurn();
    await openConversation();
    await userEvent.type(composer(), "Unsent draft");
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(mocks.send).toHaveBeenCalledOnce());
    const request = mocks.send.mock.calls[0][0];
    expect(request).toMatchObject({
      sessionId: "session-a",
      text: "The lost question",
      attachmentIds: [],
      retryMessageId: "lost-reply",
    });
    expect(request.editMessageId).toBeUndefined();
    expect(request.regenerateMessageId).toBeUndefined();
    expect(request.runId).not.toBe("lost-run");
    expect(composer()).toHaveValue("Unsent draft");
    await waitFor(() => expect(current.session.draft).toBe("Unsent draft"));
  });

  it("is offered for a stopped reply whose question the model has: the backend picks edit or new turn", async () => {
    failedTurn("stopped");
    current.messages[0].nativeEntryId = "native-question";
    await openConversation();
    expect(
      screen.getByRole("button", { name: "Edit and resend" }),
    ).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          text: "The lost question",
          retryMessageId: "lost-reply",
        }),
      ),
    );
  });

  it("keeps Retry pending until the send is over, then lets a refused one be tried again", async () => {
    failedTurn();
    await openConversation();
    let refuse: (reason: unknown) => void = () => undefined;
    mocks.send.mockImplementationOnce(
      () => new Promise((_, reject) => (refuse = reject)),
    );
    const retry = () => screen.getByRole("button", { name: "Retry" });
    await userEvent.click(retry());
    await waitFor(() => expect(retry()).toHaveAttribute("aria-busy", "true"));
    await userEvent.click(retry());
    expect(mocks.send).toHaveBeenCalledOnce();
    await act(async () => refuse("assistant_session_busy"));
    expect(await screen.findByRole("alert")).toBeVisible();
    await waitFor(() => expect(retry()).not.toHaveAttribute("aria-busy"));
    await waitFor(() => expect(retry()).not.toHaveAttribute("aria-disabled"));
  });

  it("changes the conversation's model first when another one is picked, then asks again", async () => {
    failedTurn();
    await openConversation();
    const order: string[] = [];
    mocks.updateSession.mockImplementationOnce(async (patch) => {
      order.push(`update:${patch.modelId}`);
      return { ...current.session, modelId: patch.modelId };
    });
    mocks.send.mockImplementationOnce(async (request) => {
      order.push(`send:${request.retryMessageId}`);
      return { runId: request.runId, operationId: request.operationId };
    });
    await userEvent.click(
      screen.getByRole("combobox", { name: "Retry with another model" }),
    );
    const list = await screen.findByRole("listbox");
    await userEvent.click(
      within(list).getByRole("option", { name: /Fast model/ }),
    );
    await waitFor(() => expect(mocks.send).toHaveBeenCalledOnce());
    expect(order).toEqual(["update:fast", "send:lost-reply"]);
  });

  it("asks nothing again when the model could not be changed", async () => {
    failedTurn();
    await openConversation();
    mocks.updateSession.mockRejectedValueOnce("assistant_model_unavailable");
    await userEvent.click(
      screen.getByRole("combobox", { name: "Retry with another model" }),
    );
    await userEvent.click(
      within(await screen.findByRole("listbox")).getByRole("option", {
        name: /Fast model/,
      }),
    );
    expect(await screen.findByRole("alert")).toBeVisible();
    expect(mocks.send).not.toHaveBeenCalled();
  });
});

describe("attachments", () => {
  const pdf: AssistantAttachment = {
    id: "file-pdf",
    name: "report.pdf",
    mimeType: "application/pdf",
    sizeBytes: 2048,
    status: "ready",
    reason: null,
    previewUrl: null,
    details: null,
  };
  const photo: AssistantAttachment = {
    ...pdf,
    id: "file-png",
    name: "photo.png",
    mimeType: "image/png",
    sizeBytes: 3_400_000,
  };
  const locked: AssistantAttachment = {
    ...pdf,
    id: "file-locked",
    name: "locked.pdf",
    status: "unreadable",
    reason: "assistant_attachment_unreadable",
    details: { format: "pdf", reason: "password_protected" },
  };
  const footer = () => composer().closest("footer") as HTMLElement;
  const composerFiles = () =>
    within(footer()).queryByRole("list", { name: "Attached files" });
  const attach = () => choosePlus("Add images and files");
  const sendButton = () => screen.getByRole("button", { name: "Send" });
  const withDraftFiles = (
    files: AssistantAttachment[],
    draft = "",
  ): AssistantSessionDetail => ({
    ...current,
    session: {
      ...current.session,
      draft,
      draftAttachmentIds: files.map((file) => file.id),
    },
    attachments: files,
  });
  async function pick(files: AssistantAttachment[]) {
    mocks.pickAttachments.mockResolvedValueOnce(files);
    await attach();
    await waitFor(() =>
      expect(composerFiles()).toHaveTextContent(files[0].name),
    );
  }

  const reference = {
    ...photo,
    id: "source",
    name: "private.mp4",
    mimeType: "video/mp4",
  };
  it.each([
    ["zh", "ofox.ai", "视频模板"],
    ["en", "ofox.io", "Video templates"],
    ["ja", "ofox.ai", "動画テンプレート"],
  ] as const)(
    "keeps generation and PPT actions without video templates in the signed-in %s composer",
    async (language, apex, templateLabel) => {
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await i18n.changeLanguage(language);
      mocks.bootstrap.mockResolvedValue({ ...capabilities, apex });
      current = withDraftFiles([photo], "A fresh bottle");
      render(page());
      const checkMenu = async () => {
        const trigger = await screen.findByRole("button", {
          name: i18n.t("assistant.generation.plus"),
        });
        await waitFor(() => expect(trigger).toBeEnabled());
        await userEvent.click(trigger);
        const menu = within(await screen.findByRole("menu"));
        expect(
          menu.queryByRole("menuitem", { name: templateLabel }),
        ).toBeNull();
        for (const key of [
          "generation.attach",
          "presentation.open",
          "generation.kinds.image",
          "generation.kinds.video",
          "generation.kinds.speech",
        ]) {
          expect(
            menu.getByRole("menuitem", { name: i18n.t("assistant." + key) }),
          ).toBeVisible();
        }
        await userEvent.keyboard("{Escape}");
        await waitFor(() => expect(trigger).toHaveFocus());
      };

      await checkMenu();
      await userEvent.click(
        await screen.findByRole("button", { name: /My conversation/ }),
      );
      const draft = await screen.findByDisplayValue("A fresh bottle");
      await checkMenu();
      expect(draft).toHaveValue("A fresh bottle");
      expect(mocks.send).not.toHaveBeenCalled();
      expect(mocks.quoteMedia).not.toHaveBeenCalled();
    },
  );
  it("sends a reference video study only with explicit approval for this visual model", async () => {
    current = withDraftFiles([reference, photo], "A perfume bottle");
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [
        { ...capabilities.models[0], supportsImages: true, tools: true },
      ],
    });
    await openConversation();
    const action = screen.getByRole("button", {
      name: "Analyze reference video",
    });
    await userEvent.click(action);
    expect(screen.getByRole("dialog")).toHaveTextContent("Balanced model");
    expect(screen.getByRole("dialog")).toHaveTextContent("private.mp4");
    await userEvent.keyboard("{Escape}");
    expect(mocks.send).not.toHaveBeenCalled();
    await userEvent.click(action);
    await userEvent.click(
      screen.getByRole("button", { name: "Approve and send" }),
    );
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          attachmentIds: ["source", "file-png"],
          text: "A perfume bottle",
          expectedOwner: capabilities.owner,
          expectedGeneration: 1,
          videoReference: { attachmentId: "source", modelId: "balanced" },
        }),
      ),
    );
  });

  it("explains missing vision and does not grant reference access on ordinary send", async () => {
    current = withDraftFiles([reference], "An ordinary question");
    await openConversation();
    expect(
      screen.getByText(/Reference analysis requires a chat model/),
    ).toBeVisible();
    expect(
      screen.queryByRole("button", { name: "Analyze reference video" }),
    ).toBeNull();
    await userEvent.click(sendButton());
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    expect(mocks.send.mock.calls[0][0]).not.toHaveProperty("videoReference");
  });

  it("attaches picked files to the draft and saves them with it", async () => {
    await openConversation();
    await pick([pdf, photo]);
    expect(mocks.pickAttachments).toHaveBeenCalledWith("session-a");
    const [first, second] = within(composerFiles()!).getAllByRole("listitem");
    expect(first).toHaveTextContent("report.pdf");
    expect(first).toHaveTextContent("2.0 KB");
    expect(second).toHaveTextContent("photo.png");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          draftAttachmentIds: ["file-pdf", "file-png"],
        }),
      ),
    );
  });

  it("sends files without words, and shows them on the question", async () => {
    await openConversation();
    expect(sendButton()).toBeDisabled();
    await pick([pdf]);
    expect(sendButton()).toBeEnabled();
    await userEvent.click(sendButton());
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          text: "",
          attachmentIds: ["file-pdf"],
        }),
      ),
    );
    expect(composerFiles()).toBeNull();
    const question = screen.getByRole("article", { name: "You" });
    expect(
      within(question).getByRole("list", { name: "Attached files" }),
    ).toHaveTextContent("report.pdf");
  });

  it("restores a saved draft's files, and removes one from the draft", async () => {
    current = withDraftFiles([pdf]);
    await openConversation();
    expect(composerFiles()).toHaveTextContent("report.pdf");
    await userEvent.click(
      screen.getByRole("button", { name: "Remove report.pdf" }),
    );
    expect(composerFiles()).toBeNull();
    expect(sendButton()).toBeDisabled();
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          draftAttachmentIds: [],
        }),
      ),
    );
  });

  it("won't send a file that can't be read, and says why", async () => {
    current = withDraftFiles([locked], "Read this");
    await openConversation();
    expect(composerFiles()).toHaveTextContent(
      "This PDF is password-protected. Remove the password, then attach it again.",
    );
    const hint = screen.getByText(
      "Remove the files that can't be read, then send.",
    );
    expect(hint).toBeVisible();
    expect(hint.closest("[aria-live]")).toHaveAttribute("aria-live", "polite");
    expect(sendButton()).toBeDisabled();
    expect(sendButton()).toHaveAccessibleDescription(
      "Remove the files that can't be read, then send.",
    );
    fireEvent.keyDown(composer(), { key: "Enter" });
    expect(mocks.send).not.toHaveBeenCalled();
    await userEvent.click(
      screen.getByRole("button", { name: "Remove locked.pdf" }),
    );
    expect(sendButton()).toBeEnabled();
    expect(
      screen.queryByText("Remove the files that can't be read, then send."),
    ).toBeNull();
  });

  it.each<[AssistantAttachment["status"], string]>([
    ["partial", "Part of this file wasn't read."],
    ["model_unsupported", "Choose a model that can read images"],
    ["too_large", "A message can carry up to 10 images."],
  ])(
    "sends a draft file an earlier turn read as %s, without that turn's words",
    async (status, note) => {
      const earlier = {
        ...photo,
        status,
        details: status === "too_large" ? { limit: "message_images" } : null,
      };
      current = withDraftFiles([earlier], "Look");
      current.session.modelId = "vision";
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        models: [
          ...capabilities.models,
          { ...model("vision", "Vision model"), supportsImages: true },
        ],
      });
      await openConversation();
      expect(composerFiles()).toHaveTextContent("photo.png");
      expect(composerFiles()).not.toHaveTextContent(note);
      await userEvent.click(sendButton());
      await waitFor(() =>
        expect(mocks.send).toHaveBeenCalledWith(
          expect.objectContaining({ attachmentIds: ["file-png"] }),
        ),
      );
    },
  );

  describe("an image for a model that can't read images", () => {
    const warning =
      "This model can't read images. Choose a model that can, or remove the image.";
    beforeEach(() => {
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        models: [
          ...capabilities.models,
          { ...model("vision", "Vision model"), supportsImages: true },
        ],
      });
    });

    it("is warned about before sending, and can still be sent", async () => {
      await openConversation();
      await pick([photo]);
      expect(screen.getByText(warning)).toBeVisible();
      expect(sendButton()).toBeEnabled();
      await userEvent.click(
        screen.getByRole("combobox", { name: "Choose model" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /Vision model/ }),
      );
      await waitFor(() => expect(screen.queryByText(warning)).toBeNull());
    });

    it("is no longer warned about once the image is removed", async () => {
      await openConversation();
      await pick([pdf, photo]);
      expect(screen.getByText(warning)).toBeVisible();
      await userEvent.click(
        screen.getByRole("button", { name: "Remove photo.png" }),
      );
      expect(screen.queryByText(warning)).toBeNull();
    });

    it("is not warned about for a model that reads images or for other files", async () => {
      current.session.modelId = "vision";
      await openConversation();
      await pick([photo]);
      expect(screen.queryByText(warning)).toBeNull();
      await userEvent.click(
        screen.getByRole("button", { name: "Remove photo.png" }),
      );
      current.session.modelId = "balanced";
      await userEvent.click(
        screen.getByRole("combobox", { name: "Choose model" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /Balanced model/ }),
      );
      await pick([pdf]);
      expect(screen.queryByText(warning)).toBeNull();
    });

    it("is warned about before the first message, for the model chosen", async () => {
      mocks.listSessions.mockResolvedValue(listOf([]));
      render(page());
      await waitFor(() => expect(plusButton()).toBeEnabled());
      await pick([photo]);
      expect(screen.getByText(warning)).toBeVisible();
    });
  });

  it("returns focus to the message after the file dialog, and after the last file is removed", async () => {
    await openConversation();
    await pick([pdf]);
    await waitFor(() => expect(composer()).toHaveFocus());
    await userEvent.click(
      screen.getByRole("button", { name: "Remove report.pdf" }),
    );
    expect(composer()).toHaveFocus();
  });

  describe("the files and the warnings about them", () => {
    // jsdom has no layout: what scrolls is the element with overflow-y-auto.
    const scrollBox = () =>
      composerFiles()!.closest<HTMLElement>(".overflow-y-auto");
    const many = ["a", "b", "c", "d", "e"].map((letter) => ({
      ...pdf,
      id: `file-${letter}`,
      name: `${letter}.pdf`,
    }));

    it("keeps the reason Send is disabled outside the scrolling list of files", async () => {
      current = withDraftFiles([...many, locked], "Read these");
      await openConversation();
      const hint = screen.getByText(
        "Remove the files that can't be read, then send.",
      );
      expect(scrollBox()).not.toBeNull();
      expect(scrollBox()).toContainElement(composerFiles());
      expect(scrollBox()).not.toContainElement(hint);
      expect(footer()).toContainElement(hint);
    });

    it("keeps the warning about images outside the scrolling list of files", async () => {
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        models: [
          ...capabilities.models,
          { ...model("vision", "Vision model"), supportsImages: true },
        ],
      });
      current = withDraftFiles([...many, photo]);
      await openConversation();
      const warning = screen.getByText(
        "This model can't read images. Choose a model that can, or remove the image.",
      );
      expect(scrollBox()).not.toContainElement(warning);
      expect(warning).toBeVisible();
    });

    it("still announces a warning politely, and describes Send by it", async () => {
      current = withDraftFiles([...many, locked], "Read these");
      await openConversation();
      const hint = screen.getByText(
        "Remove the files that can't be read, then send.",
      );
      expect(hint.closest("[aria-live]")).toHaveAttribute(
        "aria-live",
        "polite",
      );
      expect(sendButton()).toHaveAccessibleDescription(
        "Remove the files that can't be read, then send.",
      );
    });
  });

  it("describes Send by the warning about images a model can't read", async () => {
    await openConversation();
    await pick([photo]);
    expect(sendButton()).toHaveAccessibleDescription(
      "This model can't read images. Choose a model that can, or remove the image.",
    );
  });

  it("changes nothing when the file dialog is cancelled", async () => {
    await openConversation();
    await attach();
    await waitFor(() => expect(mocks.pickAttachments).toHaveBeenCalled());
    await waitFor(() => expect(plusButton()).toBeEnabled());
    expect(composerFiles()).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    [
      "assistant_attachment_too_many",
      "Too many files. Attach up to 10 at a time and up to 200 per conversation.",
    ],
    [
      "assistant_attachment_too_large",
      "A file is too large. Files can be up to 25 MB",
    ],
    [
      "assistant_attachment_dialog_failed",
      "The file picker couldn't be opened. Please try again.",
    ],
  ])("explains a refused pick (%s) in words", async (code, expected) => {
    mocks.pickAttachments.mockRejectedValueOnce(code);
    await openConversation();
    await attach();
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(expected);
    expect(document.body).not.toHaveTextContent("assistant_");
    expect(composerFiles()).toBeNull();
    expect(plusButton()).toBeEnabled();
  });

  it("starts a conversation for files picked before there is one", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await waitFor(() => expect(plusButton()).toBeEnabled());
    mocks.pickAttachments.mockResolvedValueOnce([pdf]);
    await attach();
    await waitFor(() =>
      expect(mocks.pickAttachments).toHaveBeenCalledWith("session-a"),
    );
    expect(mocks.createSession).toHaveBeenCalledOnce();
    await waitFor(() =>
      expect(composerFiles()).toHaveTextContent("report.pdf"),
    );
  });

  describe("a pick that started a conversation and imported nothing", () => {
    beforeEach(() => {
      mocks.listSessions.mockResolvedValue(listOf([]));
      mocks.createSession.mockImplementation(async (request) => ({
        ...session,
        title: "",
        ...request,
      }));
    });
    const trashed = () =>
      expect(mocks.updateSession).toHaveBeenCalledWith({
        sessionId: "session-a",
        deleted: true,
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      });

    it("leaves no empty conversation behind when the dialog is cancelled", async () => {
      render(page());
      await waitFor(() => expect(plusButton()).toBeEnabled());
      await userEvent.click(
        screen.getByRole("combobox", { name: "Web search" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /^Ofox search/ }),
      );
      await userEvent.type(composer(), "Compare these");
      await attach();
      await waitFor(trashed);
      await waitFor(() => expect(plusButton()).toBeEnabled());
      // Back to no conversation, with the unsent words and search choice.
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
        "Assistant",
      );
      expect(composer()).toHaveValue("Compare these");
      expect(
        screen.getByRole("combobox", { name: "Web search" }),
      ).toHaveTextContent("Ofox search");
      expect(screen.queryByRole("alert")).toBeNull();
      expect(mocks.listSessions.mock.calls.length).toBeGreaterThan(1);
    });

    it("leaves no empty conversation behind when the pick is refused, and says why", async () => {
      mocks.pickAttachments.mockRejectedValueOnce(
        "assistant_attachment_too_many",
      );
      render(page());
      await waitFor(() => expect(plusButton()).toBeEnabled());
      await attach();
      expect(await screen.findByRole("alert")).toHaveTextContent(
        "Too many files.",
      );
      await waitFor(trashed);
      expect(screen.getByRole("alert")).toHaveTextContent("Too many files.");
      expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
        "Assistant",
      );
    });

    it("keeps a conversation that was open before the pick", async () => {
      mocks.listSessions.mockResolvedValue(listOf([current.session]));
      await openConversation();
      await attach();
      await waitFor(() => expect(mocks.pickAttachments).toHaveBeenCalled());
      await waitFor(() => expect(plusButton()).toBeEnabled());
      expect(mocks.updateSession).not.toHaveBeenCalledWith(
        expect.objectContaining({ deleted: true }),
      );
    });
  });

  it("saves picked files at once, so a page closed right away keeps them", async () => {
    const view = render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await waitFor(() => expect(plusButton()).toBeEnabled());
    mocks.pickAttachments.mockResolvedValueOnce([pdf]);
    await attach();
    await waitFor(() =>
      expect(composerFiles()).toHaveTextContent("report.pdf"),
    );
    // Closed well before the draft's usual 600 ms pause, which unmounting
    // cancels: only a save made at once can still arrive.
    view.unmount();
    await waitFor(
      () =>
        expect(mocks.updateSession).toHaveBeenCalledWith(
          expect.objectContaining({
            sessionId: "session-a",
            draftAttachmentIds: ["file-pdf"],
          }),
        ),
      { timeout: 2000 },
    );
  });

  it("keeps each conversation's files with its own draft", async () => {
    const other = { ...session, id: "session-b", title: "Other conversation" };
    mocks.listSessions.mockResolvedValue(listOf([session, other]));
    mocks.getSession.mockImplementation(async (id: string) =>
      id === other.id
        ? { ...current, session: other, attachments: [] }
        : current,
    );
    await openConversation();
    await pick([pdf]);
    await userEvent.click(
      screen.getByRole("button", { name: /Other conversation/ }),
    );
    await waitFor(() => expect(composer()).toBeEnabled());
    expect(composerFiles()).toBeNull();
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          draftAttachmentIds: ["file-pdf"],
        }),
      ),
    );
    await userEvent.click(
      screen.getByRole("button", { name: /My conversation/ }),
    );
    await waitFor(() =>
      expect(composerFiles()).toHaveTextContent("report.pdf"),
    );
  });

  it("puts the files back in the composer when a send fails", async () => {
    mocks.send.mockRejectedValueOnce("assistant_network_error");
    await openConversation();
    await pick([pdf]);
    await userEvent.type(composer(), "Summarize");
    await userEvent.click(sendButton());
    await screen.findByRole("alert");
    expect(composerFiles()).toHaveTextContent("report.pdf");
    expect(composer()).toHaveValue("Summarize");
    expect(screen.queryByRole("article", { name: "You" })).toBeNull();
  });

  it("can't attach files while a reply runs", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(sendButton());
    await screen.findByRole("button", { name: "Stop" });
    expect(await plusItem("Add images and files")).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  it("shows each file's outcome as the run reads it, and why the turn was blocked", async () => {
    await openConversation();
    await pick([photo]);
    await userEvent.type(composer(), "What is this?");
    await userEvent.click(sendButton());
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "attachment",
        data: {
          id: "file-png",
          status: "model_unsupported",
          code: "assistant_vision_model_required",
          details: { format: "image", mimeType: "image/png" },
        },
      }),
    );
    const question = screen.getByRole("article", { name: "You" });
    // A file the model can't read is a warning icon whose tooltip says why.
    expect(
      await chipNotes(
        within(
          within(question).getByRole("list", { name: "Attached files" }),
        ).getByRole("listitem"),
      ),
    ).toContain(
      "This model can't read images. Choose a model that can read images, then try again.",
    );
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "error",
        data: {
          code: "assistant_vision_model_required",
          message:
            "assistant_vision_model_required: This model cannot read images",
        },
      }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This model can't read images. Choose a model that can read images, then send the message again.",
    );
    expect(document.body).not.toHaveTextContent("assistant_");
  });

  it("says it is reading the files until each one's outcome is in", async () => {
    await openConversation();
    await pick([pdf, photo]);
    await userEvent.click(sendButton());
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    const reply = () => screen.getByRole("article", { name: "Assistant" });
    expect(within(reply()).getByRole("status")).toHaveTextContent(
      "Reading a file…",
    );
    const read = (id: string) =>
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "attachment",
          data: { id, status: "ready", code: null, details: null },
        }),
      );
    read("file-pdf");
    expect(within(reply()).getByRole("status")).toHaveTextContent(
      "Reading a file…",
    );
    read("file-png");
    expect(within(reply()).getByRole("status")).toHaveTextContent(
      "Working on your request",
    );
  });

  describe("stops saying it reads the files once the model is at work, even without their outcome", () => {
    async function sendFiles() {
      await openConversation();
      await pick([pdf]);
      await userEvent.click(sendButton());
      await screen.findByRole("button", { name: "Stop" });
      const sent = mocks.send.mock.calls[0][0];
      const emit = (type: string, data: Record<string, unknown>) =>
        act(() => mocks.listener?.({ ...sent, type, data }));
      expect(
        within(screen.getByRole("article", { name: "Assistant" })).getByRole(
          "status",
        ),
      ).toHaveTextContent("Reading a file…");
      return emit;
    }

    it.each(["text_delta", "thinking_delta"])("on a %s", async (type) => {
      const emit = await sendFiles();
      emit(type, { messageId: "reply", delta: "Let me see" });
      expect(screen.queryByText("Reading a file…")).toBeNull();
    });

    it("on a tool_start, also after the tool ends", async () => {
      const emit = await sendFiles();
      emit("tool_start", {
        messageId: "reply",
        name: "web_search",
        toolCallId: "c1",
        args: { query: "x" },
      });
      expect(screen.getByRole("status")).toHaveTextContent(
        "Searching the web…",
      );
      emit("tool_end", {
        messageId: "reply",
        name: "web_search",
        toolCallId: "c1",
        success: true,
        details: {},
      });
      expect(screen.getByRole("status")).toHaveTextContent(
        "Working on your request",
      );
    });

    it.each([
      ["create_document", "Generating a document…"],
      ["get_presentation_style", "Querying presentation styles…"],
      ["use_skill", "Reading skill guidance…"],
    ])("on %s, shows the actual tool activity", async (name, label) => {
      const emit = await sendFiles();
      emit("tool_start", {
        messageId: "reply",
        name,
        toolCallId: "c1",
        args: {},
      });
      expect(screen.getByRole("status")).toHaveTextContent(label);
    });
  });

  it("says it is reading the files of a reply being regenerated", async () => {
    current.messages = [
      {
        id: "q",
        role: "user",
        content: "Summarize",
        createdAt: 1,
        nativeEntryId: "entry-q",
        runId: "run-1",
        attachments: [pdf],
      },
      {
        id: "a",
        role: "assistant",
        content: "Summary",
        createdAt: 2,
        status: "completed",
        nativeEntryId: "entry-a",
        runId: "run-1",
      },
    ];
    await openConversation();
    await userEvent.click(screen.getByRole("button", { name: "Regenerate" }));
    await screen.findByRole("button", { name: "Stop" });
    const streaming = screen.getAllByRole("article", { name: "Assistant" });
    expect(
      within(streaming[streaming.length - 1]).getByRole("status"),
    ).toHaveTextContent("Reading a file…");
  });

  it("ignores the outcome of a run this view does not follow", async () => {
    await openConversation();
    await pick([photo]);
    await userEvent.click(sendButton());
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        runId: "another-run",
        type: "attachment",
        data: {
          id: "file-png",
          status: "unreadable",
          code: "assistant_attachment_unreadable",
          details: { reason: "invalid_image" },
        },
      }),
    );
    expect(screen.getByRole("article", { name: "You" })).not.toHaveTextContent(
      "This image is damaged",
    );
  });

  it("asks again for a failed reply with the files that can still be read", async () => {
    current.messages = [
      {
        id: "lost-question",
        role: "user",
        content: "Compare these",
        createdAt: 1,
        status: "completed",
        nativeEntryId: null,
        runId: "lost-run",
        attachments: [pdf, locked],
      },
      {
        id: "lost-reply",
        role: "assistant",
        content: "",
        createdAt: 2,
        status: "error",
        nativeEntryId: null,
        runId: "lost-run",
      },
    ];
    await openConversation();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          text: "Compare these",
          attachmentIds: ["file-pdf"],
          retryMessageId: "lost-reply",
        }),
      ),
    );
  });

  it("edits a question and sends again the files that can be read", async () => {
    current.messages = [
      {
        id: "original",
        role: "user",
        content: "Compare these",
        createdAt: 1,
        nativeEntryId: "entry-original",
        runId: "run-original",
        attachments: [pdf, locked],
      },
    ];
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", { name: "Edit and resend" }),
    );
    fireEvent.change(screen.getByRole("textbox", { name: "Edit and resend" }), {
      target: { value: "Compare again" },
    });
    await userEvent.click(screen.getByRole("button", { name: "Resend" }));
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          editMessageId: "original",
          text: "Compare again",
          attachmentIds: ["file-pdf"],
        }),
      ),
    );
  });

  it("sends an explicit empty attachment selection when every file is removed from an edit", async () => {
    current.messages = [
      {
        id: "original",
        role: "user",
        content: "Text only now",
        createdAt: 1,
        nativeEntryId: "entry-original",
        runId: "run-original",
        attachments: [pdf],
      },
    ];
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", { name: "Edit and resend" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: `Remove ${pdf.name}` }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Resend" }));
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({
          editMessageId: "original",
          text: "Text only now",
          attachmentIds: [],
          replaceAttachments: true,
        }),
      ),
    );
  });
});

describe("drafts and fencing", () => {
  it("does not revive a finished run when returning during its final draft save", async () => {
    current.session = { ...session, draft: "Question" };
    let release!: () => void;
    const waiting = new Promise<void>((resolve) => {
      release = resolve;
    });
    mocks.updateSession.mockImplementation(async (patch) => {
      if (patch.draft === "") await waiting;
      current.session = { ...current.session, ...patch };
      return current.session;
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    let sent!: Promise<boolean>;
    act(() => {
      sent = hook.result.current.send();
    });
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({ draft: "" }),
      ),
    );
    // The backend has already finished while a post-admission write waits.
    current.session.activeRun = null;
    act(() => hook.result.current.select(null));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    await act(async () => {
      release();
      await sent;
    });
    expect(hook.result.current.run).toBeNull();
    expect(hook.result.current.busy).toBe(false);
  });

  it("applies a committed setting and reports its separate cleanup warning", async () => {
    mocks.updateSession.mockImplementation(async (patch) => ({
      ...session,
      ...patch,
      cleanupWarning: "assistant_attachment_cleanup_failed",
    }));
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    await act(async () => {
      await hook.result.current.update({ webSearch: true });
    });
    expect(hook.result.current.webSearch).toBe(true);
    expect(hook.result.current.error).toBe(
      "assistant_attachment_cleanup_failed",
    );
  });

  const draftFile: AssistantAttachment = {
    id: "draft-file",
    name: "notes.txt",
    mimeType: "text/plain",
    sizeBytes: 12,
    status: "ready",
    reason: null,
    details: null,
  };

  it.each([false, true])(
    "flushes a newer draft after a held send fails (cancelled=%s)",
    async (cancelled) => {
      current.session = {
        ...session,
        draft: "Original",
        draftAttachmentIds: [draftFile.id],
      };
      current.attachments = [draftFile];
      let release!: () => void;
      const waiting = new Promise<void>((resolve) => {
        release = resolve;
      });
      mocks.send.mockImplementation(async () => {
        await waiting;
        throw new Error("assistant_cancelled");
      });
      const hook = renderHook(() => useAssistant(true));
      await waitFor(() => expect(hook.result.current.connected).toBe(true));
      act(() => hook.result.current.select(session.id));
      await waitFor(() =>
        expect(hook.result.current.attachments).toHaveLength(1),
      );
      let sent!: Promise<boolean>;
      act(() => {
        sent = hook.result.current.send();
      });
      await waitFor(() => expect(mocks.send).toHaveBeenCalledOnce());
      act(() => hook.result.current.setDraft("Newer draft"));
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 700));
      });
      if (cancelled) await act(async () => hook.result.current.stop());
      await act(async () => {
        release();
        await sent;
      });
      expect(current.session.draft).toBe("Newer draft");
      expect(current.session.draftAttachmentIds).toEqual([draftFile.id]);
    },
  );

  it.each(["import", "failed send"])(
    "restores the displayed draft after leaving and returning during %s",
    async (operation) => {
      current.session = {
        ...session,
        draft: "Question",
        draftAttachmentIds: [draftFile.id],
      };
      current.attachments = [draftFile];
      const added = { ...draftFile, id: "added-file", name: "added.txt" };
      let release!: () => void;
      const waiting = new Promise<void>((resolve) => {
        release = resolve;
      });
      mocks.pickAttachments.mockImplementation(async () => {
        await waiting;
        return [added];
      });
      mocks.send.mockImplementation(async () => {
        await waiting;
        throw new Error("assistant_key_unavailable");
      });
      const hook = renderHook(() => useAssistant(true));
      await waitFor(() => expect(hook.result.current.connected).toBe(true));
      act(() => hook.result.current.select(session.id));
      await waitFor(() =>
        expect(hook.result.current.attachments).toHaveLength(1),
      );
      let operationDone!: Promise<unknown>;
      act(() => {
        operationDone =
          operation === "import"
            ? hook.result.current.pickAttachments()
            : hook.result.current.send();
      });
      await waitFor(() =>
        expect(
          operation === "import" ? mocks.pickAttachments : mocks.send,
        ).toHaveBeenCalledOnce(),
      );
      act(() => hook.result.current.select(null));
      act(() => hook.result.current.select(session.id));
      await waitFor(() => expect(hook.result.current.loading).toBe(false));
      expect(hook.result.current.busy).toBe(true);
      await act(async () => {
        release();
        await operationDone;
      });
      const expected =
        operation === "import" ? [draftFile.id, added.id] : [draftFile.id];
      expect(hook.result.current.attachments.map((file) => file.id)).toEqual(
        expected,
      );
      expect(hook.result.current.busy).toBe(false);
      act(() => hook.result.current.setDraft("Next question"));
      await waitFor(() => expect(current.session.draft).toBe("Next question"));
      expect(current.session.draftAttachmentIds).toEqual(expected);
    },
  );

  it.each([false, true])(
    "keeps a sending file while admission waits (leave=%s)",
    async (leave) => {
      current.session = {
        ...session,
        draft: "Question",
        draftAttachmentIds: [draftFile.id],
      };
      current.attachments = [draftFile];
      let release!: () => void;
      const admission = new Promise<void>((resolve) => {
        release = resolve;
      });
      let exists = true;
      let published = false;
      mocks.updateSession.mockImplementation(async (patch) => {
        if (patch.draftAttachmentIds?.length === 0 && !published)
          exists = false;
        current.session = { ...current.session, ...patch };
        return current.session;
      });
      mocks.send.mockImplementation(async () => {
        await admission;
        if (!exists) throw new Error("assistant_attachment_not_found");
        published = true;
        return { runId: "accepted", operationId: "accepted" };
      });
      const hook = renderHook(() => useAssistant(true));
      await waitFor(() => expect(hook.result.current.connected).toBe(true));
      act(() => hook.result.current.select(session.id));
      await waitFor(() =>
        expect(hook.result.current.attachments).toHaveLength(1),
      );
      let submission!: Promise<boolean>;
      act(() => {
        submission = hook.result.current.send();
      });
      await waitFor(() => expect(mocks.send).toHaveBeenCalledOnce());
      if (leave) act(() => hook.result.current.select(null));
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 700));
      });
      const survived = exists;
      let sent = false;
      await act(async () => {
        release();
        sent = await submission;
      });
      expect(survived).toBe(true);
      expect(sent).toBe(true);
    },
  );

  it("flushes the removed draft before import and never reapplies it to a new file", async () => {
    current.session = { ...session, draftAttachmentIds: [draftFile.id] };
    current.attachments = [draftFile];
    const added = { ...draftFile, id: "new-file", name: "new.txt" };
    let release!: () => void;
    const importing = new Promise<void>((resolve) => {
      release = resolve;
    });
    let copying = false;
    let exists = false;
    mocks.pickAttachments.mockImplementation(async () => {
      copying = true;
      await importing;
      exists = true;
      current.session.draftAttachmentIds = [added.id];
      return [added];
    });
    mocks.updateSession.mockImplementation(async (patch) => {
      if (copying) await importing;
      if (patch.draftAttachmentIds?.length === 0) exists = false;
      current.session = { ...current.session, ...patch };
      return current.session;
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() =>
      expect(hook.result.current.attachments).toHaveLength(1),
    );
    act(() => hook.result.current.removeAttachment(draftFile.id));
    let pick!: Promise<void>;
    act(() => {
      pick = hook.result.current.pickAttachments();
    });
    await waitFor(() => expect(mocks.pickAttachments).toHaveBeenCalledOnce());
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 700));
    });
    await act(async () => {
      release();
      await pick;
    });
    expect(exists).toBe(true);
    expect(hook.result.current.attachments.map((file) => file.id)).toEqual([
      added.id,
    ]);
  });

  it("stops a pending send before a delayed draft write can dispatch a paid request", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    mocks.updateSession.mockImplementation(async (patch) => {
      if (patch.draft === "Question") await pending;
      return { ...session, ...patch };
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    await waitFor(() => expect(mocks.updateSession).toHaveBeenCalled());
    let submission!: Promise<boolean>;
    act(() => {
      submission = hook.result.current.send();
    });
    await waitFor(() => expect(hook.result.current.run).not.toBeNull());
    await act(async () => hook.result.current.stop());
    await act(async () => {
      release();
      await submission;
    });
    expect(mocks.send).not.toHaveBeenCalled();
    expect(hook.result.current.draft).toBe("Question");
    expect(hook.result.current.run).toBeNull();
  });

  it("revokes queued draft writes on unmount instead of dispatching them under another identity", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    mocks.updateSession.mockImplementation(async ({ draft }) => {
      if (draft === "First draft") await pending;
      return { ...session, draft };
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("First draft"));
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({ draft: "First draft" }),
      ),
    );
    act(() => hook.result.current.setDraft("Old identity's latest draft"));
    hook.unmount();
    await act(async () => {
      release();
      await pending;
    });
    expect(mocks.updateSession).not.toHaveBeenCalledWith(
      expect.objectContaining({ draft: "Old identity's latest draft" }),
    );
  });

  it("orders a send after an in-flight draft write so sent text cannot reappear as a draft", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    mocks.updateSession.mockImplementation(async ({ draft, ...patch }) => {
      if (draft === "Question") await pending;
      current.session = { ...current.session, ...patch, draft };
      return current.session;
    });
    mocks.send.mockImplementation(async () => {
      current.session.draft = "";
      return { runId: "sent", operationId: "sent-op" };
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({ draft: "Question" }),
      ),
    );
    let submission!: Promise<boolean>;
    act(() => {
      submission = hook.result.current.send();
    });
    await act(async () => {
      release();
      await submission;
    });
    expect(current.session.draft).toBe("");
  });

  it("sends the signed-in owner and generation with every draft write", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      owner: "test-owner",
      authorityGeneration: 2,
    });
    await openConversation();
    await userEvent.type(composer(), "Draft for this owner");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith({
        sessionId: "session-a",
        draft: "Draft for this owner",
        expectedOwner: "test-owner",
        expectedGeneration: 2,
      }),
    );
  });

  it("does not overwrite a draft when leaving a conversation before it loads", async () => {
    let finish!: (value: AssistantSessionDetail) => void;
    const pending = new Promise<AssistantSessionDetail>((resolve) => {
      finish = resolve;
    });
    mocks.listSessions.mockResolvedValue(
      listOf([
        session,
        { ...session, id: "session-b", title: "Other conversation" },
      ]),
    );
    mocks.getSession.mockImplementation((id) =>
      id === session.id
        ? pending
        : Promise.resolve({
            ...current,
            session: { ...session, id, title: "Other conversation" },
          }),
    );
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: /Other conversation/ }),
    );
    await waitFor(() => expect(composer()).toBeEnabled());
    await act(async () =>
      finish({
        ...current,
        session: { ...session, draft: "Keep the server draft" },
      }),
    );
    expect(mocks.updateSession).not.toHaveBeenCalledWith(
      expect.objectContaining({ sessionId: session.id, draft: "" }),
    );
  });

  it("does not jump back to a new session after the user selects another conversation", async () => {
    let resolve!: (session: AssistantSession) => void;
    mocks.createSession.mockReturnValue(
      new Promise<AssistantSession>((done) => {
        resolve = done;
      }),
    );
    const { result } = renderHook(() => useAssistant(true));
    await waitFor(() => expect(result.current.bootstrap).not.toBeNull());
    let creating!: Promise<void>;
    act(() => {
      creating = result.current.create();
    });
    act(() => result.current.select("session-a"));
    await waitFor(() =>
      expect(result.current.detail?.session.id).toBe("session-a"),
    );
    await act(async () => {
      resolve({ ...session, id: "late-created" });
      await creating;
    });
    expect(result.current.selectedId).toBe("session-a");
    expect(result.current.error).toBeNull();
  });

  it("loads persisted drafts without replacing them with an empty selection draft", async () => {
    current = {
      ...current,
      session: { ...session, draft: "Saved across restart" },
    };
    await openConversation();
    expect(composer()).toHaveValue("Saved across restart");
  });

  it("does not create another session while the selected conversation is loading", async () => {
    let resolve!: (detail: AssistantSessionDetail) => void;
    mocks.getSession.mockReturnValue(
      new Promise<AssistantSessionDetail>((done) => {
        resolve = done;
      }),
    );
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    fireEvent.change(composer(), { target: { value: "Still loading" } });
    fireEvent.keyDown(composer(), { key: "Enter" });
    expect(mocks.createSession).not.toHaveBeenCalled();
    expect(mocks.send).not.toHaveBeenCalled();
    await act(async () => {
      resolve(current);
    });
  });

  it("does not overwrite a newer setting when update replies arrive out of order", async () => {
    const { result } = renderHook(() => useAssistant(true));
    act(() => result.current.select("session-a"));
    await waitFor(() =>
      expect(result.current.detail?.session.id).toBe("session-a"),
    );
    let first!: (value: AssistantSession) => void;
    let second!: (value: AssistantSession) => void;
    mocks.updateSession
      .mockReturnValueOnce(
        new Promise<AssistantSession>((done) => {
          first = done;
        }),
      )
      .mockReturnValueOnce(
        new Promise<AssistantSession>((done) => {
          second = done;
        }),
      );
    let a!: Promise<AssistantSession | undefined>;
    let b!: Promise<AssistantSession | undefined>;
    act(() => {
      a = result.current.update({ modelId: "model-a" });
      b = result.current.update({ modelId: "model-b" });
    });
    await act(async () => {
      second({ ...session, modelId: "model-b" });
      await b;
    });
    await act(async () => {
      first({ ...session, modelId: "model-a" });
      await a;
    });
    expect(result.current.detail?.session.modelId).toBe("model-b");
  });

  it("discards the previous account's transcript and draft when access is disabled", async () => {
    const view = render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await screen.findByRole("combobox", { name: "Choose model" });
    await waitFor(() => expect(composer()).toBeEnabled());
    await userEvent.type(composer(), "Private draft");
    view.rerender(page(false));
    expect(
      screen.queryByRole("textbox", { name: "Message" }),
    ).not.toBeInTheDocument();
    current = {
      ...current,
      session: { ...session, id: "session-b", title: "Other account" },
    };
    view.rerender(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /Other account/ }),
    );
    expect(composer()).toHaveValue("");
  });
});

describe("selection and history edges", () => {
  it("keeps an open conversation on screen when its row is clicked again", async () => {
    current.messages = [
      { id: "q", role: "user", content: "Question", createdAt: 1 },
    ];
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", { name: /My conversation/ }),
    );
    expect(screen.queryByText("Loading…")).toBeNull();
    expect(screen.getByText("Question")).toBeVisible();
    expect(mocks.getSession).toHaveBeenCalledTimes(1);
  });

  it("carries a draft typed before any conversation into the new one", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    const create = await screen.findByRole("button", {
      name: "New conversation",
    });
    await waitFor(() => expect(create).toBeEnabled());
    await userEvent.type(composer(), "Unsent idea");
    await userEvent.click(create);
    await waitFor(() => expect(mocks.createSession).toHaveBeenCalled());
    expect(composer()).toHaveValue("Unsent idea");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          draft: "Unsent idea",
        }),
      ),
    );
  });

  it("refreshes a background conversation's Replying… mark on its run_end", async () => {
    const other = { ...session, id: "session-b", title: "Other" };
    mocks.listSessions.mockResolvedValue(
      listOf([
        { ...session, activeRun: { runId: "bg-run", operationId: "bg-op" } },
        other,
      ]),
    );
    render(page());
    const list = await screen.findByRole("list", { name: "Conversations" });
    await within(list).findByText("Replying…");
    mocks.listSessions.mockResolvedValue(listOf([session, other]));
    act(() =>
      mocks.listener?.({
        sessionId: "session-a",
        runId: "bg-run",
        operationId: "bg-op",
        type: "run_end",
        data: { stopped: false, status: "completed" },
      }),
    );
    await waitFor(() =>
      expect(within(list).queryByText("Replying…")).toBeNull(),
    );
  });

  it("describes a row the backend could not list by its own code", async () => {
    mocks.listSessions.mockResolvedValue(
      listOf([], [{ id: "x", error: "assistant_storage_unavailable" }]),
    );
    render(page());
    const list = await screen.findByRole("list", { name: "Conversations" });
    await within(list).findByText("Can't be read");
    expect(list).toHaveTextContent(
      "Local assistant data couldn't be read or saved.",
    );
    expect(list).not.toHaveTextContent("damaged");
  });

  it("dates the history in the app's language, not the system's, on hover", async () => {
    // A pinned zone where this moment is already the next day.
    vi.stubEnv("TZ", "Asia/Shanghai");
    const stamp = Date.UTC(2026, 9, 15, 20);
    mocks.listSessions.mockResolvedValue(
      listOf([{ ...session, updatedAt: stamp }]),
    );
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    await i18n.changeLanguage("zh");
    render(page());
    const row = await screen.findByRole("button", { name: "My conversation" });
    // One line: the title, with the full time on hover.
    expect(row).toHaveTextContent(/^My conversation$/);
    expect(row).toHaveAttribute(
      "title",
      "My conversation\n2026年10月16日 04:00",
    );
  });

  it("marks a conversation that is replying with a spinner that says so", async () => {
    mocks.listSessions.mockResolvedValue(
      listOf([{ ...session, activeRun: { runId: "r", operationId: "o" } }]),
    );
    render(page());
    const row = await screen.findByRole("button", {
      name: "My conversation Replying…",
    });
    expect(row.querySelector("svg.animate-spin")).not.toBeNull();
  });

  it("loads a conversation again when its row is clicked after its load failed", async () => {
    mocks.getSession.mockRejectedValueOnce("assistant_storage_unavailable");
    render(page());
    const row = await screen.findByRole("button", { name: /My conversation/ });
    await userEvent.click(row);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Local assistant data couldn't be read or saved.",
    );
    current.messages = [
      { id: "q", role: "user", content: "Question", createdAt: 1 },
    ];
    await userEvent.click(row);
    expect(await screen.findByText("Question")).toBeVisible();
    expect(mocks.getSession).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("run edges", () => {
  it("keeps a question being prepared when the conversation is refreshed before the backend registers its run", async () => {
    let accept!: (value: { runId: string; operationId: string }) => void;
    mocks.send.mockReturnValue(
      new Promise((resolve) => {
        accept = resolve;
      }),
    );
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    let submission!: Promise<boolean>;
    act(() => {
      submission = hook.result.current.send();
    });
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    const run = hook.result.current.run!;
    expect(run).not.toBeNull();
    await act(async () => {
      await hook.result.current.refreshDetail(session.id);
    });
    expect(hook.result.current.run).toEqual(run);
    expect(
      hook.result.current.detail?.messages.map((message) => message.content),
    ).toContain("Question");
    await act(async () => {
      accept(run);
      await submission;
    });
    act(() =>
      mocks.listener?.({
        sessionId: session.id,
        ...run,
        type: "text_delta",
        data: { delta: "Answer", messageId: "reply" },
      }),
    );
    // Words are put on screen with the next animation frame.
    await waitFor(() =>
      expect(hook.result.current.stream?.content).toBe("Answer"),
    );
  });

  it("keeps a registered run when a read from before its registration answers after the send returned", async () => {
    let accept!: (value: AssistantRunRef) => void;
    mocks.send.mockReturnValue(
      new Promise((resolve) => {
        accept = resolve;
      }),
    );
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    let submission!: Promise<boolean>;
    act(() => {
      submission = hook.result.current.send();
    });
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    const run = hook.result.current.run!;
    // Read while the backend has not registered the run yet ...
    let answer!: (value: AssistantSessionDetail) => void;
    mocks.getSession.mockReturnValueOnce(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    let reading!: Promise<boolean>;
    act(() => {
      reading = hook.result.current.refreshDetail(session.id);
    });
    // ... answered only after the send returned.
    await act(async () => {
      accept(run);
      await submission;
    });
    await act(async () => {
      answer({ ...current, session: { ...current.session, activeRun: null } });
      await reading;
    });
    expect(hook.result.current.run).toEqual(run);
    act(() =>
      mocks.listener?.({
        sessionId: session.id,
        ...run,
        type: "text_delta",
        data: { delta: "Answer", messageId: "reply" },
      }),
    );
    // Words are put on screen with the next animation frame.
    await waitFor(() =>
      expect(hook.result.current.stream?.content).toBe("Answer"),
    );
  });

  it("does not send the Enter that confirms an input-method candidate", async () => {
    await openConversation();
    fireEvent.change(composer(), { target: { value: "にほんご" } });
    fireEvent.keyDown(composer(), { key: "Enter", keyCode: 229 });
    fireEvent.keyDown(composer(), { key: "Enter", isComposing: true });
    await act(async () => undefined);
    expect(mocks.send).not.toHaveBeenCalled();
    expect(composer()).toHaveValue("にほんご");
    fireEvent.keyDown(composer(), { key: "Enter", keyCode: 13 });
    await waitFor(() =>
      expect(mocks.send).toHaveBeenCalledWith(
        expect.objectContaining({ text: "にほんご" }),
      ),
    );
  });

  it("shows only an assistant reply from the final message event", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "message",
        data: {
          message: {
            id: "internal",
            role: "tool",
            content: "assistant_request",
            createdAt: 1,
          } as unknown as AssistantMessage,
        },
      }),
    );
    expect(document.body).not.toHaveTextContent("assistant_request");
    expect(screen.getByText("Working on your request")).toBeVisible();
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "message",
        data: {
          message: {
            id: "reply",
            role: "assistant",
            content: "Final answer",
            status: "completed",
            createdAt: 2,
          },
        },
      }),
    );
    expect(await screen.findByText("Final answer")).toBeVisible();
  });

  it("keeps the run stoppable when an error arrives without its run end", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "error",
        data: { code: "assistant_run_timeout" },
      }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The reply took too long and was stopped. Please try again.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(mocks.stop).toHaveBeenCalledWith(
      "session-a",
      sent.runId,
      sent.operationId,
    );
  });
});

describe("conversation cost", () => {
  // The conversation's usage is the label of the header's menu.
  const usageLine = async () => {
    await openConversationMenu();
    return screen.queryByText(/^This conversation: /);
  };

  it("shows a saved conversation's tokens and estimated cost", async () => {
    current.usage = {
      inputTokens: 1234,
      outputTokens: 340,
      cacheReadTokens: 0,
      cacheWriteTokens: 0,
      estimatedCostUsd: "0.0123",
      billedCostUsd: null,
      modelRequests: 2,
    };
    await openConversation();
    expect(await usageLine()).toHaveTextContent(
      "Input 1.2K · Output 340 tokens · Estimated cost ≈$0.012",
    );
  });

  it("adds what a title written after the reply cost", async () => {
    current.usage = {
      inputTokens: 1234,
      outputTokens: 340,
      estimatedCostUsd: "0.0123",
      modelRequests: 1,
    };
    await openConversation();
    expect(await usageLine()).toHaveTextContent("Input 1.2K");
    const titled = (usage: AssistantSessionDetail["usage"]) =>
      act(() =>
        mocks.listener?.({
          sessionId: "session-a",
          runId: "title-job",
          operationId: "title-job",
          type: "session",
          data: { session: current.session, usage },
        }),
      );
    titled({
      inputTokens: 1434,
      outputTokens: 357,
      estimatedCostUsd: "0.0125",
      modelRequests: 2,
    });
    expect(await usageLine()).toHaveTextContent(
      "Input 1.4K · Output 357 tokens · Estimated cost ≈$0.013",
    );
    // A title request that got no answer may have been billed.
    titled({
      inputTokens: 1434,
      outputTokens: 357,
      estimatedCostUsd: null,
      usageCoverage: "incomplete",
      modelRequests: 2,
    });
    expect(await usageLine()).toHaveTextContent("Cost unavailable");
  });

  it.each([
    [
      "a request that may have been billed",
      {
        inputTokens: 900,
        outputTokens: 20,
        estimatedCostUsd: null,
        usageCoverage: "incomplete" as const,
        modelRequests: 1,
      },
    ],
    [
      "a model without a price",
      {
        inputTokens: 900,
        outputTokens: 20,
        estimatedCostUsd: null,
        modelRequests: 1,
      },
    ],
    [
      "a reply stopped before it reported usage",
      { usageCoverage: "incomplete" as const },
    ],
  ])("says the cost is unavailable after %s, never $0", async (_, usage) => {
    current.usage = usage;
    await openConversation();
    expect(await usageLine()).toHaveTextContent("Cost unavailable");
    expect(await usageLine()).not.toHaveTextContent("$");
  });

  it.each([
    // searchCount counts billed search calls: one search can make two.
    [2, "en", "Estimated cost ≈$0.040 incl. 2 search charges"],
    [1, "en", "Estimated cost ≈$0.040 incl. 1 search charge"],
    [2, "ja", "推定コスト ≈$0.040（検索料金 2 回分を含む）"],
    [1, "ja", "推定コスト ≈$0.040（検索料金 1 回分を含む）"],
    [2, "zh", "预估成本 ≈$0.040（含 2 次搜索计费）"],
    [1, "zh", "预估成本 ≈$0.040（含 1 次搜索计费）"],
  ])(
    "names the search charges a saved cost includes, for a count of %i, in %s",
    async (searchCount, language, expected) => {
      current.usage = {
        inputTokens: 1234,
        outputTokens: 340,
        estimatedCostUsd: "0.0402",
        searchCount,
        searchCostUsd: "0.028",
        modelRequests: 2,
      };
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await i18n.changeLanguage(language);
      render(page());
      await userEvent.click(
        await screen.findByRole("button", { name: /My conversation/ }),
      );
      await userEvent.click(
        await screen.findByRole("button", {
          name: i18n.t("assistant.conversationActions"),
        }),
      );
      // After the tokens, on the same line.
      const line = await screen.findByText(expected, { exact: false });
      expect(line.textContent?.endsWith(` · ${expected}`)).toBe(true);
    },
  );

  it("says only that the cost is unavailable when a search's outcome is unknown", async () => {
    current.usage = {
      inputTokens: 900,
      outputTokens: 20,
      estimatedCostUsd: null,
      searchCount: 1,
      searchCostUsd: null,
      usageCoverage: "incomplete",
      modelRequests: 1,
    };
    await openConversation();
    expect(await usageLine()).toHaveTextContent(
      "Input 900 · Output 20 tokens · Cost unavailable",
    );
    expect(await usageLine()).not.toHaveTextContent(/search|\$/);
  });

  it("says nothing about cost before the first request", async () => {
    await openConversation();
    expect(await usageLine()).toBeNull();
    expect(screen.queryByText(/Cost/)).toBeNull();
  });

  it("shows running tokens without a cost while a reply runs, then the saved outcome", async () => {
    current.usage = {
      inputTokens: 100,
      outputTokens: 10,
      estimatedCostUsd: "0.01",
      modelRequests: 1,
    };
    await openConversation();
    expect(await usageLine()).toHaveTextContent("Estimated cost ≈$0.010");
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "usage",
        data: {
          usage: {
            inputTokens: 300,
            outputTokens: 50,
            estimatedCostUsd: null,
            billedCostUsd: null,
            modelRequests: 1,
          },
        },
      }),
    );
    expect(await usageLine()).toHaveTextContent("Input 300 · Output 50 tokens");
    expect(await usageLine()).not.toHaveTextContent(/Cost|\$/);
    // The user stops it: the host marks the cost unknown.
    current.usage = {
      inputTokens: 300,
      outputTokens: 50,
      estimatedCostUsd: null,
      usageCoverage: "incomplete",
      modelRequests: 1,
    };
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "run_end",
        data: { stopped: true, status: "stopped" },
      }),
    );
    await waitFor(async () =>
      expect(await usageLine()).toHaveTextContent(
        "Input 300 · Output 50 tokens · Cost unavailable",
      ),
    );
  });
});

describe("web search", () => {
  // The composer's search menu: "Web search" while off, the provider's name
  // while on.
  const toggle = () => screen.getByRole("combobox", { name: "Web search" });
  const isOn = (on: boolean) =>
    expect(toggle()).toHaveTextContent(on ? "Ofox search" : "Web search");
  // Turn search on (through Ofox) or off, from whatever it is now.
  const flip = async () => {
    const on = !toggle().textContent?.includes("Web search");
    await userEvent.click(toggle());
    await userEvent.click(
      await screen.findByRole("option", {
        name: on ? /^Off/ : /^Ofox search/,
      }),
    );
  };

  it("turns web search on and off for the open conversation", async () => {
    await openConversation();
    isOn(false);
    await flip();
    await waitFor(() => isOn(true));
    expect(mocks.updateSession).toHaveBeenLastCalledWith({
      sessionId: "session-a",
      webSearch: true,
      expectedOwner: capabilities.owner,
      expectedGeneration: capabilities.authorityGeneration,
    });
    await flip();
    await waitFor(() => isOn(false));
    expect(mocks.updateSession).toHaveBeenLastCalledWith(
      expect.objectContaining({ sessionId: "session-a", webSearch: false }),
    );
  });

  it("shows a conversation's saved setting", async () => {
    current.session.webSearch = true;
    await openConversation();
    isOn(true);
  });

  it.each([
    [
      "en",
      "About $0.014–$0.028 per search, plus a little for its tokens. Up to 6 searches per reply; one search can bring back several sources.",
    ],
    [
      "ja",
      "検索 1 回あたり約 $0.014〜$0.028（別途わずかなトークン料金）。1 回の返信で検索は最大 6 回で、1 回の検索で複数の出典が見つかることがあります。",
    ],
    [
      "zh",
      "每次搜索约 $0.014–$0.028，另加少量 Token 费用。每次回复最多搜索 6 次，一次搜索可能带回多个来源。",
    ],
  ])(
    "always describes what a search may cost, one or two billed calls, and how many a reply makes at most, and says it in a tooltip, in %s",
    async (language, price) => {
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await i18n.changeLanguage(language);
      render(page());
      await userEvent.click(
        await screen.findByRole("button", { name: /My conversation/ }),
      );
      const menu = await screen.findByRole("combobox", {
        name: language === "en" ? "Web search" : /Web|联网/,
      });
      await waitFor(() => expect(menu).toBeEnabled());
      // Described to assistive tech by text that is not shown...
      expect(menu).toHaveAccessibleDescription(price);
      expect(screen.queryByRole("tooltip")).toBeNull();
      // ...and shown in a tooltip that focus opens.
      act(() => menu.focus());
      expect(await screen.findByRole("tooltip")).toHaveTextContent(price);
      await userEvent.click(menu);
      await userEvent.click(
        await screen.findByRole("option", { name: /^Ofox/ }),
      );
      await waitFor(() => expect(menu).toHaveTextContent("Ofox"));
      expect(menu).toHaveAccessibleDescription(price);
    },
  );

  it("keeps the price note out of what is shown under the composer", async () => {
    await openConversation();
    const footer = composer().closest("footer") as HTMLElement;
    // Its words are there for assistive tech only.
    expect(within(footer).getByText(/per search/)).toHaveClass("sr-only");
    expect(
      within(footer).getByRole("combobox", { name: "Web search" }),
    ).toHaveAccessibleDescription(/per search/);
  });

  it("explains on hover why web search is off, though its switch can't be pressed", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      search: { available: false, unitPriceUsd: null, model: null },
    });
    await openConversation();
    expect(toggle()).toBeDisabled();
    await userEvent.hover(toggle().parentElement as HTMLElement);
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Web search is unavailable right now. Replies use the model's own knowledge.",
    );
  });

  it("starts the first conversation with web search when it was turned on before the first message", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await waitFor(() => expect(toggle()).toBeEnabled());
    await flip();
    isOn(true);
    expect(mocks.createSession).not.toHaveBeenCalled();
    expect(mocks.updateSession).not.toHaveBeenCalled();
    mocks.createSession.mockImplementation(async (request) => ({
      ...session,
      ...request,
    }));
    await userEvent.type(composer(), "What's new today?");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() =>
      expect(mocks.createSession).toHaveBeenCalledWith({
        modelId: "balanced",
        webSearch: true,
      }),
    );
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    isOn(true);
  });

  it("leaves web search off in a new conversation until the switch is used", async () => {
    current.session.webSearch = true;
    await openConversation();
    mocks.createSession.mockImplementation(async (request) => ({
      ...session,
      id: "session-b",
      ...request,
    }));
    await userEvent.click(
      screen.getByRole("button", { name: "New conversation" }),
    );
    await waitFor(() =>
      expect(mocks.createSession).toHaveBeenCalledWith({
        modelId: "balanced",
        webSearch: false,
      }),
    );
    isOn(false);
  });

  describe("for a new conversation", () => {
    const newConversation = async () => {
      mocks.createSession.mockImplementation(async (request) => ({
        ...session,
        id: "session-b",
        ...request,
      }));
      await userEvent.click(
        screen.getByRole("button", { name: "New conversation" }),
      );
    };

    it.each([true, false])(
      "starts with the last choice made on the switch (%s)",
      async (on) => {
        current.session.webSearch = !on;
        await openConversation();
        await flip();
        await waitFor(() => isOn(on));
        await newConversation();
        await waitFor(() =>
          expect(mocks.createSession).toHaveBeenCalledWith({
            modelId: "balanced",
            webSearch: on,
          }),
        );
        isOn(on);
      },
    );

    it("does not take a refused change as the last choice", async () => {
      await openConversation();
      mocks.updateSession.mockRejectedValueOnce(
        "assistant_storage_unavailable",
      );
      await flip();
      await screen.findByRole("alert");
      isOn(false);
      await newConversation();
      await waitFor(() =>
        expect(mocks.createSession).toHaveBeenCalledWith({
          modelId: "balanced",
          webSearch: false,
        }),
      );
      isOn(false);
    });

    it("starts with search off again once the account changed", async () => {
      await openConversation();
      await flip();
      await waitFor(() => isOn(true));
      act(() => mocks.auth?.("expired"));
      act(() => mocks.auth?.("restored"));
      await screen.findByRole("button", { name: /My conversation/ });
      await waitFor(() => expect(toggle()).toBeEnabled());
      isOn(false);
      // Leaving a conversation for a new one starts from the last choice:
      // the old account's must be gone, not only the switch's state.
      await userEvent.click(
        screen.getByRole("button", { name: /My conversation/ }),
      );
      await waitFor(() => expect(composer()).toBeEnabled());
      await newConversation();
      await waitFor(() =>
        expect(mocks.createSession).toHaveBeenCalledWith({
          modelId: "balanced",
          webSearch: false,
        }),
      );
    });
  });

  it("can be changed while a reply runs, which goes on", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    expect(toggle()).toBeEnabled();
    await flip();
    await waitFor(() => isOn(true));
    expect(mocks.stop).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Stop" })).toBeVisible();
  });

  describe("for the reply being written", () => {
    const skipped =
      "Web search was unavailable for this reply, so it uses the model's own knowledge.";
    const nextMessage = "Your web search change applies to your next message.";
    async function sendWithSearch(on: boolean, got: boolean) {
      current.session.webSearch = on;
      await openConversation();
      await userEvent.type(composer(), "What's new?");
      await userEvent.click(screen.getByRole("button", { name: "Send" }));
      await screen.findByRole("button", { name: "Stop" });
      const sent = mocks.send.mock.calls[0][0];
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "run_start",
          data: { messageId: "reply", webSearch: got },
        }),
      );
      return sent;
    }
    const end = (sent: AssistantRunRef & { sessionId: string }) => {
      current = {
        ...current,
        messages: [
          { id: "q", role: "user", content: "What's new?", createdAt: 1 },
          {
            id: "reply",
            role: "assistant",
            content: "Nothing yet.",
            status: "completed",
            createdAt: 2,
            runId: sent.runId,
          },
        ],
      };
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "run_end",
          data: { stopped: false, status: "completed" },
        }),
      );
    };

    it("says it ran without web search when search was unavailable", async () => {
      const sent = await sendWithSearch(true, false);
      expect(screen.getByText(skipped)).toBeVisible();
      expect(screen.queryByText(nextMessage)).toBeNull();
      end(sent);
      expect(await screen.findByText("Nothing yet.")).toBeVisible();
      await waitFor(() =>
        expect(screen.queryByRole("button", { name: "Stop" })).toBeNull(),
      );
      expect(
        within(screen.getByRole("article", { name: "Assistant" })).getByText(
          skipped,
        ),
      ).toBeVisible();
    });

    it.each([
      [true, true],
      [false, false],
    ])(
      "says nothing more when the reply got what was asked (search on: %s)",
      async (on, got) => {
        const sent = await sendWithSearch(on, got);
        act(() =>
          mocks.listener?.({
            ...sent,
            type: "text_delta",
            data: { delta: "Working on it", messageId: "reply" },
          }),
        );
        expect(await screen.findByText("Working on it")).toBeVisible();
        expect(screen.queryByText(skipped)).toBeNull();
        expect(screen.queryByText(nextMessage)).toBeNull();
      },
    );

    it.each([
      ["on", false, false],
      ["off", true, true],
    ])(
      "says turning search %s while it runs applies to the next message",
      async (_, on, got) => {
        const sent = await sendWithSearch(on, got);
        await flip();
        expect(await screen.findByText(nextMessage)).toBeVisible();
        await flip();
        await waitFor(() => expect(screen.queryByText(nextMessage)).toBeNull());
        await flip();
        expect(await screen.findByText(nextMessage)).toBeVisible();
        end(sent);
        await waitFor(() =>
          expect(screen.queryByRole("button", { name: "Stop" })).toBeNull(),
        );
        expect(screen.queryByText(nextMessage)).toBeNull();
      },
    );

    it("needs no next-message note for turning off search the reply never got", async () => {
      await sendWithSearch(true, false);
      await flip();
      await waitFor(() => isOn(false));
      expect(screen.queryByText(nextMessage)).toBeNull();
    });

    it("still says so after another conversation was open", async () => {
      const other = {
        ...session,
        id: "session-b",
        title: "Other conversation",
      };
      mocks.listSessions.mockResolvedValue(listOf([current.session, other]));
      const sent = await sendWithSearch(true, false);
      end(sent);
      await screen.findByText("Nothing yet.");
      const saved = current;
      mocks.getSession.mockImplementation(async (id: string) =>
        id === other.id ? { ...saved, session: other, messages: [] } : saved,
      );
      await userEvent.click(
        screen.getByRole("button", { name: /Other conversation/ }),
      );
      await userEvent.click(
        screen.getByRole("button", { name: /My conversation/ }),
      );
      expect(await screen.findByText("Nothing yet.")).toBeVisible();
      expect(screen.getByText(skipped)).toBeVisible();
    });
  });

  it("shows a search's sources as they arrive, and the saved ones once the reply ends", async () => {
    current.session.webSearch = true;
    await openConversation();
    await userEvent.type(composer(), "What's new in Pi?");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    const notes = {
      id: "s1",
      title: "Pi release notes",
      url: "https://pi.dev/releases",
      excerpt: "Pi 2 is out.",
    };
    const changelog = {
      id: "s2",
      title: "Pi changelog",
      url: "https://pi.dev/changelog",
      excerpt: "",
    };
    const search = { messageId: "reply", name: "web_search", toolCallId: "c1" };
    act(() => {
      mocks.listener?.({
        ...sent,
        type: "tool_start",
        data: { ...search, args: { query: "pi release" } },
      });
      mocks.listener?.({
        ...sent,
        type: "sources",
        data: { messageId: "reply", sources: [notes] },
      });
    });
    // Nothing written yet cites them: they are offered behind a disclosure.
    expect(screen.getByRole("button", { name: "Show 1 source" })).toBeVisible();
    // Each event holds all of the reply's sources so far.
    act(() => {
      mocks.listener?.({
        ...sent,
        type: "sources",
        data: { messageId: "reply", sources: [notes, changelog] },
      });
      mocks.listener?.({
        ...sent,
        type: "text_delta",
        data: {
          messageId: "reply",
          delta: "Pi 2 is out ([notes](https://pi.dev/releases)).",
        },
      });
      mocks.listener?.({
        ...sent,
        type: "tool_end",
        data: { ...search, success: true, code: null },
      });
    });
    expect(
      within(screen.getByRole("list", { name: "Sources" }))
        .getAllByRole("button")
        .map((link) => link.textContent),
    ).toEqual(["1. Pi release notes pi.dev"]);
    expect(screen.getByRole("button", { name: "1 more source" })).toBeVisible();
    current = {
      ...current,
      messages: [
        { id: "q", role: "user", content: "What's new in Pi?", createdAt: 1 },
        {
          id: "reply",
          role: "assistant",
          content:
            "Pi 2 is out ([notes](https://pi.dev/releases), [log](https://pi.dev/changelog)).",
          status: "completed",
          createdAt: 2,
          sources: [notes, changelog],
        },
      ],
    };
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "run_end",
        data: { stopped: false, status: "completed" },
      }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Stop" })).toBeNull(),
    );
    await waitFor(() =>
      expect(screen.getByRole("link", { name: "log" })).toBeVisible(),
    );
    expect(screen.getAllByRole("list", { name: "Sources" })).toHaveLength(1);
    expect(
      within(
        screen.getByRole("region", { name: "Assistant conversation" }),
      ).queryByRole("button", { expanded: false, name: /sources?$/ }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "2. Pi changelog pi.dev" }),
    ).toBeVisible();
  });

  it("says what the reply is doing while a tool runs, never naming the tool", async () => {
    current.session.webSearch = true;
    await openConversation();
    await userEvent.type(composer(), "Compare these pages");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    // The progress lines on screen (each message's copy button has a
    // status of its own).
    const status = () =>
      [
        "Working on your request",
        "Searching the web…",
        "Reading a page…",
        "Reading a file…",
      ].filter((text) => screen.queryByText(text));
    const tool = (name: string, toolCallId: string) => ({
      messageId: "reply",
      name,
      toolCallId,
    });
    const start = (name: string, id: string, args = {}) =>
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "tool_start",
          data: { ...tool(name, id), args },
        }),
      );
    const end = (name: string, id: string, code: string | null = null) =>
      act(() =>
        mocks.listener?.({
          ...sent,
          type: "tool_end",
          data: { ...tool(name, id), success: code === null, code },
        }),
      );
    start("web_search", "c1", { query: "pi release" });
    expect(status()).toEqual(["Searching the web…"]);
    end("web_search", "c1", "search_failed");
    expect(status()).toEqual(["Working on your request"]);
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "text_delta",
        data: { delta: "Let me read them.", messageId: "reply" },
      }),
    );
    start("web_fetch", "c2", { url: "https://pi.dev/" });
    expect(status()).toEqual(["Reading a page…"]);
    start("read_attachment", "c3", { id: "file-1" });
    expect(status()).toEqual(["Reading a file…"]);
    end("read_attachment", "c3");
    expect(status()).toEqual(["Reading a page…"]);
    end("web_fetch", "c2");
    expect(status()).toEqual(["Working on your request"]);
    // An unknown tool keeps the safe generic task status.
    start("shell_exec", "c4");
    expect(status()).toEqual(["Working on your request"]);
    for (const internal of [
      "web_search",
      "web_fetch",
      "read_attachment",
      "shell_exec",
      "search_failed",
    ])
      expect(document.body).not.toHaveTextContent(internal);
    // A run that ends while a tool still runs leaves no progress behind.
    start("web_search", "c5");
    expect(status()).toEqual(["Searching the web…"]);
    current = {
      ...current,
      messages: [
        { id: "q", role: "user", content: "Compare these pages", createdAt: 1 },
        {
          id: "reply",
          role: "assistant",
          content: "Let me read them.",
          status: "stopped",
          createdAt: 2,
        },
      ],
    };
    act(() =>
      mocks.listener?.({
        ...sent,
        type: "run_end",
        data: { stopped: true, status: "stopped" },
      }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Stop" })).toBeNull(),
    );
    expect(status()).toEqual([]);
  });

  it("says why a change was refused and keeps the saved setting", async () => {
    await openConversation();
    mocks.updateSession.mockRejectedValueOnce("assistant_storage_unavailable");
    await flip();
    expect(await screen.findByRole("alert")).not.toHaveTextContent(
      "assistant_",
    );
    isOn(false);
  });

  it("ignores the progress, sources and search flag of a run this view does not follow", async () => {
    current.session.webSearch = true;
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const other = { ...mocks.send.mock.calls[0][0], runId: "another-run" };
    act(() => {
      mocks.listener?.({
        ...other,
        type: "run_start",
        data: { messageId: "reply", webSearch: false },
      });
      mocks.listener?.({
        ...other,
        type: "tool_start",
        data: {
          messageId: "reply",
          name: "web_search",
          toolCallId: "c1",
          args: { query: "x" },
        },
      });
      mocks.listener?.({
        ...other,
        type: "sources",
        data: {
          messageId: "reply",
          sources: [
            {
              id: "s1",
              title: "Elsewhere",
              url: "https://a.example/",
              excerpt: "",
            },
          ],
        },
      });
    });
    expect(screen.queryByText("Searching the web…")).toBeNull();
    expect(screen.queryByRole("list", { name: "Sources" })).toBeNull();
    expect(screen.queryByRole("button", { name: /source/ })).toBeNull();
    expect(screen.queryByText(/Web search was unavailable/)).toBeNull();
    expect(screen.getByText("Working on your request")).toBeVisible();
  });

  it("can't be turned on, and says why, when search is unavailable", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      search: {
        available: false,
        unitPriceUsd: null,
        model: "openai/gpt-5-nano",
      },
    });
    await openConversation();
    expect(toggle()).toBeDisabled();
    expect(toggle()).toHaveAccessibleDescription(
      "Web search is unavailable right now. Replies use the model's own knowledge.",
    );
    expect(
      screen.getByText(
        "Web search is unavailable right now. Replies use the model's own knowledge.",
      ),
    ).toBeVisible();
    expect(document.body).not.toHaveTextContent("per search");
  });

  it.each([
    [
      "is unavailable",
      { available: false, unitPriceUsd: null, model: "openai/gpt-5-nano" },
    ],
    ["is unknown to the backend", undefined],
  ])(
    "can still be turned off, never on, while search %s",
    async (_, search) => {
      mocks.bootstrap.mockResolvedValue({ ...capabilities, search });
      current.session.webSearch = true;
      await openConversation();
      isOn(true);
      expect(toggle()).toBeEnabled();
      await flip();
      await waitFor(() => isOn(false));
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({ sessionId: "session-a", webSearch: false }),
      );
      expect(toggle()).toBeDisabled();
    },
  );

  describe("the switch's look", () => {
    const lit = () => expect(toggle()).toHaveClass("bg-brand-soft");
    const unlit = () => expect(toggle()).not.toHaveClass("bg-brand-soft");

    it("is lit while search is on and offered, and plain while it is off", async () => {
      await openConversation();
      unlit();
      await flip();
      await waitFor(() => isOn(true));
      lit();
    });

    it.each([
      [
        "is unavailable",
        { available: false, unitPriceUsd: null, model: "openai/gpt-5-nano" },
      ],
      ["is unknown to the backend", undefined],
    ])(
      "is not lit while search %s, though the saved setting is on and can be turned off",
      async (_, search) => {
        mocks.bootstrap.mockResolvedValue({ ...capabilities, search });
        current.session.webSearch = true;
        await openConversation();
        isOn(true);
        expect(toggle()).toBeEnabled();
        unlit();
        await flip();
        await waitFor(() => isOn(false));
        expect(mocks.updateSession).toHaveBeenLastCalledWith(
          expect.objectContaining({ webSearch: false }),
        );
      },
    );

    it("is lit for a conversation saved with search on while search is offered", async () => {
      current.session.webSearch = true;
      await openConversation();
      lit();
    });
  });

  it("can be turned off before the first message while search is unavailable", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    function Refresh() {
      const shell = useShell();
      return (
        <>
          <button onClick={() => shell.setActive("assistant")}>
            Open assistant
          </button>
          <button onClick={() => void shell.refresh()}>
            Refresh assistant
          </button>
        </>
      );
    }
    render(
      <ShellProvider openSettings={() => undefined}>
        <Refresh />
        <AssistantPage />
      </ShellProvider>,
    );
    await waitFor(() => expect(toggle()).toBeEnabled());
    await flip();
    isOn(true);
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      search: {
        available: false,
        unitPriceUsd: null,
        model: "openai/gpt-5-nano",
      },
    });
    await userEvent.click(
      screen.getByRole("button", { name: "Open assistant" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Refresh assistant" }),
    );
    await waitFor(() =>
      expect(screen.getByText(/Web search is unavailable/)).toBeVisible(),
    );
    expect(mocks.bootstrap).toHaveBeenLastCalledWith(true);
    await flip();
    isOn(false);
    expect(toggle()).toBeDisabled();
  });

  it("can't be changed for a conversation that hasn't loaded", async () => {
    mocks.getSession.mockRejectedValue("assistant_storage_unavailable");
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await screen.findByRole("alert");
    expect(toggle()).toBeDisabled();
    expect(mocks.updateSession).not.toHaveBeenCalled();
  });

  it("takes a backend that says nothing about search as search unavailable", async () => {
    const { search: _, ...older } = capabilities;
    mocks.bootstrap.mockResolvedValue(older);
    await openConversation();
    expect(toggle()).toBeDisabled();
    expect(
      screen.getByText(
        "Web search is unavailable right now. Replies use the model's own knowledge.",
      ),
    ).toBeVisible();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
  });

  describe("with Exa's free search", () => {
    const withProvider = (
      provider: "ofox" | "exa",
      search: Partial<NonNullable<typeof capabilities.search>> = {},
    ) =>
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        search: { ...capabilities.search, ...search, provider },
      });
    const choose = async (name: RegExp) => {
      await userEvent.click(toggle());
      await userEvent.click(await screen.findByRole("option", { name }));
    };
    const identity = {
      expectedOwner: capabilities.owner,
      expectedGeneration: capabilities.authorityGeneration,
    };

    it("is not offered by a backend that reports no provider", async () => {
      await openConversation();
      await userEvent.click(toggle());
      await screen.findByRole("option", { name: /^Ofox search/ });
      expect(screen.queryByRole("option", { name: /Exa/ })).toBeNull();
    });

    it("saves the account's provider and turns search on, then off", async () => {
      withProvider("ofox");
      await openConversation();
      await choose(/^Exa free search/);
      await waitFor(() => expect(toggle()).toHaveTextContent("Exa search"));
      expect(mocks.setSearchProvider).toHaveBeenCalledWith({
        provider: "exa",
        ...identity,
      });
      expect(mocks.updateSession).toHaveBeenLastCalledWith({
        sessionId: "session-a",
        webSearch: true,
        ...identity,
      });
      expect(toggle()).toHaveClass("bg-brand-soft");
      // Exa's terms are said where it is chosen.
      expect(toggle()).toHaveAccessibleDescription(/queries go to Exa/);
      await choose(/^Off/);
      await waitFor(() => expect(toggle()).toHaveTextContent("Web search"));
      expect(mocks.setSearchProvider).toHaveBeenCalledTimes(1);
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({ webSearch: false }),
      );
    });

    it("changes only the provider while search is already on", async () => {
      withProvider("exa");
      current.session.webSearch = true;
      await openConversation();
      expect(toggle()).toHaveTextContent("Exa search");
      await choose(/^Ofox search/);
      await waitFor(() => expect(toggle()).toHaveTextContent("Ofox search"));
      expect(mocks.setSearchProvider).toHaveBeenCalledWith({
        provider: "ofox",
        ...identity,
      });
      expect(mocks.updateSession).not.toHaveBeenCalled();
    });

    it("stays offered while Ofox search is unavailable, which says why", async () => {
      withProvider("ofox", { available: false, unitPriceUsd: null });
      await openConversation();
      expect(toggle()).toBeEnabled();
      expect(toggle()).toHaveAccessibleDescription(
        "Ofox search is unavailable right now; Exa's free search still works.",
      );
      await userEvent.click(toggle());
      expect(
        await screen.findByRole("option", { name: /^Ofox search/ }),
      ).toHaveAttribute("aria-disabled", "true");
      expect(
        screen.getByRole("option", { name: /^Ofox search/ }),
      ).toHaveTextContent("Unavailable right now");
      await userEvent.click(
        screen.getByRole("option", { name: /^Exa free search/ }),
      );
      await waitFor(() => expect(toggle()).toHaveTextContent("Exa search"));
    });

    it("leaves search off when the provider could not be saved", async () => {
      withProvider("ofox");
      mocks.setSearchProvider.mockRejectedValueOnce(
        "assistant_storage_unavailable",
      );
      await openConversation();
      await choose(/^Exa free search/);
      expect(await screen.findByRole("alert")).not.toHaveTextContent(
        "assistant_",
      );
      expect(toggle()).toHaveTextContent("Web search");
      expect(mocks.updateSession).not.toHaveBeenCalled();
    });

    it.each([
      [
        "search_rate_limited",
        "Exa's free search reached its limit for this network, so this reply did not search the web.",
      ],
      [
        "search_blocked",
        "Exa refused a free search from this network (it needs a direct IPv4 connection, not a proxy or IPv6), so this reply did not search the web.",
      ],
    ])(
      "says under a reply when Exa refused its search (%s), with a way to Ofox search",
      async (code, note) => {
        withProvider("exa");
        current.session.webSearch = true;
        await openConversation();
        await userEvent.type(composer(), "What's new?");
        await userEvent.click(screen.getByRole("button", { name: "Send" }));
        await screen.findByRole("button", { name: "Stop" });
        const sent = mocks.send.mock.calls[0][0];
        act(() => {
          mocks.listener?.({
            ...sent,
            type: "run_start",
            data: {
              messageId: "reply",
              webSearch: true,
              searchProvider: "exa",
            },
          });
          mocks.listener?.({
            ...sent,
            type: "tool_end",
            data: {
              messageId: "reply",
              name: "web_search",
              toolCallId: "c1",
              success: false,
              code,
            },
          });
        });
        expect(await screen.findByText(note)).toBeVisible();
        await userEvent.click(
          screen.getByRole("button", { name: "Use Ofox search" }),
        );
        expect(mocks.setSearchProvider).toHaveBeenCalledWith({
          provider: "ofox",
          ...identity,
        });
        await waitFor(() =>
          expect(
            screen.queryByRole("button", { name: "Use Ofox search" }),
          ).toBeNull(),
        );
        expect(toggle()).toHaveTextContent("Ofox search");
        expect(screen.getByText(note)).toBeVisible();
      },
    );
  });
});

describe("assistant key and authority", () => {
  it("stops saying a key will be created once the first message is sent", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      key: { status: "missing" },
    });
    await openConversation();
    const hint =
      "Your first message creates a dedicated Ofox API key for the assistant.";
    expect(screen.getByText(hint)).toBeVisible();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    await waitFor(() => expect(screen.queryByText(hint)).toBeNull());
  });

  it("reads the authority again when the backend says it moved on, and writes with the new one", async () => {
    mocks.bootstrap
      .mockResolvedValueOnce(capabilities)
      .mockResolvedValue({ ...capabilities, authorityGeneration: 2 });
    mocks.updateSession.mockRejectedValueOnce("assistant_identity_changed");
    await openConversation();
    const rename = async () => {
      const title = await startRename();
      await userEvent.type(title, "!{Enter}");
    };
    await rename();
    await waitFor(() => expect(mocks.bootstrap).toHaveBeenCalledTimes(2));
    // The refused save leaves the field open; Escape drops it.
    await userEvent.keyboard("{Escape}");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The account or region changed. Please try again.",
    );
    await rename();
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({ expectedGeneration: 2 }),
      ),
    );
  });
});

describe("sign-in changes", () => {
  it("lists nothing for a background run that ends after sign-in expired, and again once it is restored", async () => {
    const running = {
      ...session,
      activeRun: { runId: "bg-run", operationId: "bg-op" },
    };
    mocks.listSessions.mockResolvedValue(listOf([running]));
    render(page());
    const list = await screen.findByRole("list", { name: "Conversations" });
    await within(list).findByText("Replying…");
    act(() => mocks.auth?.("expired"));
    const listed = mocks.listSessions.mock.calls.length;
    // The backend ends the account's runs when sign-in expires.
    const runEnd: AssistantEvent = {
      sessionId: session.id,
      runId: "bg-run",
      operationId: "bg-op",
      type: "run_end",
      data: { stopped: true, status: "stopped" },
    };
    act(() => mocks.listener?.(runEnd));
    await act(async () => undefined);
    expect(mocks.listSessions).toHaveBeenCalledTimes(listed);
    expect(within(list).queryByText("My conversation")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();

    act(() => mocks.auth?.("restored"));
    await within(list).findByText("Replying…");
    mocks.listSessions.mockResolvedValue(listOf([session]));
    act(() => mocks.listener?.(runEnd));
    await waitFor(() =>
      expect(within(list).queryByText("Replying…")).toBeNull(),
    );
  });

  it("reads the authority once more when sign-in completes during the first read", async () => {
    // ofox-auth-restored arrives before the sign-in has finished: the first
    // read can be refused as the backend moves its authority on.
    mocks.bootstrap
      .mockRejectedValueOnce("assistant_identity_changed")
      .mockResolvedValue({ ...capabilities, authorityGeneration: 2 });
    await openConversation();
    expect(mocks.bootstrap).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("saves a refused draft again under the new authority without an error", async () => {
    mocks.bootstrap
      .mockResolvedValueOnce(capabilities)
      .mockResolvedValue({ ...capabilities, authorityGeneration: 2 });
    mocks.updateSession.mockRejectedValueOnce("assistant_identity_changed");
    await openConversation();
    await userEvent.type(composer(), "Kept draft");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({
          draft: "Kept draft",
          expectedGeneration: 2,
        }),
      ),
    );
    expect(current.session.draft).toBe("Kept draft");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("never sends a message again by itself after the authority moved on", async () => {
    mocks.bootstrap
      .mockResolvedValueOnce(capabilities)
      .mockResolvedValue({ ...capabilities, authorityGeneration: 2 });
    mocks.send.mockRejectedValueOnce("assistant_identity_changed");
    await openConversation();
    await userEvent.type(composer(), "Paid question");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The account or region changed. Please try again.",
    );
    await waitFor(() => expect(mocks.bootstrap).toHaveBeenCalledTimes(2));
    expect(mocks.send).toHaveBeenCalledOnce();
    expect(composer()).toHaveValue("Paid question");
  });

  it("drops the conversation and draft when sign-in expires, and reloads when it is restored", async () => {
    await openConversation();
    await userEvent.type(composer(), "Private draft");
    expect(mocks.bootstrap).toHaveBeenCalledTimes(1);
    act(() => mocks.auth?.("expired"));
    expect(composer()).toHaveValue("");
    expect(composer()).toBeDisabled();
    expect(
      screen.queryByRole("button", { name: /My conversation/ }),
    ).not.toBeInTheDocument();
    act(() => mocks.auth?.("restored"));
    await waitFor(() => expect(mocks.bootstrap).toHaveBeenCalledTimes(2));
    expect(
      await screen.findByRole("button", { name: /My conversation/ }),
    ).toBeVisible();
    expect(composer()).toHaveValue("");
    expect(mocks.updateSession).not.toHaveBeenCalledWith(
      expect.objectContaining({ draft: "Private draft" }),
    );
  });

  it("drops the composer's files when sign-in expires, and shows only the saved ones once restored", async () => {
    const file: AssistantAttachment = {
      id: "file-1",
      name: "private.pdf",
      mimeType: "application/pdf",
      sizeBytes: 2048,
      status: "ready",
      reason: null,
      previewUrl: null,
      details: null,
    };
    const files = () =>
      within(composer().closest("footer") as HTMLElement).queryByRole("list", {
        name: "Attached files",
      });
    await openConversation();
    mocks.pickAttachments.mockResolvedValueOnce([file]);
    await choosePlus("Add images and files");
    await waitFor(() => expect(files()).toHaveTextContent("private.pdf"));
    // The account's saved draft names no file.
    mocks.getSession.mockResolvedValue({
      ...current,
      session: { ...current.session, draftAttachmentIds: [] },
      attachments: [file],
    });
    act(() => mocks.auth?.("expired"));
    expect(files()).toBeNull();
    act(() => mocks.auth?.("restored"));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await waitFor(() => expect(composer()).toBeEnabled());
    expect(files()).toBeNull();
  });
});

describe("conversation trash", () => {
  it("explains an empty trash view without presenting it as an active conversation", async () => {
    render(page());
    await userEvent.click(await screen.findByRole("button", { name: "Trash" }));
    expect(
      await screen.findByText(
        "Choose a conversation from the trash to view or restore it.",
      ),
    ).toBeVisible();
    expect(
      screen.queryByText(
        "This conversation is in the trash. Restore it to continue chatting.",
      ),
    ).toBeNull();
    expect(screen.queryByText("How can I help?")).toBeNull();
  });

  beforeEach(() => {
    mocks.listSessions.mockImplementation(async (deleted = false) =>
      listOf(
        Boolean(current.session.deletedAt) === deleted ? [current.session] : [],
      ),
    );
    mocks.updateSession.mockImplementation(async (patch) => {
      current.session = {
        ...current.session,
        ...patch,
        ...(patch.deleted === undefined
          ? {}
          : { deletedAt: patch.deleted ? 10 : null }),
      };
      return current.session;
    });
  });

  it.each([true, false])(
    "refreshes the currently selected list after a delayed trash update (deleted=%s)",
    async (deleted) => {
      current.session.deletedAt = deleted ? null : 10;
      let release!: () => void;
      const waiting = new Promise<void>((resolve) => {
        release = resolve;
      });
      mocks.updateSession.mockImplementation(async (patch) => {
        if (patch.deleted !== undefined) await waiting;
        current.session = {
          ...current.session,
          ...patch,
          ...(patch.deleted === undefined
            ? {}
            : { deletedAt: patch.deleted ? 10 : null }),
        };
        return current.session;
      });
      const hook = renderHook(() => useAssistant(true));
      await waitFor(() => expect(hook.result.current.connected).toBe(true));
      if (!deleted) act(() => hook.result.current.viewTrash(true));
      act(() => hook.result.current.select(session.id));
      await waitFor(() => expect(hook.result.current.loading).toBe(false));
      let saving!: Promise<boolean>;
      act(() => {
        saving = hook.result.current.setDeleted(deleted);
      });
      await waitFor(() =>
        expect(mocks.updateSession).toHaveBeenCalledWith(
          expect.objectContaining({ deleted }),
        ),
      );
      act(() => hook.result.current.viewTrash(deleted));
      await waitFor(() =>
        expect(mocks.listSessions).toHaveBeenLastCalledWith(deleted, ""),
      );
      await act(async () => {
        release();
        await saving;
      });
      await waitFor(() => expect(hook.result.current.sessions).toHaveLength(1));
      expect(hook.result.current.showTrash).toBe(deleted);
      expect(mocks.listSessions).toHaveBeenLastCalledWith(deleted, "");
    },
  );

  it("saves the draft before trashing, shows it read-only, and restores the conversation", async () => {
    await openConversation();
    fireEvent.change(composer(), { target: { value: "Keep this draft" } });
    await chooseFromConversationMenu("Move to trash");
    await waitFor(() => expect(current.session.deletedAt).toBe(10));
    expect(current.session.draft).toBe("Keep this draft");
    await userEvent.click(screen.getByRole("button", { name: "Trash" }));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    // Read-only means no composer at all: the notice stands in its place.
    await screen.findByText(
      "This conversation is in the trash. Restore it to continue chatting.",
    );
    expect(screen.queryByRole("textbox", { name: "Message" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    await userEvent.click(restoreButton());
    await waitFor(() => expect(current.session.deletedAt).toBeNull());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await waitFor(() => expect(composer()).not.toHaveAttribute("readonly"));
    expect(composer()).toHaveValue("Keep this draft");
  });

  it("requires an explicit confirmation before deleting files and history permanently", async () => {
    current.session.deletedAt = 10;
    mocks.deleteSession.mockImplementation(async () => {
      mocks.listSessions.mockResolvedValue(listOf([]));
    });
    render(page());
    await userEvent.click(await screen.findByRole("button", { name: "Trash" }));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await chooseFromConversationMenu("Delete permanently");
    const dialog = await screen.findByRole("dialog", {
      name: "Delete conversation permanently?",
    });
    expect(
      within(dialog).getByText(/attachments and conversation history/),
    ).toBeVisible();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Cancel" }),
    );
    expect(mocks.deleteSession).not.toHaveBeenCalled();
    await waitFor(() => expect(conversationMenuButton()).toHaveFocus());
    await chooseFromConversationMenu("Delete permanently");
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", {
        name: "Delete permanently",
      }),
    );
    await waitFor(() =>
      expect(mocks.deleteSession).toHaveBeenCalledWith({
        sessionId: session.id,
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: /My conversation/ }),
      ).toBeNull(),
    );
  });
});

describe("permanently deleting a trashed conversation", () => {
  beforeEach(() => {
    current.session.deletedAt = 10;
    mocks.listSessions.mockImplementation(async (deleted = false) =>
      listOf(
        Boolean(current.session.deletedAt) === deleted ? [current.session] : [],
      ),
    );
  });
  async function openDeleteDialog() {
    render(page());
    await userEvent.click(await screen.findByRole("button", { name: "Trash" }));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await chooseFromConversationMenu("Delete permanently");
    return screen.findByRole("dialog", {
      name: "Delete conversation permanently?",
    });
  }

  it("says why it failed inside the dialog, once, and lets the user retry or cancel", async () => {
    mocks.deleteSession.mockRejectedValueOnce("assistant_storage_unavailable");
    const dialog = await openDeleteDialog();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent(
      "Local assistant data couldn't be read or saved.",
    );
    // The page's own banner sits behind the dialog and is not announced too.
    expect(screen.getAllByRole("alert")).toEqual([alert]);
    expect(
      within(dialog).getByRole("button", { name: "Cancel" }),
    ).toHaveFocus();
    expect(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    ).toBeEnabled();

    // A second try clears the old message while it runs and succeeds.
    mocks.deleteSession.mockImplementationOnce(async () => {
      mocks.listSessions.mockResolvedValue(listOf([]));
    });
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(mocks.deleteSession).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("leaves no stale failure behind when the dialog is cancelled", async () => {
    mocks.deleteSession.mockRejectedValueOnce("assistant_storage_unavailable");
    const dialog = await openDeleteDialog();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    await within(dialog).findByRole("alert");
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByRole("alert")).toBeNull();
    await waitFor(() => expect(conversationMenuButton()).toHaveFocus());
  });

  it("closes the dialog and says so in the page when only the disk cleanup is left to retry", async () => {
    mocks.deleteSession.mockRejectedValueOnce("assistant_delete_pending");
    const dialog = await openDeleteDialog();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The conversation was removed, but some files could not be deleted.",
    );
  });
});

describe("Markdown export", () => {
  it.each(["selection", "account"])(
    "does not export a snapshot that arrived after the %s changed",
    async (change) => {
      await openConversation();
      let resolve!: (detail: AssistantSessionDetail) => void;
      mocks.getSession.mockImplementationOnce(
        () =>
          new Promise<AssistantSessionDetail>((done) => {
            resolve = done;
          }),
      );
      const reads = mocks.getSession.mock.calls.length;
      await chooseFromConversationMenu("Export Markdown");
      await waitFor(() =>
        expect(mocks.getSession).toHaveBeenCalledTimes(reads + 1),
      );
      if (change === "account") act(() => mocks.auth?.("expired"));
      else await userEvent.click(screen.getByRole("button", { name: "Trash" }));
      await act(async () => resolve(current));
      expect(mocks.exportMarkdown).not.toHaveBeenCalled();
      expect(toasted()).toEqual([]);
    },
  );

  it("flushes the current draft and exports a fresh snapshot with confirmed account authority", async () => {
    await openConversation();
    fireEvent.change(composer(), { target: { value: "latest unsent draft" } });
    current = {
      ...current,
      messages: [
        {
          id: "fresh",
          role: "assistant",
          content: "Saved response from disk",
          status: "completed",
          createdAt: 2,
        },
      ],
    };
    await chooseFromConversationMenu("Export Markdown");
    await waitFor(() => expect(mocks.exportMarkdown).toHaveBeenCalledTimes(1));
    const request = mocks.exportMarkdown.mock.calls[0][0];
    expect(request).toMatchObject({
      sessionId: session.id,
      expectedOwner: capabilities.owner,
      expectedGeneration: capabilities.authorityGeneration,
    });
    expect(request.markdown).toContain("latest unsent draft");
    expect(request.markdown).toContain("Saved response from disk");
    // Told once, as a toast; no status line stays in the page.
    await waitFor(() =>
      expect(toasted()).toEqual([
        { kind: "success", lines: ["Markdown saved"] },
      ]),
    );
    expect(screen.queryByText("Markdown saved")).not.toBeInTheDocument();
  });

  it("keeps cancellation quiet and the draft editable", async () => {
    mocks.exportMarkdown.mockResolvedValue(false);
    await openConversation();
    await chooseFromConversationMenu("Export Markdown");
    await waitFor(() => expect(mocks.exportMarkdown).toHaveBeenCalled());
    await waitFor(() => expect(composer()).toBeEnabled());
    expect(toasted()).toEqual([]);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("does not open the native dialog when saving the draft fails", async () => {
    await openConversation();
    mocks.updateSession.mockRejectedValue("assistant_storage_unavailable");
    fireEvent.change(composer(), { target: { value: "keep this" } });
    await chooseFromConversationMenu("Export Markdown");
    await screen.findByRole("alert");
    expect(mocks.exportMarkdown).not.toHaveBeenCalled();
    expect(composer()).toHaveValue("keep this");
  });
});

describe("complete conversation backups", () => {
  it("does not rewrite an untouched conversation before restoring an identical backup", async () => {
    await openConversation();
    mocks.restore.mockResolvedValue({
      imported: 0,
      skipped: 1,
      conflicts: 0,
      warning: null,
    });
    await chooseFromMenu("Restore from backup…");
    await waitFor(() =>
      expect(toasted()).toEqual([
        {
          kind: "success",
          lines: ["1 conversation was already on this device."],
        },
      ]),
    );
    expect(mocks.updateSession).not.toHaveBeenCalled();
  });

  it("preserves a new unsent draft when selection is attempted during backup creation", async () => {
    let resolve!: (value: AssistantSession) => void;
    mocks.createSession.mockImplementation(
      () =>
        new Promise((done) => {
          resolve = done;
        }),
    );
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    act(() => hook.result.current.setDraft("New unsent backup draft"));
    let transfer!: Promise<void>;
    act(() => {
      transfer = hook.result.current.transfer("backup");
    });
    await waitFor(() => expect(mocks.createSession).toHaveBeenCalled());
    act(() => hook.result.current.select(session.id));
    expect(hook.result.current.selectedId).toBeNull();
    expect(hook.result.current.draft).toBe("New unsent backup draft");
    await act(async () => {
      resolve({ ...session, id: "created-for-backup" });
      await transfer;
    });
    expect(mocks.updateSession).toHaveBeenCalledWith(
      expect.objectContaining({
        sessionId: "created-for-backup",
        draft: "New unsent backup draft",
      }),
    );
    expect(mocks.backup).toHaveBeenCalled();
    expect(hook.result.current.error).toBeNull();
  });

  it("uses the restored default model for the next new conversation", async () => {
    mocks.restore.mockImplementation(async () => {
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        defaultModelId: "fast",
      });
      return { imported: 1, skipped: 0, conflicts: 0, warning: null };
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    await act(async () => {
      await hook.result.current.transfer("restore");
    });
    await act(async () => {
      await hook.result.current.create();
    });
    expect(mocks.createSession).toHaveBeenCalledWith(
      expect.objectContaining({ modelId: "fast" }),
    );
  });

  it("does not overwrite restored preferences when their bootstrap reload fails", async () => {
    mocks.restore.mockImplementation(async () => {
      mocks.bootstrap.mockRejectedValue("assistant_network_error");
      return { imported: 1, skipped: 0, conflicts: 0, warning: null };
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    await act(async () => {
      await hook.result.current.transfer("restore");
    });
    expect(hook.result.current.bootstrap).toBeNull();
    expect(hook.result.current.error).not.toBeNull();
    await act(async () => {
      await hook.result.current.create();
    });
    expect(mocks.createSession).not.toHaveBeenCalled();
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      defaultModelId: "fast",
    });
    await act(async () => {
      await hook.result.current.loadBootstrap();
    });
    await act(async () => {
      await hook.result.current.create();
    });
    expect(mocks.createSession).toHaveBeenCalledWith(
      expect.objectContaining({ modelId: "fast" }),
    );
  });

  it("flushes unsent draft before opening the account backup save dialog", async () => {
    await openConversation();
    fireEvent.change(composer(), {
      target: { value: "Draft in complete backup" },
    });
    mocks.backup.mockImplementation(async () => {
      expect(current.session.draft).toBe("Draft in complete backup");
      return { sessions: 1, skipped: 0 };
    });
    await chooseFromMenu("Back up…");
    await waitFor(() =>
      expect(mocks.backup).toHaveBeenCalledWith({
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      }),
    );
    await waitFor(() =>
      expect(toasted()).toEqual([
        { kind: "success", lines: ["Backed up 1 conversation."] },
      ]),
    );
  });
  it("keeps native backup cancellation quiet", async () => {
    mocks.backup.mockResolvedValue(null);
    render(page());
    await chooseFromMenu("Back up…");
    await waitFor(() => expect(mocks.backup).toHaveBeenCalled());
    await act(async () => undefined);
    expect(toasted()).toEqual([]);
  });
  it("reports partial restore counts and its warning without discarding the current conversation", async () => {
    mocks.restore.mockResolvedValue({
      imported: 2,
      skipped: 1,
      conflicts: 0,
      warning: "assistant_backup_conflict",
    });
    await openConversation();
    await chooseFromMenu("Restore from backup…");
    await waitFor(() =>
      expect(mocks.restore).toHaveBeenCalledWith({
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      }),
    );
    await waitFor(() =>
      expect(toasted()).toEqual([
        {
          kind: "success",
          lines: [
            "Restored 2 conversations.",
            "1 conversation was already on this device.",
          ],
        },
      ]),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("same ID");
    expect(screen.getByRole("heading", { name: session.title })).toBeVisible();
  });
  it("does not report an old account's completed backup after sign-in expires", async () => {
    let resolve!: (saved: { sessions: number; skipped: number }) => void;
    mocks.backup.mockImplementation(
      () =>
        new Promise((done) => {
          resolve = done;
        }),
    );
    await openConversation();
    await chooseFromMenu("Back up…");
    await waitFor(() => expect(mocks.backup).toHaveBeenCalled());
    act(() => mocks.auth?.("expired"));
    await act(async () => resolve({ sessions: 1, skipped: 0 }));
    expect(toasted()).toEqual([]);
  });
});

describe("a failed reply", () => {
  const reason = /Your Ofox balance is too low for this reply/;
  const failedMessage: AssistantMessage = {
    id: "reply",
    role: "assistant",
    content: "Half an answ",
    status: "error",
    errorCode: "assistant_insufficient_balance",
    createdAt: 2,
  };

  it("is announced once: the banner alerts, the saved reason of the reply is plain text", async () => {
    await openConversation();
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    act(() => {
      mocks.listener?.({
        ...sent,
        type: "message",
        data: { message: failedMessage },
      });
      mocks.listener?.({
        ...sent,
        type: "error",
        data: { code: "assistant_insufficient_balance" },
      });
    });
    await screen.findByRole("alert");
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    // The reply still says why, for whoever reads the transcript.
    expect(screen.getAllByText(reason)).toHaveLength(2);
  });

  it("announces nothing when a conversation with a saved failure is opened", async () => {
    current.messages = [failedMessage];
    await openConversation();
    expect(screen.getByText(reason)).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("conversation trash, in detail", () => {
  const hint =
    "This conversation is in the trash. Restore it to continue chatting.";
  beforeEach(() => {
    current.session.deletedAt = 10;
    mocks.listSessions.mockImplementation(async (deleted = false) =>
      listOf(
        Boolean(current.session.deletedAt) === deleted ? [current.session] : [],
      ),
    );
    mocks.updateSession.mockImplementation(async (patch) => {
      current.session = {
        ...current.session,
        ...patch,
        ...(patch.deleted === undefined
          ? {}
          : { deletedAt: patch.deleted ? 10 : null }),
      };
      return current.session;
    });
  });
  async function openTrashed() {
    render(page());
    await userEvent.click(await screen.findByRole("button", { name: "Trash" }));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await screen.findAllByRole("button", { name: "Restore" });
  }

  it("is read-only: the title can't be renamed until it is restored", async () => {
    await openTrashed();
    await openConversationMenu();
    expect(screen.getByRole("menuitem", { name: "Rename" })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await userEvent.keyboard("{Escape}");
    await userEvent.dblClick(screen.getByRole("heading", { level: 1 }));
    expect(
      screen.queryByRole("textbox", { name: "Conversation title" }),
    ).toBeNull();
    await userEvent.click(restoreButton());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await openConversationMenu();
    await waitFor(() =>
      expect(
        screen.getByRole("menuitem", { name: "Rename" }),
      ).not.toHaveAttribute("aria-disabled", "true"),
    );
  });

  it("has no Restore button in the header, only in the notice, and keeps permanent deletion in the menu", async () => {
    await openTrashed();
    const header = screen
      .getByRole("heading", { level: 1 })
      .closest("header") as HTMLElement;
    expect(
      within(header).queryByRole("button", { name: "Restore" }),
    ).toBeNull();
    expect(screen.getAllByRole("button", { name: "Restore" })).toHaveLength(1);
    expect(restoreButton().closest("footer")).not.toBeNull();
    await openConversationMenu();
    expect(
      screen.getByRole("menuitem", { name: "Delete permanently" }),
    ).toBeVisible();
    expect(
      screen.queryByRole("menuitem", { name: "Move to trash" }),
    ).toBeNull();
  });

  it("puts a centred notice with a Restore button where the composer was", async () => {
    current.messages = [
      { id: "q", role: "user", content: "Old question", createdAt: 1 },
    ];
    await openTrashed();
    expect(screen.queryByRole("textbox", { name: "Message" })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Add content or a feature" }),
    ).toBeNull();
    const notice = screen.getByText(hint).closest("footer") as HTMLElement;
    expect(notice).not.toBeNull();
    expect(notice).toContainElement(restoreButton());
    expect(screen.getByText(hint)).toHaveClass("text-center");
  });

  it("restores from the notice's button", async () => {
    await openTrashed();
    await userEvent.click(restoreButton());
    await waitFor(() => expect(current.session.deletedAt).toBeNull());
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Trash" })).toHaveFocus(),
    );
    expect(
      await screen.findByRole("button", { name: /My conversation/ }),
    ).toBeVisible();
  });

  it("gives the focus back to the button that was pressed when the restore fails", async () => {
    await openTrashed();
    mocks.updateSession.mockRejectedValueOnce(new Error("assistant_failed"));
    restoreButton().focus();
    await userEvent.click(restoreButton());
    await waitFor(() => expect(mocks.updateSession).toHaveBeenCalled());
    await waitFor(() => expect(restoreButton()).toHaveFocus());
  });

  it("says it is in the trash once when it has no messages", async () => {
    await openTrashed();
    expect(screen.getAllByText(hint)).toHaveLength(1);
  });

  it("says it is in the trash once when it has messages", async () => {
    current.messages = [
      { id: "q", role: "user", content: "Old question", createdAt: 1 },
    ];
    await openTrashed();
    await screen.findByText("Old question");
    expect(screen.getAllByText(hint)).toHaveLength(1);
  });

  it("goes back to the conversations without listing the trash again for it", async () => {
    await openTrashed();
    const reads = mocks.listSessions.mock.calls.length;
    await userEvent.click(restoreButton());
    await waitFor(() => expect(current.session.deletedAt).toBeNull());
    await waitFor(() =>
      expect(mocks.listSessions).toHaveBeenLastCalledWith(false, ""),
    );
    // A read of the trash begun for the restore would flash the restored
    // conversation among the trashed ones.
    expect(
      mocks.listSessions.mock.calls
        .slice(reads)
        .every(([deleted]) => deleted === false),
    ).toBe(true);
    expect(
      await screen.findByRole("button", { name: /My conversation/ }),
    ).toBeVisible();
  });
});

describe("the labels of the sidebar", () => {
  it.each(["en", "zh", "ja"])(
    "names backup and restore by what they show, and describes what a backup holds (%s)",
    async (language) => {
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await act(async () => {
        await i18n.changeLanguage(language);
      });
      render(page());
      await userEvent.click(
        await screen.findByRole("button", {
          name: i18n.t("assistant.moreActions"),
        }),
      );
      for (const key of ["assistant.backupMenu", "assistant.restoreMenu"]) {
        const item = await screen.findByRole("menuitem", { name: i18n.t(key) });
        expect(item).toHaveAccessibleDescription(
          i18n.t("assistant.backupHint"),
        );
      }
    },
  );

  it("labels the conversation's usage by whose it is, in the conversation menu and not under the composer", async () => {
    current.usage = { inputTokens: 10, outputTokens: 5 };
    await openConversation();
    expect(composer().closest("footer") as HTMLElement).not.toHaveTextContent(
      "Input 10",
    );
    await openConversationMenu();
    const label = screen.getByText(/^This conversation: /);
    expect(label).toHaveTextContent(
      "This conversation: Input 10 · Output 5 tokens",
    );
    // Information, not a command.
    expect(
      screen.queryByRole("menuitem", { name: /This conversation/ }),
    ).toBeNull();
  });

  it("describes the menu by that usage, so a screen reader that skips the label still hears it", async () => {
    current.usage = { inputTokens: 10, outputTokens: 5 };
    await openConversation();
    const menu = await openConversationMenu();
    expect(menu).toHaveAccessibleDescription(
      /^This conversation: Input 10 · Output 5 tokens/,
    );
  });

  it("does not describe the menu when there is no usage to tell", async () => {
    await openConversation();
    const menu = await openConversationMenu();
    expect(menu).not.toHaveAttribute("aria-describedby");
  });

  it.each(["en", "zh", "ja"])(
    "tells the footer's restore from the header's: it restores from a backup (%s)",
    async (language) => {
      i18n.addResourceBundle("zh", "translation", zh, true, true);
      i18n.addResourceBundle("ja", "translation", ja, true, true);
      await i18n.changeLanguage(language);
      expect(i18n.t("assistant.restoreMenu")).not.toBe(
        i18n.t("assistant.restore"),
      );
      expect(i18n.t("assistant.restoreMenu")).toBe(
        {
          en: "Restore from backup…",
          zh: "从备份恢复…",
          ja: "バックアップから復元…",
        }[language],
      );
    },
  );

  it.each([
    ["zh", "本对话用量：输入 10 · 输出 5 Token"],
    ["ja", "この会話の使用量：入力 10 · 出力 5 トークン"],
  ])("labels it in %s too", async (language, expected) => {
    current.usage = { inputTokens: 10, outputTokens: 5 };
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    i18n.addResourceBundle("ja", "translation", ja, true, true);
    await i18n.changeLanguage(language);
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await userEvent.click(
      await screen.findByRole("button", {
        name: i18n.t("assistant.conversationActions"),
      }),
    );
    expect(await screen.findByText(expected, { exact: false })).toBeVisible();
  });
});

describe("what a backup or restore reports", () => {
  // The menu waits for its entries to be enabled.
  const ready = async () => void render(page());
  const toastedOnce = () =>
    waitFor(() => {
      expect(toasted()).toHaveLength(1);
      return toasted()[0];
    });

  it("says how many conversations a backup holds", async () => {
    mocks.backup.mockResolvedValue({ sessions: 3, skipped: 0 });
    await ready();
    await chooseFromMenu("Back up…");
    expect(await toastedOnce()).toEqual({
      kind: "success",
      lines: ["Backed up 3 conversations."],
    });
  });

  it("warns, in the same toast, about damaged conversations left out of it", async () => {
    mocks.backup.mockResolvedValue({ sessions: 3, skipped: 2 });
    await ready();
    await chooseFromMenu("Back up…");
    expect(await toastedOnce()).toEqual({
      kind: "warning",
      lines: [
        "Backed up 3 conversations.",
        "2 conversations couldn't be read and were left out of the backup.",
      ],
    });
  });

  it("keeps a result in view long enough to read its lines", async () => {
    mocks.backup.mockResolvedValue({ sessions: 3, skipped: 2 });
    await ready();
    await chooseFromMenu("Back up…");
    await toastedOnce();
    const [, options] = toasts.warning.mock.calls[0];
    expect(options.duration).toBeGreaterThanOrEqual(6000);
    expect(options.classNames.description).toContain("whitespace-pre-line");
  });

  it.each([
    [1, "Backed up 1 conversation."],
    [2, "Backed up 2 conversations."],
  ])(
    "counts %i backed up conversation(s) in the singular or plural",
    async (sessions, text) => {
      mocks.backup.mockResolvedValue({ sessions, skipped: 0 });
      await ready();
      await chooseFromMenu("Back up…");
      expect((await toastedOnce()).lines).toEqual([text]);
    },
  );

  it("says what a restore imported, already had, and left unchanged, each with its own count", async () => {
    mocks.restore.mockResolvedValue({
      imported: 1,
      skipped: 3,
      conflicts: 2,
      warning: null,
    });
    await ready();
    await chooseFromMenu("Restore from backup…");
    expect(await toastedOnce()).toEqual({
      kind: "warning",
      lines: [
        "Restored 1 conversation.",
        "3 conversations were already on this device.",
        "2 conversations on this device are different or in use, so they were left unchanged.",
      ],
    });
  });

  it("names only conflicts when nothing else happened, and never claims a restore", async () => {
    mocks.restore.mockResolvedValue({
      imported: 0,
      skipped: 0,
      conflicts: 1,
      warning: null,
    });
    await ready();
    await chooseFromMenu("Restore from backup…");
    expect(await toastedOnce()).toEqual({
      kind: "warning",
      lines: [
        "1 conversation on this device is different or in use, so it was left unchanged.",
      ],
    });
  });

  it("says so when the backup had nothing to restore", async () => {
    mocks.restore.mockResolvedValue({
      imported: 0,
      skipped: 0,
      conflicts: 0,
      warning: null,
    });
    await ready();
    await chooseFromMenu("Restore from backup…");
    expect(await toastedOnce()).toEqual({
      kind: "warning",
      lines: ["The backup has no conversations to restore."],
    });
  });

  it.each([
    [
      "zh",
      ["已备份 3 个对话。", "2 个对话无法读取，未放进备份。"],
      [
        "已恢复 1 个对话。",
        "3 个对话已在本机，已跳过。",
        "2 个对话与本机已有的内容不同或正在使用，已保留本机的版本。",
      ],
    ],
    [
      "ja",
      [
        "3 件の会話をバックアップしました。",
        "2 件の会話を読み取れなかったため、バックアップに含まれていません。",
      ],
      [
        "1 件の会話を復元しました。",
        "3 件の会話は既にこの端末にあるため、スキップしました。",
        "2 件の会話は、この端末に別の内容で存在するか使用中のため、そのままにしました。",
      ],
    ],
  ])("tells the results in %s", async (language, backed, restored) => {
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    i18n.addResourceBundle("ja", "translation", ja, true, true);
    await act(async () => {
      await i18n.changeLanguage(language);
    });
    mocks.backup.mockResolvedValue({ sessions: 3, skipped: 2 });
    mocks.restore.mockResolvedValue({
      imported: 1,
      skipped: 3,
      conflicts: 2,
      warning: null,
    });
    await ready();
    await chooseFromMenu(i18n.t("assistant.backupMenu"));
    await waitFor(() => expect(toasted()).toHaveLength(1));
    await chooseFromMenu(i18n.t("assistant.restoreMenu"));
    await waitFor(() => expect(toasted()).toHaveLength(2));
    expect(toasted().map((told) => told.lines)).toEqual([backed, restored]);
  });

  it("refuses with its own message while another conversation sends or imports, and does not open the dialog", async () => {
    mocks.send.mockImplementation(() => new Promise(() => undefined));
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("A question"));
    act(() => {
      void hook.result.current.send();
    });
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    // Leave for no conversation: the send goes on in the background.
    act(() => hook.result.current.select(null));
    await act(async () => {
      await hook.result.current.transfer("backup");
    });
    expect(hook.result.current.error).toBe("assistant_transfer_busy");
    expect(mocks.backup).not.toHaveBeenCalled();
    await act(async () => {
      await hook.result.current.transfer("restore");
    });
    expect(hook.result.current.error).toBe("assistant_transfer_busy");
    expect(mocks.restore).not.toHaveBeenCalled();
  });

  it("keeps the model the user chose when a restore imported nothing", async () => {
    mocks.restore.mockResolvedValue({
      imported: 0,
      skipped: 2,
      conflicts: 0,
      warning: null,
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    act(() => hook.result.current.chooseNewModel("fast"));
    const reads = mocks.bootstrap.mock.calls.length;
    await act(async () => {
      await hook.result.current.transfer("restore");
    });
    expect(hook.result.current.newModelId).toBe("fast");
    expect(mocks.bootstrap).toHaveBeenCalledTimes(reads);
  });

  it("goes to the conversations when a new unsent draft is saved for a backup from the trash, and is not called trashed", async () => {
    render(page());
    await waitFor(() => expect(composer()).toBeEnabled());
    fireEvent.change(composer(), { target: { value: "Unsent words" } });
    await userEvent.click(screen.getByRole("button", { name: "Trash" }));
    expect(composer()).toHaveAttribute("readonly");
    expect(composer()).toHaveValue("Unsent words");
    await chooseFromMenu("Back up…");
    await waitFor(() => expect(mocks.backup).toHaveBeenCalled());
    expect(screen.getByRole("button", { name: "Trash" })).toBeVisible();
    expect(
      screen.queryByRole("button", { name: "Back to conversations" }),
    ).toBeNull();
    await waitFor(() => expect(composer()).not.toHaveAttribute("readonly"));
    expect(composer()).toHaveValue("Unsent words");
    expect(
      screen.queryByText(
        "This conversation is in the trash. Restore it to continue chatting.",
      ),
    ).toBeNull();
    expect(mocks.updateSession).not.toHaveBeenCalledWith(
      expect.objectContaining({ deleted: true }),
    );
  });
});

describe("the sidebar", () => {
  it("keeps to the list: no view tabs, totals of all conversations or disclaimer", async () => {
    render(page());
    await screen.findByRole("button", { name: /My conversation/ });
    expect(screen.queryByRole("group", { name: /view/i })).toBeNull();
    expect(
      screen.queryByText(/Includes conversations in the trash/),
    ).toBeNull();
    expect(screen.queryByText(/Replies come from the model/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Conversations" })).toBeNull();
    expect(mocks.usageSummary).not.toHaveBeenCalled();
  });

  it("starts a new conversation from its icon button", async () => {
    render(page());
    const create = await screen.findByRole("button", {
      name: "New conversation",
    });
    expect(create).toHaveTextContent("");
    await waitFor(() => expect(create).toBeEnabled());
    await userEvent.click(create);
    await waitFor(() => expect(mocks.createSession).toHaveBeenCalled());
    // As with the keyboard shortcut, the new conversation is ready to type in.
    await waitFor(() => expect(composer()).toHaveFocus());
  });

  it.each([
    ["Ctrl+N", "Windows NT 10.0", "Win32"],
    ["⌘N", "Macintosh", "MacIntel"],
  ])(
    "tells the shortcut of its icon button: %s",
    async (shortcut, agent, platform) => {
      const spies = [
        vi.spyOn(navigator, "userAgent", "get").mockReturnValue(agent),
        vi.spyOn(navigator, "platform", "get").mockReturnValue(platform),
      ];
      try {
        render(page());
        const create = await screen.findByRole("button", {
          name: "New conversation",
        });
        expect(create).toHaveAttribute(
          "title",
          `New conversation (${shortcut})`,
        );
      } finally {
        for (const spy of spies) spy.mockRestore();
      }
    },
  );

  it("shows the whole title on hover, above its time, so a truncated title can be read", async () => {
    const stamp = Date.UTC(2026, 9, 15, 20);
    const title = "A conversation whose title is far too long for one line";
    mocks.listSessions.mockResolvedValue(
      listOf([{ ...session, title, updatedAt: stamp }]),
    );
    render(page());
    const row = await screen.findByRole("button", { name: title });
    const [first, ...rest] = (row.getAttribute("title") ?? "").split("\n");
    expect(first).toBe(title);
    expect(rest.join("\n")).toMatch(/2026/);
  });

  it("builds one date formatter for all its rows, not one for each row and render", async () => {
    mocks.listSessions.mockResolvedValue(
      listOf(
        ["a", "b", "c"].map((id) => ({
          ...session,
          id,
          title: `Conversation ${id}`,
        })),
      ),
    );
    const DateTimeFormat = Intl.DateTimeFormat;
    const formatter = vi
      .spyOn(Intl, "DateTimeFormat")
      .mockImplementation(function (locales, options) {
        return new DateTimeFormat(locales, options);
      });
    try {
      const rendered = render(page());
      await screen.findByRole("button", { name: "Conversation c" });
      for (let again = 0; again < 3; again += 1) rendered.rerender(page());
      const stamps = formatter.mock.calls.filter(
        ([, options]) => options?.timeStyle === "short",
      );
      expect(stamps).toHaveLength(1);
    } finally {
      formatter.mockRestore();
    }
  });

  describe("search", () => {
    it("shows only an icon until it is opened, then a focused field", async () => {
      render(page());
      await screen.findByRole("button", { name: /My conversation/ });
      const open = screen.getByRole("button", { name: "Search conversations" });
      expect(open).toHaveTextContent("");
      expect(screen.queryByRole("searchbox")).toBeNull();
      await userEvent.click(open);
      expect(
        screen.getByRole("searchbox", { name: "Search conversations" }),
      ).toHaveFocus();
    });

    it("closes and clears with Escape, back on its button, without leaving the page", async () => {
      const left = vi.fn();
      window.addEventListener("keydown", left);
      try {
        render(page());
        await screen.findByRole("button", { name: /My conversation/ });
        await searchFor("notes");
        await waitFor(() =>
          expect(mocks.listSessions).toHaveBeenLastCalledWith(false, "notes"),
        );
        await userEvent.keyboard("{Escape}");
        expect(screen.queryByRole("searchbox")).toBeNull();
        await waitFor(() =>
          expect(
            screen.getByRole("button", { name: "Search conversations" }),
          ).toHaveFocus(),
        );
        await waitFor(() =>
          expect(mocks.listSessions).toHaveBeenLastCalledWith(false, ""),
        );
        // The app's Escape handler sees it as handled.
        expect(left.mock.calls.at(-1)?.[0].defaultPrevented).toBe(true);
      } finally {
        window.removeEventListener("keydown", left);
      }
    });

    it("leaves the Escape that cancels an input method candidate to the method", async () => {
      render(page());
      await screen.findByRole("button", { name: /My conversation/ });
      await searchFor("にほん");
      const field = screen.getByRole("searchbox", {
        name: "Search conversations",
      });
      // WKWebView reports it with isComposing false but keyCode 229.
      expect(fireEvent.keyDown(field, { key: "Escape", keyCode: 229 })).toBe(
        true,
      );
      expect(
        fireEvent.keyDown(field, { key: "Escape", isComposing: true }),
      ).toBe(true);
      expect(field).toBeVisible();
      expect(field).toHaveValue("にほん");
      expect(fireEvent.keyDown(field, { key: "Escape" })).toBe(false);
      expect(screen.queryByRole("searchbox")).toBeNull();
    });

    it("closes when it loses focus empty, and stays open with its filter", async () => {
      render(page());
      await screen.findByRole("button", { name: /My conversation/ });
      await userEvent.click(
        screen.getByRole("button", { name: "Search conversations" }),
      );
      await userEvent.tab();
      expect(screen.queryByRole("searchbox")).toBeNull();
      await searchFor("notes");
      await userEvent.tab();
      expect(
        screen.getByRole("searchbox", { name: "Search conversations" }),
      ).toHaveValue("notes");
    });

    it("filters the trash too, and the conversations again on the way back", async () => {
      render(page());
      await screen.findByRole("button", { name: /My conversation/ });
      await searchFor("notes");
      await waitFor(() =>
        expect(mocks.listSessions).toHaveBeenLastCalledWith(false, "notes"),
      );
      await userEvent.click(screen.getByRole("button", { name: "Trash" }));
      await waitFor(() =>
        expect(mocks.listSessions).toHaveBeenLastCalledWith(true, "notes"),
      );
      await userEvent.click(
        screen.getByRole("button", { name: "Back to conversations" }),
      );
      await waitFor(() =>
        expect(mocks.listSessions).toHaveBeenLastCalledWith(false, "notes"),
      );
    });
  });

  describe("the trash", () => {
    it("counts every trashed conversation in its entry, whatever the search", async () => {
      mocks.listSessions.mockImplementation(async (_deleted, search) =>
        listOf(search ? [] : [session], [], 3),
      );
      render(page());
      const entry = await screen.findByRole("button", { name: "Trash · 3" });
      await searchFor("nothing like it");
      await waitFor(() =>
        expect(mocks.listSessions).toHaveBeenLastCalledWith(
          false,
          "nothing like it",
        ),
      );
      await screen.findByText("No matching conversations");
      expect(entry).toHaveTextContent("Trash · 3");
    });

    it("shows its conversations under a way back that takes focus, and returns to its entry", async () => {
      current.session.deletedAt = 10;
      mocks.listSessions.mockImplementation(async (deleted = false) =>
        listOf(deleted ? [current.session] : [], [], 1),
      );
      render(page());
      await userEvent.click(
        await screen.findByRole("button", { name: "Trash · 1" }),
      );
      const back = screen.getByRole("button", {
        name: "Back to conversations",
      });
      await waitFor(() => expect(back).toHaveFocus());
      const sidebar = screen.getByRole("complementary", {
        name: "Conversations",
      });
      expect(
        within(sidebar).getByRole("heading", { name: "Trash" }),
      ).toBeVisible();
      const list = within(sidebar).getByRole("list", { name: "Trash" });
      expect(
        await within(list).findByRole("button", { name: "My conversation" }),
      ).toBeVisible();
      expect(screen.queryByRole("button", { name: "Trash · 1" })).toBeNull();
      await userEvent.click(back);
      await waitFor(() =>
        expect(screen.getByRole("button", { name: "Trash · 1" })).toHaveFocus(),
      );
      expect(
        screen.queryByRole("button", { name: "Back to conversations" }),
      ).toBeNull();
    });

    it("gives focus to its entry once the open conversation is moved there, and once it is restored", async () => {
      mocks.listSessions.mockImplementation(async (deleted = false) =>
        listOf(
          Boolean(current.session.deletedAt) === deleted
            ? [current.session]
            : [],
        ),
      );
      mocks.updateSession.mockImplementation(async (patch) => {
        current.session = {
          ...current.session,
          ...patch,
          ...(patch.deleted === undefined
            ? {}
            : { deletedAt: patch.deleted ? 10 : null }),
        };
        return current.session;
      });
      await openConversation();
      await chooseFromConversationMenu("Move to trash");
      await waitFor(() =>
        expect(screen.getByRole("button", { name: "Trash" })).toHaveFocus(),
      );
      await userEvent.click(screen.getByRole("button", { name: "Trash" }));
      await userEvent.click(
        await screen.findByRole("button", { name: "My conversation" }),
      );
      await screen.findAllByRole("button", { name: "Restore" });
      await userEvent.click(restoreButton());
      await waitFor(() =>
        expect(screen.getByRole("button", { name: "Trash" })).toHaveFocus(),
      );
    });
  });

  describe("collapsing", () => {
    afterEach(() => localStorage.clear());

    it("hides the list behind the header toggle, says so to assistive tech, and remembers it", async () => {
      const view = render(page());
      const toggle = await screen.findByRole("button", {
        name: "Conversation list",
      });
      const sidebar = screen.getByRole("complementary", {
        name: "Conversations",
      });
      expect(toggle).toHaveAttribute("aria-expanded", "true");
      expect(toggle).toHaveAttribute("aria-controls", sidebar.id);
      await userEvent.click(toggle);
      expect(toggle).toHaveAttribute("aria-expanded", "false");
      expect(sidebar).not.toBeVisible();
      expect(toggle).toHaveAttribute("title", "Show the conversation list");
      view.unmount();

      render(page());
      expect(
        await screen.findByRole("button", { name: "Conversation list" }),
      ).toHaveAttribute("aria-expanded", "false");
      expect(
        screen.queryByRole("complementary", { name: "Conversations" }),
      ).toBeNull();
    });

    it("still works when storage can't be used", async () => {
      const read = vi
        .spyOn(Storage.prototype, "getItem")
        .mockImplementation(() => {
          throw new Error("blocked");
        });
      const write = vi
        .spyOn(Storage.prototype, "setItem")
        .mockImplementation(() => {
          throw new Error("blocked");
        });
      try {
        render(page());
        const toggle = await screen.findByRole("button", {
          name: "Conversation list",
        });
        expect(toggle).toHaveAttribute("aria-expanded", "true");
        await userEvent.click(toggle);
        expect(toggle).toHaveAttribute("aria-expanded", "false");
      } finally {
        read.mockRestore();
        write.mockRestore();
      }
    });
  });
});

describe("focus when the conversation list is collapsed", () => {
  afterEach(() => localStorage.clear());
  beforeEach(() => {
    mocks.listSessions.mockImplementation(async (deleted = false) =>
      listOf(
        Boolean(current.session.deletedAt) === deleted ? [current.session] : [],
      ),
    );
    mocks.updateSession.mockImplementation(async (patch) => {
      current.session = {
        ...current.session,
        ...patch,
        ...(patch.deleted === undefined
          ? {}
          : { deletedAt: patch.deleted ? 10 : null }),
      };
      return current.session;
    });
  });
  const toggle = () =>
    screen.getByRole("button", { name: "Conversation list" });
  /** Open the trashed conversation, then hide the list it was chosen from. */
  async function openTrashedAndCollapse() {
    current.session.deletedAt = 10;
    render(page());
    await userEvent.click(await screen.findByRole("button", { name: "Trash" }));
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await screen.findAllByRole("button", { name: "Restore" });
    await userEvent.click(toggle());
    expect(
      screen.queryByRole("button", { name: "Back to conversations" }),
    ).toBeNull();
  }

  it("lands on the toggle, not on a hidden trash entry, once the conversation is moved to the trash", async () => {
    await openConversation();
    await userEvent.click(toggle());
    expect(screen.queryByRole("button", { name: "Trash" })).toBeNull();
    await chooseFromConversationMenu("Move to trash");
    await waitFor(() => expect(current.session.deletedAt).toBe(10));
    await waitFor(() => expect(toggle()).toHaveFocus());
  });

  it("lands on the toggle once a trashed conversation is restored", async () => {
    await openTrashedAndCollapse();
    await userEvent.click(restoreButton());
    await waitFor(() => expect(current.session.deletedAt).toBeNull());
    await waitFor(() => expect(toggle()).toHaveFocus());
  });

  it("lands on the toggle once the permanent-delete dialog closes on a deleted conversation", async () => {
    mocks.deleteSession.mockImplementation(async () => {
      mocks.listSessions.mockResolvedValue(listOf([]));
    });
    await openTrashedAndCollapse();
    await chooseFromConversationMenu("Delete permanently");
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", {
        name: "Delete permanently",
      }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(mocks.deleteSession).toHaveBeenCalledOnce();
    await waitFor(() => expect(toggle()).toHaveFocus());
  });

  it("gives focus back to the conversation menu's button when the dialog is cancelled", async () => {
    await openTrashedAndCollapse();
    await chooseFromConversationMenu("Delete permanently");
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", {
        name: "Cancel",
      }),
    );
    await waitFor(() => expect(conversationMenuButton()).toHaveFocus());
  });
});

describe("focus after a button's action is over", () => {
  // A browser drops the focus of a button that is disabled while its action
  // runs; jsdom doesn't, and can't blur a disabled button, so move it to the
  // body instead.
  const dropFocus = () => {
    document.body.tabIndex = -1;
    document.body.focus();
    document.body.removeAttribute("tabindex");
    expect(document.body).toHaveFocus();
  };

  it("gives it back to the conversation menu's button once Export Markdown was cancelled or failed", async () => {
    await openConversation();
    for (const outcome of [
      () => false,
      () => Promise.reject("assistant_export_failed"),
    ]) {
      mocks.exportMarkdown.mockImplementationOnce(async () => {
        dropFocus();
        return outcome();
      });
      const button = conversationMenuButton();
      const calls = mocks.exportMarkdown.mock.calls.length;
      await chooseFromConversationMenu("Export Markdown");
      await waitFor(() =>
        expect(mocks.exportMarkdown).toHaveBeenCalledTimes(calls + 1),
      );
      await waitFor(() => expect(button).toHaveFocus());
    }
  });

  it.each([
    ["Back up…", "backup", "assistant_backup_failed"],
    ["Restore from backup…", "restore", "assistant_backup_invalid"],
  ] as const)(
    "gives it back to the menu button once %s was cancelled or failed",
    async (item, command, failure) => {
      await openConversation();
      for (const outcome of [() => null, () => Promise.reject(failure)]) {
        mocks[command].mockImplementationOnce(async () => {
          dropFocus();
          return outcome();
        });
        const calls = mocks[command].mock.calls.length;
        await chooseFromMenu(item);
        await waitFor(() =>
          expect(mocks[command]).toHaveBeenCalledTimes(calls + 1),
        );
        await waitFor(() =>
          expect(
            screen.getByRole("button", { name: "More actions" }),
          ).toHaveFocus(),
        );
      }
    },
  );

  it("gives it back to the conversation menu's button when moving the conversation to the trash failed", async () => {
    await openConversation();
    mocks.updateSession.mockImplementation(async (patch) => {
      if (patch.deleted === undefined) return current.session;
      dropFocus();
      throw "assistant_storage_unavailable";
    });
    const button = conversationMenuButton();
    await chooseFromConversationMenu("Move to trash");
    await screen.findByRole("alert");
    await waitFor(() => expect(button).toHaveFocus());
  });

  it("leaves focus where the user has put it meanwhile", async () => {
    await openConversation();
    mocks.exportMarkdown.mockImplementation(async () => {
      composer().focus();
      return false;
    });
    await chooseFromConversationMenu("Export Markdown");
    await waitFor(() => expect(mocks.exportMarkdown).toHaveBeenCalled());
    await waitFor(() => expect(conversationMenuButton()).toBeEnabled());
    expect(composer()).toHaveFocus();
  });
});

describe("a pick that imported files", () => {
  it("keeps the conversation it created when saving the draft after the import fails", async () => {
    const pdf: AssistantAttachment = {
      id: "file-pdf",
      name: "report.pdf",
      mimeType: "application/pdf",
      sizeBytes: 2048,
      status: "ready",
      reason: null,
      previewUrl: null,
      details: null,
    };
    mocks.listSessions.mockResolvedValue(listOf([]));
    mocks.createSession.mockImplementation(async (request) => ({
      ...session,
      title: "",
      ...request,
    }));
    mocks.updateSession.mockImplementation(async (patch) => {
      if (patch.draftAttachmentIds?.length)
        throw "assistant_storage_unavailable";
      return current.session;
    });
    mocks.pickAttachments.mockResolvedValueOnce([pdf]);
    render(page());
    await waitFor(() => expect(plusButton()).toBeEnabled());
    await choosePlus("Add images and files");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "couldn't be read or saved",
    );
    expect(mocks.updateSession).not.toHaveBeenCalledWith(
      expect.objectContaining({ deleted: true }),
    );
    expect(
      within(composer().closest("footer") as HTMLElement).getByRole("list", {
        name: "Attached files",
      }),
    ).toHaveTextContent("report.pdf");
  });
});

describe("the length of a message", () => {
  // The backend refuses a message of more than 128,000 bytes of text.
  const LIMIT = 128_000;
  const write = (text: string) =>
    fireEvent.change(composer(), { target: { value: text } });
  const send = () => screen.getByRole("button", { name: "Send" });

  it("says nothing below 80% of the limit", async () => {
    await openConversation();
    write("a".repeat(LIMIT * 0.79));
    expect(screen.queryByText(/Message length/)).toBeNull();
    expect(send()).toBeEnabled();
  });

  it("says how full the message is from 80%, next to Send", async () => {
    await openConversation();
    write("a".repeat(LIMIT * 0.85));
    const hint = screen.getByText("Message length 85%");
    expect(hint.parentElement).toContainElement(send().parentElement);
    expect(send()).toBeEnabled();
    write("a".repeat(LIMIT * 0.8));
    expect(screen.getByText("Message length 80%")).toBeVisible();
  });

  it("counts bytes, not characters", async () => {
    await openConversation();
    // 36,000 characters of 3 bytes each: 108,000 bytes, 84% of the limit.
    write("你".repeat(36_000));
    expect(screen.getByText("Message length 84%")).toBeVisible();
  });

  it("still sends exactly as much as the limit allows", async () => {
    await openConversation();
    write("a".repeat(LIMIT));
    expect(screen.getByText("Message length 100%")).toBeVisible();
    expect(send()).toBeEnabled();
    expect(screen.queryByText(en.assistant.lengthExceeded)).toBeNull();
  });

  it("turns into a warning and disables Send above the limit", async () => {
    await openConversation();
    write("a".repeat(LIMIT + 1));
    const warning = screen.getByText(
      "Message too long. Shorten it or send it as a file.",
    );
    expect(warning).toHaveClass("text-danger");
    expect(screen.queryByText(/Message length/)).toBeNull();
    expect(send()).toBeDisabled();
    expect(send()).toHaveAttribute(
      "aria-describedby",
      expect.stringContaining(warning.id),
    );
    // Enter does not send it either.
    fireEvent.keyDown(composer(), { key: "Enter", keyCode: 13 });
    await act(async () => undefined);
    expect(mocks.send).not.toHaveBeenCalled();
    // Shortened, it can be sent again.
    write("a".repeat(LIMIT));
    expect(send()).toBeEnabled();
    expect(screen.queryByText(en.assistant.lengthExceeded)).toBeNull();
  });

  it("counts the message in the bytes a multi-byte text takes above the limit", async () => {
    await openConversation();
    // 42,667 characters of 3 bytes each: 128,001 bytes.
    write("你".repeat(42_667));
    expect(send()).toBeDisabled();
    expect(screen.getByText(en.assistant.lengthExceeded)).toBeVisible();
  });

  it.each([
    ["zh", "消息长度 85%", "消息过长，请缩短或作为文件发送"],
    [
      "ja",
      "メッセージの長さ 85%",
      "メッセージが長すぎます。短くするか、ファイルとして送信してください。",
    ],
  ])("says it in %s", async (language, hint, warning) => {
    i18n.addResourceBundle("zh", "translation", zh, true, true);
    i18n.addResourceBundle("ja", "translation", ja, true, true);
    await i18n.changeLanguage(language);
    mocks.listSessions.mockImplementation(async () =>
      listOf([current.session]),
    );
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole("textbox", { name: i18n.t("assistant.message") }),
      ).toBeEnabled(),
    );
    const field = screen.getByRole("textbox", {
      name: i18n.t("assistant.message"),
    });
    fireEvent.change(field, { target: { value: "a".repeat(LIMIT * 0.85) } });
    expect(screen.getByText(hint)).toBeVisible();
    fireEvent.change(field, { target: { value: "a".repeat(LIMIT + 1) } });
    expect(screen.getByText(warning)).toBeVisible();
  });
});

describe("scrolling to the end of a conversation", () => {
  const geometry = { height: 3000, view: 500, top: 0 };
  const scrollTo = vi.fn();
  const toEnd = () =>
    screen.queryByRole("button", { name: /Jump to the latest/ });
  /** The transcript's scroll area, with a size jsdom does not compute. */
  function scrollArea() {
    const area = screen
      .getByRole("article", { name: "Assistant" })
      .closest("[aria-busy]") as HTMLElement;
    Object.defineProperties(area, {
      scrollHeight: { configurable: true, get: () => geometry.height },
      clientHeight: { configurable: true, get: () => geometry.view },
      scrollTop: {
        configurable: true,
        get: () => geometry.top,
        set: (value: number) => {
          geometry.top = value;
        },
      },
      scrollTo: { configurable: true, value: scrollTo },
    });
    return area;
  }
  const scrollToTop = (area: HTMLElement, top: number) => {
    geometry.top = top;
    fireEvent.scroll(area);
  };
  function deferDetail() {
    let resolveDetail!: (detail: AssistantSessionDetail) => void;
    mocks.getSession.mockReturnValue(
      new Promise<AssistantSessionDetail>((resolve) => {
        resolveDetail = resolve;
      }),
    );
    return () => act(async () => resolveDetail(current));
  }
  const run = { runId: "run-1", operationId: "operation-1" };
  /** A conversation with a reply being written, as when it is reopened. */
  async function openRunning() {
    current = {
      ...current,
      session: { ...session, activeRun: run },
      messages: [
        { id: "q", role: "user", content: "Question", createdAt: 1 },
        {
          id: "a",
          role: "assistant",
          content: "Saved prefix",
          status: "streaming",
          createdAt: 2,
        },
      ],
    };
    await openConversation();
    await screen.findByText("Saved prefix");
    return scrollArea();
  }
  const write = (delta: string) =>
    act(() =>
      mocks.listener?.({
        sessionId: "session-a",
        ...run,
        type: "text_delta",
        data: { delta, messageId: "a" },
      }),
    );

  beforeEach(() => {
    Object.assign(geometry, { height: 3000, view: 500, top: 0 });
    scrollTo.mockReset();
  });

  it("offers no button while the view is at the end", async () => {
    const area = await openRunning();
    scrollToTop(area, 2500);
    expect(toEnd()).toBeNull();
    // Within 100px of the end still counts as following it.
    scrollToTop(area, 2420);
    expect(toEnd()).toBeNull();
  });

  it("offers an icon button above the composer once the view has left the end", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    const button = screen.getByRole("button", { name: "Jump to the latest" });
    expect(button).toHaveTextContent("");
    expect(button).toHaveClass("absolute", "rounded-full");
    expect(button.querySelector("svg")).not.toBeNull();
    expect(screen.queryByTestId("scroll-to-end-dot")).toBeNull();
  });

  it("marks new content that arrives while the reader is away", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    write(" and more");
    await screen.findByText("Saved prefix and more");
    expect(
      await screen.findByRole("button", {
        name: "Jump to the latest (new content below)",
      }),
    ).toBeVisible();
    expect(screen.getByTestId("scroll-to-end-dot")).toBeInTheDocument();
    // The reader's place is not taken away.
    expect(geometry.top).toBe(1000);
  });

  it("goes away, with its mark, once the reader scrolls back to the end", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    write(" and more");
    await screen.findByTestId("scroll-to-end-dot");
    scrollToTop(area, 2450);
    expect(toEnd()).toBeNull();
    scrollToTop(area, 1000);
    expect(
      screen.getByRole("button", { name: "Jump to the latest" }),
    ).toBeVisible();
  });

  it("scrolls smoothly to the end on click and goes on following the reply", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    write(" and more");
    await userEvent.click(
      await screen.findByRole("button", {
        name: "Jump to the latest (new content below)",
      }),
    );
    expect(scrollTo).toHaveBeenCalledWith({ top: 3000, behavior: "smooth" });
    expect(toEnd()).toBeNull();
    // The jump's own scroll events start far from the end and must not end
    // the following.
    scrollToTop(area, 1500);
    expect(toEnd()).toBeNull();
    scrollToTop(area, 2600);
    // Once there, new words keep the end in view.
    geometry.height = 3400;
    write(" even more");
    await screen.findByText("Saved prefix and more even more");
    expect(geometry.top).toBe(3400);
  });

  it("lets the reader leave while a jump is under way", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    await userEvent.click(
      screen.getByRole("button", { name: "Jump to the latest" }),
    );
    fireEvent.wheel(area);
    scrollToTop(area, 900);
    expect(
      screen.getByRole("button", { name: "Jump to the latest" }),
    ).toBeVisible();
  });

  it("lets the reader leave with a key that scrolls while a jump is under way", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    await userEvent.click(
      screen.getByRole("button", { name: "Jump to the latest" }),
    );
    fireEvent.keyDown(area, { key: "PageUp" });
    scrollToTop(area, 900);
    expect(
      screen.getByRole("button", { name: "Jump to the latest" }),
    ).toBeVisible();
  });

  it("hands focus to the message box when the button that had it goes away", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    const button = screen.getByRole("button", { name: "Jump to the latest" });
    act(() => button.focus());
    await userEvent.keyboard("{Enter}");
    expect(toEnd()).toBeNull();
    expect(composer()).toHaveFocus();
  });

  it("leaves the focus alone when the button is used without it", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    const other = screen.getByRole("button", { name: "Conversation list" });
    act(() => other.focus());
    fireEvent.click(screen.getByRole("button", { name: "Jump to the latest" }));
    expect(toEnd()).toBeNull();
    expect(other).toHaveFocus();
  });

  it.each([true, false])(
    "updates scrolling when no-intent repeated operation records change (following=%s)",
    async (following) => {
      const area = await openRunning();
      const startRead = (toolCallId: string) =>
        act(() =>
          mocks.listener?.({
            sessionId: "session-a",
            ...run,
            type: "tool_start",
            data: { messageId: "a", name: "read", toolCallId, args: {} },
          }),
        );
      startRead("first-read");
      expect(
        screen.queryByRole("button", { name: "Execution details" }),
      ).toBeNull();
      startRead("second-read");
      expect(
        screen.queryByRole("list", { name: "Recent operations" }),
      ).toBeNull();
      fireEvent.click(
        screen.getByRole("button", { name: "Execution details" }),
      );
      const activity = screen.getByRole("list", { name: "Recent operations" });
      expect(within(activity).getByText("2 recent calls")).toBeVisible();
      scrollToTop(area, following ? 2500 : 1000);
      expect(screen.queryByTestId("scroll-to-end-dot")).toBeNull();
      geometry.height = 3400;
      startRead("third-read");
      expect(within(activity).getAllByRole("listitem")).toHaveLength(1);
      expect(within(activity).getByText("3 recent calls")).toBeVisible();
      if (following) {
        expect(geometry.top).toBe(3400);
        expect(toEnd()).toBeNull();
      } else {
        expect(geometry.top).toBe(1000);
        expect(screen.getByTestId("scroll-to-end-dot")).toBeInTheDocument();
      }
    },
  );

  it("follows a reply the reader has not left", async () => {
    const area = await openRunning();
    scrollToTop(area, 2500);
    geometry.height = 3300;
    write(" and more");
    await screen.findByText("Saved prefix and more");
    expect(geometry.top).toBe(3300);
    expect(toEnd()).toBeNull();
  });

  it.each([true, false])(
    "keeps the reader's scroll preference when a reply and its reasoning are saved (following=%s)",
    async (following) => {
      const area = await openRunning();
      scrollToTop(area, following ? 2500 : 1000);
      const finalReply: AssistantMessage = {
        id: "a",
        role: "assistant",
        content: "Entire final answer",
        status: "completed",
        createdAt: 8,
        runId: run.runId,
      };
      current = {
        ...current,
        session: { ...current.session, activeRun: null },
        messages: [
          { ...current.messages[0], runId: run.runId },
          ...Array.from({ length: 5 }, (_, index) => ({
            id: `thought-${index}`,
            role: "assistant" as const,
            content: "",
            reasoning: "An intermediate thought",
            status: "completed" as const,
            createdAt: index + 2,
            runId: run.runId,
          })),
          finalReply,
        ],
      };
      geometry.height = 3900;
      act(() => {
        mocks.listener?.({
          sessionId: session.id,
          ...run,
          type: "message",
          data: { message: finalReply },
        });
        mocks.listener?.({
          sessionId: session.id,
          ...run,
          type: "run_end",
          data: { stopped: false, status: "completed" },
        });
      });
      await screen.findByText("Entire final answer");
      await waitFor(() =>
        expect(
          area.querySelector("details[data-reasoning-group]"),
        ).toBeInTheDocument(),
      );
      const group = area.querySelector("details[data-reasoning-group]")!;
      expect(group).not.toHaveAttribute("open");
      expect(group.querySelectorAll("[data-message-id]")).toHaveLength(5);
      expect(group).not.toContainElement(
        screen.getByText("Entire final answer"),
      );
      expect(geometry.top).toBe(following ? geometry.height : 1000);
      if (following) expect(toEnd()).toBeNull();
      else expect(screen.getByTestId("scroll-to-end-dot")).toBeInTheDocument();
    },
  );

  it("groups saved tool-round reasoning without swallowing an intervening answer or another turn", async () => {
    const thought = (
      id: string,
      runId: string,
      createdAt: number,
    ): AssistantMessage => ({
      id,
      runId,
      createdAt,
      role: "assistant",
      status: "completed",
      content: "",
      reasoning: `Plan the presentation: ${id}`,
    });
    current.messages = [
      {
        id: "user-a",
        role: "user",
        runId: "run-a",
        content: "Make a deck",
        createdAt: 1,
      },
      thought("choose-style", "run-a", 2),
      thought("plan-pages", "run-a", 3),
      {
        ...thought("confirm", "run-a", 4),
        content: "The slide plan is ready.",
      },
      thought("make-diagram", "run-a", 5),
      thought("check-slides", "run-a", 6),
      {
        id: "user-b",
        role: "user",
        runId: "run-b",
        content: "Hello",
        createdAt: 7,
      },
      thought("reply", "run-b", 8),
      {
        id: "complete-b",
        role: "assistant",
        runId: "run-b",
        status: "completed",
        content: "Hello there",
        createdAt: 9,
      },
    ];
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await screen.findByText("Hello there");
    const groups = [
      ...document.querySelectorAll<HTMLDetailsElement>(
        "details[data-reasoning-group]",
      ),
    ];
    expect(groups).toHaveLength(2);
    expect(
      groups.map((group) =>
        [...group.querySelectorAll<HTMLElement>("[data-message-id]")].map(
          (entry) => entry.dataset.messageId,
        ),
      ),
    ).toEqual([
      ["choose-style", "plan-pages"],
      ["make-diagram", "check-slides"],
    ]);
    expect(screen.getByText("The slide plan is ready.")).toBeVisible();
    expect(
      document
        .querySelector('[data-message-id="reply"]')
        ?.closest("[data-reasoning-group]"),
    ).toBeNull();
    await userEvent.click(groups[0].querySelector("summary")!);
    const first = groups[0].querySelector("[data-reasoning] summary")!;
    await userEvent.click(first);
    expect(
      screen.getByText("Plan the presentation: choose-style"),
    ).toBeVisible();
    expect(groups[1]).not.toHaveAttribute("open");
  });

  it("scrolls to the saved answer when a slow conversation finishes opening", async () => {
    current.messages = [
      { id: "question", role: "user", content: "Question", createdAt: 1 },
      ...Array.from({ length: 5 }, (_, index) => ({
        id: `thought-${index}`,
        role: "assistant" as const,
        content: "",
        reasoning: "One step of reasoning",
        status: "completed" as const,
        createdAt: index + 2,
      })),
      {
        id: "final-answer",
        role: "assistant",
        content: "Final answer",
        status: "completed",
        createdAt: 8,
      },
    ];
    const resolveDetail = deferDetail();
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    const loading = await screen.findByRole("status", {
      name: i18n.t("assistant.loading"),
    });
    const area = loading.closest("[aria-busy]") as HTMLElement;
    expect(area).not.toBeNull();
    Object.defineProperties(area, {
      scrollHeight: {
        configurable: true,
        get: () =>
          area.querySelector('[data-message-id="final-answer"]')
            ? geometry.height
            : geometry.view,
      },
      clientHeight: { configurable: true, get: () => geometry.view },
      scrollTop: {
        configurable: true,
        get: () => geometry.top,
        set: (value: number) => {
          geometry.top = Math.min(value, area.scrollHeight - area.clientHeight);
        },
      },
    });
    await resolveDetail();
    expect(area).toHaveAttribute("aria-busy", "false");
    expect(loading).not.toBeInTheDocument();
    expect(screen.getByText("Final answer")).toBeVisible();
    expect(area.querySelectorAll("[data-reasoning]")).toHaveLength(5);
    expect(area.scrollTop).toBe(geometry.height - geometry.view);
  });

  it("keeps a search hit until its slow conversation is visible", async () => {
    current.messages = [
      {
        id: "search-hit",
        role: "user",
        content: "Searched text",
        createdAt: 1,
      },
      {
        id: "final-answer",
        role: "assistant",
        content: "Latest answer",
        status: "completed",
        createdAt: 2,
      },
    ];
    mocks.listSessions.mockImplementation(async (_deleted, search) => ({
      ...listOf([current.session]),
      matches: search ? { [session.id]: "search-hit" } : {},
    }));
    const resolveDetail = deferDetail();
    render(page());
    await screen.findByRole("button", { name: /My conversation/ });
    await searchFor("Searched");
    await waitFor(() =>
      expect(mocks.listSessions).toHaveBeenLastCalledWith(false, "Searched"),
    );
    await userEvent.click(
      screen.getByRole("button", { name: /My conversation/ }),
    );
    const loading = await screen.findByRole("status", {
      name: i18n.t("assistant.loading"),
    });
    const scrollToMatch = vi.mocked(Element.prototype.scrollIntoView);
    expect(scrollToMatch).not.toHaveBeenCalled();
    await resolveDetail();
    expect(loading).not.toBeInTheDocument();
    expect(screen.getByText("Latest answer")).toBeVisible();
    expect(scrollToMatch).toHaveBeenCalledWith({ block: "center" });
    expect(scrollToMatch.mock.contexts.at(-1)).toHaveAttribute(
      "data-message-id",
      "search-hit",
    );
  });

  it("starts at the end again in another conversation", async () => {
    const area = await openRunning();
    scrollToTop(area, 1000);
    expect(
      screen.getByRole("button", { name: "Jump to the latest" }),
    ).toBeVisible();
    await userEvent.click(
      screen.getByRole("button", { name: "New conversation" }),
    );
    await waitFor(() => expect(toEnd()).toBeNull());
  });
});

describe("streamed words", () => {
  const frame = () => act(() => void vi.advanceTimersByTime(20));
  let sent: AssistantRunRef & { sessionId: string };
  let hook: ReturnType<
    typeof renderHook<ReturnType<typeof useAssistant>, void>
  >;
  let renders = 0;
  const emit = (type: string, data: Record<string, unknown>) =>
    act(() =>
      mocks.listener?.({ ...sent, type, data } as unknown as AssistantEvent),
    );
  const words = (count: number, prefix = "w") =>
    Array.from({ length: count }, (_, index) => `${prefix}${index} `);

  beforeEach(async () => {
    renders = 0;
    hook = renderHook(() => {
      renders += 1;
      return useAssistant(true);
    });
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    // The backend never answers the send: the run stays the one followed.
    mocks.send.mockReturnValue(new Promise(() => undefined));
    act(() => void hook.result.current.send());
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    sent = mocks.send.mock.calls[0][0];
    // Frames are driven by the test from here on.
    vi.useFakeTimers({
      toFake: ["requestAnimationFrame", "cancelAnimationFrame"],
    });
  });
  afterEach(() => vi.useRealTimers());

  it("are shown together with the next frame, with nothing lost", () => {
    const text = words(200);
    const thinking = words(20, "t");
    act(() => {
      for (const delta of text) {
        mocks.listener?.({
          ...sent,
          type: "text_delta",
          data: { delta, messageId: "reply" },
        } as AssistantEvent);
      }
      for (const delta of thinking) {
        mocks.listener?.({
          ...sent,
          type: "thinking_delta",
          data: { delta, messageId: "reply" },
        } as AssistantEvent);
      }
    });
    // Nothing on screen yet: a frame has not come.
    expect(hook.result.current.stream?.content).toBe("");
    expect(hook.result.current.stream?.reasoning).toBeUndefined();
    frame();
    expect(hook.result.current.stream?.content).toBe(text.join(""));
    expect(hook.result.current.stream?.reasoning).toBe(thinking.join(""));
    // Words after that start the next batch.
    emit("text_delta", { delta: "tail", messageId: "reply" });
    expect(hook.result.current.stream?.content).toBe(text.join(""));
    frame();
    expect(hook.result.current.stream?.content).toBe(`${text.join("")}tail`);
  });

  it("draw the screen once per frame, however many arrive", () => {
    // The first words end the reading of the files, which is its own change.
    emit("text_delta", { delta: "First", messageId: "reply" });
    frame();
    const drawn = renders;
    // Each word arrives on its own, as events do.
    for (const delta of words(100))
      emit("text_delta", { delta, messageId: "reply" });
    frame();
    // One draw for the frame (React may spend one more on an update that
    // changes nothing), where one draw per word would be 100.
    expect(renders - drawn).toBeLessThanOrEqual(2);
    expect(hook.result.current.stream?.content).toBe(
      `First${words(100).join("")}`,
    );
    // A frame with nothing new draws nothing.
    const settled = renders;
    frame();
    expect(renders).toBe(settled);
  });

  it("are shown at once when the saved reply arrives, and not added to it later", () => {
    emit("text_delta", { delta: "Streamed ", messageId: "reply" });
    emit("message", {
      message: {
        id: "reply",
        role: "assistant",
        content: "Saved reply",
        status: "completed",
        createdAt: 1,
      },
    });
    expect(hook.result.current.stream?.content).toBe("Saved reply");
    frame();
    expect(hook.result.current.stream?.content).toBe("Saved reply");
  });

  it("are shown at once when the run fails", () => {
    emit("text_delta", { delta: "Half an answer", messageId: "reply" });
    emit("error", { code: "assistant_provider_failed" });
    expect(hook.result.current.stream?.content).toBe("Half an answer");
    expect(hook.result.current.error).not.toBeNull();
  });

  it("are shown at once when the run ends", async () => {
    emit("text_delta", { delta: "The last words", messageId: "reply" });
    emit("run_end", { status: "completed" });
    expect(hook.result.current.stream?.content).toBe("The last words");
    expect(hook.result.current.run).toBeNull();
    // The saved transcript is read next and replaces the streamed reply.
    await act(async () => undefined);
  });

  it("are dropped with the conversation they belong to, even when it is opened again", async () => {
    emit("text_delta", { delta: "Left behind", messageId: "reply" });
    act(() => hook.result.current.select(null));
    // The run is still being sent, so opening its conversation follows it.
    act(() => hook.result.current.select(session.id));
    expect(hook.result.current.run).not.toBeNull();
    frame();
    expect(hook.result.current.stream?.content).toBe("");
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
  });
});

describe("the model picker in the header", () => {
  const vendorModels = (extra: Partial<AssistantBootstrap> = {}) =>
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [
        {
          ...model("openai/gpt-5", "OpenAI: GPT-5"),
          vendor: "openai",
          shortName: "GPT-5",
          created: 20,
        },
        {
          ...model("anthropic/claude-sonnet-5", "Claude Sonnet 5"),
          vendor: "anthropic",
          created: 10,
        },
        {
          ...model("balanced", "Balanced model"),
          created: 30,
        },
      ],
      defaultModelId: "openai/gpt-5",
      ...extra,
    });
  const openPicker = async () => {
    await userEvent.click(
      screen.getByRole("combobox", { name: "Choose model" }),
    );
    return screen.findByRole("listbox");
  };

  it("lists the catalog's models by vendor, and picks across the groups", async () => {
    vendorModels();
    current.session.modelId = "openai/gpt-5";
    await openConversation();
    const listbox = await openPicker();
    expect(
      within(listbox)
        .getAllByRole("group")
        .map(
          (group) =>
            document.getElementById(group.getAttribute("aria-labelledby") ?? "")
              ?.textContent,
        ),
    ).toEqual(["OpenAI", "Anthropic", "Other"]);
    await userEvent.click(
      within(listbox).getByRole("option", { name: /Claude Sonnet 5/ }),
    );
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({ modelId: "anthropic/claude-sonnet-5" }),
      ),
    );
  });

  it("names the chosen model on the header's button as its row does, in full in its tooltip", async () => {
    vendorModels();
    current.session.modelId = "openai/gpt-5";
    await openConversation();
    const button = screen.getByRole("combobox", { name: "Choose model" });
    expect(button).toHaveTextContent(/^GPT-5$/);
    expect(button).toHaveAttribute("title", "OpenAI: GPT-5");
  });

  it("says some models are unavailable when the backend could not read a catalog", async () => {
    vendorModels({ partial: ["anthropic"] });
    await openConversation();
    await openPicker();
    expect(
      screen.getByText("Some models are temporarily unavailable"),
    ).toBeVisible();
  });

  it("says nothing of it when the catalogs were read, or the backend sends no list", async () => {
    vendorModels({ partial: [] });
    await openConversation();
    await openPicker();
    expect(screen.queryByText(/temporarily unavailable/)).toBeNull();
  });
});

describe("thinking", () => {
  const thinker = {
    ...model("balanced", "Balanced model"),
    reasoning: true,
    thinkingLevels: [
      "low",
      "medium",
      "high",
    ] as AssistantModel["thinkingLevels"],
  };
  const withThinker = () =>
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [thinker, model("fast", "Fast model")],
    });
  const menu = () => screen.getByRole("combobox", { name: "Thinking" });
  const choose = async (name: string) => {
    await userEvent.click(menu());
    await userEvent.click(await screen.findByRole("option", { name }));
  };
  const startRun = async () => {
    await userEvent.type(composer(), "Hello");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    return mocks.send.mock.calls[0][0];
  };
  const emitFor =
    (sent: AssistantRunRef & { sessionId: string }) =>
    (type: string, data: Record<string, unknown>) =>
      act(() =>
        mocks.listener?.({ ...sent, type, data } as unknown as AssistantEvent),
      );

  describe("the control in the composer", () => {
    it("sits in the composer, saying the default until a level is chosen", async () => {
      withThinker();
      await openConversation();
      const control = menu();
      expect(control).toHaveTextContent("Thinking: Default");
      expect(control.closest("footer")).toBe(composer().closest("footer"));
    });

    it("is hidden for a model that offers no levels, and follows the model", async () => {
      withThinker();
      await openConversation();
      expect(menu()).toBeVisible();
      await userEvent.click(
        screen.getByRole("combobox", { name: "Choose model" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /Fast model/ }),
      );
      await waitFor(() =>
        expect(screen.queryByRole("combobox", { name: "Thinking" })).toBeNull(),
      );
    });

    it("is not offered at all when no model has levels", async () => {
      await openConversation();
      expect(screen.queryByRole("combobox", { name: "Thinking" })).toBeNull();
    });

    it("saves the level in the conversation, naming it on the control", async () => {
      withThinker();
      await openConversation();
      await choose("Medium");
      await waitFor(() =>
        expect(mocks.updateSession).toHaveBeenCalledWith({
          sessionId: "session-a",
          thinkingLevel: "medium",
          expectedOwner: capabilities.owner,
          expectedGeneration: capabilities.authorityGeneration,
        }),
      );
      await waitFor(() => expect(menu()).toHaveTextContent("Thinking: Medium"));
    });

    it("clears the level with the default", async () => {
      withThinker();
      current.session.thinkingLevel = "high";
      await openConversation();
      expect(menu()).toHaveTextContent("Thinking: High");
      await choose("Default");
      await waitFor(() =>
        expect(mocks.updateSession).toHaveBeenCalledWith(
          expect.objectContaining({ thinkingLevel: "default" }),
        ),
      );
    });

    it("reads a saved level the model does not offer as the default", async () => {
      withThinker();
      current.session.thinkingLevel = "xhigh";
      await openConversation();
      expect(menu()).toHaveTextContent("Thinking: Default");
    });

    it("never stops a running reply", async () => {
      withThinker();
      await openConversation();
      await startRun();
      expect(menu()).toBeEnabled();
      await choose("High");
      await waitFor(() =>
        expect(mocks.updateSession).toHaveBeenCalledWith(
          expect.objectContaining({ thinkingLevel: "high" }),
        ),
      );
      expect(mocks.stop).not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: "Stop" })).toBeVisible();
    });

    it("goes with the composer when the conversation is in the trash", async () => {
      withThinker();
      current.session.deletedAt = 10;
      render(page());
      await userEvent.click(
        await screen.findByRole("button", { name: "Trash" }),
      );
      await userEvent.click(
        await screen.findByRole("button", { name: /My conversation/ }),
      );
      await screen.findByRole("button", { name: "Restore" });
      expect(screen.queryByRole("combobox", { name: "Thinking" })).toBeNull();
    });
  });

  describe("before the first message", () => {
    beforeEach(() => {
      mocks.listSessions.mockResolvedValue(listOf([]));
      withThinker();
    });

    it("keeps the choice and saves it on the conversation the first message creates, before it is sent", async () => {
      render(page());
      await waitFor(() => expect(menu()).toBeEnabled());
      await choose("Medium");
      expect(menu()).toHaveTextContent("Thinking: Medium");
      expect(mocks.createSession).not.toHaveBeenCalled();
      await userEvent.type(composer(), "First question");
      await userEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(mocks.send).toHaveBeenCalled());
      expect(mocks.createSession).toHaveBeenCalledWith({
        modelId: "balanced",
        webSearch: false,
      });
      expect(mocks.updateSession).toHaveBeenCalledWith({
        sessionId: "session-a",
        thinkingLevel: "medium",
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
      });
      // Drafts are saved with updates too: find the one that carries the level.
      const saved = mocks.updateSession.mock.calls.findIndex(
        ([patch]) => patch.thinkingLevel,
      );
      expect(saved).toBeGreaterThanOrEqual(0);
      const at = mocks.updateSession.mock.invocationCallOrder[saved];
      expect(mocks.createSession.mock.invocationCallOrder[0]).toBeLessThan(at);
      expect(at).toBeLessThan(mocks.send.mock.invocationCallOrder[0]);
    });

    it("saves nothing extra when the default was kept", async () => {
      render(page());
      await waitFor(() => expect(composer()).toBeEnabled());
      await userEvent.type(composer(), "First question");
      await userEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(mocks.send).toHaveBeenCalled());
      // Only drafts are saved.
      expect(
        mocks.updateSession.mock.calls.some(
          ([patch]) => "thinkingLevel" in patch,
        ),
      ).toBe(false);
    });

    it("starts over when another model is chosen for it", async () => {
      render(page());
      await waitFor(() => expect(menu()).toBeEnabled());
      await choose("High");
      await userEvent.click(
        screen.getByRole("combobox", { name: "Choose model" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /Fast model/ }),
      );
      expect(screen.queryByRole("combobox", { name: "Thinking" })).toBeNull();
      await userEvent.click(
        screen.getByRole("combobox", { name: "Choose model" }),
      );
      await userEvent.click(
        await screen.findByRole("option", { name: /Balanced model/ }),
      );
      expect(menu()).toHaveTextContent("Thinking: Default");
    });

    it("tells a failure to save the level, and still sends the message", async () => {
      mocks.updateSession.mockRejectedValueOnce(
        "assistant_invalid_thinking_level",
      );
      render(page());
      await waitFor(() => expect(menu()).toBeEnabled());
      await choose("Low");
      await userEvent.type(composer(), "First question");
      await userEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(mocks.send).toHaveBeenCalled());
      expect(await screen.findByRole("alert")).toHaveTextContent(
        "This model doesn't offer that thinking level. Choose another one.",
      );
    });
  });

  describe("the live timer", () => {
    afterEach(() => vi.useRealTimers());
    const steps = [
      { step: "Draft the answer", status: "in_progress" },
      { step: "Check the examples", status: "pending" },
    ];

    it("shows one task timer while reasoning stays secondary, then restores the saved reasoning duration", async () => {
      vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
      await openConversation();
      const emit = emitFor(await startRun());
      const reply = () => screen.getByRole("article", { name: "Assistant" });
      expect(within(reply()).getByRole("status")).toHaveTextContent(
        "Working on your request",
      );
      emit("run_start", { messageId: "reply", webSearch: false });
      emit("task_plan", { messageId: "reply", startedAt: Date.now(), steps });
      emit("thinking_start", { messageId: "reply" });
      const progress = within(reply()).getByRole("region", {
        name: "Task progress",
      });
      expect(within(progress).getByRole("status")).toHaveTextContent(
        "Organizing the next steps",
      );
      expect(within(progress).getByRole("status")).not.toHaveClass("sr-only");
      expect(screen.queryByText(/Thinking for/)).toBeNull();
      expect(screen.getByText("Elapsed 0s")).toBeVisible();
      act(() => void vi.advanceTimersByTime(3000));
      expect(screen.getByText("Elapsed 3s")).toBeVisible();
      emit("thinking_delta", { messageId: "reply", delta: "Hmm" });
      act(() => void vi.advanceTimersByTime(1000));
      expect(screen.getByText("Elapsed 4s")).toBeVisible();
      expect(screen.getByText("Reasoning details")).toBeVisible();
      emit("text_delta", { messageId: "reply", delta: "Answer" });
      act(() => void vi.advanceTimersByTime(10_000));
      expect(screen.getByText("Elapsed 14s")).toBeVisible();
      emit("message", {
        message: {
          id: "reply",
          role: "assistant",
          content: "Answer",
          reasoning: "Hmm",
          reasoningMs: 4000,
          completedAt: Date.now(),
          status: "completed",
          createdAt: 2,
        },
      });
      expect(screen.getByText("Thought for 4 seconds")).toBeVisible();
      const summary = within(reply()).getByRole("region", {
        name: "Task progress",
      });
      expect(summary).toHaveTextContent("0/2 steps");
      expect(summary).toHaveTextContent("Elapsed 14s");
      expect(
        within(summary).queryByRole("list", { name: "Task steps" }),
      ).toBeNull();
      expect(screen.queryByText(/Thinking for/)).toBeNull();
    });

    it("keeps task elapsed time distinct from rounded saved reasoning seconds", async () => {
      vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
      await openConversation();
      const emit = emitFor(await startRun());
      emit("run_start", { messageId: "reply", webSearch: false });
      emit("task_plan", { messageId: "reply", startedAt: Date.now(), steps });
      emit("thinking_start", { messageId: "reply" });
      emit("thinking_delta", { messageId: "reply", delta: "Hmm" });
      act(() => void vi.advanceTimersByTime(4600));
      expect(screen.getByText("Elapsed 4s")).toBeVisible();
      expect(screen.getByText("Reasoning details")).toBeVisible();
      emit("thinking_end", { messageId: "reply" });
      act(() => void vi.advanceTimersByTime(10_000));
      expect(screen.getByText("Elapsed 14s")).toBeVisible();
      emit("message", {
        message: {
          id: "reply",
          role: "assistant",
          content: "Answer",
          reasoning: "Hmm",
          reasoningMs: 4600,
          status: "completed",
          createdAt: 2,
        },
      });
      expect(screen.getByText("Thought for 5 seconds")).toBeVisible();
    });

    it("shows a disclosure only after reasoning text arrives", async () => {
      await openConversation();
      const emit = emitFor(await startRun());
      vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
      emit("thinking_start", { messageId: "reply" });
      expect(screen.getByText(i18n.t("assistant.typing"))).toBeVisible();
      expect(
        screen.queryByRole("region", { name: "Task progress" }),
      ).toBeNull();
      expect(document.querySelector("[data-reasoning]")).toBeNull();
      emit("thinking_delta", { messageId: "reply", delta: "Hmm" });
      // A non-delta event flushes the animation-frame batch first.
      emit("thinking_end", { messageId: "reply" });
      const disclosure = screen
        .getByText("Hmm")
        .closest("details[data-reasoning]");
      expect(disclosure).not.toBeNull();
      expect(disclosure).not.toHaveAttribute("open");
      expect(disclosure).not.toHaveClass("bg-card-2");
      expect(screen.getByText("Reasoning details")).toBeVisible();
    });

    it("keeps the saved duration once the reply is saved and the transcript is read again", async () => {
      await openConversation();
      const sent = await startRun();
      const emit = emitFor(sent);
      emit("thinking_start", { messageId: "reply" });
      emit("text_delta", { messageId: "reply", delta: "Answer" });
      current = {
        ...current,
        messages: [
          { id: "u", role: "user", content: "Hello", createdAt: 1 },
          {
            id: "reply",
            role: "assistant",
            content: "Answer",
            reasoning: "Because",
            reasoningMs: 7600,
            status: "completed",
            createdAt: 2,
          },
        ],
      };
      emit("run_end", { stopped: false, status: "completed" });
      expect(await screen.findByText("Thought for 8 seconds")).toBeVisible();
      expect(screen.getByText("Because")).toBeInTheDocument();
    });

    it("shows no thinking caption for a reply whose provider hides its reasoning", async () => {
      await openConversation();
      const sent = await startRun();
      const emit = emitFor(sent);
      emit("text_delta", { messageId: "reply", delta: "Answer" });
      current = {
        ...current,
        messages: [
          { id: "u", role: "user", content: "Hello", createdAt: 1 },
          {
            id: "reply",
            role: "assistant",
            content: "Answer",
            reasoningMs: null,
            status: "completed",
            createdAt: 2,
          },
        ],
      };
      emit("run_end", { stopped: false, status: "completed" });
      await screen.findByRole("button", { name: "Send" });
      await waitFor(() =>
        expect(screen.getByText("Answer")).toBeInTheDocument(),
      );
      expect(screen.queryByText(/Thought for|Thinking for/)).toBeNull();
    });
  });
});

describe("the followed reply's thinking", () => {
  let sent: AssistantRunRef & { sessionId: string };
  let hook: ReturnType<
    typeof renderHook<ReturnType<typeof useAssistant>, void>
  >;
  const emit = (
    type: string,
    data: Record<string, unknown>,
    over: Partial<AssistantRunRef> = {},
  ) =>
    act(() =>
      mocks.listener?.({
        ...sent,
        ...over,
        type,
        data,
      } as unknown as AssistantEvent),
    );
  const clock = (ms: number) => act(() => void vi.advanceTimersByTime(ms));
  const thinking = () => hook.result.current.thinking;

  beforeEach(async () => {
    hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Question"));
    mocks.send.mockReturnValue(new Promise(() => undefined));
    act(() => void hook.result.current.send());
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    sent = mocks.send.mock.calls[0][0];
    vi.useFakeTimers({
      toFake: ["Date", "requestAnimationFrame", "cancelAnimationFrame"],
    });
    vi.setSystemTime(1_000_000);
  });
  afterEach(() => vi.useRealTimers());

  it("is nothing until the host says the reply began to think", () => {
    expect(thinking()).toBeNull();
    emit("text_delta", { delta: "Hello", messageId: "reply" });
    expect(thinking()).toBeNull();
  });

  it("starts a span at thinking_start", () => {
    emit("thinking_start", { messageId: "reply" });
    expect(thinking()).toEqual({
      runId: sent.runId,
      doneMs: 0,
      since: 1_000_000,
    });
  });

  it("goes on through the reasoning, and ends the span at the first text", () => {
    emit("thinking_start", { messageId: "reply" });
    clock(1500);
    emit("thinking_delta", { delta: "Hmm", messageId: "reply" });
    expect(thinking()?.since).toBe(1_000_000);
    clock(1000);
    emit("text_delta", { delta: "Answer", messageId: "reply" });
    expect(thinking()).toEqual({
      runId: sent.runId,
      doneMs: 2500,
      since: null,
    });
    // More text changes nothing.
    clock(5000);
    emit("text_delta", { delta: " more", messageId: "reply" });
    expect(thinking()?.doneMs).toBe(2500);
  });

  it("ends the span at thinking_end, not at the text the runtime holds back", () => {
    emit("thinking_start", { messageId: "reply" });
    clock(1500);
    emit("thinking_end", { messageId: "reply" });
    expect(thinking()).toEqual({
      runId: sent.runId,
      doneMs: 1500,
      since: null,
    });
    clock(2000);
    emit("text_delta", { delta: "Answer", messageId: "reply" });
    expect(thinking()?.doneMs).toBe(1500);
  });

  it("ends the span at a tool call, and adds the next span to it", () => {
    emit("thinking_start", { messageId: "reply" });
    clock(2000);
    emit("tool_start", {
      messageId: "reply",
      name: "web_search",
      toolCallId: "c1",
      args: { query: "x" },
    });
    expect(thinking()).toMatchObject({ doneMs: 2000, since: null });
    clock(4000);
    emit("thinking_start", { messageId: "reply" });
    clock(3000);
    emit("text_delta", { delta: "Answer", messageId: "reply" });
    expect(thinking()).toMatchObject({ doneMs: 5000, since: null });
  });

  it("ends the span when the reply fails", () => {
    emit("thinking_start", { messageId: "reply" });
    clock(2000);
    emit("error", { code: "assistant_provider_failed" });
    expect(thinking()).toMatchObject({ doneMs: 2000, since: null });
  });

  it("gives way to the saved reply's own duration once it is saved", () => {
    emit("thinking_start", { messageId: "reply" });
    clock(2000);
    emit("message", {
      message: {
        id: "reply",
        role: "assistant",
        content: "Saved",
        reasoning: "Because",
        reasoningMs: 2100,
        status: "completed",
        createdAt: 1,
      },
    });
    expect(thinking()).toBeNull();
    expect(hook.result.current.stream?.reasoningMs).toBe(2100);
  });

  it("is gone when the run ends", async () => {
    emit("thinking_start", { messageId: "reply" });
    emit("run_end", { stopped: false, status: "completed" });
    expect(thinking()).toBeNull();
    await act(async () => undefined);
  });

  it("is dropped with the conversation it belongs to", async () => {
    emit("thinking_start", { messageId: "reply" });
    act(() => hook.result.current.select(null));
    act(() => hook.result.current.select(session.id));
    expect(thinking()).toBeNull();
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
  });

  it("ignores a run it does not follow", () => {
    emit("thinking_start", { messageId: "reply" }, { runId: "another-run" });
    expect(thinking()).toBeNull();
  });
});

describe("generation tools", () => {
  const imageModel: AssistantModel = {
    ...model("image/test", "Image Test"),
    kind: "image",
    image: {
      generations: true,
      edits: true,
      n: true,
      sizes: ["1024x1024", "1536x1024"],
      qualities: ["low", "high"],
      perImagePrice: "0.02",
      tokenPricing: null,
    },
  };
  const videoModel: AssistantModel = {
    ...model("video/test", "Video Test"),
    kind: "video",
    video: {
      modes: ["t2v", "i2v"],
      resolutions: ["480p", "720p"],
      defaultResolution: "480p",
      minDuration: 4,
      maxDuration: 8,
      supportsAudio: true,
      aspectRatios: ["16:9"],
      fromPricePerSecond: "0.02",
    },
  };
  const withMedia = () =>
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [...capabilities.models, imageModel, videoModel],
    });
  const startRun = async (text = "Draw a fox") => {
    await userEvent.type(composer(), text);
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    const emit = (type: string, data: Record<string, unknown>) =>
      act(() =>
        mocks.listener?.({ ...sent, type, data } as unknown as AssistantEvent),
      );
    emit("run_start", { messageId: "reply", webSearch: false });
    return emit;
  };
  const imageResult = {
    toolCallId: "call-1",
    kind: "image",
    model: "image/test",
    params: { size: "1024x1024", quality: "low" },
    prompt: "a red fox in snow",
    inputIds: [],
    status: "completed",
    outputs: ["file-1"],
    cost: "0.02",
    apex: "ofox.ai",
  };
  const generatedFile: AssistantAttachment = {
    id: "file-1",
    name: "generated-1.png",
    mimeType: "image/png",
    sizeBytes: 10,
    status: "ready",
    reason: null,
    details: null,
    origin: "generated",
    sourceMessageId: "reply",
  };
  beforeEach(() => {
    withMedia();
    mocks.updateSession.mockImplementation(async (patch) => ({
      ...current.session,
      ...patch,
    }));
  });

  const storyboard: AssistantMessage = {
    id: "reply",
    role: "assistant",
    status: "completed",
    content: "Your storyboard is ready.",
    createdAt: 3,
    videoProject: {
      title: "Morning light",
      shots: [
        {
          id: "a",
          duration: 4,
          sellingPoint: "Glass texture",
          composition: "Backlit bottle, front view",
          camera: "Slow push in",
        },
        {
          id: "b",
          duration: 11,
          sellingPoint: "Bottle silhouette",
          composition: "Center the label",
          camera: "Pull back",
        },
      ],
    },
  };

  function ProjectLinks() {
    const shell = useShell();
    const open = (generation: number, messageId: string) =>
      shell.locateVideoProject({
        owner: capabilities.owner,
        generation,
        apex: "ofox.ai",
        sessionId: session.id,
        messageId,
      });
    return (
      <>
        <button onClick={() => open(1, storyboard.id)}>From library</button>
        <button onClick={() => open(2, storyboard.id)}>Stale link</button>
        <button onClick={() => open(1, "missing")}>Removed project</button>
      </>
    );
  }
  const linkedPage = () => (
    <ShellProvider openSettings={() => undefined}>
      <ProjectLinks />
      <AssistantPage />
    </ShellProvider>
  );
  const savedProject = {
    ...storyboard,
    videoProject: { ...storyboard.videoProject!, apex: "ofox.ai" },
  };
  it("reflects a live provider event in the matching storyboard without requoting or resubmitting", async () => {
    const api = await import("@/lib/api/videoBudget");
    mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
    const media = {
      toolCallId: "shot-call",
      kind: "video" as const,
      apex: "ofox.ai",
      model: "video/test",
      status: "queued" as const,
      cost: null,
      params: { duration: 4, resolution: "480p" },
      inputIds: [],
      outputs: [],
      submittedAt: Date.now() - 30000,
    };
    const quote = vi.spyOn(api, "videoBudget").mockResolvedValue({
      version: "v",
      quotedAt: 100,
      inputIds: [],
      rows: [],
      planningUsd: "0",
      videoUsd: "0.08",
      previewUsd: "0",
      previewModel: null,
      firstUsd: "0.08",
      reserveUsd: "0.02",
      limitUsd: "0.1",
      customLimit: true,
      belowEstimate: false,
      complete: true,
      review: {
        state: "ready",
        spentUsd: "0",
        frames: [{ shotId: "a", attachmentId: "img" }],
      },
      filming: {
        state: "queued",
        jobs: [
          {
            shotId: "a",
            callId: media.toolCallId,
            status: "queued",
            heldUsd: "0.08",
          },
        ],
      },
    });
    try {
      current.messages = [{ ...savedProject, generations: [media] }];
      await openConversation();
      await userEvent.click(
        await screen.findByRole("button", { name: "View models and budget" }),
      );
      const workspace = within(
        screen.getByRole("complementary", { name: "Video storyboard" }),
      );
      expect(await workspace.findByText(/Shot 1 · Queued/)).toBeVisible();
      act(() =>
        mocks.listener?.({
          sessionId: session.id,
          runId: "video-run",
          operationId: "video-op",
          type: "media_progress",
          data: {
            owner: capabilities.owner,
            generation: 1,
            apex: "ofox.ai",
            messageId: savedProject.id,
            toolCallId: media.toolCallId,
            status: "in_progress",
            message: {
              ...savedProject,
              generations: [{ ...media, status: "in_progress" }],
            },
            usage: {},
            elapsedMs: 30000,
            updatedAt: Date.now() + 1000,
          },
        } as AssistantEvent),
      );
      expect(
        await workspace.findByText(/Shot 1 · Generating video/),
      ).toHaveTextContent(/· 3\d s/);
      expect(quote).toHaveBeenCalledTimes(1);
      expect(mocks.send).not.toHaveBeenCalled();
    } finally {
      quote.mockRestore();
    }
  });
  it("opens the budget from the matching reply once without submitting or losing the draft", async () => {
    const api = await import("@/lib/api/videoBudget");
    mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
    const quote = vi
      .spyOn(api, "videoBudget")
      .mockRejectedValue(new Error("offline"));
    try {
      current.messages = [
        savedProject,
        {
          ...savedProject,
          id: "newer",
          videoProject: { ...savedProject.videoProject, title: "Sunset" },
        },
      ];
      await openConversation();
      await userEvent.type(composer(), "Unsaved");
      const links = await screen.findAllByRole("button", {
        name: "View models and budget",
      });
      await userEvent.click(links[0]);
      const panel = screen.getByRole("complementary", {
        name: "Video storyboard",
      });
      expect(within(panel).getByText("Morning light")).toBeVisible();
      const button = within(panel).getByRole("button", {
        name: "Models & budget",
      });
      await waitFor(() => expect(button).toHaveFocus());
      expect(button).toHaveAttribute("aria-expanded", "true");
      expect(quote).toHaveBeenCalledTimes(1);
      expect(quote).toHaveBeenCalledWith(
        expect.objectContaining({ messageId: "reply" }),
        { action: "quote" },
      );
      expect(composer()).toHaveValue("Unsaved");
    } finally {
      quote.mockRestore();
    }
  });
  it("remixes only the open storyboard locally, even when another project is newer", async () => {
    const api = await import("@/lib/api/videoCut");
    const local = vi.spyOn(api, "videoCut");
    try {
      const files = {
        sources: [],
        outputs: [],
        timeline: { version: "draft", clips: [], outputId: "old" },
      };
      local
        .mockResolvedValueOnce(files)
        .mockResolvedValueOnce({
          ...files,
          timeline: { ...files.timeline, version: "new", outputId: "remix" },
          outputs: [{ id: "remix", name: "remix.mp4", sourceIds: [] }],
        })
        .mockResolvedValue(files);
      mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
      current.messages = [
        savedProject,
        {
          ...savedProject,
          id: "newer",
          videoProject: { ...savedProject.videoProject, title: "Sunset" },
        },
      ];
      render(linkedPage());
      await userEvent.click(
        screen.getByRole("button", { name: "From library" }),
      );
      await screen.findByRole("heading", { name: "Morning light" });
      await userEvent.type(composer(), "音乐再轻一点{Enter}");
      await waitFor(() =>
        expect(local).toHaveBeenCalledWith(
          expect.objectContaining({
            sessionId: session.id,
            messageId: savedProject.id,
            expectedOwner: capabilities.owner,
            expectedGeneration: 1,
          }),
          expect.objectContaining({
            action: "remix",
            version: "draft",
            change: { bus: "music", action: "softer" },
          }),
        ),
      );
      await waitFor(() => expect(composer()).toHaveValue(""));
      local.mockRejectedValueOnce("assistant_video_music_missing");
      await userEvent.type(composer(), "Lower the music{Enter}");
      await waitFor(() => expect(toasts.error).toHaveBeenCalled());
      expect(composer()).toHaveValue("Lower the music");
      expect(mocks.send).not.toHaveBeenCalled();
      expect(mocks.quoteMedia).not.toHaveBeenCalled();
    } finally {
      local.mockRestore();
    }
  });
  it("hides a previously loaded library storyboard when a same-session reload fails", async () => {
    mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
    current.messages = [savedProject];
    render(linkedPage());
    const trigger = screen.getByRole("button", { name: "From library" });
    await userEvent.click(trigger);
    await screen.findByRole("heading", { name: "Morning light" });
    mocks.getSession.mockRejectedValueOnce("assistant_session_not_found");
    await userEvent.click(trigger);
    await waitFor(() =>
      expect(toasts.error).toHaveBeenCalledWith(
        en.library.projects.unavailable,
      ),
    );
    expect(screen.queryByText("Morning light")).toBeNull();
  });
  it("hides region-bound projects until the matching region is known", async () => {
    current.messages = [savedProject];
    await openConversation();
    expect(screen.queryByText("Morning light")).toBeNull();
  });
  it("reopens the selected library storyboard, even with a later project in the same conversation", async () => {
    mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
    current.messages = [
      savedProject,
      {
        ...savedProject,
        id: "newer",
        videoProject: { ...savedProject.videoProject, title: "Sunset" },
      },
    ];
    render(linkedPage());
    const trigger = screen.getByRole("button", { name: "From library" });
    await userEvent.click(trigger);
    const heading = await screen.findByRole("heading", {
      name: "Morning light",
    });
    expect(heading).toHaveFocus();
    await userEvent.type(composer(), "Unsent notes");
    await userEvent.click(
      screen.getByRole("button", { name: "Close storyboard" }),
    );
    await userEvent.click(trigger);
    expect(
      await screen.findByRole("heading", { name: "Morning light" }),
    ).toBeVisible();
    expect(composer()).toHaveValue("Unsent notes");
    expect(mocks.createSession).not.toHaveBeenCalled();
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.quoteMedia).not.toHaveBeenCalled();
  });
  it("does not open a stale library link or substitute the latest project for a removed one", async () => {
    mocks.bootstrap.mockResolvedValue({ ...capabilities, apex: "ofox.ai" });
    current.messages = [savedProject];
    render(linkedPage());
    await userEvent.click(screen.getByRole("button", { name: "Stale link" }));
    await waitFor(() => expect(toasts.error).toHaveBeenCalledTimes(1));
    expect(mocks.getSession).not.toHaveBeenCalled();
    await userEvent.click(
      screen.getByRole("button", { name: "Removed project" }),
    );
    await waitFor(() => expect(toasts.error).toHaveBeenCalledTimes(2));
    expect(screen.queryByText("Morning light")).toBeNull();
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("opens a storyboard from the saved reply and keeps it through refresh, collapse and reopening", async () => {
    await openConversation();
    const emit = await startRun("Make a perfume commercial");
    const reply = { ...storyboard, runId: mocks.send.mock.calls[0][0].runId };
    current.messages = [reply];
    emit("message", { message: reply });
    const panel = await screen.findByRole("complementary", {
      name: "Video storyboard",
    });
    expect(within(panel).getByText("Morning light")).toBeVisible();
    expect(within(panel).getByText("Glass texture")).toBeVisible();
    expect(panel).toHaveTextContent("Backlit bottle, front view");
    expect(panel).toHaveTextContent("Slow push in");
    expect(panel).toHaveTextContent("00:04 – 00:15");
    emit("run_end", { status: "completed", stopped: false });
    await waitFor(() => expect(composer()).toBeEnabled());
    await userEvent.type(composer(), "Keep this draft");
    await userEvent.click(
      within(panel).getByRole("button", { name: "Close storyboard" }),
    );
    const opener = screen.getByRole("button", { name: "Open storyboard" });
    expect(opener).toHaveFocus();
    expect(panel).not.toBeInTheDocument();
    await userEvent.keyboard("{Enter}");
    expect(screen.getByText("Morning light")).toBeVisible();
    expect(composer()).toHaveValue("Keep this draft");
    expect(mocks.send).toHaveBeenCalledTimes(1);
    expect(mocks.quoteMedia).not.toHaveBeenCalled();
  });

  it("restores the active storyboard from history but excludes superseded, failed and ordinary replies", async () => {
    current.messages = [
      storyboard,
      { ...storyboard, id: "old", superseded: true },
      { ...storyboard, id: "failed", status: "error" },
      {
        ...storyboard,
        id: "text",
        content: "Make an ad",
        videoProject: undefined,
      },
    ];
    await openConversation();
    const panel = screen.getByRole("complementary", {
      name: "Video storyboard",
    });
    expect(within(panel).getByText("Morning light")).toBeVisible();
    expect(
      within(panel).queryByRole("button", { name: "Switch preview" }),
    ).toBeNull();
    expect(mocks.send).not.toHaveBeenCalled();
    expect(previewMocks.manifest).not.toHaveBeenCalled();
  });

  it("opens a conversation that generated directly on a chat model, keeping that model as its default", async () => {
    current.session = { ...current.session, modelId: "image/test" };
    await openConversation();
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          modelId: "balanced",
          media: { image: { model: "image/test" } },
        }),
      ),
    );
  });

  it("offers only chat models as the conversation's model", async () => {
    await openConversation();
    await userEvent.click(
      screen.getByRole("combobox", { name: i18n.t("assistant.model") }),
    );
    expect(screen.queryByRole("option", { name: /Image Test/ })).toBeNull();
    expect(screen.queryByRole("radio", { name: /Image/ })).toBeNull();
  });

  it.each(["history", "draft"] as const)(
    "opens an uploaded attachment from its %s chip without sending or creating a conversation",
    async (where) => {
      const file: AssistantAttachment = {
        id: "input-deck",
        name: "Input-deck.pptx",
        mimeType:
          "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        sizeBytes: 100,
        status: "ready",
        reason: null,
        details: null,
      };
      current.attachments = [file];
      if (where === "history")
        current.messages = [
          {
            id: "question",
            role: "user",
            content: "Read this",
            createdAt: 1,
            attachments: [file],
          },
        ];
      else current.session.draftAttachmentIds = [file.id];
      previewMocks.manifest.mockResolvedValue({
        attachmentId: file.id,
        name: file.name,
        version: "a".repeat(64),
        kind: "pptx",
        totalPages: 70,
        width: 1280,
        height: 720,
        readyPages: [],
        limits: { maxPagesPerRequest: 1, maxPage: null },
        warnings: [],
      });
      previewMocks.page.mockImplementation(async (request) => ({
        attachmentId: file.id,
        version: request.version,
        page: request.page,
        mimeType: "image/jpeg",
        dataBase64: "/9j/2Q==",
        width: 1280,
        height: 720,
      }));
      await openConversation();
      await userEvent.click(
        screen.getByRole("button", { name: "Preview Input-deck.pptx" }),
      );
      expect(
        await screen.findByRole("complementary", { name: "File workspace" }),
      ).toBeVisible();
      await waitFor(() =>
        expect(previewMocks.manifest).toHaveBeenCalledWith({
          sessionId: session.id,
          attachmentId: file.id,
          expectedOwner: capabilities.owner,
          expectedGeneration: capabilities.authorityGeneration,
        }),
      );
      expect(mocks.send).not.toHaveBeenCalled();
      expect(mocks.createSession).not.toHaveBeenCalled();
    },
  );

  it("starts a generation from the empty state with its chip on and an example to edit", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: "Make an image" }),
    );
    expect(composer()).toHaveValue(
      "Draw an image: a seaside town at dawn, watercolor style, warm colors.",
    );
    expect(composer()).toHaveFocus();
    expect(
      screen.getByRole("button", {
        name: "Generate image: model and parameters",
      }),
    ).toBeInTheDocument();
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("offers a starter only for a kind the account has a model for", async () => {
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    expect(
      await screen.findByRole("button", { name: "Make a short video" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Record a voice-over" }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "Summarize content" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Polish writing" })).toBeNull();
  });

  it("opens the PPT style library without changing the draft or sending a request", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    const trigger = await screen.findByRole("button", { name: "Make a deck" });
    const input = composer();
    await userEvent.click(trigger);
    expect(input).toHaveValue("");
    const dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    expect(
      within(
        within(dialog).getByRole("radiogroup", {
          name: i18n.t("assistant.presentation.options"),
        }),
      ).getAllByRole("radio"),
    ).toHaveLength(PRESENTATION_STYLES.length + 1);
    expect(
      within(dialog).getByRole("radio", { name: "Automatic" }),
    ).toHaveAttribute("aria-checked", "true");
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.createSession).not.toHaveBeenCalled();
    expect(mocks.quoteMedia).not.toHaveBeenCalled();
    expect(mocks.regenerateMedia).not.toHaveBeenCalled();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Cancel" }),
    );
    expect(composer()).toHaveValue("");
    expect(trigger).toHaveFocus();
  });

  it("offers opt-in presentation visual settings beside the PPT style without starting generation", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Use this style" }),
    );
    // A narrow composer wraps its controls rather than letting them overlap.
    const controls = screen.getByTestId("composer-controls");
    expect(controls).toHaveClass("flex-wrap", "[&>*]:shrink-0");
    const images = screen.getByRole("combobox", { name: "Slide images" });
    expect(images).toHaveTextContent("Images: No images");
    await userEvent.click(images);
    expect(screen.getByRole("option", { name: /Set number/ })).toBeVisible();
    expect(mocks.send).not.toHaveBeenCalled();
    expect(composer()).toHaveValue("");
  });

  it("selects a PPT style without a canned topic and sends the chosen ID only on Send", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    const dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(dialog).getByRole("radio", { name: "Cartesian" }),
    );
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.createSession).not.toHaveBeenCalled();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Use this style" }),
    );
    expect(composer()).toHaveValue("");
    expect(composer()).toHaveFocus();
    expect(composer()).toHaveAttribute(
      "placeholder",
      i18n.t("assistant.presentation.promptPlaceholder"),
    );
    expect(
      screen.getByRole("button", { name: "Change PPT style" }),
    ).toHaveTextContent("PPT · Cartesian");
    expect(mocks.send).not.toHaveBeenCalled();
    await userEvent.type(composer(), "Transformer for students, 10 slides");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    expect(mocks.send).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        text: "Transformer for students, 10 slides",
        presentationStyleId: "cartesian",
      }),
    );
  });

  it("keeps an existing draft, files and selected skill when PPT styles are cancelled or changed", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    const source: AssistantAttachment = {
      id: "style-reference",
      name: "reference.txt",
      mimeType: "text/plain",
      sizeBytes: 32,
      status: "ready",
      reason: null,
      previewUrl: null,
      details: null,
    };
    current.attachments = [source];
    current.session.draftAttachmentIds = [source.id];
    mocks.listSkills.mockResolvedValue([
      {
        name: "research-notes",
        description: "Use attached research notes",
        mode: "manual",
        reviewed: false,
        origin: "local",
      },
    ]);
    await openConversation();
    await userEvent.type(composer(), "/research");
    await userEvent.click(
      await screen.findByRole("option", { name: /research-notes/ }),
    );
    const draft = "Keep my topic, audience and existing references.";
    await userEvent.type(composer(), draft);
    const trigger = plusButton();
    await choosePlus("PPT styles");
    let dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(trigger).toHaveFocus();
    expect(composer()).toHaveValue(draft);
    expect(
      screen.getByRole("button", { name: "Remove reference.txt" }),
    ).toBeVisible();
    expect(screen.getByText("Skill: research-notes")).toBeVisible();
    await choosePlus("PPT styles");
    dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(dialog).getByRole("radio", { name: "Cartesian" }),
    );
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Use this style" }),
    );
    expect(composer()).toHaveValue(draft);
    expect(
      screen.getByRole("button", { name: "Remove reference.txt" }),
    ).toBeVisible();
    expect(screen.getByText("Skill: research-notes")).toBeVisible();
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.quoteMedia).not.toHaveBeenCalled();
    await userEvent.click(
      screen.getByRole("button", { name: "Change PPT style" }),
    );
    dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(dialog).getByRole("radio", { name: "Automatic" }),
    );
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Use this style" }),
    );
    expect(
      screen.getByRole("button", { name: "Change PPT style" }),
    ).toHaveTextContent("PPT · Automatic");
    expect(composer()).toHaveValue(draft);
    await userEvent.click(
      screen.getByRole("button", { name: "Remove PPT style" }),
    );
    expect(
      screen.queryByRole("button", { name: "Change PPT style" }),
    ).toBeNull();
    expect(composer()).toHaveValue(draft);
    expect(composer()).toHaveFocus();
    expect(composer()).toHaveAttribute(
      "placeholder",
      i18n.t("assistant.composerPlaceholder"),
    );
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("discards an open PPT style dialog when its retained page is hidden", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    const view = render(<InteractionScope active>{page()}</InteractionScope>);
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    expect(
      screen.getByRole("dialog", {
        name: i18n.t("assistant.presentation.title"),
      }),
    ).toBeVisible();
    view.rerender(<InteractionScope active={false}>{page()}</InteractionScope>);
    expect(screen.queryByRole("dialog")).toBeNull();
    view.rerender(<InteractionScope active>{page()}</InteractionScope>);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Change PPT style" }),
    ).toBeNull();
    expect(composer()).toHaveValue("");
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.createSession).not.toHaveBeenCalled();
  });

  it("closes the PPT style library across account authority changes and starts with Automatic", async () => {
    const runtime = {
      ...capabilities.runtime,
      documents: { formats: ["pptx"] },
    };
    mocks.bootstrap.mockResolvedValue({ ...capabilities, runtime });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    let dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(dialog).getByRole("radio", { name: "Cartesian" }),
    );
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Use this style" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Change PPT style" }),
    );
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime,
      owner: "b".repeat(64),
      authorityGeneration: 2,
    });
    await act(async () => mocks.auth?.("restored"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(
      screen.queryByRole("button", { name: "Change PPT style" }),
    ).toBeNull();
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    expect(
      within(dialog).getByRole("radio", { name: "Automatic" }),
    ).toHaveAttribute("aria-checked", "true");
    expect(mocks.send).not.toHaveBeenCalled();
    expect(mocks.createSession).not.toHaveBeenCalled();
  });

  it.each(["no-pptx", "no-tools", "running"] as const)(
    "does not open PPT style selection when %s makes it unavailable",
    async (state) => {
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        models: capabilities.models.map((model) => ({
          ...model,
          tools: state !== "no-tools",
        })),
        runtime: {
          ...capabilities.runtime,
          documents: { formats: state === "no-pptx" ? ["pdf"] : ["pptx"] },
        },
      });
      if (state === "running")
        current.session.activeRun = {
          runId: "existing-run",
          operationId: "existing-op",
        };
      await openConversation();
      const item = await plusItem("PPT styles");
      expect(item).toHaveAttribute("aria-disabled", "true");
      await userEvent.click(item);
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(mocks.send).not.toHaveBeenCalled();
    },
  );

  it("shows the deck starter only when pptx is available", async () => {
    const withFormats = (formats?: string[]) =>
      mocks.bootstrap.mockResolvedValue({
        ...capabilities,
        models: [...capabilities.models, imageModel, videoModel],
        runtime: {
          ...capabilities.runtime,
          ...(formats ? { documents: { formats } } : {}),
        },
      });
    const deck = () => screen.queryByRole("button", { name: "Make a deck" });
    for (const formats of [undefined, [], ["pdf", "docx", "xlsx"]]) {
      withFormats(formats);
      mocks.listSessions.mockResolvedValue(listOf([]));
      const rendered = render(page());
      await screen.findByRole("button", { name: "Make an image" });
      expect(deck(), JSON.stringify(formats)).toBeNull();
      rendered.unmount();
    }
    withFormats(["pdf", "pptx"]);
    render(page());
    await screen.findByRole("button", { name: "Make a deck" });
    const input = composer();
    await userEvent.click(
      await screen.findByRole("button", { name: "Make a deck" }),
    );
    expect(input).toHaveValue("");
    const dialog = screen.getByRole("dialog", {
      name: i18n.t("assistant.presentation.title"),
    });
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Use this style" }),
    );
    expect(composer()).toHaveValue("");
    expect(
      screen.getByRole("button", { name: "Change PPT style" }),
    ).toHaveTextContent("PPT · Automatic");
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("keeps three starters when the deck is the only scenario on offer", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    await screen.findByRole("button", { name: "Make a deck" });
    const offered = screen
      .getAllByRole("button")
      .map((button) => button.textContent)
      .filter((name) =>
        [
          "Make a deck",
          "Summarize content",
          "Polish writing",
          "Explain a question",
        ].includes(name ?? ""),
      );
    // The deck first, then the text starters in their own order.
    expect(offered).toEqual([
      "Make a deck",
      "Summarize content",
      "Polish writing",
    ]);
  });

  it.each([
    [false, false],
    [true, false],
    [false, true],
    [true, true],
  ])(
    "keeps an open document preview and its page when a streamed reply becomes saved history (versioned=%s, savedSnapshot=%s)",
    async (versioned, savedSnapshot) => {
      previewMocks.manifest.mockImplementation(async (request) => ({
        attachmentId: request.attachmentId,
        name: "live-deck.pptx",
        version: "a".repeat(64),
        kind: "pptx",
        totalPages: 70,
        width: 1280,
        height: 720,
        readyPages: [1, 4],
        limits: { maxPagesPerRequest: 1, maxPage: null },
        warnings: [],
      }));
      previewMocks.page.mockImplementation(async (request) => ({
        attachmentId: request.attachmentId,
        version: request.version,
        page: request.page,
        mimeType: "image/jpeg",
        dataBase64: "/9j/2Q==",
        width: 1280,
        height: 720,
      }));
      await openConversation();
      const emit = await startRun();
      const sent = mocks.send.mock.calls[0][0];
      const questions: AssistantMessage[] = versioned
        ? [
            {
              id: "old-question",
              role: "user",
              content: "Old request",
              nativeEntryId: "old-native",
              branchFrom: null,
              superseded: true,
              createdAt: 1,
            },
            {
              id: "question",
              role: "user",
              content: "Current request",
              nativeEntryId: "current-native",
              branchFrom: null,
              runId: sent.runId,
              createdAt: 2,
            },
          ]
        : [];
      if (versioned)
        emit("steer_applied", { messages: questions, messageId: "reply" });
      const file: AssistantAttachment = {
        id: "deck-live",
        name: "live-deck.pptx",
        mimeType:
          "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        sizeBytes: 482_000,
        status: "ready",
        reason: null,
        origin: "generated",
        sourceMessageId: "reply",
        details: {
          documentPreview: { mimeType: "image/jpeg", pages: [1, 4] },
        },
      };
      const generation = {
        toolCallId: "live-document",
        kind: "document" as const,
        model: "",
        params: { name: "live-deck", format: "pptx", slides: 4 },
        inputIds: [],
        status: "completed" as const,
        outputs: [file.id],
        cost: "0",
      };
      emit("generation", {
        messageId: "reply",
        generation,
        attachments: [file],
      });
      emit("presentation_preview", { messageId: "reply", pages: 3 });
      expect(screen.getByText("PPTX delivered")).toBeVisible();
      expect(screen.getByText("Preview generated for 3 slides")).toBeVisible();
      await userEvent.click(
        screen.getByRole("button", { name: "Preview live-deck.pptx" }),
      );
      const dialog = await screen.findByRole("complementary", {
        name: "File workspace",
      });
      await within(dialog).findByRole("figure", { name: "Page 1" });
      await userEvent.click(
        within(dialog).getByRole("button", { name: "Next page" }),
      );
      expect(
        await within(dialog).findByRole("img", { name: "Page 2" }),
      ).toBeVisible();
      const reply: AssistantMessage = {
        id: "reply",
        role: "assistant",
        content: "Your deck is ready.",
        status: "completed",
        createdAt: 3,
        runId: sent.runId,
        attachments: [file],
        generations: [generation as never],
      };
      if (savedSnapshot) {
        emit("message", { message: reply });
        expect(dialog).toBeVisible();
        expect(
          within(dialog).getByRole("img", { name: "Page 2" }),
        ).toBeVisible();
      }
      let finishRefresh!: (detail: AssistantSessionDetail) => void;
      mocks.getSession.mockReturnValueOnce(
        new Promise<AssistantSessionDetail>((resolve) => {
          finishRefresh = resolve;
        }),
      );
      emit("run_end", { status: "completed", stopped: false });
      // The run is already cleared while persisted history is still loading.
      expect(dialog).toBeVisible();
      expect(
        await within(dialog).findByRole("img", { name: "Page 2" }),
      ).toBeVisible();
      await act(async () => {
        finishRefresh({ ...current, messages: [...questions, reply] });
      });
      expect(
        screen.getByRole("complementary", { name: "File workspace" }),
      ).toBe(dialog);
      expect(
        await within(dialog).findByRole("img", { name: "Page 2" }),
      ).toBeVisible();
      expect(
        screen.getAllByRole("button", {
          name: "Preview live-deck.pptx",
          hidden: true,
        }),
      ).toHaveLength(1);
      await userEvent.type(composer(), "Please revise ");
      const sends = mocks.send.mock.calls.length;
      await userEvent.click(
        within(dialog).getByRole("button", { name: "More preview actions" }),
      );
      await userEvent.click(
        screen.getByRole("menuitem", { name: "Quote current page" }),
      );
      expect(composer().value).toContain("Please revise");
      expect(composer().value).toContain("live-deck.pptx · Page 2");
      expect(mocks.send).toHaveBeenCalledTimes(sends);
      expect(
        screen.getByRole("list", { name: "Referenced files and pages" }),
      ).toHaveTextContent("live-deck.pptx · Page 2");
      expect(
        screen.getByRole("combobox", { name: "Slide images" }),
      ).toBeVisible();
      await userEvent.click(
        within(dialog).getByRole("button", { name: "More preview actions" }),
      );
      await userEvent.click(
        await screen.findByRole("menuitem", { name: "Optimize page visuals" }),
      );
      expect(composer().value).toContain(
        "Optimize the visual layout of page 2",
      );
      await userEvent.click(
        within(dialog).getByRole("button", { name: "More preview actions" }),
      );
      await userEvent.click(
        await screen.findByRole("menuitem", { name: "Replace page image" }),
      );
      expect(composer().value).toContain("Replace the illustration on page 2");
      expect(mocks.send).toHaveBeenCalledTimes(sends);
      await userEvent.click(
        within(dialog).getByRole("button", { name: "Close file workspace" }),
      );
      expect(
        screen.queryByRole("complementary", { name: "File workspace" }),
      ).toBeNull();
      expect(screen.getByRole("button", { name: "Files (1)" })).toHaveFocus();
      await userEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(mocks.send).toHaveBeenCalledTimes(sends + 1));
      expect(mocks.send.mock.calls.at(-1)![0].fileReferences).toEqual([
        { attachmentId: file.id, version: "a".repeat(64), page: 2 },
      ]);
    },
  );

  it("reports the native PPT preview on its own reply before delivery without completing manual steps", async () => {
    await openConversation();
    const emit = await startRun();
    emit("task_plan", {
      messageId: "reply",
      startedAt: 1,
      steps: [
        { step: "Freeze slides", status: "completed" },
        { step: "Review warnings with the user", status: "pending" },
      ],
    });
    emit("presentation_preview", { messageId: "other-reply", pages: 9 });
    expect(screen.queryByText("Preview generated for 9 slides")).toBeNull();
    emit("presentation_preview", { messageId: "reply", pages: 10 });
    expect(
      await screen.findByText("Preview generated for 10 slides"),
    ).toBeVisible();
    expect(screen.queryByText("PPTX delivered")).toBeNull();
  });

  it("shows actual PPTX delivery alongside the last model-reported checklist in older replies", async () => {
    mocks.saveMedia.mockReset().mockResolvedValue(true);
    current.messages = [
      {
        id: "reply",
        role: "assistant",
        content: "Your deck is ready.",
        status: "completed",
        createdAt: 2,
        runId: "r",
        taskProgress: {
          startedAt: 1,
          steps: [
            { step: "Freeze slides", status: "completed" },
            { step: "Review warnings with the user", status: "pending" },
            { step: "Deliver PPTX", status: "pending" },
          ],
        },
        attachments: [
          {
            id: "deck-1",
            name: "q3-review.pptx",
            mimeType:
              "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            sizeBytes: 482_000,
            status: "ready",
            reason: null,
            details: null,
            origin: "generated",
            sourceMessageId: "reply",
          },
        ],
        generations: [
          {
            toolCallId: "call-doc",
            kind: "document",
            model: "",
            params: { name: "q3-review", format: "pptx", slides: 8 },
            inputIds: [],
            status: "completed",
            outputs: ["deck-1"],
            cost: "0",
          } as never,
        ],
      },
    ];
    await openConversation();
    const summary = within(
      screen.getByRole("region", { name: "Task progress" }),
    ).getByRole("button", { name: /PPTX delivered/i });
    expect(summary).not.toHaveTextContent("1/3");
    await userEvent.click(summary);
    expect(screen.getByText("Review warnings with the user")).toBeVisible();
    expect(screen.getByText("Last plan reported by the model")).toBeVisible();
  });

  it("saves a generated document and opens it from its card", async () => {
    mocks.saveMedia.mockReset().mockResolvedValue(true);
    current.messages = [
      {
        id: "reply",
        role: "assistant",
        content: "Your deck is ready.",
        status: "completed",
        createdAt: 2,
        runId: "r",
        attachments: [
          {
            id: "deck-1",
            name: "q3-review.pptx",
            mimeType:
              "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            sizeBytes: 482_000,
            status: "ready",
            reason: null,
            details: null,
            origin: "generated",
            sourceMessageId: "reply",
          },
        ],
        generations: [
          {
            toolCallId: "call-doc",
            kind: "document",
            model: "",
            params: { name: "q3-review", format: "pptx", slides: 8 },
            inputIds: [],
            status: "completed",
            outputs: ["deck-1"],
            cost: "0",
          } as never,
        ],
      },
    ];
    await openConversation();
    const card = screen.getByRole("region", { name: "Document" });
    const request = {
      sessionId: "session-a",
      attachmentId: "deck-1",
      expectedOwner: capabilities.owner,
      expectedGeneration: capabilities.authorityGeneration,
    };
    await userEvent.click(
      within(card).getByRole("button", { name: "Save and open" }),
    );
    expect(mocks.saveMedia).toHaveBeenLastCalledWith({
      ...request,
      open: true,
    });
    await userEvent.click(within(card).getByRole("button", { name: "Save…" }));
    expect(mocks.saveMedia).toHaveBeenLastCalledWith(request);
  });

  it("keeps the writing starters for a chat model without tools", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [
        { ...model("balanced", "Balanced model"), tools: false },
        imageModel,
      ],
    });
    mocks.listSessions.mockResolvedValue(listOf([]));
    render(page());
    expect(
      await screen.findByRole("button", { name: "Polish writing" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Make an image" })).toBeNull();
  });

  it("adds a generation chip from + and saves it with the conversation", async () => {
    await openConversation();
    await choosePlus("Generate image");
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({ media: { hints: ["image"] } }),
      ),
    );
    const chip = screen.getByRole("button", {
      name: "Generate image: model and parameters",
    });
    // The chip names what it makes; the model is in its tooltip.
    expect(chip).toHaveTextContent(/^Generate image$/);
    expect(chip).toHaveAttribute(
      "title",
      expect.stringContaining("Image Test"),
    );
  });

  it("saves the chip's model and parameters as the conversation's defaults, and × removes only the chip", async () => {
    current.session = {
      ...current.session,
      media: { hints: ["image"], image: { model: "image/test" } },
    };
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", {
        name: "Generate image: model and parameters",
      }),
    );
    await userEvent.click(
      await screen.findByRole("combobox", { name: "Size" }),
    );
    await userEvent.click(
      await screen.findByRole("option", { name: "1536x1024" }),
    );
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({
          media: {
            hints: ["image"],
            image: { model: "image/test", size: "1536x1024" },
          },
        }),
      ),
    );
    await userEvent.keyboard("{Escape}");
    await userEvent.click(
      screen.getByRole("button", { name: "Remove Generate image" }),
    );
    await waitFor(() =>
      expect(mocks.updateSession).toHaveBeenLastCalledWith(
        expect.objectContaining({
          media: {
            hints: [],
            image: { model: "image/test", size: "1536x1024" },
          },
        }),
      ),
    );
  });

  it("warns that a model without tools cannot generate while a generation chip is on", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      models: [
        { ...capabilities.models[0], tools: false },
        ...capabilities.models.slice(1),
        imageModel,
      ],
    });
    current.session = { ...current.session, media: { hints: ["image"] } };
    await openConversation();
    expect(
      await screen.findByText(/This model cannot use tools/),
    ).toBeVisible();
  });

  it("shows a generation on the reply being written as soon as it is made", async () => {
    await openConversation();
    const emit = await startRun();
    emit("generation", {
      messageId: "reply",
      generation: imageResult,
      attachments: [generatedFile],
    });
    const card = await screen.findByRole("region", { name: "Generate image" });
    expect(within(card).getByRole("img")).toHaveAttribute(
      "alt",
      "generated-1.png",
    );
    // The model and parameters are in its details, not on the result.
    expect(card).not.toHaveTextContent("Image Test");
    await userEvent.click(
      within(card).getByRole("button", { name: "Details" }),
    );
    const details = await screen.findByRole("dialog", { name: "Details" });
    expect(details).toHaveTextContent("Image Test");
    expect(details).toHaveTextContent("1024x1024");
  });

  it("requires one-time approval when the image format needs another model", async () => {
    await openConversation();
    const emit = await startRun();
    emit("approval", {
      approvalId: "approval-svg",
      toolCallId: "call-svg",
      name: "generate_image",
      category: "generation",
      allowSession: false,
      expectedOwner: capabilities.owner,
      expectedGeneration: 1,
      details: {
        previousModel: "google/gemini-nano-banana-3",
        model: "openai/gpt-image-2.6-flare",
        outputFormat: "svg",
        svgModel: "gpt-6.1-sol",
        count: 1,
      },
    });
    const card = await screen.findByRole("group", {
      name: /cannot guarantee SVG/,
    });
    expect(card).toHaveTextContent("openai/gpt-image-2.6-flare");
    expect(card).toHaveTextContent("gpt-6.1-sol");
    expect(within(card).getAllByRole("button")).toHaveLength(2);
    await userEvent.click(
      within(card).getByRole("button", { name: "Generate" }),
    );
    expect(mocks.respondApproval).toHaveBeenCalledWith(
      expect.objectContaining({ approvalId: "approval-svg", choice: "once" }),
    );
  });

  it("confirms a video's estimate on its card before it is made", async () => {
    await openConversation();
    const emit = await startRun();
    emit("approval", {
      approvalId: "approval-v",
      toolCallId: "call-v",
      name: "generate_video",
      category: "generation",
      details: {
        model: "video/test",
        prompt: "waves",
        duration: 5,
        resolution: "480p",
        generateAudio: true,
        materials: { firstFrame: "img-1", references: [] },
        estimatedCostUsd: "0.1",
      },
      allowSession: true,
      expectedOwner: capabilities.owner,
      expectedGeneration: 1,
    });
    const card = await screen.findByRole("group", {
      name: "Generate this video?",
    });
    expect(card).toHaveTextContent("Estimated cost $0.1");
    expect(card).toHaveTextContent("First frame");
    await userEvent.click(
      within(card).getByRole("button", { name: "Generate" }),
    );
    expect(mocks.respondApproval).toHaveBeenCalledWith(
      expect.objectContaining({ approvalId: "approval-v", choice: "once" }),
    );
  });

  it("regenerates a result with changed parameters straight from its card", async () => {
    mocks.regenerateMedia.mockResolvedValue({
      status: "started",
      toolCallId: "regen-1",
    });
    current.messages = [
      {
        id: "q",
        role: "user",
        content: "Draw a fox",
        createdAt: 1,
        runId: "r",
      },
      {
        id: "reply",
        role: "assistant",
        content: "Here it is.",
        status: "completed",
        createdAt: 2,
        runId: "r",
        attachments: [generatedFile],
        generations: [imageResult as never],
      },
    ];
    await openConversation();
    const card = screen.getByRole("region", { name: "Generate image" });
    await userEvent.click(
      within(card).getByRole("button", {
        name: "Regenerate with other parameters",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Regenerate with other parameters",
    });
    const prompt = within(dialog).getByRole("textbox", { name: "Prompt sent" });
    expect(prompt).toHaveValue("a red fox in snow");
    await userEvent.type(prompt, ", at night");
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Generate again" }),
    );
    await waitFor(() =>
      expect(mocks.regenerateMedia).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: "session-a",
          messageId: "reply",
          toolCallId: "call-1",
          prompt: "a red fox in snow, at night",
          model: "image/test",
          params: { size: "1024x1024", quality: "low" },
        }),
      ),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(mocks.send).not.toHaveBeenCalled();
  });

  it("asks to confirm a regenerated video's estimate before it is submitted", async () => {
    mocks.regenerateMedia
      .mockResolvedValueOnce({
        needsConfirmation: true,
        estimatedCostUsd: "0.12",
      })
      .mockResolvedValueOnce({ status: "started", toolCallId: "regen-2" });
    current.messages = [
      {
        id: "reply",
        role: "assistant",
        content: "On its way.",
        status: "completed",
        createdAt: 2,
        runId: "r",
        generations: [
          {
            toolCallId: "call-v",
            kind: "video",
            model: "video/test",
            params: { duration: 4, resolution: "480p", generateAudio: true },
            prompt: "waves",
            inputIds: [],
            status: "completed",
            outputs: [],
            cost: "0.08",
            apex: "ofox.ai",
          } as never,
        ],
      },
    ];
    await openConversation();
    await userEvent.click(
      screen.getByRole("button", { name: "Regenerate with other parameters" }),
    );
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Generate again" }),
    );
    expect(
      await within(dialog).findByText("Estimated cost $0.12"),
    ).toBeVisible();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Confirm and generate" }),
    );
    await waitFor(() =>
      expect(mocks.regenerateMedia).toHaveBeenLastCalledWith(
        expect.objectContaining({ confirmedCostUsd: "0.12" }),
      ),
    );
  });
});

describe("video backup options", () => {
  it("includes videos by default and can cancel without opening the save dialog", async () => {
    render(page());
    await chooseFromMenu("Back up…", false);
    const dialog = await screen.findByRole("dialog", {
      name: "Back up conversations",
    });
    expect(
      within(dialog).getByRole("switch", { name: "Exclude videos" }),
    ).not.toBeChecked();
    expect(mocks.backup).not.toHaveBeenCalled();
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Cancel" }),
    );
    expect(mocks.backup).not.toHaveBeenCalled();
  });
  it("passes the explicitly selected video exclusion to the native backup", async () => {
    render(page());
    await chooseFromMenu("Back up…", false);
    const dialog = await screen.findByRole("dialog", {
      name: "Back up conversations",
    });
    await userEvent.click(
      within(dialog).getByRole("switch", { name: "Exclude videos" }),
    );
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Create backup" }),
    );
    await waitFor(() =>
      expect(mocks.backup).toHaveBeenCalledWith({
        expectedOwner: capabilities.owner,
        expectedGeneration: capabilities.authorityGeneration,
        excludeVideos: true,
      }),
    );
  });
});

describe("background video progress", () => {
  const movie: AssistantMessage = {
    id: "movie",
    runId: "video-run",
    role: "media",
    content: "Private prompt",
    createdAt: 10,
    status: "queued",
    media: {
      kind: "video",
      model: "video/test",
      params: { duration: 4, resolution: "480p" },
      inputIds: [],
      outputs: [],
      status: "queued",
      cost: null,
      apex: "ofox.ai",
      jobId: "job",
    },
  };
  const event = (status: string, over: Record<string, unknown> = {}) =>
    act(() =>
      mocks.listener?.({
        sessionId: session.id,
        runId: "video-run",
        operationId: "video-op",
        type: "media_progress",
        data: {
          owner: capabilities.owner,
          generation: 1,
          apex: "ofox.ai",
          messageId: movie.id,
          status,
          message: {
            ...movie,
            status,
            media: { ...movie.media, status, cost: "0.08" },
          },
          usage: { mediaCostUsd: "0.08" },
          elapsedMs: 1000,
          updatedAt: Date.now() + 1000,
          ...over,
        },
      } as AssistantEvent),
    );
  beforeEach(() => {
    current.messages = [movie];
    mocks.notify.mockClear();
  });
  it("updates a saved video and cost while preserving a different live chat and its next draft", async () => {
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Chat question"));
    mocks.send.mockReturnValue(new Promise(() => undefined));
    act(() => void hook.result.current.send());
    await waitFor(() => expect(mocks.send).toHaveBeenCalled());
    const run = hook.result.current.run;
    act(() => hook.result.current.setDraft("Next draft"));
    event("completed");
    expect(
      hook.result.current.detail?.messages.find((m) => m.id === movie.id)?.media
        ?.status,
    ).toBe("completed");
    expect(hook.result.current.detail?.usage.mediaCostUsd).toBe("0.08");
    expect(hook.result.current.run).toEqual(run);
    expect(hook.result.current.draft).toBe("Next draft");
  });
  it("ignores events from a different owner or expired authority", async () => {
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    event("completed", { owner: "another" });
    event("completed", { generation: 0 });
    expect(hook.result.current.detail?.messages[0].media?.status).toBe(
      "queued",
    );
    expect(mocks.notify).not.toHaveBeenCalled();
  });
  it("notifies once at completion, with only the conversation title and completion message", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    try {
      const hook = renderHook(() => useAssistant(true));
      await waitFor(() => expect(hook.result.current.connected).toBe(true));
      act(() => hook.result.current.select(session.id));
      await waitFor(() => expect(hook.result.current.loading).toBe(false));
      event("queued");
      expect(mocks.notify).not.toHaveBeenCalled();
      event("completed");
      event("completed");
      await waitFor(() => expect(mocks.notify).toHaveBeenCalledOnce());
      expect(mocks.notify).toHaveBeenCalledWith({
        title: session.title,
        body: i18n.t("assistant.finishNotice.completed"),
      });
    } finally {
      focus.mockRestore();
    }
  });
});

it("keeps a video completion that arrives during a transcript refresh", async () => {
  const movie: AssistantMessage = {
    id: "refresh-movie",
    runId: "vr",
    role: "media",
    content: "",
    createdAt: 1,
    status: "queued",
    media: {
      kind: "video",
      model: "test/video",
      params: { duration: 4, resolution: "480p" },
      inputIds: [],
      outputs: [],
      status: "queued",
      cost: null,
      apex: "ofox.ai",
    },
  };
  current.messages = [movie];
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.connected).toBe(true));
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.loading).toBe(false));
  let resolve!: (value: AssistantSessionDetail) => void;
  mocks.getSession.mockReturnValueOnce(new Promise((done) => (resolve = done)));
  let refresh!: Promise<boolean>;
  act(() => {
    refresh = hook.result.current.refreshDetail(session.id);
  });
  act(() =>
    mocks.listener?.({
      sessionId: session.id,
      runId: "vr",
      operationId: "vo",
      type: "media_progress",
      data: {
        owner: capabilities.owner,
        generation: 1,
        apex: "ofox.ai",
        messageId: movie.id,
        status: "completed",
        message: {
          ...movie,
          status: "completed",
          media: { ...movie.media!, status: "completed", cost: "0.08" },
        },
        usage: { mediaCostUsd: "0.08" },
        elapsedMs: 1000,
        updatedAt: Date.now() + 1000,
      },
    } as AssistantEvent),
  );
  await act(async () => {
    resolve({ ...current, messages: [movie] });
    await refresh;
  });
  expect(hook.result.current.detail?.messages[0].media?.status).toBe(
    "completed",
  );
  expect(hook.result.current.detail?.usage.mediaCostUsd).toBe("0.08");
});

describe("fork navigation", () => {
  it("freezes authority, opens the new conversation and preserves the original draft", async () => {
    const target = {
      ...current,
      session: {
        ...session,
        id: "fork",
        title: "My conversation (fork)",
        draft: "",
      },
    };
    mocks.forkSession.mockResolvedValue(target);
    mocks.getSession.mockImplementation(async (id) =>
      id === "fork" ? target : current,
    );
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("unfinished original"));
    await act(async () => {
      expect(
        await hook.result.current.forkSession("message", target.session.title),
      ).toBe(true);
    });
    await waitFor(() => expect(hook.result.current.selectedId).toBe("fork"));
    expect(mocks.forkSession).toHaveBeenCalledWith({
      sessionId: session.id,
      messageId: "message",
      title: target.session.title,
      expectedOwner: capabilities.owner,
      expectedGeneration: 1,
    });
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    expect(hook.result.current.draft).toBe("unfinished original");
  });
  it("ignores a late fork result after leaving the conversation", async () => {
    let finish!: (value: AssistantSessionDetail) => void;
    mocks.forkSession.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    let pending!: Promise<boolean>;
    act(() => {
      pending = hook.result.current.forkSession("message", "fork");
    });
    act(() => hook.result.current.select(null));
    await act(async () => {
      finish({ ...current, session: { ...session, id: "fork" } });
      expect(await pending).toBe(false);
    });
    expect(hook.result.current.selectedId).toBeNull();
    expect(hook.result.current.busy).toBe(false);
  });
});

describe("manual context compaction", () => {
  beforeEach(() => {
    current.messages = [
      {
        id: "user",
        role: "user",
        content: "Question",
        createdAt: 1,
        status: "completed",
        runId: "old",
        nativeEntryId: "u",
      },
      {
        id: "reply",
        role: "assistant",
        content: "Existing reply",
        createdAt: 2,
        status: "completed",
        runId: "old",
        nativeEntryId: "a",
      },
    ];
  });
  it("starts from the header menu, preserves the draft and does not fabricate a reply", async () => {
    await openConversation();
    await userEvent.type(composer(), "Keep this draft");
    await openConversationMenu();
    await userEvent.click(
      screen.getByRole("menuitem", { name: /^Compact context/ }),
    );
    await waitFor(() => expect(mocks.compact).toHaveBeenCalledTimes(1));
    expect(mocks.compact).toHaveBeenCalledWith(
      expect.objectContaining({
        sessionId: session.id,
        expectedOwner: capabilities.owner,
        expectedGeneration: 1,
      }),
    );
    expect(composer()).toHaveValue("Keep this draft");
    expect(screen.getAllByRole("article")).toHaveLength(2);
    expect(screen.getByText("Existing reply")).toBeInTheDocument();
    expect(
      await screen.findByText(i18n.t("assistant.compacting")),
    ).toBeInTheDocument();
    expect(mocks.send).not.toHaveBeenCalled();
  });
  it("follows early compaction events and ends with saved history without a stream placeholder", async () => {
    mocks.compact.mockImplementation(async (request) => {
      current.session.activeRun = {
        runId: request.runId,
        operationId: request.operationId,
      };
      mocks.listener?.({
        sessionId: session.id,
        ...current.session.activeRun,
        type: "run_start",
        data: { messageId: "unused", webSearch: false, compactOnly: true },
      });
      return current.session.activeRun;
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.connected).toBe(true));
    act(() => hook.result.current.select(session.id));
    await waitFor(() => expect(hook.result.current.loading).toBe(false));
    act(() => hook.result.current.setDraft("Draft stays"));
    await act(async () => {
      expect(await hook.result.current.compact()).toBe(true);
    });
    expect(hook.result.current.stream).toBeNull();
    expect(hook.result.current.compacting).toBe(true);
    expect(hook.result.current.draft).toBe("Draft stays");
    const active = hook.result.current.run!;
    current.session.activeRun = null;
    current.session.contextUsage = {
      modelId: session.modelId,
      tokens: null,
      contextWindow: 32000,
    };
    act(() =>
      mocks.listener?.({
        sessionId: session.id,
        ...active,
        type: "run_end",
        data: { status: "completed", stopped: false },
      }),
    );
    await waitFor(() => expect(hook.result.current.compacting).toBe(false));
    expect(hook.result.current.run).toBeNull();
    expect(hook.result.current.draft).toBe("Draft stays");
  });
});

it("stopping manual compaction while admission waits keeps cancellation quiet", async () => {
  current.messages = [
    {
      id: "user",
      role: "user",
      content: "Question",
      createdAt: 1,
      status: "completed",
      nativeEntryId: "u",
    },
  ];
  let reject!: (reason: unknown) => void;
  mocks.compact.mockReturnValue(
    new Promise((_resolve, fail) => {
      reject = fail;
    }),
  );
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.connected).toBe(true));
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.loading).toBe(false));
  let pending!: Promise<boolean>;
  act(() => {
    pending = hook.result.current.compact();
  });
  await act(async () => {
    await hook.result.current.stop();
  });
  await act(async () => {
    reject("assistant_cancelled");
    expect(await pending).toBe(false);
  });
  expect(hook.result.current.error).toBeNull();
  expect(hook.result.current.run).toBeNull();
  expect(hook.result.current.compacting).toBe(false);
});

it("keeps a preparing compaction visible after leaving and returning", async () => {
  current.messages = [
    {
      id: "user",
      role: "user",
      content: "Question",
      createdAt: 1,
      status: "completed",
      nativeEntryId: "u",
    },
  ];
  let release!: (value: AssistantRunRef) => void;
  let admitted!: AssistantRunRef;
  mocks.compact.mockImplementation((request) => {
    admitted = { runId: request.runId, operationId: request.operationId };
    return new Promise((resolve) => {
      release = resolve;
    });
  });
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.connected).toBe(true));
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.loading).toBe(false));
  let pending!: Promise<boolean>;
  act(() => {
    pending = hook.result.current.compact();
  });
  act(() => hook.result.current.select(null));
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.loading).toBe(false));
  const followed = hook.result.current.run;
  const compacting = hook.result.current.compacting;
  await act(async () => {
    current.session.activeRun = admitted;
    release(admitted);
    await pending;
  });
  current.session.activeRun = null;
  act(() =>
    mocks.listener?.({
      sessionId: session.id,
      ...admitted,
      type: "run_end",
      data: { status: "completed", stopped: false },
    }),
  );
  expect(followed).toEqual(admitted);
  expect(compacting).toBe(true);
});

it("restores an admitted compaction from the host's transient session state", async () => {
  current.messages = [
    {
      id: "user",
      role: "user",
      content: "Question",
      createdAt: 1,
      status: "completed",
      nativeEntryId: "u",
    },
  ];
  current.session.activeRun = { runId: "compact", operationId: "op" };
  current.session.compacting = true;
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.connected).toBe(true));
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.loading).toBe(false));
  expect(hook.result.current.compacting).toBe(true);
  expect(hook.result.current.run).toEqual(current.session.activeRun);
  expect(hook.result.current.stream).toBeNull();
});

it("remembers authoritative audio choices on submission without older completions replacing newer choices", async () => {
  mocks.bootstrap.mockResolvedValueOnce({
    ...capabilities,
    rememberedModels: { chat: "old-chat", image: "old-image" },
    speechPreferences: { untouched: { voice: "old" } },
  });
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
  let resolveBootstrap!: (value: AssistantBootstrap) => void;
  mocks.bootstrap.mockReturnValueOnce(
    new Promise<AssistantBootstrap>((resolve) => {
      resolveBootstrap = resolve;
    }),
  );
  let refreshed!: ReturnType<typeof hook.result.current.loadBootstrap>;
  act(() => {
    refreshed = hook.result.current.loadBootstrap();
  });
  const event = (
    id: string,
    model: string,
    updatedAt: number,
    running = true,
  ) =>
    ({
      type: "audio_state",
      sessionId: session.id,
      runId: id,
      operationId: id,
      data: {
        owner: capabilities.owner,
        generation: capabilities.authorityGeneration,
        running,
        updatedAt,
        result: {
          operationId: id,
          runId: id,
          kind: "speech",
          model,
          status: running ? "submitting" : "completed",
          params: { voice: "Puck", responseFormat: "wav" },
          audio: { text: null },
        },
        usage: {},
      },
    }) as unknown as AssistantEvent;
  act(() => mocks.listener?.(event("first", "gemini-old", 2)));
  expect(hook.result.current.bootstrap?.rememberedModels?.speech).toBe(
    "gemini-old",
  );
  expect(
    hook.result.current.bootstrap?.speechPreferences?.["gemini-old"],
  ).toEqual({ voice: "Puck", format: "wav" });
  act(() => mocks.listener?.(event("second", "gemini-new", 4)));
  act(() => mocks.listener?.(event("third", "gemini-old", 3)));
  act(() => mocks.listener?.(event("first", "gemini-old", 9, false)));
  expect(hook.result.current.bootstrap?.rememberedModels?.speech).toBe(
    "gemini-new",
  );
  await act(async () => {
    resolveBootstrap({
      ...structuredClone(capabilities),
      rememberedModels: { chat: "fresh-chat", image: "fresh-image" },
      speechPreferences: { untouched: { voice: "fresh" } },
    });
    await refreshed;
  });
  expect(hook.result.current.bootstrap?.rememberedModels?.speech).toBe(
    "gemini-new",
  );
  expect(hook.result.current.bootstrap?.rememberedModels?.chat).toBe(
    "fresh-chat",
  );
  expect(hook.result.current.bootstrap?.rememberedModels?.image).toBe(
    "fresh-image",
  );
  expect(
    hook.result.current.bootstrap?.speechPreferences?.untouched.voice,
  ).toBe("fresh");
  const wrong = event("fourth", "wrong", 10);
  if (wrong.type === "audio_state") wrong.data.generation++;
  act(() => mocks.listener?.(wrong));
  expect(hook.result.current.bootstrap?.rememberedModels?.speech).toBe(
    "gemini-new",
  );
});

it("subscribes before opening a cache-first bootstrap so initial catalog updates cannot be lost", async () => {
  let ready!: () => void;
  mocks.subscribe.mockImplementationOnce(
    (listener: (event: AssistantEvent) => void) => {
      mocks.listener = listener;
      return new Promise<() => void>((resolve) => {
        ready = () => resolve(() => {});
      });
    },
  );
  const hook = renderHook(() => useAssistant(true));
  expect(mocks.bootstrap).not.toHaveBeenCalled();
  await act(async () => ready());
  await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
  expect(mocks.bootstrap).toHaveBeenCalledTimes(1);
});
it("replays an early catalog update over an older bootstrap and refuses stale or foreign catalog events", async () => {
  let resolveBoot!: (value: AssistantBootstrap) => void;
  mocks.bootstrap.mockReturnValueOnce(
    new Promise<AssistantBootstrap>((resolve) => {
      resolveBoot = resolve;
    }),
  );
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(mocks.listener).toBeDefined());
  const fresh = {
    ...capabilities.models[0],
    id: "fresh/model",
    name: "Fresh model",
  };
  const update = {
    type: "catalog_state",
    sessionId: "",
    runId: "",
    operationId: "",
    data: {
      owner: capabilities.owner,
      generation: capabilities.authorityGeneration,
      catalog: {
        models: [fresh],
        audioModels: [],
        defaultModelId: fresh.id,
        search: capabilities.search,
        partial: [],
        modelUnavailableReason: null,
        catalogRevision: 3,
        catalogRefreshing: false,
        catalogRefreshFailed: [],
      },
    },
  } as unknown as AssistantEvent;
  act(() => mocks.listener?.(structuredClone(update)));
  await act(async () =>
    resolveBoot({
      ...capabilities,
      catalogRevision: 1,
      catalogRefreshing: true,
    }),
  );
  expect(hook.result.current.bootstrap?.models[0].id).toBe("fresh/model");
  expect(hook.result.current.bootstrap?.catalogRefreshing).toBe(false);
  const older = structuredClone(update) as any;
  older.data.catalog.catalogRevision = 2;
  older.data.catalog.models = capabilities.models;
  act(() => mocks.listener?.(older));
  const foreign = structuredClone(update) as any;
  foreign.data.owner = "other";
  foreign.data.catalog.catalogRevision = 4;
  act(() => mocks.listener?.(foreign));
  expect(hook.result.current.bootstrap?.models[0].id).toBe("fresh/model");
});

it("shows cold catalog progress and offers an explicit retry after a source refresh fails", async () => {
  mocks.bootstrap.mockResolvedValueOnce({
    ...capabilities,
    models: [],
    defaultModelId: null,
    catalogRevision: 1,
    catalogRefreshing: true,
    catalogRefreshFailed: [],
  });
  render(page());
  expect(await screen.findByText("Loading the model catalog…")).toBeVisible();
  expect(
    screen.getByRole("button", { name: "Retry model catalog" }),
  ).toBeDisabled();
  const data = {
    owner: capabilities.owner,
    generation: capabilities.authorityGeneration,
    catalog: {
      models: capabilities.models,
      audioModels: [],
      defaultModelId: capabilities.defaultModelId,
      modelUnavailableReason: null,
      partial: [],
      search: capabilities.search,
      catalogRevision: 2,
      catalogRefreshing: false,
      catalogRefreshFailed: ["anthropic"],
    },
  };
  act(() =>
    mocks.listener?.({
      type: "catalog_state",
      sessionId: "",
      runId: "",
      operationId: "",
      data,
    } as AssistantEvent),
  );
  expect(
    screen.getByText(
      "Some catalog sources could not be refreshed. Showing the last available models.",
    ),
  ).toBeVisible();
  await userEvent.click(
    screen.getByRole("button", { name: "Retry model catalog" }),
  );
  await waitFor(() => expect(mocks.bootstrap).toHaveBeenLastCalledWith(true));
});

it("keeps chat usable while document preparation finishes and replays its early capability update", async () => {
  let resolveBoot!: (value: AssistantBootstrap) => void;
  mocks.bootstrap.mockReturnValueOnce(
    new Promise<AssistantBootstrap>((resolve) => {
      resolveBoot = resolve;
    }),
  );
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(mocks.listener).toBeDefined());
  const readyRuntime = {
    ...capabilities.runtime,
    documents: { formats: ["pptx"], python: true },
  };
  const update = {
    type: "runtime_state",
    sessionId: "",
    runId: "",
    operationId: "",
    data: {
      owner: capabilities.owner,
      generation: capabilities.authorityGeneration,
      runtime: readyRuntime,
    },
  } as unknown as AssistantEvent;
  act(() => mocks.listener?.(structuredClone(update)));
  await act(async () =>
    resolveBoot({
      ...capabilities,
      runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
    }),
  );
  expect(hook.result.current.bootstrap?.models).toEqual(capabilities.models);
  expect(hook.result.current.bootstrap?.runtime).toEqual(readyRuntime);
  const foreign = structuredClone(update) as any;
  foreign.data.owner = "other";
  foreign.data.runtime.available = false;
  act(() => mocks.listener?.(foreign));
  const stale = structuredClone(foreign) as any;
  stale.data.owner = capabilities.owner;
  stale.data.generation++;
  act(() => mocks.listener?.(stale));
  expect(hook.result.current.bootstrap?.runtime).toEqual(readyRuntime);
  mocks.bootstrap.mockResolvedValueOnce({
    ...capabilities,
    runtime: { ...capabilities.runtime, documents: { formats: ["pptx"] } },
  });
  await act(async () => {
    await hook.result.current.loadBootstrap();
  });
  expect(hook.result.current.bootstrap?.runtime.documents).toEqual({
    formats: ["pptx"],
  });
});

it("opens request records after the conversation menu closes and returns keyboard focus", async () => {
  const user = userEvent.setup();
  await openConversation();
  const trigger = conversationMenuButton();
  await user.click(trigger);
  const item = await screen.findByRole("menuitem", { name: "Request records" });
  item.focus();
  await user.keyboard("{Enter}");
  const dialog = await screen.findByRole("dialog", { name: "Request records" });
  expect(
    within(dialog).getByText(/No request records in this history/),
  ).toBeVisible();
  expect(within(dialog).getByRole("button", { name: "Close" })).toHaveFocus();
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
  );
  expect(trigger).toHaveFocus();
  expect(mocks.send).not.toHaveBeenCalled();
  expect(mocks.quoteMedia).not.toHaveBeenCalled();
});

const savedAudioHistory = (): NonNullable<
  AssistantSessionDetail["audioOperations"]
> => [
  {
    operationId: "saved-audio-op",
    runId: "saved-audio-run",
    kind: "speech",
    model: "retired/speech",
    params: {},
    outputs: ["saved-audio"],
    inputIds: [],
    status: "completed",
    cost: null,
    audio: {
      pricing: {
        unit: "tokens",
        inputAudioPerSecond: null,
        inputTextPerCharacter: null,
        inputTextPerMillion: null,
        inputAudioPerMillion: null,
        outputTextPerMillion: null,
        outputAudioPerMillion: null,
      },
      text: "Saved spoken words",
      input: null,
      usage: null,
      requestId: null,
      requestIdSource: null,
      errorCode: null,
      output: {
        mimeType: "audio/wav",
        sizeBytes: 8044,
        durationMs: 1000,
        sampleRate: 16000,
        channels: 1,
      },
    },
  },
];

it("saved audio history stays local when the model catalog and Pi runtime are unavailable", async () => {
  mocks.bootstrap.mockReset().mockResolvedValue({
    ...capabilities,
    models: [],
    audioModels: [],
    defaultModelId: null,
    runtime: { available: false, reason: "missing", version: null },
  });
  mocks.saveMedia.mockReset().mockResolvedValue(true);
  mocks.speech.mockReset();
  mocks.transcribe.mockReset();
  mocks.pickAudio.mockReset();
  current.session.draft = "Keep this offline draft";
  current.audioOperations = savedAudioHistory();
  render(page());
  await userEvent.click(
    await screen.findByRole("button", { name: /My conversation/ }),
  );
  await openConversationMenu();
  const item = await screen.findByRole("menuitem", { name: "Audio history" });
  expect(item).not.toHaveAttribute("aria-disabled", "true");
  await userEvent.click(item);
  const dialog = await screen.findByRole("dialog", { name: "Audio history" });
  expect(within(dialog).getByText("Saved spoken words")).toBeVisible();
  for (const audio of dialog.querySelectorAll("audio")) {
    expect(audio).not.toHaveAttribute("src");
    expect(audio).toHaveAttribute("preload", "none");
  }
  expect(mocks.saveMedia).not.toHaveBeenCalled();
  expect(
    within(dialog).getByRole("button", { name: "Play audio" }),
  ).toBeVisible();
  await userEvent.click(
    within(dialog).getByRole("button", { name: "Save audio" }),
  );
  expect(mocks.saveMedia).toHaveBeenCalledWith({
    sessionId: session.id,
    expectedOwner: capabilities.owner,
    expectedGeneration: capabilities.authorityGeneration,
    attachmentId: "saved-audio",
  });
  expect(
    within(dialog).queryByRole("button", { name: "Generate speech" }),
  ).toBeNull();
  expect(within(dialog).queryByRole("button", { name: "Record" })).toBeNull();
  expect(mocks.speech).not.toHaveBeenCalled();
  expect(mocks.transcribe).not.toHaveBeenCalled();
  expect(mocks.pickAudio).not.toHaveBeenCalled();
  expect(mocks.send).not.toHaveBeenCalled();
  expect(mocks.createSession).not.toHaveBeenCalled();
  await userEvent.click(within(dialog).getByRole("button", { name: "Close" }));
  expect(conversationMenuButton()).toHaveFocus();
  expect(composer()).toHaveValue("Keep this offline draft");
});

it.each(["expired", "inactive"] as const)(
  "releases saved audio history when the page becomes %s",
  async (change) => {
    current.audioOperations = savedAudioHistory();
    const view = render(page());
    await userEvent.click(
      await screen.findByRole("button", { name: /My conversation/ }),
    );
    await openConversationMenu();
    await userEvent.click(
      await screen.findByRole("menuitem", { name: "Audio history" }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Audio history" });
    expect(dialog.querySelector("audio")).not.toBeNull();
    if (change === "expired") act(() => mocks.auth?.("expired"));
    else view.rerender(page(false));
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Audio history" }),
      ).toBeNull(),
    );
    expect(dialog.isConnected).toBe(false);
    expect(mocks.speech).not.toHaveBeenCalled();
    expect(mocks.transcribe).not.toHaveBeenCalled();
  },
);

it("does not offer audio history when there is no saved audio operation", async () => {
  await openConversation();
  await openConversationMenu();
  expect(screen.queryByRole("menuitem", { name: "Audio history" })).toBeNull();
});

describe("local configuration capability", () => {
  it("starts disabled and only an explicit user toggle persists it in a new conversation", async () => {
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    expect(hook.result.current.localConfig).toBe(false);
    await act(async () => {
      await hook.result.current.setLocalConfig(true);
    });
    expect(hook.result.current.localConfig).toBe(true);
    act(() => hook.result.current.setDraft("Diagnose codex"));
    await act(async () => {
      await hook.result.current.send();
    });
    expect(mocks.createSession).toHaveBeenCalledWith(
      expect.objectContaining({
        capabilities: [{ id: "local_config", version: 1 }],
      }),
    );
  });
  it("keeps the general assistant model when local configuration becomes available", async () => {
    mocks.bootstrap.mockResolvedValue({
      ...capabilities,
      localConfigDefinition: {
        id: "local_config",
        version: 1,
        recommendedModel: capabilities.models[1].id,
        suitableModels: [],
      },
    });
    const hook = renderHook(() => useAssistant(true));
    await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
    await act(async () => {
      await hook.result.current.setLocalConfig(true);
    });
    expect(hook.result.current.newModelId).toBe(capabilities.defaultModelId);
  });
});

it("local permission display uses host memory after a renderer remount and approvals expire with their run", async () => {
  current.session.capabilities = [{ id: "local_config", version: 1 }];
  current.permissionMode = "autoEdit";
  current.session.activeRun = { runId: "local-run", operationId: "local-op" };
  const hook = renderHook(() => useAssistant(true));
  await waitFor(() => expect(hook.result.current.bootstrap).not.toBeNull());
  act(() => hook.result.current.select(session.id));
  await waitFor(() => expect(hook.result.current.run?.runId).toBe("local-run"));
  expect(hook.result.current.localMode).toBe("autoEdit");
  act(() =>
    mocks.listener?.({
      sessionId: session.id,
      runId: "local-run",
      operationId: "local-op",
      type: "approval",
      data: {
        approvalId: "approval-1",
        toolCallId: "tool-1",
        name: "bash",
        category: "exec",
        details: "run diagnostic",
        allowSession: true,
        expectedOwner: capabilities.owner,
        expectedGeneration: 1,
      },
    } as AssistantEvent),
  );
  expect(hook.result.current.localApprovals).toHaveLength(1);
  await act(async () => {
    await hook.result.current.respondLocalApproval("approval-1", "once");
  });
  expect(mocks.respondApproval).toHaveBeenCalledWith(
    expect.objectContaining({
      sessionId: session.id,
      runId: "local-run",
      operationId: "local-op",
      expectedGeneration: 1,
      choice: "once",
    }),
  );
  act(() =>
    mocks.listener?.({
      sessionId: session.id,
      runId: "local-run",
      operationId: "local-op",
      type: "approval_end",
      data: { approvalId: "approval-1" },
    } as AssistantEvent),
  );
  expect(hook.result.current.localApprovals).toHaveLength(0);
});
it("opens a saved read-only Claude Desktop diagnosis even without chat models", async () => {
  mocks.bootstrap.mockResolvedValue({
    ...capabilities,
    models: [],
    defaultModelId: null,
  });
  function ToolShortcut() {
    const { locateAssistant } = useShell();
    return (
      <button onClick={() => locateAssistant("claude-desktop")}>
        Diagnose Claude Desktop
      </button>
    );
  }
  const diagnosis: AssistantSession = {
    ...session,
    id: "diagnostic-session",
    title: "Local diagnosis · Claude Desktop",
    modelId: "",
    localDiagnostic: {
      tool: "claude-desktop",
      checkedAt: 1796290000000,
      installed: true,
      version: "6.28899.6",
      binding: "credentialUnverified",
      changedCount: 0,
      missingCount: 0,
      claudeProfile: { mode: "thirdParty", activeProfile: "ofox" },
    },
  };
  mocks.createLocalDiagnostic.mockResolvedValue(diagnosis);
  mocks.getSession.mockResolvedValue({
    ...current,
    session: diagnosis,
    messages: [],
  });
  render(
    <ShellProvider openSettings={() => undefined}>
      <ToolShortcut />
      <AssistantPage />
    </ShellProvider>,
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Diagnose Claude Desktop" }),
  );
  const result = await screen.findByRole("region", { name: diagnosis.title });
  expect(within(result).getByText(/6\.28899\.6/)).toBeVisible();
  expect(within(result).getByText("Credential unverified")).toBeVisible();
  expect(screen.queryByRole("combobox", { name: "Permission" })).toBeNull();
  expect(mocks.createLocalDiagnostic).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({
      tool: "claude-desktop",
      expectedOwner: capabilities.owner,
      expectedGeneration: 1,
    }),
  );
  expect(mocks.createSession).not.toHaveBeenCalled();
  expect(mocks.send).not.toHaveBeenCalled();
});

describe("local configuration in the conversation", () => {
  const localSession = () => {
    current.session.capabilities = [{ id: "local_config", version: 1 }];
  };
  const permission = () => screen.getByRole("combobox", { name: "Permission" });
  const startRun = async () => {
    await userEvent.type(composer(), "Fix codex");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("button", { name: "Stop" });
    const sent = mocks.send.mock.calls[0][0];
    const emit = (type: string, data: Record<string, unknown>) =>
      act(() =>
        mocks.listener?.({ ...sent, type, data } as unknown as AssistantEvent),
      );
    emit("run_start", { messageId: "reply", webSearch: false });
    return emit;
  };
  const approval = {
    approvalId: "approval-1",
    toolCallId: "tool-1",
    name: "rebind_tool",
    category: "write_config",
    details: '{"tool":"opencode"}',
    allowSession: true,
    overwrites: ["~/.config/opencode/opencode.json · provider.ofox.baseURL"],
    expectedOwner: capabilities.owner,
    expectedGeneration: 1,
  };

  it("announces a failed network reply once and keeps its retry action in the transcript", async () => {
    await openConversation();
    const emit = await startRun();
    const { runId } = mocks.send.mock.calls.at(-1)![0];
    emit("message", {
      message: {
        id: "reply",
        role: "assistant",
        content: "",
        runId,
        createdAt: Date.now(),
        status: "error",
        errorCode: "assistant_network_error",
      },
    });
    emit("error", { code: "assistant_network_error" });
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveClass("sr-only");
    expect(within(alert).queryByRole("button")).toBeNull();
  });

  it("has no panel or folder card above the transcript, only the composer control", async () => {
    localSession();
    await openConversation();
    expect(permission()).toHaveTextContent("Default");
    expect(permission().closest("footer")).toBe(composer().closest("footer"));
    expect(
      screen.queryByRole("region", { name: "Local configuration" }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: /folder/i })).toBeNull();
    expect(screen.queryByText(/This round/)).toBeNull();
    expect(
      screen.getByText(
        "Attach files for the assistant to read, turn on web search for current information, or ask it to check an AI tool on this computer.",
      ),
    ).toBeVisible();
  });

  it("hides permission modes for a session without the local capability", async () => {
    await openConversation();
    expect(screen.queryByRole("combobox", { name: "Permission" })).toBeNull();
    expect(mocks.setPermission).not.toHaveBeenCalled();
  });

  it("offers permission modes when local configuration is available", async () => {
    localSession();
    await openConversation();
    expect(permission()).toHaveTextContent("Permission: Default");
    expect(
      screen.queryByRole("button", { name: "Local configuration" }),
    ).toBeNull();
    expect(
      screen.queryByRole("menuitem", { name: /Local configuration/ }),
    ).toBeNull();
    await userEvent.click(permission());
    expect(
      screen.queryByRole("option", { name: "Turn off local configuration" }),
    ).toBeNull();
  });

  it("switches modes from the composer, confirming full auto first", async () => {
    localSession();
    await openConversation();
    await userEvent.click(permission());
    await userEvent.click(
      await screen.findByRole("option", { name: /^Auto edit/ }),
    );
    await waitFor(() =>
      expect(mocks.setPermission).toHaveBeenCalledWith(
        expect.objectContaining({ sessionId: session.id, mode: "autoEdit" }),
      ),
    );
    await waitFor(() => expect(permission()).toHaveTextContent("Auto edit"));
    await userEvent.click(permission());
    await userEvent.click(
      await screen.findByRole("option", { name: /^Full auto/ }),
    );
    expect(mocks.setPermission).toHaveBeenCalledTimes(1);
    await userEvent.click(
      await screen.findByRole("button", { name: "Turn on full auto" }),
    );
    await waitFor(() =>
      expect(mocks.setPermission).toHaveBeenLastCalledWith(
        expect.objectContaining({
          mode: "fullAuto",
          confirmedFullAccess: true,
        }),
      ),
    );
    await waitFor(() => expect(permission()).toHaveTextContent("Full auto"));
  });

  it("can't change the mode while a reply runs", async () => {
    localSession();
    await openConversation();
    await startRun();
    expect(permission()).toBeDisabled();
  });

  it("projects MCP host steps through the hook into the streaming reply", async () => {
    localSession();
    await openConversation();
    const emit = await startRun();
    emit("mcp_step", {
      messageId: "reply",
      step: {
        id: "mcp-1",
        server: "context7",
        tool: "query_docs",
        status: "running",
        recipeId: "context7",
      },
    });
    expect(screen.queryByRole("list", { name: "MCP tool steps" })).toBeNull();
    await userEvent.click(
      screen.getByRole("button", { name: "Execution details" }),
    );
    expect(
      screen.getByRole("list", { name: "MCP tool steps" }),
    ).toHaveTextContent("Running");
    emit("mcp_step", {
      messageId: "reply",
      step: {
        id: "mcp-1",
        server: "context7",
        tool: "query_docs",
        status: "completed",
        recipeId: "context7",
      },
    });
    expect(
      screen.getByRole("list", { name: "MCP tool steps" }),
    ).toHaveTextContent("Completed");
    expect(
      screen
        .getByRole("list", { name: "MCP tool steps" })
        .querySelectorAll("li"),
    ).toHaveLength(1);
    emit("mcp_step", {
      messageId: "reply",
      step: {
        id: "missing",
        server: "custom",
        tool: "",
        status: "unavailable",
        reason: "needs_uv",
      },
    });
    expect(screen.getByText("Install uv")).toBeVisible();
    expect(
      screen.getByText(
        "Third-party MCP charges are not included in this estimate.",
      ),
    ).toBeVisible();
  });

  it("shows compact tool activity and opens task progress when approval is needed", async () => {
    localSession();
    await openConversation();
    const emit = await startRun();
    const taskProgress = () =>
      screen.queryByRole("region", { name: "Task progress" });
    expect(taskProgress()).toBeNull();
    expect(screen.getByText("Working on your request")).toBeVisible();
    emit("tool_start", {
      messageId: "reply",
      name: "read",
      toolCallId: "read-guidance",
    });
    expect(taskProgress()).toBeNull();
    expect(screen.getByText("Reading a file…")).toBeVisible();
    emit("approval", approval);
    const progress = screen.getByRole("region", { name: "Task progress" });
    expect(within(progress).queryByRole("progressbar")).toBeNull();
    expect(within(progress).getByRole("status")).toHaveTextContent(
      "Waiting for your approval",
    );
    expect(progress).toHaveTextContent(
      "Review the operation below to continue.",
    );
    emit("approval_end", { approvalId: approval.approvalId });
    expect(taskProgress()).toBeNull();
    expect(screen.getByText("Reading a file…")).toBeVisible();
  });

  it("shows the run's step and plan inside the streaming reply, and an approval card after it", async () => {
    localSession();
    await openConversation();
    const emit = await startRun();
    emit("tool_start", {
      messageId: "reply",
      name: "tool_status",
      toolCallId: "c1",
      intent: "Checking the OpenCode binding",
    });
    emit("task_plan", {
      steps: [
        { step: "Inspect the binding", status: "completed" },
        { step: "Repair it", status: "in_progress" },
      ],
    });
    emit("approval", approval);
    const replies = screen.getAllByRole("article", { name: "Assistant" });
    const reply = replies[replies.length - 1];
    expect(reply).toHaveTextContent("Checking the OpenCode binding");
    expect(
      within(reply).getByRole("list", { name: "Task steps" }),
    ).toHaveTextContent("Repair it");
    const card = screen.getByRole("group", { name: "Approve operation" });
    expect(reply.compareDocumentPosition(card)).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
    expect(card).toHaveTextContent("Repair binding");
    expect(card).toHaveTextContent("provider.ofox.baseURL");
    await userEvent.click(
      within(card).getByRole("button", {
        name: "Always allow in this conversation",
      }),
    );
    expect(mocks.respondApproval).toHaveBeenCalledWith(
      expect.objectContaining({ approvalId: "approval-1", choice: "session" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("group", { name: "Approve operation" }),
      ).toBeNull(),
    );
    emit("run_end", { status: "completed" });
    await waitFor(() =>
      expect(screen.queryByText("Checking the OpenCode binding")).toBeNull(),
    );
    expect(screen.queryByRole("list", { name: "Task steps" })).toBeNull();
  });

  it("offers to restore unrestored changes under the reply", async () => {
    localSession();
    current.messages = [
      {
        id: "fixed",
        role: "assistant",
        content: "Repaired the binding.",
        status: "completed",
        createdAt: 1,
        runId: "local-run",
      },
    ];
    const pending = {
      id: "c1",
      operation: "rebind_tool",
      paths: ["/home/me/.config/opencode/opencode.json"],
      restored: false,
      outcomeKnown: true,
      changed: true,
    };
    mocks.localChanges.mockResolvedValue([pending]);
    mocks.restoreLocalChanges.mockResolvedValue([
      { ...pending, restored: true },
    ]);
    await openConversation();
    await userEvent.click(
      await screen.findByRole("button", { name: "Changed 1 file" }),
    );
    expect(
      screen.getByText("/home/me/.config/opencode/opencode.json"),
    ).toBeVisible();
    await userEvent.click(
      screen.getByRole("button", {
        name: "Restore this conversation’s changes",
      }),
    );
    expect(mocks.restoreLocalChanges).toHaveBeenCalledWith(
      expect.objectContaining({ sessionId: session.id }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: "Changed 1 file" }),
      ).toBeNull(),
    );
  });

  it("uses the same tool placeholder in localized diagnosis titles", () => {
    for (const [lang, data] of Object.entries({ en, zh, ja })) {
      expect(data.assistant.local.diagnostic.title, lang).toContain("{{tool}}");
    }
  });
});

it("shows request retry progress only for the followed run and clears it when text arrives", async () => {
  await openConversation();
  mocks.send.mockReturnValue(new Promise(() => undefined));
  await userEvent.type(composer(), "Hello{Enter}");
  await waitFor(() => expect(mocks.send).toHaveBeenCalled());
  const sent = mocks.send.mock.calls[0][0];
  const emit = (runId: string, type: string, data: Record<string, unknown>) =>
    act(() =>
      mocks.listener?.({
        ...sent,
        runId,
        type,
        data,
      } as unknown as AssistantEvent),
    );
  emit(sent.runId, "run_start", { messageId: "reply", webSearch: false });
  emit("another-run", "retrying", { attempt: 1 });
  expect(screen.queryByText("Retrying… (1/2)")).not.toBeInTheDocument();
  emit(sent.runId, "retrying", { attempt: 1 });
  expect(await screen.findByText("Retrying… (1/2)")).toBeVisible();
  emit(sent.runId, "retrying", { attempt: 2 });
  expect(await screen.findByText("Retrying… (2/2)")).toBeVisible();
  for (const [language, resource, expected] of [
    ["zh", zh, "重试中…（2/2）"],
    ["ja", ja, "再試行中…（2/2）"],
  ] as const) {
    i18n.addResourceBundle(language, "translation", resource, true, true);
    await act(async () => {
      await i18n.changeLanguage(language);
    });
    expect(screen.getByText(expected)).toBeVisible();
  }
  await act(async () => {
    await i18n.changeLanguage("en");
  });
  emit(sent.runId, "text_delta", { delta: "Answer", messageId: "reply" });
  await waitFor(() =>
    expect(screen.queryByText("Retrying… (2/2)")).not.toBeInTheDocument(),
  );
});

describe("text cost pause threshold copy", () => {
  const locales = [
    [
      "zh",
      zh,
      "已达到本轮设置的费用暂停阈值，后续请求已暂停。已发出的请求及其重试仍可能产生额外费用。",
    ],
    [
      "en",
      en,
      "The cost pause threshold set for this run has been reached. Further requests are paused. Requests already sent and their retries may add charges.",
    ],
    [
      "ja",
      ja,
      "この実行に設定した費用の一時停止しきい値に達したため、以降のリクエストを停止しました。送信済みのリクエストとその再試行には追加料金が発生する場合があります。",
    ],
  ] as const;

  describe.each(locales)("in %s", (language, resource, expected) => {
    it.each(["0.10", "1", undefined])(
      "does not invent an amount for banner or saved-message threshold %s",
      async (threshold) => {
        current.messages = [
          {
            id: "threshold-question",
            role: "user",
            runId: "old-threshold-run",
            content: "Create a presentation",
            createdAt: 1,
            ...(threshold === undefined
              ? {}
              : {
                  presentationVisualPolicy: {
                    mode: "off",
                    maxImages: 0,
                    maxCostUsd: "0",
                    textMaxCostUsd: threshold,
                  },
                }),
          },
          {
            id: "threshold-reply",
            role: "assistant",
            runId: "old-threshold-run",
            content: "",
            createdAt: 2,
            status: "error",
            errorCode: "assistant_cost_limit",
          },
        ];
        mocks.send.mockRejectedValueOnce("assistant_cost_limit");
        await openConversation();
        i18n.addResourceBundle(language, "translation", resource, true, true);
        await act(async () => {
          await i18n.changeLanguage(language);
        });
        await userEvent.type(
          screen.getByRole("textbox", { name: i18n.t("assistant.message") }),
          "Continue",
        );
        await userEvent.click(
          screen.getByRole("button", { name: i18n.t("assistant.send") }),
        );
        const alert = await screen.findByRole("alert");
        expect(alert).toHaveTextContent(expected);
        expect(screen.getAllByText(expected)).toHaveLength(2);
        expect(alert).not.toHaveTextContent(
          /\$1|USD\s*1|1\s*(?:美元|ドル)|hard (?:spending )?cap|费用上限/,
        );
        expect(mocks.send).toHaveBeenCalledTimes(1);
      },
    );
  });
});
