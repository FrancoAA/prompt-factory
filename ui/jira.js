"use strict";
// The Jira list on the left: a search with filters. The user checks tickets
// and drags them to Working, or presses Start. The panel can change its width
// and close.

const DAYS = [[0, "Any time"], [7, "Last 7 days"], [30, "Last 30 days"], [90, "Last 90 days"], [180, "Last 6 months"]];
/**
 * `list`: the values from `values` as [value, label]; `fixed`: values that are always there; `suggest`:
 * Jira suggests values while the user types; `single`: one value; `toggle`: on or off.
 * A value of a list can be included (`q[id]`) or excluded (`q.exclude[id]`).
 */
const FILTERS = [
  { id: "projects", label: "Project", icon: "folder", list: (v) => v.projects.map((p) => [p.key, `${p.name} (${p.key})`]) },
  { id: "statuses", label: "Status", icon: "circleHalf", list: (v) => [["!nd", "Not done"], ...v.statuses.map((x) => [x, x])] },
  { id: "types", label: "Type", icon: "bookmark", list: (v) => v.types.map((x) => [x, x]) },
  { id: "priorities", label: "Priority", icon: "chevronsUp", list: (v) => v.priorities.map((x) => [x, x]) },
  { id: "assignees", label: "Assignee", icon: "user", fixed: [["currentUser()", "Me"], ["EMPTY", "Unassigned"]], suggest: true },
  { id: "labels", label: "Label", icon: "tag", suggest: true },
  { id: "components", label: "Component", icon: "box", suggest: true },
  { id: "sprint", label: "Open sprints", icon: "sprint", toggle: true },
  { id: "updatedDays", label: "Updated", icon: "calendar", single: DAYS },
  { id: "createdDays", label: "Created", icon: "calendarPlus", single: DAYS },
];
const LISTS = FILTERS.filter((f) => !f.toggle && !f.single).map((f) => f.id);
const PAGE = 50;

/** A query with no filter (search.rs → Query). */
const noFilter = () => ({
  ...Object.fromEntries(FILTERS.map((f) => [f.id, f.toggle ? false : f.single ? 0 : []])),
  notDone: false,
  exclude: Object.fromEntries(LISTS.map((id) => [id, []])),
});

const saved = store.get("jira.filters", null);
const J = {
  q: saved ? { ...noFilter(), ...saved.q, exclude: { ...noFilter().exclude, ...saved.q.exclude } } : { ...noFilter(), assignees: ["currentUser()"], notDone: true },
  /** The names of the chosen values that Jira suggested: `assignees:5b10…` → "Ana". */
  names: saved?.names || {},
  text: "",
  /** The checked tickets by key, also when another search hides them. */
  pick: new Map(),
  found: null,
  error: "",
  loading: false,
  limit: PAGE,
  at: 0,
  seq: 0,
  timer: 0,
  /** null, "all" or the id of the open filter. */
  menu: null,
  menuText: "",
  values: null,
  sugg: null,
  suggSeq: 0,
  mode: "",
};

const filterOf = (id) => FILTERS.find((f) => f.id === id);
const nameOf = (id, v) => J.names[`${id}:${v}`] || filterOf(id).fixed?.find(([x]) => x === v)?.[1] || v;
const included = (f) => [...(f.id === "statuses" && J.q.notDone ? ["!nd"] : []), ...J.q[f.id]];
const isOn = (f) => (f.toggle || f.single ? !!J.q[f.id] : included(f).length + J.q.exclude[f.id].length > 0);

function summary(f) {
  if (f.toggle) return J.q[f.id] ? "On" : "";
  if (f.single) return J.q[f.id] ? f.single.find(([v]) => v === J.q[f.id])?.[1] || "" : "";
  const name = (v) => (v === "!nd" ? "Not done" : nameOf(f.id, v));
  const yes = included(f);
  const no = J.q.exclude[f.id];
  return [yes.length > 1 ? `${yes.length} selected` : yes.map(name)[0], no.length > 1 ? `${no.length} excluded` : no.length ? `not ${name(no[0])}` : ""].filter(Boolean).join(", ");
}

// ---------------------------------------------------------------- the search

/** The tickets that have a card, but not a finished one: they are not in the list. */
const onBoard = () => new Set(snap.cards.filter((c) => c.key && c.lane !== "done").map((c) => c.key));
const shownTickets = () => {
  const has = onBoard();
  return (J.found?.tickets || []).filter((t) => !has.has(t.key));
};

function look(wait = 0) {
  clearTimeout(J.timer);
  J.timer = setTimeout(async () => {
    if (!snap?.jira) return;
    const seq = ++J.seq;
    J.loading = true;
    drawJira();
    try {
      const found = await call("find", { query: { ...J.q, text: J.text }, limit: J.limit });
      if (seq !== J.seq) return;
      J.found = found;
      J.error = "";
    } catch (e) {
      if (seq !== J.seq) return;
      J.error = String(e);
    }
    J.loading = false;
    J.at = Date.now();
    drawJira();
  }, wait);
}

function filtersChanged() {
  // Only the names of the chosen values: the list stays small.
  const chosen = LISTS.flatMap((id) => [...J.q[id], ...J.q.exclude[id]].map((v) => `${id}:${v}`));
  J.names = Object.fromEntries(Object.entries(J.names).filter(([k]) => chosen.includes(k)));
  store.set("jira.filters", { q: J.q, names: J.names });
  J.limit = PAGE;
  look();
}

// ---------------------------------------------------------------- the menu

async function openMenu(id) {
  J.menu = id;
  J.menuText = "";
  J.sugg = null;
  drawMenu();
  const f = filterOf(id);
  if (f?.list && !J.values) {
    J.values = (await tell("Jira gave no values", "filter_values")) || null;
    drawMenu();
  }
  if (f?.suggest) suggest();
}
function closeMenu() {
  if (!J.menu) return false;
  J.menu = null;
  drawMenu();
  return true;
}

async function suggest() {
  const seq = ++J.suggSeq;
  const field = J.menu;
  try {
    const list = await call("suggest", { field, text: J.menuText });
    if (seq === J.suggSeq && J.menu === field) J.sugg = list.map((c) => [c.value, c.label]);
  } catch {
    if (seq === J.suggSeq) J.sugg = [];
  }
  drawMenu();
}

/** The values of the open filter: the chosen ones first. */
function menuValues(f) {
  const no = J.q.exclude[f.id];
  const chosen = [...included(f), ...no];
  const base = f.list ? (J.values ? f.list(J.values) : []) : [...(f.fixed || []), ...(J.sugg || [])];
  const all = [...chosen.filter((v) => !base.some(([x]) => x === v)).map((v) => [v, nameOf(f.id, v)]), ...base];
  const words = J.menuText.trim().toLowerCase();
  const seen = new Set();
  return all
    .filter(([v, l]) => !seen.has(v) && seen.add(v) && (!words || (f.suggest && !f.fixed?.some(([x]) => x === v)) || `${v} ${l}`.toLowerCase().includes(words)))
    .sort(([a], [b]) => chosen.includes(b) - chosen.includes(a))
    .slice(0, 200);
}

function menuRows(f) {
  if (f.single)
    return f.single.map(([v, l]) => `<button class="mi" data-day="${v}" role="menuitemradio" aria-checked="${J.q[f.id] === v}"><span class="bx ${J.q[f.id] === v ? "on" : ""}">${ic("check")}</span><span class="l">${l}</span></button>`).join("");
  const wait = (f.list && !J.values) || (f.suggest && J.sugg === null);
  const rows = menuValues(f).map(([v, l]) => {
    const yes = included(f).includes(v);
    const no = J.q.exclude[f.id].includes(v);
    return `<div class="mi ${no ? "o" : ""}"><button class="pickv" data-val="${esc(v)}" data-label="${esc(l)}" role="menuitemcheckbox" aria-checked="${yes}"><span class="bx ${yes ? "on" : no ? "out" : ""}">${ic(no ? "x" : "check")}</span><span class="l" title="${esc(l)}">${esc(l)}</span></button>${
      v === "!nd" ? "" : `<button class="not" data-not="${esc(v)}" data-label="${esc(l)}" aria-pressed="${no}" aria-label="Exclude ${esc(l)}">${no ? "Excluded" : "Exclude"}</button>`
    }</div>`;
  });
  return rows.join("") + (wait ? `<div class="mwait">${ic("loader", "spin")}Reads Jira</div>` : rows.length ? "" : `<div class="mwait">${f.suggest && !J.menuText ? "Type to search." : "No match."}</div>`);
}

function drawMenu() {
  drawChips();
  const box = $("#jmenu");
  if (!box) return;
  box.hidden = !J.menu;
  if (!J.menu) return setHtml(box, "");
  if (J.menu === "all")
    return setHtml(box, FILTERS.map((f) => `<button class="mi" data-open="${f.id}">${ic(f.icon)}<span class="l">${f.label}</span><span class="r">${esc(summary(f))}</span></button>`).join(""));
  const f = filterOf(J.menu);
  const find = !f.single;
  const isNew = setHtml(
    box,
    `<div class="mh"><button class="ib" data-open="all" aria-label="All filters">${ic("chevronLeft")}</button>${f.label}</div>${
      find ? `<div class="find">${ic("search")}<input id="jmtext" placeholder="${f.suggest ? "Search Jira" : "Find"}" autocomplete="off" spellcheck="false" aria-label="Find a value"></div>` : ""
    }<div class="mlist" id="jmlist"></div>`
  );
  setHtml($("#jmlist"), menuRows(f));
  if (isNew) (find ? $("#jmtext") : $("#jmlist button"))?.focus({ preventScroll: true });
}

// ---------------------------------------------------------------- the panel

function drawJira() {
  if (!snap) return;
  const mode = snap.jira ? "list" : "connect";
  const body = $("#jbody");
  if (J.mode !== mode) {
    J.mode = mode;
    body._html = null;
    if (mode === "connect") return drawConnect(body);
    setHtml(
      body,
      `<div class="find" id="jfind">${ic("search")}<input id="jtext" placeholder="Words, ticket keys or links" autocomplete="off" spellcheck="false" aria-label="Search Jira"></div>
      <div class="chips"><div id="jchips"></div><div class="menu" id="jmenu" role="menu" hidden></div></div>
      <div class="jcount" id="jcount"></div><div class="jlist" id="jlist"></div><div id="jbar"></div>`
    );
    J.pick.clear();
    J.values = null;
    J.found = null;
    drawMenu();
    look();
  }
  if (mode === "connect") return;
  drawChips();
  const list = shownTickets();
  const hidden = (J.found?.tickets.length || 0) - list.length;
  const all = list.length > 0 && list.every((t) => J.pick.has(t.key));
  setHtml(
    $("#jcount"),
    J.found
      ? `<span>${list.length}${J.found.more ? "+" : ""} ticket${list.length === 1 && !J.found.more ? "" : "s"}${hidden ? ` · ${hidden} on the board` : ""}</span>${J.loading ? ic("loader", "spin") : ""}<span class="grow"></span>${list.length ? `<button class="lnk" data-act="all">${all ? "Select none" : "Select all"}</button>` : ""}`
      : `<span>${J.error ? "" : "Reads Jira"}</span>${J.error ? "" : ic("loader", "spin")}`
  );
  const error = J.error || snap.jira.error;
  const missing = (J.found?.missing || []).map((k) => `<div class="empty">Jira has no ticket ${esc(k)}, or you cannot see it.</div>`).join("");
  setHtml(
    $("#jlist"),
    (error ? `<div class="alert">${esc(error)}<button class="lnk" data-act="again">Try again</button></div>` : "") +
      list.map(ticketHtml).join("") +
      missing +
      (J.found?.more ? `<button class="btn more" data-act="more">Show ${PAGE} more</button>` : "") +
      (J.found && !list.length && !missing && !error ? `<div class="empty">${hidden ? "All tickets of this search are on the board." : J.found.search && !J.found.jql ? "Choose a filter, or type words." : "Jira has no ticket for these filters."}</div>` : "")
  );
  const n = J.pick.size;
  setHtml($("#jbar"), n ? `<div class="jbar"><span>${n} selected</span><span class="grow"></span><button class="btn" data-act="none">Clear</button><button class="btn pri" data-act="startpick">Start…</button></div>` : "");
  const rail = $("#railn");
  rail.hidden = !n;
  rail.textContent = n;
}

function drawChips() {
  setHtml(
    $("#jchips"),
    FILTERS.filter(isOn)
      .map((f) => `<span class="chip on"><button data-open="${f.id}">${ic(f.icon)}<span class="v">${f.toggle ? f.label : `${f.label}: ${esc(summary(f))}`}</span></button><button class="x" data-clear="${f.id}" aria-label="Remove the filter ${f.label}" title="Remove this filter">${ic("x")}</button></span>`)
      .join("") + `<span class="chip"><button data-open="all" aria-haspopup="menu" aria-expanded="${!!J.menu}">${ic("filter")}Filter</button></span>`
  );
  $("#jchips")?.classList.toggle("off", !!J.found && !J.found.search);
}

const PRIORITY = { highest: "chevronsUp", critical: "chevronsUp", blocker: "chevronsUp", high: "chevronUp", major: "chevronUp", medium: "equal", low: "chevronDown", minor: "chevronDown", lowest: "chevronDown", trivial: "chevronDown" };

function ticketHtml(t) {
  const on = J.pick.has(t.key);
  const who = t.assignee && t.assignee !== snap.jira.name ? ` · ${t.assignee}` : t.assignee ? "" : " · Unassigned";
  const prio = PRIORITY[t.priority.toLowerCase()];
  return `<div class="tk ${on ? "picked" : ""}" data-key="${esc(t.key)}" role="checkbox" aria-checked="${on}" tabindex="0"><span class="bx ${on ? "on" : ""}">${ic("check")}</span><div><div class="top"><span class="src">${typeIcon(t.issueType)}<span class="key">${esc(t.key)}</span><span class="sta">${esc(t.status + who)}</span></span><span class="end">${prio ? `<span title="${esc(t.priority)}">${ic(prio)}</span>` : ""}<button class="ib sm" data-url="${esc(t.url)}" title="Open in Jira" aria-label="Open ${esc(t.key)} in Jira">${ic("external")}</button></span></div><div class="ti">${esc(t.summary)}</div></div></div>`;
}

function togglePick(key) {
  const t = J.found.tickets.find((x) => x.key === key);
  J.pick.has(key) ? J.pick.delete(key) : t && J.pick.set(key, t);
  drawJira();
}

/** The tickets of a drag: all the checked ones when the dragged one is checked. */
const dragged = (key) => (J.pick.has(key) ? [...J.pick.values()] : J.found.tickets.filter((t) => t.key === key));

// ---------------------------------------------------------------- connect

async function drawConnect(body) {
  const old = await call("old_login").catch(() => null);
  if (J.mode !== "connect") return;
  setHtml(
    body,
    `<form class="connect" id="jconnect">
      <i class="logo"></i><h3>Connect Jira</h3><p>Your tickets show here. Drag them to Working.</p>
      ${old ? `<button type="button" class="btn pri" id="jold">Use the login of Prompt Factory 1</button><p class="hint">${esc(old.site.replace(/^https?:\/\//, ""))}${old.gitlab ? ", and GitLab" : ""}. It stays in the other app too.</p><div class="or">or</div>` : ""}
      <label>Site<input name="site" placeholder="acme.atlassian.net" autocomplete="off" spellcheck="false" required></label>
      <label>Email<input name="email" type="email" placeholder="Not for Data Center" autocomplete="off"></label>
      <label>API token<input name="token" type="password" autocomplete="off" required></label>
      <p class="hint"><button type="button" class="lnk" data-url="https://id.atlassian.com/manage-profile/security/api-tokens">Make a token</button></p>
      <button class="btn ${old ? "" : "pri"}" type="submit">Connect</button><div class="alert" id="jerr" hidden></div>
    </form>`
  );
  const form = $("#jconnect");
  const go = async (name, args) => {
    const err = $("#jerr");
    err.hidden = true;
    form.classList.add("busy");
    try {
      await call(name, args);
    } catch (e) {
      err.textContent = String(e);
      err.hidden = false;
    }
    form.classList.remove("busy");
  };
  form.onsubmit = (e) => {
    e.preventDefault();
    go("connect_jira", Object.fromEntries(new FormData(form)));
  };
  if (old) $("#jold").onclick = () => go("copy_old_login");
}

// ---------------------------------------------------------------- events

$("#jbody").addEventListener("click", (e) => {
  const at = (s) => e.target.closest(s);
  let el;
  if (at("[data-url]")) return;
  if ((el = at("[data-clear]"))) {
    const f = filterOf(el.dataset.clear);
    J.q[f.id] = noFilter()[f.id];
    if (J.q.exclude[f.id]) J.q.exclude[f.id] = [];
    if (f.id === "statuses") J.q.notDone = false;
    J.menu = null;
    drawMenu();
    return filtersChanged();
  }
  if ((el = at("[data-open]"))) {
    const id = el.dataset.open;
    if (filterOf(id)?.toggle) {
      J.q[id] = !J.q[id];
      J.menu = null;
      drawMenu();
      return filtersChanged();
    }
    return J.menu === id ? closeMenu() : openMenu(id);
  }
  if ((el = at("[data-day]"))) {
    J.q[J.menu] = +el.dataset.day;
    J.menu = null;
    drawMenu();
    return filtersChanged();
  }
  if ((el = at("[data-val]")) || (el = at("[data-not]"))) {
    const id = J.menu;
    const out = el.dataset.not != null;
    const v = out ? el.dataset.not : el.dataset.val;
    J.names[`${id}:${v}`] = el.dataset.label;
    if (v === "!nd") J.q.notDone = !J.q.notDone;
    else {
      const [a, b] = out ? [J.q.exclude, J.q] : [J.q, J.q.exclude];
      a[id] = a[id].includes(v) ? a[id].filter((x) => x !== v) : [...a[id], v];
      b[id] = b[id].filter((x) => x !== v);
    }
    drawMenu();
    return filtersChanged();
  }
  if (at("#jmenu")) return;
  if ((el = at("[data-act]"))) {
    const act = el.dataset.act;
    if (act === "all") {
      const list = shownTickets();
      const all = list.every((t) => J.pick.has(t.key));
      for (const t of list) all ? J.pick.delete(t.key) : J.pick.set(t.key, t);
    } else if (act === "none") J.pick.clear();
    else if (act === "again") look();
    else if (act === "more") {
      J.limit += PAGE;
      look();
    } else if (act === "startpick") return startDialog([...J.pick.values()]);
    return drawJira();
  }
  if ((el = at(".tk")) && !Drag.moved) togglePick(el.dataset.key);
});
$("#jbody").addEventListener("input", (e) => {
  if (e.target.id === "jtext") {
    J.text = e.target.value;
    J.limit = PAGE;
    look(300);
  } else if (e.target.id === "jmtext") {
    J.menuText = e.target.value;
    drawMenu();
    if (filterOf(J.menu)?.suggest) {
      clearTimeout(J.suggTimer);
      J.suggTimer = setTimeout(suggest, 250);
    }
  }
});
$("#jbody").addEventListener("keydown", (e) => {
  if (e.target.matches(".tk") && (e.key === " " || e.key === "Enter")) {
    e.preventDefault();
    togglePick(e.target.dataset.key);
    $(`.tk[data-key="${CSS.escape(e.target.dataset.key)}"]`)?.focus();
  }
});
document.addEventListener("pointerdown", (e) => {
  if (J.menu && !e.target.closest(".chips")) closeMenu();
});
// Jira can change while the user is away.
window.addEventListener("focus", () => {
  if (J.mode === "list" && Date.now() - J.at > 60000) look();
});

// ---------------------------------------------------------------- width

const WIDTH = { min: 240, normal: 292, rail: 44 };
/** The board keeps 440 px at least; its lanes scroll sideways when they do not fit. */
const maxWidth = () => Math.max(WIDTH.min, Math.min(560, window.innerWidth - 440));
const P = { w: store.get("jira.width", WIDTH.normal), closed: store.get("jira.closed", false) };

function drawPanel() {
  const w = Math.max(WIDTH.min, Math.min(maxWidth(), P.w));
  $("#win").style.setProperty("--jw", `${P.closed ? WIDTH.rail : w}px`);
  $("#jira").hidden = P.closed;
  $("#rail").hidden = !P.closed;
  const r = $("#rsz");
  r.setAttribute("aria-valuemin", WIDTH.min);
  r.setAttribute("aria-valuemax", maxWidth());
  r.setAttribute("aria-valuenow", w);
}
function setPanel(change) {
  Object.assign(P, change);
  P.w = Math.round(Math.max(WIDTH.min, Math.min(maxWidth(), P.w)));
  drawPanel();
}
function keepPanel() {
  store.set("jira.width", P.w);
  store.set("jira.closed", P.closed);
}
function toggleSide() {
  const inside = $("#jira").contains(document.activeElement) || $("#rail").contains(document.activeElement);
  setPanel({ closed: !P.closed });
  keepPanel();
  if (inside) $(P.closed ? "#rail .open" : "#jira [data-act=side]").focus();
}
{
  const handle = $("#rsz");
  let from = null;
  handle.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    e.preventDefault();
    from = { x: e.clientX, w: P.w };
    document.documentElement.setPointerCapture?.(e.pointerId);
    $("#win").classList.add("resizing");
  });
  document.addEventListener("pointermove", (e) => {
    if (!from) return;
    const w = from.w + e.clientX - from.x;
    // Under half of the smallest width it closes, and it keeps the width that it had.
    const closed = w < WIDTH.min / 2;
    setPanel({ closed, w: closed ? from.w : w });
  });
  const end = () => {
    if (!from) return;
    from = null;
    $("#win").classList.remove("resizing");
    keepPanel();
  };
  document.addEventListener("pointerup", end);
  document.addEventListener("pointercancel", end);
  handle.addEventListener("dblclick", () => {
    setPanel({ w: WIDTH.normal });
    keepPanel();
  });
  handle.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -16, ArrowRight: 16 }[e.key];
    if (!step) return;
    e.preventDefault();
    setPanel({ w: P.w + step });
    keepPanel();
  });
  window.addEventListener("resize", drawPanel);
}
