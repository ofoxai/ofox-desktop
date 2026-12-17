import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown } from "lucide-react";
import { projectUpdated } from "@/lib/api/videoRevision";
import { PlatformWork } from "./PlatformWork";
import { copyText } from "@/lib/clipboard";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { ProjectScope } from "@/lib/api/videoBudget";
import {
  channels,
  deliverables,
  videoPlatforms,
  type Channel,
  type PlatformDraft,
  type PlatformView,
} from "@/lib/api/videoPlatforms";
import {
  changedShots,
  containsWithdrawn,
  needsReview,
  newAdaptation,
  original,
  platformKey as key,
  validDraft,
} from "./platformDraft";

function Constraint({
  value,
  choices,
  custom,
  label,
  change,
}: {
  value: string;
  choices: [string, string][];
  custom: string;
  label: string;
  change: (value: string) => void;
}) {
  const { t } = useTranslation();
  const selected = choices.find(([id]) => id === value)?.[0] ?? "custom";
  return (
    <div className="space-y-1">
      <span className="text-note text-ink-muted">{label}</span>
      <Select
        value={selected}
        onValueChange={(next) => change(next === "custom" ? "" : next)}
      >
        <SelectTrigger aria-label={label} className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {choices.map(([id, name]) => (
            <SelectItem key={id} value={id}>
              {name}
            </SelectItem>
          ))}
          <SelectItem value="custom">{t(key + "custom")}</SelectItem>
        </SelectContent>
      </Select>
      {selected === "custom" && (
        <Input
          autoFocus
          aria-label={custom}
          placeholder={custom}
          maxLength={64}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
      )}
    </div>
  );
}

function Editor({
  view,
  draft,
  change,
  save,
  pending,
  stale,
}: {
  stale: boolean;
  view: PlatformView;
  draft: PlatformDraft;
  change: (draft: PlatformDraft) => void;
  save: () => void;
  pending: boolean;
}) {
  const { t } = useTranslation();
  const plan = view.plan;
  const master = original(plan);
  const [copied, status] = useState<{ draft: PlatformDraft; ok: boolean }>();
  const saved = plan.platforms?.find((v) => v.draft.channel === draft.channel);
  const changed = changedShots(view.basis, saved?.basis);
  const patch = (values: Partial<PlatformDraft>) =>
    change({ ...draft, ...values });
  const valid = validDraft(draft);
  const unsafe = [...deliverables, "language" as const].some((f) =>
    containsWithdrawn(plan, draft[f]),
  );
  const review = needsReview(view, draft);
  const origin = t(key + "origin");
  const ratio = draft.ratio.split(":").map(Number);
  const locked = plan.creativeBrief?.locks;
  const reused =
    draft.ratio === "source" &&
    draft.seconds === master.seconds &&
    draft.language === "source" &&
    draft.hook === master.hook &&
    draft.ending === master.ending &&
    draft.speech === master.speech &&
    draft.subtitle === master.subtitle &&
    !draft.reshoot.length;
  const lang = ["en", "zh", "ja"].includes(draft.language)
    ? t(key + "languageChoices." + draft.language)
    : draft.language;
  async function copy() {
    const data = {
      outlet: t(key + "channel." + draft.channel),
      language: draft.language === "source" ? origin : lang,
      seconds: draft.seconds,
      ratio: draft.ratio === "source" ? origin : draft.ratio,
      style: t(key + (reused ? "retained" : "profile." + draft.channel)),
      source: plan.creativeBrief,
      cues: plan.script?.rows,
      writing: Object.fromEntries(
        deliverables.map((field) => [field, draft[field]]),
      ),
    };
    try {
      await copyText(
        t(key + "prompt") +
          "\n" +
          JSON.stringify(data).replaceAll("`", "\\u0060"),
      );
      status({ draft, ok: true });
    } catch {
      status({ draft, ok: false });
    }
  }
  return (
    <div className="space-y-3">
      <div className="space-y-1 rounded-ctl bg-pill p-2">
        <h4 className="font-medium">{t(key + "claim")}</h4>
        <p>{plan.creativeBrief?.claim}</p>
        {locked?.map((word) => (
          <p key={word} className="text-note">
            {word}
          </p>
        ))}
      </div>
      {!!changed.length && (
        <p role="status" className="text-warn">
          {t(key + "changed", { shots: changed.join(", ") })}
        </p>
      )}
      {review && !!plan.withdrawn?.length && (
        <p role="status" className="text-warn">
          {t(key + "withdrawn")}
        </p>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-note">
          {t(key + "base", { seconds: master.seconds })}
        </span>
        <Button variant="secondary" size="sm" onClick={() => patch(master)}>
          {t(key + "preserve")}
        </Button>
      </div>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(116px,100%),1fr))] gap-2">
        <Constraint
          value={draft.language}
          choices={[
            ["source", origin],
            ["zh", t(key + "languageChoices.zh")],
            ["en", t(key + "languageChoices.en")],
            ["ja", t(key + "languageChoices.ja")],
          ]}
          label={t(key + "language")}
          custom={t(key + "customLanguage")}
          change={(language) => patch({ language })}
        />
        <Constraint
          value={draft.ratio}
          choices={[
            ["source", origin],
            ["9:16", "9:16"],
            ["16:9", "16:9"],
            ["1:1", "1:1"],
            ["4:5", "4:5"],
          ]}
          label={t(key + "ratio")}
          custom={t(key + "customRatio")}
          change={(ratio) => patch({ ratio, safe: [] })}
        />
        <label className="space-y-1 text-note text-ink-muted">
          {t(key + "duration")}
          <Input
            className="text-ink"
            type="number"
            min={1}
            max={86400}
            value={draft.seconds || ""}
            onChange={(e) => patch({ seconds: Number(e.target.value) })}
          />
        </label>
      </div>
      {!valid && (
        <p role="alert" className="text-warn">
          {t(key + "invalid")}
        </p>
      )}
      <div className="space-y-1 text-sub">
        <h4 className="font-medium">{t(key + "style")}</h4>
        <p>{t(key + (reused ? "retained" : "profile." + draft.channel))}</p>
        <p>
          {t(
            key +
              (draft.ratio === "source"
                ? "check"
                : ratio[0] < ratio[1]
                  ? "safeVertical"
                  : "safeWide"),
          )}
        </p>
        {draft.language !== "source" && (
          <p className="text-warn">{t(key + "localize", { language: lang })}</p>
        )}
      </div>
      <p className="text-note text-ink-muted">{t(key + "scope")}</p>
      {deliverables.map((field) => {
        const alert = containsWithdrawn(plan, draft[field]);
        const title = t(key + field);
        return (
          <label key={field} className="block space-y-1">
            <span>{title}</span>
            <Textarea
              aria-label={title}
              maxLength={
                field === "subtitle" || field === "speech" ? 12000 : 1200
              }
              rows={field === "tags" ? 1 : 2}
              className="min-h-0 resize-y"
              value={draft[field]}
              onChange={(e) => patch({ [field]: e.target.value })}
            />
            {alert && <span className="text-warn">{t(key + "revoked")}</span>}
          </label>
        );
      })}
      {valid && !stale && (
        <PlatformWork draft={draft} view={view} change={patch} />
      )}
      <div className="flex flex-wrap gap-2">
        <Button disabled={!valid || unsafe || pending || stale} onClick={save}>
          {t(key + (review ? "reviewSave" : "save"))}
        </Button>
        <Button
          variant="secondary"
          disabled={!valid || unsafe || pending || stale || review}
          onClick={() => void copy()}
        >
          {t(key + "copy")}
        </Button>
      </div>
      {copied?.draft === draft && (
        <p role="status" className="text-note">
          {t(key + (copied.ok ? "copied" : "copyFailed"))}
        </p>
      )}
    </div>
  );
}

export function VideoPlatforms({
  scope,
  observedQuote,
}: {
  scope: ProjectScope;
  observedQuote: string;
}) {
  const { t, i18n } = useTranslation();
  const id = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<PlatformView>();
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const [selected, select] = useState<Channel>();
  const [drafts, setDrafts] = useState<Partial<Record<Channel, PlatformDraft>>>(
    {},
  );
  const flight = useRef<symbol>();
  const title = t(key + "panel");
  const current = selected ? drafts[selected] : undefined;
  useEffect(
    () => () => {
      flight.current = undefined;
    },
    [],
  );
  const lastQuote = useRef(observedQuote);
  useEffect(() => {
    if (pending || lastQuote.current === observedQuote) return;
    lastQuote.current = observedQuote;
    if (view && view.plan.production?.version !== observedQuote)
      void run({ action: "inspect" }, true);
  }, [observedQuote, pending, view]);
  async function run(
    change: Parameters<typeof videoPlatforms>[1],
    refresh = false,
  ) {
    if (flight.current) return;
    const token = Symbol();
    flight.current = token;
    setPending(true);
    setFailed(false);
    try {
      const snapshot = await videoPlatforms(scope, change);
      if (flight.current !== token) return;
      if (!snapshot.plan.creativeBrief || !snapshot.plan.script)
        throw new Error();
      // A saved quote changes the host version even when the master's
      // writing is unchanged. Rebase only unambiguous price-only changes.
      if (refresh && view) {
        const revisions = (v: PlatformView) =>
          v.plan.platforms?.map((p) => p.revision).join("/") ?? "";
        if (
          changedShots(snapshot.basis, view.basis).length ||
          revisions(snapshot) !== revisions(view)
        )
          throw new Error();
      }
      setView(snapshot);
      if (change.action === "save") {
        setDrafts((prev) => ({ ...prev, [change.draft.channel]: undefined }));
        window.dispatchEvent(
          new CustomEvent(projectUpdated, { detail: scope }),
        );
      } else if (!refresh) {
        setDrafts({});
        select(undefined);
      }
    } catch {
      if (flight.current === token) setFailed(true);
    } finally {
      if (flight.current === token) {
        flight.current = undefined;
        setPending(false);
      }
    }
  }
  const saved = view?.plan.platforms?.find((v) => v.draft.channel === selected);
  const active = current ?? saved?.draft;
  function choose(channel: Channel) {
    if (!view) return;
    select(channel);
    if (drafts[channel]) return;
    const saved = view.plan.platforms?.find((v) => v.draft.channel === channel);
    if (!saved)
      setDrafts((prev) => ({
        ...prev,
        [channel]: newAdaptation(view.plan, channel, i18n),
      }));
    else if (changedShots(view.basis, saved.basis).length)
      setDrafts((prev) => ({
        ...prev,
        [channel]: {
          ...saved.draft,
          safe: [],
          reshoot: saved.draft.reshoot.filter((id) =>
            view.plan.shots.some((shot) => shot.id === id),
          ),
        },
      }));
  }
  return (
    <section
      className="my-3 min-w-0 rounded-card border border-line bg-card text-ctl text-ink-2 [overflow-wrap:anywhere]"
      aria-label={title}
      onKeyDown={(event) => {
        if (event.key === "Escape" && open) {
          event.stopPropagation();
          event.preventDefault();
          setOpen(false);
          toggle.current?.focus();
        }
      }}
    >
      <h3>
        <Button
          ref={toggle}
          variant="ghost"
          className="h-auto w-full justify-between gap-2 p-3"
          aria-expanded={open}
          aria-controls={id}
          onClick={() => {
            setOpen(!open);
            if (!open && !view) void run({ action: "inspect" });
          }}
        >
          {title}
          <ChevronDown
            className={open ? "h-4 w-4 rotate-180" : "h-4 w-4"}
            aria-hidden
          />
        </Button>
      </h3>
      <div
        hidden={!open}
        id={id}
        className="space-y-3 px-3 pb-3 leading-relaxed"
      >
        {pending && <p role="status">{t(key + "loading")}</p>}
        {failed && (
          <div role="alert">
            <p className="text-warn">{t(key + "failed")}</p>
            <Button
              variant="secondary"
              onClick={() => void run({ action: "inspect" })}
            >
              {t(key + "reload")}
            </Button>
          </div>
        )}
        {view && (
          <>
            <p className="text-note text-ink-muted">{t(key + "intro")}</p>
            <div className="flex flex-wrap gap-1.5">
              {channels.map((channel) => {
                const name = t(key + "channel." + channel);
                const saved = view.plan.platforms?.some(
                  (v) => v.draft.channel === channel,
                );
                return (
                  <Button
                    size="sm"
                    variant={selected === channel ? "primary" : "secondary"}
                    key={channel}
                    disabled={pending}
                    aria-pressed={selected === channel}
                    aria-label={name}
                    onClick={() => choose(channel)}
                  >
                    {name}
                    {drafts[channel] ? " *" : saved ? " ✓" : ""}
                  </Button>
                );
              })}
            </div>
            {active && selected && (
              <>
                <p role="status" className="text-note text-ink-muted">
                  {t(key + "channel." + selected)} ·{" "}
                  {t(key + (current ? "unsaved" : "saved"))}
                </p>
                <Editor
                  view={view}
                  draft={active}
                  pending={pending}
                  stale={failed || pending}
                  change={(next) => {
                    if (!pending)
                      setDrafts((prev) => ({ ...prev, [selected]: next }));
                  }}
                  save={() =>
                    void run({
                      action: "save",
                      version: view.version,
                      draft: active,
                    })
                  }
                />
              </>
            )}
          </>
        )}
      </div>
    </section>
  );
}
