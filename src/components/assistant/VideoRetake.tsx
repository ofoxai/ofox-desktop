import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog";
import { videoBudget, type ProjectScope } from "@/lib/api/videoBudget";
import { assistantApi } from "@/lib/api/assistant";
import {
  videoRetake,
  videoRepair,
  type RetakeEvent,
  type RetakeRecord,
} from "@/lib/api/videoRetake";

import { RepairApproval, RepairProgress } from "./VideoRepair";
const key = "assistant.videoRetake.";
export function VideoRetake({
  scope,
  initial,
}: {
  scope: ProjectScope;
  initial?: RetakeRecord;
}) {
  const { t } = useTranslation();
  const current = useRef<RetakeEvent | null>(null);
  const [consent, setConsent] = useState(false);
  const [pending, setPending] = useState<RetakeEvent>();
  const [result, setResult] = useState<RetakeRecord | undefined>(initial);
  const returnFocus = useRef<HTMLElement | null>(null);
  const [failed, setFailed] = useState(false);
  const submitting = useRef(false);
  const [busy, setBusy] = useState(false);
  const { sessionId, messageId, expectedOwner, expectedGeneration } = scope;
  useEffect(() => {
    function open(event: Event) {
      const item = (event as CustomEvent<RetakeEvent>).detail;
      if (
        !item ||
        item.scope.sessionId !== sessionId ||
        item.scope.messageId !== messageId ||
        item.scope.expectedOwner !== expectedOwner ||
        item.scope.expectedGeneration !== expectedGeneration ||
        current.current ||
        event.defaultPrevented
      )
        return;
      event.preventDefault();
      returnFocus.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      current.current = item;
      setConsent(false);
      setPending(item);
      setFailed(false);
    }
    window.addEventListener("ofox-video-retake", open);
    return () => {
      window.removeEventListener("ofox-video-retake", open);
      current.current?.done(false);
      current.current = null;
    };
  }, [sessionId, messageId, expectedOwner, expectedGeneration]);
  const state = result?.comparison?.next ? "continuing" : result?.status;
  const linked = !!result?.offer?.repair?.prior;
  const callId = result?.callId;
  const retry = state === "downloadFailed" || state === "queryPaused";
  useEffect(() => {
    if (!state) return;
    window.dispatchEvent(
      new CustomEvent("ofox-video-retake-updated", {
        detail: { sessionId, messageId, expectedOwner, expectedGeneration },
      }),
    );
    if (state === "completed" || (linked && state === "paused")) {
      window.dispatchEvent(
        new CustomEvent("ofox-video-cut-updated", {
          detail: { sessionId, messageId, expectedOwner, expectedGeneration },
        }),
      );
      return;
    }
    if (!callId || state === "paused" || retry) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      try {
        const latest = await videoBudget(
          { sessionId, messageId, expectedOwner, expectedGeneration },
          { action: "quote" },
        );
        if (disposed) return;
        const item =
          latest.retakes?.find(
            (item) => item.offer?.repair?.prior === callId,
          ) ?? latest.retakes?.find((item) => item.callId === callId);
        if (!item) throw new Error("missing");
        setResult(item);
        if (
          (item.comparison?.next ? "continuing" : item.status) !== state ||
          item.callId !== callId
        )
          return;
        timer = setTimeout(refresh, 1500);
      } catch {
        if (!disposed) setFailed(true);
      }
    }
    timer = setTimeout(refresh, 1000);
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, [
    state,
    linked,
    callId,
    sessionId,
    messageId,
    expectedGeneration,
    expectedOwner,
    retry,
  ]);
  const stop = async () => {
    if (!result?.offer?.repair || submitting.current) return;
    submitting.current = true;
    setBusy(true);
    setFailed(false);
    try {
      const stopped = await videoRepair(scope, {
        action: "stopRepair",
        callId: result.callId,
      });
      setResult(stopped);
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
      submitting.current = false;
    }
  };
  const resume = async () => {
    if (!result || !retry || submitting.current) return;
    submitting.current = true;
    setBusy(true);
    setFailed(false);
    try {
      await assistantApi.resumeVideo({ ...scope, toolCallId: result.callId });
      setResult({ ...result, status: "queued" });
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
      submitting.current = false;
    }
  };
  const close = (ok = false) => {
    current.current?.done(ok);
    current.current = null;
    setPending(undefined);
  };
  const approve = async () => {
    if (!pending || submitting.current || (pending.offer.repair && !consent))
      return;
    if (!pending.current()) return close();
    submitting.current = true;
    setBusy(true);
    try {
      const { offer } = pending;
      const outcome = offer.repair
        ? await videoRepair(pending.scope, { action: "repair", offer })
        : await videoRetake<"submit">(pending.scope, {
            action: "submit",
            offer,
            raise: offer.raise,
          });
      if (current.current !== pending) return;
      setResult(outcome);
      close(true);
    } catch {
      if (current.current === pending) {
        setFailed(true);
        close();
      }
    } finally {
      submitting.current = false;
      setBusy(false);
    }
  };
  const offer = pending?.offer;
  return (
    <>
      {failed && (
        <p role="alert" className="text-sub text-danger">
          {t(key + "failed")}
        </p>
      )}
      {retry && (
        <div className="flex flex-wrap items-center gap-2 text-sub text-ink-2">
          <span>{t("assistant.videoRecovery." + state)}</span>
          <Button
            disabled={busy}
            variant="secondary"
            onClick={() => void resume()}
          >
            {t(
              "assistant.videoRecovery." +
                (state === "downloadFailed" ? "download" : "query"),
            )}
          </Button>
        </div>
      )}
      {result?.offer?.repair && (
        <RepairProgress
          scope={scope}
          item={result}
          busy={busy}
          onStop={() => void stop()}
        />
      )}
      {!failed && !retry && state && !result?.offer?.repair && (
        <p role="status" className="text-sub text-ink-2">
          {t(
            key +
              (state === "completed"
                ? "completed"
                : state === "paused"
                  ? "paused"
                  : "submitted"),
          )}
        </p>
      )}
      <Dialog
        open={!!offer}
        onOpenChange={(open) => {
          if (!open && !submitting.current) close();
        }}
      >
        {offer && (
          <DialogContent
            className="max-w-md [overflow-wrap:anywhere]"
            onEscapeKeyDown={(e) => e.stopPropagation()}
            onCloseAutoFocus={(e) => {
              if (returnFocus.current?.isConnected) {
                e.preventDefault();
                returnFocus.current.focus();
              }
            }}
          >
            <DialogHeader>
              <DialogTitle>
                {t((offer.repair ? "assistant.videoRepair." : key) + "title", {
                  number: offer.number,
                })}
              </DialogTitle>
              <DialogDescription>
                {t(
                  offer.repair ? "assistant.videoRepair.intro" : key + "impact",
                  {
                    resolution: offer.repair?.resolution,
                    title: offer.title,
                    model: offer.model,
                    seconds: offer.duration,
                  },
                )}
              </DialogDescription>
            </DialogHeader>
            <div className="min-h-0 space-y-2 overflow-y-auto px-5 py-3 text-ctl">
              {offer.repair ? (
                <RepairApproval
                  offer={offer}
                  repair={offer.repair}
                  checked={consent}
                  onChange={setConsent}
                  busy={busy}
                />
              ) : (
                <>
                  <p>{offer.instruction || t(key + "repeat")}</p>
                  {offer.change && <p>{t(key + "mix")}</p>}
                  <p className="font-medium">
                    {t(key + "price", {
                      cost: "$" + offer.costUsd,
                      total: "$" + offer.totalUsd,
                      limit: "$" + offer.limitUsd,
                    })}
                  </p>
                </>
              )}
            </div>
            <DialogFooter>
              <Button variant="ghost" disabled={busy} onClick={() => close()}>
                {t("common.cancel")}
              </Button>
              <Button
                className="h-auto whitespace-normal py-1"
                disabled={busy || (!!offer.repair && !consent)}
                onClick={() => void approve()}
              >
                {t(
                  offer.repair
                    ? "assistant.videoRepair.authorize"
                    : key + (offer.raise ? "raise" : "authorize"),
                )}
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
    </>
  );
}
