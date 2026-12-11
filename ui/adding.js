// Add from Jira: put Jira tickets on the board by hand, from links or keys
// (typed, pasted on the board or dropped on a lane) or from a Jira search.
// The board's query and filters do not apply to these cards.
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

/** Opens the card, also when the board's filters hide it. */
function showCard(key) {
  if (ticket(key)) ui.keep.add(key);
  renderBoard();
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

/** A ticket that the board has, but that the filters, the search or the project list hide. */
const hiddenOnBoard = (key) => !!ticket(key) && !visibleTickets().some((t) => t.key === key);

/** Opens the Add from Jira dialog. `lane`: the lane of the new cards (from a lane menu). */
function openAddDialog({ lane = "" } = {}) {
  const st = { text: "", busy: false, loading: false, found: null, pick: new Set(), error: "", seq: 0, timer: 0 };
  const val = { lane: lane && lanes().some((l) => l.id === lane) ? lane : "" };
  const modal = openModal(
    `${modalHead("Add from Jira", "Paste ticket links or keys, or search Jira by words.", 'data-ad="close"')}
    <div class="mb"><div class="stack">
      <div class="field"><input class="input" id="ad-text" placeholder="AP-123, a ticket link, or words" autocomplete="off" spellcheck="false" aria-label="Ticket links, keys or words"></div>
      <div id="ad-list" aria-live="polite"></div>
      <div class="field"><label for="ad-lane">Lane</label><select class="input" id="ad-lane">${optionsHtml(
        [["", "Same as the Jira status"], ...lanes().map((l) => [l.id, esc(l.name)])],
        val.lane
      )}</select></div>
    </div></div>
    <div id="ad-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf" id="ad-foot"></div>`,
    { guard: () => (st.pick.size && !st.busy ? "Close without adding the tickets?" : null) }
  );
  const list = $("#ad-list", modal);
  const foot = $("#ad-foot", modal);

  function rowHtml(t) {
    const hidden = t.onBoard && hiddenOnBoard(t.key);
    const state = t.onBoard
      ? `<span class="ad-on">${hidden ? `Hidden by your filters · <button class="link-btn" data-ad-show="${esc(t.key)}">Show</button>` : "On the board"}</span>`
      : `<span class="ad-st">${esc(t.status)}</span>`;
    return `<label class="ad-row ${t.onBoard ? "off" : ""}"><input type="checkbox" data-ad-key="${esc(t.key)}" ${t.onBoard ? "disabled" : st.pick.has(t.key) ? "checked" : ""}><span class="ad-k">${esc(t.key)}</span><span class="ad-s" title="${esc(t.summary)}">${esc(t.summary)}</span>${state}</label>`;
  }

  function render() {
    const f = st.found;
    let html = "";
    if (st.loading && !f) html = `<div class="loading sm">${spinner()}Reading Jira…</div>`;
    else if (f) {
      const rows = f.tickets.map(rowHtml).join("");
      const missing = f.missing.map((k) => `<div class="ad-row bad"><span></span><span class="ad-k">${esc(k)}</span><span class="ad-s">Jira has no ticket with this key, or you cannot see it.</span><span></span></div>`).join("");
      if (f.search) {
        const n = f.tickets.length;
        html = `<div class="ad-sec">${st.loading ? spinner() : ""}Jira search · ${n ? `${n} ticket${n === 1 ? "" : "s"}` : "no tickets"}</div>${n ? `<div class="ad-list">${rows}</div>` : ""}`;
      } else if (rows || missing) html = `<div class="ad-list">${rows}${missing}</div>`;
    }
    setHtml(list, html);
    const n = st.pick.size;
    setHtml(
      foot,
      `<span class="spacer"></span><button class="btn ghost" data-ad="cancel">Cancel</button><button class="btn primary" data-ad="ok" ${n && !st.busy ? "" : "disabled"}>${st.busy ? spinner() : ic("plus")}${
        n > 1 ? `Add ${n} tickets` : "Add"
      }</button>`
    );
    const err = $("#ad-error", modal);
    err.textContent = st.error;
    err.classList.toggle("hidden", !st.error);
  }

  async function look() {
    const text = st.text.trim();
    const seq = ++st.seq;
    if (!text) {
      st.found = null;
      st.loading = false;
      st.pick.clear();
      return render();
    }
    st.loading = true;
    render();
    try {
      const f = await invoke("jira_lookup", { board: curBoard().id, text });
      if (seq !== st.seq) return;
      st.found = f;
      st.error = "";
      // Keys and links are what the user wants: they start checked. Search results start empty.
      st.pick = new Set(f.search ? [...st.pick].filter((k) => f.tickets.some((t) => t.key === k && !t.onBoard)) : f.tickets.filter((t) => !t.onBoard).map((t) => t.key));
    } catch (e) {
      if (seq !== st.seq) return;
      st.found = null;
      st.pick.clear();
      st.error = String(e);
    }
    st.loading = false;
    render();
  }

  async function submit() {
    if (st.busy || !st.pick.size) return;
    st.busy = true;
    st.error = "";
    render();
    try {
      const res = await invoke("add_jira_tickets", { board: curBoard().id, text: [...st.pick].join(" "), lane: val.lane });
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
    if (e.target.id !== "ad-text") return;
    st.text = e.target.value;
    clearTimeout(st.timer);
    // Keys and links read at once; words wait for the user to stop typing.
    st.timer = setTimeout(look, HAS_KEY.test(st.text) && !/\s$/.test(st.text) ? 150 : 400);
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
    const b = e.target.closest("[data-ad]");
    if (!b) return;
    if (b.dataset.ad === "close" || b.dataset.ad === "cancel") return closeModal();
    if (b.dataset.ad === "ok") return submit();
  });
  modal.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && e.target.id === "ad-text") {
      e.preventDefault();
      // Enter reads the text now; a second Enter adds the checked tickets.
      if (st.found && !st.loading && st.pick.size) return submit();
      clearTimeout(st.timer);
      look();
    }
  });

  render();
  $("#ad-text", modal).focus();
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
