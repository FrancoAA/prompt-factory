"use strict";
// The ticket panel: its state card, its tabs and the Activity timeline.

function openDrawer(key) {
  // A ticket opens on the board.
  if (ui.view === "stats") {
    ui.view = "board";
    document.body.classList.remove("view-stats");
  }
  ui.menuOpen = false;
  if (ui.dismiss?.key !== key) ui.dismiss = null;
  if (ui.drawerKey !== key) {
    $("#composer-text").value = "";
    ui.composerOpen = null;
  }
  if (ui.drawerKey !== key) {
    ui.replyTo = null;
    $("#jc-text").value = "";
  }
  ui.drawerKey = key;
  ui.drawerReturn = key;
  // A thread that works, waits for the user or stopped: the Thread tab first.
  ui.drawerTab = laneThread(ticket(key))?.state ? "thread" : run(key) ? "agent" : "ticket";
  loadDetails(key, { maxAge: 60_000 });
  render();
  // The focus goes into the panel, so the keyboard continues there.
  $("#drawer-title")?.focus({ preventScroll: true });
  // A docked panel leaves the board in view: show the selected card.
  document.querySelector(`#board .card[data-key="${CSS.escape(key)}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
function closeDrawer() {
  const back = ui.drawerReturn;
  ui.drawerKey = null;
  ui.dismiss = null;
  render();
  focusCard(back);
}

/** The panel tabs. "Thread" shows when the card has an agent thread, "Merge request" when it has one. */
const tabs = () => [...(laneThread(ticket(ui.drawerKey)) ? ["thread"] : []), "agent", "ticket", "comments", ...(ticketMr(ui.drawerKey) ? ["mr"] : [])];
function showTab(tab) {
  ui.drawerTab = tab;
  // Comments and attachments: read again when the copy is older than a minute.
  if (tab === "ticket" || tab === "comments") loadDetails(ui.drawerKey, { maxAge: 60_000 });
  renderDrawer();
}
$("#drawer-tabs").addEventListener("click", (e) => {
  const b = e.target.closest("[data-tab]");
  if (b) showTab(b.dataset.tab);
});
$("#drawer-tabs").addEventListener("keydown", (e) => {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  const list = tabs();
  const i = list.indexOf(ui.drawerTab) + (e.key === "ArrowRight" ? 1 : -1);
  showTab(list[(i + list.length) % list.length]);
  $(`#drawer-tabs [data-tab="${ui.drawerTab}"]`).focus();
});

function renderDrawer() {
  const drawer = $("#drawer");
  const t = ui.drawerKey && ticket(ui.drawerKey);
  syncDock();
  if (!t) {
    drawer.classList.add("hidden");
    return;
  }
  drawer.classList.remove("hidden");
  const r = run(t.key);
  const card = stateCard(t, r);
  // A card with a list (findings, questions, details) folds, so the tabs keep their room.
  // Closed by default on small screens; the user's choice stays for this ticket and state.
  const foldable = !!card.html;
  const ck = `${t.key}|${r ? r.phase : readiness(t.key)?.verdict || "none"}`;
  // Items to send stay in view: the user sees them before the send button.
  const open = !foldable || (ui.stateOpen.get(ck) ?? (card.keepOpen || !smallPanel()));
  const menu = menuItems(t, r);
  if (!menu.length && ui.menuOpen === "more") ui.menuOpen = false;
  const link = (url, icon, label) => `<button class="btn ghost xs" data-url="${esc(url)}">${ic(icon)}${esc(label)}${ic("external")}</button>`;
  const links = isMrCard(t)
    ? [link(t.url, "gitMerge", "GitLab")]
    : t.local
      ? [`<span class="tag-local" title="Only Prompt Factory has this task">Local task</span>`, ...(snap.connected ? [`<button class="btn ghost xs" data-act="to-jira">${ic("upload")}Create in Jira</button>`] : [])]
      : [link(t.url, "ticket", "Jira")];
  links.push(threadLinksHtml(t));

  const busyBtn = (act) => ui.busy.has(`${t.key}:${act}`);
  const actionBtn = (a, i) => {
    const kind = a.kind || (i === 0 ? "primary" : "outline");
    const pending = a.act && busyBtn(a.act);
    return `<button class="btn sm ${kind}" ${a.act ? `data-act="${a.act}"` : `data-url="${esc(a.url)}"`}${a.tip ? ` title="${esc(a.tip)}"` : ""} ${pending || a.disabled ? "disabled" : ""}>${
      pending ? spinner() : a.icon ? ic(a.icon) : ""
    }${esc(a.label)}</button>`;
  };
  const menuHtml = menu
    .map((m, i) => {
      if (m.head) return `${i ? '<div class="sep"></div>' : ""}<div class="menu-head">${esc(m.head)}</div>`;
      return `${m.danger && i > 0 ? '<div class="sep"></div>' : ""}<button role="menuitem" data-act="${m.act}" class="${m.danger ? "danger" : ""} ${m.compact ? "compact" : ""}">${ic(m.icon)}<div><b>${esc(m.label)}</b>${
        m.hint ? `<span>${esc(m.hint)}</span>` : ""
      }</div></button>`;
    })
    .join("");

  // One row: icon, title, short facts, actions. The explanation is the tooltip.
  // A card with a list shows its actions under the list while the list is open.
  const meta = open ? card.meta : card.sum || card.meta;
  const stateHead = `${card.icon}<span class="state-t"${card.tip ? ` title="${esc(card.tip)}"` : ""}>${esc(card.title)}</span>${
    meta ? `<span class="state-m" title="${esc(meta)}">${esc(meta)}</span>` : ""
  }`;
  const rowActs = !(foldable && open);
  const acts = card.actions.length ? `<div class="state-acts${rowActs ? "" : " below"}">${card.actions.map(actionBtn).join("")}</div>` : "";
  setHtml($("#drawer-head"), `
    <div class="dh-bar">${t.issueType ? typeIcon(t.issueType) : ""}<button class="key-copy" data-copy="${esc(t.key)}" data-copy-what="Ticket key copied" title="Copy ${esc(t.key)}">${esc(t.key)}${ic("copy")}</button>${statusBadgeHtml(t)}
      <span class="spacer"></span>
      ${
        menu.length
          ? `<div class="menu-wrap"><button class="btn ghost-muted icon-sm" data-act="menu" title="More actions" aria-label="More actions" aria-haspopup="menu" aria-expanded="${ui.menuOpen === "more"}">${ic("more")}</button>
        <div class="menu ${ui.menuOpen === "more" ? "" : "hidden"}" role="menu" aria-label="More actions">${menuHtml}</div></div>`
          : ""
      }
      <button class="btn ghost-muted icon-sm" data-act="close" title="Close (Esc)" aria-label="Close">${ic("x")}</button></div>
    <h2 id="drawer-title" tabindex="-1">${esc(t.summary)}</h2>
    ${
      t.reporter || t.created
        ? `<p class="dh-meta">${t.reporter ? `${isMrCard(t) ? "Opened" : "Reported"} by <b>${esc(t.reporter)}</b>` : ""}${t.reporter && t.created ? " · " : ""}${
            t.created ? `<time datetime="${esc(t.created)}" title="Created ${esc(day(t.created))}">${t.reporter ? "" : "Created "}${date(t.created)}</time>` : ""
          }</p>`
        : ""
    }
    <div class="dh-links">${links.join("")}</div>
    <div class="state ${card.tone}" role="status">
      <div class="state-row">${
        foldable
          ? `<button class="state-h state-toggle" data-act="state-toggle" data-ck="${esc(ck)}" data-field="state-toggle" aria-expanded="${open}" aria-controls="state-body" title="${open ? "Hide" : "Show"} the details">${stateHead}<span class="state-chev">${ic("chevronDown")}</span></button>`
          : `<div class="state-h">${stateHead}</div>`
      }${rowActs ? acts : ""}</div>
      ${foldable ? `<div class="state-body" id="state-body" ${open ? "" : "hidden"}>${card.html}</div>` : ""}
      ${rowActs ? "" : acts}
    </div>`);
  $("#drawer-head").querySelectorAll(".q-answer").forEach(growTextarea);
  // An open card that leaves the tabs too little room starts closed (until the user opens it).
  if (foldable && open && !card.keepOpen && !ui.stateOpen.has(ck) && $("#drawer-body").clientHeight < 240) {
    ui.stateOpen.set(ck, false);
    return renderDrawer();
  }

  const mr = ticketMr(t.key);
  if (!mr && ui.drawerTab === "mr") ui.drawerTab = r ? "agent" : "ticket";
  const th = laneThread(t);
  if (!th && ui.drawerTab === "thread") ui.drawerTab = r ? "agent" : "ticket";
  $("#tab-thread").classList.toggle("hidden", !th);
  $("#tab-mr").classList.toggle("hidden", !mr);
  $("#tab-mr-dot").className = mr ? `tab-dot tone-${mrTone(mr)}` : "tab-dot";
  $("#tab-mr").title = mr ? mrLine(mr) : "";
  document.querySelectorAll("#drawer-tabs button").forEach((b) => {
    const on = b.dataset.tab === ui.drawerTab;
    b.classList.toggle("on", on);
    b.setAttribute("aria-selected", String(on));
    b.tabIndex = on ? 0 : -1;
  });
  const details = ui.details[t.key];
  const nComments = details?.data?.comments.length;
  $("#tab-comments-count").textContent = nComments ? String(nComments) : "";
  const tabHtml = { thread: threadTab, agent: agentTab, ticket: ticketTab, comments: commentsTab, mr: (t, r) => mrBoxHtml(t, r, mr) }[ui.drawerTab] || agentTab;
  const bodyEl = $("#drawer-body");
  // The Thread tab follows the newest step while the user reads the end.
  const atEnd = bodyEl.scrollHeight - bodyEl.scrollTop - bodyEl.clientHeight < 80;
  setHtml(bodyEl, tabHtml(t, r));
  renderComposer(t, r);
  renderJiraComposer(t);

  // Scroll after the composers show, because they change the body's height.
  // The Merge request tab stays where it is: the user can write a note there.
  const view =
    ui.drawerTab === "mr" ? `${t.key}|mr` : ui.drawerTab === "thread" ? `${t.key}|thread|${th?.id}` : `${t.key}|${ui.drawerTab}|${r?.phase}|${r?.events.length}|${ui.drawerTab === "agent" ? "" : details?.at}`;
  if (ui.drawerView !== view) {
    ui.drawerView = view;
    const body = $("#drawer-body");
    // The newest step and the newest comment are at the bottom. The state card already shows what waits for you.
    if ((r && ui.drawerTab === "agent" && isBusy(r)) || ui.drawerTab === "comments" || ui.drawerTab === "thread") body.scrollTop = body.scrollHeight;
    else body.scrollTop = 0;
  } else if (ui.drawerTab === "thread" && atEnd) bodyEl.scrollTop = bodyEl.scrollHeight;
}

/** The thread the user talks to: the one that waits, else the implementation agent. */
function talkThread(r) {
  return r && ((r.phase === "needsInput" || r.phase === "stopped") && r.waitingOn === "qa" ? r.qaThread : r.implThread);
}

/**
 * The Thread tab's message box. It shows in full when the agent works (the
 * message steers it), waits for an answer, or stopped. In the other states
 * one row ("Message the agent…") opens it.
 */
function renderComposer(t, r) {
  const wrap = $("#composer");
  const th = ui.drawerTab === "thread" ? laneThread(t) : null;
  const approval = !!th && (ui.threadData[th.id]?.data?.approval || (th.kind !== "step" && th.state === "input" && r?.pendingRequests > 0));
  const can = !!th && !approval;
  wrap.classList.toggle("hidden", !can);
  if (!can) return;
  const answer = th.state === "input";
  const open = !!th.state || ui.composerOpen === t.key;
  $("#composer-quiet").classList.toggle("hidden", open);
  $(".composer", wrap).classList.toggle("hidden", !open);
  const box = $("#composer-text");
  const who = th.kind === "qa" ? "the QA agent" : th.kind === "step" ? th.label : "the agent";
  if (!box.dataset.sending) {
    const ph = answer ? "Answer the agent…" : th.state === "running" ? "Steer the agent…" : th.state === "stopped" ? "Tell the agent how to continue…" : `Message ${who}…`;
    box.placeholder = ph;
    box.setAttribute("aria-label", ph.replace("…", ""));
  }
  const qaAfter = !r || !boardHasQa(r) ? "" : r.qaEnabled ? "Then QA checks the work again." : "QA does not start by itself.";
  let hint = "";
  if (answer) hint = "Enter sends. Shift+Enter adds a line.";
  else if (th.state === "running") hint = "It reads your message at its next step.";
  else if (th.kind !== "impl") hint = th.state === "stopped" && th.kind === "qa" ? "The QA agent continues." : "It starts a new turn in T3 Code.";
  else if (r?.phase === "stopped") hint = `The agent continues on its branch. ${qaAfter}`;
  else if (r?.phase === "passed") hint = `The agent continues on its branch. ${qaAfter}${r.mr ? " The merge request changes only when the agent pushes again." : ""}`;
  else if (r?.phase === "needsYou") hint = `The agent works on your message. ${qaAfter}`;
  else if (r?.phase === "implDone") hint = `The agent continues on its branch. ${qaAfter}`;
  else if (r?.phase === "failed") hint = "The agent gets your message and continues.";
  $("#composer-hint").textContent = hint.trim();
  $("#composer-send").disabled = !box.value.trim() || !!box.dataset.sending;
  // The options of the question, as buttons.
  const opts = answer && th.kind !== "step" ? answerOptions(r?.question) : [];
  const chips = $("#composer-chips");
  chips.classList.toggle("hidden", !opts.length);
  setHtml(chips, opts.map((o) => `<button type="button" class="chip" data-opt="${esc(o.id)}" title="${esc(o.text)}"><b>${esc(o.id)}</b>${esc(clip(o.text, 48))}</button>`).join(""));
}
$("#composer-chips").addEventListener("click", (e) => {
  const b = e.target.closest("[data-opt]");
  if (!b) return;
  const box = $("#composer-text");
  box.value = b.dataset.opt;
  $("#composer-send").disabled = false;
  box.focus();
});

/** What is happening now, and the next step, for the panel's status card. */
/** A phone or a low window: the status card starts closed. */
const smallPanel = () => matchMedia("(max-width: 720px), (max-height: 700px)").matches;
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

function stateCard(t, r) {
  const spin = spinner();
  const st = (name) => `<span class="st">${ic(name)}</span>`;
  const repo = r ? r.projectTitle || (r.autoRepo ? "finding the repository" : "") : "";
  if (!r) {
    // A run on another board: one run for each ticket, so this board can not start one.
    const other = runAny(t.key);
    if (other) {
      const b = boardById(other.board);
      return {
        tone: needsYou(other) ? "wait" : "idle",
        icon: st("kanban"),
        title: `An agent works on it on ${b?.name || "another board"}`,
        meta: runLine(other),
        tip: "A ticket has one agent run at a time.",
        actions: [{ act: "open-other-board", label: `Open it on ${b?.name || "that board"}`, icon: "arrowRight" }],
      };
    }
    const sx = stageNow(t) || stageSent(t);
    if (sx) return stageCard(t, sx);
    if (inDoneLane(t)) return { tone: "idle", icon: st("checkCircle"), title: "This ticket is done", actions: [] };
    const v = readiness(t.key);
    const thread = v?.link ? [{ url: v.link, label: "Open the thread", icon: "external", kind: "ghost" }] : [];
    if (v?.verdict === "checking")
      return {
        tone: "run",
        icon: spin,
        title: `${v.name} checks the ticket`,
        meta: ago(v.started),
        tip: "Can an agent implement the ticket now?",
        actions: [{ act: "dispatch", label: "Start agent now", icon: "play", kind: "outline" }, ...thread],
      };
    if (v?.verdict === "alreadyDone") {
      const done = doneLane();
      return {
        tone: "wait",
        icon: st("checkCircle"),
        title: "Already done in the code",
        tip: `The code already does this. Check the evidence, then move the ticket to ${done.name}.`,
        html: v.detail ? `<div class="state-q">${esc(v.detail)}</div>` : "",
        sum: clip(v.detail || "", 90),
        actions: [
          { act: `move:${done.id}`, label: `Move to ${done.name}`, icon: "checkCircle" },
          { act: "dispatch", label: "Start agent anyway", icon: "play", kind: "ghost" },
          ...thread,
        ],
      };
    }
    if (v?.verdict === "notReady")
      return {
        tone: "wait",
        icon: st("help"),
        title: "The ticket needs more information",
        tip: `Answer what you know. Ask the reporter the rest.`,
        html: questionsHtml(v),
        sum: openQuestions(v).length ? plural(openQuestions(v).length, "open question") : "All questions answered",
        actions: [
          { act: "answers-check", label: "Check again", icon: "rotate" },
          { act: "post-questions", label: "Ask the rest in Jira", icon: "message", kind: "outline" },
          { act: "copy-questions", label: "Copy questions", icon: "copy", kind: "ghost" },
          { act: "answers-start", label: "Start agent", icon: "play", kind: "ghost" },
        ],
      };
    if (v?.verdict === "ready")
      return {
        tone: "pass",
        icon: st("checkCircle"),
        title: "Ready to implement",
        tip: `${v.name} found enough information. Its result goes into the agent's instructions.`,
        actions: [{ act: "dispatch", label: "Start agent", icon: "play" }, ...thread],
      };
    const start = { act: "dispatch", label: "Start agent", icon: "play", tip: `An agent implements it on a new branch. ${afterAgentText(boardById(t.board) || curBoard())}`.trim() };
    // In Autopilot's lane: its place in the line.
    const place = apPlace(t);
    if (place) return { tone: "idle", icon: `<span class="st tone-run">${ic("pilot")}</span>`, title: "Up next for Autopilot", meta: place === 1 ? "Next in line" : `${ordinal(place)} in line`, tip: "Autopilot starts it when an agent slot is free.", actions: [start] };
    return { tone: "idle", icon: st("bot"), title: "No agent yet", actions: [start] };
  }
  const branch = r.implThread?.branch || r.branch;
  // Where the user watches a working agent: the thread that does the work.
  const workLink = (qa) => (qa ? r.qaThread?.link : r.implThread?.link);
  const branchActs = () => {
    const acts = [];
    if (branch) acts.push({ act: "copy-branch", label: "Copy branch", icon: "copy", kind: "ghost" });
    if (r.implThread?.worktreePath) acts.push({ act: "open-worktree", label: "Open worktree", icon: "folder", kind: "ghost" });
    return acts;
  };
  const branchLine = () => [branch && `Branch ${branch}`, repo].filter(Boolean).join(" · ");
  switch (r.phase) {
    case "implementing":
    case "qa": {
      const qa = r.phase === "qa";
      const href = workLink(qa);
      const th = qa ? r.qaThread : r.implThread;
      return {
        tone: qa ? "qa" : "run",
        icon: spin,
        title: runLine(r),
        meta: [ago(r.phaseSince), harnessLabel(qa ? r.qa : r.implement), repo].filter(Boolean).join(" · "),
        actions: th?.id
          ? [{ act: "stop", label: "Stop", icon: "stop", kind: "danger-outline", tip: "Stop the agent. Its work stays." }]
          : href
            ? [{ url: href, label: "T3 Code", icon: "external", kind: "outline", tip: "Open the agent's thread in T3 Code" }]
            : [],
      };
    }
    case "stopped": {
      const qa = r.waitingOn === "qa";
      return {
        tone: "wait",
        icon: st("stop"),
        title: runLine(r),
        meta: `By you, ${ago(r.phaseSince)} ago`,
        actions: [
          { act: "continue", label: "Continue", icon: "play", tip: "Send the agent a message. It continues in the same thread." },
          qa ? { act: "qa", label: "Run QA again", icon: "shield", kind: "ghost" } : { act: "dispatch", label: "Start over", icon: "rotate", kind: "ghost" },
        ],
      };
    }
    case "needsInput": {
      const thread = talkThread(r);
      const question = { title: runLine(r), html: r.question ? `<div class="state-q">${esc(r.question)}</div>` : "", sum: clip(r.question || "", 90) };
      // The code already does what the ticket asks: no QA, no merge request.
      if (r.noChange)
        return {
          ...question,
          tone: "wait",
          icon: st("help"),
          tip: "The agent changed nothing. Mark the ticket done, or reply to ask for a change.",
          actions: [{ act: "done", label: "Mark as done", icon: "checkCircle" }],
        };
      if (r.pendingRequests > 0)
        return {
          tone: "wait",
          icon: st("alert"),
          title: runLine(r),
          meta: "Answer it in T3 Code",
          tip: "Answer the approval in T3 Code.",
          actions: thread?.link ? [{ url: thread.link, label: "T3 Code", icon: "external", tip: "Open the agent's thread in T3 Code" }] : [],
        };
      return {
        ...question,
        tone: "wait",
        icon: st("help"),
        meta: r.question ? "" : "See the last step below",
        tip: "Answer in the box at the bottom of the panel.",
        actions: [],
      };
    }
    case "implDone": {
      if (boardHasQa(r))
        return {
          tone: "wait",
          icon: st("shield"),
          title: runLine(r),
          meta: "Automatic QA is off",
          actions: [{ act: "qa", label: "Start QA", icon: "shield" }, ...branchActs()],
        };
      // A board with no QA step: the agent's result ends the agent work.
      const mr = r.mr ? [{ act: "tab-mr", label: `Merge request !${r.mr.iid}`, icon: "gitMerge", kind: "outline" }] : snap.gitlab && r.implThread?.id ? [{ act: "mr", label: "Open merge request", icon: "gitMerge" }] : [];
      return {
        tone: "pass",
        icon: st("checkCircle"),
        title: runLine(r),
        meta: branchLine(),
        actions: [...mr, ...branchActs()],
      };
    }
    case "passed": {
      const title = `${runLine(r)}${r.round > 1 ? ` in round ${r.round}` : ""}`;
      if (r.mrStep === "pushing")
        return { tone: "pass", icon: spin, title, meta: "Pushing the branch", tip: "The agent pushes the branch. Then Prompt Factory opens the merge request.", actions: [] };
      const canMr = snap.gitlab && r.implThread?.id;
      if (r.mr) {
        // The merge request section under this card shows the details.
        return {
          tone: "pass",
          icon: st("checkCircle"),
          title,
          meta: r.mr.state === "closed" ? "Merge request closed; the branch stays" : "",
          html: notesHtml(r),
          actions:
            r.mr.state === "closed" && canMr
              ? [{ act: "mr", label: "Open a new merge request", icon: "gitMerge" }]
              : [{ act: "tab-mr", label: `Merge request !${r.mr.iid}`, icon: "gitMerge", kind: "outline" }],
        };
      }
      const acts = canMr ? [{ act: "mr", label: r.mrStep === "error" ? "Try again" : "Open merge request", icon: "gitMerge" }] : [];
      if (r.mrStep === "error")
        return { tone: "fail", icon: st("alert"), title: "Could not open the merge request", meta: clip(r.mrError, 240), actions: [...acts, ...branchActs()] };
      return { tone: "pass", icon: st("checkCircle"), title, meta: branchLine(), html: notesHtml(r), actions: [...acts, ...branchActs()] };
    }
    case "needsYou": {
      const list = findingList(r);
      const kept = list.filter((f) => !f.dismissed).length;
      const all = list.length > 0 && kept === 0;
      const send = kept === list.length ? "Send findings back" : `Send ${kept} finding${kept === 1 ? "" : "s"} back`;
      return {
        tone: "wait",
        icon: `<span class="st tone-fail">${ic("xCircle")}</span>`,
        title: runLine(r),
        meta: all ? "All findings dismissed" : r.question || `Round ${r.round}`,
        tip: all
          ? "You dismissed all findings. Mark the ticket done, or run QA again."
          : "Send the findings back for one more round, or mark the ticket done.",
        html: findingsHtml(r) + notesHtml(r),
        // The title has the count; the summary shows what the first one says.
        sum:
          kept === list.length
            ? `${clip(list[0]?.text || "", 90)}${list.length > 1 ? ` · ${list.length - 1} more` : ""}`
            : `${kept} of ${plural(list.length, "finding")} to send back`,
        actions: all
          ? [{ act: "done", label: "Mark as done", icon: "checkCircle" }, ...(r.implThread?.id ? [{ act: "qa", label: "Run QA again", icon: "shield" }] : []), ...branchActs()]
          : [{ act: "sendback", label: send, icon: "reply" }, { act: "done", label: "Mark as done", icon: "checkCircle" }, ...branchActs()],
      };
    }
    case "failed": {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      const hasThread = r.implThread?.id || r.qaThread?.id;
      return {
        tone: "wait",
        icon: `<span class="st tone-fail">${ic("alert")}</span>`,
        title: runLine(r),
        meta: ev ? ev.text.replace(/\.$/, "") : "The agent stopped with no result",
        html: ev?.detail ? `<details class="state-details"><summary>Details</summary><pre>${esc(ev.detail)}</pre></details>` : "",
        actions: hasThread
          ? [
              { act: "retry", label: "Ask for the result again", icon: "rotate" },
              { act: "dispatch", label: "Start over", icon: "play" },
            ]
          : [{ act: "dispatch", label: "Start again", icon: "play" }],
      };
    }
  }
  return { tone: "idle", icon: st("circle"), title: r.phase, actions: [] };
}

/** Rare or destructive actions, kept out of the way in the ⋯ menu. */
function menuItems(t, r) {
  const items = [];
  // While an agent works, the run has no menu items: the agent thread link steers or stops it.
  if (r && !isBusy(r)) {
    if ((r.phase === "passed" || r.phase === "needsYou") && r.implThread?.id) items.push({ act: "qa", icon: "shield", label: "Run QA again", hint: "A new QA agent checks the branch." });
    if (r.phase !== "passed" && r.phase !== "needsYou" && r.implThread?.id)
      items.push({ act: "done", icon: "checkCircle", label: "Mark as done", hint: boardHasQa(r) ? "No more QA rounds." : `The ticket moves to ${lane(doneLaneOf(curBoard()))?.name || "the last lane"}.` });
    if (!inDoneLane(t) && r.phase !== "needsInput")
      items.push({ act: "dispatch", icon: "rotate", label: "Start over with a new agent", hint: "New thread and new branch. The old ones stay." });
  }
  // The keyboard path for a drag: move the ticket in Jira.
  const moves = lanes().filter((c) => c.id !== t.column);
  items.push({ head: "Move to" });
  for (const c of moves) items.push({ act: `move:${c.id}`, icon: laneIcon(c), label: c.name, compact: true });
  const stages = boardById(t.board)?.stages || [];
  if (stages.length) {
    items.push({ head: "Run a stage" });
    for (const x of stages) items.push({ act: `run-stage:${x.id}`, icon: "bot", label: x.name, compact: true });
  }
  const own = snap.config.actions || [];
  if (own.length) {
    items.push({ head: "Run an action" });
    for (const a of own) items.push({ act: `run-action:${a.id}`, icon: KINDS[a.kind]?.icon || "zap", label: a.name, compact: true });
  }
  // A ticket with agent work has T3 threads: settle them when you finish with the ticket.
  if (snap.t3Online && (r || (snap.actionRuns || []).some((x) => x.key === t.key && x.link))) {
    items.push({ head: "Agent threads" });
    items.push({ act: "settle", icon: "inbox", label: "Settle agent threads", compact: true });
  }
  if (t.local && !isMrCard(t)) {
    items.push({ head: "Task" });
    items.push({ act: "edit-task", icon: "pencil", label: "Edit task…", compact: true });
    if (snap.connected && !isBusy(r)) items.push({ act: "to-jira", icon: "upload", label: "Create in Jira…", compact: true });
  }
  if (!cardWorks(t)) items.push({ act: "remove-card", icon: "x", label: "Remove from the board", hint: t.local && !isMrCard(t) ? "The task is deleted." : "", danger: true });
  return items;
}

const EV_ICON = {
  start: ["run", "play"],
  jira: ["", "refresh"],
  warn: ["wait", "alert"],
  question: ["wait", "help"],
  answer: ["run", "reply"],
  stop: ["wait", "stop"],
  done: ["pass", "check"],
  qa: ["qa", "shield"],
  pass: ["pass", "check"],
  fail: ["fail", "x"],
  error: ["fail", "alert"],
  info: ["", "branch"],
  pr: ["pass", "gitMerge"],
  review: ["wait", "message"],
  autopilot: ["run", "pilot"],
};

// Runs saved before the backend fix say "· low ·". Show the same casing as the rest of the UI.
const effortCase = (s) => s.replace(/ · (minimal|low|medium|high|xhigh|max)\b/g, (_, w) => ` · ${w[0].toUpperCase()}${w.slice(1)}`);
// Runs saved before the state names were fixed say "Agent asks a question".
const oldNames = (s) => s.replace(/^(QA agent|Agent) asks a question$/, (_, w) => (w === "QA agent" ? "QA agent waits for your answer" : "Waits for your answer"));
const isPath = (s) => /^\/\S+$/.test(String(s).trim());

/** One step of the timeline. `quiet`: the state card shows this detail. */
function evHtml(e, quiet) {
  const [cls, icon] = EV_ICON[e.kind] || EV_ICON.info;
  let body = "";
  if (!quiet && isPath(e.detail) && !e.items.length) {
    // A path: one line with a copy button, not a block.
    body = `<div class="ev-path"><span class="mono" title="${esc(e.detail)}">${esc(e.detail.trim().split("/").slice(-2).join("/"))}</span><button class="btn ghost-muted xs" data-copy="${esc(e.detail.trim())}" data-copy-what="Path copied" aria-label="Copy path">${ic("copy")}</button></div>`;
  } else if (!quiet && (e.detail || e.items.length)) {
    const long = e.detail.length > 420 || e.detail.split("\n").length > 6 || e.items.length > 4;
    body = `<div class="quote md ${long ? "clamp" : ""}">${mdHtml(e.detail)}${e.items.length ? `<ul>${e.items.map((x) => `<li>${mdInline(x)}</li>`).join("")}</ul>` : ""}</div>${
      long ? `<button class="more-btn" data-more aria-expanded="false">Show more</button>` : ""
    }`;
  }
  return `<div class="ev ${e.kind === "jira" ? "minor" : ""}"><div class="ic ${cls}">${ic(icon)}</div><div><div class="what"><span>${esc(oldNames(effortCase(e.text)))}</span><span class="when">${clock(e.at)}</span></div>${body}</div></div>`;
}

const ACTION_STATE = {
  running: ["run", "loader", "Running"],
  ok: ["pass", "check", "Finished"],
  failed: ["fail", "alert", "Failed"],
  input: ["wait", "help", "Waiting for you"],
  waits: ["wait", "help", "Waiting for you"],
  stopped: ["wait", "stop", "Stopped"],
};
