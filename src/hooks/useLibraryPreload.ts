import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { scheduleIdle } from "@/lib/scheduleIdle";
import { settingsQueryOptions } from "@/lib/query/queries";
import {
  libraryListOptions,
  librarySummaryOptions,
} from "@/lib/query/libraryQueries";

/** Warm the Library's first tab without mounting its editors or other tabs. */
export function useLibraryPreload(active: boolean) {
  const client = useQueryClient();
  useEffect(() => {
    if (!active) return;
    let disposed = false;
    const cancel = scheduleIdle(() => {
      // Keep the first screen available even when its first visit is later
      // than React Query's default five-minute inactive-cache lifetime.
      void client.prefetchQuery({ ...librarySummaryOptions, gcTime: Infinity });
      void client
        .fetchQuery({ ...settingsQueryOptions, retry: false })
        .then((settings) => {
          if (!disposed && settings !== undefined)
            return client.prefetchQuery({
              ...libraryListOptions("instructions", settings),
              gcTime: Infinity,
            });
        })
        .catch(() => undefined);
    });
    return () => {
      disposed = true;
      cancel();
    };
  }, [active, client]);
}
