"use strict";
// Helpers for text, time, links, toasts, menus and focus.

const $ = (sel, root = document) => root.querySelector(sel);
const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const clip = (s, n) => {
  s = String(s ?? "").replace(/\s+/g, " ").trim();
  return s.length > n ? s.slice(0, n - 1) + "…" : s;
};
/** `<option>` tags for `[value, label]` pairs. The label is HTML. `cur` is the selected value. */
const optionsHtml = (pairs, cur) => pairs.map(([v, l]) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${l}</option>`).join("");
/** An error box with an icon. `title` is bold text before the error. */
const errorHtml = (err, title = "") => `<div class="alert error">${ic("alert")}<div class="alert-body">${title ? `<b>${title}</b>` : ""}${esc(err)}</div></div>`;
/** Shows `err` in the error box `box`, after the bold `title` when there is one. */
function showError(box, err, title = "") {
  if (title) box.innerHTML = `${ic("alert")}<div class="alert-body"><b>${esc(title)}</b>${esc(err)}</div>`;
  else box.textContent = String(err);
  box.classList.remove("hidden");
}
/**
 * Runs `fn` while `btn` shows a spinner and `label`. When `fn` fails, `errBox`
 * shows the error, after the bold `title` when there is one. Then the button
 * comes back as it was.
 */
async function busy(btn, label, errBox, fn, title = "") {
  const old = btn.innerHTML;
  errBox.classList.add("hidden");
  btn.disabled = true;
  btn.innerHTML = `${spinner()}${label}`;
  try {
    await fn();
  } catch (err) {
    showError(errBox, err, title);
  } finally {
    btn.disabled = false;
    btn.innerHTML = old;
  }
}
function ago(ts) {
  if (!ts) return "";
  const s = Math.max(0, (Date.now() - new Date(ts).getTime()) / 1000);
  if (s < 60) return `${Math.floor(s)}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
  return `${Math.floor(s / 86400)}d`;
}
/** Settings → App → Appearance → Timestamp format: the system's, 12-hour or 24-hour. */
function hourOpts() {
  const f = appearance().timestampFormat;
  return { hour: "numeric", minute: "2-digit", ...(f === "12-hour" ? { hour12: true } : f === "24-hour" ? { hourCycle: "h23" } : {}) };
}
function clock(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  const sameDay = d.toDateString() === new Date().toDateString();
  const t = d.toLocaleTimeString([], hourOpts());
  return sameDay ? t : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${t}`;
}
/** A date for a field: the year shows when it is not this year. */
function day(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return "";
  const year = d.getFullYear() !== new Date().getFullYear();
  const date = d.toLocaleDateString([], { month: "short", day: "numeric", ...(year ? { year: "numeric" } : {}) });
  return `${date}, ${d.toLocaleTimeString([], hourOpts())}`;
}
/** How long ago, in words: "today", "3 days ago", "2 months ago", "1 year ago". */
function since(ts) {
  const days = Math.floor((Date.now() - new Date(ts).getTime()) / 86400000);
  if (!(days >= 0)) return "";
  const n = (v, unit) => `${v} ${unit}${v === 1 ? "" : "s"} ago`;
  if (days < 1) return "today";
  if (days < 2) return "yesterday";
  if (days < 30) return n(days, "day");
  if (days < 365) return n(Math.floor(days / 30), "month");
  return n(Math.floor(days / 365), "year");
}
/** The date only: the year shows when it is not this year. */
function date(ts) {
  const d = new Date(ts);
  if (!ts || isNaN(d)) return "";
  return d.toLocaleDateString([], { month: "short", day: "numeric", ...(d.getFullYear() !== new Date().getFullYear() ? { year: "numeric" } : {}) });
}
function initials(name) {
  return String(name || "?").split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join("");
}
function typeClass(t) {
  t = (t || "").toLowerCase();
  if (t === "merge request") return "mr";
  if (t.includes("bug")) return "bug";
  if (t.includes("story")) return "story";
  if (t.includes("epic")) return "epic";
  return "task";
}
const TYPE_ICON = { bug: "bug", story: "bookmark", epic: "zap", task: "task", mr: "gitMerge" };
/** A merge request card (the user picked it, or a GitLab source made it): its key is `group/app!12`. */
const isMrCard = (t) => !!t?.local && String(t.key).includes("!");
/** A key for tight places: `group/app!12` becomes `app!12`. Other keys stay. */
const keyLabel = (key) => (String(key).includes("!") ? String(key).split("/").pop() : key);
/** The short name of an MR card: `!12`, and its project. */
const mrRef = (t) => {
  const i = String(t.key).lastIndexOf("!");
  return { iid: t.key.slice(i), project: t.key.slice(0, i) };
};
function typeIcon(t) {
  const c = typeClass(t);
  return `<span class="type-ic ${c}" title="${esc(t)}">${ic(TYPE_ICON[c])}</span>`;
}
/** Jira priority as an icon: red double chevron, amber chevron, blue chevron, or equal bars. */
function prioIcon(p) {
  if (!p) return "";
  const s = p.toLowerCase();
  const [cls, name] = /highest|critical|blocker|urgent/.test(s)
    ? ["top", "chevronsUp"]
    : /high/.test(s)
      ? ["hi", "chevronUp"]
      : /low/.test(s)
        ? ["lo", "chevronDown"]
        : ["", "equal"];
  return `<span class="prio ${cls}" title="${esc(p)} priority">${ic(name)}</span>`;
}
/** A stable hue for a Jira project tile. */
/** The icons a board can have (Settings → Board). */
const BOARD_ICONS = ["kanban", "gitMerge", "bug", "shield", "ticket", "bot", "zap", "inbox", "list", "box", "terminal", "globe", "server", "eye", "compass"];
function tileColor(key) {
  let h = 0;
  for (const ch of String(key)) h = (h * 31 + ch.charCodeAt(0)) % 360;
  return `oklch(0.72 0.12 ${h})`;
}
const NEEDS_YOU = new Set(["needsInput", "needsYou", "failed", "implDone", "stopped"]);
function harnessLabel(h) {
  if (!h || !h.provider) return "";
  const prov = providerName(h.provider);
  const model = modelName(h.provider, h.model);
  const effort = (h.options || []).find((o) => o.value)?.value;
  return [prov, model, effort ? cap(effort) : ""].filter(Boolean).join(" · ");
}
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);
function providerName(id) {
  const h = (ui.harnesses || []).find((x) => x.id === id);
  return h ? h.name : { claudeAgent: "Claude", codex: "Codex", opencode: "OpenCode", cursor: "Cursor", antigravity: "Antigravity" }[id] || id;
}
function modelName(provider, slug) {
  const h = (ui.harnesses || []).find((x) => x.id === provider);
  const m = h && h.models.find((m) => m.slug === slug);
  return m ? m.name.replace(/^Claude\s+/, "") : slug;
}
async function openUrl(url) {
  if (!url) return;
  if (WEB) {
    // Open the tab now, while the click still allows a new window.
    const w = window.open("", "_blank");
    try {
      const to = await invoke("resolve_link", { url });
      if (w) {
        w.opener = null;
        w.location.href = to;
      } else window.open(to, "_blank", "noopener");
    } catch (e) {
      w?.close();
      toast("Could not open the link", e, "error");
    }
    return;
  }
  try {
    await invoke("open_url", { url });
  } catch (e) {
    toast("Could not open the link", e, "error");
  }
}
/** Replaces an element's HTML only when it changed, so text selection and scroll stay. */
function setHtml(el, html) {
  if (el._html === html) return;
  el._html = html;
  // A redraw must not take a text field away from the user while they type.
  const a = document.activeElement;
  const field = a && el.contains(a) ? a.dataset?.field : null;
  const sel = field ? [a.selectionStart, a.selectionEnd, a.scrollTop] : null;
  el.innerHTML = html;
  if (!field) return;
  const n = el.querySelector(`[data-field="${CSS.escape(field)}"]`);
  if (!n) return;
  n.focus({ preventScroll: true });
  try {
    n.setSelectionRange(sel[0], sel[1]);
  } catch (_) {}
  n.scrollTop = sel[2];
}
const TOAST_ICON = { error: "xCircle", good: "checkCircle", warn: "alert", "": "bot" };
const MAX_TOASTS = 3;
/**
 * A toast. `key`: a ticket that waits for the user. Such a toast stays until
 * a click, and the click opens the ticket (on `tab`).
 */
function toast(title, body = "", kind = "", { key = null, tab = null, action = null } = {}) {
  const el = document.createElement("div");
  el.className = `toast ${kind} ${key ? "sticky" : ""}`;
  el.setAttribute("role", kind === "error" || key ? "alert" : "status");
  el.innerHTML = `<span class="st">${ic(TOAST_ICON[kind] || "bot")}</span><div class="tx"><b>${esc(title)}</b>${
    body ? `<span class="body">${esc(String(body))}</span>` : ""
  }${key ? `<span class="act">Open ${esc(keyLabel(key))} ${ic("arrowRight")}</span>` : ""}${
    action ? `<button class="btn outline xs t-act">${esc(action.label)}</button>` : ""
  }</div><button class="x" aria-label="Close">${ic("x")}</button>`;
  el.onclick = (e) => {
    el.remove();
    if (action && e.target.closest(".t-act")) return action.run();
    if (key && !e.target.closest(".x")) {
      openTicket(key);
      if (tab && ui.drawerKey === key) showTab(tab);
    }
  };
  const box = $("#toasts");
  // A ticket toast replaces the old toast of the same ticket.
  if (key) box.querySelectorAll(`.toast[data-key="${CSS.escape(key)}"]`).forEach((t) => t.remove());
  if (key) el.dataset.key = key;
  // The same message again replaces the old toast, so a repeated error takes one place.
  el.dataset.msg = `${title}\n${body}`;
  box.querySelectorAll(".toast").forEach((t) => t.dataset.msg === el.dataset.msg && t.remove());
  box.appendChild(el);
  // Keep at most a few: drop the oldest that can go first.
  const all = [...box.children];
  for (const t of all) {
    if (box.children.length <= MAX_TOASTS) break;
    if (!t.classList.contains("sticky") || all.filter((x) => x.classList.contains("sticky")).length > MAX_TOASTS) t.remove();
  }
  if (!key) setTimeout(() => el.remove(), kind === "error" || action ? 10000 : 6000);
}
/** Copies text. The Clipboard API can be missing in the webview; then a hidden text area does it. */
async function copyText(text, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
  } catch (_) {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.cssText = "position:fixed;opacity:0";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
  toast(what, text, "good");
}

// ---- focus helpers for dialogs, the panel and menus

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex="-1"])';
function focusables(root) {
  return [...root.querySelectorAll(FOCUSABLE)].filter((el) => el.offsetParent !== null || el === document.activeElement);
}
/** Tab and Shift+Tab stay inside `root`. */
function trapFocus(root, e) {
  if (e.key !== "Tab") return;
  const f = focusables(root);
  if (!f.length) return;
  const first = f[0];
  const last = f[f.length - 1];
  if (e.shiftKey && document.activeElement === first) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && (document.activeElement === last || !root.contains(document.activeElement))) {
    e.preventDefault();
    first.focus();
  }
}
/** Arrow keys, Home and End move between the items of an open menu. */
document.addEventListener("keydown", (e) => {
  const menu = e.target.closest?.('[role="menu"]');
  if (!menu || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const items = [...menu.querySelectorAll('[role^="menuitem"]:not([disabled])')];
  if (!items.length) return;
  e.preventDefault();
  const i = items.indexOf(document.activeElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
  items[next].focus();
});
/** Each label in a field names its control, so a click on it works and screen readers read it. */
let labelSeq = 0;
function linkLabels(root) {
  root.querySelectorAll(".field").forEach((f) => {
    const label = f.querySelector(":scope > label");
    const ctl = f.querySelector(":scope > input, :scope > select, :scope > textarea, :scope > .seg");
    if (!label || !ctl) return;
    if (ctl.classList.contains("seg")) {
      if (!label.id) label.id = `lbl-${++labelSeq}`;
      ctl.setAttribute("role", "group");
      ctl.setAttribute("aria-labelledby", label.id);
      return;
    }
    if (!ctl.id) ctl.id = `fld-${++labelSeq}`;
    label.htmlFor = ctl.id;
  });
}

/**
 * The app's own confirm dialog, over any other dialog.
 * Resolves true when the user confirms.
 */
/**
 * Asks a question. Resolves true for `ok`, false for Cancel (or `no`), and
 * "alt" for the optional third button `alt`. With `check` (the text of a check
 * box) it resolves { choice, checked }.
 */
function confirmDialog({ title, text = "", ok = "OK", danger = false, alt = "", no = "Cancel", check = "" }) {
  return new Promise((resolve) => {
    const back = document.activeElement;
    const layer = document.createElement("div");
    layer.className = "scrim confirm-layer";
    layer.innerHTML = `<div class="modal confirm" role="alertdialog" aria-modal="true" aria-labelledby="cf-t" aria-describedby="cf-p">
      <div class="mh"><div><h2 id="cf-t">${esc(title)}</h2>${text ? `<p id="cf-p">${esc(text)}</p>` : ""}</div></div>${check ? `<label class="check cf-check"><input type="checkbox" data-cf-check><span>${esc(check)}</span></label>` : ""}
      <div class="mf"><span class="spacer"></span><button class="btn ghost" data-cf="no">${esc(no)}</button>${alt ? `<button class="btn danger-outline" data-cf="alt">${esc(alt)}</button>` : ""}<button class="btn ${danger ? "danger-outline" : "primary"}" data-cf="yes">${esc(ok)}</button></div></div>`;
    const done = (v) => {
      const checked = layer.querySelector("[data-cf-check]")?.checked;
      layer.remove();
      back?.focus?.();
      resolve(check ? { choice: v, checked } : v);
    };
    layer.addEventListener("pointerdown", (e) => e.target === layer && done(false));
    layer.addEventListener("click", (e) => {
      const b = e.target.closest("[data-cf]");
      if (b) done(b.dataset.cf === "alt" ? "alt" : b.dataset.cf === "yes");
    });
    layer.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Escape") done(false);
      trapFocus(layer, e);
    });
    document.body.appendChild(layer);
    layer.querySelector('[data-cf="yes"]').focus();
  });
}
/** The ticket's agent run when it is on the board the viewer looks at. */
function run(key) {
  const r = snap?.runs?.[key] || null;
  return r && (!r.board || r.board === curBoard().id) ? r : null;
}
/** The ticket's agent run on any board. */
function runAny(key) {
  return snap?.runs?.[key] || null;
}
/** The ticket's card on the board the viewer looks at, else its card on another board. */
function ticket(key) {
  const all = snap?.tickets || [];
  return all.find((t) => t.key === key && t.board === curBoard().id) || all.find((t) => t.key === key) || null;
}
/** The tickets of the board the viewer looks at. */
const boardTickets = () => (snap?.tickets || []).filter((t) => t.board === curBoard().id);
/**
 * Opens a ticket from outside its board (a notification, the sidebar, a
 * toast): first the board of its agent run, or `board`, or the board that
 * shows it, then the panel.
 */
function openTicket(key, board = null) {
  const r = runAny(key);
  const to = (board && boardById(board) && board) || (r?.board && boardById(r.board) && r.board) || (ticket(key)?.board ?? null);
  if (to && to !== curBoard().id) {
    setBoard(to);
    ui.view = "board";
    render();
  }
  if (ticket(key)) openDrawer(key);
}
function isBusy(r) {
  return !!r && (r.live || ACTIVE.has(r.phase));
}

/**
 * The agent thread that the panel shows for the card (the Thread tab, the
 * card's thread button, the T key): { id, link, label, kind, state, logId }.
 * kind: impl | qa | step (a stage or an action). state: input (waits for
 * the user), running, stopped, or "". In order: the thread that waits for the
 * user, works or was stopped; else the thread of the agent step of the
 * card's lane; else the agent that the user can message (the implementation
 * agent), else the newest step thread.
 */
function laneThread(t) {
  if (!t) return null;
  const r = run(t.key);
  const agentTh = (qa) => {
    const th = qa ? r?.qaThread : r?.implThread;
    if (!th?.id) return null;
    const mine = (r.waitingOn || "implement") === (qa ? "qa" : "implement");
    const state =
      r.phase === "needsInput" && mine ? "input" : r.phase === "stopped" && mine ? "stopped" : r.phase === (qa ? "qa" : "implementing") ? "running" : "";
    const b = boardById(r.board) || curBoard();
    const where = (b.lanes || []).find((l) => l.id === (qa ? qaLaneOf(b) : agentLaneOf(b)))?.name || "";
    return { id: th.id, link: th.link, kind: qa ? "qa" : "impl", label: qa ? "QA agent" : r.qaThread ? "Implementation agent" : "Agent", state, where };
  };
  const steps = (snap?.actionRuns || []).filter((x) => x.key === t.key && x.thread && (!x.board || x.board === t.board)).reverse();
  const stepTh = (x) => ({ id: x.thread, link: x.link, kind: "step", logId: x.id, label: x.name, where: x.lane || "", state: ["running", "input", "stopped"].includes(x.state) && !x.cleared ? x.state : "" });
  const impl = agentTh(false);
  const qa = agentTh(true);
  const all = [impl, qa, ...steps.map(stepTh)].filter(Boolean);
  const live = ["input", "running", "stopped"].map((s) => all.find((th) => th.state === s)).find(Boolean);
  if (live) return live;
  const l = lane(t.column);
  if (l) {
    if (qa && hasStep(l, "startQa")) return qa;
    if (impl && hasStep(l, "startAgent")) return impl;
    const x = steps.find((y) => y.lane === l.name);
    if (x) return stepTh(x);
  }
  return impl || all[0] || null;
}
/** What a thread does now, for a tooltip. */
const threadState = (th) => ({ input: "Waiting for you", running: "Working", stopped: "Stopped" })[th.state] || "";
/** Opens the card's agent thread in T3 Code (the `T` key). False when it has none. */
function openAgentThread(key) {
  const th = key && laneThread(ticket(key));
  if (th?.link) openUrl(th.link);
  return !!th?.link;
}

document.addEventListener("click", (e) => {
  const a = e.target.closest("[data-url]");
  if (a) {
    e.preventDefault();
    openUrl(a.dataset.url);
  }
});
