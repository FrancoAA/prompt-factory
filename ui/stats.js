"use strict";
/*
 * Stats view (a MOCK): tickets done, merge requests and token usage per task.
 *
 * The numbers are SAMPLE DATA made here, in the shape the backend will send
 * (`stats` command, see statsSample). Where the real numbers come from:
 * - Tokens per task: each agent step's T3 Code thread → its provider session
 *   (T3 Code's provider_threads.nativeThreadRef) → the agent's own log
 *   (~/.claude/projects/…/<session>.jsonl, ~/.codex/sessions/…), summed per request.
 * - Merge requests and done tickets: the runs, their dated events, and the MR state from GitLab.
 * Uses app.js globals: $, esc, ic, ui, setHtml, run, openDrawer.
 */

/** Prices in USD per million tokens, for the estimate. Sample values. */
const STATS_PRICES = {
  "claude-sonnet-5-5": { input: 3, cacheWrite: 3.75, cacheRead: 0.3, output: 15 },
  "claude-opus-5-5": { input: 5, cacheWrite: 6.25, cacheRead: 0.5, output: 25 },
  "claude-haiku-5-5": { input: 1, cacheWrite: 1.25, cacheRead: 0.1, output: 5 },
  "gpt-6-sol": { input: 1.25, cacheWrite: 1.25, cacheRead: 0.125, output: 10 },
};
const STEP_NAMES = { triage: "Triage", implement: "Developer", qa: "QA", fix: "Fix pipeline", review: "Finding review" };
const TASK_STATES = {
  done: { label: "Done", tone: "pass", icon: "checkCircle" },
  qa: { label: "In QA", tone: "qa", icon: "shield" },
  work: { label: "In progress", tone: "run", icon: "circleHalf" },
  wait: { label: "Waits for you", tone: "wait", icon: "help" },
};

/** A small seeded random generator, so the sample is the same on each open. */
function statsRandom(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Sample data: about 180 days of tasks, each with its agent steps (90 days and the 90 days before). */
function statsSample() {
  const rnd = statsRandom(20261205);
  const pick = (a) => a[Math.floor(rnd() * a.length)];
  const between = (a, b) => a + (b - a) * rnd();
  const summaries = [
    "Retry webhooks with backoff", "Empty state for saved searches", "Upgrade the payments SDK to v18", "Log the request id on failed charges",
    "Migrate the old cron jobs", "Add a greet function", "Fix the refund rounding", "Paginate the audit log", "Show the plan limits in Settings",
    "Cache the exchange rates", "Remove the legacy export", "Rate-limit the login endpoint", "Timezone in the weekly report", "Retry failed emails",
    "Dark mode for the invoice page", "Validate IBAN numbers", "Speed up the search index", "Archive old tenants", "Fix flaky checkout test",
    "Add SSO for the admin app", "Split the billing service config", "CSV import errors per row", "Bulk edit for tags", "Health check for the queue",
    "Unify date pickers", "Track failed webhooks", "Clean up feature flags",
  ];
  const now = Date.now();
  const tasks = [];
  const step = (kind, startMs, { round = 0, model = "claude-sonnet-5-5", big = 1, remote = false } = {}) => {
    const size = { triage: 0.12, implement: 1, qa: 0.14, fix: 0.25, review: 0.03 }[kind] * big;
    const requests = Math.max(3, Math.round(between(30, 210) * size));
    const s = {
      kind, round, model, requests, remote,
      harness: model.startsWith("gpt") ? "Codex" : "Claude",
      input: Math.round(requests * between(1.5, 3)),
      cacheWrite: Math.round(requests * between(1500, 3200)),
      cacheRead: Math.round(requests * between(28000, 170000)),
      output: Math.round(requests * between(200, 420)),
      minutes: Math.max(1, Math.round(requests * between(0.12, 0.3))),
      started: new Date(startMs).toISOString(),
    };
    if (remote) Object.assign(s, { input: 0, cacheWrite: 0, cacheRead: 0, output: 0, requests: 0 });
    return s;
  };
  for (let i = 0; i < 72; i++) {
    // More tasks in the last weeks, so the trends show a change.
    const startMs = now - (1 + 177 * rnd() ** 1.6) * 86400e3;
    const big = between(0.4, 1.6);
    const model = rnd() < 0.18 ? "claude-opus-5-5" : rnd() < 0.12 ? "gpt-6-sol" : "claude-sonnet-5-5";
    const steps = [];
    let t = startMs;
    if (rnd() < 0.6) steps.push(step("triage", t, { model: "claude-haiku-5-5", big }));
    t += between(0.5, 6) * 3600e3;
    const remote = rnd() < 0.08;
    steps.push(step("implement", t, { model, big, remote }));
    const rounds = rnd() < 0.62 ? 1 : rnd() < 0.75 ? 2 : 3;
    for (let r = 1; r <= rounds; r++) {
      t += between(0.6, 3) * 3600e3;
      steps.push(step("qa", t, { round: r, big, remote }));
      if (r > 1) steps.push(step("review", t, { round: r, model: "claude-haiku-5-5", big }));
      if (r < rounds) steps.push(step("implement", t + 1800e3, { round: r + 1, model, big: big * 0.35, remote }));
    }
    if (rnd() < 0.15) steps.push(step("fix", t + 7200e3, { model, big }));
    const age = (now - startMs) / 86400e3;
    const state = age < 2 ? pick(["work", "qa", "wait"]) : age < 5 ? pick(["done", "qa", "done"]) : "done";
    const doneAt = state === "done" ? new Date(Math.min(now, t + between(2, 30) * 3600e3)).toISOString() : null;
    const hasMr = state === "done" ? rnd() < 0.92 : state !== "work" && rnd() < 0.5;
    tasks.push({
      key: `${pick(["PAY", "WEB", "OPS"])}-${100 + i * 7 + Math.floor(rnd() * 6)}`,
      summary: summaries[i % summaries.length],
      state,
      started: new Date(startMs).toISOString(),
      doneAt,
      mr: hasMr ? { iid: 300 + i * 3, state: state === "done" ? (rnd() < 0.85 ? "merged" : "opened") : "opened" } : null,
      steps,
    });
  }
  return { sample: true, tasks, prices: STATS_PRICES };
}

// ------------------------------------------------------------ numbers

const tokensOf = (s) => s.input + s.cacheWrite + s.cacheRead + s.output;
function costOf(s) {
  const p = STATS_PRICES[s.model];
  if (!p) return 0;
  return (s.input * p.input + s.cacheWrite * p.cacheWrite + s.cacheRead * p.cacheRead + s.output * p.output) / 1e6;
}
function sumSteps(steps) {
  const t = { input: 0, cacheWrite: 0, cacheRead: 0, output: 0, requests: 0, minutes: 0, cost: 0, tokens: 0, unknown: 0 };
  for (const s of steps) {
    if (s.remote) {
      t.unknown++;
      t.minutes += s.minutes;
      continue;
    }
    for (const k of ["input", "cacheWrite", "cacheRead", "output", "requests", "minutes"]) t[k] += s[k];
    t.cost += costOf(s);
    t.tokens += tokensOf(s);
  }
  return t;
}
const fmtCompact = (n) => new Intl.NumberFormat([], { notation: "compact", maximumFractionDigits: n >= 1e6 ? 1 : 0 }).format(n);
const fmtInt = (n) => new Intl.NumberFormat().format(Math.round(n));
const fmtCost = (n) => (n >= 100 ? `$${Math.round(n)}` : `$${n.toFixed(2)}`);
const fmtMinutes = (m) => (m < 60 ? `${Math.round(m)} min` : `${Math.floor(m / 60)} h ${String(Math.round(m % 60)).padStart(2, "0")} min`);
const fmtPct = (x) => `${Math.round(x * 100)}%`;

const msOf = (iso) => new Date(iso).getTime();

/** The numbers of one time window [a, b): done tickets, MRs, tokens, cost, QA rounds, agent time. */
function statsWindow(data, a, b) {
  const inWin = (iso) => iso && msOf(iso) >= a && msOf(iso) < b;
  const steps = data.tasks.flatMap((t) => t.steps.filter((s) => inWin(s.started)));
  // A task counts for QA in the window of its first QA round.
  const rounds = data.tasks
    .map((t) => t.steps.filter((s) => s.kind === "qa"))
    .filter((qa) => qa.length && inWin(qa[0].started))
    .map((qa) => Math.max(...qa.map((s) => s.round)));
  const withMr = data.tasks.filter((t) => t.mr && inWin(t.started));
  return {
    steps,
    total: sumSteps(steps),
    done: data.tasks.filter((t) => inWin(t.doneAt)).length,
    mrs: withMr.length,
    merged: withMr.filter((t) => t.mr.state === "merged").length,
    qaTasks: rounds.length,
    firstPass: rounds.length ? rounds.filter((r) => r === 1).length / rounds.length : null,
    avgRounds: rounds.length ? rounds.reduce((x, y) => x + y, 0) / rounds.length : 0,
  };
}

/** Points per half of a tile's sparkline: the previous period, then this period. */
const SPARK_POINTS = 12;

/** The tasks and totals of a period (days back from now), the same numbers for the period before, and the sparkline windows. */
function statsPeriod(data, days) {
  const now = Date.now();
  const span = days * 86400e3;
  const from = now - span;
  const cur = statsWindow(data, from, Infinity);
  const prev = statsWindow(data, from - span, from);
  const size = span / SPARK_POINTS;
  // Each point covers the last quarter period up to it, so few tickets per point do not make spikes.
  const series = Array.from({ length: SPARK_POINTS * 2 }, (_, i) => {
    const end = from - span + (i + 1) * size;
    return statsWindow(data, end - 3 * size, i === SPARK_POINTS * 2 - 1 ? Infinity : end);
  });
  return {
    ...cur,
    days,
    from,
    tasks: data.tasks.filter((t) => msOf(t.started) >= from || (t.doneAt && msOf(t.doneAt) >= from)),
    prev,
    series,
  };
}

/** Buckets for the chart: days for 7 and 30 days, weeks for longer periods. */
function statsBuckets(p, measure) {
  const weekly = p.days > 30;
  const size = (weekly ? 7 : 1) * 86400e3;
  const start = new Date(p.from);
  start.setHours(0, 0, 0, 0);
  const n = Math.ceil((Date.now() - start.getTime()) / size);
  const out = Array.from({ length: n }, (_, i) => ({ at: start.getTime() + i * size, steps: [] }));
  for (const s of p.steps) {
    const i = Math.floor((new Date(s.started).getTime() - start.getTime()) / size);
    if (out[i]) out[i].steps.push(s);
  }
  for (const b of out) {
    b.sum = sumSteps(b.steps);
    b.value = measure === "cost" ? b.sum.cost : b.sum.tokens;
    b.label = weekly
      ? `Week of ${new Date(b.at).toLocaleDateString([], { month: "short", day: "numeric" })}`
      : new Date(b.at).toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
    b.tick = new Date(b.at).toLocaleDateString([], { month: "short", day: "numeric" });
  }
  return out;
}

/** A round top for the axis: 1, 2 or 5 times a power of ten. */
function niceMax(v) {
  if (v <= 0) return 1;
  const p = 10 ** Math.floor(Math.log10(v));
  return [1, 2, 2.5, 5, 10].map((m) => m * p).find((m) => m >= v);
}

// ------------------------------------------------------------ view

const statsUi = { days: 30, measure: "tokens", open: new Set(), sort: "tokens", data: null, page: "stats" };

function openStats() {
  if (ui.drawerKey) closeDrawer?.();
  ui.view = "stats";
  statsUi.data ||= statsSample();
  document.body.classList.add("view-stats");
  render();
  renderStats();
  $("#stats-view").focus({ preventScroll: true });
}
function closeStats() {
  ui.view = "board";
  statsUi.page = "stats";
  document.body.classList.remove("view-stats");
  render();
}

function renderStats() {
  const view = $("#stats-view");
  if (ui.view !== "stats" || !view) return;
  // The Optimize page (ui/optimize.js) shows in place of the stats.
  if (statsUi.page === "optimize") return setHtml(view, `<div class="sx">${renderOptimize()}</div>`);
  const p = statsPeriod(statsUi.data, statsUi.days);
  const cost = statsUi.measure === "cost";
  const seg = (name, cur, opts) =>
    `<div class="sx-seg" role="radiogroup" aria-label="${esc(name)}">${opts
      .map(([v, l]) => `<button role="radio" aria-checked="${v === cur}" data-sx="${name}" data-v="${v}">${esc(l)}</button>`)
      .join("")}</div>`;
  const perDone = p.done ? p.total.cost / p.done : 0;
  const perDonePrev = p.prev.done ? p.prev.total.cost / p.prev.done : 0;
  const share = p.total.tokens ? p.total.cacheRead / p.total.tokens : 0;
  const before = `the ${p.days} days before`;
  // good: up is good (more done work). neutral: up is not good or bad by itself (more work uses more tokens).
  const tile = ({ label, value, sub, title = "", get, cur, prev, fmt, good = "neutral", pts = false }) =>
    `<div class="sx-tile"${title ? ` title="${esc(title)}"` : ""}>
      <span class="sx-tl">${esc(label)}</span>${statsTrend(cur, prev, { good, pts, title: `In ${before}: ${prev == null ? "no data" : fmt(prev)}` })}
      <b class="sx-tv">${value}</b>${statsSpark(p.series.map(get))}
      <span class="sx-ts">${sub}</span></div>`;

  const html = `
    <div class="sx-head">
      <div class="sx-title"><span class="sx-sample" title="This page is a mock. The numbers are sample data.">${ic("info")}Mock · sample data</span></div>
      <div class="sx-tools"><button class="btn outline sm" data-opt-period title="Find why the runs of this period used so many tokens">${ic("zap")}Optimize runs</button>${seg("days", String(statsUi.days), [["7", "7 days"], ["30", "30 days"], ["90", "90 days"]])}</div>
    </div>
    <div class="sx-tiles">
      ${tile({ label: "Tickets done", value: fmtInt(p.done), sub: `${fmtInt(p.prev.done)} in ${before}`, get: (w) => w.done, cur: p.done, prev: p.prev.done, fmt: fmtInt, good: "up" })}
      ${tile({ label: "Merge requests", value: fmtInt(p.mrs), sub: `${fmtInt(p.merged)} merged`, get: (w) => w.mrs, cur: p.mrs, prev: p.prev.mrs, fmt: fmtInt, good: "up" })}
      ${tile({ label: "Tokens", value: fmtCompact(p.total.tokens), sub: `${fmtCompact(p.total.output)} output · ${fmtPct(share)} cache reads`, title: `${fmtInt(p.total.tokens)} tokens: ${fmtInt(p.total.input)} input, ${fmtInt(p.total.cacheWrite)} cache writes, ${fmtInt(p.total.cacheRead)} cache reads, ${fmtInt(p.total.output)} output`, get: (w) => w.total.tokens, cur: p.total.tokens, prev: p.prev.total.tokens, fmt: fmtCompact })}
      ${tile({ label: "Estimated cost", value: fmtCost(p.total.cost), sub: p.done ? `${fmtCost(perDone)} per ticket done${perDonePrev ? `, was ${fmtCost(perDonePrev)}` : ""}` : "No ticket done", get: (w) => w.total.cost, cur: p.total.cost, prev: p.prev.total.cost, fmt: fmtCost })}
      ${tile({ label: "QA first pass", value: p.firstPass == null ? "–" : fmtPct(p.firstPass), sub: p.qaTasks ? `${p.avgRounds.toFixed(1)} rounds on average` : "No QA in this period", get: (w) => w.firstPass, cur: p.firstPass, prev: p.prev.firstPass, fmt: fmtPct, good: "up", pts: true })}
      ${tile({ label: "Agent time", value: fmtMinutes(p.total.minutes), sub: `${fmtInt(p.total.requests)} model requests`, get: (w) => w.total.minutes, cur: p.total.minutes, prev: p.prev.total.minutes, fmt: fmtMinutes })}
    </div>
    <section class="sx-card">
      <div class="sx-card-h"><h3>${cost ? "Estimated cost" : "Tokens"} per ${p.days > 30 ? "week" : "day"}</h3>${seg("measure", statsUi.measure, [["tokens", "Tokens"], ["cost", "Cost"]])}</div>
      ${statsChart(statsBuckets(p, statsUi.measure), (v) => (cost ? fmtCost(v) : fmtCompact(v)), "big")}
    </section>
    ${optChangesCard()}
    <section class="sx-card">
      <div class="sx-card-h"><h3>Per task</h3><span class="sx-note">Click a task for its agent steps.</span></div>
      ${statsTable(p)}
    </section>
    <div class="sx-pair">
      <section class="sx-card"><div class="sx-card-h"><h3>By model</h3></div>${statsRanked(p, "model", (s) => s.model)}</section>
      <section class="sx-card"><div class="sx-card-h"><h3>By step</h3></div>${statsRanked(p, "step", (s) => STEP_NAMES[s.kind])}</section>
    </div>
    <section class="sx-about">
      <h3>${ic("info")}Where the numbers come from</h3>
      <ul>
        <li><b>Tokens</b>: each agent step has a T3 Code thread. T3 Code links the thread to the agent's own session, and the agent's log (Claude Code in <code>~/.claude/projects</code>, Codex in <code>~/.codex/sessions</code>) records the tokens of each request. Prompt Factory adds them up per step and per task.</li>
        <li><b>Estimated cost</b> uses the model's list prices. A subscription plan does not pay these prices.</li>
        <li><b>Not counted</b>: steps on a linked machine (their logs are on that machine), and agent work outside Prompt Factory.</li>
        <li><b>Merge requests and done tickets</b> come from the runs and their events. A forgotten run takes its numbers with it.</li>
      </ul>
    </section>`;
  setHtml(view, `<div class="sx">${html}</div>`);
}

/**
 * The change from the period before: an arrow, the change, and a tone.
 * Percent for counts and amounts; percentage points (pts) for a rate.
 */
function statsTrend(cur, prev, { good, pts, title }) {
  if (cur == null || prev == null) return `<span class="sx-trend flat" title="${esc(title)}">No data before</span>`;
  const diff = pts ? Math.round((cur - prev) * 100) : prev ? Math.round(((cur - prev) / prev) * 100) : null;
  if (diff == null) return cur ? `<span class="sx-trend flat" title="${esc(title)}">New</span>` : "";
  const dir = diff > 0 ? "up" : diff < 0 ? "down" : "flat";
  const tone = dir === "flat" || good === "neutral" ? "flat" : (dir === "up") === (good === "up") ? "good" : "bad";
  const text = dir === "flat" ? "Same" : `${Math.abs(diff)}${pts ? (Math.abs(diff) === 1 ? " pt" : " pts") : "%"}`;
  const say = dir === "flat" ? "No change" : `${dir === "up" ? "Up" : "Down"} ${text}`;
  return `<span class="sx-trend ${tone} ${dir}" title="${esc(title)}" aria-label="${esc(`${say} from ${title.replace(/^In /, "")}`)}">${dir === "flat" ? "" : ic("arrowUp")}${text}</span>`;
}

/** A sparkline: the period before (dim, dashed) and this period (accent), on one scale. Gaps where a window has no value. */
function statsSpark(values) {
  const w = 120;
  const h = 32;
  const max = Math.max(1e-9, ...values.filter((v) => v != null));
  const x = (i) => (i / (values.length - 1)) * w;
  const y = (v) => h - 2 - (v / max) * (h - 4);
  const line = (from, to) => {
    let d = "";
    let pen = false;
    for (let i = from; i <= to; i++) {
      if (values[i] == null) {
        pen = false;
        continue;
      }
      d += `${pen ? "L" : "M"}${x(i).toFixed(1)} ${y(values[i]).toFixed(1)}`;
      pen = true;
    }
    return d;
  };
  const half = values.length / 2;
  const cur = line(half - 1, values.length - 1);
  const area = values.slice(half - 1).every((v) => v != null) ? `${cur}L${w} ${h}L${x(half - 1).toFixed(1)} ${h}Z` : "";
  return `<svg class="sx-spark" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" aria-hidden="true">
    <line class="sx-spark-mid" x1="${x(half - 1)}" x2="${x(half - 1)}" y1="0" y2="${h}"/>
    ${area ? `<path class="sx-spark-area" d="${area}"/>` : ""}
    <path class="sx-spark-prev" d="${line(0, half - 1)}"/>
    <path class="sx-spark-cur" d="${cur}"/></svg>`;
}

/** A bar chart with one series. Each bar has a hit target the full height of the plot. */
function statsChart(buckets, fmt, size) {
  const max = niceMax(Math.max(0, ...buckets.map((b) => b.value)));
  const every = Math.max(1, Math.ceil(buckets.length / (size === "big" ? 8 : 4)));
  const grid = [1, 0.5, 0]
    .map((f) => `<div class="sx-gl" style="--y:${(1 - f) * 100}%"><span>${f === 0 ? "0" : fmt(max * f)}</span></div>`)
    .join("");
  const bars = buckets
    .map(
      (b, i) =>
        `<div class="sx-col" data-i="${i}" tabindex="-1"><div class="sx-bar${b.value ? "" : " zero"}" style="--h:${(b.value / max) * 100}%"></div></div>`
    )
    .join("");
  // Every second label hides on a phone (styles.css), so the labels do not touch.
  const ticks = buckets.map((b, i) => `<span${(i / every) % 2 === 1 ? ' class="alt"' : ""}>${i % every === 0 ? esc(b.tick) : ""}</span>`).join("");
  const label = buckets.map((b) => `${b.label}: ${fmt(b.value)}`).join("; ");
  const id = `sx${Math.random().toString(36).slice(2, 8)}`;
  statsUi.charts ||= {};
  statsUi.charts[id] = { buckets, fmt };
  return `<div class="sx-chart ${size}" data-chart="${id}" style="--n:${buckets.length}" role="img" aria-label="${esc(label)}">
    <div class="sx-plot">${grid}<div class="sx-bars">${bars}</div><div class="sx-tip hidden" aria-hidden="true"></div></div>
    <div class="sx-x" aria-hidden="true">${ticks}</div></div>`;
}

/** The task table: one row per task, the steps under it when open. */
function statsTable(p) {
  const rows = p.tasks
    .map((t) => ({ t, sum: sumSteps(t.steps) }))
    .sort((a, b) => (statsUi.measure === "cost" ? b.sum.cost - a.sum.cost : b.sum.tokens - a.sum.tokens));
  const top = Math.max(1, ...rows.map((r) => (statsUi.measure === "cost" ? r.sum.cost : r.sum.tokens)));
  if (!rows.length) return `<div class="sx-empty">No agent work in this period.</div>`;
  const stepText = (steps) => {
    const qa = steps.filter((s) => s.kind === "qa").length;
    const parts = [];
    if (steps.some((s) => s.kind === "triage")) parts.push("Triage");
    parts.push("Developer");
    if (qa) parts.push(qa > 1 ? `QA ×${qa}` : "QA");
    if (steps.some((s) => s.kind === "fix")) parts.push("Fix");
    return parts.join(" · ");
  };
  const body = rows
    .map(({ t, sum }) => {
      const st = TASK_STATES[t.state];
      const open = statsUi.open.has(t.key);
      const v = statsUi.measure === "cost" ? sum.cost : sum.tokens;
      const mr = t.mr
        ? `<span class="sx-mr ${t.mr.state}">${ic("gitMerge")}!${t.mr.iid}<span>${t.mr.state === "merged" ? "Merged" : "Open"}</span></span>`
        : `<span class="sx-dim">No MR</span>`;
      const unknown = sum.unknown ? `<span class="sx-unk" title="${sum.unknown} step${sum.unknown === 1 ? "" : "s"} ran on a linked machine: tokens not counted">${ic("alert")}</span>` : "";
      return `<tr class="sx-row ${open ? "open" : ""}" data-task="${esc(t.key)}" tabindex="0" aria-expanded="${open}">
        <td><div class="sx-task"><span class="sx-chev">${ic("chevronRight")}</span><span class="sx-k">${esc(t.key)}</span><span class="sx-sum">${esc(t.summary)}</span></div></td>
        <td><span class="sx-state tone-${st.tone}">${ic(st.icon)}${st.label}</span></td>
        <td>${mr}</td>
        <td class="sx-steps">${stepText(t.steps)}</td>
        <td class="num">${fmtMinutes(sum.minutes)}</td>
        <td class="num sx-amt"><span class="sx-inl" style="--f:${(v / top).toFixed(4)}"></span><span>${unknown}${statsUi.measure === "cost" ? fmtCost(sum.cost) : fmtCompact(sum.tokens)}</span></td>
      </tr>${open ? `<tr class="sx-detail"><td colspan="6">${statsSteps(t)}</td></tr>` : ""}`;
    })
    .join("");
  return `<div class="sx-tablewrap"><table class="sx-table">
    <thead><tr><th>Task</th><th>State</th><th>Merge request</th><th>Agent steps</th><th class="num">Agent time</th><th class="num">${statsUi.measure === "cost" ? "Est. cost" : "Tokens"}</th></tr></thead>
    <tbody>${body}</tbody></table></div>`;
}

/** The agent steps of one task, with each kind of token. */
function statsSteps(t) {
  const rows = t.steps
    .map((s) => {
      const name = `${STEP_NAMES[s.kind]}${s.kind === "qa" || (s.kind === "implement" && s.round > 1) || s.kind === "review" ? ` · round ${s.round}` : ""}`;
      if (s.remote)
        return `<tr><td>${esc(name)}</td><td>${esc(s.harness)} · ${esc(s.model)}</td><td colspan="6" class="sx-dim">On a linked machine: its log is not on this computer, so the tokens are not counted.</td><td class="num">${fmtMinutes(s.minutes)}</td></tr>`;
      return `<tr><td>${esc(name)}</td><td>${esc(s.harness)} · ${esc(s.model)}</td><td class="num">${fmtInt(s.requests)}</td><td class="num">${fmtCompact(s.input)}</td><td class="num">${fmtCompact(s.cacheWrite)}</td><td class="num">${fmtCompact(s.cacheRead)}</td><td class="num">${fmtCompact(s.output)}</td><td class="num">${fmtCost(costOf(s))}</td><td class="num">${fmtMinutes(s.minutes)}</td></tr>`;
    })
    .join("");
  const sum = sumSteps(t.steps);
  return `<div class="sx-sub"><table>
    <thead><tr><th>Step</th><th>Agent</th><th class="num">Requests</th><th class="num">Input</th><th class="num">Cache writes</th><th class="num">Cache reads</th><th class="num">Output</th><th class="num">Est. cost</th><th class="num">Time</th></tr></thead>
    <tbody>${rows}</tbody>
    <tfoot><tr><td colspan="2">Total</td><td class="num">${fmtInt(sum.requests)}</td><td class="num">${fmtCompact(sum.input)}</td><td class="num">${fmtCompact(sum.cacheWrite)}</td><td class="num">${fmtCompact(sum.cacheRead)}</td><td class="num">${fmtCompact(sum.output)}</td><td class="num">${fmtCost(sum.cost)}</td><td class="num">${fmtMinutes(sum.minutes)}</td></tr></tfoot>
  </table>
  <div class="sx-sub-acts"><button class="btn ghost xs" data-opt-task="${esc(t.key)}">${ic("zap")}Optimize this run</button><button class="btn ghost-muted xs" data-sx-open="${esc(t.key)}">${ic("ticket")}Open the ticket</button><button class="btn ghost-muted xs" disabled title="In the mock, threads do not open">${ic("thread")}Open the threads in T3 Code</button></div></div>`;
}

/** A ranked list with one bar per group: models or steps. */
function statsRanked(p, _id, keyOf) {
  const groups = new Map();
  for (const s of p.steps) {
    if (s.remote) continue;
    const k = keyOf(s);
    const g = groups.get(k) || { tokens: 0, cost: 0 };
    g.tokens += tokensOf(s);
    g.cost += costOf(s);
    groups.set(k, g);
  }
  const cost = statsUi.measure === "cost";
  const list = [...groups.entries()].sort((a, b) => (cost ? b[1].cost - a[1].cost : b[1].tokens - a[1].tokens));
  const top = Math.max(1e-9, ...list.map(([, g]) => (cost ? g.cost : g.tokens)));
  const total = list.reduce((a, [, g]) => a + (cost ? g.cost : g.tokens), 0) || 1;
  if (!list.length) return `<div class="sx-empty">No agent work in this period.</div>`;
  return `<div class="sx-rank">${list
    .map(([k, g]) => {
      const v = cost ? g.cost : g.tokens;
      return `<div class="sx-rk"><span class="sx-rk-l">${esc(k)}</span><span class="sx-rk-bar"><span style="--w:${(v / top) * 100}%"></span></span><span class="sx-rk-v">${cost ? fmtCost(v) : fmtCompact(v)}<span class="sx-dim">${fmtPct(v / total)}</span></span></div>`;
    })
    .join("")}</div>`;
}

// ------------------------------------------------------------ events

document.addEventListener("click", (e) => {
  if (e.target.closest("[data-open-stats]")) return openStats();
  if (e.target.closest("[data-open-board]")) return closeStats();
  const view = e.target.closest("#stats-view");
  if (!view) return;
  const seg = e.target.closest("[data-sx]");
  if (seg) {
    statsUi[seg.dataset.sx] = seg.dataset.sx === "days" ? Number(seg.dataset.v) : seg.dataset.v;
    return renderStats();
  }
  const open = e.target.closest("[data-sx-open]");
  if (open) {
    const key = open.dataset.sxOpen;
    if (typeof ticket === "function" && ticket(key)) {
      closeStats();
      return openDrawer(key);
    }
    return toast?.("This is sample data", `${key} is not one of your tickets.`, "");
  }
  const row = e.target.closest(".sx-row");
  if (row) {
    const k = row.dataset.task;
    if (statsUi.open.has(k)) statsUi.open.delete(k);
    else statsUi.open.add(k);
    renderStats();
    $(`#stats-view .sx-row[data-task="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
  }
});
document.addEventListener("keydown", (e) => {
  const row = e.target.closest?.("#stats-view .sx-row");
  if (row && (e.key === "Enter" || e.key === " ")) {
    e.preventDefault();
    row.click();
  }
});
// The tooltip of a bar: its period and value, and for tokens the kinds of tokens.
document.addEventListener("pointermove", (e) => {
  const chart = e.target.closest?.("#stats-view .sx-chart");
  document.querySelectorAll("#stats-view .sx-tip:not(.hidden)").forEach((t) => {
    if (!chart || !chart.contains(t)) t.classList.add("hidden");
  });
  document.querySelectorAll("#stats-view .sx-col.hot").forEach((c) => c.classList.remove("hot"));
  if (!chart) return;
  const col = e.target.closest(".sx-col");
  const tip = chart.querySelector(".sx-tip");
  const def = statsUi.charts?.[chart.dataset.chart];
  if (!col || !def) return tip.classList.add("hidden");
  const b = def.buckets[Number(col.dataset.i)];
  col.classList.add("hot");
  // The usage chart adds the other measure and the kinds of tokens; the count charts need nothing more.
  const usage = b.sum && b.value === (statsUi.measure === "cost" ? b.sum.cost : b.sum.tokens) && b.value > 0;
  const other = statsUi.measure === "cost" ? `${fmtCompact(b.sum?.tokens || 0)} tokens` : `${fmtCost(b.sum?.cost || 0)} estimated`;
  const detail = usage
    ? `<span>${other} · ${fmtInt(b.sum.requests)} requests</span><span>${fmtCompact(b.sum.output)} output · ${fmtCompact(b.sum.cacheRead)} cache reads</span>`
    : "";
  tip.innerHTML = `<b>${esc(b.label)}</b><span class="v">${def.fmt(b.value)}</span>${detail}`;
  tip.classList.remove("hidden");
  const plot = chart.querySelector(".sx-plot").getBoundingClientRect();
  const r = col.getBoundingClientRect();
  const x = r.left + r.width / 2 - plot.left;
  tip.style.left = `${Math.max(tip.offsetWidth / 2, Math.min(plot.width - tip.offsetWidth / 2, x))}px`;
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || ui.view !== "stats" || ui.modalOpen || e.defaultPrevented) return;
  if (statsUi.page === "optimize") closeOptimize();
  else closeStats();
});
