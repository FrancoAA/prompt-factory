"use strict";
// Many cards at once: the selection, and the bar at the bottom of the board with its actions.

/** True while cards are selected: then a click on a card selects it, or leaves it out. */
const picking = () => ui.picked.size > 0;
/** The selected cards, in the order of the board. */
const pickedKeys = () => lanes().flatMap((l) => laneCards(l.id).map((t) => t.key)).filter((k) => ui.picked.has(k));

function pickCards(keys) {
  keys.forEach((k) => ui.picked.add(k));
  ui.pickFrom = keys[keys.length - 1];
  renderBoard();
}
/** `range` (Shift): all cards from the last one that the user took to this one, in one lane. */
function pickCard(key, range = false) {
  const keys = laneCards(ticket(key)?.column).map((t) => t.key);
  const [a, b] = [keys.indexOf(ui.pickFrom), keys.indexOf(key)].sort((x, y) => x - y);
  if (range && a >= 0) return pickCards([...keys.slice(a, b + 1).filter((k) => k !== key), key]);
  if (!ui.picked.delete(key)) return pickCards([key]);
  ui.pickFrom = key;
  renderBoard();
}
function clearPicked() {
  ui.picked.clear();
  renderBoard();
}
/** A card that the board does not show leaves the selection. The board calls this before it draws. */
function keepPicked(tickets) {
  const shown = new Set(tickets.map((t) => t.key));
  for (const k of ui.picked) if (!shown.has(k)) ui.picked.delete(k);
  if (!picking()) ui.pickFrom = null;
  $("#board").classList.toggle("picking", picking());
  renderPickBar();
}

function renderPickBar() {
  if (!picking() && !ui.pickWork) {
    ui.pickMenu = false;
    return setHtml($("#pickbar"), "");
  }
  const cards = [...ui.picked].map(ticket).filter(Boolean);
  const btn = (act, icon, label, why = "") =>
    `<button class="btn ghost sm" data-pick="${act}" ${ui.pickWork || why ? "disabled" : ""} title="${esc(why)}" ${act === "move" ? `aria-haspopup="menu" aria-expanded="${ui.pickMenu}"` : ""}>${ic(icon)}<span>${label}</span></button>`;
  const menu = ui.pickMenu
    ? `<div class="menu pick-menu" role="menu" aria-label="Move to">${lanes()
        .map((l) => `<button role="menuitem" class="compact" data-pick-lane="${esc(l.id)}" ${cards.every((t) => t.column === l.id) ? "disabled" : ""}>${ic(isApLane(l.id) ? "pilot" : laneIcon(l))}<b>${esc(l.name)}</b></button>`)
        .join("")}</div>`
    : "";
  setHtml(
    $("#pickbar"),
    `<div class="pickbar" role="toolbar" aria-label="Selected cards"><b role="status">${ui.pickWork ? `${spinner()}${esc(ui.pickWork)}` : `${ui.picked.size} selected`}</b>
      <span class="menu-wrap">${btn("move", "arrowRight", "Move to…")}${menu}</span>
      ${btn("start", "play", ui.picked.size === 1 ? "Start agent" : "Start agents", snap.t3Online ? (cards.some(canStart) ? "" : NO_START) : "T3 Code is not running")}
      ${btn("remove", "trash", "Remove")}
      <button class="btn ghost-muted icon-sm" data-pick="clear" ${ui.pickWork ? "disabled" : ""} title="Clear the selection (Esc)" aria-label="Clear the selection">${ic("x")}</button></div>`
  );
}
function openPickMenu(open) {
  ui.pickMenu = open;
  renderPickBar();
  $(open ? "#pickbar [role=menuitem]:not([disabled])" : '#pickbar [data-pick="move"]')?.focus();
}
$("#pickbar").addEventListener("click", (e) => {
  const to = e.target.closest("[data-pick-lane]")?.dataset.pickLane;
  if (to) {
    ui.pickMenu = false;
    return moveMany(pickedKeys(), to);
  }
  const act = e.target.closest("[data-pick]")?.dataset.pick;
  if (act === "move") openPickMenu(!ui.pickMenu);
  if (act === "start") startPicked();
  if (act === "remove") removePicked();
  if (act === "clear") clearPicked();
});
document.addEventListener("pointerdown", (e) => {
  if (!ui.pickMenu || e.target.closest("#pickbar .menu-wrap")) return;
  ui.pickMenu = false;
  renderPickBar();
});

/**
 * Runs `fn` for each card, one after the other; the bar shows the progress.
 * The cards that failed stay selected. Returns the cards that worked.
 */
async function eachCard(keys, doing, failed, fn) {
  const good = [];
  const bad = [];
  let why = "";
  for (const key of keys) {
    ui.pickWork = `${doing} ${good.length + bad.length + 1} of ${keys.length}…`;
    renderPickBar();
    try {
      applySnapshot(await fn(key));
      good.push(key);
    } catch (err) {
      bad.push(key);
      why ||= String(err);
    }
  }
  ui.pickWork = "";
  ui.picked = new Set(bad);
  renderBoard();
  if (bad.length) toast(`${failed} ${bad.length === 1 ? keyLabel(bad[0]) : plural(bad.length, "card")}`, why, "error");
  return good;
}

/** The cards that the board holds where Jira's status does not put them. */
const notInJira = (keys) => keys.map(ticket).filter((t) => t?.hold && !t.hold.unsynced && !t.hold.fits);
async function moveInJira(keys) {
  const good = await eachCard(keys, "Moving in Jira:", "Could not move in Jira:", (key) => invoke("retry_hold", { key }));
  const apart = notInJira(good);
  if (apart.length) toast(`Jira did not move ${plural(apart.length, "card")}`, apart[0].hold.reason, "warn");
  else if (good.length) toast(`${plural(good.length, "card")} moved in Jira`, "", "good");
}
/** `before`: the place in Autopilot's lane, when that has the user's order (see `dropPlace`). */
async function moveMany(keys, to, before = null) {
  if (ui.pickWork) return renderBoard();
  const target = lane(to);
  const cards = keys.map(ticket).filter((t) => t && (before != null || t.column !== to));
  const start = cards.filter((t) => dropDoes(t.key, t.column, target) === "start");
  renderBoard();
  // The cards that the lane starts an agent on move when the agent starts.
  if (start.length && !(await startMany(start, to))) return;
  const move = cards.filter((t) => !start.includes(t)).map((t) => t.key);
  if (!move.length) return;
  const good = await eachCard(move, "Moving", "Could not move", (key) =>
    ticket(key)?.column === to ? invoke("order_cards", { keys: [key], before }) : invoke("move_ticket", { key, lane: to, before })
  );
  if (!good.length) return;
  const apart = notInJira(good);
  const boardOnly = apart.filter((t) => t.hold.boardOnly).map((t) => t.key);
  const title = `${plural(good.length, "card")} moved to ${target.name}`;
  if (boardOnly.length)
    toast(title, "On the board only. Jira did not change.", "", { action: { label: "Move in Jira too", run: () => moveInJira(boardOnly) } });
  else toast(title, apart.length ? `Jira did not follow ${plural(apart.length, "card")}.` : "", apart.length ? "warn" : "good");
}

/** The first run of a ticket needs no start dialog. A new run does: it can continue the old work. */
const canStart = (t) => !runAny(t.key) && !isMrCard(t) && !cardWorks(t);
const NO_START = "These cards had an agent, or are merge requests. Start them one at a time.";

/** Asks one time, then starts an agent on each card that can start. `to`: the lane of a drop. False: the user said no. */
async function startMany(cards, to = null) {
  const keys = cards.filter(canStart).map((t) => t.key);
  if (!snap.t3Online || !keys.length) {
    toast("Could not start the agents", snap.t3Online ? NO_START : "T3 Code is not running.", "warn");
    return false;
  }
  const stay = cards.length - keys.length;
  const ok = await confirmDialog({
    title: `Start ${plural(keys.length, "agent")}?`,
    text: `${harnessLabel(snap.config.agents.implement) || "The default agent"} works on each card and finds the repository.${stay === 1 ? " 1 card stays: it had an agent, or is a merge request." : stay ? ` ${stay} cards stay: they had an agent, or are merge requests.` : ""}`,
    ok: `Start ${plural(keys.length, "agent")}`,
  });
  if (!ok) return false;
  const good = await eachCard(keys, "Starting", "Could not start", (key) => invoke("start_agent", { key, lane: to }));
  if (good.length) toast(`${plural(good.length, "agent")} started`, "", "good");
  return true;
}
const startPicked = () => !ui.pickWork && startMany(pickedKeys().map(ticket));

async function removePicked() {
  const keys = pickedKeys();
  if (ui.pickWork) return;
  if (keys.every((k) => cardWorks(ticket(k)))) return toast("An agent is at work on these cards", "Stop it in T3 Code first.", "warn");
  await removeCards(keys, (n) => `${plural(n, "card")} removed from the board`);
  clearPicked();
}
