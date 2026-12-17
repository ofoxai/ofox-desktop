import { useId, useState } from "react";
import { ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { AssistantVideoCreativeBrief } from "@/lib/api/assistant";

const key = "assistant.creativeBrief.";
const fields = ["audience", "change", "claim", "mechanism"] as const;

function sourceNumber(value?: number) {
  return value != null && Number.isSafeInteger(value) && value > 0;
}

function SupportItem({
  item,
}: {
  item: AssistantVideoCreativeBrief["support"][number];
}) {
  const { t } = useTranslation();
  const sources: string[] = [];
  if (item.kind === "observation") {
    if (sourceNumber(item.photo))
      sources.push(t("assistant.videoProduct.photo", { number: item.photo }));
    if (sourceNumber(item.segment))
      sources.push(t(key + "segment", { number: item.segment }));
  }
  const kind =
    item.kind === "observation" && !sources.length ? "missing" : item.kind;
  return (
    <li>
      <div className="flex flex-wrap items-baseline gap-x-2 text-note">
        <span
          className={
            kind === "missing"
              ? "font-medium text-warn"
              : "font-medium text-ink"
          }
        >
          {t(key + kind)}
        </span>
        {sources.map((source) => (
          <span key={source} className="tabular-nums text-brand-ink">
            {source}
          </span>
        ))}
      </div>
      <p className="whitespace-pre-wrap">{item.text}</p>
    </li>
  );
}

export function VideoCreativeBrief({
  brief,
}: {
  brief: AssistantVideoCreativeBrief;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const id = useId();
  const title = t(key + "title");
  return (
    <section className="mb-3 min-w-0 rounded-card border border-line bg-card text-ctl text-ink-2 [overflow-wrap:anywhere]">
      <h3>
        <Button
          type="button"
          variant="ghost"
          className="h-auto w-full justify-start gap-2 px-3 py-2.5"
          aria-label={title}
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen(!open)}
          onKeyDown={(event) => {
            if (open && event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              setOpen(false);
            }
          }}
        >
          <span className="shrink-0 font-medium text-ink">{title}</span>
          {!open && (
            <span className="truncate text-ink-muted">{brief.claim}</span>
          )}
          <ChevronDown
            aria-hidden
            className={
              open
                ? "ml-auto h-3.5 w-3.5 shrink-0 rotate-180"
                : "ml-auto h-3.5 w-3.5 shrink-0"
            }
          />
        </Button>
      </h3>
      <div
        id={id}
        hidden={!open}
        className="space-y-3 px-3 pb-3 leading-relaxed"
      >
        {open && (
          <>
            <dl className="space-y-2">
              {fields.map((field) => (
                <div key={field}>
                  <dt className="text-note text-ink-muted">{t(key + field)}</dt>
                  <dd>{brief[field]}</dd>
                </div>
              ))}
            </dl>
            {!!brief.support.length && (
              <div className="border-t border-line pt-2">
                <h4 className="font-medium text-ink">{t(key + "support")}</h4>
                <ul className="mt-1 space-y-1.5">
                  {brief.support.map((item, index) => (
                    <SupportItem key={index} item={item} />
                  ))}
                </ul>
              </div>
            )}
            {!!brief.locks?.length && (
              <div>
                <h4 className="font-medium text-ink">{t(key + "locks")}</h4>
                <ul className="list-disc pl-4">
                  {brief.locks.map((lock, index) => (
                    <li key={index}>{lock}</li>
                  ))}
                </ul>
              </div>
            )}
            {brief.tradeoff && (
              <div>
                <h4 className="font-medium text-ink">{t(key + "tradeoff")}</h4>
                <p>{brief.tradeoff}</p>
              </div>
            )}
          </>
        )}
      </div>
    </section>
  );
}
