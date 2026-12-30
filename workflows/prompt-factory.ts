// Prompt Factory Autopilot, a T3 Code workflow. The board starts one run for each thread.
// The thread's own agent writes the code. This run then checks the work, sends problems back,
// answers questions when the user allows it, and lets the agent open the merge request and
// repair its pipeline.
const { workflow, agent, ask, pullRequests, sleep, step, stop, subject, title, webhook, WebhookRequest } = T3;

const WRITE = "Write an answer";
const STOP = "Stop Autopilot";
const AGAIN = "Fix them again";
const REPAIR = "Fix it again";
const LEAVE = "Leave it";
const ACCEPT = "Accept the work";
/** After these repairs of the pipeline, the run asks the user. */
const REPAIRS = 2;

const Job = Schema.Struct({
  // A new id is a new run. The same id is the same run.
  id: Schema.String.check(Schema.isMinLength(1)),
  threadId: Schema.String.check(Schema.isMinLength(1)),
  project: Schema.String.check(Schema.isMinLength(1)),
  worktreePath: Schema.NullOr(Schema.String),
  // The mode of the thread, so that no helper gets more access than it has.
  runtimeMode: Schema.Literals(["approval-required", "auto-accept-edits", "auto", "full-access"]),
  model: Schema.Struct({
    instanceId: Schema.String,
    model: Schema.String,
    options: Schema.optional(
      Schema.Array(Schema.Struct({ id: Schema.String, value: Schema.Union([Schema.String, Schema.Boolean]) })),
    ),
  }),
  name: Schema.String,
  key: Schema.String,
  url: Schema.String,
  task: Schema.String,
  answerForMe: Schema.Boolean,
  answerRules: Schema.String,
  qaRules: Schema.String,
  qaRounds: Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 10 })),
  mergeRequest: Schema.Boolean,
  // What the agent does when the pipeline of the merge request fails. Empty: nothing.
  fixPipeline: Schema.String,
});

const Work = Schema.Struct({
  result: Schema.Literals(["done", "no_change", "needs_input"]).annotate({
    description:
      "done: the work is finished and committed. no_change: the code already does what the task asks. needs_input: you cannot continue without an answer.",
  }),
  summary: Schema.String.annotate({
    description: "One short sentence with the result, then at most 6 short bullets: what you changed and the proof that it works.",
  }),
  question: Schema.String.annotate({ description: "For needs_input: one question. Else empty." }),
  options: Schema.Array(Schema.String).annotate({
    description: "For needs_input: 2 to 4 short answers, your recommendation first. Else empty.",
  }),
});
const Finding = Schema.Struct({
  text: Schema.String.annotate({ description: "The problem and what to change, in one sentence." }),
  severity: Schema.Literals(["blocker", "minor"]),
  evidence: Schema.String.annotate({ description: "The command and its output, the steps and what happened, or file:line." }),
});
const Qa = Schema.Struct({
  verdict: Schema.Literals(["pass", "fail"]),
  summary: Schema.String,
  findings: Schema.Array(Finding),
});
const Answer = Schema.Struct({ sure: Schema.Boolean, answer: Schema.String, reason: Schema.String });
const MergeRequest = Schema.Struct({
  result: Schema.Literals(["opened", "nothing", "failed"]),
  url: Schema.String,
  detail: Schema.String,
});

const REPORT =
  "Autopilot asks for your report. Do not start new work only for this message. If your work is not finished, finish it first.";

const numbered = (findings: ReadonlyArray<typeof Finding.Type>) =>
  findings.map((f, i) => `${i + 1}. ${f.text}${f.evidence ? `\n   Evidence: ${f.evidence}` : ""}`).join("\n");

workflow(
  "prompt-factory",
  {
    version: 2,
    payload: WebhookRequest,
    returns: Schema.String,
    triggers: [webhook("start", { key: (request) => JSON.parse(request.body).id })],
  },
  Effect.fn(function* (request) {
    const read = Schema.decodeUnknownOption(Schema.fromJsonString(Job))(request.body);
    if (Option.isNone(read)) return yield* stop("The board and this workflow are not the same version. Install Prompt Factory again.");
    const job = read.value;
    yield* title(job.name);
    yield* subject({ threadId: job.threadId });

    const thread = { threadId: job.threadId };
    /** A helper has its own thread, in the files of the ticket's thread. */
    const helper = {
      project: job.project,
      workspace: job.worktreePath === null ? { type: "root" } : { type: "existing_worktree", worktreePath: job.worktreePath },
      runtimeMode: job.runtimeMode,
      model: job.model,
    };
    let asked = 0;

    /** The answer to the agent's question: from the helper when it is sure, else from the user. */
    const answerTo = Effect.fn(function* (work: typeof Work.Type) {
      const question = work.question.trim() || work.summary;
      let why = "";
      if (job.answerForMe) {
        const found = yield* agent.try(`answer-${asked}`, {
          ...helper,
          title: `Answer · ${job.name}`,
          returns: Answer,
          timeout: "30 minutes",
          brief: `An agent works on a task and asked the user a question. You answer for the user, but only when you are sure. The user reads your answer later.

${job.task}

## The work so far
${work.summary}

The code is in your folder. Read it to check facts. Do not change, create or delete a file, and do not run git commands that change the checkout.

## The question
${question}
${work.options.map((option) => `- ${option}`).join("\n")}

## When to answer
${job.answerRules}

## Report
- sure = true: the agent gets your answer at once and continues with it. Say why in reason.
- sure = false: the question waits for the user. Say why in reason.
Never invent facts.`,
        });
        if (found.outcome !== "failed") {
          if (found.value.sure && found.value.answer.trim()) return `${found.value.answer.trim()}\n\n(${found.value.reason.trim()})`;
          why = found.value.reason.trim();
        }
      }
      const options = [...new Set(work.options.map((option) => option.trim()))].filter(
        (option) => option && option !== WRITE && option !== STOP,
      );
      const reply = yield* ask(`decide-${asked}`, {
        title: question,
        choices: [...options.slice(0, 4), WRITE, STOP],
        data: { summary: work.summary, ...(why ? { why } : {}) },
      });
      if (Option.isNone(reply) || reply.value.choice === STOP) return yield* stop("You stopped Autopilot.");
      const written = reply.value.reason?.trim() ?? "";
      return reply.value.choice === WRITE ? written : written ? `${reply.value.choice}\n\n${written}` : reply.value.choice;
    });

    /** One piece of work of the thread's agent, with all its questions answered. */
    const lead = Effect.fn(function* (name: string, brief: string) {
      let turn = yield* agent(name, { thread, brief, returns: Work });
      while (turn.value.result === "needs_input") {
        asked += 1;
        const answer = yield* answerTo(turn.value);
        turn = yield* agent(`continue-${asked}`, {
          thread,
          returns: Work,
          brief: `The answer to your question:\n\n${answer}\n\nContinue and finish the work. Then report.`,
        });
      }
      return turn.value;
    });

    /** Waits for the pipeline, and lets the agent repair it. Gives the result of the run. */
    const watchPipeline = Effect.fn(function* (url: string) {
      const result = `Merge request: ${url}`;
      const request = { project: job.project, url };
      // A wait on something that T3 Code cannot read says nothing until its time is over.
      const seen = yield* step.try(
        "pipeline-read",
        { returns: Schema.Void, retry: { times: 3, schedule: Schedule.exponential("5 seconds") } },
        Effect.asVoid(pullRequests.read(request)),
      );
      // The reason is long. T3 Code shows it in the steps of the run.
      if (seen.outcome === "failed")
        return `${result}\nT3 Code cannot read this pipeline. Check Settings → Source control & issues.`;
      let limit = REPAIRS;
      let repair = "";
      for (let round = 1; ; round += 1) {
        // After a push, the host shows the old pipeline until the new one starts.
        if (round > 1) yield* sleep(`pipeline-start-${round}`, "1 minute");
        const found = yield* pullRequests.wait(`pipeline-wait-${round}`, request, { until: "checks", timeout: "1 day" });
        if (Option.isNone(found)) return `${result}\nThe pipeline did not end in one day.`;
        if (found.value.state !== "open" || found.value.checks !== "failing") return result;
        if (round > limit) {
          const reply = yield* ask(`pipeline-stuck-${round}`, {
            title: `The pipeline still fails after ${round - 1} repairs.`,
            choices: [REPAIR, LEAVE],
            data: { summary: repair },
          });
          if (Option.isNone(reply) || reply.value.choice !== REPAIR) return result;
          limit += 1;
        }
        const done = yield* lead(
          `pipeline-fix-${round}`,
          `The pipeline of your merge request failed: ${url}\n\n${job.fixPipeline}\n\nThen report. If you changed no code, report no_change.`,
        );
        repair = done.summary;
      }
    });

    let work = yield* lead("work", REPORT);
    if (work.result === "no_change") return `No change was necessary. ${work.summary}`;

    let limit = job.qaRounds;
    let last = "";
    for (let round = 1; limit > 0; round += 1) {
      const { value: qa } = yield* agent(`qa-${round}`, {
        ...helper,
        title: `QA ${round} · ${job.name}`,
        returns: Qa,
        timeout: "3 hours",
        brief: `You are the QA reviewer of a task. Another agent did the work.

${job.task}

## The work
${work.summary}

The code is in your folder, on the branch of the task. Compare it with the branch that it started from.
${last ? `\n## The problems of the last round\n${last}\n\nCheck these first. The developer says:\n${work.summary}\n` : ""}
## What to check
${job.qaRules}

## Report
Do not change the code and do not commit. Only check and report.

A finding is a blocker only when one of these is true, and you can show the evidence:
- A requirement or acceptance criterion of the task is not met.
- The change causes a bug or a regression.
- The tests fail.
All other findings are minor: style, names, cases that the task does not ask for, problems that were there before. Minor findings do not send the work back.

Report pass when there is no blocker.`,
      });
      const blockers = qa.findings.filter((finding) => finding.severity === "blocker");
      if (blockers.length === 0) break;
      last = numbered(blockers);
      if (round >= limit) {
        const reply = yield* ask(`stuck-${round}`, {
          title: `QA still finds ${blockers.length === 1 ? "a problem" : `${blockers.length} problems`} after ${round === 1 ? "1 round" : `${round} rounds`}.`,
          choices: [AGAIN, ACCEPT, STOP],
          data: { summary: last },
        });
        if (Option.isNone(reply) || reply.value.choice === STOP) return yield* stop("You stopped Autopilot.");
        if (reply.value.choice === ACCEPT) break;
        if (reply.value.reason?.trim()) last += `\n\nThe user says: ${reply.value.reason.trim()}`;
        limit += 1;
      }
      work = yield* lead(
        `fix-${round}`,
        `QA found these problems in your work:\n\n${last}\n\nFix each one, or say why it is not a problem. Commit your changes. Then report.`,
      );
    }

    if (!job.mergeRequest) return work.summary;
    for (let attempt = 1; ; attempt += 1) {
      const { value: opened } = yield* agent(`merge-request-${attempt}`, {
        thread,
        returns: MergeRequest,
        brief: `Push your branch and open the merge request (on GitHub: the pull request).
- Commit first if you have changes that are not committed.
- Its target is the branch that you started from.${job.key ? `\n- Start its title with "${job.key}: ", and put the link of the ticket in the description: ${job.url}` : ""}
- In the description, say what you changed and how you tested it, in a few lines.
- Link it to this thread with T3 Code's link_pull_request tool, when you have that tool.
- If there is nothing to merge, do not open one. Report nothing, and say why in detail.`,
      });
      if (opened.result === "nothing") return `No merge request. ${opened.detail}`;
      if (opened.result === "opened") {
        const url = opened.url.trim();
        return job.fixPipeline ? yield* watchPipeline(url) : `Merge request: ${url}`;
      }
      const reply = yield* ask(`merge-request-failed-${attempt}`, {
        title: opened.detail.trim() || "The merge request failed.",
        choices: ["Try again", LEAVE],
        data: { summary: work.summary },
      });
      if (Option.isNone(reply) || reply.value.choice !== "Try again") return "The merge request was not opened.";
    }
  }),
);
