// The Jira filters that T3 Code does not have, as a T3 Code workflow: type, priority, component and
// open sprints. T3 Code does not read these fields, and a page cannot call Jira. So the board starts
// one run for each search, and reads the answer from its steps. The run only reads from Jira. It ends
// as `skipped`: T3 Code keeps such runs out of its lists, and deletes the old ones.
// The Jira token is in a file of the user. `scripts/install.sh --jira` writes it.
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
const { workflow, step, skip, webhook, WebhookRequest } = T3;

const PAGE = 100;
// A page that reads a run gets only the first 8,000 characters of the result of a step.
const PART = 7_900;
const ME = "@me";
const NOBODY = "@nobody";

type Choice = { only: string[]; hide: string[] };
/** The filters of the board (`TicketFilter` in logic.ts), the words, and the linked Jira projects. */
export type Search = {
  words: string;
  projects: string[];
  state: string;
  who: string;
  sort: string;
  updated: number;
  created: number;
  sprint: boolean;
  fields: Record<string, Choice>;
};

const quoted = (value: string) => `"${value.replace(/[\\"]/g, "\\$&")}"`;
const list = (values: string[]) => `(${values.map(quoted).join(", ")})`;
const JQL_FIELDS = {
  project: "project",
  status: "status",
  type: "issuetype",
  priority: "priority",
  label: "labels",
  component: "component",
};
/** Each ticket has these. So `is EMPTY` is not necessary for them. */
const NEVER_EMPTY = ["project", "status", "type"];

/** `ids`: the Jira accounts of each name. Jira finds a person only by the account. */
export function jqlOf(search: Search, ids: Record<string, string[]> = {}) {
  const all = [`project in ${list(search.projects)}`];
  if (search.state !== "all") all.push(`statusCategory ${search.state === "closed" ? "=" : "!="} Done`);
  if (search.who === "assigned") all.push("assignee = currentUser()");
  if (search.who === "authored") all.push("reporter = currentUser()");
  if (search.who === "mentioned") all.push("watcher = currentUser()");
  for (const [name, field] of Object.entries(JQL_FIELDS)) {
    const { only = [], hide = [] } = search.fields[name] ?? {};
    if (only.length > 0) all.push(`${field} in ${list(only)}`);
    if (hide.length === 0) continue;
    // Without this, Jira also leaves out the tickets that have no value.
    all.push(
      NEVER_EMPTY.includes(name)
        ? `${field} not in ${list(hide)}`
        : `(${field} is EMPTY OR ${field} not in ${list(hide)})`,
    );
  }
  const { only = [], hide = [] } = search.fields.assignee ?? {};
  const people = (names: string[]) =>
    names
      .filter((name) => name !== NOBODY)
      .flatMap((name) => (name === ME ? ["currentUser()"] : (ids[name] ?? [name]).map(quoted)))
      .join(", ");
  if (only.length > 0) {
    const who = people(only);
    const parts = [...(who ? [`assignee in (${who})`] : []), ...(only.includes(NOBODY) ? ["assignee is EMPTY"] : [])];
    all.push(parts.length > 1 ? `(${parts.join(" OR ")})` : parts[0]!);
  }
  if (hide.length > 0) {
    const who = people(hide);
    if (hide.includes(NOBODY)) all.push("assignee is not EMPTY");
    if (who) all.push(hide.includes(NOBODY) ? `assignee not in (${who})` : `(assignee is EMPTY OR assignee not in (${who}))`);
  }
  if (search.sprint) all.push("sprint in openSprints()");
  if (search.updated > 0) all.push(`updated >= -${search.updated}d`);
  if (search.created > 0) all.push(`created >= -${search.created}d`);
  // Jira reads other characters as operators.
  const words = search.words.replace(/[^\p{L}\p{N}]+/gu, " ").trim();
  if (words) all.push(`text ~ ${quoted(words)}`);
  return `${all.join(" AND ")} ORDER BY ${search.sort === "created" ? "created" : "updated"} DESC`;
}

function connect() {
  let login: { site: string; email: string; token: string };
  try {
    login = JSON.parse(readFileSync(`${homedir()}/.config/prompt-factory-2/jira.json`, "utf8"));
  } catch {
    throw new Error("The Jira token is not on this computer. Run scripts/install.sh --jira.");
  }
  const authorization = `Basic ${Buffer.from(`${login.email}:${login.token}`).toString("base64")}`;
  const call = async (path: string, body?: unknown): Promise<any> => {
    const answer = await fetch(`${login.site}/rest/api/3/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: { authorization, accept: "application/json", "content-type": "application/json" },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      signal: AbortSignal.timeout(20_000),
    }).catch(() => {
      throw new Error("Jira did not answer. Is this computer online?");
    });
    if (answer.ok) return answer.json();
    if (answer.status === 401) throw new Error("Jira refused the token. Run scripts/install.sh --jira again.");
    const problem = await answer.json().catch(() => null);
    throw new Error(problem?.errorMessages?.join(" ") || `Jira answered ${answer.status}.`);
  };
  return { site: login.site, call };
}

const unique = (names: string[]) => [...new Set(names)];
const time = (value: string) => new Date(value.replace(/([+-]\d\d)(\d\d)$/, "$1:$2")).toISOString();
const person = (user: any) => ({
  login: user.displayName?.trim() || user.accountId,
  name: user.displayName ?? null,
  avatarUrl: user.avatarUrls?.["48x48"] ?? null,
});

/** The tickets of one page, in the form that T3 Code gives to its own pages. */
export async function search(query: Search, next: string) {
  const { site, call } = connect();
  const ids: Record<string, string[]> = {};
  const { only = [], hide = [] } = query.fields.assignee ?? {};
  await Promise.all(
    unique([...only, ...hide])
      .filter((name) => name !== ME && name !== NOBODY)
      .map(async (name) => {
        const users: any[] = await call(`user/search?query=${encodeURIComponent(name)}`);
        const same = users.filter((user) => person(user).login === name).map((user) => user.accountId);
        if (same.length > 0) ids[name] = same;
      }),
  );
  const page = await call("search/jql", {
    jql: jqlOf(query, ids),
    maxResults: PAGE,
    fields: ["summary", "status", "project", "reporter", "assignee", "labels", "created", "updated", "resolutiondate"],
    ...(next ? { nextPageToken: next } : {}),
  });
  return {
    next: page.nextPageToken ?? "",
    tickets: page.issues.map(({ key, fields }: any) => {
      const closed = fields.status.statusCategory?.key === "done";
      return {
        tracker: "jira",
        host: "atlassian.net",
        scope: fields.project.key,
        key,
        displayKey: key,
        title: fields.summary,
        url: `${site}/browse/${key}`,
        author: fields.reporter ? person(fields.reporter) : null,
        state: { category: closed ? "closed" : "open", name: fields.status.name },
        createdAt: time(fields.created),
        updatedAt: time(fields.updated),
        closedAt: closed && fields.resolutiondate ? time(fields.resolutiondate) : null,
        assignees: fields.assignee ? [person(fields.assignee)] : [],
        labels: (fields.labels ?? []).map((name: string) => ({ name, color: null })),
        commentCount: 0,
      };
    }),
  };
}

/** What the menus of the filters show. */
export async function values(projects: string[]) {
  const { call } = connect();
  const [priorities, ...each] = await Promise.all([
    call("priority"),
    ...projects.map(async (key) => ({
      types: await call(`project/${encodeURIComponent(key)}/statuses`),
      components: await call(`project/${encodeURIComponent(key)}/components`),
    })),
  ]);
  const names = (items: any[]) => unique(items.map((item) => item.name));
  const types = each.flatMap((project) => project.types);
  return {
    status: names(types.flatMap((type) => type.statuses)),
    type: names(types),
    // In the order of Jira: the highest first.
    priority: names(priorities),
    component: names(each.flatMap((project) => project.components)).sort((a, b) => a.localeCompare(b)),
  };
}

/** The answer as JSON text. */
const answer = async (body: string) => {
  try {
    const { read, projects, next, ...query } = JSON.parse(body);
    return JSON.stringify(read === "values" ? await values(projects) : await search({ ...query, projects }, next));
  } catch (error) {
    // A step that fails starts again later. The user waits for this answer now.
    return JSON.stringify({ error: error instanceof Error ? error.message : String(error) });
  }
};

/** Parts of the text. As a result of a step, each one is small enough for the page. */
export function split(text: string) {
  const parts: string[] = [];
  for (let from = 0; from < text.length; ) {
    let size = PART;
    // T3 Code counts the characters of the JSON, where a quote has two.
    while (JSON.stringify(text.slice(from, from + size)).length > PART) size -= 100;
    parts.push(text.slice(from, from + size));
    from += size;
  }
  return parts;
}

workflow(
  "prompt-factory-jira",
  {
    version: 1,
    payload: WebhookRequest,
    triggers: [webhook("read", { key: (request) => JSON.parse(request.body).id })],
  },
  Effect.fn(function* (request) {
    const text = yield* step(
      "read",
      { returns: Schema.String },
      Effect.promise(() => answer(request.body)),
    );
    for (const [index, part] of split(text).entries())
      yield* step(`part ${index}`, { returns: Schema.String }, Effect.succeed(part));
    return yield* skip("A search of the board.");
  }),
);
