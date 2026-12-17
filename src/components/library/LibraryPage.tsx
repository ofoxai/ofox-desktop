import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { LibraryKind } from "@/lib/api/library";
import { librarySummaryOptions } from "@/lib/query/libraryQueries";
import {
  useShell,
  useShellRefresh,
  useShellSubnav,
} from "@/components/shell/ShellContext";
import {
  PAGE_BODY,
  PageHeader,
  ShellRefreshButton,
} from "@/components/shell/PageHeader";
import { cn } from "@/lib/utils";
import {
  InteractionScope,
  useInteractionActive,
} from "@/components/ui/interaction-scope";
import { Button } from "@/components/ui/button";
import { Compass } from "lucide-react";
import { ResourcePackDialog } from "./ResourcePackDialog";
import { LibrarySection } from "./LibrarySection";
import { LibraryMcpTable } from "./LibraryMcpTable";
import { LibrarySkillsPage } from "./LibrarySkillsPage";
import { LibraryScenarioWizard } from "./LibraryScenarioWizard";
import { LibraryVideoProjects } from "./LibraryVideoProjects";
import { libraryScroller, type LibraryLeaveGuard } from "./useLibraryInline";

const KINDS: LibraryKind[] = ["instructions", "mcp", "skills"];
type LibraryTab = LibraryKind | "projects";
export function LibraryPage({
  projectsEnabled = false,
  location,
  onLocated,
}: {
  projectsEnabled?: boolean;
  location?: { kind: "mcp" | "skills"; request: number } | null;
  onLocated?: (request: number) => void;
}) {
  const { t } = useTranslation();
  const active = useInteractionActive();
  const shell = useShell();
  const [tab, setTab] = useState<LibraryTab>("instructions");
  if (!projectsEnabled && tab === "projects") setTab("instructions");
  const tabs: LibraryTab[] = projectsEnabled ? [...KINDS, "projects"] : KINDS;
  const [skillsManagementRequest, setSkillsManagementRequest] =
    useState<number>();
  const [visited, setVisited] = useState<Set<LibraryKind>>(
    () => new Set(["instructions"]),
  );
  const root = useRef<HTMLDivElement>(null);
  const header = useRef<HTMLElement>(null);
  const positions = useRef(new Map<LibraryTab, number>());
  useLayoutEffect(() => {
    if (!active) return;
    const scroll = libraryScroller(root.current);
    if (!scroll) return;
    scroll.scrollTop = positions.current.get(tab) ?? 0;
    const remember = () => {
      positions.current.set(tab, scroll.scrollTop);
    };
    scroll.addEventListener("scroll", remember, { passive: true });
    return () => scroll.removeEventListener("scroll", remember);
  }, [tab, active]);
  useLayoutEffect(() => {
    const measure = () =>
      root.current?.style.setProperty(
        "--library-scroll-offset",
        `${(header.current?.getBoundingClientRect().height ?? 64) + 12}px`,
      );
    measure();
    if (typeof ResizeObserver === "undefined" || !header.current) return;
    const observer = new ResizeObserver(measure);
    observer.observe(header.current);
    return () => observer.disconnect();
  }, []);
  function changeTab(kind: LibraryTab) {
    const scroll = libraryScroller(root.current);
    if (scroll) positions.current.set(tab, scroll.scrollTop);
    setTab(kind);
    if (kind !== "projects")
      setVisited((previous) => new Set(previous).add(kind));
  }
  const leaveActions = useRef(new Map<LibraryTab, LibraryLeaveGuard>());
  const historyActions = useRef(new Map<LibraryKind, () => void>());
  const scenarioTrigger = useRef<HTMLButtonElement>(null);
  const [scenarioRequest, setScenarioRequest] = useState(0);
  const registerLeave = useCallback(
    (kind: LibraryKind, guard: LibraryLeaveGuard) => {
      leaveActions.current.set(kind, guard);
      return () => {
        if (leaveActions.current.get(kind) === guard)
          leaveActions.current.delete(kind);
      };
    },
    [],
  );
  const registerHistory = useCallback(
    (kind: LibraryKind, action: () => void) => {
      historyActions.current.set(kind, action);
      return () => {
        if (historyActions.current.get(kind) === action)
          historyActions.current.delete(kind);
      };
    },
    [],
  );
  const guarded = (proceed: () => void) => {
    const guard = leaveActions.current.get(tab);
    if (guard) guard(proceed);
    else proceed();
  };
  useEffect(
    () =>
      shell.registerLeaveGuard("library", (proceed) => {
        const guard = leaveActions.current.get(tab);
        if (guard) guard(proceed);
        else proceed();
      }),
    [shell.registerLeaveGuard, tab],
  );
  useEffect(() => {
    if (!location || !active) return;
    guarded(() => {
      changeTab(location.kind);
      if (location.kind === "skills") {
        positions.current.set("skills", 0);
        setSkillsManagementRequest(location.request);
      }
      onLocated?.(location.request);
    });
  }, [location, active, onLocated]);
  const discoverActions = useRef(
    new Map<LibraryKind, (element: HTMLElement) => void>(),
  );
  const registerDiscover = useCallback(
    (kind: LibraryKind, open: (element: HTMLElement) => void) => {
      discoverActions.current.set(kind, open);
      return () => {
        if (discoverActions.current.get(kind) === open)
          discoverActions.current.delete(kind);
      };
    },
    [],
  );
  const actions = useRef(new Map<LibraryTab, () => Promise<unknown>>());
  const summary = useQuery({
    ...librarySummaryOptions,
    enabled: active,
  });
  const register = useCallback(
    (kind: LibraryTab, fn: () => Promise<unknown>) => {
      actions.current.set(kind, fn);
      return () => {
        if (actions.current.get(kind) === fn) actions.current.delete(kind);
      };
    },
    [],
  );
  useShellRefresh("library", async () => {
    await Promise.all([summary.refetch(), actions.current.get(tab)?.()]);
  });
  // The sub-pages live in the sidebar; switching there passes the same
  // unsaved-changes guard the page's own tabs did.
  useShellSubnav("library", {
    items: tabs.map((kind) => ({
      value: kind,
      label: t(`library.tabs.${kind}`),
      count: kind === "projects" ? undefined : summary.data?.[kind],
      controls: `library-panel-${kind}`,
    })),
    value: tab,
    onChange: (kind) => guarded(() => changeTab(kind)),
  });
  return (
    <div ref={root} className="min-w-0">
      <PageHeader
        headerRef={header}
        page="library"
        navLabel={t("library.nav")}
        compactClassName="mb-3 border-b border-line-2 py-1"
        title={t(`pages.library.${tab}.title`)}
        description={t(`pages.library.${tab}.description`)}
        actions={
          tab === "projects" ? (
            <ShellRefreshButton />
          ) : (
            <>
              <LibraryScenarioWizard
                request={scenarioRequest}
                returnFocusRef={scenarioTrigger}
                onChanged={async () => {
                  await Promise.all([
                    summary.refetch(),
                    ...Array.from(actions.current.values(), (action) =>
                      action(),
                    ),
                  ]);
                }}
              />
              <Button
                variant="ghost"
                onClick={(event) =>
                  discoverActions.current.get(tab)?.(event.currentTarget)
                }
              >
                <Compass className="mr-1 h-3.5 w-3.5" />
                {t(
                  tab === "instructions"
                    ? "library.interaction.templates"
                    : "library.interaction.discover",
                )}
              </Button>
              <ResourcePackDialog
                menuRef={scenarioTrigger}
                beforeAction={guarded}
                additionalActions={[
                  {
                    label: t("library.interaction.scenarioAction"),
                    onSelect: () =>
                      guarded(() => setScenarioRequest((value) => value + 1)),
                  },
                  // Only the list-style tab keeps an operation history to show.
                  ...(tab === "instructions"
                    ? [
                        {
                          label: t("library.interaction.historyAction"),
                          onSelect: () => historyActions.current.get(tab)?.(),
                        },
                      ]
                    : []),
                ]}
                onChanged={async () => {
                  await Promise.all([
                    summary.refetch(),
                    ...Array.from(actions.current.values(), (action) =>
                      action(),
                    ),
                  ]);
                }}
              />
              <ShellRefreshButton />
            </>
          )
        }
      />
      <div className={cn(PAGE_BODY, "space-y-3")}>
        {active && projectsEnabled && tab === "projects" && (
          <div
            id="library-panel-projects"
            role="tabpanel"
            aria-label={t("library.tabs.projects")}
          >
            <LibraryVideoProjects registerRefresh={register} />
          </div>
        )}
        {KINDS.filter((kind) => visited.has(kind)).map((kind) => (
          <div
            key={kind}
            id={`library-panel-${kind}`}
            role="tabpanel"
            aria-label={t(`library.tabs.${kind}`)}
            hidden={kind !== tab}
          >
            <InteractionScope active={active && kind === tab}>
              {kind === "mcp" ? (
                <LibraryMcpTable
                  registerRefresh={register}
                  registerDiscover={registerDiscover}
                  onChanged={() => void summary.refetch()}
                />
              ) : kind === "skills" ? (
                <LibrarySkillsPage
                  managementRequest={skillsManagementRequest}
                  registerRefresh={register}
                  registerDiscover={registerDiscover}
                  onChanged={() => void summary.refetch()}
                />
              ) : (
                <LibrarySection
                  kind={kind}
                  registerRefresh={register}
                  registerDiscover={registerDiscover}
                  registerLeave={registerLeave}
                  registerHistory={registerHistory}
                  onChanged={() => void summary.refetch()}
                />
              )}
            </InteractionScope>
          </div>
        ))}
      </div>
    </div>
  );
}
