import type { VideoBudgetState } from "@/lib/api/videoBudget";

// Match rust_decimal's precision. Comparisons and confirmation amounts must
// never use a rounded display label.
export function money(v?: string | null) {
  const [integer, decimal = ""] = (v ?? "0").split(".");
  return BigInt(integer + decimal.padEnd(28, "0"));
}
export function usd(v: bigint) {
  const raw = (v < 0n ? -v : v).toString().padStart(29, "0");
  const tail = raw.slice(-28).replace(/0+$/, "");
  return (v < 0n ? "−$" : "$") + raw.slice(0, -28) + (tail ? "." + tail : "");
}

export function displayUsd(value: string | bigint) {
  const amount = typeof value === "bigint" ? value : money(value);
  const magnitude = amount < 0n ? -amount : amount;
  // Keep sub-cent prices and short fractions exact. The remaining balance
  // may be negative, so round the magnitude before restoring the sign.
  const dollar = 10n ** 28n;
  if (magnitude < dollar / 100n || magnitude % (dollar / 10000n) === 0n)
    return usd(amount);
  const unit = dollar / (magnitude < dollar ? 10000n : 100n);
  const rounded = ((magnitude + unit / 2n) / unit) * unit;
  return "≈" + usd(amount < 0n ? -rounded : rounded);
}

export function perSecond(cost: string | null, duration?: number) {
  if (cost == null || !duration || !Number.isSafeInteger(duration)) return;
  const total = money(cost);
  const seconds = BigInt(duration);
  if (total % seconds === 0n) return usd(total / seconds);
}

// Compare only quotes that cover the whole project with the same settings.
// Never count a missing price as zero or mix resolution tiers.
export function cheaperProject(q: VideoBudgetState) {
  if (
    !q.complete ||
    q.filming ||
    q.rows.some((row) => row.localMotion) ||
    q.rows.length < 2 ||
    q.videoUsd == null ||
    (q.review && !["ready", "declined"].includes(q.review.state))
  )
    return;
  let best: { model: string; total: bigint; savings: bigint } | undefined;
  const current = money(q.videoUsd);
  for (const { model } of q.rows[0].options) {
    let total = 0n;
    const matches = q.rows.every(({ selected, options }) => {
      if (selected?.costUsd == null) return false;
      const option = options.find((o) => o.model === model);
      if (
        option?.costUsd == null ||
        option.resolution !== selected.resolution ||
        option.aspectRatio !== selected.aspectRatio ||
        option.generateAudio !== selected.generateAudio
      )
        return false;
      total += money(option.costUsd);
      return true;
    });
    if (matches && total < (best?.total ?? current)) {
      best = { model, total, savings: current - total };
    }
  }
  return best;
}
