// The dialog with the tickets of Jira. Pick some, then start them. T3 Code also has the issues of
// GitHub, GitLab and Linear, but the board does not read them.
import { useAtomValue } from "@effect/atom-react";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { IssueListCursors, IssueListEntry, IssueListInput } from "@t3tools/contracts/issue";
import { Link } from "@tanstack/react-router";
import {
  ExternalLinkIcon,
  KanbanIcon,
  PlayIcon,
  RefreshCwIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { useEffect, useEffectEvent, useMemo, useState, type ReactNode } from "react";

import { Button } from "~/components/ui/button";
import { Checkbox } from "~/components/ui/checkbox";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPopup,
  DialogTitle,
} from "~/components/ui/dialog";
import { Input } from "~/components/ui/input";
import { useNowMinute } from "~/hooks/useNowMinute";
import { cn } from "~/lib/utils";
import { useProjects } from "~/state/entities";
import { useEnvironments } from "~/state/environments";
import { issueEnvironment, useIssueList } from "~/state/issues";
import { environmentSummaries } from "~/state/presentation";
import { useDebouncedValue } from "~/state/queries";
import { useAtomCommand } from "~/state/use-atom-command";

import { IssueDetailPanel } from "../issue/IssueDetailPanel";
import { RelativeTime } from "../RelativeTime";
import { Filters } from "./Filters";
import { useJiraSearch } from "./jira";
import {
  asksMore,
  choiceOf,
  keysIn,
  ME,
  NOBODY,
  shows,
  ticketId,
  withoutJiraFields,
  type Ticket,
  type TicketFilter,
} from "./logic";
import { refOf } from "./StartDialog";
import { filterStore, useBoardStore, valuesStore } from "./state";
import { useTicketsOnBoard, useWebhook } from "./useBoard";

const LIMIT = 100;
/** The board reads more pages itself until it has this many tickets that pass the filters. */
const ENOUGH = 50;
const PAGES = 10;
/** The name that T3 Code gives to Jira as a host, for each Jira site. With it, T3 Code reads only Jira. */
const JIRA_HOST = "atlassian.net";

/** The tickets that the search and the filters find, with the next pages. T3 Code reads them from
 * Jira, and the board filters them. With the Jira token of the user, Jira does all filters. */
function useTickets(chosen: TicketFilter, text: string) {
  const token = typeof useWebhook("jira") === "string";
  const filter = token ? chosen : withoutJiraFields(chosen);
  const keys = keysIn(text);
  const jira = token && keys === null && asksMore(filter);
  const { environments } = useEnvironments();
  const projects = useProjects();
  const now = Date.parse(useNowMinute());
  const connected = useAtomValue(environmentSummaries.connectedEnvironmentIdsAtom);
  const { state, who, sort } = filter;
  const labels = choiceOf(filter, "label").only;
  const people = choiceOf(filter, "assignee").only;
  // T3 Code can ask Jira for one label and for one person. That is faster than to read all tickets.
  const label = labels.length === 1 ? labels[0]! : "";
  const person = people.length === 1 && people[0] !== ME && people[0] !== NOBODY ? people[0]! : "";
  const readers = useMemo(
    () =>
      environments
        .filter(
          (each) =>
            connected.includes(each.environmentId) &&
            each.serverConfig?.environment.capabilities.issues === true,
        )
        .map((each) => each.environmentId),
    [environments, connected],
  );
  const targets = useMemo(() => {
    const inputs: ReadonlyArray<IssueListInput> =
      keys !== null
        ? // Keys and links find their tickets, also when a filter hides them.
          keys.map((key) => ({ host: JIRA_HOST, state: "all", limit: 10, query: key }))
        : jira
          ? // Only to know the connected projects.
            [{ host: JIRA_HOST, state: "open", limit: 1 }]
          : [
              {
                host: JIRA_HOST,
                state,
                involvement: who,
                limit: LIMIT,
                sort,
                ...(label ? { labels: [label] } : {}),
                ...(person ? { assignee: person } : {}),
                ...(text ? { query: text.slice(0, 200) } : {}),
              },
            ];
    return readers.flatMap((environmentId) => inputs.map((input) => ({ environmentId, input })));
  }, [readers, keys, jira, state, who, sort, label, person, text]);
  const list = useIssueList(targets);
  const scopes = list.answers.flatMap(([environmentId, answer]) =>
    (answer.scopes ?? []).map((input) => ({ environmentId, input })),
  );

  const asksMe = [
    ...choiceOf(filter, "assignee").only,
    ...choiceOf(filter, "assignee").hide,
  ].includes(ME);
  const mine = useIssueList(
    asksMe && !jira
      ? readers.map((environmentId) => ({
          environmentId,
          input: { host: JIRA_HOST, state: "open", involvement: "assigned", limit: 1 },
        }))
      : [],
  );
  const me = mine.answers.flatMap(([, answer]) => Object.values(answer.viewers))[0] ?? null;

  const names = [...new Set(scopes.map(({ input }) => input.scope.toUpperCase()))].sort();
  const search = useJiraSearch(
    jira && names.length > 0 ? { ...filter, words: text, projects: names } : null,
  );

  const id = JSON.stringify(targets);
  const none: Pages = {
    id,
    entries: [],
    cursors: null,
    state: "ready",
    read: 0,
    until: PAGES,
    wanted: ENOUGH,
  };
  const [more, setMore] = useState<Pages>(none);
  const pages = more.id === id ? more : none;
  const project = choiceOf(filter, "project");
  const cursors = new Map(
    [
      ...(pages.cursors ??
        list.answers.map(([environmentId, answer]) => [environmentId, answer.nextCursors] as const)),
    ].map(([environmentId, each]) => [
      environmentId,
      // The key of a cursor ends with the Jira project. Do not read the projects that are not shown.
      Object.fromEntries(
        Object.entries(each).filter(([key]) => {
          const scope = key.split(/[ /]/).at(-1)!.toUpperCase();
          return (
            !project.hide.includes(scope) &&
            (project.only.length === 0 || project.only.includes(scope))
          );
        }),
      ),
    ]),
  );
  const loadPage = useAtomCommand(issueEnvironment.listPage, { reportFailure: false });
  const readPage = async (from: Pages) => {
    setMore({ ...from, state: "loads" });
    const entries = [...from.entries];
    const next = new Map(cursors);
    let state = "ready";
    for (const { environmentId, input } of targets) {
      const cursor = next.get(environmentId);
      if (cursor === undefined || Object.keys(cursor).length === 0) continue;
      const page = await loadPage({ environmentId, input: { ...input, cursors: cursor } });
      if (page._tag === "Failure") {
        const error = squashAtomCommandFailure(page);
        state = error instanceof Error ? error.message : "The next tickets did not load.";
        continue;
      }
      entries.push(...page.value.entries.map((entry) => [environmentId, entry] as const));
      next.set(environmentId, page.value.nextCursors);
    }
    // The user can start a different search before this page comes.
    setMore((current) =>
      current.id === id
        ? { ...from, entries, cursors: next, state, read: from.read + 1 }
        : current,
    );
  };

  const fromJira = search.tickets.flatMap((ticket) => {
    const scope = scopes.find(({ input }) => input.scope.toUpperCase() === ticket.scope);
    if (scope === undefined) return [];
    const { projectId, scope: name } = scope.input;
    const title = projects.find((each) => each.id === projectId)?.title ?? name;
    return [
      [scope.environmentId, { ...ticket, scope: name, projectId, projectTitle: title }] as const,
    ];
  });
  const seen = new Set<string>();
  const tickets = (
    jira
      ? fromJira
      : [
          ...list.answers.flatMap(([environmentId, answer]) =>
            answer.entries.map((entry) => [environmentId, entry] as const),
          ),
          ...pages.entries,
        ]
  ).flatMap(([environmentId, entry]) => {
    const ticket = { ...entry, environmentId } as Ticket;
    const key = ticketId(ticket);
    if (seen.has(key)) return [];
    seen.add(key);
    return keys === null || keys.includes(entry.displayKey.toUpperCase()) ? [ticket] : [];
  });
  const shown =
    jira || keys !== null ? tickets : tickets.filter((ticket) => shows(filter, ticket, me, now));

  const hasMore = jira
    ? search.next !== ""
    : keys === null && [...cursors.values()].some((each) => Object.keys(each).length > 0);
  // A filter of the board can leave few tickets of a page, so the board reads the next pages too.
  const tooFew =
    !jira &&
    hasMore &&
    pages.state === "ready" &&
    shown.length < pages.wanted &&
    pages.read < pages.until;
  const readOn = useEffectEvent(() => void readPage(pages));
  useEffect(() => {
    if (tooFew) readOn();
  }, [tooFew]);

  return {
    /** All that the board has, also the tickets that a filter hides. For the numbers in the menus. */
    tickets,
    shown,
    /** The search is for exact keys, so the filters do not apply. */
    exact: keys !== null,
    // The answer names all trackers, also the ones that it did not read.
    connected: list.answers.some(([, answer]) =>
      answer.trackers.some((each) => each.tracker === "jira"),
    ),
    token,
    scopes,
    errors: [
      ...(list.error === null ? [] : [list.error]),
      ...(jira && search.error !== null ? [search.error] : []),
      ...list.answers.flatMap(([, answer]) =>
        answer.errors.map((each) => `${each.projectTitle}: ${each.message}`),
      ),
    ],
    loads: (list.isPending && list.answers.length === 0) || (jira && search.loads),
    refreshes: list.isPending || (jira && search.loads),
    refresh: () => {
      list.refresh();
      if (token) valuesStore.write((values) => ({ ...values, at: 0 }));
      if (jira) search.refresh();
    },
    hasMore,
    loadMore: () =>
      jira
        ? search.more()
        : readPage({ ...pages, wanted: shown.length + ENOUGH, until: pages.read + PAGES }),
    loadsMore: jira ? search.state === "loads more" : pages.state === "loads" || tooFew,
    moreError: jira || pages.state === "loads" || pages.state === "ready" ? "" : pages.state,
  };
}

interface Pages {
  /** The search of these pages. */
  readonly id: string;
  readonly entries: ReadonlyArray<readonly [EnvironmentId, IssueListEntry]>;
  readonly cursors: ReadonlyMap<EnvironmentId, IssueListCursors> | null;
  readonly state: "ready" | "loads" | string;
  readonly read: number;
  /** The board reads pages itself until it has `wanted` tickets, or until it read this many pages. */
  readonly until: number;
  readonly wanted: number;
}

export function JiraDialog(props: {
  /** The start dialog. It opens on top of this one, so that Cancel comes back to the same list. */
  readonly children: ReactNode;
}) {
  const { picked, ticket: open } = useBoardStore();
  const onBoard = useTicketsOnBoard();
  const [filter, setFilter] = filterStore.useValue();
  const [text, setText] = useState("");
  const query = useDebouncedValue(text.trim(), 300);
  const found = useTickets(filter, query);

  const { shown } = found;
  const hidden = found.tickets.length - shown.length;
  const all = shown.length > 0 && shown.every((ticket) => picked.has(ticketId(ticket)));
  const noJira = !found.connected && !found.loads && found.errors.length === 0;

  const pick = (tickets: ReadonlyArray<Ticket>, on: boolean) => {
    const next = new Map(picked);
    for (const ticket of tickets)
      if (on) next.set(ticketId(ticket), ticket);
      else next.delete(ticketId(ticket));
    useBoardStore.setState({ picked: next });
  };
  const show = (ticket: Ticket | null) => useBoardStore.setState({ ticket });
  const start = (tickets: ReadonlyArray<Ticket>) => useBoardStore.setState({ start: tickets });

  return (
    <Dialog
      open
      onOpenChange={(on, { reason }) => {
        if (on) return;
        // Esc first closes the ticket, then the dialog.
        if (reason === "escape-key" && open !== null) show(null);
        else useBoardStore.setState({ jira: false, ticket: null });
      }}
    >
      <DialogPopup className="h-[min(52rem,calc(100dvh-4rem))] max-w-6xl" data-tickets>
        <DialogHeader className="gap-1 pb-3">
          <div className="flex items-center gap-1.5">
            <DialogTitle>Jira tickets</DialogTitle>
            <Button
              size="icon-xs"
              variant="ghost"
              className={cn(noJira && "hidden")}
              aria-label="Read the tickets again"
              title="Read the tickets again"
              onClick={found.refresh}
            >
              <RefreshCwIcon
                className={cn(found.refreshes && "animate-spin motion-reduce:animate-none")}
              />
            </Button>
          </div>
          <DialogDescription>Each ticket that you start gets its own thread.</DialogDescription>
        </DialogHeader>
        <div
          className={cn(
            "flex flex-wrap items-center gap-2 border-b px-6 pb-3",
            noJira && "invisible",
          )}
        >
          <div className="relative w-full sm:w-80">
            <SearchIcon className="pointer-events-none absolute top-1/2 left-2 z-10 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              type="search"
              size="sm"
              autoFocus
              value={text}
              onChange={(event) => setText(event.target.value)}
              placeholder="Words, keys or links"
              aria-label="Search tickets"
              className="[&_input]:pl-7"
            />
          </div>
          <Filters
            filter={filter}
            onFilter={setFilter}
            tickets={found.tickets}
            scopes={found.scopes}
            token={found.token}
            off={found.exact}
          />
        </div>

        {noJira ? (
          <Connect onShow={found.refresh} />
        ) : (
          <div className="flex min-h-0 flex-1">
            <div className="flex min-w-0 flex-1 flex-col">
              <div className="flex h-9 shrink-0 items-center gap-3 px-6 text-xs text-muted-foreground">
                <Checkbox
                  checked={all}
                  indeterminate={!all && shown.some((ticket) => picked.has(ticketId(ticket)))}
                  disabled={shown.length === 0}
                  onCheckedChange={(on) => pick(shown, on === true)}
                  aria-label="Select all"
                />
                <span className="truncate" data-count>
                  {found.loads
                    ? "Reads the tickets…"
                    : `${shown.length}${found.hasMore ? "+" : ""} ${shown.length === 1 && !found.hasMore ? "ticket" : "tickets"}`}
                  {hidden > 0 && !found.exact ? ` · ${hidden} hidden` : ""}
                </span>
              </div>
              <ul className="@container min-h-0 flex-1 overflow-y-auto pb-2">
                {found.errors.map((error) => (
                  <li
                    key={error}
                    className="mx-6 mb-2 text-xs wrap-anywhere text-destructive-foreground"
                  >
                    {error}
                  </li>
                ))}
                {shown.map((ticket) => {
                  const id = ticketId(ticket);
                  return (
                    <Row
                      key={id}
                      ticket={ticket}
                      open={open !== null && ticketId(open) === id}
                      picked={picked.has(id)}
                      onBoard={onBoard.has(id)}
                      onPick={(on) => pick([ticket], on)}
                      onOpen={() => show(ticket)}
                    />
                  );
                })}
                {!found.loads &&
                !found.loadsMore &&
                shown.length === 0 &&
                found.errors.length === 0 ? (
                  <li className="px-6 py-10 text-center text-sm text-muted-foreground">
                    {hidden > 0 ? "The filters hide all tickets." : "No ticket matches."}
                  </li>
                ) : null}
                {found.hasMore ? (
                  <li className="px-6 pt-2">
                    <Button
                      size="xs"
                      variant="outline"
                      className="w-full"
                      disabled={found.loadsMore}
                      onClick={() => void found.loadMore()}
                    >
                      {found.loadsMore ? "Reads more…" : "Show more"}
                    </Button>
                    {found.moreError ? (
                      <p className="pt-1 text-xs text-destructive-foreground">{found.moreError}</p>
                    ) : null}
                  </li>
                ) : null}
              </ul>
            </div>
            {open === null ? null : (
              <aside
                aria-label={open.displayKey}
                className="flex w-1/2 shrink-0 flex-col border-l"
                data-ticket-open
              >
                <div className="flex shrink-0 items-center gap-1 px-4 py-1.5">
                  <Button size="xs" variant="outline" onClick={() => start([open])}>
                    <PlayIcon />
                    Start {open.displayKey}…
                  </Button>
                  <span className="flex-1" />
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label="Close the ticket"
                    title="Close the ticket (Esc)"
                    onClick={() => show(null)}
                  >
                    <XIcon />
                  </Button>
                </div>
                <div className="min-h-0 flex-1 overflow-y-auto">
                  <IssueDetailPanel
                    key={ticketId(open)}
                    environmentId={open.environmentId}
                    reference={refOf(open)}
                    url={open.url}
                    listEntry={open}
                  />
                </div>
              </aside>
            )}
          </div>
        )}
        <DialogFooter className={cn("items-center py-3", noJira && "invisible")}>
          <span className="text-sm text-muted-foreground">
            {picked.size === 0 ? "Select one or more tickets." : `${picked.size} selected`}
          </span>
          {picked.size > 0 ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => useBoardStore.setState({ picked: new Map() })}
            >
              Clear
            </Button>
          ) : null}
          <span className="flex-1" />
          <Button size="sm" disabled={picked.size === 0} onClick={() => start([...picked.values()])}>
            <PlayIcon />
            Start…
          </Button>
        </DialogFooter>
      </DialogPopup>
      {props.children}
    </Dialog>
  );
}

/** One line in a wide list. Two lines when a ticket is open next to the list. */
function Row(props: {
  readonly ticket: Ticket;
  readonly open: boolean;
  readonly picked: boolean;
  readonly onBoard: boolean;
  readonly onPick: (on: boolean) => void;
  readonly onOpen: () => void;
}) {
  const { ticket } = props;
  const who = ticket.assignees[0];
  return (
    <li
      data-ticket={ticket.displayKey}
      className={cn(
        "group flex items-start gap-3 px-6 py-2 hover:bg-accent/50 @4xl:items-center",
        (props.picked || props.open) && "bg-accent",
        props.open && "shadow-[inset_3px_0_0_var(--primary)]",
      )}
    >
      <Checkbox
        checked={props.picked}
        onCheckedChange={(on) => props.onPick(on === true)}
        aria-label={`Select ${ticket.displayKey}`}
        className="mt-0.5 @4xl:mt-0"
      />
      <button
        type="button"
        onClick={props.onOpen}
        className="grid min-w-0 flex-1 grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-2 text-left text-xs text-muted-foreground outline-none focus-visible:underline @4xl:grid-cols-[6.5rem_minmax(0,1fr)_9rem_7rem_4.5rem] @4xl:gap-x-3"
      >
        <span className="flex items-center gap-1.5 font-medium text-foreground/80">
          {ticket.displayKey}
          {props.onBoard ? (
            <KanbanIcon
              role="img"
              aria-label="On the board"
              className="size-3.5 shrink-0 text-info"
            />
          ) : null}
        </span>
        <span className="order-last col-span-full flex min-w-0 items-center gap-2 @4xl:order-none @4xl:col-span-1">
          <span className="line-clamp-2 min-w-0 text-sm leading-snug text-foreground @4xl:block @4xl:truncate">
            {ticket.title}
          </span>
          {ticket.labels.slice(0, 2).map((label) => (
            <span
              key={label.name}
              className="hidden max-w-32 shrink-0 truncate rounded-sm border px-1 @4xl:block"
            >
              {label.name}
            </span>
          ))}
        </span>
        <span className="min-w-0">
          <span className="block w-fit max-w-full truncate rounded-sm bg-muted px-1">
            {ticket.state.name}
          </span>
        </span>
        <span className="max-w-28 truncate">{who === undefined ? "" : (who.name ?? who.login)}</span>
        <span className="hidden text-right tabular-nums @4xl:block">
          <RelativeTime timestamp={ticket.updatedAt} />
        </span>
      </button>
      <a
        href={ticket.url}
        target="_blank"
        rel="noreferrer"
        aria-label={`Open ${ticket.displayKey} in the browser`}
        title="Open in the browser"
        className="shrink-0 text-muted-foreground opacity-0 outline-none group-hover:opacity-100 hover:text-foreground focus-visible:opacity-100"
      >
        <ExternalLinkIcon className="size-3.5" />
      </a>
    </li>
  );
}

function Connect(props: { readonly onShow: () => void }) {
  // T3 Code keeps an answer for 30 seconds. The user can be back from the settings before that.
  const read = useEffectEvent(props.onShow);
  useEffect(() => read(), []);
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center text-sm">
      <p>No Jira project is connected.</p>
      <p className="max-w-md text-muted-foreground">
        Connect it in the settings of T3 Code. Then choose the Jira project of each T3 Code project.
      </p>
      <Button size="sm" variant="outline" render={<Link to="/settings/source-control" />}>
        Connect Jira
      </Button>
    </div>
  );
}
