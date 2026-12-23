"use strict";
// The snapshot from the backend, the notifications that follow it, and the Jira sign-in.

function applySnapshot(next) {
  // A command's answer can arrive after a newer event: keep the newer state.
  if (snap && next && next.seq < snap.seq) return;
  const prev = snap;
  snap = next;
  notifyChanges(prev, next);
  render();
  if (JSON.stringify(prev?.config?.appearance) !== JSON.stringify(next?.config?.appearance)) applyAppearance();
}

/**
 * Tells the user what changed. A ticket that now waits for the user gets a
 * toast that stays. The desktop notifications come from the backend (src/notices.rs).
 */
function notifyChanges(prev, next) {
  if (!prev) return;
  const say = (key, title, body, kind, needsYou = false, tab = null) => toast(title, body, kind, needsYou ? { key, tab } : {});
  const lastReview = (r) => r?.events.findLast((e) => e.kind === "review");
  for (const [key, r] of Object.entries(next.runs || {})) {
    const pm = prev.runs?.[key]?.mr;
    if (r.mr && !pm) say(key, `${key}: merge request !${r.mr.iid}`, mrLine(r.mr), "good");
    else if (r.mr && pm && r.mr.pipelineStatus !== pm.pipelineStatus && r.mr.pipelineStatus === "failed") say(key, `${key}: pipeline failed`, `Merge request !${r.mr.iid}`, "error", true);
    else if (r.mr && pm && r.mr.state === "merged" && pm.state !== "merged") say(key, `${key}: merge request !${r.mr.iid} merged`, "", "good");
    const rev = lastReview(r);
    // The toast stays until a click, but not over the tab that shows the comments.
    if (rev && prev.runs?.[key] && rev.at !== lastReview(prev.runs[key])?.at)
      say(key, `${keyLabel(key)}: ${rev.text}`, clip(rev.detail || rev.items.join("\n"), 160), "warn", !(ui.drawerKey === key && ui.drawerTab === "mr"), "mr");
    if (r.mrStep === "error" && prev.runs?.[key]?.mrStep !== "error") say(key, `${key}: could not open the merge request`, clip(r.mrError, 160), "error", true);
  }
  const before = new Map((prev.actionRuns || []).map((x) => [x.id, x.state]));
  for (const x of next.actionRuns || []) {
    const was = before.get(x.id);
    if (x.state === "running" || (was && was !== "running")) continue;
    // A quick shell or webhook step of a move is quiet when it works; the panel lists it.
    const named = x.outcome ? `${x.name}: ${x.outcome}` : x.name;
    if (x.state === "ok") {
      if (x.kind === "agent" || x.kind === "stage" || !x.lane) say(x.key, x.kind === "stage" ? `${keyLabel(x.key)}: ${named}` : `${keyLabel(x.key)}: ${x.name} finished`, clip(x.detail, 140), "good");
    }
    else if (x.state === "waits") say(x.key, `${keyLabel(x.key)}: ${named}`, clip(x.detail, 140), "warn", true);
    else if (x.state === "input") say(x.key, `${keyLabel(x.key)}: ${x.name} waits for your answer`, "Answer it in the Thread tab.", "warn", true);
    else say(x.key, `${keyLabel(x.key)}: ${x.name} failed`, clip(x.detail, 160), "error");
  }
  for (const [key, r] of Object.entries(next.runs || {})) {
    const p = prev.runs?.[key];
    if (!p || (p.phase === r.phase && p.pendingRequests === r.pendingRequests)) continue;
    const title = `${key}: ${runLine(r)}`;
    // A fix of the merge request ended: the run is in its old state again, and QA did not run.
    const fixed = p.fixing && !r.fixing && r.events.findLast((e) => e.kind === "done");
    if (fixed) say(key, `${key}: ${fixed.text}`, clip(fixed.detail, 140), "good");
    else if (r.phase === "needsInput") say(key, title, r.pendingRequests > 0 ? "Answer the approval in T3 Code." : clip(r.question, 140), "warn", true);
    else if (r.phase === "implDone") {
      if (boardHasQa(r)) say(key, title, "Automatic QA is off for this run. Start QA from the ticket.", "warn", true);
      else say(key, title, r.implThread?.branch || r.branch || "", "good");
    }
    else if (r.phase === "qa" && p.phase !== "qa") say(key, title, `QA agent: ${harnessLabel(r.qa)}`);
    else if (r.phase === "passed" && p.phase !== "passed") say(key, title, clip(r.qaSummary, 140), "good");
    else if (r.phase === "needsYou") say(key, title, r.question || "Send the findings back, or mark the ticket done.", "error", true);
    else if (r.phase === "failed") {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      say(key, title, ev ? ev.text : "", "error", true);
    } else if (r.phase === "implementing" && p.phase === "qa")
      say(key, `${key}: QA failed · ${r.findings.length} finding${r.findings.length === 1 ? "" : "s"}`, `Sent back to ${harnessLabel(r.implement)}.`, "warn");
  }
}

/**
 * The runs of all boards with their card: [ticket, run], one per run. The
 * card is the one on the run's board.
 */
function runCards() {
  const all = snap?.tickets || [];
  return Object.values(snap?.runs || {})
    .map((r) => [all.find((t) => t.key === r.key && t.board === r.board) || all.find((t) => t.key === r.key), r])
    .filter(([t]) => t);
}
/** Tickets that wait for the user on any board, the oldest wait first. */
function needsYouList() {
  const all = snap?.tickets || [];
  // A stage run that needs the user: the newest run of its stage on the card, on a card with no agent run.
  const newest = new Map();
  for (const x of snap?.actionRuns || []) if (x.kind === "stage") newest.set(`${x.board}|${x.key}|${x.action}`, x);
  const stages = [...newest.values()]
    .filter((x) => stageNeeds(x) && !snap.runs?.[x.key])
    .map((x) => [all.find((t) => t.key === x.key && t.board === x.board) || all.find((t) => t.key === x.key), { stage: x, key: x.key, board: x.board, phaseSince: x.finished }])
    .filter(([t]) => t);
  return [...runCards().filter(([, r]) => needsYou(r)), ...stages].sort((a, b) => String(a[1].phaseSince).localeCompare(String(b[1].phaseSince)));
}
/** The title of the browser tab shows the count: "(2) Prompt Factory". The backend does it for the window. */
function syncTabTitle() {
  const n = snap?.board ? needsYouList().length : 0;
  document.title = n ? `(${n}) Prompt Factory` : "Prompt Factory";
}

function render() {
  if (!snap) return;
  // The board shows with Jira, or without it when the user chose that. The
  // setup checklist shows before it, and also while T3 Code is not installed,
  // until the user skips it.
  const loading = snap.starting && !snap.board;
  const setup = !loading && (!snap.board || (!snap.t3Installed && !snap.config.setup?.skipped));
  const onBoard = !loading && !setup;
  $("#loading-view").classList.toggle("hidden", !loading);
  $("#connect-view").classList.toggle("hidden", !setup);
  $("#board-view").classList.toggle("hidden", !onBoard);
  if (loading) return;
  if (WEB) syncTabTitle();
  if (setup) return renderConnect();
  renderShell();
  if (!ui.drag) renderBoard();
  renderDrawer();
}

// ------------------------------------------------------------ connect

let connectFilled = false;
function renderConnect() {
  if (!connectFilled) {
    $("#c-site").value = snap.config.jira.site || "";
    $("#c-email").value = snap.config.jira.email || "";
    $("#c-token-hint").textContent = snap.config.jira.site ? "· leave empty to use the saved token" : "";
    connectFilled = true;
  }
  const errBox = $("#c-error");
  if (snap.syncError && snap.config.jira.site) {
    errBox.textContent = snap.syncError;
    errBox.classList.remove("hidden");
  }
  renderSetup();
}

$("#connect-form").addEventListener("submit", (e) => {
  e.preventDefault();
  busy($("#c-submit"), "Connecting…", $("#c-error"), async () => {
    const s = await invoke("connect_jira", {
      site: $("#c-site").value,
      email: $("#c-email").value,
      token: $("#c-token").value,
    });
    $("#c-token").value = "";
    applySnapshot(s);
    if (s.me) toast(`Connected as ${s.me.displayName}`, `${s.tickets.length} tickets on the board.`, "good");
  });
});

$("#c-local").addEventListener("click", async () => {
  try {
    applySnapshot(await invoke("use_without_jira"));
  } catch (err) {
    toast("Could not open the board", err, "error");
  }
});
