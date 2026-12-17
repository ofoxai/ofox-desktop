import { useId, useRef, useState } from "react";
import { ChevronDown, Palette } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { AssistantVideoProject } from "@/lib/api/assistant";

const key = "assistant.visualDirection.";
const styles = [
  "anime",
  "donghua",
  "liveAction",
  "animation3d",
  "cinematic",
  "watercolor",
];
const skills = [
  "characterDesign",
  "portrait",
  "acting",
  "identity",
  "lighting",
  "lipSync",
  "camera",
  "productFidelity",
];

function known(values: string[], allowed: string[]) {
  return Array.isArray(values)
    ? [...new Set(values.filter((value) => allowed.includes(value)))]
    : [];
}

// Keep both the overview and individual shot cards on the same safe subset
// when restoring an older draft or refreshing a withdrawal.
export function visibleDirection(plan: AssistantVideoProject) {
  const visual = plan.visualDirection;
  if (!visual) return;
  const activeStyles = known(visual.styles, styles);
  const activeSkills = known(visual.skills, skills);
  if (!activeStyles.length && !activeSkills.length) return;
  const withdrawn = plan.withdrawn
    ?.map((term) => term.trim().toLowerCase())
    .filter(Boolean);
  const visible = (text?: string) =>
    typeof text === "string" &&
    text.trim() &&
    !withdrawn?.some((term) => text.toLowerCase().includes(term));
  const roles = Array.isArray(visual.characters) ? visual.characters : [];
  const characters = roles.flatMap((role) => {
    if (
      !visible(role?.name) ||
      !visible(role.appearance) ||
      !Array.isArray(role.shots)
    )
      return [];
    const shots = [
      ...new Set(
        role.shots.filter(
          (n) => Number.isInteger(n) && n >= 1 && n <= plan.shots.length,
        ),
      ),
    ].sort((a, b) => a - b);
    return shots.length ? [{ ...role, shots }] : [];
  });
  return {
    styles: activeStyles,
    skills: activeSkills,
    look: visible(visual.look) ? visual.look : undefined,
    characters,
  };
}

export function VideoVisualDirection({
  direction,
  shotTarget,
}: {
  direction: NonNullable<ReturnType<typeof visibleDirection>>;
  shotTarget: (number: number) => { id: string; "aria-label": string };
}) {
  const { t } = useTranslation();
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { styles, skills, look, characters } = direction;
  const style = styles.map((s) => t(key + "styles." + s)).join(" · ");
  const skill = skills.map((s) => t(key + "skills." + s)).join(" · ");
  return (
    <section
      className="mb-3 min-w-0 rounded-card border border-line bg-card text-ctl"
      onKeyDown={(e) => {
        if (!open || e.key !== "Escape") return;
        e.stopPropagation();
        e.preventDefault();
        setOpen(false);
        trigger.current?.focus();
      }}
    >
      <h3>
        <Button
          type="button"
          variant="ghost"
          ref={trigger}
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen(!open)}
          className="h-auto w-full justify-start px-3 py-2.5 text-left"
        >
          <Palette
            aria-hidden
            className="h-3.5 w-3.5 shrink-0 text-brand-ink"
          />
          <span className="font-medium text-ink">{t(key + "title")}</span>
          <span className="min-w-0 flex-1 truncate text-note text-ink-muted">
            {style || skill}
          </span>
          <ChevronDown
            aria-hidden
            className={
              open ? "h-3.5 w-3.5 shrink-0 rotate-180" : "h-3.5 w-3.5 shrink-0"
            }
          />
        </Button>
      </h3>
      <div id={id} hidden={!open}>
        {open && (
          <div className="space-y-2 border-t border-line px-3 py-2.5 leading-relaxed text-ink-2">
            <p className="text-note text-ink-muted">{t(key + "hint")}</p>
            {[
              ["style", style],
              ["skill", skill],
              ["look", look],
            ].map(
              ([field, value]) =>
                value && (
                  <p key={field}>
                    <span className="mr-2 text-note text-ink-muted">
                      {t(key + field)}
                    </span>
                    {value}
                  </p>
                ),
            )}
            {!!characters.length && (
              <div className="divide-y divide-line border-t border-line">
                {characters.map(({ name, appearance, shots }, i) => (
                  <div key={i} className="py-1.5 last:pb-0">
                    <p>
                      <span className="mr-2 font-medium text-ink">{name}</span>
                      <span>{appearance}</span>
                    </p>
                    <div className="mt-1 flex max-h-24 flex-wrap gap-1 overflow-y-auto">
                      {shots.map((number) => {
                        const shot = shotTarget(number);
                        return (
                          <Button
                            key={number}
                            type="button"
                            variant="ghost"
                            size="sm"
                            className="text-note text-brand-ink"
                            aria-controls={shot.id}
                            aria-label={name + " · " + shot["aria-label"]}
                            onClick={() =>
                              document.getElementById(shot.id)?.focus()
                            }
                          >
                            {shot["aria-label"]}
                          </Button>
                        );
                      })}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
