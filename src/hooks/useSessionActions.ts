import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { save } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { sessionsApi } from "@/lib/api/sessions";
import { copyText } from "@/lib/clipboard";

const launchingKeys = new Set<string>();
/** Shared by list and reader so switching views cannot submit two launches. */
export function useSessionResume(sessionKey?: string) {
  const { t } = useTranslation();
  const activeSession = useRef(sessionKey);
  useLayoutEffect(() => {
    activeSession.current = sessionKey;
    return () => {
      activeSession.current = undefined;
    };
  }, [sessionKey]);
  const [attempt, setAttempt] = useState<{
    sessionKey: string;
    busy: boolean;
    command?: string;
    feedback?: string;
  }>();
  const launch = async () => {
    if (!sessionKey || launchingKeys.has(sessionKey)) return;
    launchingKeys.add(sessionKey);
    setAttempt({ sessionKey, busy: true });
    try {
      let result;
      try {
        result = await sessionsApi.resume(sessionKey, true);
      } catch {
        if (activeSession.current !== sessionKey) return;
        result = await sessionsApi.resume(sessionKey, false);
      }
      if (!result.launched && activeSession.current === sessionKey) {
        try {
          await copyText(result.command);
          updateAttempt(result.command, t("sessionExperience.resumeFallback"));
          if (activeSession.current === sessionKey) {
            toast.success(t("sessionCenter.commandCopied"));
          }
        } catch {
          updateAttempt(
            result.command,
            t("sessionExperience.resumeCopyFailed"),
          );
        }
      }
    } catch (error) {
      if (activeSession.current === sessionKey) toast.error(String(error));
    } finally {
      launchingKeys.delete(sessionKey);
      setAttempt((current) =>
        current && current.sessionKey === sessionKey
          ? { ...current, busy: false }
          : current,
      );
    }

    function updateAttempt(command: string, feedback: string) {
      setAttempt((current) =>
        current && current.sessionKey === sessionKey
          ? { ...current, command, feedback }
          : current,
      );
    }
  };
  const current = attempt?.sessionKey === sessionKey ? attempt : undefined;
  return {
    busy: current?.busy ?? false,
    command: current?.command,
    feedback: current?.feedback,
    launch,
  };
}

export function useSessionExport(sessionKey: string) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const exportFile = async () => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    try {
      const preview = await sessionsApi.exportMarkdown(sessionKey);
      const destination = await save({
        defaultPath: preview.filename,
        filters: [{ name: "Markdown", extensions: ["md"] }],
      });
      if (!destination) return;
      await sessionsApi.exportMarkdown(sessionKey, destination);
      toast.success(t("sessionCenter.exported"));
    } catch (error) {
      toast.error(String(error));
    } finally {
      running.current = false;
      setBusy(false);
    }
  };
  return { busy, exportFile };
}
