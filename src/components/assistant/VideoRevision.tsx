import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { ProjectScope } from "@/lib/api/videoBudget";
import {
  presentVideoRevision,
  videoRevision,
  type Diff,
  type RevisionEvent,
  type RevisionResult,
} from "@/lib/api/videoRevision";
import { WithdrawalEffects } from "./VideoWithdrawal";
import { RevisionImpact } from "./RevisionImpact";
import { videoTimecode } from "./videoTimecode";

const key = "assistant.videoRevision.";
const order = (plan: AssistantVideoProject) =>
  plan.timeline?.clips.length
    ? plan.timeline.clips.map((c) => c.shotId)
    : plan.shots.map((s) => s.id);
function Difference({
  plan,
  diffs,
}: {
  plan: AssistantVideoProject;
  diffs: Diff[];
}) {
  const { t } = useTranslation();
  const offset = (plan.chapter?.offsetSeconds ?? 0) * 1000;
  return (
    <div className="space-y-2">
      {diffs.map(({ field, index, before, after }) => {
        const shot = field === "composition" || field === "camera";
        const row = !shot && plan.script?.rows[index];
        const position = shot
          ? order(plan).indexOf(plan.shots[index]?.id) + 1
          : index + 1;
        return (
          <div
            key={field + index}
            className="rounded-md border border-line px-3 py-2 text-sub"
          >
            <p className="font-medium text-ink">
              {t(key + field)} · {position}{" "}
              {row &&
                " · " +
                  videoTimecode(offset + row.startMs) +
                  " – " +
                  videoTimecode(offset + row.endMs)}
            </p>
            <p className="mt-1 text-ink-muted">
              <span>{t(key + "before")} </span>
              <del>{before}</del>
            </p>
            <p className="mt-1 text-brand-ink">
              <span>{t(key + "after")} </span>
              <span>{after}</span>
            </p>
          </div>
        );
      })}
    </div>
  );
}

export function VideoRevision({
  plan,
  scope,
}: {
  plan: AssistantVideoProject;
  scope: ProjectScope;
}) {
  const { t } = useTranslation();
  const { expectedOwner, expectedGeneration, sessionId, messageId } = scope;
  const [result, setResult] = useState<RevisionResult>();
  const [pending, setPending] = useState<RevisionEvent>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const current = useRef<RevisionEvent | undefined>(undefined);
  const focus = useRef<HTMLElement | null>(null);
  const saving = useRef(false);
  const close = (ok = false) => {
    current.current?.done(ok);
    current.current = undefined;
    setResult(undefined);
    setPending(undefined);
    setBusy(false);
    saving.current = false;
  };
  useEffect(() => {
    setResult(undefined);
    setPending(undefined);
    setBusy(false);
    saving.current = false;
    const open = (event: Event) => {
      const item = (event as CustomEvent<RevisionEvent>).detail;
      if (
        !item ||
        event.defaultPrevented ||
        current.current ||
        item.scope.sessionId !== sessionId ||
        item.scope.messageId !== messageId ||
        item.scope.expectedOwner !== expectedOwner ||
        item.scope.expectedGeneration !== expectedGeneration
      )
        return;
      event.preventDefault();
      if (!item.current()) return item.done(false);
      focus.current =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      current.current = item;
      setPending(item);
      setFailed(false);
      const preview = async () => {
        const { version } = await videoRevision(item.scope, {
          action: "inspect",
        });
        if (current.current !== item) return;
        if (!item.current()) return close();
        const draft = await videoRevision(item.scope, {
          action: "preview",
          change: item.change,
          version,
        });
        if (current.current !== item) return;
        if (!item.current()) return close();
        if (draft.version !== version) throw new Error("stale");
        setResult(draft);
      };
      void preview().catch(() => {
        if (current.current === item) setFailed(true);
      });
    };
    window.addEventListener("ofox-video-revision", open);
    return () => {
      window.removeEventListener("ofox-video-revision", open);
      current.current?.done(false);
      current.current = undefined;
    };
  }, [expectedOwner, expectedGeneration, sessionId, messageId]);
  const apply = async () => {
    if (
      !pending ||
      !result ||
      failed ||
      saving.current ||
      pending !== current.current
    )
      return;
    if (!pending.current()) return close();
    saving.current = true;
    setBusy(true);
    try {
      const saved = await videoRevision(pending.scope, {
        action: "apply",
        version: result.version,
        change: pending.change,
        confirmLocks: result.locked,
      });
      if (current.current !== pending) return;
      if (!saved?.version || saved.version === result.version)
        throw new Error("stale");
      if (pending.current()) toast.success(t(key + "saved"));
      close(true);
    } catch {
      if (current.current !== pending) return;
      setFailed(true);
      saving.current = false;
      setBusy(false);
    }
  };
  const history = plan.editHistory ?? [];
  const boundary = history.map((item) => item.withdrawal).lastIndexOf(true);
  const targets =
    result &&
    order(result.plan).flatMap((id, i) =>
      result.shotIds.includes(id) ? [i + 1] : [],
    );
  return (
    <>
      {history.length > 0 && (
        <details className="mb-3 text-sub [overflow-wrap:anywhere]">
          <summary className="cursor-pointer text-ink-2">
            {t(key + "history", { total: history.length })}
          </summary>
          {[...history].reverse().map((edit, i) => (
            <details key={edit.id} className="my-2 rounded-md bg-card p-2">
              <summary className="cursor-pointer text-ink">
                {t(key + "version", { number: history.length - i })} ·{" "}
                {new Date(edit.at).toLocaleString()}
              </summary>
              <Difference plan={plan} diffs={edit.diffs} />
              {history.length - 1 - i > boundary ? (
                <Button
                  variant="ghost"
                  onClick={() =>
                    void presentVideoRevision(scope, {
                      kind: "restore",
                      id: edit.id,
                    })
                  }
                >
                  {t(key + "restore")}
                </Button>
              ) : (
                <p className="text-note text-ink-muted">
                  {t(key + "readOnly")}
                </p>
              )}
            </details>
          ))}
        </details>
      )}
      <Dialog
        open={!!pending}
        onOpenChange={(open) => {
          if (!open && !saving.current) close();
        }}
      >
        {pending && (
          <DialogContent
            className="max-h-[85vh] max-w-lg overflow-y-auto [overflow-wrap:anywhere]"
            onEscapeKeyDown={(e) => e.stopPropagation()}
            onCloseAutoFocus={(e) => {
              if (focus.current?.isConnected) {
                e.preventDefault();
                focus.current.focus();
              }
            }}
          >
            <DialogHeader>
              <DialogTitle>
                {t(key + "title")} · {plan.title}
              </DialogTitle>
              <DialogDescription>{t(key + "description")}</DialogDescription>
            </DialogHeader>
            {failed ? (
              <p role="alert" className="text-sub text-warn">
                {t(key + "failed")}
              </p>
            ) : !result ? (
              <p role="status">{t("common.loading")}</p>
            ) : (
              <>
                {targets?.length ? (
                  <p className="text-sub font-medium">
                    {t(key + "affected", { shots: targets.join(", ") })}
                  </p>
                ) : null}
                <Difference plan={result.plan} diffs={result.diffs} />
                {pending.change.kind === "withdrawal" && (
                  <WithdrawalEffects plan={result.plan} />
                )}
                <RevisionImpact plan={result.plan} />
                {result.locked && (
                  <p className="text-sub text-warn">
                    {t(key + "locked")} {plan.creativeBrief?.locks?.join(" · ")}
                  </p>
                )}
              </>
            )}
            <DialogFooter>
              <Button
                variant="secondary"
                disabled={busy}
                onClick={() => close()}
              >
                {t("common.cancel")}
              </Button>
              {result && !failed && (
                <Button disabled={busy} onClick={() => void apply()}>
                  {t(key + (result.locked ? "unlock" : "apply"))}
                </Button>
              )}
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
    </>
  );
}
