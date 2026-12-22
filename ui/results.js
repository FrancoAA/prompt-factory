"use strict";
// Stage results and stage effects in the ticket panel.

/** The card's stage runs on its board, oldest first. */
const stageRuns = (t) => (snap?.actionRuns || []).filter((x) => x.kind === "stage" && x.key === t.key && (!x.board || x.board === t.board));
/** The card's newest stage run, when it runs, waits, failed, or has a send
 * that did not end (a finished result whose send failed): what the card shows. */
function stageNow(t) {
  const list = stageRuns(t);
  const x = list[list.length - 1];
  return x && !x.cleared && (x.state !== "ok" || fxOpen(x).length) ? x : null;
}
/** The card's newest stage run when it finished and sent items: the panel
 * keeps it, with the links, until the user clicks Done. */
function stageSent(t) {
  const list = stageRuns(t);
  const x = list[list.length - 1];
  return x && !x.cleared && x.state === "ok" && (x.effects || []).some((er) => er.sent?.length) ? x : null;
}
/** Stage states that need the user: a result that waits, a question, a failure. */
const STAGE_NEEDS = new Set(["waits", "input", "failed", "stopped"]);
/** A stage run that needs the user: one of those states, or a send that failed. */
const stageNeeds = (x) => !!x && !x.cleared && (STAGE_NEEDS.has(x.state) || (x.effects || []).some((er) => er.state === "failed"));
/** The short line of a stage run that needs the user. */
const stageNeedLine = (x) =>
  x.state === "failed" ? `${x.name} failed` : x.state === "stopped" ? `${x.name} stopped` : x.state === "input" ? `${x.name} asks you` : fxNeedLine(x) || (x.outcome ? `${x.name}: ${x.outcome}` : x.name);
/** The stage of a stage run, from its board. */
const stageOf = (x) => (boardById(x.board)?.stages || curBoard().stages || []).find((s) => `stage:${s.id}` === x.action) || null;
/** A field value as text. */
function fieldText(v) {
  if (v == null || v === "") return "—";
  if (typeof v === "boolean") return v ? "Yes" : "No";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}
/** "summary", "file_path" → "File path". */
const fieldLabel = (n) => (n.charAt(0).toUpperCase() + n.slice(1)).replace(/_/g, " ");
/**
 * A stage's result fields: single values as a list of names and values, and
 * each list as numbered items. In an item, the longest text is the main line
 * and the other values go under it.
 */
/** One item of a result list: short values as badges, the main text, the other values under it. */
function itemHtml(it) {
  if (it == null || typeof it !== "object") return `<span class="sr-main">${esc(fieldText(it))}</span>`;
  const entries = Object.entries(it);
  const MAIN = ["text", "description", "problem", "message", "finding", "body", "comment", "title", "summary"];
  const texts = entries.filter(([, y]) => typeof y === "string");
  const main = MAIN.map((n) => texts.find(([k]) => k === n)).find(Boolean) || texts.sort((a, b) => b[1].length - a[1].length)[0];
  const rest = entries.filter((e) => e !== main);
  // A short choice-like value (one word, for example a severity) shows as a badge.
  const badges = rest.filter(([, y]) => typeof y === "string" && y.length <= 14 && /^[^\s/.:]+$/.test(y));
  const meta = rest.filter((e) => !badges.includes(e));
  return `${badges.map(([k, y]) => `<span class="badge outline sr-badge" title="${esc(fieldLabel(k))}">${esc(y)}</span>`).join("")}<span class="sr-main">${esc(main ? main[1] : "")}</span>${
    meta.length ? `<span class="sr-meta">${meta.map(([k, y]) => `<span><b>${esc(fieldLabel(k))}</b> <span class="mono">${esc(fieldText(y))}</span></span>`).join("")}</span>` : ""
  }`;
}
/** A stage result's fields. `skip`: list fields that an effect shows (with check boxes). */
function resultHtml(x, skip = new Set()) {
  const res = x.result && typeof x.result === "object" ? x.result : {};
  const defs = stageOf(x)?.fields?.length ? stageOf(x).fields : Object.keys(res).map((name) => ({ name, kind: Array.isArray(res[name]) ? "list" : "text" }));
  const single = [];
  const lists = [];
  for (const d of defs) {
    const v = res[d.name];
    if (v === undefined || skip.has(d.name)) continue;
    if (Array.isArray(v)) {
      const items = v.map((it) => `<li>${itemHtml(it)}</li>`);
      lists.push(`<div class="sr-list"><div class="sr-h">${esc(fieldLabel(d.name))} · ${v.length}</div>${v.length ? `<ol class="sr-items">${items.join("")}</ol>` : `<p class="help">None.</p>`}</div>`);
    } else single.push(`<dt>${esc(fieldLabel(d.name))}</dt><dd>${esc(fieldText(v))}</dd>`);
  }
  if (!single.length && !lists.length) return "";
  return `<div class="stage-res">${single.length ? `<dl class="kv sr-kv">${single.join("")}</dl>` : ""}${lists.join("")}</div>`;
}
// ------------------------------------------------------------ stage effects

/** The stage effect of an effect run. */
const fxOf = (x, er) => (stageOf(x)?.effects || []).find((e) => e.id === er.effect) || null;
/** The items of the effect's list in the result. */
const fxItems = (x, e) => (Array.isArray(x.result?.[e.list]) ? x.result[e.list] : []);
/** The effects of a result that wait for the user: asks, or failed. */
const fxOpen = (x) => (x.effects || []).filter((er) => er.state === "asks" || er.state === "failed" || er.state === "sending");
/** "2 comments", "1 bug". */
function fxNoun(e, n) {
  const w = e.kind === "jiraIssues" ? (e.issueType || "Bug").toLowerCase() : "comment";
  return `${n} ${w}${n === 1 ? "" : "s"}`;
}
/** The card's merge request as "!482", for the button. */
function fxMrRef(t) {
  const m = ticketMr(t.key);
  return m ? `!${m.iid}` : isMrCard(t) ? mrRef(t).iid : "the merge request";
}
/** The items the user chose: not sent yet, and not unticked. */
function fxChosen(x, e, er) {
  const off = ui.fxOff[`${x.id}:${er.effect}`] || new Set();
  return fxItems(x, e)
    .map((_, i) => i)
    .filter((i) => !off.has(i) && !(er.sent || []).some((s) => s.item === i));
}
/** The short line of a result that waits for its effects: "3 findings to post". */
function fxNeedLine(x) {
  const er = fxOpen(x)[0];
  const e = er && fxOf(x, er);
  if (!e) return "";
  const n = fxItems(x, e).length - (er.sent || []).length;
  return e.kind === "jiraIssues" ? `${fxNoun(e, n)} to create` : `${n} ${fieldLabel(e.list).toLowerCase()} to post`;
}
/** A Jira effect with no project of its own needs a Jira ticket: it uses the ticket's project. */
const fxNoProject = (t, e) => e.kind === "jiraIssues" && !e.project && (t.local || isMrCard(t));
/** The send button of an effect that waits. */
function fxAction(t, x, er) {
  const e = fxOf(x, er);
  if (!e || er.state === "sending") return null;
  const n = fxChosen(x, e, er).length;
  const label = e.kind === "jiraIssues" ? `Create ${n} Jira ${fxNoun(e, n).replace(/^\d+ /, "")}` : `Post ${fxNoun(e, n)} to ${fxMrRef(t)}`;
  return { act: `fx-send:${x.id}:${er.effect}`, label, icon: e.kind === "jiraIssues" ? "plus" : "send", disabled: !n || fxNoProject(t, e) };
}
/** What the effects of a result did, or the items to choose. */
function effectsHtml(t, x) {
  return (x.effects || [])
    .map((er) => {
      const e = fxOf(x, er);
      if (!e) return "";
      const items = fxItems(x, e);
      const sentAt = (i) => (er.sent || []).find((s) => s.item === i);
      const off = ui.fxOff[`${x.id}:${er.effect}`] || new Set();
      const open = er.state === "asks" || er.state === "failed" || er.state === "sending";
      const where =
        e.kind === "jiraIssues"
          ? fxNoProject(t, e)
            ? `Not a Jira ticket. Set the project of the effect in Settings → Stages.`
            : `Each item becomes a Jira ${esc(e.issueType || "Bug")} in ${e.project ? `project <b>${esc(e.project)}</b>` : `the ${esc(t.projectKey || "card's")} project`}${t.local || isMrCard(t) ? "" : `, linked to ${esc(t.key)}`}.`
          : `Each item becomes a comment on ${esc(fxMrRef(t))}, posted as you.`;
      const rows = items
        .map((it, i) => {
          const s = sentAt(i);
          // Sent: a check. Waits: a check box. Closed and not sent: a dash.
          const box = s
            ? `<span class="fx-mark sent" title="Sent">${ic("check")}</span>`
            : open
              ? `<input type="checkbox" data-fx-item="${i}" data-fx="${esc(x.id)}:${esc(er.effect)}" ${off.has(i) ? "" : "checked"} ${er.state === "sending" ? "disabled" : ""} aria-label="Send item ${i + 1}">`
              : `<span class="fx-mark" title="Not sent">–</span>`;
          const link = s ? `<button class="btn ghost xs fx-link" data-url="${esc(s.link)}">${esc(s.label)}${ic("external")}</button>` : "";
          return `<li class="${s ? "sent" : open ? "" : "unsent"}">${box}<div class="fx-body">${itemHtml(it)}${link}</div></li>`;
        })
        .join("");
      const head =
        er.state === "done"
          ? `${ic("checkCircle")}${e.kind === "jiraIssues" ? `Created ${fxNoun(e, (er.sent || []).length)}` : `Posted ${fxNoun(e, (er.sent || []).length)} to ${esc(fxMrRef(t))}`}`
          : er.state === "skipped"
            ? `${ic("x")}Not sent`
            : er.state === "sending"
              ? `${spinner()}${e.kind === "jiraIssues" ? "Creating the issues…" : "Posting the comments…"}`
              : `${ic(e.kind === "jiraIssues" ? "bug" : "message")}${esc(fieldLabel(e.list))} · choose what goes out`;
      return `<div class="fx ${er.state}"><div class="fx-h">${head}</div>
        <ul class="fx-items">${rows}</ul>
        ${er.error ? errorHtml(er.error) : ""}
        ${open ? `<p class="help fx-ask">${ic("info")}<span>Prompt Factory sends nothing until you click. ${where}</span></p>` : ""}</div>`;
    })
    .join("");
}
/** The stages that ran on the card, as a row of chips: the newest run of each stage. */
function stageBarHtml(t) {
  const seen = new Map();
  for (const x of stageRuns(t)) seen.set(x.action, x);
  if (!seen.size) return "";
  const chip = (x) => {
    const [cls, icon] = ACTION_STATE[x.state] || ACTION_STATE.failed;
    return `<span class="stg-chip ${cls}">${ic(icon, x.state === "running" ? "spin" : "")}${esc(x.name)}${x.outcome ? ` · ${esc(x.outcome)}` : ""}</span>`;
  };
  return `<div class="stage-bar">${[...seen.values()].map(chip).join(`<span class="sep">→</span>`)}</div>`;
}
/** The card's line for its stage: working, waiting for you, stopped, or failed. */
function stageRow(t) {
  const x = stageNow(t);
  if (!x) return "";
  const [tone, icon, l1, l2] =
    x.state === "running"
      ? ["run", spinner(), `${x.name} · ${ago(x.started)}`, WORKSPACES[stageOf(x)?.workspace]?.short || ""]
      : x.state === "waits" || x.state === "ok"
        ? ["wait", ic("help"), x.outcome ? `${x.name}: ${x.outcome}` : x.name, fxNeedLine(x) || "Waiting for you"]
        : x.state === "input"
          ? ["wait", ic("help"), x.name, "Waiting for you"]
          : x.state === "stopped"
            ? ["wait", ic("stop"), x.name, "Stopped"]
            : ["fail", ic("alert"), `${x.name} failed`, clip(x.detail || "", 80)];
  return cardLineHtml(tone, icon, l1, l2);
}
/** The panel's status card for a stage run (see stateCard). */
function stageCard(t, x) {
  const st = stageOf(x);
  const sid = x.action.slice(6);
  const thread = x.link ? [{ url: x.link, label: "Open the thread", icon: "external", kind: "ghost" }] : [];
  const again = st ? [{ act: `run-stage:${sid}`, label: "Run again", icon: "refresh", kind: "outline" }] : [];
  const dismiss = { act: `stage-done:${x.id}`, label: "Dismiss", icon: "x", kind: "ghost" };
  const bar = stageBarHtml(t);
  if (x.state === "running")
    return {
      tone: "run",
      icon: spinner(),
      title: `${x.name}: working`,
      meta: [ago(x.started), (WORKSPACES[st?.workspace]?.short || "").replace(/\.$/, "")].filter(Boolean).join(" · "),
      tip: "The result shows here.",
      html: bar,
      actions: x.thread ? [{ act: `stop-step:${x.id}`, label: "Stop", icon: "stop", kind: "danger-outline", tip: "Stop the agent. Its work stays." }] : thread,
    };
  if (x.state === "stopped")
    return { tone: "wait", icon: `<span class="st">${ic("stop")}</span>`, title: `${x.name}: stopped`, meta: `By you, ${ago(x.finished || x.started)} ago`, html: bar, actions: [...again, ...thread, dismiss] };
  if (x.state === "input")
    return { tone: "wait", icon: `<span class="st">${ic("help")}</span>`, title: `${x.name}: waiting for you`, meta: x.detail || "Answer it in the Thread tab", html: bar, actions: [...thread, dismiss] };
  if (x.state === "failed")
    return { tone: "fail", icon: `<span class="st">${ic("alert")}</span>`, title: `${x.name} failed`, meta: x.detail, html: bar, actions: [...again, ...thread, dismiss] };
  // Lists that an effect sends show once, with their check boxes.
  const fxLists = new Set((x.effects || []).map((er) => fxOf(x, er)?.list).filter(Boolean));
  const sends = fxOpen(x).map((er) => fxAction(t, x, er)).filter(Boolean);
  const finished = x.state === "ok" && !fxOpen(x).length;
  return {
    tone: finished ? "pass" : "wait",
    icon: `<span class="st">${ic(finished ? "checkCircle" : "help")}</span>`,
    title: x.outcome ? `${x.name}: ${x.outcome}` : `${x.name} gave no known outcome`,
    meta: x.detail,
    html: bar + resultHtml(x, fxLists) + effectsHtml(t, x),
    sum: fxNeedLine(x) || clip(x.detail || "", 90),
    // Open while items wait to go, and after a send, so the links to what went out show.
    keepOpen: fxOpen(x).length > 0 || (x.effects || []).some((er) => er.sent?.length),
    actions: [
      ...sends,
      { act: `stage-done:${x.id}`, label: sends.length ? "Done, send nothing" : "Done", icon: "check", kind: sends.length ? "outline" : undefined },
      ...again,
      ...thread,
    ],
  };
}
