// The filters of the Jira tickets. Status and person are always there. The others are in the third
// menu, and a filter that the user sets gets its own button.
import {
  BanIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ListFilterIcon,
  XIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";

import { Button } from "~/components/ui/button";
import { Input } from "~/components/ui/input";
import {
  Menu,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "~/components/ui/menu";
import { Popover, PopoverPopup, PopoverTrigger } from "~/components/ui/popover";
import { cn } from "~/lib/utils";
import { useIssueFilterCandidates } from "~/state/issues";
import { useDebouncedValue } from "~/state/queries";

import { useJiraValues } from "./jira";
import {
  choiceOf,
  choiceText,
  FIELDS,
  JIRA_FIELDS,
  ME,
  NO_FILTER,
  NOBODY,
  setValue,
  valueName,
  type Field,
  type Ticket,
  type TicketFilter,
} from "./logic";

const WHO = {
  all: "Everyone",
  assigned: "Assigned to me",
  authored: "Created by me",
  mentioned: "I watch it",
};
const STATE = { open: "Open", closed: "Closed", all: "All" };
const SORT = { updated: "Last change", created: "Newest" };
const DAYS = {
  0: "Any time",
  7: "Last 7 days",
  30: "Last 30 days",
  90: "Last 90 days",
  180: "Last 6 months",
};
const DATES = { updated: "Updated", created: "Created" };
type Date = keyof typeof DATES;
const isDate = (name: string): name is Date => name in DATES;
/** A long list is not useful. The user types some letters to find the others. */
const SHOWN = 100;

const chip = (on: boolean) =>
  cn(
    "inline-flex h-6 max-w-full items-center gap-1 rounded-md border px-1.5 text-xs outline-none hover:bg-accent focus-visible:border-ring",
    on ? "border-primary/40 bg-primary/10 text-foreground" : "text-muted-foreground",
  );
const row =
  "flex min-h-7 w-full items-center gap-2 rounded-md px-2 py-0.5 text-left text-sm outline-none hover:bg-accent focus-visible:bg-accent";

interface FilterProps {
  readonly filter: TicketFilter;
  readonly onFilter: (filter: TicketFilter) => void;
  /** The tickets that the board has, also the hidden ones. */
  readonly tickets: ReadonlyArray<Ticket>;
  readonly scopes: Parameters<typeof useIssueFilterCandidates>[0];
  /** The user gave a Jira token, so Jira can do all filters. */
  readonly token: boolean;
}

export function Filters(
  props: FilterProps & {
    /** The search is for exact keys: the filters do nothing. */
    readonly off: boolean;
  },
) {
  const { filter, onFilter, token } = props;
  const status = choiceText(choiceOf(filter, "status"));
  const fields = (Object.keys(FIELDS) as Field[]).filter(
    (field) =>
      field !== "status" &&
      filter.fields[field] !== undefined &&
      (token || !JIRA_FIELDS.includes(field)),
  );
  const dates = (Object.keys(DATES) as Date[]).filter((date) => filter[date] > 0);
  const changed = JSON.stringify(filter) !== JSON.stringify(NO_FILTER);

  return (
    <div
      className={cn("flex flex-wrap gap-1.5", props.off && "pointer-events-none opacity-50")}
      data-filters
    >
      <Chip
        label="Status"
        text={[...(filter.state === "open" ? [] : [STATE[filter.state]]), ...(status ? [status] : [])].join(", ")}
      >
        <div role="group" aria-label="Tickets" className="flex gap-1 px-1 pb-1.5">
          {Object.entries(STATE).map(([value, label]) => (
            <Button
              key={value}
              size="xs"
              className="flex-1"
              variant={filter.state === value ? "secondary" : "ghost"}
              aria-pressed={filter.state === value}
              onClick={() => onFilter({ ...filter, state: value as TicketFilter["state"] })}
            >
              {label}
            </Button>
          ))}
        </div>
        <Values {...props} field="status" />
      </Chip>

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

      {/* Before the buttons of the filters, so that it does not move while its menu is open. */}
      <More {...props} />

      {fields.map((field) => (
        <Chip key={field} label={FIELDS[field]} text={choiceText(choiceOf(filter, field))}>
          <Values {...props} field={field} />
        </Chip>
      ))}
      {dates.map((date) => (
        <Chip
          key={date}
          label={DATES[date]}
          text={(DAYS[filter[date] as keyof typeof DAYS] ?? `${filter[date]} days`).toLowerCase()}
        >
          <Days {...props} date={date} />
        </Chip>
      ))}
      {token && filter.sprint ? (
        <button
          type="button"
          className={chip(true)}
          aria-label="Remove the filter Open sprints"
          onClick={() => onFilter({ ...filter, sprint: false })}
        >
          Open sprints
          <XIcon className="size-3" />
        </button>
      ) : null}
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

function Chip(props: {
  readonly label: string;
  readonly text: string;
  readonly children: ReactNode;
}) {
  return (
    <Popover>
      <PopoverTrigger className={chip(props.text !== "")} data-filter={props.label}>
        <span className="truncate">{props.text ? `${props.label}: ${props.text}` : props.label}</span>
        <ChevronDownIcon className="size-3 shrink-0" />
      </PopoverTrigger>
      <PopoverPopup align="start" padding="none" className="w-72">
        <div className="p-1.5">{props.children}</div>
      </PopoverPopup>
    </Popover>
  );
}

/** The list of the other filters, then the values of one filter. */
function More(props: FilterProps) {
  const { filter, onFilter, token } = props;
  const [page, setPage] = useState<Field | Date | "sort" | null>(null);
  const line = (name: Field | Date | "sort", label: string, text: string, off = false) => (
    <button key={name} type="button" className={cn(row, off && "opacity-50")} disabled={off} onClick={() => setPage(name)}>
      <span className="shrink-0">{label}</span>
      <span className="ml-auto truncate text-xs text-muted-foreground">{text}</span>
      <ChevronRightIcon className="size-3.5 shrink-0 text-muted-foreground" />
    </button>
  );
  const title =
    page === null ? "" : page === "sort" ? "Sort by" : isDate(page) ? DATES[page] : FIELDS[page];

  return (
    <Popover onOpenChange={(open) => open && setPage(null)}>
      <PopoverTrigger className={chip(filter.sort !== "updated")} aria-label="More filters">
        <ListFilterIcon className="size-3 shrink-0" />
      </PopoverTrigger>
      <PopoverPopup align="start" padding="none" className="w-72">
        <div className="p-1.5" data-more>
          {page === null ? (
            <>
              {(Object.keys(FIELDS) as Field[])
                .filter((field) => field !== "status")
                .map((field) => {
                  const off = !token && JIRA_FIELDS.includes(field);
                  return line(field, FIELDS[field], off ? "" : choiceText(choiceOf(filter, field)), off);
                })}
              {(Object.keys(DATES) as Date[]).map((date) =>
                line(date, DATES[date], filter[date] === 0 ? "" : (DAYS[filter[date] as 7] ?? "")),
              )}
              <button
                type="button"
                role="checkbox"
                aria-checked={token && filter.sprint}
                className={cn(row, !token && "opacity-50")}
                disabled={!token}
                onClick={() => onFilter({ ...filter, sprint: !filter.sprint })}
              >
                Open sprints
                {token && filter.sprint ? <CheckIcon className="ml-auto size-3.5" /> : null}
              </button>
              {line("sort", "Sort by", SORT[filter.sort])}
              {token ? null : (
                <p className="px-2 pt-1.5 pb-1 text-xs text-muted-foreground">
                  The gray filters need your Jira token: run{" "}
                  <code className="whitespace-nowrap">scripts/install.sh --jira</code>
                </p>
              )}
            </>
          ) : (
            <>
              <button type="button" className={cn(row, "font-medium")} onClick={() => setPage(null)}>
                <ChevronLeftIcon className="size-3.5" />
                {title}
              </button>
              {page === "sort" ? (
                <Options
                  options={SORT}
                  value={filter.sort}
                  onValue={(sort) => onFilter({ ...filter, sort: sort as TicketFilter["sort"] })}
                />
              ) : isDate(page) ? (
                <Days {...props} date={page} />
              ) : (
                <Values {...props} field={page} />
              )}
            </>
          )}
        </div>
      </PopoverPopup>
    </Popover>
  );
}

function Options(props: {
  readonly options: { readonly [value: string]: string };
  readonly value: string;
  readonly onValue: (value: string) => void;
}) {
  return (
    <div role="radiogroup">
      {Object.entries(props.options).map(([value, label]) => (
        <button
          key={value}
          type="button"
          role="radio"
          aria-checked={props.value === value}
          className={row}
          onClick={() => props.onValue(value)}
        >
          {label}
          {props.value === value ? <CheckIcon className="ml-auto size-3.5" /> : null}
        </button>
      ))}
    </div>
  );
}

function Days(props: FilterProps & { readonly date: Date }) {
  return (
    <Options
      options={DAYS}
      value={String(props.filter[props.date])}
      onValue={(days) => props.onFilter({ ...props.filter, [props.date]: Number(days) })}
    />
  );
}

/** The values of one filter. Each one has Only and Hide. */
function Values(props: FilterProps & { readonly field: Field }) {
  const { field, filter, onFilter, token } = props;
  const [text, setText] = useState("");
  const words = text.trim();
  const people = useDebouncedValue(field === "assignee" && words.length > 1 ? words : "", 300);
  const candidates = useIssueFilterCandidates(
    field === "label"
      ? props.scopes
      : field === "assignee"
        ? props.scopes.map(({ environmentId, input }) => ({
            environmentId,
            input: people ? { ...input, query: people } : input,
          }))
        : [],
  );
  const projects = [...new Set(props.scopes.map(({ input }) => input.scope.toUpperCase()))].sort();
  const asks = token && (field === "status" || JIRA_FIELDS.includes(field));
  const jira = useJiraValues(asks ? projects : []);

  const counts = new Map<string, number>();
  for (const ticket of props.tickets) {
    const values =
      field === "status"
        ? [ticket.state.name]
        : field === "project"
          ? [ticket.scope.toUpperCase()]
          : field === "label"
            ? ticket.labels.map((label) => label.name)
            : field === "assignee"
              ? ticket.assignees.length === 0
                ? [NOBODY]
                : ticket.assignees.map((each) => each.login)
              : [];
    for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1);
  }
  const { only, hide } = choiceOf(filter, field);
  const all = new Set([
    ...(field === "assignee" ? [ME, NOBODY] : field === "project" ? projects : []),
    ...(jira.values !== null && field in jira.values ? jira.values[field as "status"] : []),
    ...(field === "label" ? candidates.labels.map((label) => label.name) : []),
    ...(field === "assignee" ? candidates.assignees.map((each) => each.login) : []),
    ...counts.keys(),
    ...only,
    ...hide,
  ]);
  const matches = [...all].filter((value) =>
    valueName(value).toLowerCase().includes(words.toLowerCase()),
  );
  // T3 Code does not give all labels of a large Jira.
  if (field === "label" && words && !all.has(words)) matches.push(words);
  const reads = candidates.isPending || (asks && jira.values === null && !jira.error);
  const error = jira.error || candidates.error;

  return (
    <>
      {all.size > 8 || field === "label" || field === "assignee" ? (
        <Input
          size="sm"
          autoFocus
          value={text}
          onChange={(event) => setText(event.target.value)}
          placeholder={`Find a ${FIELDS[field].toLowerCase()}`}
          aria-label={`Find a ${FIELDS[field].toLowerCase()}`}
          className="mb-1.5"
        />
      ) : null}
      <div className="max-h-72 overflow-y-auto" data-values={field}>
        {matches.slice(0, SHOWN).map((value) => {
          const now = only.includes(value) ? "only" : hide.includes(value) ? "hide" : "all";
          const name = valueName(value);
          const button = (to: "only" | "hide", label: string, Icon: typeof CheckIcon) => (
            <Button
              size="xs"
              variant={now === to ? "default" : "ghost"}
              aria-pressed={now === to}
              aria-label={`${label} ${name}`}
              onClick={() => onFilter(setValue(filter, field, value, now === to ? "all" : to))}
            >
              <Icon />
              {label}
            </Button>
          );
          return (
            <div
              key={value}
              data-value={name}
              className="flex items-center gap-1 rounded-md py-0.5 pl-2 hover:bg-accent"
            >
              <span
                title={name}
                className={cn(
                  "min-w-0 flex-1 truncate text-sm",
                  now === "hide" && "text-muted-foreground line-through",
                )}
              >
                {name}
              </span>
              <span className="text-xs text-muted-foreground tabular-nums">
                {counts.get(value) ?? ""}
              </span>
              {button("only", "Only", CheckIcon)}
              {button("hide", "Hide", BanIcon)}
            </div>
          );
        })}
        {error ? (
          <p className="p-2 text-xs wrap-anywhere text-destructive-foreground">{error}</p>
        ) : reads || matches.length === 0 || matches.length > SHOWN ? (
          <p className="p-2 text-xs text-muted-foreground">
            {reads
              ? "Reads the values…"
              : matches.length === 0
                ? "There are no values."
                : "Type to find the others."}
          </p>
        ) : null}
      </div>
    </>
  );
}
