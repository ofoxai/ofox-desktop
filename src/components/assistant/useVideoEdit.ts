import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { videoCut, type CutAuthority } from "@/lib/api/videoCut";
import { splitMixCue } from "@/lib/api/videoMix";
import {
  parseRetake,
  videoRetake,
  type RetakeEvent,
} from "@/lib/api/videoRetake";
import {
  parseVideoRevision,
  presentVideoRevision,
} from "@/lib/api/videoRevision";
import type { AssistantMessage } from "@/lib/api/assistant";

type Target = CutAuthority & { messageId: string };
const mixErrors: Record<string, string> = {
  assistant_video_brand_invalid: "assistant.videoBrand.invalid",
  assistant_video_music_missing: "assistant.videoMix.missing",
  assistant_video_mix_unchanged: "assistant.videoMix.muted",
  assistant_video_cut_unavailable: "assistant.videoCut.unavailable",
  assistant_video_cut_stale: "assistant.videoMix.changed",
  assistant_session_busy: "assistant.videoMix.blocked",
};

// A project is the selected, visible workspace reply, which can be an older
// advertisement in the same conversation. Never silently pick a newer reply.
export function useVideoEdit(
  messages: AssistantMessage[] | undefined,
  apex: string | undefined,
) {
  const { t } = useTranslation();
  const target = useRef<Target | null>(null);
  const unambiguous = useRef(false);
  const selectVideoProject = useCallback(
    (value: Target | null, chosen = true) => {
      unambiguous.current = chosen && !!value;
      target.current = value;
    },
    [],
  );
  const pending = useRef(false);
  const project = useCallback(
    (text: string) => {
      const retake = parseRetake(text);
      const cue = splitMixCue(text);
      // "Change shot 3" edits the proposed text. An explicit retake or
      // a combined retake + sound edit stays on the paid-approval path.
      const edit =
        !retake?.change && !cue ? parseVideoRevision(text) : undefined;
      if (
        (!edit && !retake && (!cue || cue.remainder)) ||
        !messages?.some(
          (m) =>
            !m.superseded &&
            m.status === "completed" &&
            m.videoProject?.shots.length &&
            m.videoProject.apex === apex,
        )
      )
        return;
      return edit ?? retake ?? cue?.change;
    },
    [messages, apex],
  );

  const preventQueuedMix = useCallback(
    (text: string) => {
      if (!project(text)) return false;
      toast.error(t("assistant.videoMix.blocked"));
      return true;
    },
    [project, t],
  );

  const handleVideoEdit = useCallback(
    (
      text: string,
      authority: CutAuthority,
      blocked: boolean,
      current: () => boolean,
    ): Promise<boolean> | undefined => {
      const change = project(text);
      if (!change) return;
      const scope = target.current;
      if (
        !scope ||
        scope.sessionId !== authority.sessionId ||
        scope.expectedOwner !== authority.expectedOwner ||
        scope.expectedGeneration !== authority.expectedGeneration
      ) {
        toast.error(t("assistant.videoMix.preview"));
        return Promise.resolve(false);
      }
      if (
        !unambiguous.current ||
        !messages?.some(
          (m) =>
            m.id === scope.messageId &&
            !m.superseded &&
            m.status === "completed" &&
            m.videoProject?.shots.length &&
            m.videoProject.apex === apex,
        )
      ) {
        toast.error(t("assistant.storyboard.chooseBeforeEdit"));
        return Promise.resolve(false);
      }
      if (blocked || pending.current) {
        toast.error(t("assistant.videoMix.blocked"));
        return Promise.resolve(false);
      }
      const applicable = () =>
        current() &&
        unambiguous.current &&
        target.current?.messageId === scope.messageId;
      pending.current = true;
      return (async () => {
        try {
          if ("kind" in change)
            return await presentVideoRevision(scope, change, applicable);
          const before = await videoCut(scope, { action: "inspect" });
          if (!applicable()) return false;
          const version = before?.timeline?.version;
          if (!version || !before?.timeline?.clips.every((c) => c.sourceId)) {
            toast.error(t("assistant.videoMix.preview"));
            return false;
          }
          if ("number" in change) {
            const clip = before.timeline.clips[change.number - 1];
            if (!clip) throw new Error("assistant_video_cut_stale");
            if (clip.photoMove) {
              toast.error(t("assistant.videoRoute.localEdit"));
              return false;
            }
            const offer = await videoRetake<"quote">(scope, {
              action: "quote",
              timelineVersion: version,
              ...change,
            });
            if (
              !applicable() ||
              offer.timelineVersion !== version ||
              offer.shotId !== clip.shotId ||
              offer.sourceId !== clip.sourceId ||
              offer.number !== change.number
            )
              return false;
            return await new Promise<boolean>((done) => {
              const event = new CustomEvent<RetakeEvent>("ofox-video-retake", {
                cancelable: true,
                detail: { scope, offer, done, current: applicable },
              });
              if (window.dispatchEvent(event)) done(false);
            });
          }
          const result = await videoCut(scope, {
            action: "remix",
            change,
            version,
            jobId: crypto.randomUUID(),
          });
          if (
            !result?.timeline?.outputId ||
            result.timeline.version === version ||
            !result.outputs.some((o) => o.id === result.timeline?.outputId)
          )
            throw new Error("missing_mix");
          if (current()) {
            window.dispatchEvent(
              new CustomEvent("ofox-video-cut-updated", { detail: scope }),
            );
            toast.success(t("assistant.videoMix.success"));
          }
          return true;
        } catch (error) {
          if (current())
            toast.error(
              t(
                mixErrors[String(error)] ??
                  ("number" in change
                    ? "assistant.videoRetake.failed"
                    : "assistant.videoMix.failed"),
              ),
            );
          return false;
        } finally {
          pending.current = false;
        }
      })();
    },
    [project, t, messages, apex],
  );
  return { selectVideoProject, handleVideoEdit, preventQueuedMix, target };
}
