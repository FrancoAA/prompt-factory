"use strict";
// The board: lanes, cards, drag and drop, and the keyboard.

/** The board's cards that the project list and the search show. */
function visibleTickets() {
  return boardTickets().filter((t) => (ui.project === "all" || t.projectKey === ui.project) && (!ui.search || `${t.key} ${t.summary}`.toLowerCase().includes(ui.search)));
}

const ROLE_ICON = { new: "circleDashed", work: "circleHalf", qa: "shield", done: "checkCircle" };
const laneIcon = (l, list, b = curBoard()) => ROLE_ICON[laneRole(l, b)] || (l.actions?.length ? stepInfo(l.actions[0].action, list).icon : "circle");

/** What a drop on the lane does for a card from `from`, shown in the lane head during a drag. */
function dropHint(l, from) {
  const steps = stepsFrom(l, from);
  if (!steps.length) return `Move to ${l.name}`;
  const first = stepInfo(steps[0].action).hint || `Move to ${l.name}`;
  return steps.length > 1 ? `${first} + ${steps.length - 1} more` : first;
}
const waits = (t) => needsYou(run(t.key));

/** True for the lane that Autopilot starts cards from. */
const isApLane = (id) => !!curBoard().autopilot?.pickUp && curBoard().autopilot.fromLane === id && apLaneOk(curBoard(), id);
/** True when the user set the order of Autopilot's lane. */
const myOrder = () => curBoard().autopilot?.order === "manual";
/** The lane's cards that show, from top to bottom. */
function laneCards(id) {
  const list = visibleTickets().filter((t) => t.column === id);
  if (isApLane(id)) {
    const order = apOrder();
    const at = (t) => (order.includes(t.key) ? order.indexOf(t.key) : order.length);
    return list.sort((a, b) => at(a) - at(b));
  }
  // Tickets that wait for you go to the top of their column, the oldest wait first.
  return [...list.filter(waits).sort((a, b) => String(run(a.key).phaseSince).localeCompare(String(run(b.key).phaseSince))), ...list.filter((t) => !waits(t))];
}

function renderBoard() {
  const tickets = visibleTickets();
  const board = $("#board");
  keepPicked(tickets);
  // No match for the search: one message for the whole board.
  if (!tickets.length && boardTickets().length && ui.search) {
    board.classList.add("is-empty");
    setHtml(board, `<div class="board-empty">${ic("search")}<b>No tickets match “${esc(clip(ui.search, 40))}”</b><span>${boardTickets().length} tickets are on the board.</span><button class="btn outline sm" data-clear-search="1">Clear search</button></div>`);
    return;
  }
  // No card yet: the board shows the cards that the user adds. A review board
  // with sources waits for their first read.
  const review = mrBoard();
  const ready = review ? !snap.starting && (!snap.gitlab || !curBoard().sources?.length || gitlabReads().length) : snap.connected && snap.lastSync;
  if (!boardTickets().length && ready) {
    board.classList.add("is-empty");
    const [icon, title, text] = !review
      ? ["kanban", "This board has no tickets yet", "Add the Jira tickets that you want to work on."]
      : snap.gitlab
        ? ["gitMerge", "No merge requests yet", "Choose the GitLab merge requests that you want to review."]
        : ["gitMerge", "GitLab is not connected", "This board shows GitLab merge requests. Connect GitLab to add them."];
    setHtml(
      board,
      `<div class="board-empty">${ic(icon)}<b>${title}</b><span>${text}</span><div class="board-empty-acts">${addCardsBtn("sm")}<button class="btn outline sm" data-new-task>${ic("pencil")}New task</button></div></div>`
    );
    return;
  }
  board.classList.remove("is-empty");
  const all = lanes();
  board.style.setProperty("--lanes", String(all.length));
  const html = all.map((c, i) => {
    const list = laneCards(c.id);
    const cards = list.map(cardHtml).join("");
    // Autopilot's lane: the user drags cards in, Autopilot starts them.
    const apLane = isApLane(c.id);
    let empty = "";
    if (!list.length) {
      const [icon, text] =
        c.id === lanes()[0]?.id && !boardTickets().length && !snap.connected
          ? ["plus", "No tasks yet. Click New task, or press N."]
          : apLane
            ? ["pilot", "Nothing waits for Autopilot"]
            : hasStep(c, "startAgent")
            ? ["play", "Drag a ticket here to start an agent"]
            : hasStep(c, "startQa")
              ? ["shield", qaLaneOf(curBoard()) === c.id && laneTarget(curBoard(), curBoard().automation?.afterAgent, agentLaneOf(curBoard())) === c.id ? "Tickets come here when an agent finishes" : "Drag a ticket here to start QA"]
              : [laneIcon(c), review ? "No cards" : "No tickets"];
      empty = `<div class="col-empty">${ic(icon)}<span>${text}</span></div>`;
    }
    const open = ui.laneMenu === c.id;
    const clear = open && all.length > 1 && c.id === doneLaneOf(curBoard()) ? clearable(c.id).length : 0;
    const item = (act, icon, label, danger = false) =>
      `<button role="menuitem" class="compact ${danger ? "danger" : ""}" data-lane-act="${act}" data-lane="${esc(c.id)}">${ic(icon)}<b>${label}</b></button>`;
    const menu = open
      ? `<div class="menu lane-menu" role="menu" aria-label="${esc(c.name)} lane">${item("new-task", "plus", "New task here…")}${snap.gitlab ? item("add-mrs", "gitMerge", "Add merge requests…") : ""}${snap.connected ? item("add-jira", "link", "Add from Jira…") : ""}<div class="sep"></div>${list.length ? item("select", "checkCircle", `Select all cards (${list.length})`) : ""}${clear ? item("clear", "x", `Clear done cards (${clear})`) : ""}${list.length ? `<div class="sep"></div>` : ""}${item("edit", "pencil", "Edit lane…")}${i > 0 ? item("left", "chevronLeft", "Move left") : ""}${
          i < all.length - 1 ? item("right", "chevronRight", "Move right") : ""
        }${all.length > 1 ? `<div class="sep"></div>${item("delete", "trash", "Delete lane", true)}` : ""}</div>`
      : "";
    return `<section class="col${apLane ? " ap-lane" : ""}" data-col="${esc(c.id)}" data-role="${laneRole(c)}" aria-label="${esc(c.name)}">
      <div class="col-h" data-drop="${esc(dropHint(c))}">${ic(apLane ? "pilot" : laneIcon(c))}<span class="col-name" title="${esc(c.name)}">${esc(c.name)}</span><span class="count">${list.length}</span>
        <span class="col-tools"><button class="btn ghost-muted icon-xs lane-btn" data-lane-menu="${esc(c.id)}" aria-label="${esc(c.name)} lane actions" title="Lane actions" aria-haspopup="menu" aria-expanded="${open}">${ic("more")}</button>${menu}</span></div>
      ${apLane ? `<div class="ap-lane-hint">${ic("pilot")}<span>Autopilot starts these ${myOrder() ? "from top to bottom" : curBoard().autopilot.order === "oldest" ? "oldest first" : "by priority"}. Drag a card up or down to change the order.</span></div>` : ""}
      <div class="col-list">${cards}${empty}</div>
    </section>`;
  }).join("");
  const add = `<button class="lane-add" data-lane-add="1" title="Add a lane" aria-label="Add a lane">${ic("plus")}</button>`;
  // The card with the focus keeps it when the board is drawn again.
  const focus = document.activeElement?.closest?.("#board .card")?.dataset.key;
  drawBoard(board, html + add);
  if (focus && document.activeElement === document.body) board.querySelector(`.card[data-key="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
}

/**
 * The newest readiness verdict for a ticket with no agent run yet: a check
 * that runs now (`checking`), or the last check's verdict (`ready`, `notReady`,
 * `alreadyDone`: the code already does what the ticket asks).
 */
function readiness(key) {
  if (run(key)) return null;
  const list = (snap.actionRuns || []).filter((x) => x.key === key && x.kind === "agent");
  for (let i = list.length - 1; i >= 0; i--) {
    const x = list[i];
    if (x.alreadyDone) return { ...x, verdict: "alreadyDone" };
    if (x.ready === true || x.ready === false) return { ...x, verdict: x.ready ? "ready" : "notReady" };
    const a = (snap.config.actions || []).find((c) => c.id === x.action);
    if (x.state === "running" && a?.readiness) return { ...x, verdict: "checking" };
  }
  return null;
}
/** The lane where finished work goes: the lane after a QA pass, else Done, else the last lane. */
function doneLane() {
  const list = lanes();
  return list.find((l) => l.id === doneLaneOf(curBoard())) || list[list.length - 1];
}
/** What happens to the cards of a deleted lane. */
const LANE_DEL_TEXT = "Its cards go to the other lanes. Jira does not change.";
function needsLine(v) {
  const n = v.missing.length;
  const answered = n - openQuestions(v).length;
  return answered ? `${answered} of ${n} questions answered` : `${n} question${n === 1 ? "" : "s"} for the reporter`;
}
function readinessRow(v) {
  const [tone, icon, l1, l2] =
    v.verdict === "checking"
      ? ["run", spinner(), `${v.name} checks the ticket`, ""]
      : v.verdict === "ready"
        ? ["pass", ic("checkCircle"), "Ready to implement", v.name]
        : v.verdict === "alreadyDone"
          ? ["wait", ic("checkCircle"), "Already done in the code", v.name]
          : ["wait", ic("help"), "Needs information", needsLine(v)];
  return cardLineHtml(tone, icon, l1, l2);
}
/** A card's line for an agent or a stage: an icon, a line in the colour of `tone`, and an optional detail. */
function cardLineHtml(tone, icon, l1, l2) {
  return `<div class="card-agent"><span class="tone-${tone}">${icon}</span><div class="tx"><div class="l1 tone-${tone}">${esc(l1)}</div>${l2 ? `<div class="l2">${esc(l2)}</div>` : ""}</div></div>`;
}
/** The answer the user has for question `i`: typed now, else saved. */
function answerOf(v, i) {
  return ui.answers[v.id]?.[i] ?? v.answers?.[i] ?? "";
}
/** The questions that have no answer yet. */
function openQuestions(v) {
  return v.missing.filter((_, i) => !answerOf(v, i).trim());
}
/** The open questions of a "needs information" verdict, as text for Jira. */
function questionsText(v) {
  return `Before we start ${v.key}, we need this information:\n${openQuestions(v).map((m) => `- ${m}`).join("\n")}`;
}
function questionsHtml(v) {
  const items = v.missing
    .map(
      (m, i) => `<li><span class="q-text" id="q-${esc(v.id)}-${i}">${esc(m)}</span>
      <textarea class="input q-answer" rows="1" data-field="ans-${esc(v.id)}-${i}" data-answer="${i}" maxlength="4000" placeholder="Your answer, if you know it" aria-labelledby="q-${esc(v.id)}-${i}">${esc(answerOf(v, i))}</textarea></li>`
    )
    .join("");
  return `<ol class="findings questions" data-run="${esc(v.id)}">${items}</ol>
    <label class="check q-jira"><input type="checkbox" data-answers-jira ${ui.answersToJira[v.id] ? "checked" : ""}><span>Also add my answers to Jira as a comment</span></label>`;
}

/** The ticket's place in Autopilot's line on its board, from 1 (0: not in the line). */
const apPlace = (t) => ((boardById(t.board) || curBoard()).autopilot?.pickUp && snap.autopilot?.[t.board]?.places?.[t.key]) || 0;
/** 2 → "2nd". */
const ordinal = (n) => `${n}${n % 100 >= 11 && n % 100 <= 13 ? "th" : ["th", "st", "nd", "rd"][n % 10] || "th"}`;

function cardHtml(t) {
  const r = run(t.key);
  const needs = needsYou(r) || (!r && stageNeeds(stageNow(t)));
  const picked = ui.picked.has(t.key);
  const label = `${t.key}: ${t.summary}${r ? `. ${runLine(r)}` : ""}${apPlace(t) ? `. Number ${apPlace(t)} for Autopilot` : ""}${apWhy(t) ? `. Autopilot does not start it now: ${apWhy(t)}` : ""}`;
  return `<article class="card ${needs ? "needs" : ""} ${ui.drawerKey === t.key ? "sel" : ""} ${picked ? "picked" : ""}" data-key="${esc(t.key)}" data-col="${t.column}" tabindex="0" role="button" ${picking() ? `aria-pressed="${picked}"` : ""} aria-label="${esc(label)}">
    <div class="card-top">${picking() ? `<span class="pick ${picked ? "on" : ""}">${picked ? ic("check") : ""}</span>` : t.issueType ? typeIcon(t.issueType) : ""}${
      isMrCard(t)
        ? `<span class="key">${esc(mrRef(t).iid)}</span><span class="tag-local tag-repo" title="${esc(mrRef(t).project)}">${esc(mrRef(t).project.split("/").slice(-2).join("/"))}</span>`
        : `<span class="key">${esc(t.key)}</span>${t.local ? '<span class="tag-local" title="A local task: only Prompt Factory has it">Local</span>' : ""}`
    }${r?.autopilot ? `<span class="ap-tag" title="Autopilot started this agent">${ic("pilot")}Auto</span>` : ""}${
      apPlace(t) ? `<span class="ap-tag place" title="Autopilot starts it ${apPlace(t) === 1 ? "next" : `as number ${apPlace(t)}`}, when an agent slot is free">${apPlace(t) === 1 ? "Next" : apPlace(t)}</span>` : ""
    }${isMrCard(t) ? "" : prioIcon(t.priority)}${cardThreadHtml(t)}${cardRemoveHtml(t)}</div>
    <div class="title">${esc(t.summary)}</div>
    ${r ? agentRow(r) : stageNow(t) ? stageRow(t) : ticketMr(t.key) ? `<div class="card-agent card-mr"><div class="tx">${mrLineHtml(t.key)}</div></div>` : readiness(t.key) ? readinessRow(readiness(t.key)) : ""}
    ${holdLineHtml(t)}${apLineHtml(t)}
  </article>`;
}

/** A thread's icon: it waits for you, works, stopped, or is idle. */
const threadIcon = (th) =>
  th.state === "input" ? `<span class="tone-wait">${ic("help")}</span>` : th.state === "running" ? spinner() : th.state === "stopped" ? `<span class="tone-wait">${ic("stop")}</span>` : ic("thread");

/** The panel's link to the card's agent thread in T3 Code (see laneThread). */
function threadLinksHtml(t) {
  const th = laneThread(t);
  if (!th?.link) return "";
  const tip = `Open it in T3 Code (T): ${[th.label, threadState(th)].filter(Boolean).join(" · ")}`;
  return `<button class="btn ghost xs th-open ${th.state ? `th-${th.state}` : ""}" data-url="${esc(th.link)}" title="${esc(tip)}">${threadIcon(th)}Agent thread${ic("external")}</button>`;
}

/**
 * The card's button to its agent thread in T3 Code, so the user can steer the
 * agent from the board. It always shows while an agent works or waits; for an
 * idle thread it shows when the pointer or the focus is on the card.
 */
function cardThreadHtml(t) {
  const th = laneThread(t);
  if (!th?.link) return "";
  const tip = `Open the agent thread in T3 Code (T): ${[th.label, threadState(th)].filter(Boolean).join(" · ")}`;
  return `<button class="card-thread ${th.state ? `live th-${th.state}` : ""}" data-url="${esc(th.link)}" title="${esc(tip)}" aria-label="${esc(tip)}">${ic("thread")}</button>`;
}

/** The × of a card (the pointer is on it). The keyboard path is the Delete key. */
const cardRemoveHtml = (t) =>
  cardWorks(t) ? "" : `<button class="card-rm" data-card-rm="${esc(t.key)}" tabindex="-1" title="Remove from the board (Delete)" aria-label="Remove ${esc(keyLabel(t.key))} from the board">${ic("x")}</button>`;

/**
 * Why Autopilot does not start a card of its lane now ("" when it does, or
 * the card is not in the lane): it had a run, a start failed, Autopilot is paused, outside the working hours, the budget
 * is used, the agent limit.
 */
function apWhy(t) {
  const b = boardById(t.board) || curBoard();
  const st = snap.autopilot?.[b.id];
  if (!b.autopilot?.pickUp || !st || st.state === "off" || isBusy(run(t.key))) return "";
  if (st.why?.[t.key]) return st.why[t.key];
  if (!st.places?.[t.key]) return "";
  return (
    {
      paused: "Autopilot is paused",
      hours: `Outside the working hours${st.hoursNote ? ` · ${st.hoursNote.toLowerCase()}` : ""}`,
      t3: "Waits for T3 Code",
      budget: "The daily budget is used",
      agents: `At the agent limit · ${st.working} of ${st.maxAgents} at work`,
    }[st.state] || ""
  );
}
/** One quiet line on the card with `apWhy`. */
function apLineHtml(t) {
  const why = apWhy(t);
  if (!why) return "";
  // A reason of the card itself (not of Autopilot's state): the alert icon.
  const card = !!snap.autopilot?.[(boardById(t.board) || curBoard()).id]?.why?.[t.key];
  return `<div class="card-jira" title="${esc(`Autopilot does not start it now: ${why}.`)}">${ic(card ? "alert" : "pilot")}<span>${esc(why)}</span></div>`;
}

/**
 * A card that the board holds where Jira's status does not put it: one quiet
 * line with the Jira status. Also when the status sync is off for the ticket.
 */
function holdLineHtml(t) {
  const h = t.hold;
  // Jira's status fits the lane (a middle lane with no status): nothing to say.
  if (!h || h.fits) return "";
  const why = h.unsynced
    ? "Status sync is off for this ticket"
    : h.boardOnly
      ? "Moved on the board only. Open the card to move it in Jira."
      : `Jira did not follow the card. ${h.reason}`;
  return `<div class="card-jira" title="${esc(why)}">${ic(h.unsynced ? "unlink" : "link")}<span>Jira: ${esc(t.status)}${h.unsynced ? " · sync off" : ""}</span></div>`;
}

/**
 * "Move in Jira", "Try Jira again" (`hold-retry`) or "Sync the status again"
 * (`sync-on`): Jira gets the lane where the board holds the card.
 */
async function holdToJira(key, what) {
  const retry = what === "hold-retry";
  const done = await act(() => invoke(retry ? "retry_hold" : "set_status_sync", retry ? { key } : { key, on: true }), {
    err: retry ? `Could not move ${key} in Jira` : `Could not turn the status sync on for ${key}`,
    btn: document.querySelector(`#drawer-head [data-act="${what}"]`),
  });
  if (!done) return;
  document.querySelectorAll(`#toasts .toast[data-offer="${CSS.escape(key)}"]`).forEach((t) => t.remove());
  const h = ticket(key)?.hold;
  if (h && !h.unsynced && !h.fits) toast(retry ? `Jira did not move ${key}` : `${key}: status sync on, but Jira did not follow`, `${h.reason} The card stays in ${lane(ticket(key).column)?.name || ""}.`, "warn");
  else toast(retry ? `${key}: Jira follows the board` : `${key}: status sync on`, "", "good");
}

/** JSON with sorted object keys: two values compare equal whatever their key order. */
function stableJson(v) {
  return JSON.stringify(v, (_, x) => (x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
}

/**
 * The Jira status at the top of the ticket panel: a button with a link icon
 * (broken when the board shows the card where Jira's status does not put it,
 * or the sync is off). Its menu says why and holds the ways to make them agree.
 */
function statusBadgeHtml(t) {
  if (t.local || !snap.connected) return `<span class="badge outline" title="${t.local ? "Lane" : "Jira status"}">${esc(t.status)}</span>`;
  const h = t.hold;
  const apart = !!h && (h.unsynced || !h.fits);
  const here = esc(lane(t.column)?.name || t.column);
  const st = `<b>${esc(t.status)}</b>`;
  const info = !h || !apart
    ? ""
    : h.unsynced
      ? `<p>Status sync is off. Jira says ${st}; the card stays where you put it.</p>`
      : h.boardOnly
        ? `<p>Jira says ${st}. The board shows <b>${here}</b>: you moved it on the board only.</p>`
        : `<p>Jira says ${st}. The board shows <b>${here}</b>.</p>${h.reason ? `<p class="why">${esc(h.reason)}</p>` : ""}`;
  const item = (act, icon, label, hint) =>
    `<button role="menuitem" data-act="${act}">${ic(icon)}<div><b>${esc(label)}</b><span>${esc(hint)}</span></div></button>`;
  const items = [];
  if (apart && !h.unsynced)
    items.push(h.boardOnly ? item("hold-retry", "link", "Move in Jira", `Jira gets a status of ${lane(t.column)?.name || "the card's lane"}.`) : item("hold-retry", "refresh", "Try Jira again", `Jira gets a status of ${lane(t.column)?.name || "the card's lane"}.`));
  items.push(item("hold-status", "list", "Set a Jira status…", "The moves that Jira allows now. The card stays here."));
  items.push(
    h?.unsynced
      ? item("sync-on", "link", "Sync the status again", "Jira gets the card's lane when it can.")
      : item("sync-off", "unlink", "Stop syncing the status", "The card stays where you put it.")
  );
  const open = ui.menuOpen === "status";
  const tip = apart ? (h.unsynced ? "Status sync is off" : "Jira and the board do not agree") : "Jira status";
  return `<div class="menu-wrap"><button class="badge outline status-btn ${apart ? "apart" : ""}" data-act="status-menu" title="${tip}" aria-haspopup="menu" aria-expanded="${open}">${ic(apart ? "unlink" : "link")}${esc(t.status)}${ic("chevronDown", "chev")}</button>
    <div class="menu status-menu ${open ? "" : "hidden"}" role="menu" aria-label="Jira status">${info ? `<div class="status-info">${info}</div>` : ""}${items.join("")}</div></div>`;
}

/** "Set a Jira status…": the moves Jira allows now. The card stays in its lane. */
async function openStatusDialog(key) {
  const t = ticket(key);
  if (!t) return;
  const here = lane(t.column)?.name || t.column;
  const modal = openModal(
    `${modalHead(`Set the Jira status of ${esc(key)}`, `Jira changes the status only. The card stays in ${esc(here)}.`, 'data-js="close"')}
    <div class="mb" id="js-body"><div class="loading">${spinner()}Reading the moves from Jira…</div></div>`
  );
  modal.addEventListener("click", async (e) => {
    if (e.target.closest('[data-js="close"]')) return closeModal();
    const b = e.target.closest("[data-tr]");
    if (!b || b.disabled) return;
    modal.querySelectorAll("[data-tr]").forEach((x) => (x.disabled = true));
    b.querySelector(".sm-ic").innerHTML = spinner();
    try {
      applySnapshot(await invoke("set_jira_status", { key, transition: b.dataset.tr }));
      closeModal(true);
      toast(`${key}: Jira status is ${b.dataset.to}`, "", "good");
    } catch (err) {
      closeModal(true);
      toast(`Could not set the Jira status of ${key}`, err, "error");
    }
  });
  const body = $("#js-body", modal);
  let moves;
  try {
    moves = await invoke("status_moves", { key });
  } catch (err) {
    if (body.isConnected) setHtml(body, errorHtml(err, "Could not read the moves"));
    return;
  }
  if (!body.isConnected) return;
  if (!moves.length) return setHtml(body, `<p class="muted">Jira allows no move from ${esc(t.status)}. Change the status in Jira.</p>`);
  setHtml(
    body,
    `<p class="help">Jira allows these moves from <b>${esc(t.status)}</b>.</p><div class="status-moves" role="list">${moves
      .map(
        (m) => `<button class="status-move" role="listitem" data-tr="${esc(m.id)}" data-to="${esc(m.toStatus)}"><span class="sm-ic">${ic(m.lane === t.column ? "check" : "arrowRight")}</span><span class="sm-tx"><b>${esc(m.toStatus)}</b><span>${
          `A status of ${esc(m.laneName)}${m.lane === t.column ? " · Jira and the board agree" : ""}`
        }${m.name && m.name !== m.toStatus ? ` · ${esc(m.name)}` : ""}</span></span></button>`
      )
      .join("")}</div>`
  );
  $("[data-tr]", modal)?.focus();
}

/** The agent's state on a card: an icon, one line, and a short detail. */
function agentRow(r) {
  const look = runLook(r);
  let detail = "";
  switch (r.phase) {
    case "implementing":
    case "qa":
      detail = harnessLabel(r.phase === "qa" ? r.qa : r.implement);
      break;
    case "needsInput":
      detail = clip(r.question, 120) || "Open the ticket to answer.";
      break;
    case "implDone":
      if (!boardHasQa(r) && ticketMr(r.key)) return agentRowHtml(r, look, mrLineHtml(r.key));
      detail = boardHasQa(r) ? "Automatic QA is off. Open the ticket to start QA." : r.implThread?.branch || r.branch;
      break;
    case "passed":
      if (r.mrStep === "pushing") detail = "Opening the merge request…";
      else if (ticketMr(r.key)) return agentRowHtml(r, look, mrLineHtml(r.key));
      else detail = r.implThread?.branch || r.branch;
      break;
    case "needsYou":
      detail = `After ${r.round} round${r.round === 1 ? "" : "s"}. Send the findings back, or mark the ticket done.`;
      break;
    case "failed": {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      detail = clip(ev ? ev.text : "", 100);
      break;
    }
  }
  return agentRowHtml(r, look, detail ? `<div class="l2 ${r.phase === "passed" && !r.mrStep ? "mono" : ""}">${esc(detail)}</div>` : "");
}
/** The card's merge request, and the number of review comments that wait. */
function mrLineHtml(key) {
  const mr = ticketMr(key);
  const n = openReviews(key);
  const tip = `${n} review comment${n === 1 ? "" : "s"} not answered`;
  return `<div class="l2 mr"><span class="tone-${mrTone(mr)}">${ic("gitMerge")}${esc(mrLine(mr))}</span>${n ? `<span class="mr-rc" title="${tip}" aria-label="${tip}">${ic("message")}${n}</span>` : ""}</div>`;
}
function agentRowHtml(r, look, l2) {
  // How long it works, or how long it waits for you.
  const timed = (isBusy(r) && ACTIVE.has(r.phase)) || needsYou(r);
  const since = timed ? `<span class="since" title="${needsYou(r) ? "Waits for you since" : "Works since"} ${esc(clock(r.phaseSince))}">${ago(r.phaseSince)}</span>` : "";
  return `<div class="card-agent"><span class="tone-${look.iconTone}">${look.icon}</span><div class="tx"><div class="l1 tone-${look.tone}">${esc(runLine(r))}${since}</div>${l2}</div></div>`;
}

// ---- drag and drop (pointer events: works the same in every webview)

$("#board").addEventListener("click", (e) => {
  if (e.target.closest("[data-clear-search]")) return setSearch("");
  if (e.target.closest("[data-open-gitlab]")) return openSettings("gitlab");
  if (e.target.closest("[data-add-cards]")) return openAddDialog({ kind: mainPick() });
  if (e.target.closest("[data-new-task]")) return openTaskDialog();
  if (e.target.closest("[data-lane-add]")) return openSettings("board", { addLane: true });
  const rm = e.target.closest("[data-card-rm]");
  if (rm) return removeCards([rm.dataset.cardRm]);
  const tog = e.target.closest("[data-lane-menu]");
  if (tog) {
    ui.laneMenu = ui.laneMenu === tog.dataset.laneMenu ? null : tog.dataset.laneMenu;
    renderBoard();
    if (ui.laneMenu) $("#board .lane-menu [role=menuitem]")?.focus({ preventScroll: true });
    else $(`[data-lane-menu="${CSS.escape(tog.dataset.laneMenu)}"]`)?.focus();
    return;
  }
  const b = e.target.closest("[data-lane-act]");
  if (b) laneAction(b.dataset.laneAct, b.dataset.lane);
});
$("#board").addEventListener("keydown", (e) => {
  const m = e.target.closest(".lane-menu");
  if (!m || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  e.preventDefault();
  const items = [...m.querySelectorAll("[role=menuitem]")];
  const i = items.indexOf(document.activeElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : (i + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
  items[next]?.focus();
});
document.addEventListener("pointerdown", (e) => {
  if (ui.laneMenu && !e.target.closest(".col-tools")) {
    ui.laneMenu = null;
    renderBoard();
  }
});

/** Saves a new lane list (move or delete from the board) at once. */
async function saveLanes(list, done) {
  try {
    const config = structuredClone(snap.config);
    const b = config.boards.find((x) => x.id === curBoard().id);
    if (b) b.lanes = list;
    applySnapshot(await invoke("save_settings", { config }));
    if (done) toast(done);
  } catch (err) {
    toast("Could not change the lanes", err, "error");
  }
}
/** True while an agent, a stage or an action works on the card: it cannot leave the board. */
const cardWorks = (t) => isBusy(run(t.key)) || (snap.actionRuns || []).some((x) => x.key === t.key && x.state === "running" && (!x.board || x.board === t.board));
/** The cards that Clear done cards removes: the ones that the lane shows, but none that works or waits for an answer. */
function clearable(id) {
  const asks = (t) => run(t.key)?.phase === "needsInput" || ["input", "waits"].includes(stageNow(t)?.state);
  return visibleTickets().filter((t) => t.column === id && !cardWorks(t) && !asks(t));
}
/**
 * Takes cards off the board at once, with Undo in the toast. `done`: the
 * toast's title for n cards (default: the card's key).
 */
async function removeCards(keys, done = null) {
  if (!keys.length) return;
  const cards = keys.map((k) => ticket(k)).filter(Boolean);
  const label = keyLabel(keys[0]);
  // The focus goes to the next card of the lane, else to the one before it.
  const el = document.activeElement?.closest?.("#board .card");
  const col = el && keys.includes(el.dataset.key) ? [...el.closest(".col").querySelectorAll(".card")] : [];
  const at = col.indexOf(el);
  const next = (col[at + 1] || col[at - 1])?.dataset.key;
  let res;
  try {
    res = await invoke("remove_cards", { board: cards[0]?.board || curBoard().id, keys });
  } catch (err) {
    return toast(done ? "Could not remove the cards" : `Could not remove ${label}`, err, "error");
  }
  if (res.keys.includes(ui.drawerKey)) closeDrawer();
  applySnapshot(res.snapshot);
  if (next) focusCard(next);
  const tasks = cards.filter((t) => t.local && !isMrCard(t) && res.keys.includes(t.key)).length;
  const notes = [];
  if (tasks) notes.push(done ? `${plural(tasks, "local task")} deleted.` : "The task is deleted.");
  if (res.busy.length) notes.push(`${plural(res.busy.length, "card")} stayed: an agent is at work.`);
  toast(done ? done(res.keys.length) : `${label} removed from the board`, notes.join(" "), "", {
    action: {
      label: "Undo",
      run: () => act(() => invoke("undo_remove", { undo: res.undo }), { ok: done ? `${plural(res.keys.length, "card")} back on the board` : `${label} is back on the board`, err: "Could not undo" }),
    },
  });
}
async function laneAction(act, id) {
  ui.laneMenu = null;
  renderBoard();
  const list = structuredClone(lanes());
  const i = list.findIndex((l) => l.id === id);
  if (i < 0) return;
  if (act === "edit") return openSettings("board", { lane: id });
  if (act === "new-task") return openTaskDialog({ lane: id });
  if (act === "add-jira") return openAddDialog({ lane: id });
  if (act === "add-mrs") return openAddDialog({ kind: PICK.gitlab, lane: id });
  if (act === "select") return pickCards(laneCards(id).map((t) => t.key));
  if (act === "clear") return removeCards(clearable(id).map((t) => t.key), (n) => `${plural(n, "done card")} cleared`);
  if (act === "left" || act === "right") {
    const j = act === "left" ? i - 1 : i + 1;
    if (j < 0 || j >= list.length) return;
    [list[i], list[j]] = [list[j], list[i]];
    await saveLanes(list);
    return $(`[data-lane-menu="${CSS.escape(id)}"]`)?.focus();
  }
  if (act === "delete") {
    const a = curBoard().automation || {};
    // A place (the next lane, the agent's lane) follows the lanes: only a lane chosen by name stops working.
    const used = [a.afterAgent, a.afterPass, a.afterFail].includes(id);
    const ok = await confirmDialog({
      title: `Delete the ${list[i].name} lane?`,
      text: `${LANE_DEL_TEXT}${used ? " The agent pipeline stops moving tickets to it." : ""}`,
      ok: "Delete lane",
      danger: true,
    });
    if (!ok) return;
    list.splice(i, 1);
    await saveLanes(list, "Lane deleted");
  }
}
/**
 * Card drag. A mouse drags after a 6 px move. A finger must hold the card
 * still for TOUCH_HOLD ms first: a swipe scrolls the board, a tap opens the
 * card. Near the board's edges the board scrolls, so a far lane can take a drop.
 */
const TOUCH_HOLD = 350;
const TOUCH_SLOP = 10;
const EDGE = 48;
const boardScroll = () => $("#board").parentElement;

function beginDrag(d) {
  d.active = true;
  const rect = d.el.getBoundingClientRect();
  d.dx = d.x - rect.left;
  d.dy = d.y - rect.top;
  d.clone = d.el.cloneNode(true);
  d.clone.classList.add("drag-clone");
  d.clone.style.width = `${rect.width}px`;
  if (d.keys.length > 1) d.clone.insertAdjacentHTML("beforeend", `<span class="drag-n">${d.keys.length}</span>`);
  document.body.appendChild(d.clone);
  document.querySelectorAll("#board .card").forEach((c) => d.keys.includes(c.dataset.key) && c.classList.add("ghosted"));
  boardScroll().classList.add("drag-on");
  placeDrag(d, d.x, d.y);
}

/** Moves the clone to the pointer and marks the lane under it. */
function placeDrag(d, x, y) {
  d.px = x;
  d.py = y;
  d.clone.style.left = `${x - d.dx}px`;
  d.clone.style.top = `${y - d.dy}px`;
  const col = document.elementFromPoint(x, y)?.closest(".col");
  const over = col ? col.dataset.col : null;
  if (over !== d.over) {
    document.querySelectorAll(".col.drop").forEach((c) => c.classList.remove("drop"));
    if (col && !d.keys.every((k) => ticket(k)?.column === over)) {
      col.classList.add("drop");
      const head = col.querySelector(".col-h");
      if (head && lane(over)) head.dataset.drop = dropHint(lane(over), d.from);
    }
    $("#board").classList.toggle("dragging", true);
    d.over = over;
  }
  // In Autopilot's lane a line shows the card's new place.
  d.place = over && isApLane(over) && (over === d.from || myOrder()) ? dropPlace(d, col, y) : null;
  d.clone.classList.toggle("placing", !!d.place);
  document.querySelector("#board .ins")?.remove();
  if (d.place?.top != null) col.querySelector(".col-list").insertAdjacentHTML("beforeend", `<span class="ins" style="top:${d.place.top}px"></span>`);
  // Near an edge of the board, scroll it (faster closer to the edge).
  const r = boardScroll().getBoundingClientRect();
  const speed = (gap) => Math.round(((EDGE - gap) / EDGE) * 14);
  d.vx = x < r.left + EDGE ? -speed(x - r.left) : x > r.right - EDGE ? speed(r.right - x) : 0;
  d.vy = y < r.top + EDGE ? -speed(y - r.top) : y > r.bottom - EDGE ? speed(r.bottom - y) : 0;
  if ((d.vx || d.vy) && !d.raf) d.raf = requestAnimationFrame(() => edgeScroll(d));
}
/**
 * The place under the pointer in Autopilot's lane: the card that comes after
 * it (`before`, "" at the end) and the height of its line. Null when the drop
 * changes nothing.
 */
function dropPlace(d, col, y) {
  const cards = [...col.querySelectorAll(".card")].filter((c) => !d.keys.includes(c.dataset.key));
  const next = cards.find((c) => y < c.getBoundingClientRect().top + c.offsetHeight / 2);
  const last = cards[cards.length - 1];
  const before = next ? next.dataset.key : last ? cardAfter(last.dataset.key, d.keys) : "";
  if (reordered(d.keys, before).join() === apOrder().join()) return null;
  return { before, top: next ? next.offsetTop - 6 : last ? last.offsetTop + last.offsetHeight + 4 : null };
}
function edgeScroll(d) {
  d.raf = 0;
  if (ui.drag !== d || !(d.vx || d.vy)) return;
  boardScroll().scrollBy(d.vx, d.vy);
  placeDrag(d, d.px, d.py);
}

$("#board").addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  if (e.target.closest("button")) return;
  const card = e.target.closest(".card");
  if (!card) return;
  const key = card.dataset.key;
  const mac = document.documentElement.dataset.os === "mac";
  // A drag of a selected card takes all selected cards with it.
  const keys = ui.picked.has(key) ? pickedKeys() : [key];
  const d = { key, keys, pick: mac ? e.metaKey : e.ctrlKey, range: e.shiftKey, from: card.dataset.col, x: e.clientX, y: e.clientY, el: card, active: false, over: null, touch: e.pointerType !== "mouse" };
  ui.drag = d;
  if (d.touch) {
    // Hold to drag. Until then the browser may scroll (and then cancels this pointer).
    card.classList.add("holding");
    d.timer = setTimeout(() => {
      if (ui.drag !== d) return;
      card.classList.remove("holding");
      navigator.vibrate?.(12);
      beginDrag(d);
    }, TOUCH_HOLD);
    return;
  }
  try {
    card.setPointerCapture(e.pointerId);
  } catch (_) {
    // Synthetic or already-released pointers cannot be captured; the board still gets the events.
  }
});

$("#board").addEventListener("pointermove", (e) => {
  const d = ui.drag;
  if (!d) return;
  if (!d.active) {
    const moved = Math.hypot(e.clientX - d.x, e.clientY - d.y);
    // A finger that moves before the hold is a scroll, not a drag.
    if (d.touch) {
      if (moved > TOUCH_SLOP) endDrag(true);
      return;
    }
    if (moved < 6) return;
    beginDrag(d);
  }
  placeDrag(d, e.clientX, e.clientY);
});
// While a finger drags a card, the page must not scroll under it.
$("#board").addEventListener("touchmove", (e) => ui.drag?.active && e.cancelable && e.preventDefault(), { passive: false });
// A long press must not open the browser's menu on a card.
$("#board").addEventListener("contextmenu", (e) => ui.drag?.touch && e.preventDefault());

function endDrag(cancelled) {
  const d = ui.drag;
  if (!d) return;
  ui.drag = null;
  clearTimeout(d.timer);
  cancelAnimationFrame(d.raf);
  d.el.classList.remove("holding");
  boardScroll().classList.remove("drag-on");
  document.querySelectorAll(".col.drop").forEach((c) => c.classList.remove("drop"));
  $("#board").classList.remove("dragging");
  if (d.clone) d.clone.remove();
  if (!d.active) {
    if (cancelled) return;
    return d.pick || d.range || picking() ? pickCard(d.key, d.range) : openDrawer(d.key);
  }
  $("#board")._html = null; // the drag changed the DOM; force a redraw
  const before = d.place ? d.place.before : null;
  if (cancelled || !d.over) return renderBoard();
  if (d.keys.every((k) => ticket(k)?.column === d.over)) return before == null ? renderBoard() : orderCards(d.keys, before);
  if (d.keys.length > 1) return moveMany(d.keys, d.over, before);
  onDrop(d.key, d.from, d.over, before);
}

// ---- the order of Autopilot's lane

/** The keys of all cards in Autopilot's lane, also the ones that the search hides, in its order. */
const apOrder = () => snap.autopilot?.[curBoard().id]?.order || [];
/** The lane's order with `keys` before the card `before` ("": at the end). */
function reordered(keys, before) {
  const rest = apOrder().filter((k) => !keys.includes(k));
  const at = rest.includes(before) ? rest.indexOf(before) : rest.length;
  return [...rest.slice(0, at), ...keys, ...rest.slice(at)];
}
/** The card that comes after `key` in the lane when `keys` are not there ("": none). */
function cardAfter(key, keys) {
  const rest = apOrder().filter((k) => !keys.includes(k));
  return rest[rest.indexOf(key) + 1] || "";
}
/** Shows the new order at once; the backend confirms it. */
function showOrder(keys, before) {
  const st = snap.autopilot?.[curBoard().id];
  if (st) st.order = reordered(keys, before);
}
/** The user moved cards up or down in Autopilot's lane. The first time, the lane gets the user's order. */
async function orderCards(keys, before) {
  const first = !myOrder();
  showOrder(keys, before);
  renderBoard();
  try {
    applySnapshot(await invoke("order_cards", { keys, before }));
    if (first) toast("Autopilot uses your order now", "Settings → Autopilot → Order changes it back.", "good");
  } catch (err) {
    toast("Could not change the order", err, "error");
    applySnapshot(await invoke("get_state"));
  }
}
let ordering = Promise.resolve();
/** Alt+Up and Alt+Down: the card, or the selected cards of the lane, one place up (-1) or down (1). */
function stepCard(key, step) {
  // One after the other: each step starts from the order that the last one made.
  ordering = ordering.then(async () => {
    const id = ticket(key)?.column;
    if (!isApLane(id)) return;
    const shown = laneCards(id).map((t) => t.key);
    const keys = ui.picked.has(key) ? shown.filter((k) => ui.picked.has(k)) : [key];
    const at = step < 0 ? shown.indexOf(keys[0]) - 1 : shown.indexOf(keys[keys.length - 1]) + 1;
    if (!shown[at]) return;
    await orderCards(keys, step < 0 ? shown[at] : cardAfter(shown[at], keys));
    focusCard(key);
  });
}
$("#board").addEventListener("pointerup", () => endDrag(false));
$("#board").addEventListener("pointercancel", () => endDrag(true));

// ---- keyboard: move between cards, open, start

/** The cards as columns of elements, in screen order. */
function cardGrid() {
  return [...document.querySelectorAll("#board .col")].map((c) => [...c.querySelectorAll(".card")]);
}
function focusCard(key) {
  const el = key && document.querySelector(`#board .card[data-key="${CSS.escape(key)}"]`);
  if (el) {
    el.focus();
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  return !!el;
}
$("#board").addEventListener("keydown", (e) => {
  const card = e.target.closest(".card");
  if (!card || e.ctrlKey || e.metaKey) return;
  const key = card.dataset.key;
  if (e.altKey) {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    return stepCard(key, e.key === "ArrowUp" ? -1 : 1);
  }
  // The card's thread button takes Enter and Space itself.
  if (e.target.closest("button") && (e.key === "Enter" || e.key === " ")) return;
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    return picking() ? pickCard(key, e.shiftKey) : openDrawer(key);
  }
  if (e.key === "x") {
    e.preventDefault();
    return pickCard(key);
  }
  if (e.key === "t") {
    e.preventDefault();
    if (!openAgentThread(key)) toast(`${key} has no agent thread`, "A thread link shows on the card when an agent starts on it.");
    return;
  }
  if (e.key === "s") {
    e.preventDefault();
    if (ui.picked.has(key)) return startPicked();
    const r = run(key);
    if (isBusy(r)) return toast(`An agent is at work on ${key}`, "Wait until it stops.", "warn");
    return openDispatch(key);
  }
  // A Mac keyboard's delete key is Backspace.
  if (e.key === "Delete" || e.key === "Backspace") {
    e.preventDefault();
    // A key that is held down removes one card only.
    if (e.repeat) return;
    if (ui.picked.has(key)) return removePicked();
    if (cardWorks(ticket(key))) return toast(`An agent is at work on ${keyLabel(key)}`, "Stop it in T3 Code first.", "warn");
    return removeCards([key]);
  }
  const grid = cardGrid();
  const ci = grid.findIndex((col) => col.includes(card));
  const ri = grid[ci].indexOf(card);
  let target = null;
  if (e.key === "ArrowDown" || e.key === "j") target = grid[ci][ri + 1];
  else if (e.key === "ArrowUp" || e.key === "k") target = grid[ci][ri - 1];
  else if (e.key === "ArrowRight" || e.key === "l" || e.key === "ArrowLeft" || e.key === "h") {
    const step = e.key === "ArrowRight" || e.key === "l" ? 1 : -1;
    for (let c = ci + step; c >= 0 && c < grid.length; c += step)
      if (grid[c].length) {
        target = grid[c][Math.min(ri, grid[c].length - 1)];
        break;
      }
  } else return;
  e.preventDefault();
  if (target) focusCard(target.dataset.key);
});
// j, k or an arrow key with no focus starts at the selected card, or the first one.
document.addEventListener("keydown", (e) => {
  if (ui.modalOpen || ui.settingsOpen || e.target !== document.body || !["j", "k", "ArrowDown", "ArrowUp"].includes(e.key)) return;
  if ($("#board-view").classList.contains("hidden")) return;
  const first = document.querySelector("#board .card");
  if (!first) return;
  e.preventDefault();
  if (!focusCard(ui.drawerKey)) focusCard(first.dataset.key);
});

/** What a move to the lane does with the card: "start" (the start dialog), "qa", or "" (it only moves). */
function dropDoes(key, from, target) {
  const r = run(key);
  if (isBusy(r)) return "";
  // QA findings that wait go back to the agent (the backend does it); a card
  // that comes back from a QA lane with earlier agent work only moves. A card
  // with no agent work yet opens the start dialog from any lane.
  const findingsWait = r?.phase === "needsYou" && r.findings?.length;
  const backFromQa = hasStep(lane(from), "startQa") && !!r?.implThread?.id;
  if (hasStep(target, "startAgent", from) && !findingsWait && !backFromQa) return "start";
  return hasStep(target, "startQa", from) && r?.implThread?.id && r.phase !== "passed" ? "qa" : "";
}
/** `before`: the card's place in Autopilot's lane, when that has the user's order (see `dropPlace`). */
async function onDrop(key, from, to, before = null) {
  const target = lane(to);
  const does = dropDoes(key, from, target);
  if (does === "start") {
    renderBoard();
    return openDispatch(key, { lane: to });
  }
  if (does === "qa") {
    renderBoard();
    return act(() => invoke("move_ticket", { key, lane: to }), { ok: `${key}: QA checking`, err: `Could not start QA for ${key}` });
  }
  if (isBusy(run(key))) toast(`An agent is at work on ${key}`, "Moving the ticket in Jira does not stop the agent.", "warn");
  // Move the card at once; the backend confirms or the next snapshot corrects it.
  const t = ticket(key);
  if (t) t.column = to;
  noFlight(key, to);
  if (before != null) showOrder([key], before);
  renderBoard();
  try {
    applySnapshot(await invoke("move_ticket", { key, lane: to, before }));
    const h = ticket(key)?.hold;
    if (h && h.boardOnly && !h.fits && h.lane === to) {
      toast(`Moved ${key} to ${target?.name || to}`, `On the board only. Jira stays in ${ticket(key).status}.`, "", {
        action: { label: "Move in Jira too", run: () => holdToJira(key, "hold-retry") },
      });
      // holdToJira closes the offer when Jira moves another way (the ⋯ menu).
      $("#toasts").lastElementChild.dataset.offer = key;
    } else if (h && !h.unsynced && !h.fits && h.lane === to)
      toast(`Moved ${key} to ${target?.name || to}`, `${h.reason} The card stays where you put it.`, "warn");
    dropFeedback(key, from, target);
  } catch (err) {
    toast(`Could not move ${key}`, err, "error");
    try {
      applySnapshot(await invoke("get_state"));
    } catch (_) {}
  }
}

/** After a move: say which lane agent steps started. */
function dropFeedback(key, from, target) {
  if (!ticket(key) || !target) return;
  const started = stepsFrom(target, from)
    .map((s) => (snap.config.actions || []).find((a) => a.id === s.action))
    .filter((a) => a?.kind === "agent")
    .map((a) => a.name);
  if (started.length) toast(`${key} is in ${target.name}`, `${started.join(" and ")} started. The result shows on the card.`);
}

/**
 * Runs a backend action. `btn`: the button that asked for it; it shows a
 * spinner and cannot be clicked again until the action ends.
 */
async function act(fn, { ok = "", err: errTitle = "The action did not work", btn = null } = {}) {
  let label = null;
  if (btn) {
    if (btn.dataset.busy) return false;
    btn.dataset.busy = "1";
    label = btn.innerHTML;
    btn.disabled = true;
    btn.innerHTML = `${spinner()}${esc(btn.textContent.trim())}`;
  }
  try {
    applySnapshot(await fn());
    if (ok) toast(ok);
    return true;
  } catch (err) {
    toast(errTitle, err, "error");
    return false;
  } finally {
    // The panel may have been drawn again; then the old button is gone.
    if (btn && btn.isConnected) {
      btn.disabled = false;
      btn.innerHTML = label;
    }
    if (btn) delete btn.dataset.busy;
  }
}

/**
 * Runs `fn` while `id` is in ui.busy, so that the panel shows the button of
 * `id` as busy. Does nothing when `id` is busy already.
 */
async function whileBusy(id, fn) {
  if (ui.busy.has(id)) return;
  ui.busy.add(id);
  renderDrawer();
  try {
    await fn();
  } finally {
    ui.busy.delete(id);
    renderDrawer();
  }
}
