import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { VideoBudgetState } from "@/lib/api/videoBudget";
import { cheaperProject, displayUsd, money, usd } from "./videoPricing";

export function Price({
  value,
  exact,
}: {
  value?: string | bigint | null;
  exact?: boolean;
}) {
  if (value == null) return <>—</>;
  const full = typeof value === "bigint" ? usd(value) : "$" + value;
  return <span title={full}>{exact ? full : displayUsd(value)}</span>;
}

const key = "assistant.budget.";

export function VideoEstimate({
  children,
  quote,
  apex,
  disabled,
  onSwitch,
}: {
  children: React.ReactNode;
  quote: VideoBudgetState;
  apex: string | null | undefined;
  disabled: boolean;
  onSwitch: (model: string) => void;
}) {
  const { t } = useTranslation();
  const [compare, setCompare] = useState(false);
  const cheaper = cheaperProject(quote);
  const rated = quote.rows.filter((r) => r.selected?.costUsd != null).length;
  const automatic =
    !quote.customLimit &&
    !quote.priceChange &&
    money(quote.reserveUsd) * 5n === money(quote.firstUsd);
  const incomplete = !quote.complete || quote.planningUsd == null;
  return (
    <div className="space-y-2">
      <dl className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-2 gap-y-1.5 tabular-nums [&>dd]:text-right">
        <dt className="font-medium">
          {t(key + (incomplete ? "subtotal" : "first"))}
        </dt>
        <dd className="text-ui font-semibold">
          <Price value={quote.firstUsd} />
        </dd>
        <dt>
          {t(
            key + (quote.planningUsd == null ? "planningUnknown" : "planning"),
          )}
        </dt>
        <dd>
          <Price value={quote.planningUsd} />
        </dd>
        <dt>
          {t(key + "preview")}
          {quote.previewModel && " · " + quote.previewModel}
        </dt>
        <dd>
          <Price value={quote.previewUsd} />
        </dd>
        <dt>
          {t(
            key + (rated && rated < quote.rows.length ? "knownVideo" : "video"),
          )}
        </dt>
        <dd>
          <Price value={rated ? quote.videoUsd : null} />
        </dd>
        {quote.narration && (
          <>
            <dt>{t(key + "voice")}</dt>
            <dd>
              <Price value={quote.narration.estimateUsd} />
            </dd>
          </>
        )}
        {!quote.filming && (
          <>
            <dt className="text-sub text-ink-muted">
              {t(key + (automatic ? "reserve" : "headroom"))}
            </dt>
            <dd className="text-sub text-ink-muted">
              <Price value={quote.reserveUsd} />
            </dd>
          </>
        )}
      </dl>
      {incomplete && (
        <p className="text-sub text-brand-ink">{t(key + "partial")}</p>
      )}
      <p className="text-note text-ink-muted">
        {apex && <span className="font-medium">{apex} · </span>}
        {t(key + "source", { when: new Date(quote.quotedAt).toLocaleString() })}
      </p>
      {children}
      {cheaper && (
        <aside className="space-y-1 rounded-ctl border border-line bg-pill p-2 text-sub">
          <p className="font-medium">
            {t(key + "saveVideo", { savings: usd(cheaper.savings) })}
          </p>
          <p className="tabular-nums text-ink-2">
            {cheaper.model} · {t(key + "video")} {usd(cheaper.total)}
          </p>
          <Button
            variant="secondary"
            disabled={disabled}
            onClick={() => setCompare(true)}
          >
            {t(key + "compare")}
          </Button>
          <Dialog open={compare} onOpenChange={setCompare}>
            <DialogContent onEscapeKeyDown={(e) => e.stopPropagation()}>
              <DialogHeader>
                <DialogTitle>{t(key + "compare")}</DialogTitle>
                <DialogDescription>
                  {t(key + "compareHint", {
                    total: quote.rows.length,
                    model: cheaper.model,
                    before: "$" + quote.videoUsd,
                    after: usd(cheaper.total),
                  })}
                </DialogDescription>
              </DialogHeader>
              <DialogFooter>
                <Button variant="ghost" onClick={() => setCompare(false)}>
                  {t(key + "cancel")}
                </Button>
                <Button
                  disabled={disabled}
                  onClick={() => {
                    setCompare(false);
                    onSwitch(cheaper.model);
                  }}
                >
                  {t(key + "applyAll")}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </aside>
      )}
    </div>
  );
}
