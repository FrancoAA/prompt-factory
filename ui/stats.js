"use strict";
/*
 * Stats view: tickets done, merge requests and token usage per task.
 *
 * The data comes from the `stats_data` command (src/stats.rs):
 * - Tasks: the runs, the runs that were forgotten or started again, and the lane actions.
 * - Steps: each turn of each T3 thread on this machine whose title starts with "<KEY> · ".
 * - Tokens: T3 Code's token numbers of each turn (the sum of its requests).
 * - Prices: T3 Code's price list. A subscription does not pay them.
 * A linked machine's agents are not here: only the coordinator threads that drive them.
 * Uses app.js globals: $, esc, ic, ui, setHtml, invoke, openDrawer, ticket, toast, boards, qaLaneOf.
 */

const STEP_NAMES = { implement: "Developer", qa: "QA", review: "Finding review", action: "Lane action" };
const TASK_STATES = {
  done: { label: "Done", tone: "pass", icon: "checkCircle" },
  qa: { label: "In QA", tone: "qa", icon: "shield" },
  work: { label: "In progress", tone: "run", icon: "circleHalf" },
  wait: { label: "Waits for you", tone: "wait", icon: "help" },
  failed: { label: "Stopped", tone: "fail", icon: "xCircle" },
  none: { label: "Lane actions only", tone: "idle", icon: "zap" },
};

// ------------------------------------------------------------ numbers

const tokensOf = (s) => s.input + s.cacheWrite + s.cacheRead + s.output;
function costOf(s) {
  const p = statsUi.data?.rates?.[s.model];
  if (!p) return 0;
  return (s.input * p.input + s.cacheWrite * p.cacheWrite + s.cacheRead * p.cacheRead + s.output * p.output) / 1e6;
}
function sumSteps(steps) {
  const t = { input: 0, cacheWrite: 0, cacheRead: 0, output: 0, turns: 0, minutes: 0, cost: 0, tokens: 0, unknown: 0, noPrice: 0 };
  for (const s of steps) {
    t.minutes += s.minutes;
    t.turns++;
    if (!s.counted) {
      t.unknown++;
      continue;
    }
    for (const k of ["input", "cacheWrite", "cacheRead", "output"]) t[k] += s[k];
    t.cost += costOf(s);
    t.tokens += tokensOf(s);
    if (!statsUi.data?.rates?.[s.model] && tokensOf(s)) t.noPrice++;
  }
  return t;
}
/** The name of a step: "Developer", "QA", the action's name; "(coordinator)" when it drives a linked machine. */
function stepName(s, withRound = false, markCoordinator = true) {
  let n = s.kind === "action" ? s.name || "Lane action" : STEP_NAMES[s.kind] || s.kind;
  if (withRound && (s.kind === "qa" || s.kind === "review" || (s.kind === "implement" && s.round > 1))) n += ` · round ${s.round}`;
  return s.coordinator && markCoordinator ? `${n} (coordinator)` : n;
}
const taskId = (t) => `${t.key}@${t.started}`;
const ms = (iso) => (iso ? new Date(iso).getTime() : NaN);
const fmtCompact = (n) => new Intl.NumberFormat([], { notation: "compact", maximumFractionDigits: n >= 1e6 ? 1 : 0 }).format(n);
const fmtInt = (n) => new Intl.NumberFormat().format(Math.round(n));
const fmtCost = (n) => (n >= 100 ? `$${Math.round(n)}` : `$${n.toFixed(2)}`);
const fmtMinutes = (m) => (m < 60 ? `${Math.round(m)} min` : `${Math.floor(m / 60)} h ${String(Math.round(m % 60)).padStart(2, "0")} min`);
const fmtPct = (x) => `${Math.round(x * 100)}%`;

/** The numbers of one time window [a, b): done and started tickets, MRs, tokens, cost, QA rounds, agent time. */
function statsWindow(data, a, b) {
  const inWin = (iso) => iso && ms(iso) >= a && ms(iso) < b;
  const steps = data.tasks.flatMap((t) => t.steps.filter((s) => inWin(s.started)));
  // A task counts for QA in the window of its first QA step.
  const rounds = data.tasks
    .map((t) => ({ t, qa: t.steps.filter((s) => s.kind === "qa") }))
    .filter(({ qa }) => qa.length && inWin(qa[0].started))
    .map(({ t }) => Math.max(1, t.rounds));
  const withMr = data.tasks.filter((t) => t.mr && inWin(t.mr.at));
  return {
    steps,
    total: sumSteps(steps),
    done: data.tasks.filter((t) => inWin(t.doneAt)).length,
    started: data.tasks.filter((t) => inWin(t.started)).length,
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
  const active = (t) => ms(t.started) >= from || ms(t.doneAt) >= from || t.steps.some((s) => ms(s.started) >= from);
  // Data from before the first record: no "period before" to compare with.
  const first = Math.min(...data.tasks.map((t) => ms(t.started)).filter((x) => !Number.isNaN(x)));
  return { ...cur, days, from, tasks: data.tasks.filter(active), prev, series, hasPrev: first < from };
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
    const i = Math.floor((ms(s.started) - start.getTime()) / size);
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

const statsUi = { days: 30, measure: "tokens", open: new Set(), data: null, loading: false, error: "", page: "stats" };

async function loadStats() {
  statsUi.loading = true;
  statsUi.error = "";
  renderStats();
  try {
    statsUi.data = await invoke("stats_data");
    await optLoadState?.();
  } catch (e) {
    statsUi.error = String(e);
  }
  statsUi.loading = false;
  renderStats();
}

function openStats() {
  if (ui.drawerKey) closeDrawer?.();
  ui.view = "stats";
  statsUi.page = "stats";
  document.body.classList.add("view-stats");
  render();
  renderStats();
  $("#stats-view").focus({ preventScroll: true });
  loadStats();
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
  if (!statsUi.data)
    return setHtml(
      view,
      `<div class="sx"><div class="sx-loading">${statsUi.error ? `${ic("alert")}<span>Could not read the stats: ${esc(statsUi.error)}</span><button class="btn outline sm" data-sx-reload>${ic("refresh")}Try again</button>` : `${spinner()}<span>Reading the runs and T3 Code's token numbers…</span>`}</div></div>`
    );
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
  // "Done" follows each board's lanes: a QA pass, or the agent's result on a board with no QA step.
  const qaAll = boards().every((b) => qaLaneOf(b));
  const qaAny = boards().some((b) => qaLaneOf(b));
  const doneSub = qaAll ? "QA passed or marked done" : qaAny ? "QA passed, or the agent finished" : "Agent finished or marked done";
  // good: up is good (more done work). neutral: up is not good or bad by itself (more work uses more tokens).
  const tile = ({ label, value, sub, title = "", get, cur, prev, fmt, good = "neutral", pts = false }) =>
    `<div class="sx-tile"${title ? ` title="${esc(title)}"` : ""}>
      <span class="sx-tl">${esc(label)}</span>${p.hasPrev ? statsTrend(cur, prev, { good, pts, title: `In ${before}: ${prev == null ? "no data" : fmt(prev)}` }) || "<span></span>" : "<span></span>"}
      <b class="sx-tv">${value}</b>${statsSpark(p.series.map(get), p.hasPrev)}
      <span class="sx-ts">${sub}</span></div>`;
  const linked = [...new Set(p.tasks.map((t) => t.environment).filter(Boolean))];
  const notes = [
    ...statsUi.data.warnings.map((w) => `${ic("alert")}<span>${esc(w)}</span>`),
    linked.length
      ? `${ic("info")}<span>Agents on ${esc(linked.join(", "))} are not counted: T3 Code gives their token numbers only on that machine. The numbers here are the coordinator threads on this computer.</span>`
      : "",
    p.total.noPrice ? `${ic("info")}<span>${p.total.noPrice} step${p.total.noPrice === 1 ? " has a model" : "s have models"} with no price in T3 Code's list: no cost for ${p.total.noPrice === 1 ? "it" : "them"}.</span>` : "",
  ].filter(Boolean);

  const html = `
    <div class="sx-head">
      <div class="sx-title"><span class="sx-note">${statsUi.loading ? `${spinner()} Reading…` : `${fmtInt(statsUi.data.tasks.length)} tasks · read ${esc(new Date(statsUi.data.generatedAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }))}`}</span><button class="btn ghost-muted icon-xs" data-sx-reload title="Read the numbers again" aria-label="Read the numbers again" ${statsUi.loading ? "disabled" : ""}>${ic("refresh")}</button></div>
      <div class="sx-tools"><button class="btn outline sm" data-opt-period title="Find why the runs of this period used so many tokens">${ic("zap")}Optimize runs</button>${seg("days", String(statsUi.days), [["7", "7 days"], ["30", "30 days"], ["90", "90 days"]])}</div>
    </div>
    ${notes.length ? `<div class="sx-notes">${notes.map((n) => `<div>${n}</div>`).join("")}</div>` : ""}
    <div class="sx-tiles">
      ${tile({ label: "Tickets done", value: fmtInt(p.done), sub: p.hasPrev ? `${fmtInt(p.prev.done)} in ${before}` : doneSub, get: (w) => w.done, cur: p.done, prev: p.prev.done, fmt: fmtInt, good: "up" })}
      ${tile({ label: "Merge requests", value: fmtInt(p.mrs), sub: `${fmtInt(p.merged)} merged`, get: (w) => w.mrs, cur: p.mrs, prev: p.prev.mrs, fmt: fmtInt, good: "up" })}
      ${tile({ label: "Tokens", value: fmtCompact(p.total.tokens), sub: `${fmtCompact(p.total.output)} output · ${fmtPct(share)} cache reads`, title: `${fmtInt(p.total.tokens)} tokens: ${fmtInt(p.total.input)} input, ${fmtInt(p.total.cacheWrite)} cache writes, ${fmtInt(p.total.cacheRead)} cache reads, ${fmtInt(p.total.output)} output`, get: (w) => w.total.tokens, cur: p.total.tokens, prev: p.prev.total.tokens, fmt: fmtCompact })}
      ${tile({ label: "Estimated cost", value: fmtCost(p.total.cost), sub: p.done ? `${fmtCost(perDone)} per ticket done${p.hasPrev && perDonePrev ? `, was ${fmtCost(perDonePrev)}` : ""}` : "No ticket done", get: (w) => w.total.cost, cur: p.total.cost, prev: p.prev.total.cost, fmt: fmtCost })}
      ${
        qaAny || p.qaTasks
          ? tile({ label: "QA first pass", value: p.firstPass == null ? "–" : fmtPct(p.firstPass), sub: p.qaTasks ? `${p.avgRounds.toFixed(1)} rounds on average` : "No QA in this period", get: (w) => w.firstPass, cur: p.firstPass, prev: p.prev.firstPass, fmt: fmtPct, good: "up", pts: true })
          : tile({ label: "Tickets started", value: fmtInt(p.started), sub: p.hasPrev ? `${fmtInt(p.prev.started)} in ${before}` : "An agent started on them", get: (w) => w.started, cur: p.started, prev: p.prev.started, fmt: fmtInt, good: "up" })
      }
      ${tile({ label: "Agent time", value: fmtMinutes(p.total.minutes), sub: `${fmtInt(p.total.turns)} agent turns`, get: (w) => w.total.minutes, cur: p.total.minutes, prev: p.prev.total.minutes, fmt: fmtMinutes })}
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
      <section class="sx-card"><div class="sx-card-h"><h3>By model</h3></div>${statsRanked(p, (s) => s.model || "Unknown model")}</section>
      <section class="sx-card"><div class="sx-card-h"><h3>By step</h3></div>${statsRanked(p, (s) => stepName(s))}</section>
    </div>
    <section class="sx-about">
      <h3>${ic("info")}Where the numbers come from</h3>
      <ul>
        <li><b>Tasks</b>: the runs, the runs that you forgot or started again (Prompt Factory keeps a copy), and the lane actions. Done: QA passed, you marked it done, or the agent finished on a board with no QA step.</li>
        <li><b>Tokens</b>: each agent turn of each T3 Code thread whose title starts with the ticket key. T3 Code adds up the tokens of all the requests of a turn; they are the same numbers as the agent's own log.</li>
        <li><b>Estimated cost</b> uses T3 Code's price list. A subscription plan does not pay these prices.</li>
        <li><b>Not counted</b>: agents on a linked machine (only their coordinator threads on this computer are here), and agent work outside Prompt Factory.</li>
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

/**
 * A sparkline: the period before (dim, dashed) and this period (accent), on one scale. Gaps where a window has no value.
 * With no data before this period, only this period shows.
 */
function statsSpark(values, withPrev = true) {
  if (!withPrev) values = values.slice(values.length / 2 - 1);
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
  const half = withPrev ? values.length / 2 : 1;
  const cur = line(half - 1, values.length - 1);
  const area = values.slice(half - 1).every((v) => v != null) ? `${cur}L${w} ${h}L${x(half - 1).toFixed(1)} ${h}Z` : "";
  return `<svg class="sx-spark" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" aria-hidden="true">
    ${withPrev ? `<line class="sx-spark-mid" x1="${x(half - 1)}" x2="${x(half - 1)}" y1="0" y2="${h}"/>` : ""}
    ${area ? `<path class="sx-spark-area" d="${area}"/>` : ""}
    ${withPrev ? `<path class="sx-spark-prev" d="${line(0, half - 1)}"/>` : ""}
    <path class="sx-spark-cur" d="${cur}"/></svg>`;
}

/** A bar chart with one series. Each bar has a hit target the full height of the plot. */
function statsChart(buckets, fmt, size) {
  if (!buckets.some((b) => b.value)) return `<div class="sx-empty">No agent work in this period.</div>`;
  const max = niceMax(Math.max(0, ...buckets.map((b) => b.value)));
  const every = Math.max(1, Math.ceil(buckets.length / (size === "big" ? 8 : 4)));
  // A small maximum can round the middle label to the same text as a neighbour: then it shows no text.
  const labels = [fmt(max), fmt(max * 0.5), "0"];
  const grid = [1, 0.5, 0]
    .map((f, i) => `<div class="sx-gl" style="--y:${(1 - f) * 100}%"><span>${i === 1 && (labels[1] === labels[0] || labels[1] === fmt(0)) ? "" : labels[i]}</span></div>`)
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
    .sort((a, b) => (statsUi.measure === "cost" ? b.sum.cost - a.sum.cost : b.sum.tokens - a.sum.tokens) || ms(b.t.started) - ms(a.t.started));
  const top = Math.max(1e-9, ...rows.map((r) => (statsUi.measure === "cost" ? r.sum.cost : r.sum.tokens)));
  if (!rows.length) return `<div class="sx-empty">No agent work in this period.</div>`;
  const stepText = (steps) => {
    const kinds = new Map();
    for (const s of steps) {
      const n = s.kind === "action" ? s.name || "Lane action" : STEP_NAMES[s.kind];
      kinds.set(n, (kinds.get(n) || new Set()).add(s.threadId));
    }
    return [...kinds.entries()].map(([n, ids]) => (ids.size > 1 ? `${n} ×${ids.size}` : n)).join(" · ") || "No agent";
  };
  const body = rows
    .map(({ t, sum }) => {
      const st = TASK_STATES[t.state] || TASK_STATES.work;
      const id = taskId(t);
      const open = statsUi.open.has(id);
      const v = statsUi.measure === "cost" ? sum.cost : sum.tokens;
      const mr = t.mr
        ? `<span class="sx-mr ${t.mr.state}">${ic("gitMerge")}!${t.mr.iid}<span>${t.mr.state === "merged" ? "Merged" : t.mr.state === "closed" ? "Closed" : t.mr.state === "draft" ? "Draft" : "Open"}</span></span>`
        : `<span class="sx-dim">No MR</span>`;
      const remote = t.environment
        ? `<span class="sx-unk" title="The agents worked on ${esc(t.environment)}: only the coordinator threads on this computer are counted">${ic("server")}</span>`
        : sum.unknown
          ? `<span class="sx-unk" title="${sum.unknown} turn${sum.unknown === 1 ? " has" : "s have"} no token numbers in T3 Code">${ic("alert")}</span>`
          : "";
      return `<tr class="sx-row ${open ? "open" : ""}" data-task="${esc(id)}" tabindex="0" aria-expanded="${open}">
        <td><div class="sx-task"><span class="sx-chev">${ic("chevronRight")}</span><span class="sx-k">${esc(t.key)}</span><span class="sx-sum">${esc(t.summary)}</span></div></td>
        <td><span class="sx-state tone-${st.tone}">${ic(st.icon)}${st.label}</span></td>
        <td>${mr}</td>
        <td class="sx-steps">${esc(stepText(t.steps))}</td>
        <td class="num">${fmtMinutes(sum.minutes)}</td>
        <td class="num sx-amt"><span class="sx-inl" style="--f:${(v / top).toFixed(4)}"></span><span>${remote}${statsUi.measure === "cost" ? fmtCost(sum.cost) : fmtCompact(sum.tokens)}</span></td>
      </tr>${open ? `<tr class="sx-detail"><td colspan="6">${statsSteps(t)}</td></tr>` : ""}`;
    })
    .join("");
  return `<div class="sx-tablewrap"><table class="sx-table">
    <thead><tr><th>Task</th><th>State</th><th>Merge request</th><th>Agent steps</th><th class="num">Agent time</th><th class="num">${statsUi.measure === "cost" ? "Est. cost" : "Tokens"}</th></tr></thead>
    <tbody>${body}</tbody></table></div>`;
}

/** The agent steps of one task: one row per turn, with each kind of token. */
function statsSteps(t) {
  const rows = t.steps
    .map((s) => {
      // The remote note above says that these rows are coordinators.
      const name = `${stepName(s, true, !t.environment)}${s.turn > 1 ? ` · turn ${s.turn}` : ""}`;
      const link = s.link ? `<button class="btn ghost-muted icon-xs sx-open-thread" data-url="${esc(s.link)}" title="Open the thread in T3 Code" aria-label="Open the thread in T3 Code">${ic("external")}</button>` : "";
      const when = new Date(s.started).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
      const agent = `<span title="${esc(s.harness || "")}">${esc(s.model || "–")}</span>`;
      if (!s.counted)
        return `<tr><td>${esc(name)}${link}</td><td>${agent}</td><td>${esc(when)}</td><td colspan="5" class="sx-dim">T3 Code has no token numbers for this turn.</td><td class="num">${fmtMinutes(s.minutes)}</td></tr>`;
      return `<tr><td>${esc(name)}${link}</td><td>${agent}</td><td>${esc(when)}</td><td class="num">${fmtCompact(s.input)}</td><td class="num">${fmtCompact(s.cacheWrite)}</td><td class="num">${fmtCompact(s.cacheRead)}</td><td class="num">${fmtCompact(s.output)}</td><td class="num">${statsUi.data.rates[s.model] ? fmtCost(costOf(s)) : "–"}</td><td class="num">${fmtMinutes(s.minutes)}</td></tr>`;
    })
    .join("");
  const sum = sumSteps(t.steps);
  const remote = t.environment
    ? `<div class="sx-sub-note">${ic("server")}The developer and QA agents worked on ${esc(t.environment)}. Their tokens are on that machine; these rows are the coordinator threads on this computer that drove them.</div>`
    : "";
  const empty = t.steps.length ? "" : `<div class="sx-sub-note">${ic("info")}No T3 thread of this task is on this computer.</div>`;
  return `<div class="sx-sub">${remote}${empty}${
    t.steps.length
      ? `<table>
    <thead><tr><th>Step</th><th>Model</th><th>Started</th><th class="num">Input</th><th class="num">Cache writes</th><th class="num">Cache reads</th><th class="num">Output</th><th class="num">Est. cost</th><th class="num">Time</th></tr></thead>
    <tbody>${rows}</tbody>
    <tfoot><tr><td colspan="3">Total</td><td class="num">${fmtCompact(sum.input)}</td><td class="num">${fmtCompact(sum.cacheWrite)}</td><td class="num">${fmtCompact(sum.cacheRead)}</td><td class="num">${fmtCompact(sum.output)}</td><td class="num">${fmtCost(sum.cost)}</td><td class="num">${fmtMinutes(sum.minutes)}</td></tr></tfoot>
  </table>`
      : ""
  }
  <div class="sx-sub-acts"><button class="btn ghost xs" data-opt-task="${esc(taskId(t))}" ${t.steps.length ? "" : "disabled"}>${ic("zap")}Optimize this run</button><button class="btn ghost-muted xs" data-sx-open="${esc(t.key)}">${ic("ticket")}Open the ticket</button>${t.mr?.url ? `<button class="btn ghost-muted xs" data-url="${esc(t.mr.url)}">${ic("gitMerge")}Open the merge request</button>` : ""}</div></div>`;
}

/** A ranked list with one bar per group: models or steps. */
function statsRanked(p, keyOf) {
  const groups = new Map();
  for (const s of p.steps) {
    if (!s.counted) continue;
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
  if (e.target.closest("[data-sx-reload]")) return loadStats();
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
      return openTicket(key);
    }
    return toast?.("The ticket is not on the board", `${key} is not in the board's Jira query now.`, "");
  }
  if (e.target.closest("button, a")) return;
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
  const other = statsUi.measure === "cost" ? `${fmtCompact(b.sum?.tokens || 0)} tokens` : `${fmtCost(b.sum?.cost || 0)} estimated`;
  const detail = b.value > 0 ? `<span>${other} · ${fmtInt(b.sum.turns)} turns</span><span>${fmtCompact(b.sum.output)} output · ${fmtCompact(b.sum.cacheRead)} cache reads</span>` : "";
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
