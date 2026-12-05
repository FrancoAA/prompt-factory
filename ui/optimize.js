"use strict";
/*
 * Optimize: find why a run used so many tokens, and suggest changes.
 *
 * 1. Digest (`stats_digest`, `stats_period_digest`): Prompt Factory reads the agents'
 *    logs on this computer, with no agent: the context size per request, the tool
 *    results, the files read again, the compactions, the QA rounds.
 * 2. Optimize agent (`optimize_start`): a T3 Code thread with the digest, the settings
 *    and the log paths. It returns findings with evidence and suggested changes.
 * 3. Approval (`optimize_decide`): Approve changes the setting at once (a prompt
 *    template, a model, the QA rounds, the finding review). Undo puts it back.
 *    The Stats page compares the done tickets before and after each change.
 * Uses app.js and stats.js globals.
 */

const optUi = {
  scope: null, // { kind: "task", id, key, started } | { kind: "period", days }
  store: { results: {}, changes: [] },
  digests: {}, // scope id → digest, or { error }
  loading: {},
  busy: {}, // suggestion id → true while its decision runs
  remote: false, // the open task ran on a linked machine
  ctx: null, // the context chart of the open page, for its tooltip
  poll: null,
};

const optId = (s) => (s.kind === "task" ? `task:${s.id}` : `period:${s.days}`);
const AGENT_NAMES = { implement: "Developer", qa: "QA", coordinator: "Coordinator", reviewer: "Finding reviewer" };

async function optLoadState() {
  try {
    optUi.store = await invoke("optimize_state");
  } catch (_) {}
  optWatch();
}

/** While an Optimize agent works, read its state every few seconds. */
function optWatch() {
  const running = Object.values(optUi.store.results || {}).some((r) => r.state === "running");
  if (running && !optUi.poll)
    optUi.poll = setInterval(async () => {
      if (ui.view !== "stats") return;
      await optLoadState();
      renderStats();
    }, 4000);
  if (!running && optUi.poll) {
    clearInterval(optUi.poll);
    optUi.poll = null;
  }
}

function openOptimize(scope) {
  optUi.scope = scope;
  statsUi.page = "optimize";
  renderStats();
  $("#stats-view").scrollTop = 0;
  $("#stats-view").focus({ preventScroll: true });
  optLoadDigest(scope);
}
function closeOptimize() {
  statsUi.page = "stats";
  renderStats();
  $("#stats-view").focus({ preventScroll: true });
}

async function optLoadDigest(scope, again = false) {
  const id = optId(scope);
  if ((optUi.digests[id] && !again) || optUi.loading[id]) return;
  optUi.loading[id] = true;
  renderStats();
  try {
    optUi.digests[id] =
      scope.kind === "task"
        ? await invoke("stats_digest", { key: scope.key, started: scope.started })
        : await invoke("stats_period_digest", { days: scope.days });
  } catch (e) {
    optUi.digests[id] = { error: String(e) };
  }
  optUi.loading[id] = false;
  renderStats();
}

// ------------------------------------------------------------ view

const approxTokens = (chars) => fmtCompact(Math.round(chars / 4));

function renderOptimize() {
  const scope = optUi.scope;
  const id = optId(scope);
  const task = scope.kind === "task" ? statsUi.data?.tasks.find((t) => taskId(t) === scope.id) : null;
  const d = optUi.digests[id];
  optUi.ctx = null;
  let title;
  let lead;
  if (task) {
    const sum = sumSteps(task.steps);
    title = `${task.key} · ${task.summary}`;
    lead = `${fmtCompact(sum.tokens)} tokens · ${fmtCost(sum.cost)} estimated · ${task.steps.length} agent turns · ${fmtMinutes(sum.minutes)}`;
  } else {
    const p = statsData() && statsPeriod(statsUi.data, scope.days);
    title = `The last ${scope.days} days`;
    lead = p ? `${p.tasks.length} tasks · ${fmtCompact(p.total.tokens)} tokens · ${fmtCost(p.total.cost)} estimated` : "";
  }
  optUi.remote = !!task?.environment;
  const remote = task?.environment
    ? `<div class="sx-notes"><div>${ic("server")}<span>The developer and QA agents of this task worked on ${esc(task.environment)}. Their logs are on that machine, so this digest shows only the coordinator threads on this computer: what they cost to drive the other machine.</span></div></div>`
    : "";
  let body;
  if (!d || optUi.loading[id]) body = `<section class="sx-card"><div class="sx-loading">${spinner()}<span>Reading the agents' logs…</span></div></section>`;
  else if (d.error)
    body = `<section class="sx-card"><div class="sx-loading">${ic("alert")}<span>Could not read the logs: ${esc(d.error)}</span><button class="btn outline sm" data-opt-reread>${ic("refresh")}Try again</button></div></section>`;
  else body = task ? optTaskDigest(d, task) : optPeriodDigest(d);
  return `
    <div class="sx-head op-head">
      <button class="btn ghost sm" data-opt-back>${ic("chevronLeft")}Stats</button>
      <div class="op-title"><h2>${ic("zap")}Optimize</h2><span class="op-scope">${esc(title)}</span></div>
    </div>
    ${lead ? `<p class="op-lead">${esc(lead)}</p>` : ""}
    ${remote}
    ${body}
    ${d && !d.error && !optUi.loading[id] ? optAgent(id, task) : ""}`;
}

const statsData = () => statsUi.data;

function optFacts(list) {
  return `<div class="op-facts">${list.map(([k, v]) => `<div class="op-fact"><span>${esc(k)}</span><b>${esc(v)}</b></div>`).join("")}</div>`;
}

/** A short tool name: "mcp__t3-code__t3_thread_wait" is "t3_thread_wait". */
const optTool = (t) => (t.startsWith("mcp__") ? t.split("__").slice(2).join("__") || t : t);
/** A step label. The remote note says that all steps are coordinators, so the labels leave it out. */
const optStep = (s) => (optUi.remote ? s.replace(/ \(coordinator\)/g, "") : s);

function optSources(sources) {
  const total = sources.reduce((a, [, v]) => a + v, 0) || 1;
  const top = sources[0]?.[1] || 1;
  if (!sources.length) return `<div class="sx-empty">No tool results in the logs.</div>`;
  return `<div class="sx-rank">${sources
    .map(([k, v]) => `<div class="sx-rk" title="About ${approxTokens(v)} tokens"><span class="sx-rk-l">${esc(k)}</span><span class="sx-rk-bar"><span style="--w:${(v / top) * 100}%"></span></span><span class="sx-rk-v">${fmtPct(v / total)}</span></div>`)
    .join("")}</div>`;
}

function optTaskDigest(d, task) {
  const peak = Math.max(0, ...d.requests.map((r) => r.c));
  const reread = d.repeats.filter((r) => r.tool === "Read").length;
  const missing = d.logs.filter((l) => l.missing);
  const facts = optFacts([
    ["Requests", fmtInt(d.requests.length)],
    ["Context peak", `${fmtCompact(peak)} tokens`],
    ["Compactions", String(d.compactions.length)],
    ["Files read 3+ times", String(reread)],
    ["QA rounds", String(d.qa.length || task.rounds || 0)],
  ]);
  const logs = missing.length
    ? `<div class="op-missing">${missing.map((l) => `<div>${ic("alert")}<span><b>${esc(optStep(l.step))}</b>: ${esc(l.missing)}</span></div>`).join("")}</div>`
    : "";
  const largest = d.largest.length
    ? `<div class="op-list">${d.largest
        .map(
          (r) =>
            `<div class="op-li"><code title="${esc(r.what || r.tool)}">${esc(r.what || optTool(r.tool))}</code><span class="sx-dim">${r.what ? `${esc(optTool(r.tool))} · ` : ""}${esc(optStep(r.step))} · request ${r.at.slice(0, 4).join(", ")}${r.at.length > 4 ? "…" : ""}</span><b title="The largest result, about ${approxTokens(r.chars)} tokens">≈${approxTokens(r.chars)}</b><span class="op-x">×${r.count}</span></div>`
        )
        .join("")}</div>`
    : `<div class="sx-empty">No tool results in the logs.</div>`;
  const qa = d.qa.length
    ? `<h4 class="op-h4">QA rounds</h4><div class="op-qa">${d.qa
        .map((q) => `<div class="tone-${q.passed ? "pass" : "fail"}">${ic(q.passed ? "checkCircle" : "xCircle")}<span><b>Round ${q.round}</b> ${q.passed ? "Passed." : `Failed: ${q.findings} finding${q.findings === 1 ? "" : "s"}.`} ${q.passed ? "" : `<span class="sx-dim">${esc(q.text)}</span>`}</span></div>`)
        .join("")}</div>`
    : "";
  const repeats = d.repeats.length
    ? `<section class="sx-card"><div class="sx-card-h"><h3>Read or run again</h3><span class="sx-note">The same file or command 3 times or more in one step</span></div>
      <div class="op-list">${d.repeats
        .map((r) => `<div class="op-li"><code title="${esc(r.what)}">${esc(r.what)}</code><span class="sx-dim">${esc(optTool(r.tool))} · ${esc(optStep(r.step))}</span><b>≈${approxTokens(r.chars)}</b><span class="op-x">×${r.count}</span></div>`)
        .join("")}</div></section>`
    : "";
  return `
    <section class="sx-card">
      <div class="sx-card-h"><h3>Digest of the logs</h3><span class="sx-note">Made by Prompt Factory from ${d.logs.filter((l) => !l.missing).length} log${d.logs.length === 1 ? "" : "s"}, with no agent. It uses no tokens.</span><button class="btn ghost-muted xs" data-opt-reread>${ic("refresh")}Read again</button></div>
      ${facts}
      ${logs}
      ${d.requests.length ? optContextChart(d) : ""}
    </section>
    <div class="sx-pair">
      <section class="sx-card"><div class="sx-card-h"><h3>What fills the context</h3><span class="sx-note">Share of the text, about 4 characters per token</span></div>${optSources(d.sources)}</section>
      <section class="sx-card"><div class="sx-card-h"><h3>Largest tool results</h3><span class="sx-note">Each stays in the context until the step ends or compacts</span></div>${largest}${qa}</section>
    </div>
    ${repeats}`;
}

function optPeriodDigest(d) {
  const facts = optFacts([
    ["Tasks", fmtInt(d.tasks)],
    ["Logs read", `${d.read} of ${d.tasks} tasks`],
    ["Requests", fmtInt(d.requests)],
    ["Context peak, median", `${fmtCompact(d.medianPeak)} tokens`],
    ["Compactions", String(d.compactions)],
  ]);
  const patterns = d.patterns.length
    ? `<div class="op-list">${d.patterns
        .map((r) => `<div class="op-li pat"><span>${esc(r.text)}</span><b>${r.keys.length} of ${d.read}</b><span class="sx-dim" title="${esc(r.keys.join(", "))}">${r.keys.slice(0, 6).map(esc).join(", ")}${r.keys.length > 6 ? "…" : ""}</span></div>`)
        .join("")}</div>`
    : `<div class="sx-empty">No pattern in the logs of this period.</div>`;
  return `
    <section class="sx-card">
      <div class="sx-card-h"><h3>Digest of the logs</h3><span class="sx-note">Made by Prompt Factory, with no agent. It uses no tokens.</span><button class="btn ghost-muted xs" data-opt-reread>${ic("refresh")}Read again</button></div>
      ${facts}
    </section>
    <div class="sx-pair">
      <section class="sx-card"><div class="sx-card-h"><h3>What fills the context</h3><span class="sx-note">Share of the text, about 4 characters per token</span></div>${optSources(d.sources)}</section>
      <section class="sx-card"><div class="sx-card-h"><h3>Patterns in the runs</h3><span class="sx-note">Tasks with each pattern</span></div>${patterns}</section>
    </div>`;
}

/** The context size per request: one line, the steps under it, a mark at each compaction. */
function optContextChart(d) {
  const pts = d.requests;
  const n = pts.length;
  const peak = Math.max(1, ...pts.map((p) => p.c));
  const top = niceMax(peak);
  const w = 1000;
  const h = 180;
  const x = (i) => (i / Math.max(1, n - 1)) * w;
  const y = (v) => h - (v / top) * h;
  const starts = new Set(d.marks.map((m) => m.at));
  let line = "";
  pts.forEach((pt, i) => {
    // A new step starts with a new context: lift the pen.
    line += `${starts.has(i) || i === 0 ? "M" : "L"}${x(i).toFixed(1)} ${y(pt.c).toFixed(1)}`;
  });
  optUi.ctx = { pts, marks: d.marks };
  const grid = [1, 0.5, 0].map((f) => `<div class="sx-gl" style="--y:${(1 - f) * 100}%"><span>${f === 0 ? "0" : fmtCompact(top * f)}</span></div>`).join("");
  const steps = d.marks
    .map((m, i) => {
      const end = i + 1 < d.marks.length ? d.marks[i + 1].at : n;
      // A short step keeps its line but not its name; the tooltip names it.
      const wpart = (end - m.at) / n;
      return `<span style="left:${(m.at / n) * 100}%;width:${wpart * 100}%" title="${esc(optStep(m.name))}">${wpart < 0.05 ? "" : esc(optStep(m.name))}</span>`;
    })
    .join("");
  const compacts = d.compactions.map((c) => `<span class="op-compact" style="left:${(Math.min(c, n - 1) / n) * 100}%" title="Compaction after request ${c}">Compacted</span>`).join("");
  return `<div class="op-ctx-h"><h4 class="op-h4">Context size per request</h4><span class="sx-note">Each request reads the full context again: the area under the line is the cache reads.</span></div>
    <div class="op-ctx" role="img" aria-label="Context size per request. Peak ${esc(fmtCompact(peak))} tokens over ${n} requests.">
      <div class="sx-plot op-plot">${grid}
        <svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" aria-hidden="true"><path class="op-area" d="${line.replace(/M/g, "L").replace(/^L/, "M")}L${w} ${h}L0 ${h}Z"/><path class="op-line" d="${line}"/></svg>
        ${compacts}<div class="op-cursor hidden"></div><div class="sx-tip hidden" aria-hidden="true"></div>
      </div>
      <div class="op-steps" aria-hidden="true">${steps}</div>
    </div>`;
}

function optAgent(id, task) {
  const r = optUi.store.results?.[id];
  const model = snap?.config?.agents?.implement?.model || "the developer agent's model";
  if (!r || r.state === "failed")
    return `<section class="sx-card op-agent">
      <div class="op-agent-b">
        <span class="op-agent-ic">${ic("bot")}</span>
        <div><h3>Find why ${task ? "this run" : "these runs"} used so many tokens</h3>
        <p>The Optimize agent reads this digest and opens the logs only for proof. It returns findings with their evidence, and changes for you to approve. It changes nothing by itself. It runs in a new T3 Code thread and uses tokens.</p>
        ${r?.state === "failed" ? `<p class="op-err tone-fail">${ic("xCircle")}${esc(r.error || "The agent stopped.")}</p>` : ""}</div>
      </div>
      <div class="op-agent-f"><button class="btn primary" data-opt-run>${ic("zap")}${r ? "Run it again" : "Run the Optimize agent"}</button><span class="sx-note">On ${esc(model)} (Settings → Agents → Developer)</span>${r?.link ? `<button class="btn ghost-muted sm" data-url="${esc(r.link)}">${ic("external")}Open its thread</button>` : ""}</div>
    </section>`;
  if (r.state === "running")
    return `<section class="sx-card op-agent"><div class="op-agent-b"><span class="op-agent-ic">${spinner()}</span><div><h3>The Optimize agent is at work</h3>
      <p>It started ${esc(new Date(r.started).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }))} on ${esc(r.agent)}. It reads the digest and the logs; this can take a few minutes. You can leave this page.</p></div></div></section>`;
  const sugg = new Map(r.suggestions.map((g) => [g.id, g]));
  const findings = r.findings.length
    ? `<div class="op-findings">${r.findings
        .map(
          (f, i) => `<article class="op-finding">
          <div class="op-f-h"><span class="op-n">${i + 1}</span><h4>${esc(f.title)}</h4>${f.cost ? `<span class="op-cost">${esc(f.cost)}</span>` : ""}</div>
          <p>${optCode(f.text)}</p>
          ${f.evidence.length ? `<ul class="op-ev">${f.evidence.map((e) => `<li>${optCode(e)}</li>`).join("")}</ul>` : ""}
          ${f.fixes.some((k) => sugg.has(k)) ? `<div class="op-f-fix">Fix: ${f.fixes.filter((k) => sugg.has(k)).map((k) => `<a href="#opt-${esc(k)}" data-opt-jump="${esc(k)}">${esc(sugg.get(k).title)}</a>`).join(" · ")}</div>` : ""}
        </article>`
        )
        .join("")}</div>`
    : `<div class="sx-empty">No finding: the agent found nothing to change.</div>`;
  return `
    <section class="sx-card">
      <div class="sx-card-h"><h3>Findings</h3><span class="sx-note">From the Optimize agent on ${esc(r.agent)} · ${esc(new Date(r.finished).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }))}</span>${r.link ? `<button class="btn ghost-muted xs" data-url="${esc(r.link)}">${ic("external")}Thread</button>` : ""}<button class="btn ghost-muted xs" data-opt-run>${ic("rotate")}Run again</button></div>
      ${r.summary ? `<p class="op-summary">${optCode(r.summary)}</p>` : ""}
      ${findings}
    </section>
    ${
      r.suggestions.length
        ? `<section class="sx-card">
      <div class="sx-card-h"><h3>Suggested changes</h3><span class="sx-note">Approve changes the setting at once. Prompt Factory then compares the tickets before and after.</span></div>
      <div class="op-sugs">${r.suggestions.map((g) => optSuggestion(id, g)).join("")}</div>
    </section>`
        : ""
    }`;
}

/** Text with `code` spans. */
function optCode(s) {
  return esc(s || "").replace(/`([^`]+)`/g, "<code>$1</code>");
}

/** A line diff (longest common subsequence): [" " | "-" | "+", line]. */
function optDiff(a, b) {
  const x = String(a || "").split("\n");
  const y = String(b || "").split("\n");
  const m = x.length;
  const n = y.length;
  const L = Array.from({ length: m + 1 }, () => new Int32Array(n + 1));
  for (let i = m - 1; i >= 0; i--) for (let j = n - 1; j >= 0; j--) L[i][j] = x[i] === y[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
  const out = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (x[i] === y[j]) out.push([" ", x[i++], j++]);
    else if (L[i + 1][j] >= L[i][j + 1]) out.push(["-", x[i++]]);
    else out.push(["+", y[j++]]);
  }
  while (i < m) out.push(["-", x[i++]]);
  while (j < n) out.push(["+", y[j++]]);
  // Long runs of unchanged lines fold to 2 lines around each change.
  const near = out.map((_, k) => out.slice(Math.max(0, k - 2), k + 3).some((l) => l[0] !== " "));
  const lines = [];
  let skipped = 0;
  out.forEach((l, k) => {
    if (l[0] === " " && !near[k]) skipped++;
    else {
      if (skipped) lines.push(["…", `${skipped} unchanged line${skipped === 1 ? "" : "s"}`]);
      skipped = 0;
      lines.push(l);
    }
  });
  if (skipped) lines.push(["…", `${skipped} unchanged line${skipped === 1 ? "" : "s"}`]);
  return lines;
}

function optSuggestion(scope, g) {
  const kindLabel = { prompt: "Prompt", model: "Model", rounds: "Setting", review: "Setting", advice: "Advice" }[g.kind] || "Advice";
  const where = {
    prompt: `Settings → Prompts → ${AGENT_NAMES[g.target] || "Developer"}`,
    model: `Settings → Agents → ${AGENT_NAMES[g.target] || g.target}`,
    rounds: "Settings → Automation → QA rounds",
    review: "Settings → Automation → Finding review",
    advice: "You do it",
  }[g.kind];
  const sid = `${scope}#${g.id}`;
  const ref = `data-scope="${esc(scope)}" data-id="${esc(g.id)}"`;
  if (g.status === "dismissed")
    return `<div class="op-sug dismissed" id="opt-${esc(g.id)}"><span class="op-kind">${esc(kindLabel)}</span><span class="op-sug-t">${esc(g.title)}</span><span class="sx-dim">Dismissed</span><button class="btn ghost-muted xs" data-opt-decide="undo" ${ref}>${ic("rotate")}Undo</button></div>`;
  let body = "";
  if (g.kind === "prompt")
    body = `<div class="op-diff">${optDiff(g.current, g.text)
      .map(([m, l]) => `<div class="${m === "+" ? "add" : m === "-" ? "del" : m === "…" ? "fold" : ""}"><span>${m === "…" ? "" : m}</span>${esc(l)}</div>`)
      .join("")}</div>`;
  else if (g.kind === "advice") body = `<div class="op-advice">${optCode(g.text)}</div>`;
  else {
    const label = g.kind === "model" ? `${AGENT_NAMES[g.target] || g.target} model` : g.kind === "rounds" ? "QA rounds before Prompt Factory asks you" : "Finding review";
    const to = g.kind === "model" ? g.model : g.kind === "rounds" ? String(g.value) : g.on ? "on" : "off";
    body = `<div class="op-change"><span class="sx-dim">${esc(label)}</span><div class="del">${ic("x")}${esc(g.current || "–")}</div><div class="add">${ic("check")}${esc(to)}</div></div>`;
  }
  const busy = optUi.busy[sid] ? "disabled" : "";
  const acts =
    g.status === "approved"
      ? `<span class="op-done tone-pass">${ic("checkCircle")}${g.kind === "advice" ? "Marked done." : "Approved and applied. Prompt Factory compares the tickets after it."}</span><button class="btn ghost-muted xs" data-opt-decide="undo" ${ref} ${busy}>${ic("rotate")}Undo</button>`
      : `<button class="btn primary sm" data-opt-decide="approve" ${ref} ${busy}>${ic("check")}${g.kind === "advice" ? "Mark done" : "Approve"}</button><button class="btn ghost-muted sm" data-opt-decide="dismiss" ${ref} ${busy}>Dismiss</button>`;
  return `<div class="op-sug ${g.status || ""}" id="opt-${esc(g.id)}">
      <div class="op-sug-h"><span class="op-kind">${esc(kindLabel)}</span><h4>${esc(g.title)}</h4></div>
      <div class="op-sug-m"><span>${ic("sliders")}${esc(where)}</span>${g.effect ? `<span>${ic("zap")}${esc(g.effect)}</span>` : ""}</div>
      ${body}
      <div class="op-sug-a">${acts}</div>
    </div>`;
}

/** The changes card on the Stats page: each approved change and the done tickets before and after it. */
function optChangesCard() {
  const list = [...(optUi.store.changes || [])].filter((c) => c.kind !== "advice").reverse();
  if (!list.length || !statsUi.data) return "";
  const tasks = statsUi.data.tasks.filter((t) => t.doneAt);
  const measure = (done) => {
    if (!done.length) return null;
    const sums = done.map((t) => sumSteps(t.steps));
    const qa = done.filter((t) => t.steps.some((s) => s.kind === "qa"));
    return {
      cost: sums.reduce((a, s) => a + s.cost, 0) / done.length,
      tokens: sums.reduce((a, s) => a + s.tokens, 0) / done.length,
      firstPass: qa.length ? qa.filter((t) => t.rounds <= 1).length / qa.length : null,
    };
  };
  const rows = list
    .map((c) => {
      const at = ms(c.at);
      const after = tasks.filter((t) => ms(t.doneAt) >= at && t.steps.some((s) => ms(s.started) >= at));
      const before = tasks.filter((t) => ms(t.doneAt) < at && ms(t.doneAt) >= at - 30 * 86400e3);
      const a = measure(after);
      const b = measure(before);
      const when = new Date(c.at).toLocaleDateString([], { month: "short", day: "numeric" });
      const eff = (label, get, fmt, good, pts = false) => {
        const va = a && get(a);
        const vb = b && get(b);
        if (va == null || vb == null) return "";
        return `<span class="op-eff"><span class="sx-dim">${esc(label)}</span> ${fmt(vb)} → <b>${fmt(va)}</b>${statsTrend(va, vb, { good, pts, title: `Before the change: ${fmt(vb)}` })}</span>`;
      };
      const effects = a && b
        ? [eff("Cost per ticket", (m) => m.cost, fmtCost, "down"), eff("Tokens per ticket", (m) => m.tokens, fmtCompact, "down"), eff("QA first pass", (m) => m.firstPass, fmtPct, "up", true)].join("")
        : `<span class="sx-dim">${!b ? "No done ticket in the 30 days before it, so there is nothing to compare." : "No ticket done after it yet."}</span>`;
      const [scope, id] = [c.id.slice(0, c.id.lastIndexOf("#")), c.id.slice(c.id.lastIndexOf("#") + 1)];
      return `<div class="op-ch"><div class="op-ch-t"><span class="op-kind">${esc({ prompt: "Prompt", model: "Model" }[c.kind] || "Setting")}</span><b>${esc(c.title)}</b><span class="sx-dim">${esc(when)} · ${after.length} ticket${after.length === 1 ? "" : "s"} done after it · <button class="op-undo" data-opt-decide="undo" data-scope="${esc(scope)}" data-id="${esc(id)}">Undo</button></span></div><div class="op-ch-e">${effects}</div></div>`;
    })
    .join("");
  return `<section class="sx-card">
    <div class="sx-card-h"><h3>Changes and their effect</h3><span class="sx-note">Done tickets after each approved change, and in the 30 days before it</span></div>
    <div class="op-changes">${rows}</div></section>`;
}

// ------------------------------------------------------------ events

async function optDecide(scope, id, decision) {
  const sid = `${scope}#${id}`;
  optUi.busy[sid] = true;
  renderStats();
  try {
    optUi.store = await invoke("optimize_decide", { scope, id, decision });
    if (decision === "approve") {
      const g = optUi.store.results[scope]?.suggestions.find((x) => x.id === id);
      if (g && g.kind !== "advice") toast?.("Change applied", g.title, "good");
    }
  } catch (e) {
    toast?.("Could not change the setting", String(e), "error");
  }
  delete optUi.busy[sid];
  renderStats();
}

document.addEventListener("click", async (e) => {
  const view = e.target.closest("#stats-view");
  if (!view) return;
  const t = e.target.closest("[data-opt-task],[data-opt-period],[data-opt-back],[data-opt-run],[data-opt-reread],[data-opt-decide],[data-opt-jump]");
  if (!t) return;
  e.preventDefault();
  const ds = t.dataset;
  if (ds.optTask) {
    const task = statsUi.data?.tasks.find((x) => taskId(x) === ds.optTask);
    if (task) openOptimize({ kind: "task", id: ds.optTask, key: task.key, started: task.started });
    return;
  }
  if ("optPeriod" in ds) return openOptimize({ kind: "period", days: statsUi.days });
  if ("optBack" in ds) return closeOptimize();
  if ("optReread" in ds) return optLoadDigest(optUi.scope, true);
  if (ds.optJump) return $(`#opt-${CSS.escape(ds.optJump)}`)?.scrollIntoView({ behavior: "smooth", block: "center" });
  if (ds.optDecide) return optDecide(ds.scope, ds.id, ds.optDecide);
  if ("optRun" in ds) {
    t.disabled = true;
    try {
      optUi.store = await invoke("optimize_start", { scope: optId(optUi.scope) });
    } catch (err) {
      toast?.("Could not start the Optimize agent", String(err), "error");
    }
    optWatch();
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
  const { pts, marks } = optUi.ctx;
  const r = plot.getBoundingClientRect();
  const f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
  const i = Math.round(f * (pts.length - 1));
  const step = [...marks].reverse().find((m) => m.at <= i);
  const tip = plot.querySelector(".sx-tip");
  const cur = plot.querySelector(".op-cursor");
  tip.innerHTML = `<b>Request ${i + 1}</b><span class="v">${fmtCompact(pts[i].c)} tokens</span><span>${esc(optStep(step?.name || ""))} · ${fmtCompact(pts[i].o)} output</span>`;
  tip.classList.remove("hidden");
  cur.classList.remove("hidden");
  const x = (i / Math.max(1, pts.length - 1)) * r.width;
  cur.style.left = `${x}px`;
  tip.style.left = `${Math.max(tip.offsetWidth / 2, Math.min(r.width - tip.offsetWidth / 2, x))}px`;
});
