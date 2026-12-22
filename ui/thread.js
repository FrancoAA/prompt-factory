"use strict";
// The Thread tab of the ticket panel.

/** Reads the thread (T3 Code's newest steps) and draws the tab again. */
async function loadThread(key, th) {
  const c = (ui.threadData[th.id] ||= {});
  if (c.loading) return;
  c.loading = true;
  try {
    c.data = await invoke("thread_view", { key, thread: th.id });
    c.error = "";
  } catch (e) {
    c.error = String(e);
  }
  c.loading = false;
  c.at = Date.now();
  if (ui.drawerKey === key && ui.drawerTab === "thread") renderDrawer();
}
// While the tab shows: every 3 s when the agent works, else every 20 s.
setInterval(() => {
  if (!ui.drawerKey || ui.drawerTab !== "thread" || document.hidden) return;
  const t = ticket(ui.drawerKey);
  const th = laneThread(t);
  if (!th) return;
  const c = ui.threadData[th.id];
  const age = Date.now() - (c?.at || 0);
  if (age > (th.state === "running" || c?.data?.busy ? 2500 : 20000)) loadThread(t.key, th);
}, 1000);

/** The Thread tab: the messages, each tool step as one line, and what the agent does now. */
function threadTab(t) {
  const th = laneThread(t);
  if (!th) return "";
  const c = (ui.threadData[th.id] ||= {});
  // A new state on the board (it works, it asks, it stopped): read again now.
  if (c.seen !== th.state) {
    c.seen = th.state;
    if (!c.loading) setTimeout(() => loadThread(t.key, th));
  }
  // A step's Stop is here: the status card shows the run's state when the card has a run.
  const stop = th.state === "running" && th.kind === "step" ? `<button class="btn danger-outline xs" data-thread-stop>${ic("stop")}Stop</button>` : "";
  const head = `<div class="thr-bar"><span class="thr-who">${threadIcon(th)}<b>${esc(th.label)}</b>${th.where ? `<span>· ${esc(th.where)}</span>` : ""}</span><span class="spacer"></span>${stop}${
    th.link ? `<button class="btn ghost xs" data-url="${esc(th.link)}">${ic("external")}Open in T3 Code</button>` : ""
  }</div>`;
  const d = c.data;
  if (!d)
    return head + (c.error ? `<div class="empty-note">Could not read the thread: ${esc(c.error)}</div>` : `<div class="empty-note thr-loading">${spinner()}Reading the thread…</div>`);
  const parts = [];
  if (d.earlier) parts.push(`<p class="thr-earlier">Earlier steps are in T3 Code.</p>`);
  let tools = [];
  const flush = () => {
    if (tools.length) parts.push(`<div class="m-tools">${tools.join("")}</div>`);
    tools = [];
  };
  for (const it of d.items) {
    if (it.kind === "tool") {
      tools.push(
        `<div class="m-tool ${it.failed ? "failed" : ""}">${ic(it.icon || "zap")}<span class="v">${esc(it.verb)}</span>${it.text ? `<code title="${esc(it.text)}">${esc(it.text)}</code>` : ""}${
          it.failed ? `<span class="r">Failed</span>` : ""
        }</div>`
      );
      continue;
    }
    flush();
    const more = it.cut ? `<p class="m-cut">The message continues in T3 Code.</p>` : "";
    if (it.kind === "agent") parts.push(`<div class="m-agent md">${mdHtml(it.text)}${more}</div>`);
    else if (it.text.length > 400 || it.text.split("\n").length > 6)
      parts.push(
        `<details class="m-long" data-item="${esc(it.id)}" ${ui.threadOpen.has(it.id) ? "open" : ""}><summary>${ic("file")}<span>${esc(clip(it.text.split("\n").find((x) => x.trim()) || "", 100))}</span>${ic("chevronDown")}</summary><div class="md">${mdHtml(it.text)}${more}</div></details>`
      );
    else parts.push(`<div class="m-sent">${esc(it.text)}${more}</div>`);
  }
  flush();
  if (d.approval) parts.push(`<div class="m-live tone-wait">${ic("alert")}Waiting for approval in T3 Code</div>`);
  else if (d.busy) parts.push(`<div class="m-live">${spinner()}Working${d.started ? `<span class="t">${ago(d.started)}</span>` : ""}</div>`);
  if (!parts.length) parts.push(`<div class="empty-note">No messages yet.</div>`);
  return head + `<div class="thr">${parts.join("")}</div>`;
}
$("#drawer-body").addEventListener("click", (e) => {
  const b = e.target.closest("[data-thread-stop]");
  if (b && ui.drawerKey) stopAgent(ui.drawerKey, laneThread(ticket(ui.drawerKey)), b);
});
$("#drawer-body").addEventListener(
  "toggle",
  (e) => {
    const d = e.target.closest?.("details[data-item]");
    if (d) d.open ? ui.threadOpen.add(d.dataset.item) : ui.threadOpen.delete(d.dataset.item);
  },
  true
);

/** The options of an agent's question: lines like "A) …", "**B:** …". Two or more, from A. */
function answerOptions(q) {
  const out = [];
  for (const line of String(q || "").split("\n")) {
    const m = line.match(/^\s*(?:[-*]\s*)?(?:\*\*)?([A-F])\b(?:\s*\((?:recommended|default)\))?(?:\*\*)?\s*[).:\]\u2013\u2014-]\s*(?:\*\*)?\s*(\S.*)$/i);
    if (m && /[A-F]/.test(m[1]) && !out.some((o) => o.id === m[1])) out.push({ id: m[1], text: m[2].replace(/\*\*/g, "").trim() });
  }
  return out.length >= 2 && out[0].id === "A" ? out : [];
}

/** The lane steps and custom actions that ran for the ticket, newest first. */
function actionRunsHtml(t) {
  const list = (snap.actionRuns || []).filter((x) => x.key === t.key).slice(-8).reverse();
  if (!list.length) return "";
  const rows = list.map((x) => {
    const [cls, icon, label] = ACTION_STATE[x.state] || ACTION_STATE.failed;
    const why = [x.lane ? `Entered ${x.lane}` : "Run by hand", x.outcome ? `Outcome: ${x.outcome}` : ""].filter(Boolean).join(" · ");
    const long = x.detail.length > 420 || x.detail.split("\n").length > 6;
    const detail = x.detail
      ? `${
          x.kind === "shell" || x.kind === "webhook"
            ? `<div class="quote mono ${long ? "clamp" : ""}">${esc(x.detail)}</div>`
            : `<div class="quote md ${long ? "clamp" : ""}">${mdHtml(x.detail)}</div>`
        }${long ? `<button class="more-btn" data-more aria-expanded="false">Show more</button>` : ""}`
      : "";
    const link = x.link ? `<div><button class="btn ghost xs" data-url="${esc(x.link)}">${ic("thread")}Open the agent thread${ic("external")}</button></div>` : "";
    return `<div class="ev"><div class="ic ${cls}">${ic(icon, x.state === "running" ? "spin" : "")}</div><div class="ev-body"><div class="what"><span>${esc(x.name)}</span><span class="when">${clock(x.started)}</span></div>
      <div class="when">${esc(why)} · ${esc(label)}</div>${detail}${x.kind === "stage" && x.state !== "waits" ? resultHtml(x, new Set((x.effects || []).map((er) => fxOf(x, er)?.list).filter(Boolean))) + effectsHtml(t, x) : ""}${link}</div></div>`;
  });
  return `<div class="act-runs"><h4 class="sec-h">${ic("zap")}Stages and lane actions</h4><div class="tl">${rows.join("")}</div></div>`;
}

function agentTab(t, r) {
  const acts = actionRunsHtml(t);
  // The run is on another board: this board can not start a second one.
  const other = !r && runAny(t.key);
  if (other) {
    const b = boardById(other.board);
    return `<div class="empty-note other-board">${ic("kanban")}<div>An agent run for ${esc(t.key)} is on the <b>${esc(b?.name || "other")}</b> board: ${esc(runLine(other))}.
      <div><button type="button" class="btn outline xs" data-open-run="${esc(t.key)}" data-board="${esc(other.board)}">Open it there</button></div></div></div>${acts}`;
  }
  if (!r) {
    return `<div class="empty-note">The agent's steps show here after it starts.${
      t.column === lanes()[0]?.id && lane(agentLaneOf(curBoard())) ? ` You can also drag the card to ${esc(lane(agentLaneOf(curBoard())).name)}, or press S on the card.` : ""
    }</div>${acts}`;
  }
  const last = r.events.length - 1;
  // The state card shows the open question and the last error: no second copy here.
  const quiet = (e, i) => i === last && ((e.kind === "question" && r.phase === "needsInput") || (e.kind === "error" && r.phase === "failed"));
  const parts = [];
  for (let i = 0; i < r.events.length; ) {
    const e = r.events[i];
    if (e.kind === "jira") {
      // Jira steps in a row fold into one quiet line.
      let j = i;
      while (j < r.events.length && r.events[j].kind === "jira") j++;
      const run_ = r.events.slice(i, j);
      parts.push(
        run_.length > 1
          ? `<details class="ev-fold"><summary class="ev minor"><div class="ic">${ic("refresh")}</div><div><div class="what"><span>${run_.length} Jira updates</span><span class="when">${clock(run_[run_.length - 1].at)}</span></div></div></summary>${run_
              .map((x) => evHtml(x, false))
              .join("")}</details>`
          : evHtml(e, false)
      );
      i = j;
      continue;
    }
    // The state card lists the open findings: keep only the QA summary here.
    const listed = i === last && e.kind === "fail" && r.phase === "needsYou" && (r.findings || []).length;
    parts.push(evHtml(listed ? { ...e, items: [] } : e, quiet(e, i)));
    i++;
  }
  const live = isBusy(r)
    ? `<div class="ev"><div class="ic ${r.phase === "qa" ? "qa" : "run"}">${ic("loader", "spin")}</div><div><div class="what"><span>${esc(runLine(r))}</span><span class="when">${ago(r.phaseSince)}</span></div><div class="when">${esc(
        [r.projectTitle || "Finding the repository", r.implThread?.branch || r.branch].filter(Boolean).join(" · ")
      )}</div></div></div>`
    : "";
  return `<div class="tl">${parts.join("")}${live}</div>${acts}`;
}

function ticketTab(t, r) {
  const badges = (list) => list.map((l) => `<span class="badge">${esc(l)}</span>`).join(" ");
  const copyBtn = (text, what) => `<button class="btn ghost-muted xs icon-xs" data-copy="${esc(text)}" data-copy-what="${what}" aria-label="${what.replace(" copied", "")}: copy">${ic("copy")}</button>`;
  const branch = r ? r.implThread?.branch || r.branch : "";
  return `<dl class="kv">
      <dt>${t.local ? "Lane" : "Status"}</dt><dd>${esc(t.status)}</dd>
      ${isMrCard(t) ? "" : `<dt>Priority</dt><dd>${esc(t.priority || "—")}</dd>`}
      <dt>Project</dt><dd>${isMrCard(t) ? `${esc(t.projectName)} <span class="aside">· ${t.source ? "from a GitLab source" : "you added it"}</span>` : t.local ? 'Local task <span class="aside">· only in Prompt Factory</span>' : esc(t.projectName || t.projectKey)}</dd>
      ${(t.components || []).length ? `<dt>Components</dt><dd>${badges(t.components)}</dd>` : ""}
      ${t.labels.length ? `<dt>Labels</dt><dd>${badges(t.labels)}</dd>` : ""}
      ${isMrCard(t) ? `<dt>Author</dt><dd>${esc(t.reporter || "—")}</dd>` : t.local ? "" : `<dt>Reporter</dt><dd>${t.reporter ? esc(t.reporter) : '<span class="aside">None</span>'}</dd>`}
      ${t.created ? `<dt>Created</dt><dd><time datetime="${esc(t.created)}">${day(t.created)}</time> <span class="aside">· ${since(t.created)}</span></dd>` : ""}
      <dt>Updated</dt><dd><time datetime="${esc(t.updated)}">${day(t.updated)}</time></dd>
      ${
        r
          ? `<dt>Repository</dt><dd>${
              r.projectRoot
                ? `<span class="with-copy">${esc(r.projectTitle)}${copyBtn(r.projectRoot, "Path copied")}</span><span class="sub mono" title="${esc(r.projectRoot)}">${esc(r.projectRoot)}</span>`
                : "The agent is finding it"
            }</dd>${branch ? `<dt>Branch</dt><dd class="mono with-copy">${esc(branch)}${copyBtn(branch, "Branch copied")}</dd>` : ""}${
              r.mr ? `<dt>Merge request</dt><dd><a href="#" class="link" data-url="${esc(r.mr.webUrl)}">!${r.mr.iid}</a> · ${esc(mrLine(r.mr).replace(/^!\d+ · /, ""))}</dd>` : ""
            }`
          : ""
      }
    </dl>
    ${descHtml(t)}
    ${attachmentsHtml(ui.details[t.key])}`;
}
