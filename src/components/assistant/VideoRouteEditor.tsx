import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { LocalMotion } from "@/lib/api/videoBudget";

const key = "assistant.videoRoute.";

export function usesZoom(kind: LocalMotion["kind"]) {
  return kind === "push" || kind === "pull";
}

export function defaultLocalMotion(kind: LocalMotion["kind"]): LocalMotion {
  return { kind, zoom: usesZoom(kind) ? 125 : 100, x: 50, y: 50 };
}

export function VideoRouteEditor({
  motion,
  onChange,
  disabled,
  repair = false,
}: {
  motion: LocalMotion;
  onChange: (motion: LocalMotion) => void;
  disabled: boolean;
  repair?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className="min-w-0 space-y-2">
      <div className="flex flex-wrap gap-1">
        {(["still", "push", "pull", "ambient"] as const).map((kind) => (
          <Button
            key={kind}
            type="button"
            size="sm"
            variant={motion.kind === kind ? "secondary" : "ghost"}
            aria-pressed={motion.kind === kind}
            disabled={disabled}
            onClick={() =>
              onChange(
                usesZoom(kind) && usesZoom(motion.kind)
                  ? { ...motion, kind }
                  : defaultLocalMotion(kind),
              )
            }
          >
            {t(key + kind)}
          </Button>
        ))}
      </div>
      {motion.kind === "ambient" && (
        <p className="text-note text-ink-muted">{t(key + "ambientDetail")}</p>
      )}
      {usesZoom(motion.kind) && (
        <>
          {(["zoom", "x", "y"] as const).map((field) => (
            <label
              key={field}
              className="flex flex-wrap items-center gap-2 text-sub"
            >
              <span>{t(key + field)}</span>
              <input
                type="range"
                className="min-w-16 flex-1 accent-brand"
                aria-label={t(key + field)}
                min={field === "zoom" ? 101 : 0}
                max={field === "zoom" ? 300 : 100}
                disabled={disabled}
                value={motion[field]}
                aria-valuetext={motion[field] + "%"}
                onChange={(e) =>
                  onChange({
                    ...motion,
                    [field]: e.currentTarget.valueAsNumber,
                  })
                }
              />
              <span className="w-10 text-right tabular-nums">
                {motion[field]}%
              </span>
            </label>
          ))}
        </>
      )}
      {repair ? (
        <p className="text-note text-brand-ink">
          {t("assistant.photoRepair.checkCuts")}
        </p>
      ) : (
        usesZoom(motion.kind) && (
          <p className="text-note text-ink-muted">{t(key + "continuity")}</p>
        )
      )}
    </div>
  );
}
