// The Jira search of the filters. Run: node --test tests/
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { after, test } from "node:test";

// T3 Code gives these names to a workflow. The tests use only the functions of the file.
const anything: any = new Proxy(function () {}, { get: () => anything, apply: () => anything });
Object.assign(globalThis, { T3: anything, Effect: anything, Schema: anything });

const home = mkdtempSync(`${tmpdir()}/pf-jira-`);
process.env.HOME = home;
after(() => rmSync(home, { recursive: true }));
const { jqlOf, search, split, values } = await import("../workflows/jira.ts");

const NONE = {
  words: "",
  projects: ["PAY"],
  state: "all",
  who: "all",
  sort: "updated",
  updated: 0,
  created: 0,
  sprint: false,
  fields: {},
};
const where = (change: object, ids?: Record<string, string[]>) =>
  jqlOf({ ...NONE, ...change }, ids).replace('project in ("PAY") AND ', "").replace(" ORDER BY updated DESC", "");

test("each filter is a part of the search", () => {
  assert.equal(jqlOf(NONE), 'project in ("PAY") ORDER BY updated DESC');
  assert.equal(
    jqlOf({ ...NONE, projects: ["PAY", "SHOP"], state: "open", who: "mentioned", sort: "created", sprint: true, updated: 30, created: 90 }),
    'project in ("PAY", "SHOP") AND statusCategory != Done AND watcher = currentUser() AND sprint in openSprints() AND updated >= -30d AND created >= -90d ORDER BY created DESC',
  );
  assert.equal(where({ fields: { type: { only: ["Bug", "Task"], hide: [] } } }), 'issuetype in ("Bug", "Task")');
  assert.equal(where({ fields: { status: { only: [], hide: ["Ready To Test"] } } }), 'status not in ("Ready To Test")');
});

test("a hidden value keeps the tickets that have no value", () => {
  assert.equal(
    where({ fields: { component: { only: [], hide: ["API"] }, label: { only: ["ui"], hide: ["old"] } } }),
    'labels in ("ui") AND (labels is EMPTY OR labels not in ("old")) AND (component is EMPTY OR component not in ("API"))',
  );
});

test("the assignee: me, nobody, and persons by their account", () => {
  const who = (only: string[], hide: string[], ids?: Record<string, string[]>) => where({ fields: { assignee: { only, hide } } }, ids);
  assert.equal(who(["@me", "@nobody"], []), "(assignee in (currentUser()) OR assignee is EMPTY)");
  assert.equal(who(["@nobody"], []), "assignee is EMPTY");
  assert.equal(who(["Ana Ruiz"], [], { "Ana Ruiz": ["a1", "a2"] }), 'assignee in ("a1", "a2")');
  assert.equal(who([], ["@me"]), "(assignee is EMPTY OR assignee not in (currentUser()))");
  assert.equal(who([], ["@nobody"]), "assignee is not EMPTY");
  assert.equal(who([], ["@nobody", "Leo"], { Leo: ["l1"] }), 'assignee is not EMPTY AND assignee not in ("l1")');
});

test("a value cannot change the search", () => {
  assert.equal(where({ fields: { type: { only: ['Bug") OR key in ("X\\'], hide: [] } } }), 'issuetype in ("Bug\\") OR key in (\\"X\\\\")');
  assert.equal(where({ words: 'wrong "currency" -x*' }), 'text ~ "wrong currency x"');
  assert.equal(where({ words: "?!" }), 'project in ("PAY")');
});

test("a long answer goes to the page in parts that T3 Code does not cut", () => {
  const text = JSON.stringify({ tickets: Array.from({ length: 100 }, (_, i) => ({ key: `PAY-${i}`, title: `Say "hello" 🎉 \\ ${"ñ".repeat(i)}` })) });
  const parts = split(text);
  assert.ok(parts.length > 1 && parts.length < 5);
  assert.ok(parts.every((part) => JSON.stringify(part).length <= 8000));
  // T3 Code keeps each part as JSON text.
  assert.equal(parts.map((part) => JSON.parse(JSON.stringify(part))).join(""), text);
  assert.deepEqual(split("{}"), ["{}"]);
  assert.equal(split('"'.repeat(20_000)).join("").length, 20_000);
});

test("the tickets have the form of T3 Code, and the menus have all values", async () => {
  await assert.rejects(values(["PAY"]), /install\.sh --jira/);
  mkdirSync(`${home}/.config/prompt-factory-2`, { recursive: true });
  writeFileSync(
    `${home}/.config/prompt-factory-2/jira.json`,
    JSON.stringify({ site: "https://acme.atlassian.net", email: "me@example.com", token: "secret" }),
  );
  const calls: Array<[string, any]> = [];
  const answers: Record<string, unknown> = {
    "user/search?query=Ana%20Ruiz": [{ accountId: "a1", displayName: "Ana Ruiz" }, { accountId: "a2", displayName: "Ana Ruiz Gil" }],
    "search/jql": {
      nextPageToken: "two",
      issues: [
        {
          key: "PAY-1",
          fields: {
            summary: "Wrong currency",
            status: { name: "Done", statusCategory: { key: "done" } },
            project: { key: "PAY" },
            reporter: null,
            assignee: { accountId: "a1", displayName: "Ana Ruiz" },
            labels: ["bug"],
            created: "2026-12-01T10:00:00.000+0100",
            updated: "2026-12-02T10:00:00.000+0000",
            resolutiondate: "2026-12-02T10:00:00.000+0000",
          },
        },
      ],
    },
    priority: [{ name: "High" }, { name: "Low" }],
    "project/PAY/statuses": [{ name: "Bug", statuses: [{ name: "To Do" }, { name: "Done" }] }, { name: "Task", statuses: [{ name: "To Do" }] }],
    "project/PAY/components": [{ name: "Web" }, { name: "API" }],
  };
  globalThis.fetch = (async (url: string, options: any) => {
    const path = url.replace("https://acme.atlassian.net/rest/api/3/", "");
    calls.push([path, options.body === undefined ? null : JSON.parse(options.body)]);
    assert.equal(options.headers.authorization, `Basic ${btoa("me@example.com:secret")}`);
    return Response.json(answers[path]);
  }) as never;

  const found = await search({ ...NONE, fields: { assignee: { only: ["Ana Ruiz"], hide: [] } } }, "one");
  assert.equal(found.next, "two");
  const [ticket] = found.tickets;
  assert.deepEqual(
    [ticket.key, ticket.scope, ticket.url, ticket.state, ticket.createdAt, ticket.closedAt, ticket.assignees[0].login, ticket.labels],
    ["PAY-1", "PAY", "https://acme.atlassian.net/browse/PAY-1", { category: "closed", name: "Done" }, "2026-12-01T09:00:00.000Z", "2026-12-02T10:00:00.000Z", "Ana Ruiz", [{ name: "bug", color: null }]],
  );
  // Only the account with exactly this name.
  assert.match(calls[1]![1].jql, /assignee in \("a1"\)/);
  assert.equal(calls[1]![1].nextPageToken, "one");

  assert.deepEqual(await values(["PAY"]), { status: ["To Do", "Done"], type: ["Bug", "Task"], priority: ["High", "Low"], component: ["API", "Web"] });

  globalThis.fetch = (async () => Response.json({ errorMessages: ["The value 'X' does not exist."] }, { status: 400 })) as never;
  await assert.rejects(values(["PAY"]), /The value 'X' does not exist\./);
  globalThis.fetch = (async () => new Response("", { status: 401 })) as never;
  await assert.rejects(values(["PAY"]), /refused the token/);
  globalThis.fetch = (async () => Promise.reject(new TypeError("fetch failed"))) as never;
  await assert.rejects(values(["PAY"]), /Jira did not answer/);
});
