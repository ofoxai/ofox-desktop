import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import { Input } from "@/components/ui/input";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { assistantMediaUrl } from "@/lib/api/assistant";
import type { Narration, ProjectScope } from "@/lib/api/videoBudget";
import type { ProductionProps } from "./VideoPreview";

const k = "assistant.videoNarration.";
export function NarrationSummary({
  value,
  scope,
}: {
  value: Narration;
  scope: ProjectScope;
}) {
  const { t } = useTranslation();
  const { script, status } = value;
  return (
    <div className="space-y-1 rounded-ctl bg-pill p-2 text-sub [overflow-wrap:anywhere]">
      <p className="font-medium">
        {t(k + "estimate", { usd: value.estimateUsd })}
      </p>
      <p>{script.text}</p>
      <p className="text-note text-ink-muted">
        {script.model} · {script.voice} · {script.language} · {script.offsetMs}{" "}
        ms
      </p>
      {status === "planned" && (
        <p className="text-note text-ink-muted">{t(k + "when")}</p>
      )}
      {status !== "planned" && <p role="status">{t(k + status)}</p>}
      {value.outputId && (
        <audio
          aria-label={t(k + "listen")}
          className="w-full"
          controls
          preload="none"
          src={assistantMediaUrl(
            scope.sessionId,
            value.outputId,
            scope.expectedOwner,
            scope.expectedGeneration,
          )}
        />
      )}
    </div>
  );
}

export function VideoNarration({
  scope,
  plan,
  quote,
  disabled,
  run,
}: ProductionProps) {
  const { t, i18n } = useTranslation();
  const { narrators = [], narration, version } = quote;
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [voice, setVoice] = useState("");
  const [model, setModel] = useState("");
  const [language, setLanguage] = useState("");
  const [offset, setOffset] = useState("");
  const duration = plan.shots.reduce(
    (total, s) => total + s.duration * 1000,
    0,
  );
  if (quote.filming || (!narration && !narrators.length)) return null;
  const editable =
    !disabled &&
    (!quote.review || ["declined", "ready"].includes(quote.review.state));
  const valid =
    editable &&
    text.trim() !== "" &&
    /^[a-zA-Z0-9]{20}$/.test(voice) &&
    /^\d+$/.test(offset) &&
    Number(offset) < duration &&
    narrators.some((o) => o.model === model);
  const toggle = (next: boolean) => {
    if (next) {
      const existing = narration?.script;
      const selected =
        narrators.find((n) => n.model === existing?.model) ?? narrators[0];
      setModel(selected.model);
      setVoice(
        selected.model === existing?.model ? existing.voice : selected.voice,
      );
      setLanguage(
        existing?.language ??
          (i18n.language.startsWith("zh")
            ? "zh"
            : i18n.language.startsWith("ja")
              ? "ja"
              : "en"),
      );
      setText(existing?.text ?? "");
      setOffset(String(existing?.offsetMs ?? 0));
    }
    setOpen(next);
  };
  return (
    <section className="space-y-2">
      {narration && <NarrationSummary value={narration} scope={scope} />}
      <div className="flex flex-wrap gap-1">
        <Dialog open={open} onOpenChange={toggle}>
          <DialogTrigger asChild>
            <Button
              variant="secondary"
              disabled={!editable || !narrators.length}
            >
              {t(k + (narration ? "edit" : "add"))}
            </Button>
          </DialogTrigger>
          <DialogContent
            className="max-w-lg [overflow-wrap:anywhere]"
            onEscapeKeyDown={(e) => e.stopPropagation()}
          >
            <DialogHeader>
              <DialogTitle>{t(k + "edit")}</DialogTitle>
              <DialogDescription>{t(k + "when")}</DialogDescription>
            </DialogHeader>
            <div className="min-h-0 space-y-3 overflow-y-auto px-5 py-3 text-ctl">
              <label className="block">
                {t(k + "script")}
                <textarea
                  rows={3}
                  className="mt-1 w-full resize-y rounded-ctl border border-line bg-card p-2 focus-visible:outline-brand"
                  maxLength={4000}
                  value={text}
                  onChange={(e) => setText(e.target.value)}
                />
              </label>
              <p>{t(k + "model")}</p>
              <MenuSelect
                triggerClassName="w-full"
                aria-label={t(k + "model")}
                options={narrators.map((n) => ({
                  label: n.model,
                  value: n.model,
                }))}
                value={model}
                onChange={(id) => {
                  setModel(id);
                  setVoice(narrators.find((n) => n.model === id)?.voice ?? "");
                }}
              />
              <label className="block">
                {t(k + "voice")}
                <Input
                  value={voice}
                  maxLength={20}
                  onChange={(e) => setVoice(e.target.value)}
                />
              </label>
              <MenuSelect
                aria-label={t(k + "language")}
                triggerClassName="w-full"
                options={[
                  { value: "zh", label: "中文" },
                  { value: "en", label: "English" },
                  { value: "ja", label: "日本語" },
                ]}
                value={language}
                onChange={setLanguage}
              />
              <label className="block">
                {t(k + "offset")}
                <Input
                  type="number"
                  min={0}
                  max={duration - 1}
                  value={offset}
                  onChange={(e) => setOffset(e.target.value)}
                />
              </label>
            </div>
            <DialogFooter>
              <Button variant="ghost" onClick={() => setOpen(false)}>
                {t("common.cancel")}
              </Button>
              <Button
                disabled={!valid}
                onClick={() => {
                  if (valid) {
                    toggle(false);
                    void run({
                      action: "narrate",
                      version,
                      script: {
                        model,
                        voice,
                        text: text.trim(),
                        offsetMs: Number(offset),
                        language,
                      },
                    });
                  }
                }}
              >
                {t(k + "quote")}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
        {narration && (
          <Button
            disabled={!editable}
            variant="ghost"
            onClick={() =>
              void run({ action: "narrate", version, script: null })
            }
          >
            {t(k + "remove")}
          </Button>
        )}
      </div>
    </section>
  );
}
