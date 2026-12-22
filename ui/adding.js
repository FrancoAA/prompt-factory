// Add from Jira and Add merge requests: the user picks the cards of the board,
// from links or keys (typed, pasted on the board or dropped on a lane) or from
// a search in Jira or GitLab with filters. The board shows only these cards
// (and the ones that an agent works on there). One dialog does both: see PICK.
// Uses the helpers of the files before it (invoke, openModal, esc, ic, toast…).

/** A quick test before the backend reads the keys: the text has something like a Jira key. */
const HAS_KEY = /(^|[^A-Za-z0-9_])[A-Za-z][A-Za-z0-9_]+-[1-9]\d*(?![A-Za-z0-9_])/;
/** The same test for a merge request: its link, or `group/app!12`. */
const HAS_MR = /\/-\/merge_requests\/[1-9]|(^|[\s,;(])[\w.-]+(\/[\w.-]+)+![1-9]/;

/** "AP-1", "AP-1 and AP-2", "AP-1, AP-2 and AP-3", "5 tickets". */
function keyList(list, noun) {
  if (list.length > 3) return plural(list.length, noun);
  const keys = list.map(keyLabel);
  return keys.length < 2 ? keys.join("") : `${keys.slice(0, -1).join(", ")} and ${keys.at(-1)}`;
}

/** The toast after an add. `kind`: of PICK. `lane`: the lane id, empty for the lane of the Jira status. */
function addedToast(kind, res, lane) {
  const to = lane ? lanes().find((l) => l.id === lane)?.name : "";
  const names = (keys) => keyList(keys, kind.noun);
  const notes = [];
  if (res.missing.length) notes.push(kind.missing(res.missing.length > 3 ? `for ${res.missing.length} of them` : res.missing.join(", ")));
  notes.push(...res.problems);
  const show = res.added[0] || res.already[0];
  const action = show ? { label: "Show", run: () => showCard(show) } : null;
  const tone = res.problems.length || res.missing.length ? "warn" : "good";
  if (res.added.length) return toast(`Added ${names(res.added)} to ${to || "the board"}`, notes.join(" "), tone, { action });
  if (res.already.length)
    return toast(lane ? `Moved ${names(res.already)} to ${to}` : `${names(res.already)} ${res.already.length === 1 ? "is" : "are"} on the board already`, notes.join(" "), tone, { action });
  toast("Nothing was added", notes.join(" "), "warn");
}

/** Opens the card, also when the search or the project list hides it. */
function showCard(key) {
  if (hiddenOnBoard(key)) {
    ui.project = "all";
    setSearch("");
  }
  openDrawer(key);
}

/** What a pasted or dropped text adds: merge requests, Jira tickets, or nothing (null). */
const kindOfText = (text) => (snap?.gitlab && HAS_MR.test(text) ? PICK.gitlab : snap?.connected && HAS_KEY.test(text) ? PICK.jira : null);

/** Puts the cards of the keys and links in the text on the board (a paste or a drop). */
async function addFromText(kind, text, lane = "") {
  try {
    addedToast(kind, await invoke(kind.add, { board: curBoard().id, text, lane }), lane);
  } catch (e) {
    toast(`Could not add from ${kind.app}`, e, "error");
  }
}

/** A ticket that the board has, but that the search or the project list hides. */
const hiddenOnBoard = (key) => !!ticket(key) && !visibleTickets().some((t) => t.key === key);

/** The values of the Jira dialog's filter menus (projects, statuses, types, priorities), read once. */
let pickOptions = null;

const DAYS = [[0, "Any time"], [7, "Last 7 days"], [30, "Last 30 days"], [90, "Last 90 days"], [180, "Last 6 months"]];
/**
 * The filters of the dialogs: they search Jira or GitLab. `list`: the menu's
 * values as [value, label]; `fixed` and `suggest`: values that are always
 * there, and the ones that the app suggests while the user types. A value of
 * these menus can be included (`q[id]`) or excluded (`q.exclude[id]`).
 */
const JIRA_FILTERS = [
  { id: "projects", label: "Project", icon: "folder", list: (o) => o.projects.map((p) => [p.key, `${p.name} (${p.key})`, p.key]), find: true },
  { id: "statuses", label: "Status", icon: "circleHalf", list: (o) => [["!notDone", "Not done"], ...o.statuses.map((x) => [x.name, x.name])], find: true },
  { id: "types", label: "Type", icon: "bookmark", list: (o) => o.types.map((x) => [x, x]), find: true },
  { id: "priorities", label: "Priority", icon: "chevronsUp", list: (o) => o.priorities.map((x) => [x, x]) },
  { id: "assignees", label: "Assignee", icon: "user", fixed: [["currentUser()", "Me"], ["EMPTY", "Unassigned"]], suggest: true },
  { id: "labels", label: "Label", icon: "tag", suggest: true },
  { id: "components", label: "Component", icon: "box", suggest: true },
  { id: "sprint", label: "Open sprints", icon: "sprint", toggle: true },
  { id: "updatedDays", label: "Updated", icon: "calendar", single: DAYS },
  { id: "createdDays", label: "Created", icon: "calendarPlus", single: DAYS },
];
const ME = [["@me", "Me"]];
const GITLAB_FILTERS = [
  { id: "reviewers", label: "Reviewer", icon: "user", fixed: ME, suggest: true },
  { id: "projects", label: "Project", icon: "folder", suggest: true },
  { id: "authors", label: "Author", icon: "pencil", fixed: ME, suggest: true },
  { id: "assignees", label: "Assignee", icon: "user", fixed: ME, suggest: true },
  { id: "labels", label: "Label", icon: "tag", suggest: true },
  { id: "updatedDays", label: "Updated", icon: "calendar", single: DAYS },
  { id: "drafts", label: "Include drafts", icon: "circleDashed", toggle: true },
];
const PICK_PAGE = 50;

/** The two dialogs. `first`: the first search of a board. `row`: the cells after the key and the title. */
const PICK = {
  jira: {
    app: "Jira",
    title: "Add from Jira",
    sub: "Find tickets in Jira, check them, and add them to the board.",
    hint: "Words, ticket keys or links",
    noun: "ticket",
    store: "addFromJira",
    filters: JIRA_FILTERS,
    first: { assignees: ["currentUser()"], notDone: true },
    find: "jira_find",
    add: "add_jira_tickets",
    suggest: (field, text) => invoke("jira_suggest", { field, text }),
    noLane: "Same as the Jira status",
    head: ["Key", "Summary", "Type", "Status", "Assignee"],
    key: (t) => t.key,
    cells: (t) => [t.issueType, t.status, t.assignee || "Unassigned"],
    tag: () => "",
    asked: (f) => !!f.jql,
    missing: (what) => `Jira has no ticket ${what}, or you cannot see it.`,
    hasRef: HAS_KEY,
  },
  gitlab: {
    app: "GitLab",
    title: "Add merge requests",
    sub: "Find merge requests in GitLab, check them, and add them to the board.",
    hint: "Words or links",
    noun: "merge request",
    store: "addFromGitLab",
    filters: GITLAB_FILTERS,
    first: { reviewers: ["@me"] },
    find: "gitlab_find",
    add: "add_merge_requests",
    suggest: (field, text, q) => invoke("gitlab_suggest", { field, text, projects: q.projects }),
    noLane: "",
    head: ["MR", "Title", "Project", "Author"],
    key: (t) => `!${t.iid}`,
    cells: (t) => [t.project, t.author],
    tag: (t) => (t.state !== "opened" ? t.state[0].toUpperCase() + t.state.slice(1) : t.draft ? "Draft" : ""),
    asked: (f) => f.asked,
    missing: (what) => `GitLab has no merge request ${what}, or you cannot see it.`,
    hasRef: HAS_MR,
  },
};
/** The filters that hold a list of values. */
const pickLists = (kind) => kind.filters.filter((d) => !d.toggle && !d.single).map((d) => d.id);
/** A query with no filter. */
const emptyPick = (kind) => ({
  ...Object.fromEntries(kind.filters.map((d) => [d.id, d.toggle ? false : d.single ? 0 : []])),
  notDone: false,
  exclude: Object.fromEntries(pickLists(kind).map((k) => [k, []])),
});

/** The dialog's last filters for a board (not the words), and the names of the values. */
function savedPick(kind, board) {
  let v = null;
  try {
    v = JSON.parse(localStorage.getItem(`pf.${kind.store}.${board}`) || "null");
  } catch {}
  const q = emptyPick(kind);
  const old = v?.q || kind.first;
  const same = (a, b) => typeof a === typeof b && Array.isArray(a) === Array.isArray(b);
  for (const k of Object.keys(q)) if (k !== "exclude" && same(old[k], q[k])) q[k] = old[k];
  for (const k of pickLists(kind)) if (Array.isArray(old.exclude?.[k])) q.exclude[k] = old.exclude[k];
  return { q: { ...q, text: "" }, names: v?.names || {} };
}
function savePick(kind, board, q, names) {
  // Only the names of chosen values: the list stays small.
  const keep = Object.fromEntries(
    Object.entries(names).filter(([k]) => pickLists(kind).some((l) => k.startsWith(`${l}:`) && [...q[l], ...q.exclude[l]].includes(k.slice(l.length + 1))))
  );
  try {
    localStorage.setItem(`pf.${kind.store}.${board}`, JSON.stringify({ q: { ...q, text: "" }, names: keep }));
  } catch {}
}

/** Opens the Add from Jira or the Add merge requests dialog. `lane`: the lane of the new cards (from a lane menu). */
function openAddDialog({ kind = PICK.jira, lane = "" } = {}) {
  const board = curBoard().id;
  const saved = savedPick(kind, board);
  const st = { q: saved.q, names: saved.names, busy: false, loading: false, found: null, limit: PICK_PAGE, pick: new Set(), error: "", seq: 0, timer: 0, open: null, menuText: "", sugg: null, suggSeq: 0, suggTimer: 0, optsError: "" };
  const val = { lane: lane && lanes().some((l) => l.id === lane) ? lane : kind.noLane ? "" : lanes()[0]?.id || "" };
  const modal = openModal(
    `<div class="mh"><div><h2>${kind.title}</h2><p>${kind.sub}</p></div><button class="btn ghost-muted icon-sm" data-ad="close" aria-label="Close" title="Close">${ic("x")}</button></div>
    <div class="mb pk-body">
      <div class="pk-tools">
        <div class="pk-search">${ic("search")}<input class="input" id="ad-text" placeholder="${kind.hint}" autocomplete="off" spellcheck="false" aria-label="${kind.hint}"></div>
        <div class="pk-chips" id="pk-chips" role="toolbar" aria-label="${kind.app} filters"></div>
      </div>
      <div class="pk-list" id="ad-list" aria-live="polite"></div>
    </div>
    <div id="ad-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf" id="ad-foot"></div>`,
    { guard: () => (st.pick.size && !st.busy ? `Close without adding the ${kind.noun}s?` : null) }
  );
  modal.classList.add("pick", `pick-${kind.app.toLowerCase()}`);
  const chips = $("#pk-chips", modal);
  const list = $("#ad-list", modal);
  const foot = $("#ad-foot", modal);
  const keysMode = () => st.found && !st.found.search;

  const nameOf = (id, v) => st.names[`${id}:${v}`] || kind.filters.find((d) => d.id === id)?.fixed?.find(([x]) => x === v)?.[1] || v;
  /** The chip's text: the filter name, or its values. */
  function chipText(def) {
    const q = st.q;
    if (def.single) return q[def.id] ? `${def.label}: ${def.single.find(([v]) => v === q[def.id])?.[1].replace("Last ", "") || q[def.id]}` : def.label;
    const short = (v) => (def.id === "projects" ? v : nameOf(def.id, v));
    const vals = [...(def.id === "statuses" && q.notDone ? ["Not done"] : []), ...q[def.id].map(short)];
    const no = q.exclude[def.id].map(short);
    // "Review requested from me" says more than "Reviewer: Me".
    if (def.id === "reviewers" && !no.length && q.reviewers.join() === "@me") return "Review requested from me";
    const parts = [vals.length > 1 ? `${vals.length} selected` : vals[0], no.length > 1 ? `${no.length} excluded` : no.length ? `not ${no[0]}` : ""].filter(Boolean);
    return parts.length ? `${def.label}: ${parts.join(", ")}` : def.label;
  }
  const isOn = (def) => (def.toggle ? st.q[def.id] : def.single ? !!st.q[def.id] : st.q[def.id].length + st.q.exclude[def.id].length > 0 || (def.id === "statuses" && st.q.notDone));

  /** The values of the open menu: [value, label, "in" (checked), "out" (excluded) or ""]. */
  function menuValues(def) {
    const q = st.q;
    const text = st.menuText.trim().toLowerCase();
    if (def.single) return def.single.map(([v, l]) => [String(v), l, q[def.id] === v ? "in" : ""]);
    let vals = [];
    if (def.list) vals = pickOptions ? def.list(pickOptions) : [];
    else vals = [...(def.fixed || []), ...(st.sugg || []).map((c) => [c.value, c.label])];
    const state = (v) => (v === "!notDone" ? q.notDone : q[def.id].includes(v)) ? "in" : q.exclude[def.id].includes(v) ? "out" : "";
    // The chosen values first, then the others; a typed text narrows the lists that the app does not suggest.
    const chosen = [...q[def.id], ...q.exclude[def.id]].filter((v) => !vals.some(([x]) => x === v)).map((v) => [v, nameOf(def.id, v)]);
    let out = [...chosen, ...vals].map(([v, l]) => [v, l, state(v)]);
    if (text && !def.suggest) out = out.filter(([v, l]) => l.toLowerCase().includes(text) || v.toLowerCase().includes(text));
    const seen = new Set();
    return out.filter(([v]) => !seen.has(v) && seen.add(v)).sort((a, b) => !!b[2] - !!a[2]);
  }

  function menuListHtml(def) {
    if (def.list && !pickOptions) return `<div class="fempty">${st.optsError ? esc(st.optsError) : `${spinner()}Reading ${kind.app}…`}</div>`;
    if (def.suggest && st.sugg === null && !def.fixed) return `<div class="fempty">${spinner()}Reading ${kind.app}…</div>`;
    const vals = menuValues(def).slice(0, 200);
    const radio = !!def.single;
    const rows = vals
      .map(
        ([v, l, is]) =>
          `<div class="pk-opt ${is}"><button type="button" role="${radio ? "menuitemradio" : "menuitemcheckbox"}" aria-checked="${is === "in"}" data-pk-opt="${esc(v)}" data-pk-label="${esc(l)}"><span class="box">${
            is ? ic(is === "in" ? "check" : "x") : ""
          }</span><span class="lbl">${esc(l)}</span></button>${
            radio || v === "!notDone" ? "" : `<button type="button" class="pk-not" aria-pressed="${is === "out"}" data-pk-not="${esc(v)}" data-pk-label="${esc(l)}" aria-label="Exclude ${esc(l)}">${is === "out" ? "Excluded" : "Exclude"}</button>`
          }</div>`
      )
      .join("");
    const clear = !radio && isOn(def) ? `<div class="sep"></div><button type="button" data-pk-clear="${def.id}"><span class="box"></span><span class="lbl">Clear ${esc(def.label.toLowerCase())}</span></button>` : "";
    return (rows || `<div class="fempty">${def.suggest && st.menuText.trim() ? `${kind.app} has no match.` : def.suggest ? "Type to search." : "No values."}</div>`) + clear;
  }

  function renderChips() {
    const n = kind.filters.filter(isOn).length;
    setHtml(
      chips,
      kind.filters.map((def) => {
        if (def.toggle)
          return `<button type="button" class="chip ${st.q[def.id] ? "on" : ""}" data-pk="${def.id}" aria-pressed="${st.q[def.id]}">${ic(def.icon)}${esc(def.label)}</button>`;
        const open = st.open === def.id;
        const search = open && (def.find || def.suggest) ? `<div class="pk-msearch">${ic("search")}<input class="input" data-field="pk-msearch" placeholder="${def.suggest ? `Search ${kind.app}` : "Find"}" value="${esc(st.menuText)}" autocomplete="off" spellcheck="false" aria-label="Find a value"></div>` : "";
        return `<div class="chip-wrap"><button type="button" class="chip ${isOn(def) ? "on" : ""}" data-pk="${def.id}" aria-haspopup="menu" aria-expanded="${open}">${ic(def.icon)}<span class="tx">${esc(chipText(def))}</span>${ic("chevronDown", "chev")}</button>${
          open ? `<div class="menu fmenu pk-menu" role="menu" aria-label="${esc(def.label)}">${search}<div class="pk-mlist">${menuListHtml(def)}</div></div>` : ""
        }</div>`;
      }).join("") + (n ? `<button type="button" class="btn ghost-muted xs" data-pk-clear-all>Clear all</button>` : "")
    );
    chips.classList.toggle("off", !!keysMode());
  }
  const renderMenu = () => {
    const def = kind.filters.find((d) => d.id === st.open);
    const box = $(".pk-mlist", chips);
    if (def && box) setHtml(box, menuListHtml(def));
  };

  function rowHtml(t) {
    const hidden = t.onBoard && hiddenOnBoard(t.key);
    const off = t.onBoard || !!t.otherBoard;
    const on = st.pick.has(t.key);
    const tag = t.onBoard
      ? `${ic("kanban")}${hidden ? `Hidden on the board · <button type="button" class="link-btn" data-ad-show="${esc(t.key)}">Show</button>` : "On the board"}`
      : t.otherBoard
        ? `${ic("kanban")}On ${esc(t.otherBoard)}`
        : esc(kind.tag(t));
    const open = `Open ${keyLabel(t.key)} in ${kind.app}`;
    return `<label class="pk-row ${off ? "on" : on ? "sel" : ""}"><input type="checkbox" class="pk-check" data-ad-key="${esc(t.key)}" ${off ? "disabled" : on ? "checked" : ""} aria-label="${esc(`${t.key}: ${t.summary}`)}"><span class="pk-k">${esc(
      kind.key(t)
    )}</span><span class="pk-s"><span class="pk-tx" title="${esc(t.summary)}">${esc(t.summary)}</span>${tag ? `<span class="pk-tag">${tag}</span>` : ""}</span>${kind
      .cells(t)
      .map((c) => `<span class="pk-c" title="${esc(c)}">${esc(c)}</span>`)
      .join("")}<span class="pk-when">${t.updated ? esc(ago(t.updated)) : ""}</span>${
      t.url ? `<button type="button" class="btn ghost-muted icon-xs pk-open" data-url="${esc(t.url)}" title="${esc(open)}" aria-label="${esc(open)}">${ic("external")}</button>` : "<span></span>"
    }</label>`;
  }

  function render() {
    renderChips();
    const f = st.found;
    let html = "";
    if (st.loading && !f) html = `<div class="loading sm pk-msg">${spinner()}Reading ${kind.app}…</div>`;
    else if (f && !f.search) {
      const missing = f.missing.map((k) => `<div class="pk-row bad"><span></span><span class="pk-k">${esc(k)}</span><span class="pk-s">${esc(kind.missing("with this key or link"))}</span></div>`).join("");
      html = `<div class="pk-note">${ic("link")}Keys and links: the filters do not apply.</div>${f.tickets.map(rowHtml).join("")}${missing}`;
    } else if (f && !kind.asked(f)) html = `<div class="pk-msg">${ic("filter")}Choose a filter or type words to search ${kind.app}.</div>`;
    else if (f) {
      const n = f.tickets.length;
      const head = `<div class="pk-head"><span></span>${kind.head.map((h) => `<span>${h}</span>`).join("")}<span class="pk-when">Updated</span><span></span></div>`;
      const more = `<div class="pk-more"><span>${n ? `${n}${f.more ? "+" : ""} ${kind.noun}${n === 1 && !f.more ? "" : "s"}` : `${kind.app} has no ${kind.noun} for this search.`}</span>${
        f.more ? `<button type="button" class="btn outline xs" data-ad="more" ${st.loading ? "disabled" : ""}>${st.loading ? spinner() : ""}Show ${PICK_PAGE} more</button>` : ""
      }<span class="spacer"></span>${f.jql ? `<span class="pk-jql" title="${esc(f.jql)}">${esc(f.jql)}</span>` : ""}</div>`;
      html = (n ? head + f.tickets.map(rowHtml).join("") : "") + more;
    }
    setHtml(list, html);
    const n = st.pick.size;
    setHtml(
      foot,
      `<label class="pk-lane">Lane <select class="input" id="ad-lane">${optionsHtml([...(kind.noLane ? [["", kind.noLane]] : []), ...lanes().map((l) => [l.id, esc(l.name)])], val.lane)}</select></label><span class="spacer"></span>${
        n ? `<span class="pk-count" title="${esc([...st.pick].join(", "))}">${n} checked</span>` : ""
      }<button class="btn ghost" data-ad="cancel">Cancel</button><button class="btn primary" data-ad="ok" ${n && !st.busy ? "" : "disabled"}>${st.busy ? spinner() : ic("plus")}${n > 1 ? `Add ${n} ${kind.noun}s` : "Add"}</button>`
    );
    const err = $("#ad-error", modal);
    err.textContent = st.error;
    err.classList.toggle("hidden", !st.error);
  }

  async function look() {
    const seq = ++st.seq;
    st.loading = true;
    render();
    try {
      const f = await invoke(kind.find, { board, query: st.q, limit: st.limit });
      if (seq !== st.seq) return;
      // Keys and links are what the user wants: they start checked. A search keeps the checks of tickets it still shows.
      st.pick = new Set(f.search ? [...st.pick] : [...st.pick, ...f.tickets.filter((t) => !t.onBoard && !t.otherBoard).map((t) => t.key)]);
      st.found = f;
      st.error = "";
    } catch (e) {
      if (seq !== st.seq) return;
      st.found = null;
      st.error = String(e);
    }
    st.loading = false;
    render();
  }
  /** A new search: words or filters changed. */
  function search(delay = 0) {
    st.limit = PICK_PAGE;
    clearTimeout(st.timer);
    st.timer = setTimeout(look, delay);
  }
  function setQ(change) {
    Object.assign(st.q, change);
    savePick(kind, board, st.q, st.names);
    search();
  }

  /** Includes ("in") or excludes ("out") a value. The same choice again takes it off. */
  function setValue(id, v, to) {
    const { [id]: yes, exclude } = st.q;
    const no = exclude[id];
    const add = !(to === "in" ? yes : no).includes(v);
    const rest = (list) => list.filter((x) => x !== v);
    setQ({ [id]: add && to === "in" ? [...yes, v] : rest(yes), exclude: { ...exclude, [id]: add && to === "out" ? [...no, v] : rest(no) } });
  }

  async function suggest() {
    const def = kind.filters.find((d) => d.id === st.open);
    if (!def?.suggest) return;
    const seq = ++st.suggSeq;
    try {
      const list = await kind.suggest(def.id, st.menuText, st.q);
      if (seq !== st.suggSeq || st.open !== def.id) return;
      st.sugg = list;
    } catch {
      if (seq !== st.suggSeq) return;
      st.sugg = [];
    }
    renderMenu();
  }
  function openMenu(id) {
    st.open = st.open === id ? null : id;
    st.menuText = "";
    st.sugg = null;
    render();
    const def = kind.filters.find((d) => d.id === st.open);
    if (def?.suggest) suggest();
    $(".pk-msearch input", chips)?.focus();
  }

  async function submit() {
    if (st.busy || !st.pick.size) return;
    st.busy = true;
    st.error = "";
    render();
    try {
      const res = await invoke(kind.add, { board, text: [...st.pick].join(" "), lane: val.lane });
      st.busy = false;
      closeModal(true);
      addedToast(kind, res, val.lane);
    } catch (e) {
      st.busy = false;
      st.error = String(e);
      render();
    }
  }

  modal.addEventListener("input", (e) => {
    if (e.target.id === "ad-text") {
      st.q.text = e.target.value;
      // Keys and links read at once; words wait for the user to stop typing.
      return search(kind.hasRef.test(st.q.text) && !/\s$/.test(st.q.text) ? 150 : 400);
    }
    if (e.target.dataset.field === "pk-msearch") {
      st.menuText = e.target.value;
      const def = kind.filters.find((d) => d.id === st.open);
      if (def?.suggest) {
        clearTimeout(st.suggTimer);
        st.suggTimer = setTimeout(suggest, 250);
      } else renderMenu();
    }
  });
  modal.addEventListener("change", (e) => {
    const t = e.target;
    if (t.id === "ad-lane") val.lane = t.value;
    else if (t.dataset.adKey) {
      if (t.checked) st.pick.add(t.dataset.adKey);
      else st.pick.delete(t.dataset.adKey);
      render();
    }
  });
  modal.addEventListener("click", (e) => {
    const show = e.target.closest("[data-ad-show]");
    if (show) {
      e.preventDefault();
      closeModal(true);
      return showCard(show.dataset.adShow);
    }
    const opt = e.target.closest("[data-pk-opt]");
    if (opt) {
      const def = kind.filters.find((d) => d.id === st.open);
      const v = opt.dataset.pkOpt;
      if (def.single) {
        st.open = null;
        return setQ({ [def.id]: Number(v) });
      }
      if (v === "!notDone") return setQ({ notDone: !st.q.notDone });
      st.names[`${def.id}:${v}`] = opt.dataset.pkLabel;
      return setValue(def.id, v, "in");
    }
    const not = e.target.closest("[data-pk-not]");
    if (not) {
      st.names[`${st.open}:${not.dataset.pkNot}`] = not.dataset.pkLabel;
      return setValue(st.open, not.dataset.pkNot, "out");
    }
    const clear = e.target.closest("[data-pk-clear]");
    if (clear) {
      st.open = null;
      const id = clear.dataset.pkClear;
      return setQ({ [id]: [], exclude: { ...st.q.exclude, [id]: [] }, ...(id === "statuses" ? { notDone: false } : {}) });
    }
    if (e.target.closest("[data-pk-clear-all]")) {
      st.open = null;
      return setQ(emptyPick(kind));
    }
    const chip = e.target.closest("[data-pk]");
    if (chip) {
      const def = kind.filters.find((d) => d.id === chip.dataset.pk);
      if (def.toggle) return setQ({ [def.id]: !st.q[def.id] });
      return openMenu(def.id);
    }
    const b = e.target.closest("[data-ad]");
    if (!b) return;
    if (b.dataset.ad === "close" || b.dataset.ad === "cancel") return closeModal();
    if (b.dataset.ad === "ok") return submit();
    if (b.dataset.ad === "more") {
      st.limit += PICK_PAGE;
      return look();
    }
  });
  // A click outside the open menu closes it.
  modal.addEventListener("pointerdown", (e) => {
    if (st.open && !e.target.closest(".chip-wrap")) {
      st.open = null;
      renderChips();
    }
  });
  modal.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && st.open) {
      e.stopPropagation();
      const id = st.open;
      st.open = null;
      renderChips();
      return $(`[data-pk="${id}"]`, chips)?.focus();
    }
    if (e.key === "Enter" && e.target.id === "ad-text") {
      e.preventDefault();
      // Enter searches now; a second Enter adds the checked tickets.
      if (st.found && !st.loading && st.pick.size) return submit();
      search();
    }
  });

  render();
  $("#ad-text", modal).focus();
  search();
  if (!pickOptions && kind === PICK.jira)
    invoke("jira_filter_options")
      .then((o) => {
        pickOptions = o;
        renderMenu();
      })
      .catch((e) => {
        st.optsError = String(e);
        renderMenu();
      });
}

/** The board shows, Jira or GitLab is connected, and nothing else has the keys. */
function boardTakesInput() {
  if (!(snap?.connected || snap?.gitlab) || ui.modalOpen || ui.settingsOpen || $("#board-view").classList.contains("hidden")) return false;
  const a = document.activeElement;
  return !(/INPUT|TEXTAREA|SELECT/.test(a?.tagName || "") || a?.isContentEditable);
}

/** The dialog of the board's main button: merge requests on a review board, else Jira (null: not connected). */
const mainPick = () => (mrBoard() ? snap.gitlab && PICK.gitlab : snap.connected && PICK.jira) || null;

// "A" opens the board's add dialog, like "N" makes a new task.
document.addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() !== "a" || e.ctrlKey || e.metaKey || e.altKey || !boardTakesInput() || !mainPick()) return;
  e.preventDefault();
  openAddDialog({ kind: mainPick() });
});

// A paste on the board (no text box in focus) adds the cards of the links and keys in it.
document.addEventListener("paste", (e) => {
  if (!boardTakesInput()) return;
  const text = e.clipboardData?.getData("text") || "";
  const kind = kindOfText(text);
  if (!kind) return;
  e.preventDefault();
  addFromText(kind, text);
});

// A link dropped on a lane (from the browser or an e-mail) puts the card in that lane.
{
  const linkDrag = (e) => {
    const types = [...(e.dataTransfer?.types || [])];
    return (snap?.connected || snap?.gitlab) && !ui.modalOpen && !types.includes("Files") && (types.includes("text/uri-list") || types.includes("text/plain"));
  };
  const mark = (col) => {
    document.querySelectorAll(".col.drop").forEach((c) => c !== col && c.classList.remove("drop"));
    if (!col || col.classList.contains("drop")) return;
    col.classList.add("drop");
    const head = col.querySelector(".col-h");
    if (head) head.dataset.drop = "Add here";
  };
  const board = $("#board");
  board.addEventListener("dragover", (e) => {
    if (!linkDrag(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    mark(e.target.closest(".col"));
  });
  board.addEventListener("dragleave", (e) => {
    if (!board.contains(e.relatedTarget)) mark(null);
  });
  board.addEventListener("drop", (e) => {
    if (!linkDrag(e)) return;
    e.preventDefault();
    const col = e.target.closest(".col");
    mark(null);
    const text = e.dataTransfer.getData("text/uri-list") || e.dataTransfer.getData("text/plain");
    const kind = kindOfText(text);
    if (!kind) return toast("There is no Jira ticket or merge request in this link", "", "warn");
    addFromText(kind, text, col?.dataset.col || "");
  });
}
