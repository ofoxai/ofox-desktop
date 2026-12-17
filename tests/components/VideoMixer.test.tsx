import { useState } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import zh from "@/i18n/locales/zh.json";
import ja from "@/i18n/locales/ja.json";
import { VideoMixer } from "@/components/assistant/VideoMixer";
import { defaultMix, splitMixCue, type VideoMix } from "@/lib/api/videoMix";

it("limits the local shortcut to an explicit adjustment, keeping unrelated edits", () => {
  for (const text of [
    "音乐再轻一点",
    "把音乐调低",
    "音乐声音小点",
    "请把背景音乐的音量降低一点",
    "把配乐调小些",
    "请帮我把背景音乐调小一点。",
    "Lower the music a bit.",
    "Turn down the music",
    "Turn the music down",
    "BGMをもう少し小さくして",
    "音楽の音量を下げて",
  ])
    expect(splitMixCue(text)).toEqual({
      change: { bus: "music", action: "softer" },
      remainder: "",
    });
  expect(splitMixCue("第三镜改成慢动作，其他保持不变，音乐再轻一点")).toEqual({
    change: { bus: "music", action: "softer" },
    remainder: "第三镜改成慢动作，其他保持不变",
  });
  expect(splitMixCue("原声调到 40%")).toEqual({
    change: { bus: "original", action: "set", value: 40 },
    remainder: "",
  });
  expect(splitMixCue("静音")?.change).toEqual({
    bus: "master",
    action: "mute",
  });
  expect(splitMixCue("Mute sound effects")?.change).toEqual({
    bus: "effects",
    action: "mute",
  });
});
it("does not infer lower volume from ambiguous or negated wording", () => {
  for (const text of [
    "不要把音乐调小",
    "把音乐一下",
    "音乐调一下",
    "调一下音乐",
    "音乐再一点",
    "音乐音量调一下",
    "把音乐调一点",
    "不要调低音乐",
    "背景音乐再高一点吗",
    "音乐调到-1%",
    "“音乐再轻一点”",
    "要不要把音乐再轻一点？",
    "Tell me how to lower the music",
    "生成音乐",
    "Make a product ad with music",
    "set music to 200%",
  ])
    expect(splitMixCue(text)).toBeUndefined();
});

it.each([
  ["en", en],
  ["zh", zh],
  ["ja", ja],
] as const)(
  "mixes separate tracks by keyboard and keeps the mute reversible in %s",
  async (language, locale) => {
    i18n.addResourceBundle(language, "translation", locale, true, true);
    await i18n.changeLanguage(language);
    const user = userEvent.setup();
    const words = locale.assistant.videoMix;
    const pick = vi.fn();
    let state: VideoMix = defaultMix();
    function App() {
      const [mix, setMix] = useState(state);
      state = mix;
      return (
        <VideoMixer
          mix={mix}
          audio={[{ id: "track", name: "Piano.wav" }]}
          frames={120}
          disabled={false}
          onChange={setMix}
          onImport={pick}
        />
      );
    }
    render(<App />);
    const button = screen.getByRole("button", { name: words.toggle });
    button.focus();
    await user.keyboard("{Enter}");
    expect(button).toHaveAttribute("aria-expanded", "true");
    await user.click(screen.getByRole("button", { name: words.pick }));
    expect(pick).toHaveBeenCalledOnce();
    expect(screen.getByText(words.separate)).toBeVisible();
    await user.click(screen.getByRole("button", { name: words.addMusic }));
    await user.click(screen.getByRole("button", { name: words.addEffects }));
    expect(state.tracks.map((t) => [t.sourceId, t.bus])).toEqual([
      ["track", "music"],
      ["track", "effects"],
    ]);
    const music = screen.getByRole("slider", {
      name: words.music + " 1 · " + words.volume,
    });
    fireEvent.change(music, { target: { value: "25" } });
    expect(state.tracks[0].level.volume).toBe(35);
    fireEvent.pointerUp(music);
    const fade = screen.getByRole("spinbutton", {
      name: words.music + " 1 · " + words.fadeOut,
    });
    fireEvent.change(fade, { target: { value: "500" } });
    expect(state.tracks[0].level.fadeOutMs).toBe(0);
    fireEvent.blur(fade);
    const offset = screen.getByRole("spinbutton", {
      name: words.effects + " 2 · " + words.offset,
    });
    fireEvent.change(offset, { target: { value: "1200" } });
    fireEvent.keyDown(offset, { key: "Enter" });
    const mute = screen.getByRole("switch", {
      name: words.music + " 1 · " + words.mute,
    });
    mute.focus();
    await user.keyboard(" ");
    expect(state.tracks[0]).toMatchObject({
      level: { volume: 25, muted: true, fadeOutMs: 500 },
    });
    expect(state.tracks[1].offsetMs).toBe(1200);
    await user.keyboard(" ");
    expect(state.tracks[0].level).toMatchObject({ muted: false, volume: 25 });
    expect(state.original.volume).toBe(100);
  },
);

it("aligns a beat to the selected cut and excludes an actual separate voice or isolates music locally", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const words = en.assistant.videoMix;
  const mix = defaultMix();
  mix.tracks.push(
    ...(["music", "effects", "narration"] as const).map((bus) => ({
      bus,
      sourceId: bus,
      level: mix.original,
      offsetMs: 0,
    })),
  );
  const update = vi.fn();
  render(
    <VideoMixer
      mix={mix}
      audio={[
        { id: "music", name: "music.wav" },
        { id: "effects", name: "hit.wav" },
      ]}
      narration={{ id: "narration", name: "n.wav" }}
      frames={250}
      cuts={[125]}
      disabled={false}
      onChange={update}
      onImport={vi.fn()}
    />,
  );
  await user.click(screen.getByRole("button", { name: words.toggle }));
  await user.click(screen.getByRole("button", { name: words.musicOnly }));
  let changed = update.mock.lastCall?.[0] as VideoMix;
  expect(changed.original.muted).toBe(true);
  expect(changed.tracks.map((t) => t.level.muted)).toEqual([false, true, true]);
  await user.click(screen.getByRole("button", { name: words.noVoice }));
  changed = update.mock.lastCall?.[0];
  expect(changed.original.muted).toBe(false);
  expect(changed.tracks.map((t) => t.level.muted)).toEqual([
    false,
    false,
    true,
  ]);
  await user.click(screen.getByRole("button", { name: words.align }));
  changed = update.mock.lastCall?.[0];
  expect(changed.tracks[0].offsetMs).toBe(208);
  expect(changed.tracks[2].offsetMs).toBe(0);
});
