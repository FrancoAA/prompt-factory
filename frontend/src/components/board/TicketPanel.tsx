// The tickets of Jira. On the board page they are in the sidebar, in place of the threads. Pick some,
// then start them. T3 Code also has the issues of GitHub, GitLab and Linear, but the board does not read them.
import { useAtomValue } from "@effect/atom-react";
import { squashAtomCommandFailure } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { IssueListCursors, IssueListEntry, IssueListInput } from "@t3tools/contracts/issue";
import { Link } from "@tanstack/react-router";
import {
  BanIcon,
  CheckIcon,
  ChevronDownIcon,
  ExternalLinkIcon,
  KanbanIcon,
  ListFilterIcon,
  PlayIcon,
  RefreshCwIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { useEffect, useEffectEvent, useMemo, useState } from "react";

import { Button } from "~/components/ui/button";
import { Checkbox } from "~/components/ui/checkbox";
import { Input } from "~/components/ui/input";
import {
  Menu,
  MenuCheckboxItem,
  MenuGroup,
  MenuGroupLabel,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuTrigger,
} from "~/components/ui/menu";
import { Popover, PopoverPopup, PopoverTrigger } from "~/components/ui/popover";
import { cn } from "~/lib/utils";
import { useProjects } from "~/state/entities";
import { useEnvironments } from "~/state/environments";
import { issueEnvironment, useIssueFilterCandidates, useIssueList } from "~/state/issues";
import { environmentSummaries } from "~/state/presentation";
import { useDebouncedValue } from "~/state/queries";
import { useAtomCommand } from "~/state/use-atom-command";

import {
  keysIn,
  NO_FILTER,
  setStatus,
  showsStatus,
  ticketId,
  type Ticket,
  type TicketFilter,
} from "./logic";
import { TICKETS } from "./parts";
import { filterStore, useBoardStore } from "./state";
import { useTicketsOnBoard } from "./useBoard";

const LIMIT = 100;
/** The name that T3 Code gives to Jira as a host, for each Jira site. With it, T3 Code reads only Jira. */
const JIRA_HOST = "atlassian.net";

/** The tickets that the search and the filters find, with the next pages that the user asked for. */
function useTickets(filter: TicketFilter, text: string) {
  const keys = keysIn(text);
  const { environments } = useEnvironments();
  const connected = useAtomValue(environmentSummaries.connectedEnvironmentIdsAtom);
  const targets = useMemo(() => {
    const input: IssueListInput = {
      host: JIRA_HOST,
      state: filter.state,
      involvement: filter.who,
      limit: LIMIT,
      sort: filter.sort,
      ...(filter.labels.length > 0 ? { labels: filter.labels } : {}),
      ...(filter.projects.length === 1 ? { projectId: filter.projects[0] as never } : {}),
      ...(text ? { query: text.slice(0, 200) } : {}),
    };
    return environments
      .filter(
        (each) =>
          connected.includes(each.environmentId) &&
          each.serverConfig?.environment.capabilities.issues === true,
      )
      .flatMap(({ environmentId }) =>
        keys === null
          ? [{ environmentId, input }]
          : // Keys and links find their tickets, also when a filter hides them.
            keys.map((key) => ({
              environmentId,
              input: { host: JIRA_HOST, state: "all" as const, limit: 10, query: key },
            })),
      );
  }, [environments, connected, filter, text]);
  const list = useIssueList(targets);

  const search = JSON.stringify(targets);
  const [more, setMore] = useState<{
    readonly search: string;
    readonly entries: ReadonlyArray<readonly [EnvironmentId, IssueListEntry]>;
    readonly cursors: ReadonlyMap<EnvironmentId, IssueListCursors> | null;
    readonly state: "ready" | "loads" | string;
  }>({ search, entries: [], cursors: null, state: "ready" });
  const pages =
    more.search === search ? more : { search, entries: [], cursors: null, state: "ready" };
  const cursors =
    pages.cursors ??
    new Map(
      list.answers.map(([environmentId, answer]) => [environmentId, answer.nextCursors] as const),
    );
  const loadPage = useAtomCommand(issueEnvironment.listPage, { reportFailure: false });
  const loadMore = async () => {
    setMore({ ...pages, state: "loads" });
    const entries = [...pages.entries];
    const next = new Map(cursors);
    let state = "ready";
    for (const { environmentId, input } of targets) {
      const from = next.get(environmentId);
      if (from === undefined || Object.keys(from).length === 0) continue;
      const page = await loadPage({ environmentId, input: { ...input, cursors: from } });
      if (page._tag === "Failure") {
        const error = squashAtomCommandFailure(page);
        state = error instanceof Error ? error.message : "The next tickets did not load.";
        continue;
      }
      entries.push(...page.value.entries.map((entry) => [environmentId, entry] as const));
      next.set(environmentId, page.value.nextCursors);
    }
    setMore({ search, entries, cursors: next, state });
  };

  const seen = new Set<string>();
  const tickets = [
    ...list.answers.flatMap(([environmentId, answer]) =>
      answer.entries.map((entry) => [environmentId, entry] as const),
    ),
    ...pages.entries,
  ].flatMap(([environmentId, entry]) => {
    const ticket = { ...entry, environmentId } as Ticket;
    const id = ticketId(ticket);
    if (seen.has(id)) return [];
    seen.add(id);
    return keys === null || keys.includes(entry.displayKey.toUpperCase()) ? [ticket] : [];
  });
  return {
    tickets,
    /** The search is for exact keys, so the filters do not apply. */
    exact: keys !== null,
    // The answer names all trackers, also the ones that it did not read.
    connected: list.answers.some(([, answer]) =>
      answer.trackers.some((each) => each.tracker === "jira"),
    ),
    scopes: list.answers.flatMap(([environmentId, answer]) =>
      (answer.scopes ?? []).map((input) => ({ environmentId, input })),
    ),
    errors: [
      ...(list.error === null ? [] : [list.error]),
      ...list.answers.flatMap(([, answer]) =>
        answer.errors.map((each) => `${each.projectTitle}: ${each.message}`),
      ),
    ],
    loads: list.isPending && list.answers.length === 0,
    refreshes: list.isPending,
    refresh: list.refresh,
    hasMore: keys === null && [...cursors.values()].some((each) => Object.keys(each).length > 0),
    loadMore,
    moreState: pages.state,
  };
}

export function TicketPanel() {
  const { picked, ticket: open } = useBoardStore();
  const onBoard = useTicketsOnBoard();
  const [filter, setFilter] = filterStore.useValue();
  const [text, setText] = useState("");
  const query = useDebouncedValue(text.trim(), 300);
  const found = useTickets(filter, query);

  const statuses = new Map<string, number>();
  for (const name of [...filter.only, ...filter.hide]) statuses.set(name, 0);
  for (const ticket of found.tickets)
    statuses.set(ticket.state.name, (statuses.get(ticket.state.name) ?? 0) + 1);
  const projects = new Set(filter.projects);
  const shown = found.tickets.filter(
    (ticket) =>
      found.exact ||
      (showsStatus(filter, ticket.state.name) &&
        (projects.size === 0 || projects.has(ticket.projectId))),
  );
  const hidden = found.tickets.length - shown.length;
  const all = shown.length > 0 && shown.every((ticket) => picked.has(ticketId(ticket)));

  const pick = (tickets: ReadonlyArray<Ticket>, on: boolean) => {
    const next = new Map(picked);
    for (const ticket of tickets)
      if (on) next.set(ticketId(ticket), ticket);
      else next.delete(ticketId(ticket));
    useBoardStore.setState({ picked: next });
  };

  return (
    <section
      aria-label="Jira"
      className="flex min-h-0 flex-1 flex-col text-sidebar-foreground"
      data-tickets
    >
      <div className="flex items-center gap-1 px-3 pt-1 pb-2">
        <h2 className="min-w-0 flex-1 truncate text-sm font-medium">Jira</h2>
        <Button
          size="icon-xs"
          variant="ghost"
          aria-label="Read the tickets again"
          onClick={found.refresh}
        >
          <RefreshCwIcon
            className={cn(found.refreshes && "animate-spin motion-reduce:animate-none")}
          />
        </Button>
      </div>
      <div className="flex flex-col gap-2 border-b border-sidebar-border px-3 pb-2.5">
        <div className="relative">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2 z-10 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            size="sm"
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
          statuses={statuses}
          scopes={found.scopes}
          off={found.exact}
        />
      </div>

      {!found.connected && !found.loads && found.errors.length === 0 ? (
        <Connect onShow={found.refresh} />
      ) : (
        <>
          <div className="flex h-8 shrink-0 items-center gap-2 px-3 text-xs text-muted-foreground">
            <Checkbox
              checked={all}
              indeterminate={!all && shown.some((ticket) => picked.has(ticketId(ticket)))}
              disabled={shown.length === 0}
              onCheckedChange={(on) => pick(shown, on === true)}
              aria-label="Select all"
            />
            <span className="truncate">
              {found.loads
                ? "Reads the tickets…"
                : `${shown.length} ${shown.length === 1 ? "ticket" : "tickets"}`}
              {hidden > 0 && !found.exact ? ` · ${hidden} hidden` : ""}
            </span>
          </div>
          <ul className="min-h-0 flex-1 overflow-y-auto pb-2">
            {found.errors.map((error) => (
              <li
                key={error}
                className="mx-3 mb-2 text-xs wrap-anywhere text-destructive-foreground"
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
                  onOpen={() => useBoardStore.setState({ ticket })}
                  onDrag={(data) => {
                    // A drag of a ticket that is not in the selection is only for that ticket.
                    if (!picked.has(id))
                      useBoardStore.setState({ picked: new Map([[id, ticket]]) });
                    data.setData(TICKETS, id);
                    data.effectAllowed = "copy";
                  }}
                />
              );
            })}
            {!found.loads && shown.length === 0 && found.errors.length === 0 ? (
              <li className="px-3 py-6 text-center text-xs text-muted-foreground">
                {hidden > 0 ? "The status filter hides all tickets." : "No ticket matches."}
              </li>
            ) : null}
            {found.hasMore ? (
              <li className="px-3 pt-2">
                <Button
                  size="xs"
                  variant="outline"
                  className="w-full"
                  disabled={found.moreState === "loads"}
                  onClick={() => void found.loadMore()}
                >
                  {found.moreState === "loads" ? "Reads more…" : "Show more"}
                </Button>
                {found.moreState !== "loads" && found.moreState !== "ready" ? (
                  <p className="pt-1 text-xs text-destructive-foreground">{found.moreState}</p>
                ) : null}
              </li>
            ) : null}
          </ul>
        </>
      )}
      {picked.size > 0 ? (
        <div className="flex shrink-0 items-center gap-2 border-t border-sidebar-border px-3 py-2 text-xs">
          <span className="min-w-0 flex-1 truncate text-muted-foreground">
            {picked.size} selected
          </span>
          <Button
            size="xs"
            variant="ghost"
            onClick={() => useBoardStore.setState({ picked: new Map() })}
          >
            Clear
          </Button>
          <Button size="xs" onClick={() => useBoardStore.setState({ start: [...picked.values()] })}>
            <PlayIcon />
            Start…
          </Button>
        </div>
      ) : null}
    </section>
  );
}

function Row(props: {
  readonly ticket: Ticket;
  readonly open: boolean;
  readonly picked: boolean;
  readonly onBoard: boolean;
  readonly onPick: (on: boolean) => void;
  readonly onOpen: () => void;
  readonly onDrag: (data: DataTransfer) => void;
}) {
  const { ticket } = props;
  const who = ticket.assignees[0];
  return (
    <li
      draggable
      data-ticket={ticket.displayKey}
      onDragStart={(event) => props.onDrag(event.dataTransfer)}
      className={cn(
        "group flex cursor-grab items-start gap-2 px-3 py-2 hover:bg-sidebar-row-hover active:cursor-grabbing",
        (props.picked || props.open) && "bg-sidebar-row-selected",
      )}
    >
      <Checkbox
        checked={props.picked}
        onCheckedChange={(on) => props.onPick(on === true)}
        aria-label={`Select ${ticket.displayKey}`}
        className="mt-0.5"
      />
      <button
        type="button"
        onClick={props.onOpen}
        className="min-w-0 flex-1 text-left outline-none focus-visible:underline"
      >
        <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <span className="shrink-0 font-medium text-foreground/80">{ticket.displayKey}</span>
          <span className="truncate rounded-sm bg-muted px-1">{ticket.state.name}</span>
          {props.onBoard ? (
            <KanbanIcon
              role="img"
              aria-label="On the board"
              className="size-3.5 shrink-0 text-info"
            />
          ) : null}
          {who === undefined ? null : (
            <span className="ml-auto max-w-20 truncate group-focus-within:hidden group-hover:hidden">
              {(who.name ?? who.login).split(" ")[0]}
            </span>
          )}
        </span>
        <span className="line-clamp-2 text-sm leading-snug">{ticket.title}</span>
      </button>
      <a
        href={ticket.url}
        target="_blank"
        rel="noreferrer"
        aria-label={`Open ${ticket.displayKey} in the browser`}
        className="hidden shrink-0 text-muted-foreground group-focus-within:block group-hover:block hover:text-foreground"
      >
        <ExternalLinkIcon className="size-3.5" />
      </a>
    </li>
  );
}

const WHO = {
  all: "Everyone",
  assigned: "Assigned to me",
  authored: "Created by me",
  mentioned: "I watch it",
};
const STATE = { open: "Open", closed: "Closed", all: "Open and closed" };
const SORT = { updated: "Last change", created: "Newest" };

const chip = (on: boolean) =>
  cn(
    "inline-flex h-6 max-w-full items-center gap-1 rounded-md border px-1.5 text-xs outline-none hover:bg-accent focus-visible:border-ring",
    on ? "border-primary/40 bg-primary/10 text-foreground" : "text-muted-foreground",
  );

function Filters(props: {
  readonly filter: TicketFilter;
  readonly onFilter: (filter: TicketFilter) => void;
  readonly statuses: ReadonlyMap<string, number>;
  readonly scopes: Parameters<typeof useIssueFilterCandidates>[0];
  /** The search is for exact keys: the filters do nothing. */
  readonly off: boolean;
}) {
  const { filter, onFilter } = props;
  const projects = useProjects();
  const [open, setOpen] = useState(false);
  const candidates = useIssueFilterCandidates(open ? props.scopes : []);
  const labels = [
    ...new Set([...filter.labels, ...candidates.labels.map((label) => label.name)]),
  ].slice(0, 40);
  // Only the projects that a tracker is connected to.
  const tracked = projects.filter(
    (project) =>
      filter.projects.includes(project.id) ||
      props.scopes.some(({ input }) => input.projectId === project.id),
  );
  const status = [
    ...(filter.only.length > 0
      ? [filter.only.length === 1 ? filter.only[0]! : `${filter.only.length} statuses`]
      : []),
    ...(filter.hide.length > 0
      ? [filter.hide.length === 1 ? `not ${filter.hide[0]}` : `not ${filter.hide.length}`]
      : []),
  ].join(", ");
  const others =
    Number(filter.state !== "open") +
    Number(filter.sort !== "updated") +
    filter.labels.length +
    filter.projects.length;
  const changed = JSON.stringify(filter) !== JSON.stringify(NO_FILTER);
  const toggle = (names: ReadonlyArray<string>, name: string) =>
    names.includes(name) ? names.filter((each) => each !== name) : [...names, name];

  return (
    <div
      className={cn("flex flex-wrap gap-1.5", props.off && "pointer-events-none opacity-50")}
      data-filters
    >
      <Popover>
        <PopoverTrigger className={chip(status !== "")}>
          <span className="truncate">Status{status ? `: ${status}` : ""}</span>
          <ChevronDownIcon className="size-3 shrink-0" />
        </PopoverTrigger>
        <PopoverPopup align="start" padding="none" className="w-72">
          <div className="max-h-80 overflow-y-auto p-1.5">
            {props.statuses.size === 0 ? (
              <p className="p-2 text-xs text-muted-foreground">
                The statuses of the tickets show here.
              </p>
            ) : null}
            {[...props.statuses].map(([name, count]) => {
              const now = filter.only.includes(name)
                ? "only"
                : filter.hide.includes(name)
                  ? "hide"
                  : "all";
              const button = (to: "only" | "hide", label: string, Icon: typeof CheckIcon) => (
                <Button
                  size="xs"
                  variant={now === to ? "default" : "ghost"}
                  aria-pressed={now === to}
                  aria-label={`${label} ${name}`}
                  onClick={() => onFilter(setStatus(filter, name, now === to ? "all" : to))}
                >
                  <Icon />
                  {label}
                </Button>
              );
              return (
                <div
                  key={name}
                  data-status={name}
                  className="flex items-center gap-1 rounded-md py-0.5 pl-2 hover:bg-accent"
                >
                  <span
                    className={cn(
                      "min-w-0 flex-1 truncate text-sm",
                      now === "hide" && "text-muted-foreground line-through",
                    )}
                  >
                    {name}
                  </span>
                  <span className="text-xs text-muted-foreground tabular-nums">{count}</span>
                  {button("only", "Only", CheckIcon)}
                  {button("hide", "Hide", BanIcon)}
                </div>
              );
            })}
          </div>
        </PopoverPopup>
      </Popover>

      <Menu>
        <MenuTrigger className={chip(filter.who !== "all")}>
          <span className="truncate">{WHO[filter.who]}</span>
          <ChevronDownIcon className="size-3 shrink-0" />
        </MenuTrigger>
        <MenuPopup align="start">
          <MenuRadioGroup value={filter.who} onValueChange={(who) => onFilter({ ...filter, who })}>
            {Object.entries(WHO).map(([value, label]) => (
              <MenuRadioItem key={value} value={value}>
                {label}
              </MenuRadioItem>
            ))}
          </MenuRadioGroup>
        </MenuPopup>
      </Menu>

      <Menu onOpenChange={setOpen}>
        <MenuTrigger className={chip(others > 0)} aria-label="More filters">
          <ListFilterIcon className="size-3 shrink-0" />
          {others > 0 ? others : null}
        </MenuTrigger>
        <MenuPopup align="start" className="max-h-96">
          <MenuGroup>
            <MenuGroupLabel>Tickets</MenuGroupLabel>
            <MenuRadioGroup
              value={filter.state}
              onValueChange={(state) => onFilter({ ...filter, state })}
            >
              {Object.entries(STATE).map(([value, label]) => (
                <MenuRadioItem key={value} value={value} closeOnClick={false}>
                  {label}
                </MenuRadioItem>
              ))}
            </MenuRadioGroup>
          </MenuGroup>
          <MenuSeparator />
          <MenuGroup>
            <MenuGroupLabel>Sort by</MenuGroupLabel>
            <MenuRadioGroup
              value={filter.sort}
              onValueChange={(sort) => onFilter({ ...filter, sort })}
            >
              {Object.entries(SORT).map(([value, label]) => (
                <MenuRadioItem key={value} value={value} closeOnClick={false}>
                  {label}
                </MenuRadioItem>
              ))}
            </MenuRadioGroup>
          </MenuGroup>
          {tracked.length > 1 ? (
            <>
              <MenuSeparator />
              <MenuGroup>
                <MenuGroupLabel>Project</MenuGroupLabel>
                {tracked.map((project) => (
                  <MenuCheckboxItem
                    key={project.id}
                    checked={filter.projects.includes(project.id)}
                    closeOnClick={false}
                    onCheckedChange={() =>
                      onFilter({ ...filter, projects: toggle(filter.projects, project.id) })
                    }
                  >
                    {project.title}
                  </MenuCheckboxItem>
                ))}
              </MenuGroup>
            </>
          ) : null}
          <MenuSeparator />
          <MenuGroup>
            <MenuGroupLabel>Label</MenuGroupLabel>
            {labels.length === 0 ? (
              <p className="px-2 py-1 text-xs text-muted-foreground">
                {candidates.isPending ? "Reads the labels…" : "There are no labels."}
              </p>
            ) : null}
            {labels.map((label) => (
              <MenuCheckboxItem
                key={label}
                checked={filter.labels.includes(label)}
                closeOnClick={false}
                onCheckedChange={() =>
                  onFilter({ ...filter, labels: toggle(filter.labels, label) })
                }
              >
                {label}
              </MenuCheckboxItem>
            ))}
          </MenuGroup>
        </MenuPopup>
      </Menu>
      {changed ? (
        <button
          type="button"
          className={cn(chip(false), "border-transparent")}
          onClick={() => onFilter(NO_FILTER)}
        >
          <XIcon className="size-3" />
          Clear
        </button>
      ) : null}
    </div>
  );
}

function Connect(props: { readonly onShow: () => void }) {
  // T3 Code keeps an answer for 30 seconds. The user can be back from the settings before that.
  const read = useEffectEvent(props.onShow);
  useEffect(() => read(), []);
  return (
    <div className="flex flex-col items-start gap-3 p-4 text-sm">
      <p>No Jira project is connected.</p>
      <p className="text-xs text-muted-foreground">
        Connect it in the settings of T3 Code. Then choose the Jira project of each T3 Code project.
      </p>
      <Button size="sm" variant="outline" render={<Link to="/settings/source-control" />}>
        Connect Jira
      </Button>
    </div>
  );
}
