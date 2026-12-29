"use strict";
// The board: T3 Code's threads in five lanes. A lane is the state of the
// thread. A drop is an order, and the card moves when T3 Code did it.

const LANES = [
  ["working", "Working", "circleHalf", "run"],
  ["needs", "Needs you", "help", "need"],
  ["check", "Ready to check", "eye", ""],
  ["mr", "Merge request", "gitMerge", "mr"],
  ["done", "Done", "checkCircle", "done"],
];
/** The project of the list in the bar. Empty: all. */
let project = store.get("board.project", "");
/** Orders on their way: a card's id → what happens now. */
const busy = new Map();

const isStart = (c) => c.id.startsWith("start:");
const cardOf = (uid) => snap.cards.find((c) => c.uid === uid);
const shownCards = () => snap.cards.filter((c) => !project || c.project === project);

// ---------------------------------------------------------------- the rules

/** What a drop of the card on the lane does. Empty: not possible. */
function rule(c, to) {
  if (c.lane === to || isStart(c) || busy.has(c.id)) return "";
  if (to === "working") return c.state === "asks" ? "" : "Send a message";
  if (to === "mr") return c.lane === "check" ? "Ask for the MR" : "";
  if (to === "done") return c.lane === "working" ? "" : c.key && snap.jira && doneChoice(c.key) !== "" ? "Settle + move in Jira" : "Settle";
  return "";
}
function why(c, to) {
  if (c.lane === to) return "";
  if (to === "needs" || to === "check") return "T3 Code decides";
  if (isStart(c)) return "It has no thread yet";
  if (c.lane === "working") return "The agent works";
  return c.state === "asks" && to === "working" ? "Answer first" : "Not possible";
}
/** The Jira status that the user chose for Done. Undefined: ask. Empty: do not move. */
const doneChoice = (key) => snap.config.doneStatus[jiraProject(key)];

// ---------------------------------------------------------------- the orders

/** Runs an order for a card. The card shows `text` until the backend answers. */
async function order(c, text, title, name, args) {
  busy.set(c.id, text);
  drawLanes();
  const out = await tell(title, name, { thread: c.id, ...args });
  busy.delete(c.id);
  drawLanes();
  return out;
}

async function finish(c, status, remember) {
  const ended = await order(c, "Settles the thread", "The thread did not settle", "done", { status, remember });
  if (!ended) return;
  const name = c.key || c.title;
  const undo = { label: "Undo", run: () => tell("The undo did not work", "undo_done", { thread: c.id, key: c.key, before: ended.before }) };
  if (ended.problem) toast("warn", `${name} is settled, but Jira did not follow`, ended.problem, undo);
  else toast("good", ended.before ? `${name} is settled, and ${status} in Jira` : `${name} is settled`, "", undo);
  if (ended.before) look(500);
}

/** The drop of a card, or the same choice in its menu. */
function drop(c, to) {
  if (to === "working") return messageDialog(c);
  if (to === "mr") return order(c, "Asks for the merge request", "The agent did not get the order", "ask_mr");
  if (to !== "done") return;
  if (c.key && snap.jira && doneChoice(c.key) === undefined) return doneDialog(c);
  finish(c, c.key && snap.jira ? doneChoice(c.key) || "" : "", false);
}

// ---------------------------------------------------------------- the cards

const act = (name, label, icon = "", cls = "") => `<button class="btn ${cls}" data-act="${name}">${icon ? ic(icon) : ""}${label}</button>`;
const status = (icon, tone, title, sub = "", spin = "") =>
  `<div class="st"><span class="${tone}">${ic(icon, spin)}</span><div class="tx">${title ? `<b class="${tone}">${title}</b>` : ""}${sub ? `<span class="sub">${sub}</span>` : ""}</div></div>`;

const PIPE = {
  success: ["checkCircle", "ok", "Pipeline passed"],
  failed: ["xCircle", "bad", "Pipeline failed"],
  canceled: ["xCircle", "idle", "Pipeline stopped"],
  running: ["loader", "run", "Pipeline runs"],
  pending: ["loader", "run", "Pipeline waits"],
  created: ["loader", "run", "Pipeline waits"],
};
const prName = (p) => (p.url.includes("/merge_requests/") ? "!" : "#") + p.number;

function prHtml(p) {
  const i = p.info;
  const [icon, tone, words] = (i && PIPE[i.pipeline]) || ["gitMerge", "qa", "Open"];
  const sub = i
    ? [i.draft && "Draft", i.conflicts && "Has conflicts", i.approvalsLeft ? `Waits for ${plural(i.approvalsLeft, "approval")}` : i.approved && "Approved", i.comments && plural(i.comments, "comment")].filter(Boolean).join(" · ") || "No review yet"
    : p.repository;
  return `<div class="st"><span class="${tone}">${ic(icon, icon === "loader" ? "spin" : "")}</span><div class="tx"><b class="${tone}"><button class="ln" data-url="${esc(p.url)}" title="Open it">${prName(p)}</button> · ${words}</b><span class="sub">${esc(sub)}</span></div></div>`;
}

function bodyHtml(c) {
  const who = esc(agentName(c.provider));
  const now = busy.get(c.id);
  if (now) return status("loader", "run", esc(now), "", "spin");
  switch (c.state) {
    case "queued":
      return status("clock", "idle", "Waits for a free agent", who);
    case "running":
      return status("loader", "run", esc(c.line || "Works"), `${who} · ${span(c.since)}`, "spin");
    case "waiting":
      return status("clock", "idle", "Waits for a background task", `${who} · ${span(c.since)}`);
    case "asks": {
      const q = c.question;
      if (!q.text) return `<p class="ask">${q.count > 1 ? `The agent asks ${q.count} questions.` : "The agent needs your approval."}</p><div class="acts">${act("open", "Answer in T3 Code", "external")}</div>`;
      const opts = q.options.slice(0, 4).map((o, i) => `<button class="btn opt" data-act="option" data-n="${i}" title="${esc(o.description || o.label)}"><span>${esc(o.label)}</span></button>`);
      return `<p class="ask">${esc(q.text)}</p><div class="acts">${opts.join("")}${act("answer", "Write", "reply")}</div>`;
    }
    case "failed":
      return (
        status("alert", "wait", esc(c.line || "The run failed"), `${who} · ${ago(c.since)}`) +
        `<div class="acts">${isStart(c) ? act("retry", "Try again", "rotate") + act("cancel", "Remove") : act("continue", "Try again", "rotate")}</div>`
      );
    case "stopped":
      return status("stop", "idle", "Stopped", `${c.line ? `${esc(c.line)}<br>` : ""}${who} · ${ago(c.since)}`);
    case "finished":
      return `<div class="st"><span class="idle">${ic("thread")}</span><div class="tx"><span class="say">${esc(c.line || "Finished.")}</span><span class="sub">${who} · ${ago(c.since)}</span></div></div>`;
    case "open":
      return c.prs.slice(0, 3).map(prHtml).join("") + (c.prs.length > 3 ? `<div class="sub pad">${c.prs.length - 3} more in T3 Code</div>` : "");
    default: {
      const last = c.prs.at(-1);
      const mr = last ? ` · <button class="ln" data-url="${esc(last.url)}">${prName(last)}</button>` : "";
      return status("check", "ok", (c.merged ? "Merged" : "Settled") + mr, `${who} · ${ago(c.since)}`);
    }
  }
}

function cardHtml(c) {
  const src = c.key
    ? `${typeIcon(c.kind)}${c.url ? `<button class="key ln" data-url="${esc(c.url)}" title="Open in Jira">${esc(c.key)}</button>` : `<span class="key">${esc(c.key)}</span>`}`
    : `${ic("thread")}<span class="key">${esc(c.project ? projectName(c.project) : "New task")}</span>`;
  const end = c.link
    ? `<button class="ib sm" data-act="open" title="Open the thread in T3 Code" aria-label="Open the thread in T3 Code">${ic("external")}</button>`
    : c.state === "queued"
      ? `<button class="ib sm" data-act="cancel" title="Remove from the queue" aria-label="Remove from the queue">${ic("x")}</button>`
      : "";
  return `<article class="card ${c.lane === "needs" ? "need" : ""}" data-uid="${esc(c.uid)}" tabindex="0" aria-label="${esc(`${c.key} ${c.title}`.trim())}"><div class="top"><span class="src">${src}</span><span class="end">${end}</span></div><div class="ti">${esc(c.title)}</div>${bodyHtml(c)}</article>`;
}

// ---------------------------------------------------------------- draw

function drawBar() {
  const need = snap.cards.filter((c) => c.lane === "needs").length;
  const known = new Set(snap.cards.map((c) => c.project));
  const list = snap.projects.filter((p) => known.has(p.id) || p.id === project);
  setHtml(
    $("#bar"),
    `${select("project", [["", "All projects"], ...list.map((p) => [p.id, p.title])], project, "Project")}${need ? `<span class="pill need">${ic("help")}${need} need${need === 1 ? "s" : ""} you</span>` : ""}<span class="grow"></span><button class="ib" data-act="settings" title="Settings" aria-label="Settings">${ic("settings")}</button>`
  );
}

function drawLanes() {
  if (!snap || Drag.on) return;
  const box = $("#lanes");
  const cards = shownCards();
  const html = LANES.map(([id, name, icon, tone]) => {
    const l = cards.filter((c) => c.lane === id);
    const w = id === "working";
    return `<section class="col" data-col="${id}" aria-label="${name}"><div class="lh"><div class="ch ${tone}">${ic(icon)}${name} <span class="n">${snap.ready ? l.length : ""}</span>${
      w ? `<span class="grow"></span><button class="ib" data-act="prompt" title="Default prompt" aria-label="Default prompt">${ic("pencil")}</button>` : ""
    }</div><div class="act"></div></div><div class="cards">${w ? `<button class="slot" data-act="task">Drop tickets, or write a task</button>` : ""}${l.map(cardHtml).join("")}${snap.ready || snap.t3Error ? "" : '<div class="ghost"></div>'}</div></section>`;
  }).join("");
  // A redraw makes new elements: the focus goes to the same button again.
  const f = box.contains(document.activeElement) ? document.activeElement : null;
  const uid = f?.closest(".card")?.dataset.uid;
  const what = f?.dataset.act;
  drawBoard(box, html, new Map(cards.map((c) => [c.uid, c.lane])));
  if (!f || f.isConnected) return;
  const card = uid && $(`.card[data-uid="${CSS.escape(uid)}"]`, box);
  ((what && $(`[data-act="${what}"]`, card || box)) || card || null)?.focus({ preventScroll: true });
}

function drawNote() {
  const lines = [snap.t3Error, ...snap.problems].filter(Boolean);
  setHtml($("#note"), lines.map((t) => `<div class="alert wide">${ic("alert")}<span>${esc(t)}</span></div>`).join(""));
}

// ---------------------------------------------------------------- clicks

function openThread(c) {
  if (c.link) openUrl(c.link);
}
function cardAct(c, name, el) {
  if (name === "open") return openThread(c);
  if (name === "option") return order(c, "Sends the answer", "The agent did not get the answer", "message", { text: c.question.options[+el.dataset.n].label });
  if (name === "answer") return messageDialog(c);
  if (name === "continue") return order(c, "Starts the agent again", "The agent did not start", "message", { text: "Continue." });
  if (name === "retry") return tell("The start did not go back to the queue", "retry_start", { id: c.id });
  if (name === "cancel") return tell("The start did not stop", "cancel_start", { id: c.id });
}
$("#lanes").addEventListener("click", (e) => {
  const b = e.target.closest("[data-act]");
  if (!b || Drag.moved) return;
  const name = b.dataset.act;
  if (name === "prompt") return promptDialog();
  if (name === "task") return startDialog([]);
  cardAct(cardOf(b.closest(".card").dataset.uid), name, b);
});
$("#bar").addEventListener("change", (e) => {
  project = e.target.value;
  store.set("board.project", project);
  drawLanes();
});
$("#bar").addEventListener("click", (e) => {
  if (e.target.closest("[data-act=settings]")) settingsDialog();
});

// ---------------------------------------------------------------- the menu of a card

/** The same orders as the drops, for the right button and the keyboard. */
function cardMenu(c, x, y) {
  closeCardMenu();
  const items = [];
  if (c.link) items.push(["external", "Open in T3 Code", () => openThread(c)]);
  if (c.url) items.push(["ticket", "Open in Jira", () => openUrl(c.url)]);
  if (c.state === "asks" && c.question.text) items.push(["reply", "Answer…", () => messageDialog(c)]);
  if (rule(c, "working")) items.push(["reply", "Send a message…", () => drop(c, "working")]);
  if (rule(c, "mr")) items.push(["gitMerge", "Ask for the merge request", () => drop(c, "mr")]);
  if (rule(c, "done")) items.push(["checkCircle", "Settle", () => drop(c, "done")]);
  if (c.lane === "done") items.push(["rotate", "Take out of Done", () => tell("The thread stays in Done", "undo_done", { thread: c.id })]);
  if (isStart(c) && c.state !== "running") items.push(["x", "Remove", () => cardAct(c, "cancel")]);
  if (!items.length) return;
  const m = document.createElement("div");
  m.id = "cmenu";
  m.className = "menu float";
  m.setAttribute("role", "menu");
  m.innerHTML = items.map(([i, l], n) => `<button class="mi" role="menuitem" data-n="${n}">${ic(i)}<span class="l">${l}</span></button>`).join("");
  document.body.append(m);
  m.style.left = `${Math.min(x, window.innerWidth - m.offsetWidth - 8)}px`;
  m.style.top = `${Math.min(y, window.innerHeight - m.offsetHeight - 8)}px`;
  m.onclick = (e) => {
    const b = e.target.closest("[data-n]");
    closeCardMenu();
    if (b) items[+b.dataset.n][2]();
  };
  m.onkeydown = (e) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const all = $$(".mi", m);
    all[(all.indexOf(document.activeElement) + step + all.length) % all.length].focus();
  };
  $(".mi", m).focus();
}
function closeCardMenu() {
  const m = $("#cmenu");
  m?.remove();
  return !!m;
}
$("#lanes").addEventListener("contextmenu", (e) => {
  const el = e.target.closest(".card");
  if (!el) return;
  e.preventDefault();
  cardMenu(cardOf(el.dataset.uid), e.clientX, e.clientY);
});
$("#lanes").addEventListener("keydown", (e) => {
  if (!e.target.matches(".card") || !["Enter", "ContextMenu"].includes(e.key)) return;
  e.preventDefault();
  const r = e.target.getBoundingClientRect();
  cardMenu(cardOf(e.target.dataset.uid), r.left + 12, r.top + 32);
});
document.addEventListener("pointerdown", (e) => {
  if (!e.target.closest("#cmenu")) closeCardMenu();
});

// ---------------------------------------------------------------- drag and drop

/** `on`: a card or tickets are in the air. `moved`: the click that ends a drag is not a click. */
const Drag = { on: false, moved: false, from: null };

document.addEventListener("pointerdown", (e) => {
  Drag.moved = false;
  const el = e.target.closest(".tk, .card");
  if (!el || e.button || e.target.closest("button, input, textarea") || $("#layer").firstChild) return;
  Drag.from = { el, x: e.clientX, y: e.clientY };
});
document.addEventListener("pointermove", (e) => {
  const d = Drag.from;
  if (!d) return;
  if (!Drag.on) {
    if (Math.hypot(e.clientX - d.x, e.clientY - d.y) < 5) return;
    if (!lift(d)) return void (Drag.from = null);
  }
  d.clone.style.transform = `translate(${e.clientX - d.dx}px, ${e.clientY - d.dy}px)`;
  const over = document.elementFromPoint(e.clientX, e.clientY)?.closest(".col.can");
  $$(".col.over").forEach((x) => x !== over && x.classList.remove("over"));
  over?.classList.add("over");
  d.to = over?.dataset.col;
});

/** Takes the card or the tickets from their place. False: the card is gone. */
function lift(d) {
  const uid = d.el.dataset.uid;
  if (uid) d.card = cardOf(uid);
  else d.tickets = dragged(d.el.dataset.key);
  // A redraw between the press and the move: the element is not on the page any more.
  if (!d.el.isConnected) d.el = uid ? $(`.card[data-uid="${CSS.escape(uid)}"]`) : $(`.tk[data-key="${CSS.escape(d.el.dataset.key)}"]`);
  if (!d.el || (uid ? !d.card : !d.tickets.length)) return false;
  Drag.on = true;
  const b = d.el.getBoundingClientRect();
  d.dx = d.x - b.left;
  d.dy = d.y - b.top;
  d.clone = d.el.cloneNode(true);
  d.clone.classList.add("clone");
  d.clone.style.width = `${b.width}px`;
  const n = d.tickets?.length || 0;
  if (n > 1) d.clone.insertAdjacentHTML("beforeend", `<span class="nbadge">${n}</span>`);
  document.body.append(d.clone);
  if (uid) d.el.classList.add("lifted");
  else d.tickets.forEach((t) => $(`.tk[data-key="${CSS.escape(t.key)}"]`)?.classList.add("lifted"));
  $("#win").classList.add("dragging");
  $("#win").classList.toggle("from-jira", !uid);
  for (const col of $$(".col")) {
    const to = col.dataset.col;
    const does = uid ? rule(d.card, to) : to === "working" ? (n > 1 ? `Start ${n} threads` : "Start a thread") : "";
    col.classList.add(does ? "can" : "no");
    $(".act", col).textContent = does || (uid ? why(d.card, to) : "");
  }
  return true;
}
function letGo(ok) {
  const d = Drag.from;
  Drag.from = null;
  if (!Drag.on) return;
  Drag.on = false;
  Drag.moved = true;
  setTimeout(() => (Drag.moved = false), 0);
  d.clone.remove();
  $("#win").classList.remove("dragging", "from-jira");
  $$(".lifted").forEach((x) => x.classList.remove("lifted"));
  for (const col of $$(".col")) {
    col.classList.remove("can", "no", "over");
    $(".act", col).textContent = "";
  }
  drawLanes();
  if (!ok || !d.to) return;
  if (d.tickets) startDialog(d.tickets);
  // The card as it is now: it can have a new state since the drag began.
  else if (cardOf(d.card.uid) && rule(cardOf(d.card.uid), d.to)) drop(cardOf(d.card.uid), d.to);
}
document.addEventListener("pointerup", () => letGo(true));
document.addEventListener("pointercancel", () => letGo(false));
