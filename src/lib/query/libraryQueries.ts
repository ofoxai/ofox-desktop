import { queryOptions } from "@tanstack/react-query";
import { libraryApi, type LibraryKind } from "@/lib/api/library";
import type { Settings } from "@/types";

const LOCAL_LIBRARY_QUERY = {
  retry: false,
  staleTime: 30_000,
  refetchOnWindowFocus: false,
  networkMode: "always",
} as const;

export const librarySummaryOptions = queryOptions({
  ...LOCAL_LIBRARY_QUERY,
  queryKey: ["library", "summary"] as const,
  queryFn: () => libraryApi.summary(),
});

export function libraryListOptions(kind: LibraryKind, settings?: Settings) {
  const directories = [
    settings?.claudeConfigDir,
    settings?.codexConfigDir,
    settings?.geminiConfigDir,
    settings?.opencodeConfigDir,
    settings?.hermesConfigDir,
  ];
  if (kind !== "instructions") directories.push(settings?.openclawConfigDir);
  return queryOptions({
    ...LOCAL_LIBRARY_QUERY,
    queryKey: ["library", kind, JSON.stringify(directories)] as const,
    queryFn: () => libraryApi.list(kind),
  });
}
