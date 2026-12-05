"use strict";
/*
 * Optimize (a MOCK): find why a run used so many tokens, and suggest changes.
 *
 * How the real feature works:
 * 1. Digest. Prompt Factory reads the agent logs of a run (or of all the runs in a period)
 *    and makes a short digest WITHOUT an agent: the context size per request, the tool
 *    results by tool, the largest results, the files read again, the compactions and the QA
 *    rounds. It costs no tokens. The logs can be several MB, too large for an agent to read.
 * 2. Optimize agent. On the user's click, an agent reads the digest. It opens the raw log
 *    only for proof. It returns findings (with evidence and the tokens they cost) and
 *    suggested changes: a prompt template diff, a repo note, a setting, a model per step.
 * 3. Approval. No change applies without the user's approval. Prompt Factory then keeps the
 *    date of the change and compares the numbers of the tickets before and after it.
 * The data here is SAMPLE DATA. Uses app.js and stats.js globals.
 */

const optUi = {
  scope: null, // { kind: "task", key } | { kind: "period", days }
  phase: {}, // scope id → "idle" | "running" | "done"
  progress: {}, // scope id → lines done while it runs
  decisions: {}, // suggestion id → "approved" | "dismissed"
  auto: "off",
  ctx: null, // the context chart of the open page, for its tooltip
  // Changes from before this session, with their effect on the tickets after them.
  applied: [
    {
      id: "old-haiku",
      kind: "Model",
      title: "Triage on claude-haiku-5-5",
      at: Date.now() - 38 * 86400e3,
      effects: [
        { label: "Triage cost per ticket", before: 0.62, after: 0.18, fmt: fmtCost, good: "down" },
        { label: "QA first pass", before: 0.53, after: 0.54, fmt: fmtPct, good: "up", pts: true },
      ],
      tickets: 21,
    },
    {
      id: "old-tests",
      kind: "Repo note",
      title: "Test command for one module (billing-service)",
      at: Date.now() - 21 * 86400e3,
      effects: [
        { label: "Developer cache reads per ticket", before: 22.4e6, after: 14.1e6, fmt: fmtCompact, good: "down" },
        { label: "QA first pass", before: 0.52, after: 0.58, fmt: fmtPct, good: "up", pts: true },
      ],
      tickets: 12,
    },
  ],
};

const optId = (s) => (s.kind === "task" ? `task:${s.key}` : `period:${s.days}`);

function openOptimize(scope) {
  optUi.scope = scope;
  statsUi.page = "optimize";
  renderStats();
  $("#stats-view").scrollTop = 0;
  $("#stats-view").focus({ preventScroll: true });
}
function closeOptimize() {
  statsUi.page = "stats";
  renderStats();
  $("#stats-view").focus({ preventScroll: true });
}

// ------------------------------------------------------------ sample digest

function optHash(s) {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return h >>> 0;
}

/**
 * The context size of each request of a task. Each request reads the full context again,
 * so the sum of these sizes is about the cache reads and writes of the step.
 */
function optContext(t) {
  const rnd = statsRandom(optHash(t.key));
  const points = [];
  const marks = [];
  for (const s of t.steps) {
    if (s.remote || !s.requests) continue;
    const n = s.requests;
    const raw = [];
    let v = 1;
    const compactAt = s.kind === "implement" && n > 150 ? Math.round(n * 0.68) : -1;
    for (let i = 0; i < n; i++) {
      if (i === compactAt) v *= 0.3;
      v += 0.02 + rnd() * 0.04 + (rnd() < 0.05 ? 0.4 + rnd() * 0.8 : 0); // a large tool result now and then
      raw.push(v);
    }
    // About the cache reads of the step, but never more than a context window before compaction.
    const k = Math.min((s.cacheRead + s.cacheWrite) / raw.reduce((a, b) => a + b, 0), 165e3 / Math.max(...raw));
    const name = `${STEP_NAMES[s.kind]}${s.round > 1 || s.kind === "qa" ? ` ${s.round}` : ""}`;
    marks.push({ at: points.length, name, compact: compactAt >= 0 ? points.length + compactAt : -1 });
    raw.forEach((r, i) => points.push({ size: r * k, step: name, i: i + 1 }));
  }
  return { points, marks };
}

function optTaskDigest(t) {
  const sum = sumSteps(t.steps);
  const ctx = optContext(t);
  const peak = Math.max(1, ...ctx.points.map((p) => p.size));
  const rnd = statsRandom(optHash(`${t.key}:d`));
  const qa = t.steps.filter((s) => s.kind === "qa");
  const rounds = qa.length;
  const testOut = Math.round(peak * (0.22 + rnd() * 0.08));
  return {
    title: `${t.key} · ${t.summary}`,
    sub: `${fmtCompact(sum.tokens)} tokens · ${fmtCost(sum.cost)} estimated · ${t.steps.length} agent steps`,
    facts: [
      ["Requests", fmtInt(sum.requests)],
      ["Context peak", `${fmtCompact(peak)} tokens`],
      ["Compactions", String(ctx.marks.filter((m) => m.compact >= 0).length)],
      ["Files read again", String(4 + Math.floor(rnd() * 12))],
      ["QA rounds", String(rounds)],
    ],
    ctx,
    peak,
    sources: [
      ["Bash output (tests, builds)", 0.41],
      ["File reads", 0.27],
      ["Model output", 0.12],
      ["Search results", 0.09],
      ["Prompt and ticket", 0.06],
      ["Edits", 0.05],
    ],
    largest: [
      { what: "pytest -q", tool: "Bash", size: testOut, times: 3, at: "requests 88, 121, 140" },
      { what: "src/tags/bulk.py", tool: "Read", size: Math.round(testOut * 0.46), times: 4, at: "requests 12, 47, 95, 133" },
      { what: "git diff main", tool: "Bash", size: Math.round(testOut * 0.31), times: 2, at: "requests 150, 214" },
      { what: "ruff check .", tool: "Bash", size: Math.round(testOut * 0.19), times: 2, at: "QA rounds 1, 2" },
    ],
    qa: qa.map((s, i) =>
      i === rounds - 1
        ? { round: s.round, text: "Passed.", tone: "pass" }
        : {
            round: s.round,
            text: i === 0 ? "Failed: 6 lint errors (ruff E501, F401). No finding about the ticket." : "Failed: one minor finding (a log message). No blocker.",
            tone: "fail",
          }
    ),
  };
}

function optPeriodDigest(p) {
  const n = p.tasks.length;
  return {
    title: `The last ${p.days} days`,
    sub: `${n} tasks · ${fmtCompact(p.total.tokens)} tokens · ${fmtCost(p.total.cost)} estimated`,
    facts: [
      ["Runs", fmtInt(n)],
      ["Requests", fmtInt(p.total.requests)],
      ["Context peak, median", "131K tokens"],
      ["Compactions", String(Math.max(1, Math.round(n * 0.4)))],
      ["QA rounds, average", p.avgRounds.toFixed(1)],
    ],
    sources: [
      ["Bash output (tests, builds)", 0.38],
      ["File reads", 0.29],
      ["Model output", 0.13],
      ["Search results", 0.1],
      ["Prompt and ticket", 0.06],
      ["Edits", 0.04],
    ],
    patterns: [
      { text: "Full test suite output in the context", tasks: Math.round(n * 0.68), share: 0.31 },
      { text: "The same file read 3 times or more", tasks: Math.round(n * 0.56), share: 0.14 },
      { text: "A QA round for lint errors only", tasks: Math.round(n * 0.31), share: 0.09 },
      { text: "A QA round for minor findings only", tasks: Math.round(n * 0.25), share: 0.07 },
      { text: "Developer on claude-opus-5-5 for a ticket of 1 or 2 points", tasks: Math.max(1, Math.round(n * 0.19)), share: 0.06 },
    ],
  };
}

// ------------------------------------------------------------ sample findings

const OPT_SUGGESTIONS = {
  prompt: {
    kind: "Prompt",
    target: "Settings → Prompts → Developer",
    title: "Run only the tests that cover the change, and show the end of long output",
    effect: "About 30% fewer developer cache reads",
    diff: [
      [" ", "## How to work"],
      [" ", "- Read the related code first. Then make the smallest complete change that does what the ticket asks."],
      ["-", "- Add or update tests for the change. Run the tests and linters that cover it."],
      ["+", "- Add or update tests for the change. Run only the tests and linters that cover it, not the full suite."],
      ["+", "- Show only the end of long command output (`| tail -n 40`). Read more only when the command fails."],
      [" ", "- If the ticket is not clear and you cannot make a safe choice, stop and ask one clear question."],
    ],
  },
  note: {
    kind: "Repo note",
    target: "billing-service · Developer and QA prompts",
    title: "Tell the agents the test and lint commands of this repository",
    effect: "Removes the QA rounds for lint errors",
    diff: [
      ["+", "## Commands for billing-service"],
      ["+", "- Tests for one module: `pytest tests/<module> -q`"],
      ["+", "- Lint: `ruff check src tests`. QA fails on lint errors, so run it before you finish."],
    ],
  },
  rounds: {
    kind: "Setting",
    target: "Settings → Automation",
    title: "Do not start a new round for minor findings only",
    effect: "About 1 QA round less on 1 ticket in 4",
    change: { label: "Send findings back to the developer", from: "All findings", to: "Blockers only. Minor findings go to the MR description." },
  },
  model: {
    kind: "Model",
    target: "Settings → Agents → Developer",
    title: "Use claude-sonnet-5-5 for tickets of 1 or 2 points",
    effect: "About $4 less per small ticket",
    change: { label: "Developer model", from: "claude-opus-5-5 for all tickets", to: "claude-sonnet-5-5 for 1 or 2 points, claude-opus-5-5 for more" },
  },
};

function optFindings(scope, digest, p) {
  if (scope.kind === "task") {
    const big = digest.largest[0];
    const out = [
      {
        title: "The full test suite output stays in the context",
        cost: `≈ ${fmtCompact(big.size * 110)} cache reads`,
        text: `The developer ran the full test suite ${big.times} times. Each output is about ${fmtCompact(big.size)} tokens, and it stays in the context for the rest of the step. Each later request reads it again.`,
        evidence: [
          `Request 88: Bash \`pytest -q\` returned ${fmtCompact(big.size)} tokens (412 passed, 1 failed).`,
          "Requests 121 and 140: the same command again, with the same 412 tests.",
          "Only tests/tags/test_bulk.py covers the change.",
        ],
        fixes: ["prompt", "note"],
      },
    ];
    if (digest.qa.length > 1)
      out.push({
        title: "QA round 1 failed on lint errors, not on the ticket",
        cost: "1 QA round and 1 developer round",
        text: "The developer did not run the linter. QA found 6 ruff errors and sent the ticket back. The developer did not know the lint command of this repository.",
        evidence: ["QA round 1: “ruff check . → 6 errors (E501 ×4, F401 ×2)”.", "Developer round 2: 22 requests, all for the lint errors."],
        fixes: ["note"],
      });
    if (digest.qa.length > 2)
      out.push({
        title: "Round 3 was for one minor finding",
        cost: "1 QA round",
        text: "QA round 2 had no blocker. One minor finding about a log message started a full developer and QA round.",
        evidence: ["QA round 2: 1 finding, severity minor: “The log message has no ticket id.”"],
        fixes: ["rounds"],
      });
    return out;
  }
  const n = p.tasks.length;
  const pat = (i) => digest.patterns[i].tasks;
  const keys = (from, count) => p.tasks.slice(from, from + count).map((t) => t.key).join(", ");
  return [
    {
      title: "Test output fills the context in most runs",
      cost: "31% of the cache reads",
      text: "In most runs the developer runs the full test suite, often more than once. The output stays in the context, and each later request reads it again.",
      evidence: [`${pat(0)} of ${n} runs ran \`pytest -q\` or \`npm test\` with no path.`, "Median output: 44K tokens. Median repeats per run: 2."],
      fixes: ["prompt", "note"],
    },
    {
      title: "QA rounds for lint errors and for minor findings",
      cost: `${pat(2) + pat(3)} QA rounds in ${p.days} days`,
      text: `${pat(2)} runs went back to the developer only for lint errors, and ${pat(3)} runs only for minor findings. Each round costs a developer step and a QA step.`,
      evidence: [`Rounds with lint errors only: ${keys(0, pat(2))}.`, `Rounds with minor findings only: ${keys(pat(2), pat(3))}.`],
      fixes: ["note", "rounds"],
    },
    {
      title: "claude-opus-5-5 on small tickets",
      cost: `≈ $${Math.round(pat(4) * 5.6)} in ${p.days} days`,
      text: `${pat(4)} tickets of 1 or 2 points ran the developer on claude-opus-5-5. The QA first pass of small tickets is the same on claude-sonnet-5-5.`,
      evidence: [`Small tickets on claude-opus-5-5: $9.40 per ticket, first pass ${Math.ceil(pat(4) * 0.67)} of ${pat(4)}.`, "Small tickets on claude-sonnet-5-5: $3.80 per ticket, first pass 7 of 10."],
      fixes: ["model"],
    },
  ];
}

// ------------------------------------------------------------ view

function renderOptimize() {
  const scope = optUi.scope;
  const id = optId(scope);
  const task = scope.kind === "task" ? statsUi.data.tasks.find((t) => t.key === scope.key) : null;
  const p = statsPeriod(statsUi.data, scope.days || statsUi.days);
  const d = task ? optTaskDigest(task) : optPeriodDigest(p);
  const phase = optUi.phase[id] || "idle";
  optUi.ctx = d.ctx || null;

  const facts = d.facts.map(([k, v]) => `<div class="op-fact"><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join("");
  const sources = `<div class="sx-rank">${d.sources
    .map(([k, f]) => `<div class="sx-rk"><span class="sx-rk-l">${esc(k)}</span><span class="sx-rk-bar"><span style="--w:${(f / d.sources[0][1]) * 100}%"></span></span><span class="sx-rk-v">${fmtPct(f)}</span></div>`)
    .join("")}</div>`;
  const second = task
    ? `<section class="sx-card"><div class="sx-card-h"><h3>Largest tool results</h3><span class="sx-note">Each stays in the context until the step ends or compacts</span></div>
        <div class="op-list">${d.largest
          .map(
            (r) => `<div class="op-li"><code>${esc(r.what)}</code><span class="sx-dim">${esc(r.tool)} · ${esc(r.at)}</span><b>${fmtCompact(r.size)}</b><span class="op-x">×${r.times}</span></div>`
          )
          .join("")}</div>
        ${d.qa.length ? `<h4 class="op-h4">QA rounds</h4><div class="op-qa">${d.qa.map((q) => `<div class="tone-${q.tone}">${ic(q.tone === "pass" ? "checkCircle" : "xCircle")}<span><b>Round ${q.round}</b> ${esc(q.text)}</span></div>`).join("")}</div>` : ""}
      </section>`
    : `<section class="sx-card"><div class="sx-card-h"><h3>Patterns in the runs</h3><span class="sx-note">Share of all tokens</span></div>
        <div class="op-list">${d.patterns
          .map((r) => `<div class="op-li pat"><span>${esc(r.text)}</span><span class="sx-dim">${r.tasks} of ${p.tasks.length} runs</span><b>${fmtPct(r.share)}</b></div>`)
          .join("")}</div></section>`;

  const agent = optAgent(scope, id, phase, d, task, p);
  return `
    <div class="sx-head op-head">
      <button class="btn ghost sm" data-opt-back>${ic("chevronLeft")}Stats</button>
      <div class="op-title"><h2>${ic("zap")}Optimize</h2><span class="op-scope">${esc(d.title)}</span></div>
      <span class="sx-sample" title="This page is a mock. The numbers are sample data.">${ic("info")}Mock · sample data</span>
    </div>
    <p class="op-lead">${esc(d.sub)}</p>
    <section class="sx-card">
      <div class="sx-card-h"><h3>Digest of the logs</h3><span class="sx-note">Made by Prompt Factory, with no agent. It uses no tokens.</span></div>
      <div class="op-facts">${facts}</div>
      ${d.ctx ? optContextChart(d) : ""}
    </section>
    <div class="sx-pair">
      <section class="sx-card"><div class="sx-card-h"><h3>What fills the context</h3><span class="sx-note">Share of cache reads</span></div>${sources}</section>
      ${second}
    </div>
    ${agent}`;
}

/** The context size per request: one line, the step names under it, a mark at each compaction. */
function optContextChart(d) {
  const { points, marks } = d.ctx;
  const n = points.length;
  const top = niceMax(d.peak);
  const w = 1000;
  const h = 180;
  const x = (i) => (i / Math.max(1, n - 1)) * w;
  const y = (v) => h - (v / top) * h;
  let line = "";
  points.forEach((pt, i) => {
    // A new step starts with a new context: lift the pen.
    const start = marks.some((m) => m.at === i);
    line += `${start ? "M" : "L"}${x(i).toFixed(1)} ${y(pt.size).toFixed(1)}`;
  });
  const grid = [1, 0.5, 0].map((f) => `<div class="sx-gl" style="--y:${(1 - f) * 100}%"><span>${f === 0 ? "0" : fmtCompact(top * f)}</span></div>`).join("");
  const steps = marks
    .map((m, i) => {
      const end = i + 1 < marks.length ? marks[i + 1].at : n;
      // A short step keeps its line but not its name; the tooltip names it.
      const w = (end - m.at) / n;
      return `<span style="left:${(m.at / n) * 100}%;width:${w * 100}%" title="${esc(m.name)}">${w < 0.05 ? "" : esc(m.name)}</span>`;
    })
    .join("");
  const compacts = marks
    .filter((m) => m.compact >= 0)
    .map((m) => `<span class="op-compact" style="left:${(m.compact / n) * 100}%" title="Compaction at request ${m.compact + 1}">Compacted</span>`)
    .join("");
  return `<div class="op-ctx-h"><h4 class="op-h4">Context size per request</h4><span class="sx-note">Each request reads the full context again: the area under the line is the cache reads.</span></div>
    <div class="op-ctx" role="img" aria-label="Context size per request. Peak ${esc(fmtCompact(d.peak))} tokens over ${n} requests.">
      <div class="sx-plot op-plot">${grid}
        <svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" aria-hidden="true"><path class="op-area" d="${line.replace(/M/g, "L").replace(/^L/, "M")}L${w} ${h}L0 ${h}Z"/><path class="op-line" d="${line}"/></svg>
        ${compacts}<div class="op-cursor hidden"></div><div class="sx-tip hidden" aria-hidden="true"></div>
      </div>
      <div class="op-steps" aria-hidden="true">${steps}</div>
    </div>`;
}

function optAgent(scope, id, phase, d, task, p) {
  const price = task ? "About $0.35" : "About $1.20";
  const auto = `<label class="op-auto">Run it automatically
      <select class="input sm" data-opt-auto>${[
        ["off", "Off"],
        ["cost", "On runs over $10"],
        ["done", "On each done ticket"],
      ]
        .map(([v, l]) => `<option value="${v}"${optUi.auto === v ? " selected" : ""}>${esc(l)}</option>`)
        .join("")}</select></label>`;
  if (phase === "idle")
    return `<section class="sx-card op-agent">
      <div class="op-agent-b">
        <span class="op-agent-ic">${ic("bot")}</span>
        <div><h3>Find why ${task ? "this run" : "these runs"} used so many tokens</h3>
        <p>The Optimize agent reads this digest. It opens the raw logs only for proof. It returns findings with their evidence, and changes for you to approve. Nothing changes without your approval.</p></div>
      </div>
      <div class="op-agent-f"><button class="btn primary" data-opt-run>${ic("zap")}Run the Optimize agent</button><span class="sx-note">${price} · claude-sonnet-5-5</span><span class="spacer"></span>${auto}</div>
    </section>`;
  if (phase === "running") {
    const lines = ["Reading the digest", task ? "Opening the log at request 88" : "Comparing 16 runs", "Reading the QA findings", "Writing the findings"];
    const done = optUi.progress[id] || 0;
    return `<section class="sx-card op-agent"><div class="op-agent-b"><span class="op-agent-ic">${spinner()}</span><div><h3>The Optimize agent is at work</h3>
      <ul class="op-steps-run">${lines.map((l, i) => `<li class="${i < done ? "ok" : i === done ? "now" : ""}">${i < done ? ic("check") : i === done ? spinner() : ic("circle")}${esc(l)}</li>`).join("")}</ul></div></div></section>`;
  }
  const findings = optFindings(scope, d, p);
  const used = [...new Set(findings.flatMap((f) => f.fixes))];
  return `
    <section class="sx-card">
      <div class="sx-card-h"><h3>Findings</h3><span class="sx-note">From the Optimize agent · ${task ? "$0.31 · 2 min" : "$1.08 · 4 min"}</span><button class="btn ghost-muted xs" data-opt-rerun>${ic("rotate")}Run again</button></div>
      <div class="op-findings">${findings
        .map(
          (f, i) => `<article class="op-finding">
          <div class="op-f-h"><span class="op-n">${i + 1}</span><h4>${esc(f.title)}</h4><span class="op-cost">${esc(f.cost)}</span></div>
          <p>${optCode(f.text)}</p>
          <ul class="op-ev">${f.evidence.map((e) => `<li>${optCode(e)}</li>`).join("")}</ul>
          <div class="op-f-fix">Fix: ${f.fixes.map((k) => `<a href="#opt-${k}" data-opt-jump="${k}">${esc(OPT_SUGGESTIONS[k].title)}</a>`).join(" · ")}</div>
        </article>`
        )
        .join("")}</div>
    </section>
    <section class="sx-card">
      <div class="sx-card-h"><h3>Suggested changes</h3><span class="sx-note">Approve a change to apply it. Prompt Factory then tracks its effect.</span></div>
      <div class="op-sugs">${used.map((k) => optSuggestion(k)).join("")}</div>
      <div class="op-agent-f op-foot">${auto}<span class="sx-note">The agent only suggests. Each change waits for your approval.</span></div>
    </section>`;
}

/** Text with `code` spans. */
function optCode(s) {
  return esc(s).replace(/`([^`]+)`/g, "<code>$1</code>");
}

function optSuggestion(k) {
  const s = OPT_SUGGESTIONS[k];
  const dec = optUi.decisions[k];
  const body = s.diff
    ? `<div class="op-diff">${s.diff.map(([m, l]) => `<div class="${m === "+" ? "add" : m === "-" ? "del" : ""}"><span>${m}</span>${optCode(l)}</div>`).join("")}</div>`
    : `<div class="op-change"><span class="sx-dim">${esc(s.change.label)}</span><div class="del">${ic("x")}${esc(s.change.from)}</div><div class="add">${ic("check")}${esc(s.change.to)}</div></div>`;
  const acts =
    dec === "approved"
      ? `<span class="op-done tone-pass">${ic("checkCircle")}Approved. Prompt Factory tracks its effect from today.</span><button class="btn ghost-muted xs" data-opt-undo="${k}">${ic("rotate")}Undo</button>`
      : `<button class="btn primary sm" data-opt-approve="${k}">${ic("check")}Approve</button><button class="btn ghost sm" data-opt-edit="${k}" disabled title="In the mock, the editor does not open">${ic("pencil")}Edit first</button><button class="btn ghost-muted sm" data-opt-dismiss="${k}">Dismiss</button>`;
  if (dec === "dismissed")
    return `<div class="op-sug dismissed" id="opt-${k}"><span class="op-kind">${esc(s.kind)}</span><span class="op-sug-t">${esc(s.title)}</span><span class="sx-dim">Dismissed</span><button class="btn ghost-muted xs" data-opt-undo="${k}">${ic("rotate")}Undo</button></div>`;
  return `<div class="op-sug ${dec || ""}" id="opt-${k}">
      <div class="op-sug-h"><span class="op-kind">${esc(s.kind)}</span><h4>${esc(s.title)}</h4></div>
      <div class="op-sug-m"><span>${ic("sliders")}${esc(s.target)}</span><span>${ic("zap")}${esc(s.effect)}</span></div>
      ${body}
      <div class="op-sug-a">${acts}</div>
    </div>`;
}

/** The changes card on the Stats page: each approved change and the numbers before and after it. */
function optChangesCard() {
  const fresh = Object.entries(optUi.decisions)
    .filter(([, v]) => v === "approved")
    .map(([k]) => ({ id: k, kind: OPT_SUGGESTIONS[k].kind, title: OPT_SUGGESTIONS[k].title, at: Date.now(), effects: [], tickets: 0 }));
  const list = [...fresh, ...optUi.applied].sort((a, b) => b.at - a.at);
  const rows = list
    .map((c) => {
      const when = new Date(c.at).toLocaleDateString([], { month: "short", day: "numeric" });
      const eff = c.effects.length
        ? c.effects
            .map(
              (e) =>
                `<span class="op-eff"><span class="sx-dim">${esc(e.label)}</span> ${e.fmt(e.before)} → <b>${e.fmt(e.after)}</b>${statsTrend(e.after, e.before, {
                  good: e.good === "down" ? "down" : "up",
                  pts: e.pts,
                  title: `Before the change: ${e.fmt(e.before)}`,
                })}</span>`
            )
            .join("")
        : `<span class="sx-dim">Not enough tickets yet: a result needs 5 done tickets after the change.</span>`;
      return `<div class="op-ch"><div class="op-ch-t"><span class="op-kind">${esc(c.kind)}</span><b>${esc(c.title)}</b><span class="sx-dim">${esc(when)} · ${c.tickets} tickets after it</span></div><div class="op-ch-e">${eff}</div></div>`;
    })
    .join("");
  return `<section class="sx-card">
    <div class="sx-card-h"><h3>Changes and their effect</h3><span class="sx-note">Done tickets before and after each approved change</span></div>
    <div class="op-changes">${rows}</div></section>`;
}

// ------------------------------------------------------------ events

function optRun() {
  const id = optId(optUi.scope);
  optUi.phase[id] = "running";
  optUi.progress[id] = 0;
  renderStats();
  const tick = () => {
    optUi.progress[id]++;
    if (optUi.progress[id] >= 4) optUi.phase[id] = "done";
    else setTimeout(tick, 700);
    if (statsUi.page === "optimize" && ui.view === "stats") renderStats();
  };
  setTimeout(tick, 700);
}

document.addEventListener("click", (e) => {
  const view = e.target.closest("#stats-view");
  if (!view) return;
  const t = e.target.closest("[data-opt-task],[data-opt-period],[data-opt-back],[data-opt-run],[data-opt-rerun],[data-opt-approve],[data-opt-dismiss],[data-opt-undo],[data-opt-jump]");
  if (!t) return;
  e.preventDefault();
  const ds = t.dataset;
  if (ds.optTask) return openOptimize({ kind: "task", key: ds.optTask });
  if ("optPeriod" in ds) return openOptimize({ kind: "period", days: statsUi.days });
  if ("optBack" in ds) return closeOptimize();
  if ("optRun" in ds || "optRerun" in ds) return optRun();
  if (ds.optApprove) {
    optUi.decisions[ds.optApprove] = "approved";
    toast?.("Change approved", `${OPT_SUGGESTIONS[ds.optApprove].title}. In the mock, nothing changes.`, "");
  }
  if (ds.optDismiss) optUi.decisions[ds.optDismiss] = "dismissed";
  if (ds.optUndo) delete optUi.decisions[ds.optUndo];
  if (ds.optJump) return $(`#opt-${ds.optJump}`)?.scrollIntoView({ behavior: "smooth", block: "center" });
  renderStats();
});
document.addEventListener("change", (e) => {
  if (e.target.matches?.("[data-opt-auto]")) {
    optUi.auto = e.target.value;
    renderStats();
  }
});
// The tooltip of the context chart: the request, its step and its context size.
document.addEventListener("pointermove", (e) => {
  const plot = e.target.closest?.("#stats-view .op-plot");
  document.querySelectorAll("#stats-view .op-plot").forEach((pl) => {
    if (pl !== plot) {
      pl.querySelector(".sx-tip")?.classList.add("hidden");
      pl.querySelector(".op-cursor")?.classList.add("hidden");
    }
  });
  if (!plot || !optUi.ctx) return;
  const pts = optUi.ctx.points;
  const r = plot.getBoundingClientRect();
  const f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
  const i = Math.round(f * (pts.length - 1));
  const pt = pts[i];
  const tip = plot.querySelector(".sx-tip");
  const cur = plot.querySelector(".op-cursor");
  tip.innerHTML = `<b>Request ${i + 1}</b><span class="v">${fmtCompact(pt.size)} tokens</span><span>${esc(pt.step)} · request ${pt.i} of the step</span>`;
  tip.classList.remove("hidden");
  cur.classList.remove("hidden");
  const x = (i / Math.max(1, pts.length - 1)) * r.width;
  cur.style.left = `${x}px`;
  tip.style.left = `${Math.max(tip.offsetWidth / 2, Math.min(r.width - tip.offsetWidth / 2, x))}px`;
});
