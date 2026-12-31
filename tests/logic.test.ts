// The rules of the board. Run: node --test tests/
import assert from "node:assert/strict";
import { test } from "node:test";

import {
  asksMore,
  branchName,
  choiceOf,
  choiceText,
  duration,
  firstMessage,
  firstSentence,
  fixPipelineLabel,
  fixPipelineMessage,
  freeName,
  keysIn,
  laneOf,
  ME,
  mergeRequests,
  mergeRequestsOnCard,
  NO_FILTER,
  pipelineNote,
  NOBODY,
  questionDetail,
  render,
  setValue,
  shows,
  stepText,
  withoutJiraFields,
  withoutKey,
  type Field,
  type TicketFilter,
} from "../frontend/src/components/board/logic.ts";

const thread = (values: object = {}) =>
  ({
    settledAt: null,
    hasPendingApprovals: false,
    hasPendingUserInput: false,
    latestRun: { status: "completed" },
    runtime: { status: "idle" },
    pullRequests: [],
    ...values,
  }) as unknown as Parameters<typeof laneOf>[0];
const auto = (status: string, values: object = {}, question?: object) =>
  ({ run: { status, result: null, ...values }, question }) as unknown as Parameters<
    typeof laneOf
  >[1];
const pullRequest = (snapshot: object | null, url = "https://github.com/acme/shop/pull/7") => ({
  url,
  number: Number(url.split("/").at(-1)),
  linkedAt: "2026-12-29T10:00:00.000Z",
  source: "linked",
  snapshot: snapshot && {
    state: "open",
    isDraft: false,
    checksState: null,
    headBranch: "fix/cart",
    reviewDecision: null,
    mergeability: "mergeable",
    ...snapshot,
  },
});

test("a lane is the state of the thread", () => {
  assert.equal(laneOf(thread()), "check");
  assert.equal(laneOf(thread({ runtime: { status: "running" } })), "working");
  assert.equal(laneOf(thread({ runningSubagentCount: 1 })), "working");
  assert.equal(laneOf(thread({ remoteWorking: true })), "working");
  assert.equal(
    laneOf(thread({ latestRun: { status: "failed" }, runtime: { status: "running" } })),
    "working",
  );
  assert.equal(laneOf(thread({ hasPendingUserInput: true, runtime: { status: "running" } })), "needs");
  assert.equal(laneOf(thread({ hasPendingApprovals: true })), "needs");
  assert.equal(laneOf(thread({ latestRun: { status: "failed" } })), "needs");
  assert.equal(laneOf(thread({ pullRequests: [pullRequest(null)] })), "mr");
  assert.equal(laneOf(thread({ settledAt: "2026-12-29T10:00:00Z", hasPendingApprovals: true })), "done");
});

test("a thread that waits for its background work is not ready to check", () => {
  const waits = (task: object, values: object = {}) =>
    laneOf(thread({ pendingBackgroundTasks: [{ taskId: "t1", ...task }], ...values }));
  assert.equal(waits({ kind: "background_task" }), "working");
  assert.equal(waits({ kind: "subagent" }), "working");
  assert.equal(waits({ kind: "command", awaited: true }), "working");
  assert.equal(waits({ kind: "monitor", awaited: true }), "working");
  // A merge request does not end the work, and the error or the question of the agent comes first.
  assert.equal(waits({ kind: "background_task" }, { pullRequests: [pullRequest(null)] }), "working");
  assert.equal(waits({ kind: "background_task" }, { latestRun: { status: "failed" } }), "needs");
  assert.equal(waits({ kind: "background_task" }, { hasPendingUserInput: true }), "needs");
  // Nobody waits for a dev server.
  assert.equal(waits({ kind: "command" }), "check");
  assert.equal(waits({ kind: "monitor" }), "check");
  // The agent only watches its merge request.
  const watch = { taskId: "pull-request-watch:git.acme.test/a/b#7", kind: "monitor", awaited: true };
  assert.equal(waits(watch, { pullRequests: [pullRequest(null)] }), "mr");
});

test("Autopilot holds a thread in Working until it needs the user or ends", () => {
  assert.equal(laneOf(thread(), auto("running")), "working");
  assert.equal(laneOf(thread(), auto("waiting")), "working");
  assert.equal(laneOf(thread(), auto("waiting", {}, {})), "needs");
  assert.equal(laneOf(thread(), auto("paused")), "needs");
  assert.equal(laneOf(thread(), auto("completed")), "check");
  assert.equal(
    laneOf(thread(), auto("completed", { result: "Merge request: https://git.acme.test/a/b/-/merge_requests/88" })),
    "mr",
  );
  assert.equal(laneOf(thread(), auto("completed", { result: "No merge request. Nothing changed." })), "check");
});

test("a card waits for its pipeline in Merge request, and takes no place of an agent", () => {
  const at = (name: string) => auto("waiting", { progress: { done: 3, failed: 0, step: { name } } });
  assert.equal(laneOf(thread(), at("merge-request-1")), "working");
  assert.equal(laneOf(thread(), at("pipeline-read")), "mr");
  assert.equal(laneOf(thread(), at("pipeline-wait-1")), "mr");
  assert.equal(laneOf(thread(), at("pipeline-fix-1")), "working");
  assert.equal(laneOf(thread(), at("pipeline-start-2")), "mr");
  // The user sent a message to the agent.
  assert.equal(laneOf(thread({ runtime: { status: "running" } }), at("pipeline-wait-2")), "working");
  assert.equal(laneOf(thread(), auto("waiting", { progress: { step: { name: "pipeline-stuck-3" } } }, {})), "needs");
});

test("the card says what Autopilot could not do with the pipeline", () => {
  const url = "https://git.acme.test/a/b/-/merge_requests/88";
  const ended = (more: string) => auto("completed", { result: `Merge request: ${url}${more}` });
  assert.equal(pipelineNote(ended("")), "");
  assert.equal(pipelineNote(ended("\nThe pipeline did not end in one day.")), "The pipeline did not end in one day.");
  assert.equal(pipelineNote(auto("completed", { result: "No merge request.\nNothing changed." })), "");
  assert.equal(mergeRequests(thread() as never, ended("\nNote."))[0]!.url, url);
  assert.equal(laneOf(thread(), ended("\nNote.")), "mr");
});

test("a merge request says its pipeline, its review and its conflicts", () => {
  const first = (snapshot: object | null) =>
    mergeRequests(thread({ pullRequests: [pullRequest(snapshot)] }) as never)[0]!;
  assert.deepEqual(first(null), {
    name: "#7",
    url: "https://github.com/acme/shop/pull/7",
    text: "",
    tone: "plain",
    open: true,
  });
  assert.equal(first({ checksState: "passing", reviewDecision: "approved" }).text, "Pipeline passed · Approved");
  assert.equal(first({ checksState: "passing" }).tone, "good");
  assert.equal(first({ checksState: "passing", mergeability: "conflicting" }).tone, "bad");
  assert.equal(first({ state: "merged" }).text, "Merged");
  assert.equal(first({}).text, "Open");
  const gitlab = pullRequest(null, "https://git.acme.test/a/b/-/merge_requests/88");
  assert.equal(mergeRequests(thread({ pullRequests: [gitlab] }) as never)[0]!.name, "!88");
});

test("a card shows the newest open merge request and counts the other open ones", () => {
  const onCard = (...states: ReadonlyArray<string | null>) => {
    const pullRequests = states.map((state, index) =>
      pullRequest(state === null ? null : { state }, `https://github.com/acme/shop/pull/${index + 1}`),
    );
    const { first, more } = mergeRequestsOnCard(mergeRequests(thread({ pullRequests }) as never));
    return [first?.name, more.map((each) => each.name)];
  };
  assert.deepEqual(onCard(), [undefined, []]);
  assert.deepEqual(onCard("merged", "open", "merged"), ["#2", []]);
  assert.deepEqual(onCard("open", "merged", "open", "closed", "open"), ["#5", ["#3", "#1"]]);
  assert.deepEqual(onCard("merged", "closed", "merged"), ["#3", []]);
  // T3 Code did not read this one yet, so it can be open.
  assert.deepEqual(onCard("merged", null), ["#2", []]);
  // Newest is the time of the link: the numbers of two repositories do not compare.
  const early = pullRequest({}, "https://github.com/acme/shop/pull/90");
  const late = { ...pullRequest({}, "https://github.com/acme/app/pull/4"), linkedAt: "2026-12-30T10:00:00.000Z" };
  assert.equal(mergeRequests(thread({ pullRequests: [early, late] }) as never)[0]!.name, "#4");
});

test("the agent fixes only the failed pipelines of open merge requests", () => {
  const all = (...snapshots: ReadonlyArray<object>) =>
    mergeRequests(
      thread({
        pullRequests: snapshots.map((snapshot, index) =>
          pullRequest(snapshot, `https://git.acme.test/a/b/-/merge_requests/${index + 1}`),
        ),
      }) as never,
    );
  const failed = (list: ReturnType<typeof all>) => list.filter((each) => each.fix !== undefined);
  const label = (list: ReturnType<typeof all>) =>
    fixPipelineLabel(failed(list), mergeRequestsOnCard(list).first);
  const fails = { checksState: "failing" };

  assert.equal(all(fails)[0]!.text, "Pipeline failed");
  assert.equal(all(fails)[0]!.fix, "fix/cart");
  assert.deepEqual(
    failed(all({ checksState: "passing" }, { checksState: "pending" }, {}, { ...fails, state: "merged" })),
    [],
  );
  assert.equal(label(all(fails)), "Fix the pipeline");
  // The card shows !2, the newest one.
  assert.equal(label(all(fails, { checksState: "passing" })), "Fix the pipeline of !1");
  assert.equal(label(all(fails, fails)), "Fix 2 pipelines");

  const one = fixPipelineMessage(failed(all(fails)));
  assert.match(one, /^The pipeline of this merge request failed\. Fix it\.\n\n- https:\/\/git\.acme\.test\/a\/b\/-\/merge_requests\/1 \(branch `fix\/cart`\)\n\n1\. /);
  const two = fixPipelineMessage(failed(all(fails, fails)));
  assert.match(two, /^The pipelines of these merge requests failed\..*\n\n- .*\/2 .*\n- .*\/1 /);
  const github = mergeRequests(thread({ pullRequests: [pullRequest(fails)] }) as never);
  assert.match(fixPipelineMessage(github), /^The pipeline of this pull request failed\./);
});

test("the search finds keys and links, else it searches the words", () => {
  assert.deepEqual(keysIn("pay-1, SHOP-22"), ["PAY-1", "SHOP-22"]);
  assert.deepEqual(keysIn("https://acme.atlassian.net/browse/PAY-7 PAY-7"), ["PAY-7"]);
  assert.deepEqual(keysIn("https://acme.atlassian.net/jira/software/projects/PAY/boards/3?selectedIssue=PAY-9"), ["PAY-9"]);
  assert.equal(keysIn("PAY-1 currency"), null);
  assert.equal(keysIn("https://acme.atlassian.net/wiki"), null);
  assert.equal(keysIn("  "), null);
});

test("a value is shown alone, hidden, or neither", () => {
  const only = setValue(NO_FILTER, "status", "To Do", "only");
  assert.deepEqual(choiceOf(only, "status"), { only: ["To Do"], hide: [] });
  const hide = setValue(only, "status", "To Do", "hide");
  assert.deepEqual(choiceOf(hide, "status"), { only: [], hide: ["To Do"] });
  // The last value takes its filter away, so the filter is the same as at the start.
  assert.deepEqual(setValue(hide, "status", "To Do", "all"), NO_FILTER);
});

const choose = (...all: Array<[Field, string, "only" | "hide"]>) =>
  all.reduce((filter, [field, value, to]) => setValue(filter, field, value, to), NO_FILTER);

test("the button of a filter says its choice", () => {
  const text = (...all: Array<[string, "only" | "hide"]>) =>
    choiceText(choiceOf(choose(...all.map(([value, to]) => ["type", value, to] as [Field, string, "only" | "hide"])), "type"));
  assert.equal(text(), "");
  assert.equal(text(["Bug", "only"], ["Epic", "hide"]), "Bug, not Epic");
  assert.equal(text(["Bug", "only"], ["Task", "only"], ["Epic", "hide"], ["Story", "hide"]), "2 selected, not 2");
  assert.equal(choiceText({ only: [NOBODY], hide: [ME] }), "Unassigned, not Me");
});

test("the filters of the tickets that T3 Code gives", () => {
  const now = Date.parse("2026-12-30T12:00:00.000Z");
  const all = [
    { key: "PAY-1", scope: "PAY", state: "To Do", who: "Ana Ruiz", labels: ["bug", "refunds"], updated: "2026-12-29", created: "2026-11-01" },
    { key: "PAY-2", scope: "PAY", state: "Ready To Test", who: "Leo Sosa", labels: ["bug"], updated: "2026-12-20", created: "2026-12-19" },
    { key: "SHOP-3", scope: "SHOP", state: "To Do", who: null, labels: [], updated: "2026-10-01", created: "2026-10-01" },
  ].map((each) => ({
    displayKey: each.key,
    scope: each.scope,
    state: { name: each.state },
    assignees: each.who === null ? [] : [{ login: each.who }],
    labels: each.labels.map((name) => ({ name })),
    updatedAt: `${each.updated}T10:00:00.000Z`,
    createdAt: `${each.created}T10:00:00.000Z`,
  }));
  const found = (filter: TicketFilter) =>
    all.filter((each) => shows(filter, each as never, "Leo Sosa", now)).map((each) => each.displayKey).join(" ");
  assert.equal(found(NO_FILTER), "PAY-1 PAY-2 SHOP-3");
  assert.equal(found(choose(["status", "Ready To Test", "hide"])), "PAY-1 SHOP-3");
  assert.equal(found(choose(["project", "PAY", "only"], ["status", "To Do", "only"])), "PAY-1");
  // One filter: any of the values. Two filters: both.
  assert.equal(found(choose(["label", "refunds", "only"], ["label", "bug", "only"])), "PAY-1 PAY-2");
  assert.equal(found(choose(["label", "bug", "only"], ["label", "refunds", "hide"])), "PAY-2");
  // A ticket without a label stays when a label is hidden.
  assert.equal(found(choose(["label", "bug", "hide"])), "SHOP-3");
  assert.equal(found(choose(["assignee", ME, "only"], ["assignee", NOBODY, "only"])), "PAY-2 SHOP-3");
  assert.equal(found(choose(["assignee", ME, "hide"])), "PAY-1 SHOP-3");
  assert.equal(found(choose(["assignee", NOBODY, "hide"], ["assignee", "Ana Ruiz", "hide"])), "PAY-2");
  assert.equal(found({ ...NO_FILTER, updated: 7 }), "PAY-1");
  assert.equal(found({ ...NO_FILTER, created: 30 }), "PAY-2");
});

test("without the Jira token, the filters of Jira are off", () => {
  const filter = { ...choose(["type", "Bug", "only"], ["label", "bug", "only"]), sprint: true };
  assert.deepEqual(withoutJiraFields(filter), choose(["label", "bug", "only"]));
  assert.equal(asksMore(filter), true);
  assert.equal(asksMore({ ...NO_FILTER, state: "all", who: "assigned", sort: "created" }), false);
});

const ticket = {
  displayKey: "PAY-12",
  title: "Wrong currency",
  url: "https://acme.atlassian.net/browse/PAY-12",
  state: { name: "To Do" },
  labels: [{ name: "refunds" }],
  body: "The email shows {{key}}.",
  comments: [],
} as unknown as NonNullable<Parameters<typeof firstMessage>[0]["ticket"]>;

test("the prompt gets the ticket one time, and always gets it", () => {
  const message = (prompt: string) => firstMessage({ prompt, ticket, worktree: true, autopilot: false });
  // A placeholder in the text of a ticket stays as it is.
  assert.match(message("Do this.\n\n{{ticket}}"), /The email shows \{\{key\}\}\./);
  assert.equal(message("{{ticket}}").split("Ticket: PAY-12").length, 2);
  assert.match(message("Fix {{key}} quickly."), /^Fix PAY-12 quickly\.\n\nTicket: PAY-12 - Wrong currency/);
  assert.match(message("{{unknown}} {{ticket}}"), /^\{\{unknown\}\}/);
  assert.match(message("x"), /Start the commit message with "PAY-12: "/);
});

test("a thread with Autopilot asks in its message, not with a tool", () => {
  const rules = (autopilot: boolean) =>
    firstMessage({ prompt: "Do it", ticket: null, worktree: false, autopilot });
  assert.match(rules(true), /Do not use a question tool/);
  assert.match(rules(false), /ask with your question tool/);
  assert.match(rules(false), /Work in the project folder/);
});

test("render leaves no gap for an empty value", () => {
  assert.equal(render("A\n\n{{labels}}\n\nB", { labels: "" }), "A\n\nB");
});

test("a branch name is one that git accepts", () => {
  assert.equal(branchName("t3/", "PAY-12", "Refund: wrong currency!"), "t3/pay-12-refund-wrong-currency");
  assert.equal(branchName("", "", "¿?"), "task");
  assert.equal(branchName("/my team/", "PAY-1", "x"), "my-team/pay-1-x");
});

test("a second thread of a ticket gets its own branch", () => {
  assert.equal(freeName("t3/pay-12-x", ["main", "t3/pay-12-xy"]), "t3/pay-12-x");
  assert.equal(freeName("t3/pay-12-x", ["t3/pay-12-x"]), "t3/pay-12-x-2");
  assert.equal(freeName("t3/pay-12-x", ["origin/t3/pay-12-x", "t3/pay-12-x-2"]), "t3/pay-12-x-3");
});

test("the card shows short texts", () => {
  assert.equal(withoutKey("PAY-12: Wrong currency", "PAY-12"), "Wrong currency");
  assert.equal(withoutKey("PAY-12", "PAY-12"), "PAY-12");
  assert.equal(firstSentence("## Done\nMore"), "Done");
  assert.equal(firstSentence("**Fixed** v1.2 of `pay`. Then more."), "Fixed v1.2 of pay.");
  assert.equal(firstSentence("x".repeat(300)).length, 180);
  const from = "2026-12-29T10:00:00Z";
  assert.equal(duration(from, "2026-12-29T10:00:40Z", 0), "");
  assert.equal(duration(from, "2026-12-29T10:09:40Z", 0), "9 min");
  assert.equal(duration(from, null, Date.parse("2026-12-29T12:30:00Z")), "2 h");
});

test("the steps of the workflow have a text", () => {
  assert.deepEqual(stepText("qa-2"), { text: "QA checks it", round: 2 });
  assert.deepEqual(stepText("answer-1", { sure: true, answer: "EUR" }), { text: "Answered: EUR" });
  assert.deepEqual(stepText("merge-request-failed-1"), { text: "The merge request failed" });
  assert.deepEqual(stepText("pipeline-fix-2"), { text: "Fix the pipeline", round: 2 });
  assert.equal(stepText("pipeline-read"), null);
  assert.equal(stepText("@pool:x"), null);
  assert.equal(
    questionDetail({ request: { data: { summary: "Half done.", why: "Two prices." } } } as never),
    "Half done.\n\nAutopilot was not sure: Two prices.",
  );
});
