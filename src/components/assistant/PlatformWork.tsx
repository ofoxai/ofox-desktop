import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { PlatformDraft, PlatformView } from "@/lib/api/videoPlatforms";
import { platformKey as key } from "./platformDraft";
import { comparePlans } from "./adaptationCosts";
import { money, usd } from "./videoPricing";
import { videoTimecode } from "./videoTimecode";

export function PlatformWork({
  view,
  draft,
  change,
}: {
  view: PlatformView;
  draft: PlatformDraft;
  change: (values: Partial<PlatformDraft>) => void;
}) {
  const { t } = useTranslation();
  const quote = view.plan.production;
  const offset = (view.plan.chapter?.offsetSeconds ?? 0) * 1000;
  const { variants, total, base } = comparePlans(view, draft);
  const current = variants.find((v) => v.channel === draft.channel)!;
  const cost = (value: bigint | null) =>
    value === null ? t(key + "unknown") : usd(value);
  function toggle(field: "reshoot" | "safe", id: string) {
    const list = draft[field];
    const other = field === "reshoot" ? "safe" : "reshoot";
    change({
      [field]: list.includes(id) ? list.filter((s) => s !== id) : [...list, id],
      [other]: draft[other].filter((s) => s !== id),
    });
  }
  return (
    <div className="space-y-2 border-t border-line pt-3 text-sub">
      <h4 className="font-medium text-ink">{t(key + "work")}</h4>
      <p className="text-note text-ink-muted">{t(key + "timing")}</p>
      {current.segments.some((s) => s.mismatch) && (
        <p className="text-warn">{t(key + "unsafe")}</p>
      )}
      <ol className="divide-y divide-line">
        {current.segments.map((segment, index) => {
          const { id, kind, shared, dub } = segment;
          const number = index + 1;
          const button = segment.mismatch ? "safe" : "reshoot";
          const active = draft[button].includes(id);
          return (
            <li
              key={id}
              className="flex flex-wrap items-center justify-between gap-x-2 gap-y-1 py-2"
            >
              <div>
                <span className="text-note tabular-nums text-ink-muted">
                  {number} · {videoTimecode(offset + segment.start, false)} –{" "}
                  {videoTimecode(offset + segment.end, false)}
                </span>
                <div className="flex flex-wrap gap-x-2">
                  <span className={kind === "new" ? "text-warn" : "text-ink"}>
                    {t(key + kind)}
                  </span>
                  {dub && (
                    <span className="text-warn">
                      {t(key + "dub")}{" "}
                      {segment.sharedVoice &&
                        t(key + "shared", {
                          channel: t(key + "channel." + segment.sharedVoice),
                        })}
                    </span>
                  )}
                  {kind === "new" && (
                    <span>
                      {shared
                        ? t(key + "shared", {
                            channel: t(key + "channel." + shared),
                          })
                        : cost(segment.cost)}
                    </span>
                  )}
                  {segment.revoked && (
                    <span className="text-warn">{t(key + "revoked")}</span>
                  )}
                </div>
              </div>
              <Button
                variant={active ? "primary" : "secondary"}
                size="sm"
                aria-pressed={active}
                aria-label={t(
                  key + (segment.mismatch ? "confirmShot" : "addShot"),
                  { number },
                )}
                onClick={() => toggle(button, id)}
              >
                {t(key + (segment.mismatch ? "confirm" : "add"))}
              </Button>
            </li>
          );
        })}
      </ol>
      {current.extension > 0 && (
        <p className="text-warn">
          {t(key + "extend", { seconds: current.extension })} ·{" "}
          {t(key + "unknown")}
        </p>
      )}
      <div className="rounded-ctl bg-pill p-2">
        <dl className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-2 gap-y-1 tabular-nums [&>dd]:text-right">
          <dt>{t(key + "master")}</dt>
          <dd>{cost(base)}</dd>
          {variants.map((v) => (
            <div className="contents" key={v.channel}>
              <dt
                className={
                  v.channel === draft.channel
                    ? "font-medium text-brand-ink"
                    : ""
                }
              >
                {t(key + "variant", {
                  channel: t(key + "channel." + v.channel),
                })}
              </dt>
              <dd>{v.stale ? t(key + "pendingReview") : cost(v.delta)}</dd>
            </div>
          ))}
          <dt className="font-medium text-ink">{t(key + "total")}</dt>
          <dd className="font-medium text-ink">{cost(total)}</dd>
        </dl>
        {total !== null && quote?.limitUsd && total > money(quote.limitUsd) && (
          <p className="text-warn">{t(key + "over")}</p>
        )}
        <p className="mt-1 text-note text-ink-muted">
          {quote
            ? t(key + "source", {
                when: new Date(quote.quotedAt).toLocaleString(),
              })
            : t(key + "missing")}
        </p>
      </div>
      <p className="text-note text-ink-muted">{t(key + "scopePrice")}</p>
    </div>
  );
}
