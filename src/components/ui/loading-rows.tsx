import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";

/** A first read fills the list as soon as data arrives. */
export function LoadingRows({
  label,
  className,
}: {
  label: string;
  className?: string;
}) {
  return (
    <div
      role="status"
      aria-label={label}
      className={cn("space-y-2", className)}
    >
      <span className="sr-only">{label}</span>
      {[0, 1, 2].map((row) => (
        <div
          key={row}
          aria-hidden
          className="space-y-2 rounded-list border border-line bg-card px-4 py-3"
        >
          <Skeleton className="h-3 w-1/3 max-w-52" />
          <Skeleton className="h-2.5 w-1/5 max-w-28" />
        </div>
      ))}
    </div>
  );
}
