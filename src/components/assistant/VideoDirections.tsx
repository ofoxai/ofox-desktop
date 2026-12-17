import { useId, useState } from "react";
import { ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { AssistantVideoDirection } from "@/lib/api/assistant";

export function VideoDirections({
  direction,
}: {
  direction: AssistantVideoDirection;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const id = useId();
  const recommended = direction.concepts?.[direction.recommended];
  if (!recommended || direction.concepts.length !== 3) return null;
  return (
    <section className="mb-3 min-w-0 rounded-card border border-line bg-card p-3 text-ctl [overflow-wrap:anywhere]">
      <h3 className="font-semibold text-brand-ink">
        {t("assistant.directions.pick", {
          number: direction.recommended + 1,
          title: recommended.title,
        })}
      </h3>
      <p className="mt-1 text-ink-2">{direction.reason}</p>
      <Button
        variant="ghost"
        className="mt-1 max-w-full"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        {t("assistant.directions.compare")}
        <ChevronDown
          aria-hidden
          className={open ? "h-3.5 w-3.5 rotate-180" : "h-3.5 w-3.5"}
        />
      </Button>
      <div id={id} hidden={!open}>
        {open && (
          <>
            <ol className="list-decimal space-y-2 pl-5 text-ink-2">
              {direction.concepts.map((concept, index) => (
                <li key={concept.title}>
                  <h4
                    className={
                      index === direction.recommended
                        ? "font-medium text-brand-ink"
                        : "font-medium text-ink"
                    }
                  >
                    {concept.title}
                  </h4>
                  <p>{concept.premise}</p>
                  {concept.mechanism && (
                    <p>
                      <span className="mr-2 text-note text-ink-muted">
                        {t("assistant.creativeBrief.mechanism")}
                      </span>
                      <span>{concept.mechanism}</span>
                    </p>
                  )}
                  <p>
                    <span className="mr-2 text-note text-ink-muted">
                      {t("assistant.directions.element")}
                    </span>
                    <span>{concept.element}</span>
                  </p>
                </li>
              ))}
            </ol>
            <p className="mt-2 text-note text-ink-muted">
              {t("assistant.directions.mix")}
            </p>
          </>
        )}
      </div>
    </section>
  );
}
