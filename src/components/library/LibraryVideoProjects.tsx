import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUpRight, Clapperboard } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useShell } from "@/components/shell/ShellContext";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { LoadingRows } from "@/components/ui/loading-rows";
import { useOfoxAccount } from "@/hooks/useOfoxAccount";
import { useOfoxApex } from "@/hooks/useOfoxApex";
import { assistantApi, type VideoProjectLibrary } from "@/lib/api/assistant";

interface Props {
  registerRefresh: (
    kind: "projects",
    refresh: () => Promise<void>,
  ) => () => void;
}

/** Unlike tools and skills these are private conversation references. Keep
 * them out of the shared library query cache, even when the page is hidden. */
export function LibraryVideoProjects({ registerRefresh }: Props) {
  const { t } = useTranslation();
  const { user } = useOfoxAccount();
  const { apex, isLoading } = useOfoxApex();
  const boundary = JSON.stringify([
    user?.id,
    user?.email,
    user?.balance?.organization_id,
    user?.org_id,
    apex,
  ]);
  return isLoading ? (
    <LoadingRows label={t("pages.library.loading")} />
  ) : (
    <Projects key={boundary} apex={apex} registerRefresh={registerRefresh} />
  );
}

function Projects({ apex, registerRefresh }: Props & { apex: string }) {
  const { t, i18n } = useTranslation();
  const shell = useShell();
  const [list, setList] = useState<VideoProjectLibrary>();
  const [search, setSearch] = useState("");
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const sequence = useRef(0);
  const refresh = useCallback(async () => {
    const current = ++sequence.current;
    setList(undefined);
    setFailed(false);
    try {
      const value = await assistantApi.listVideoProjects();
      if (current !== sequence.current) return;
      if (value.apex !== apex) setFailed(true);
      else setList(value);
    } catch {
      if (current === sequence.current) setFailed(true);
    }
  }, [apex]);
  useEffect(() => {
    let disposed = false;
    let remove: (() => void) | undefined;
    let unregister: (() => void) | undefined;
    let expired = false;
    const stop = () => {
      sequence.current++;
      setList(undefined);
      setSearch("");
      unregister?.();
      unregister = undefined;
    };
    const start = () => {
      unregister = registerRefresh("projects", refresh);
      void refresh();
    };
    void assistantApi
      .onAuthChange((state) => {
        if (disposed) return;
        stop();
        expired = state === "expired";
        if (expired) setFailed(true);
        else if (remove) start();
      })
      .then((off) => {
        if (disposed) return off();
        remove = off;
        if (!expired) start();
      })
      .catch(() => {
        if (!disposed) setFailed(true);
      });
    return () => {
      disposed = true;
      sequence.current++;
      unregister?.();
      remove?.();
    };
  }, [refresh, registerRefresh, attempt]);
  if (failed)
    return (
      <div
        role="alert"
        className="flex flex-wrap items-center gap-3 text-ctl text-ink-muted"
      >
        {t("library.projects.failed")}
        <Button
          variant="secondary"
          onClick={() => {
            setFailed(false);
            setAttempt((n) => n + 1);
          }}
        >
          {t("library.projects.retry")}
        </Button>
      </div>
    );
  if (!list) return <LoadingRows label={t("pages.library.loading")} />;
  const query = search.trim().toLowerCase();
  const rows = list.projects.filter(({ title }) =>
    title.toLowerCase().includes(query),
  );
  return (
    <div className="space-y-3">
      {list.unreadable > 0 && (
        <p role="alert" className="text-ctl text-warn">
          {t("library.projects.partial", { total: list.unreadable })}
        </p>
      )}
      {list.projects.length > 0 ? (
        <>
          <Input
            aria-label={t("library.projects.search")}
            placeholder={t("library.projects.search")}
            value={search}
            className="h-8 max-w-md"
            onChange={(event) => setSearch(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && search) {
                event.stopPropagation();
                setSearch("");
              }
            }}
          />
          {rows.length === 0 && (
            <p role="status" className="text-ctl text-ink-muted">
              {t("library.projects.noMatch")}
            </p>
          )}
          <ul className="grid gap-2">
            {rows.map((row) => (
              <li key={row.sessionId + "/" + row.messageId}>
                <Button
                  variant="ghost"
                  className="h-auto w-full justify-start gap-3 whitespace-normal rounded-list border border-line bg-card px-4 py-3 text-left hover:bg-card-2"
                  onClick={() =>
                    shell.locateVideoProject({
                      owner: list.owner,
                      generation: list.generation,
                      apex: list.apex,
                      sessionId: row.sessionId,
                      messageId: row.messageId,
                    })
                  }
                >
                  <span className="grid h-9 w-9 shrink-0 place-items-center rounded-card bg-brand-soft text-brand-ink">
                    <Clapperboard aria-hidden className="h-4 w-4" />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span
                      className="block truncate text-ui font-medium text-ink"
                      title={row.title}
                    >
                      {row.title}
                    </span>
                    <span className="mt-0.5 flex flex-wrap gap-x-3 text-sub tabular-nums text-ink-muted">
                      {row.chapter && (
                        <span>
                          {t("assistant.videoChapters.position", {
                            index: row.chapter.number,
                            total: row.chapter.count,
                          })}
                        </span>
                      )}
                      <span>
                        {t("library.projects.details", {
                          total: row.shotCount,
                          seconds: row.duration,
                        })}
                      </span>
                      <span>
                        {new Date(row.createdAt).toLocaleString(
                          i18n.resolvedLanguage,
                          { dateStyle: "medium", timeStyle: "short" },
                        )}
                      </span>
                    </span>
                  </span>
                  <span className="text-ink-2">
                    {t("library.projects.open")}
                  </span>
                  <ArrowUpRight
                    aria-hidden
                    className="h-4 w-4 shrink-0 text-ink-muted"
                  />
                </Button>
              </li>
            ))}
          </ul>
        </>
      ) : list.unreadable === 0 ? (
        <p
          role="status"
          className="rounded-list border border-line bg-card px-4 py-6 text-center text-ui text-ink-muted"
        >
          {t("library.projects.empty")}
        </p>
      ) : null}
    </div>
  );
}
