// Add from Jira: the user picks the Jira tickets of the board, from links or
// keys (typed, pasted on the board or dropped on a lane) or from a Jira search
// with filters. The board shows only these tickets (and the ones that an
// agent works on there).
// Loaded after app.js; uses its helpers (invoke, openModal, esc, ic, toast…).

/** A quick test before the backend reads the keys: the text has something like a Jira key. */
const HAS_KEY = /(^|[^A-Za-z0-9_])[A-Za-z][A-Za-z0-9_]+-[1-9]\d*(?![A-Za-z0-9_])/;

/** "AP-1", "AP-1 and AP-2", "AP-1, AP-2 and AP-3", "5 tickets". */
function keyList(keys) {
  if (keys.length > 3) return `${keys.length} tickets`;
  return keys.length < 2 ? keys.join("") : `${keys.slice(0, -1).join(", ")} and ${keys.at(-1)}`;
}

/** The toast after an add. `lane`: the lane id, empty for the lane of the Jira status. */
function addedToast(res, lane) {
  const to = lane ? lanes().find((l) => l.id === lane)?.name : "";
  const notes = [];
  if (res.missing.length) notes.push(`Jira has no ticket ${keyList(res.missing)}, or you cannot see it.`);
  notes.push(...res.problems);
  const show = res.added[0] || res.already[0];
  const action = show ? { label: "Show", run: () => showCard(show) } : null;
  const kind = res.problems.length || res.missing.length ? "warn" : "good";
  if (res.added.length) return toast(`Added ${keyList(res.added)} to ${to || "the board"}`, notes.join(" "), kind, { action });
  if (res.already.length)
    return toast(lane ? `Moved ${keyList(res.already)} to ${to}` : `${keyList(res.already)} ${res.already.length === 1 ? "is" : "are"} on the board already`, notes.join(" "), kind, { action });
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

/** Puts the tickets of the keys and links in the text on the board (a paste or a drop). */
async function addFromText(text, lane = "") {
  try {
    const res = await invoke("add_jira_tickets", { board: curBoard().id, text, lane });
    addedToast(res, lane);
  } catch (e) {
    toast("Could not add from Jira", e, "error");
  }
}

/** A ticket that the board has, but that the search or the project list hides. */
const hiddenOnBoard = (key) => !!ticket(key) && !visibleTickets().some((t) => t.key === key);

/** The values of the dialog's filter menus (projects, statuses, types, priorities), read once. */
let pickOptions = null;

const DAYS = [[0, "Any time"], [7, "Last 7 days"], [30, "Last 30 days"], [90, "Last 90 days"], [180, "Last 6 months"]];
/**
 * The dialog's filters. They search Jira. `list`: the menu's values as
 * [value, label]; `suggest`: Jira suggests the values while the user types.
 */
const PICK_FILTERS = [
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
const PICK_LISTS = ["projects", "statuses", "types", "priorities", "assignees", "labels", "components"];
/** The first search of a board: my tickets that are not done. */
const PICK_DEFAULT = { assignees: ["currentUser()"], notDone: true };
const PICK_PAGE = 50;

/** The dialog's last filters for a board (not the words), and the names of the values. */
function savedPick(board) {
  let v = null;
  try {
    v = JSON.parse(localStorage.getItem(`pf.addFromJira.${board}`) || "null");
  } catch {}
  const q = { ...(v?.q || PICK_DEFAULT) };
  for (const k of PICK_LISTS) q[k] = Array.isArray(q[k]) ? q[k] : [];
  return { q: { ...q, text: "", notDone: !!q.notDone, sprint: !!q.sprint, updatedDays: q.updatedDays || 0, createdDays: q.createdDays || 0 }, names: v?.names || {} };
}
function savePick(board, q, names) {
  // Only the names of chosen values: the list stays small.
  const keep = Object.fromEntries(Object.entries(names).filter(([k]) => PICK_LISTS.some((l) => k.startsWith(`${l}:`) && q[l].includes(k.slice(l.length + 1)))));
  try {
    localStorage.setItem(`pf.addFromJira.${board}`, JSON.stringify({ q: { ...q, text: "" }, names: keep }));
  } catch {}
}
const pickCount = (q) => PICK_LISTS.filter((k) => q[k].length).length + (q.notDone && !q.statuses.length ? 1 : 0) + (q.sprint ? 1 : 0) + (q.updatedDays ? 1 : 0) + (q.createdDays ? 1 : 0);

/** Opens the Add from Jira dialog. `lane`: the lane of the new cards (from a lane menu). */
function openAddDialog({ lane = "" } = {}) {
  const board = curBoard().id;
  const saved = savedPick(board);
  const st = { q: saved.q, names: saved.names, busy: false, loading: false, found: null, limit: PICK_PAGE, pick: new Set(), error: "", seq: 0, timer: 0, open: null, menuText: "", sugg: null, suggSeq: 0, suggTimer: 0, optsError: "" };
  const val = { lane: lane && lanes().some((l) => l.id === lane) ? lane : "" };
  const modal = openModal(
    `<div class="mh"><div><h2>Add from Jira</h2><p>Find tickets in Jira, check them, and add them to the board.</p></div><button class="btn ghost-muted icon-sm" data-ad="close" aria-label="Close" title="Close">${ic("x")}</button></div>
    <div class="mb pk-body">
      <div class="pk-tools">
        <div class="pk-search">${ic("search")}<input class="input" id="ad-text" placeholder="Words, ticket keys or links" autocomplete="off" spellcheck="false" aria-label="Words, ticket keys or links"></div>
        <div class="pk-chips" id="pk-chips" role="toolbar" aria-label="Jira filters"></div>
      </div>
      <div class="pk-list" id="ad-list" aria-live="polite"></div>
    </div>
    <div id="ad-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf" id="ad-foot"></div>`,
    { guard: () => (st.pick.size && !st.busy ? "Close without adding the tickets?" : null) }
  );
  modal.classList.add("pick");
  const chips = $("#pk-chips", modal);
  const list = $("#ad-list", modal);
  const foot = $("#ad-foot", modal);
  const keysMode = () => st.found && !st.found.search;

  const nameOf = (id, v) => st.names[`${id}:${v}`] || PICK_FILTERS.find((d) => d.id === id)?.fixed?.find(([x]) => x === v)?.[1] || v;
  /** The chip's text: the filter name, or its values. */
  function chipText(def) {
    const q = st.q;
    if (def.single) return q[def.id] ? `${def.label}: ${def.single.find(([v]) => v === q[def.id])?.[1].replace("Last ", "") || q[def.id]}` : def.label;
    const vals = [...(def.id === "statuses" && q.notDone ? ["Not done"] : []), ...q[def.id].map((v) => (def.id === "projects" ? v : nameOf(def.id, v)))];
    if (!vals.length) return def.label;
    return `${def.label}: ${vals.length === 1 ? vals[0] : `${vals.length} selected`}`;
  }
  const isOn = (def) => (def.toggle ? st.q[def.id] : def.single ? !!st.q[def.id] : st.q[def.id].length > 0 || (def.id === "statuses" && st.q.notDone));

  /** The values of the open menu: [value, label, checked]. */
  function menuValues(def) {
    const q = st.q;
    const text = st.menuText.trim().toLowerCase();
    if (def.single) return def.single.map(([v, l]) => [String(v), l, q[def.id] === v]);
    let vals = [];
    if (def.list) vals = pickOptions ? def.list(pickOptions) : [];
    else vals = [...(def.fixed || []), ...(st.sugg || []).map((c) => [c.value, c.label])];
    const checked = (v) => (v === "!notDone" ? q.notDone : q[def.id].includes(v));
    // The chosen values first, then the others; a typed text narrows the lists that Jira does not suggest.
    const chosen = q[def.id].filter((v) => !vals.some(([x]) => x === v)).map((v) => [v, nameOf(def.id, v)]);
    let out = [...chosen, ...vals].map(([v, l, k]) => [v, l, checked(v), k]);
    if (text && !def.suggest) out = out.filter(([v, l]) => l.toLowerCase().includes(text) || v.toLowerCase().includes(text));
    const seen = new Set();
    return out.filter(([v]) => !seen.has(v) && seen.add(v)).sort((a, b) => b[2] - a[2]);
  }

  function menuListHtml(def) {
    if (def.list && !pickOptions) return `<div class="fempty">${st.optsError ? esc(st.optsError) : `${spinner()}Reading Jira…`}</div>`;
    if (def.suggest && st.sugg === null && !def.fixed) return `<div class="fempty">${spinner()}Reading Jira…</div>`;
    const vals = menuValues(def).slice(0, 200);
    const radio = !!def.single;
    const rows = vals
      .map(
        ([v, l, on]) =>
          `<button type="button" role="${radio ? "menuitemradio" : "menuitemcheckbox"}" aria-checked="${on}" data-pk-opt="${esc(v)}" data-pk-label="${esc(l)}"><span class="box">${on ? ic("check") : ""}</span><span class="lbl">${esc(l)}</span></button>`
      )
      .join("");
    const clear = !radio && isOn(def) ? `<div class="sep"></div><button type="button" data-pk-clear="${def.id}"><span class="box"></span><span class="lbl">Clear ${esc(def.label.toLowerCase())}</span></button>` : "";
    return (rows || `<div class="fempty">${def.suggest && st.menuText.trim() ? "Jira has no match." : def.suggest ? "Type to search." : "No values."}</div>`) + clear;
  }

  function renderChips() {
    const n = pickCount(st.q);
    setHtml(
      chips,
      PICK_FILTERS.map((def) => {
        if (def.toggle)
          return `<button type="button" class="chip ${st.q[def.id] ? "on" : ""}" data-pk="${def.id}" aria-pressed="${st.q[def.id]}">${ic(def.icon)}${esc(def.label)}</button>`;
        const open = st.open === def.id;
        const search = open && (def.find || def.suggest) ? `<div class="pk-msearch">${ic("search")}<input class="input" data-field="pk-msearch" placeholder="${def.suggest ? "Search Jira" : "Find"}" value="${esc(st.menuText)}" autocomplete="off" spellcheck="false" aria-label="Find a value"></div>` : "";
        return `<div class="chip-wrap"><button type="button" class="chip ${isOn(def) ? "on" : ""}" data-pk="${def.id}" aria-haspopup="menu" aria-expanded="${open}">${ic(def.icon)}<span class="tx">${esc(chipText(def))}</span>${ic("chevronDown", "chev")}</button>${
          open ? `<div class="menu fmenu pk-menu" role="menu" aria-label="${esc(def.label)}">${search}<div class="pk-mlist">${menuListHtml(def)}</div></div>` : ""
        }</div>`;
      }).join("") + (n ? `<button type="button" class="btn ghost-muted xs" data-pk-clear-all>Clear all</button>` : "")
    );
    chips.classList.toggle("off", !!keysMode());
  }
  const renderMenu = () => {
    const def = PICK_FILTERS.find((d) => d.id === st.open);
    const box = $(".pk-mlist", chips);
    if (def && box) setHtml(box, menuListHtml(def));
  };

  function rowHtml(t) {
    const hidden = t.onBoard && hiddenOnBoard(t.key);
    const on = st.pick.has(t.key);
    const tag = t.onBoard
      ? `<span class="pk-tag">${ic("kanban")}${hidden ? `Hidden on the board · <button type="button" class="link-btn" data-ad-show="${esc(t.key)}">Show</button>` : "On the board"}</span>`
      : "";
    return `<label class="pk-row ${t.onBoard ? "on" : on ? "sel" : ""}"><input type="checkbox" class="pk-check" data-ad-key="${esc(t.key)}" ${t.onBoard ? "disabled" : on ? "checked" : ""} aria-label="${esc(`${t.key}: ${t.summary}`)}"><span class="pk-k">${esc(
      t.key
    )}</span><span class="pk-s"><span class="pk-tx" title="${esc(t.summary)}">${esc(t.summary)}</span>${tag}</span><span class="pk-c">${esc(t.issueType)}</span><span class="pk-c">${esc(t.status)}</span><span class="pk-c">${esc(
      t.assignee || "Unassigned"
    )}</span><span class="pk-when">${t.updated ? esc(ago(t.updated)) : ""}</span></label>`;
  }

  function render() {
    renderChips();
    const f = st.found;
    let html = "";
    if (st.loading && !f) html = `<div class="loading sm pk-msg">${spinner()}Reading Jira…</div>`;
    else if (f && !f.search) {
      const missing = f.missing.map((k) => `<div class="pk-row bad"><span></span><span class="pk-k">${esc(k)}</span><span class="pk-s">Jira has no ticket with this key, or you cannot see it.</span></div>`).join("");
      html = `<div class="pk-note">${ic("link")}Keys and links: the filters do not apply.</div>${f.tickets.map(rowHtml).join("")}${missing}`;
    } else if (f && !f.jql) html = `<div class="pk-msg">${ic("filter")}Choose a filter or type words to search Jira.</div>`;
    else if (f) {
      const n = f.tickets.length;
      const head = `<div class="pk-head"><span></span><span>Key</span><span>Summary</span><span>Type</span><span>Status</span><span>Assignee</span><span class="pk-when">Updated</span></div>`;
      const more = `<div class="pk-more"><span>${n ? `${n}${f.more ? "+" : ""} ticket${n === 1 && !f.more ? "" : "s"}` : "Jira has no ticket for this search."}</span>${
        f.more ? `<button type="button" class="btn outline xs" data-ad="more" ${st.loading ? "disabled" : ""}>${st.loading ? spinner() : ""}Show ${PICK_PAGE} more</button>` : ""
      }<span class="spacer"></span><span class="pk-jql" title="${esc(f.jql)}">${esc(f.jql)}</span></div>`;
      html = (n ? head + f.tickets.map(rowHtml).join("") : "") + more;
    }
    setHtml(list, html);
    const n = st.pick.size;
    setHtml(
      foot,
      `<label class="pk-lane">Lane <select class="input" id="ad-lane">${optionsHtml([["", "Same as the Jira status"], ...lanes().map((l) => [l.id, esc(l.name)])], val.lane)}</select></label><span class="spacer"></span>${
        n ? `<span class="pk-count" title="${esc([...st.pick].join(", "))}">${n} checked</span>` : ""
      }<button class="btn ghost" data-ad="cancel">Cancel</button><button class="btn primary" data-ad="ok" ${n && !st.busy ? "" : "disabled"}>${st.busy ? spinner() : ic("plus")}${n > 1 ? `Add ${n} tickets` : "Add"}</button>`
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
      const f = await invoke("jira_find", { board, query: st.q, limit: st.limit });
      if (seq !== st.seq) return;
      // Keys and links are what the user wants: they start checked. A search keeps the checks of tickets it still shows.
      st.pick = new Set(f.search ? [...st.pick] : [...st.pick, ...f.tickets.filter((t) => !t.onBoard).map((t) => t.key)]);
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
    savePick(board, st.q, st.names);
    search();
  }

  async function suggest() {
    const def = PICK_FILTERS.find((d) => d.id === st.open);
    if (!def?.suggest) return;
    const seq = ++st.suggSeq;
    try {
      const list = await invoke("jira_suggest", { field: def.id, text: st.menuText });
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
    const def = PICK_FILTERS.find((d) => d.id === st.open);
    if (def?.suggest) suggest();
    $(".pk-msearch input", chips)?.focus();
  }

  async function submit() {
    if (st.busy || !st.pick.size) return;
    st.busy = true;
    st.error = "";
    render();
    try {
      const res = await invoke("add_jira_tickets", { board, text: [...st.pick].join(" "), lane: val.lane });
      st.busy = false;
      closeModal(true);
      addedToast(res, val.lane);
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
      return search(HAS_KEY.test(st.q.text) && !/\s$/.test(st.q.text) ? 150 : 400);
    }
    if (e.target.dataset.field === "pk-msearch") {
      st.menuText = e.target.value;
      const def = PICK_FILTERS.find((d) => d.id === st.open);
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
      const def = PICK_FILTERS.find((d) => d.id === st.open);
      const v = opt.dataset.pkOpt;
      if (def.single) {
        st.open = null;
        return setQ({ [def.id]: Number(v) });
      }
      if (v === "!notDone") return setQ({ notDone: !st.q.notDone });
      st.names[`${def.id}:${v}`] = opt.dataset.pkLabel;
      const cur = st.q[def.id];
      return setQ({ [def.id]: cur.includes(v) ? cur.filter((x) => x !== v) : [...cur, v] });
    }
    const clear = e.target.closest("[data-pk-clear]");
    if (clear) {
      st.open = null;
      return setQ(clear.dataset.pkClear === "statuses" ? { statuses: [], notDone: false } : { [clear.dataset.pkClear]: [] });
    }
    if (e.target.closest("[data-pk-clear-all]")) {
      st.open = null;
      return setQ({ ...Object.fromEntries(PICK_LISTS.map((k) => [k, []])), notDone: false, sprint: false, updatedDays: 0, createdDays: 0 });
    }
    const chip = e.target.closest("[data-pk]");
    if (chip) {
      const def = PICK_FILTERS.find((d) => d.id === chip.dataset.pk);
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
  if (!pickOptions)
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

/** The board shows, Jira is connected, and nothing else has the keys. */
function boardTakesInput() {
  if (!snap?.connected || ui.modalOpen || ui.settingsOpen || $("#board-view").classList.contains("hidden")) return false;
  const a = document.activeElement;
  return !(/INPUT|TEXTAREA|SELECT/.test(a?.tagName || "") || a?.isContentEditable);
}

// "A" opens Add from Jira, like "N" makes a new task.
document.addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() !== "a" || e.ctrlKey || e.metaKey || e.altKey || !boardTakesInput()) return;
  e.preventDefault();
  openAddDialog();
});

// A paste on the board (no text box in focus) adds the tickets of the links and keys in it.
document.addEventListener("paste", (e) => {
  if (!boardTakesInput()) return;
  const text = e.clipboardData?.getData("text") || "";
  if (!HAS_KEY.test(text)) return;
  e.preventDefault();
  addFromText(text);
});

// A link dropped on a lane (from the browser or an e-mail) puts the ticket in that lane.
{
  const linkDrag = (e) => {
    const types = [...(e.dataTransfer?.types || [])];
    return snap?.connected && !ui.modalOpen && !types.includes("Files") && (types.includes("text/uri-list") || types.includes("text/plain"));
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
    if (!HAS_KEY.test(text)) return toast("There is no Jira ticket in this link", "", "warn");
    addFromText(text, col?.dataset.col || "");
  });
}
