"use strict";
// The frame of the app: the sidebar, the top bar, the bar over the board, and the layout.

/**
 * The icon and tone of a run's state, shared by cards, sidebar rows and the panel.
 * Amber means "your turn" for every state that waits for the user; a failure
 * shows red only on its icon (`iconTone`).
 */
function runLook(r) {
  const st = (name) => `<span class="st">${ic(name)}</span>`;
  switch (r.phase) {
    case "implementing":
      return { tone: "run", iconTone: "run", icon: spinner() };
    case "qa":
      return { tone: "qa", iconTone: "qa", icon: spinner() };
    case "needsInput":
      return { tone: "wait", iconTone: "wait", icon: st(r.pendingRequests > 0 ? "alert" : "help") };
    case "implDone":
      return boardHasQa(r) ? { tone: "wait", iconTone: "wait", icon: st("shield") } : { tone: "pass", iconTone: "pass", icon: st("checkCircle") };
    case "passed":
      return { tone: "pass", iconTone: "pass", icon: st("checkCircle") };
    case "needsYou":
      return { tone: "wait", iconTone: "fail", icon: st("xCircle") };
    case "failed":
      return { tone: "wait", iconTone: "fail", icon: st("alert") };
    case "stopped":
      return { tone: "wait", iconTone: "wait", icon: st("stop") };
  }
  return { tone: "idle", iconTone: "idle", icon: st("circle") };
}
/** The user said the ticket is done (not QA). */
const doneByYou = (r) => r.phase === "passed" && /^Marked done by you/.test([...(r.events || [])].reverse().find((e) => e.kind === "pass")?.text || "");

/** The run's QA blockers. Older runs keep only the texts. */
const findingList = (r) => (r.findingInfo?.length ? r.findingInfo : (r.findings || []).map((text) => ({ text })));

/**
 * QA blockers with their proof: the ticket requirement and the evidence.
 * When the ticket waits for the user, each one can be dismissed with a reason.
 */
function findingsHtml(r) {
  const list = findingList(r);
  if (!list.length) return "";
  const canDismiss = r.phase === "needsYou";
  const proof = (f) =>
    f.requirement || f.evidence
      ? `<div class="f-proof">${f.requirement ? `<span><b>Ticket:</b> ${esc(f.requirement)}</span>` : ""}${f.evidence ? `<span><b>Evidence:</b> ${esc(f.evidence)}</span>` : ""}</div>`
      : "";
  const control = (f, i) => {
    if (!canDismiss) return "";
    if (f.dismissed)
      return `<div class="f-dismissed"><span>You dismissed it: ${esc(f.dismissed)}</span><button class="btn ghost-muted xs" data-act="undismiss:${i}">${ic("rotate")}Undo</button></div>`;
    const d = ui.dismiss;
    if (d && d.key === r.key && d.i === i)
      return `<form class="f-why" data-dismiss="${i}">
        <input class="input" name="why" data-field="why-${i}" maxlength="500" value="${esc(d.text)}" placeholder="Why? The next QA round reads this." aria-label="Why you dismiss finding ${i + 1}" autocomplete="off" />
        <button class="btn xs primary" type="submit">Dismiss</button>
        <button class="btn xs ghost-muted" type="button" data-act="dismiss-cancel">Cancel</button>
      </form>`;
    return `<button class="btn ghost-muted xs f-dismiss" data-act="dismiss:${i}" title="This finding does not go back, and QA must not report it again">${ic("x")}Dismiss</button>`;
  };
  return `<ol class="findings">${list
    .map((f, i) => `<li class="${f.dismissed ? "is-dismissed" : ""}"><span class="f-text">${esc(f.text)}</span>${proof(f)}${control(f, i)}</li>`)
    .join("")}</ol>`;
}

/** Findings that did not go back: minor ones and the reviewer's notes and drops. */
function notesHtml(r) {
  const n = r.notes?.length || 0;
  if (!n) return "";
  return `<details class="state-details notes"><summary>${n} note${n === 1 ? "" : "s"} that did not go back</summary><ul>${r.notes
    .map((x) => `<li>${esc(x)}</li>`)
    .join("")}</ul></details>`;
}

/**
 * The name of a run's state. One name per state, used on cards, in the
 * sidebar, the panel, toasts and notifications (DESIGN.md → State names).
 */
function runLine(r) {
  switch (r.phase) {
    case "implementing":
      if (r.fixing) return { conflicts: "Fixing merge conflicts", review: "Fixing review comments" }[r.fixing] || "Fixing the pipeline";
      return r.round > 1 ? `Fixing QA findings · round ${r.round}` : "Working";
    case "qa":
      return `QA checking${r.round > 1 ? ` · round ${r.round}` : ""}`;
    case "needsInput":
      if (r.noChange) return "No code change needed";
      return r.pendingRequests > 0 ? "Waiting for approval" : r.waitingOn === "qa" ? "QA waiting for you" : "Waiting for you";
    case "implDone":
      return boardHasQa(r) ? "Ready for QA" : "Finished";
    case "passed":
      return doneByYou(r) ? "Marked done" : "QA passed";
    case "needsYou":
      return `QA failed · ${r.findings.length} finding${r.findings.length === 1 ? "" : "s"}`;
    case "failed":
      return "Failed";
    case "stopped":
      return r.waitingOn === "qa" ? "QA stopped" : "Stopped";
  }
  return r.phase;
}

/** One line about a merge request: "!12 · Pipeline passed · 1 of 2 approvals". */
function mrLine(mr) {
  const parts = [`!${mr.iid}`];
  // Only T3 Code's link is known.
  if (!mr.projectId) parts.push(mr.projectPath || "Linked in T3 Code");
  else if (mr.state === "merged") parts.push("Merged");
  else if (mr.state === "closed") parts.push("Closed");
  else {
    if (mr.draft) parts.push("Draft");
    const p = mr.pipelineStatus;
    if (p === "success") parts.push("Pipeline passed");
    else if (p === "failed") parts.push("Pipeline failed");
    else if (["running", "pending", "created", "preparing", "waiting_for_resource"].includes(p)) parts.push("Pipeline running");
    else if (p) parts.push(`Pipeline ${p.replace(/_/g, " ")}`);
    if (mr.approvalsRequired > 0) parts.push(`${mr.approvedBy} of ${mr.approvalsRequired} approvals`);
    else if (mr.approvedBy > 0) parts.push(`${mr.approvedBy} approval${mr.approvedBy === 1 ? "" : "s"}`);
    if (mr.hasConflicts) parts.push("Conflicts");
    else if (mr.rebaseInProgress) parts.push("Rebasing");
    else if (mr.behind > 0) parts.push(`${mr.behind} behind`);
    if (mr.trainStatus) parts.push("On the merge train");
    else if (mr.autoMerge) parts.push("Auto-merge");
  }
  return parts.join(" · ");
}
function mrTone(mr) {
  if (mr.state === "merged") return "pass";
  if (mr.state === "closed") return "idle";
  if (mr.pipelineStatus === "failed" || mr.hasConflicts) return "fail";
  if (mr.pipelineStatus === "success") return "pass";
  return "run";
}
/** The ticket's merge request: the run's, else one that GitLab search found. */
const ticketMr = (key) => snap.mrs?.[key] || null;

const PIPE_RUNNING = ["running", "pending", "created", "preparing", "waiting_for_resource", "scheduled"];
/** Why GitLab cannot merge now, from `detailed_merge_status`. "" = it can. */
function mrBlocker(mr, hasAgent) {
  if (mr.rebaseInProgress) return "GitLab is rebasing the branch.";
  if (mr.hasConflicts || mr.mergeStatus === "conflict")
    return `It has conflicts with ${mr.targetBranch}. A rebase in GitLab cannot fix them. ${
      hasAgent ? "The developer agent can fix them." : "Fix them in GitLab or on your computer."
    }`;
  const need = Math.max(0, mr.approvalsRequired - mr.approvedBy);
  const map = {
    mergeable: "",
    ci_still_running: "",
    not_approved: need ? `It needs ${need} more approval${need === 1 ? "" : "s"}.` : "It needs approval.",
    discussions_not_resolved: "Resolve all threads first.",
    need_rebase: `Rebase it onto ${mr.targetBranch} first.`,
    ci_must_pass: "The pipeline must pass first.",
    draft_status: "It is a draft. Mark it ready first.",
    requested_changes: "A reviewer requested changes.",
    merge_request_blocked: "Another merge request blocks it.",
    jira_association_missing: "GitLab needs a Jira key in the title or the description.",
    not_open: "It is not open.",
    merge_time: "A rule does not let it merge at this time.",
    security_policy_violations: "A security policy blocks it.",
    commits_status: "A commit status rule blocks it.",
    approvals_syncing: "GitLab is checking if it can merge.",
    checking: "GitLab is checking if it can merge.",
    unchecked: "GitLab is checking if it can merge.",
    preparing: "GitLab is checking if it can merge.",
  };
  return mr.mergeStatus in map ? map[mr.mergeStatus] : `GitLab cannot merge it: ${mr.mergeStatus.replace(/_/g, " ")}.`;
}

/** The Merge request tab: its state, why GitLab cannot merge yet, and what you can do. */
function mrBoxHtml(t, r, mr) {
  const open = mr.state === "opened";
  // Only T3 Code's link is known: GitLab is not connected, or did not answer yet.
  const basic = !mr.projectId;
  const badge = mr.state === "merged" ? ["pass", "Merged"] : mr.state === "closed" ? ["idle", "Closed"] : !mr.state ? ["idle", "State unknown"] : mr.draft ? ["idle", "Draft"] : ["run", "Open"];
  const p = mr.pipelineStatus;
  const pipe = !p
    ? ["idle", "No pipeline"]
    : p === "success"
      ? ["pass", "Passed"]
      : p === "failed"
        ? ["fail", "Failed"]
        : PIPE_RUNNING.includes(p)
          ? ["run", "Running"]
          : ["idle", p.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase())];
  const rows = [];
  const row = (label, value, tone = "") => rows.push(`<dt>${label}</dt><dd class="${tone ? `tone-${tone}` : ""}">${value}</dd>`);
  if (mr.sourceBranch) row("Branch", `<span class="mono">${esc(mr.sourceBranch)}</span><span class="sub">into <span class="mono">${esc(mr.targetBranch)}</span></span>`);
  if (mr.author) row("Author", esc(mr.author));
  if (open) row("Pipeline", mr.pipelineUrl ? `<a href="#" class="link" data-url="${esc(mr.pipelineUrl)}">${esc(pipe[1])}</a>` : esc(pipe[1]), pipe[0]);
  if (open && (mr.approvalsRequired > 0 || mr.approvedBy > 0))
    row("Approvals", mr.approvalsRequired > 0 ? `${mr.approvedBy} of ${mr.approvalsRequired}` : String(mr.approvedBy), mr.approvalsRequired > 0 && mr.approvedBy >= mr.approvalsRequired ? "pass" : "");
  if (open && !basic)
    mr.hasConflicts
      ? row("Target", `Conflicts with ${esc(mr.targetBranch)}`, "fail")
      : mr.rebaseInProgress
        ? row("Target", "Rebasing…", "run")
        : mr.behind > 0
          ? row("Target", `${mr.behind} commit${mr.behind === 1 ? "" : "s"} behind ${esc(mr.targetBranch)}`)
          : row("Target", `Up to date with ${esc(mr.targetBranch)}`, "pass");
  if (open && mr.trainStatus)
    row("Merge train", { merging: "Merging", merged: "Merged", fresh: "On the train", stale: "On the train (stale)", idle: "Waiting" }[mr.trainStatus] || esc(mr.trainStatus), "run");
  else if (open && mr.autoMerge) row("Auto-merge", mr.mergeTrains ? "Goes on the train when the pipeline passes" : "Merges when the pipeline passes", "run");

  let why = "";
  const acts = [];
  if (basic)
    why = snap.gitlab
      ? "Cannot read this merge request. Check the VPN and your GitLab token."
      : "Connect GitLab to see the pipeline and merge from here.";
  else if (open) {
    // The developer agent can fix the branch when its work is complete.
    const canFix = !!r?.implThread?.id && !isBusy(r) && ["passed", "implDone", "needsYou"].includes(r.phase);
    const blocker = mrBlocker(mr, canFix);
    const running = PIPE_RUNNING.includes(p);
    const onTrain = !!mr.trainStatus;
    if (r?.fixing && isBusy(r)) why = { conflicts: "The developer agent is fixing the merge conflicts.", pipeline: "The developer agent is fixing the pipeline." }[r.fixing] || "";
    if (canFix && mr.hasConflicts) acts.push({ act: "fix-conflicts", label: "Fix the conflicts", icon: "bot" });
    if (canFix && p === "failed" && !mr.hasConflicts) acts.push({ act: "fix-pipeline", label: "Fix the pipeline", icon: "bot" });
    if (p === "failed" && mr.pipelineId && !(r?.fixing && isBusy(r))) acts.push({ act: "retry", label: "Retry the pipeline", icon: "refresh" });
    if (r?.fixing && isBusy(r)) {
      // Nothing more while the agent changes the branch.
    } else if (!mr.canMerge) why = "Your GitLab user cannot merge this merge request.";
    else if (onTrain) why = "";
    else if (mr.autoMerge) acts.push({ act: "cancel", label: "Cancel auto-merge", icon: "x" });
    else if (!blocker || (running && ["ci_must_pass", "ci_still_running", "not_approved", "discussions_not_resolved"].includes(mr.mergeStatus))) {
      // While the pipeline runs, GitLab can wait for it (auto-merge). Other blockers stay.
      if (running && blocker && mr.mergeStatus !== "ci_must_pass" && mr.mergeStatus !== "ci_still_running") why = blocker;
      else if (mr.mergeTrains)
        acts.push(running ? { act: "train", label: "Add to the train when the pipeline passes", icon: "gitMerge" } : { act: "train", label: "Add to merge train", icon: "gitMerge" });
      else acts.push(running ? { act: "auto", label: "Merge when the pipeline passes", icon: "gitMerge" } : { act: "merge", label: "Merge", icon: "gitMerge" });
    } else why = blocker;
    if (!mr.rebaseInProgress && !mr.hasConflicts && (mr.behind > 0 || mr.mergeStatus === "need_rebase") && !onTrain) acts.push({ act: "rebase", label: "Rebase", icon: "rotate" });
    if (mr.draft) acts.push({ act: "ready", label: "Mark as ready", icon: "checkCircle" });
    if (mr.mergeError && !mr.rebaseInProgress) why = [why, `Last GitLab error: ${mr.mergeError}`].filter(Boolean).join(" ");
  }
  const busy = (a) => ui.busy.has(`${t.key}:mr:${a}`);
  // One main button: with review comments that wait, it is the one that sends them.
  const main = open && r ? !openReviews(t.key) : true;
  const btn = (a, i) =>
    `<button class="btn sm ${main && i === 0 && !["ready", "cancel", "retry"].includes(a.act) ? "primary" : "outline"}" data-mr-act="${a.act}" ${busy(a.act) ? "disabled" : ""}>${busy(a.act) ? spinner() : ic(a.icon)}${esc(a.label)}</button>`;
  if (basic && !snap.gitlab) acts.push({ act: "connect", label: "Connect GitLab", icon: "gitMerge" });
  const title = mr.title.replace(/^(draft:|\[draft\]|\(draft\))\s*/i, "");
  return `<section class="mr-tab" aria-label="Merge request !${mr.iid}">
    <div class="mr-h"><span class="mr-badge tone-${badge[0]}">${badge[1]}</span><span class="mr-ref">!${mr.iid}${mr.projectPath ? ` · ${esc(mr.projectPath)}` : ""}</span>
      <button class="btn ghost xs" data-url="${esc(mr.webUrl)}">${ic("gitMerge")}Open in GitLab${ic("external")}</button></div>
    ${title ? `<h3 class="mr-title">${esc(title)}</h3>` : ""}
    ${rows.length ? `<dl class="kv">${rows.join("")}</dl>` : ""}
    ${open ? reviewsHtml(t.key, r) : ""}
    ${why || acts.length ? `<div class="mr-do">${why ? `<p class="mr-why">${esc(why)}</p>` : ""}${acts.length ? `<div class="mr-acts">${acts.map(btn).join("")}</div>` : ""}</div>` : ""}
  </section>`;
}

function sidebarTicketRow(t, r) {
  if (r.stage) return sidebarStageRow(t, r.stage);
  const look = runLook(r);
  const here = ui.drawerKey === t.key && (!r.board || r.board === curBoard().id);
  return sidebarRow(t, r.board, here, `<span class="tone-${look.iconTone}">${look.icon}</span>`, r.phaseSince, look.tone, runLine(r));
}

/** A Needs you row for a stage result that waits. */
function sidebarStageRow(t, x) {
  const tone = x.state === "failed" ? "fail" : "wait";
  const here = ui.drawerKey === t.key && x.board === curBoard().id;
  return sidebarRow(t, x.board, here, `<span class="tone-${tone}">${ic(x.state === "failed" ? "alert" : "help")}</span>`, x.finished, tone, stageNeedLine(x));
}

/** A sidebar row of a ticket: `icon` (HTML), the time since `ts`, and `line` in the colour of `tone`. */
function sidebarRow(t, board, here, icon, ts, tone, line) {
  // With more than one board, the row names the board of the run.
  const b = boards().length > 1 ? boardById(board) : null;
  return `<button class="sb-row sb-ticket ${here ? "on" : ""}" data-key="${esc(t.key)}" data-board="${esc(board || "")}" title="${esc(t.key)} · ${esc(t.summary)} · ${esc(line)}${b ? ` · ${esc(b.name)}` : ""}">
    ${icon}
    <span class="tx"><span class="top"><span class="k">${esc(keyLabel(t.key))}</span><span class="lbl">${esc(t.summary)}</span><span class="when">${ago(ts)}</span></span><span class="meta"><span class="tone-${tone}">${esc(line)}</span>${b ? `<span class="sb-board-tag">${esc(b.name)}</span>` : ""}</span></span>
  </button>`;
}

/** A board's small icon tile. */
const boardTile = (b) => `<span class="board-tile" style="--tile:${tileColor(b.id)}">${ic(b.icon || "kanban")}</span>`;

/** The Boards list at the top of the sidebar, and Stats. */
function boardsNavHtml() {
  const count = (id) => (snap.tickets || []).filter((t) => t.board === id).length;
  const stats = ui.view === "stats";
  const rows = boards()
    .map(
      (b) =>
        `<button class="sb-row ${!stats && b.id === curBoard().id ? "on" : ""}" data-board-open="${esc(b.id)}" data-open-board title="${esc(b.name)}">${boardTile(b)}<span class="lbl">${esc(b.name)}</span><span class="n">${count(b.id)}</span></button>`
    )
    .join("");
  return `<div class="sb-label">Boards</div>${rows}
    <button class="sb-row sb-quiet" data-new-board>${ic("plus")}<span class="lbl">New board</span></button>
    <div class="sb-views-gap"></div>
    <button class="sb-row ${stats ? "on" : ""}" data-open-stats>${ic("chart")}<span class="lbl">Stats</span></button>`;
}

function renderShell() {
  if (typeof renderAutopilot === "function") renderAutopilot();
  setHtml($("#sb-boards"), boardsNavHtml());
  const all = boardTickets();
  const projects = [...new Map(all.map((t) => [t.projectKey, t.projectName || t.projectKey])).entries()].sort((a, b) => a[0].localeCompare(b[0]));
  if (ui.project !== "all" && !projects.some(([k]) => k === ui.project)) ui.project = "all";

  const withRun = all.map((t) => [t, run(t.key)]).filter(([, r]) => r);
  const needs = needsYouList();
  const working = runCards().filter(([, r]) => isBusy(r) && !needsYou(r));

  const group = (label, count, rows, empty, hot) =>
    `<section class="sb-group"><div class="sb-label">${label}${count ? `<span class="n ${hot ? "tone-wait" : ""}">${count}</span>` : ""}</div>${rows || `<div class="sb-empty">${empty}</div>`}</section>`;
  const count = (key) => all.filter((t) => key === "all" || t.projectKey === key).length;

  setHtml(
    $("#sb-nav"),
    group("Needs you", needs.length, needs.map(([t, r]) => sidebarTicketRow(t, r)).join(""), "Nothing waits for you.", needs.length > 0) +
      group("Agents at work", working.length, working.map(([t, r]) => sidebarTicketRow(t, r)).join(""), "No agent is running.") +
      // One project needs no project list.
      (projects.length < 2 ? "" : group(
        "Projects",
        0,
        `<button class="sb-row ${ui.project === "all" ? "on" : ""}" data-project="all">${ic("kanban")}<span class="lbl">${snap.connected ? "All tickets" : "All tasks"}</span><span class="n">${count("all")}</span></button>` +
          projects
            .map(
              ([k, name]) =>
                `<button class="sb-row ${ui.project === k ? "on" : ""}" data-project="${esc(k)}" title="${esc(name)}"><span class="mono-tile" style="--tile:${tileColor(k)}">${esc(
                  k.slice(0, 2)
                )}</span><span class="lbl">${esc(name)}</span><span class="n">${count(k)}</span></button>`
            )
            .join(""),
        ""
      ))
  );


  const me = snap.me;
  let site = snap.config.jira.site || "";
  try {
    site = new URL(site).host;
  } catch (_) {}
  setHtml(
    $("#me"),
    me
      ? `<div class="avatar me" aria-hidden="true"></div><div class="who"><b>${esc(me.displayName)}</b><span>${esc(site)}</span></div>`
      : ""
  );

  // Top bar: where you are and what runs.
  const stats = ui.view === "stats";
  const project = ui.project === "all" ? "" : projects.find(([k]) => k === ui.project)?.[1] || ui.project;
  const name = stats ? "Stats" : curBoard().name;
  // The narrow window has no sidebar: the top bar picks the board.
  const pick = $("#tb-boards");
  pick.classList.toggle("hidden", boards().length < 2 || stats);
  setHtml(pick, optionsHtml(boards().map((b) => [b.id, esc(b.name)]), curBoard().id));
  pick.value = curBoard().id;
  // The narrow top bar has one button that switches between the board and Stats.
  const sw = $("#btn-view-compact");
  sw.toggleAttribute("data-open-stats", !stats);
  sw.toggleAttribute("data-open-board", stats);
  sw.title = sw.ariaLabel = stats ? "Board" : "Stats";
  sw.innerHTML = ic(stats ? "kanban" : "chart");
  const shown = visibleTickets().length;
  const inScope = count(ui.project);
  const narrowed = shown !== inScope;
  const busy = withRun.filter(([t, r]) => isBusy(r) && (ui.project === "all" || t.projectKey === ui.project)).length;
  const noun = mrBoard() ? "card" : snap.connected ? "ticket" : "task";
  // The number that matters most comes first: tickets that wait for you.
  setHtml(
    $("#topbar"),
    `<h1 class="${boards().length > 1 && !stats ? "tb-wide" : ""}">${esc(name)}</h1>${project && !stats ? `<span class="tb-part"><span class="sep"></span><span class="meta">${esc(project)}</span></span>` : ""}${
      needs.length
        ? `<span class="tb-part"><span class="sep"></span><button class="tb-needs" data-needs="${esc(needs[0][0].key)}" data-board="${esc(needs[0][1].board || "")}" title="${needs.length} need${needs.length === 1 ? "s" : ""} you. Open the ticket that waits longest." aria-label="${needs.length} need${needs.length === 1 ? "s" : ""} you. Open the ticket that waits longest.">${ic("help")}<span>${needs.length}<span class="tb-needs-txt"> need${needs.length === 1 ? "s" : ""} you</span></span></button></span>`
        : ""
    }<span class="tb-part tb-count${stats ? " hidden" : ""}"><span class="sep"></span><span class="meta">${narrowed ? `${shown} of ${inScope} ${noun}s` : `${shown} ${noun}${shown === 1 ? "" : "s"}`}</span></span>${
      busy
        ? `<span class="tb-part"><span class="sep"></span><span class="meta live" title="${busy} agent${busy === 1 ? "" : "s"} at work">${spinner()}<span class="live-txt">${busy} agent${busy === 1 ? "" : "s"} at work</span></span></span>`
        : ""
    }`
  );

  // A closed banner comes back after its problem goes away and then comes back.
  if (!snap.syncError) ui.syncErrorSeen = "";
  if (snap.t3Online && store.get("hiddenT3", "")) store.set("hiddenT3", "");
  setHtml(
    $("#banner"),
    (snap.syncError && ui.syncErrorSeen !== snap.syncError
      ? `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Jira sync failed</b>${esc(snap.syncError)}<div class="alert-acts">${tryAgainBtn("outline sm")}</div></div>${closeX("data-hide-sync", "Hide until the sync fails for another reason. The bar over the board then shows Sync failed.")}</div>`
      : !snap.t3Online && store.get("hiddenT3", "") !== t3State()
        ? `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>T3 Code is not running</b>${
            snap.t3Installed ? "Agents cannot start until T3 Code runs again." : "T3 Code is not installed on this computer. Agents cannot start."
          }<div class="alert-acts">${
            snap.t3Installed && !WEB ? `<button class="btn outline sm" data-t3-start>${ic("play")}Start T3 Code</button>` : ""
          }<button class="btn ghost sm" data-open-setup>Open Setup</button></div></div>${closeX("data-hide-t3", snap.t3Installed ? "Hide until T3 Code runs and stops again" : "Hide until T3 Code is installed")}</div>`
        : ""
    ) +
      gitlabBanner(stats) +
      loadBanner() +
      statusBanner(stats) +
      updateBanner()
  );
  renderBar();
}

/**
 * A review board: it has a GitLab source, or a stage that works in a merge
 * request. Its main button adds merge requests, not Jira tickets.
 */
const mrBoard = (b = curBoard()) => !!b.sources?.length || (b.stages || []).some((s) => s.workspace === "mergeRequest");
/** The last GitLab reads of a board: its sources, and the cards that the user picked (the empty source id). */
const gitlabReads = (b = curBoard()) => [...(b.sources || []).map((s) => s.id), ""].map((id) => snap.sources?.[`${b.id}|${id}`]).filter(Boolean);
/** Why the board's merge requests could not be read ("" when they were). */
const gitlabError = (b = curBoard()) => (!snap.gitlab ? "" : gitlabReads(b).find((x) => x.error)?.error || (mrBoard(b) && snap.gitlab.error) || "");
/** "review requested from me": what a source adds, for the board bar. */
const sourceShort = (s) => ({ reviewer: "review requested from me", assignee: "assigned to me", author: "made by me", anyone: "all in" })[s.who] + (s.projects?.length ? `${s.who === "anyone" ? " " : " in "}${s.projects.join(", ")}` : "");
function gitlabBanner(stats) {
  const err = stats ? "" : gitlabError();
  if (!err) ui.gitlabErrorSeen = "";
  if (!err || ui.gitlabErrorSeen === err) return "";
  return `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Could not read merge requests</b>${esc(err)}<div class="alert-acts">${tryAgainBtn("outline sm")}<button class="btn ghost sm" data-open-gitlab>GitLab settings</button></div></div>${closeX("data-hide-gitlab", "Hide until GitLab fails for another reason. The bar over the board then shows GitLab failed.")}</div>`;
}

/** Reads Jira and GitLab again after an error. */
const tryAgainBtn = (cls) => `<button class="btn ${cls}" data-sync-now ${snap.syncing ? "disabled" : ""}>${snap.syncing ? spinner() : ic("refresh")}Try again</button>`;
/** The close button of a board banner. A closed banner comes back only when its message changes. */
const closeX = (attr, title) => `<button class="btn ghost icon-xs alert-x" ${attr} title="${esc(title)}" aria-label="${esc(title)}">${ic("x")}</button>`;
/** Why T3 Code is not running: "missing" or "stopped". A closed T3 banner stays closed for the same reason. */
const t3State = () => (snap.t3Installed ? "stopped" : "missing");
/** Saved files that did not parse: the app started without them and kept each as `<name>.bad-<time>` (store.rs). */
function loadBanner() {
  const list = snap.loadProblems || [];
  if (!list.length || ui.loadProblemsSeen === list.length) return "";
  return `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Prompt Factory could not read ${list.length === 1 ? "a saved file" : `${list.length} saved files`}</b>${list
    .map((x) => `<div>${esc(x)}</div>`)
    .join("")}</div>${closeX("data-hide-load", "Hide until another file cannot be read")}</div>`;
}
/** The board's Jira statuses with no lane: they show by category, and a move does not set them. */
function statusBanner(stats) {
  const loose = snap.connected && !stats ? unplacedStatuses(curBoard()) : [];
  // Hidden with the close button: it comes back when a status that was not hidden has no lane.
  const hidden = hiddenStatuses(curBoard().id);
  if (!loose.length || loose.every((x) => hidden.includes(x.toLowerCase()))) return "";
  const one = loose.length === 1;
  return `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>${loose.length} Jira status${one ? " has" : "es have"} no lane on this board</b>${esc(loose.slice(0, 6).join(", "))}${
    loose.length > 6 ? ", …" : ""
  }. Until you choose, ${one ? "it shows" : "they show"} by Jira's category, and a move does not set ${one ? "it" : "them"}.<div class="alert-acts"><button class="btn outline sm" data-open-lanes>${ic("columns")}Choose lanes</button></div></div>${closeX("data-hide-statuses", "Hide until another status has no lane")}</div>`;
}
/** The buttons for a newer version: its installer for this system (Linux has none) and its page. */
const updateActs = (u) =>
  `${u.download ? `<button class="btn primary sm" data-url="${esc(u.download)}">${ic("download")}Download</button>` : ""}<button class="btn outline sm" data-url="${esc(u.url)}">What is new${ic("external")}</button>`;
/** A newer version of the app (src/updates.rs). Only in the window: a browser cannot install it. */
function updateBanner() {
  const u = snap.updates;
  if (WEB || !u?.version || !snap.config.system.checkUpdates || store.get("hiddenUpdate", "") === u.version) return "";
  return `<div class="alert new">${ic("download")}<div class="alert-body"><b>Prompt Factory ${esc(u.version)} is available</b><div class="alert-acts">${updateActs(u)}</div></div>${closeX("data-hide-update", "Hide until the next version")}</div>`;
}
const hiddenStatuses = (board) => {
  try {
    const v = JSON.parse(store.get(`hiddenStatuses.${board}`, "[]"));
    return Array.isArray(v) ? v : [];
  } catch (_) {
    return [];
  }
};
$("#banner").addEventListener("click", (e) => {
  if (e.target.closest("[data-open-lanes]")) openSettings("board");
  if (e.target.closest("[data-hide-sync]")) {
    ui.syncErrorSeen = snap.syncError || "";
    render();
  }
  if (e.target.closest("[data-sync-now]")) syncNow();
  if (e.target.closest("[data-open-gitlab]")) openSettings("gitlab");
  if (e.target.closest("[data-hide-gitlab]")) {
    ui.gitlabErrorSeen = gitlabError();
    render();
  }
  if (e.target.closest("[data-hide-t3]")) {
    store.set("hiddenT3", t3State());
    render();
  }
  if (e.target.closest("[data-hide-load]")) {
    // Hidden until another file cannot be read.
    ui.loadProblemsSeen = (snap.loadProblems || []).length;
    render();
  }
  if (e.target.closest("[data-hide-update]")) {
    store.set("hiddenUpdate", snap.updates.version);
    render();
  }
  if (e.target.closest("[data-hide-statuses]")) {
    const b = curBoard();
    store.set(`hiddenStatuses.${b.id}`, JSON.stringify(unplacedStatuses(b).map((x) => x.toLowerCase())));
    render();
  }
});

// ------------------------------------------------------------ board bar

/** The merge requests that the sources of a review board add by themselves. */
function sourcesText() {
  const src = curBoard().sources;
  const what = sourceShort(src[0]) + (src.length > 1 ? `, and ${src.length - 1} more` : "");
  return `Adds by itself: <button class="link-btn" data-open-sources title="${esc(`${src.map(sourceShort).join("; ")}. Change it in Settings.`)}">${esc(what)}</button>`;
}

// The bar over the board: the buttons that add cards. The app reads Jira and
// GitLab by itself (each minute, and see readOnReturn), so the end of the bar
// says something only when that failed and the user closed the banner, or when
// a source adds cards.
function renderBar() {
  const bar = $("#boardbar");
  // The bar is drawn again on each change; keep the focus on the same control.
  const had = bar.contains(document.activeElement) ? document.activeElement : null;
  const keep = had && ["[data-sync-now]", "[data-add-cards]", "[data-new-task]"].find((x) => had.matches(x));
  const review = mrBoard();
  const err = review ? gitlabError() : snap.connected ? snap.syncError : "";
  const closed = (review ? ui.gitlabErrorSeen : ui.syncErrorSeen) === err;
  const end = err && closed
    ? `<span class="fb-end bad" title="${esc(err)}">${review ? "GitLab failed" : "Sync failed"}${tryAgainBtn("ghost xs")}</span>`
    : review && snap.gitlab && curBoard().sources?.length
      ? `<span class="fb-end">${sourcesText()}</span>`
      : "";
  // The main button adds the cards that the user picks in Jira or GitLab.
  const main = addCardsBtn("xs fb-new");
  const add = `<button class="btn ${main ? "outline" : "primary"} xs fb-new" data-new-task title="New task (N)">${ic(main ? "pencil" : "plus")}<span class="fb-text">New task</span></button>`;
  setHtml(bar, main + add + end);
  if (keep && bar.querySelector(keep)) bar.querySelector(keep).focus();
}

/** The board's main button: Add from Jira, Add merge requests, or Connect GitLab. "" with no Jira. */
function addCardsBtn(cls) {
  const kind = mainPick();
  if (!kind) return mrBoard() ? `<button class="btn primary ${cls}" data-open-gitlab>${ic("gitMerge")}<span class="fb-text">Connect GitLab</span></button>` : "";
  return `<button class="btn primary ${cls}" data-add-cards title="${kind.title} (A)">${ic("plus")}<span class="fb-text">${kind.title}</span></button>`;
}

$("#boardbar").addEventListener("click", (e) => {
  if (e.target.closest("[data-open-sources]")) return openSettings("sources");
  if (e.target.closest("[data-open-gitlab]")) return openSettings("gitlab");
  if (e.target.closest("[data-sync-now]")) return syncNow();
  if (e.target.closest("[data-new-task]")) return openTaskDialog();
  if (e.target.closest("[data-add-cards]")) return openAddDialog({ kind: mainPick() });
});

// The narrow window has no sidebar: the top bar picks the board.
$("#tb-boards").addEventListener("change", (e) => {
  setBoard(e.target.value);
  render();
});
// A board row picks the board; the Stats handler (ui/stats.js) then shows the board.
$("#sb-boards").addEventListener("click", (e) => {
  const b = e.target.closest("[data-board-open]");
  if (b) setBoard(b.dataset.boardOpen);
  if (e.target.closest("[data-new-board]")) openNewBoard();
});
$("#sb-nav").addEventListener("click", (e) => {
  const p = e.target.closest("[data-project]");
  if (p) {
    ui.project = p.dataset.project;
    if (ui.view === "stats") return closeStats();
    return render();
  }
  const k = e.target.closest("[data-key]");
  if (k) openTicket(k.dataset.key, k.dataset.board || null);
});
/** The sidebar search and the narrow-window search are one search. */
function setSearch(text) {
  ui.search = text.trim().toLowerCase();
  // The search finds tickets on the board.
  if (ui.search && ui.view === "stats") closeStats();
  for (const id of ["#search", "#search-compact"]) if ($(id).value !== text) $(id).value = text;
  renderShell();
  renderBoard();
}
for (const id of ["#search", "#search-compact"]) {
  $(id).addEventListener("input", (e) => setSearch(e.target.value));
  $(id).addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    e.stopPropagation();
    if (e.target.value) setSearch("");
    else e.target.blur();
  });
}
const searchBox = () => ($("#search").offsetParent ? $("#search") : $("#search-compact"));
document.addEventListener("keydown", (e) => {
  if (e.key !== "/" || ui.modalOpen || ui.settingsOpen || /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "")) return;
  if ($("#board-view").classList.contains("hidden")) return;
  e.preventDefault();
  searchBox().focus();
});
// T opens the agent thread of the ticket in the panel (a focused card has its own T).
document.addEventListener("keydown", (e) => {
  if (e.key !== "t" || e.altKey || e.ctrlKey || e.metaKey || ui.modalOpen || ui.settingsOpen || !ui.drawerKey) return;
  if (/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "") || document.activeElement?.isContentEditable) return;
  if (e.target.closest?.("#board .card") || $("#board-view").classList.contains("hidden")) return;
  if (openAgentThread(ui.drawerKey)) e.preventDefault();
});
/** Reads Jira and GitLab again (Try again). */
async function syncNow() {
  if (snap.syncing) return;
  snap.syncing = true;
  renderShell();
  try {
    applySnapshot(await invoke("refresh"));
  } catch (err) {
    toast("Jira sync failed", err, "error");
    try {
      applySnapshot(await invoke("get_state"));
    } catch (_) {}
  }
}
/**
 * The user comes back to the window, often from Jira or GitLab: reads both now,
 * not at the next minute. A problem shows as after each read, with no toast.
 */
const RETURN_MS = 15000;
let returned = 0;
async function readOnReturn() {
  if (!snap || document.hidden || snap.syncing || !(snap.connected || snap.gitlab)) return;
  if (Date.now() - Math.max(returned, Date.parse(snap.lastSync) || 0) < RETURN_MS) return;
  returned = Date.now();
  await invoke("refresh").then(applySnapshot, () => {});
}
window.addEventListener("focus", readOnReturn);
// A phone's browser tells it only this way.
document.addEventListener("visibilitychange", readOnReturn);
$("#btn-settings").addEventListener("click", () => openSettings());
$("#btn-settings-compact").addEventListener("click", () => openSettings());
$("#btn-debug").addEventListener("click", () => openSettings("debug"));
$("#topbar").addEventListener("click", (e) => {
  const b = e.target.closest("[data-needs]");
  if (b) openTicket(b.dataset.needs, b.dataset.board || null);
});

// ------------------------------------------------------------ layout

/** The sidebar can hide (button or Ctrl+B). The choice stays for the next start. */
function applySidebar() {
  const hidden = store.get("sidebar") === "hidden";
  document.body.classList.toggle("sb-hidden", hidden);
  const b = $("#btn-sidebar");
  const label = hidden ? "Show the sidebar" : "Hide the sidebar";
  b.title = `${label} (Ctrl+B)`;
  b.setAttribute("aria-label", label);
  syncDock();
}
function toggleSidebar() {
  store.set("sidebar", document.body.classList.contains("sb-hidden") ? "shown" : "hidden");
  applySidebar();
}
$("#btn-sidebar").addEventListener("click", toggleSidebar);
document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "b" || ui.modalOpen || ui.settingsOpen) return;
  if ($("#board-view").classList.contains("hidden")) return;
  e.preventDefault();
  toggleSidebar();
});

/*
 * The ticket panel's width: drag its left edge, or use the arrow keys on it.
 * The panel floats over the board and the board bar. The width stays for the
 * next start.
 */
const DRAWER_DEFAULT = 520;
const DRAWER_MIN = 380;
let drawerWidth = Number(store.get("drawerWidth")) || DRAWER_DEFAULT;
const workWidth = () => $(".main").clientWidth || window.innerWidth;
const drawerMax = () => Math.max(DRAWER_MIN, Math.min(1100, workWidth() - 240));
const clampDrawer = (w) => Math.round(Math.max(DRAWER_MIN, Math.min(drawerMax(), w)));
function syncDock() {
  const w = clampDrawer(drawerWidth);
  document.documentElement.style.setProperty("--drawer-w", `${w}px`);
  const h = $("#drawer-resize");
  h.setAttribute("aria-valuenow", String(w));
  h.setAttribute("aria-valuemin", String(DRAWER_MIN));
  h.setAttribute("aria-valuemax", String(drawerMax()));
}
function setDrawerWidth(w) {
  drawerWidth = clampDrawer(w);
  store.set("drawerWidth", drawerWidth);
  syncDock();
}
window.addEventListener("resize", syncDock);
{
  const handle = $("#drawer-resize");
  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    const right = $("#drawer").getBoundingClientRect().right;
    document.body.classList.add("resizing");
    const move = (ev) => {
      drawerWidth = clampDrawer(right - ev.clientX);
      syncDock();
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      document.body.classList.remove("resizing");
      setDrawerWidth(drawerWidth);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  });
  handle.addEventListener("dblclick", () => setDrawerWidth(DRAWER_DEFAULT));
  handle.addEventListener("keydown", (e) => {
    const step = e.shiftKey ? 96 : 32;
    const w = clampDrawer(drawerWidth);
    const next = { ArrowLeft: w + step, ArrowRight: w - step, Home: drawerMax(), End: DRAWER_MIN, Enter: DRAWER_DEFAULT }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    setDrawerWidth(next);
  });
}
