"use strict";
// The start dialog: the agent, the repository, the branch and the prompt.

/** `note`: a Jira comment { author, text } to add to the agent's instructions. */
/** `lane`: the lane the card was dropped on; the ticket moves there when the agent starts. */
async function openDispatch(key, { note = null, lane: dropLane = null } = {}) {
  const t = ticket(key);
  if (!t) return;
  // The lane where the agent works (a drop, else the board's agent lane), and the Jira status that the move sets.
  const startNote = () => {
    const to = lane(dropLane || agentLaneOf(curBoard()));
    if (!to || to.id === t.column) return "";
    const s = t.local ? "" : laneSetsText(to);
    return `The ${t.local ? "task" : "card"} moves to ${to.name}${s ? `, and Jira to ${s},` : ""} when the agent starts.`;
  };
  const hasQa = !!qaLaneOf(curBoard());
  let dirty = () => null;
  const modal = openModal(
    `
    ${modalHead(`Start an agent on ${esc(key)}`, esc(t.summary), 'id="d-close"')}
    <div class="mb" id="d-body"><div class="loading">${spinner()}Reading the ticket and T3 Code…</div></div>
    <div id="d-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf"><span class="note" id="d-note">${esc(startNote())}</span><span class="spacer"></span>
      <button class="btn ghost" id="d-cancel">Cancel</button><button class="btn primary" id="d-start" disabled>${ic("play")}Start agent</button></div>`,
    { guard: () => dirty() }
  );
  $("#d-cancel", modal).onclick = () => closeModal();
  $("#d-close", modal).onclick = () => closeModal();

  let draft, projects, harnesses;
  try {
    [draft, projects, harnesses] = await Promise.all([invoke("draft_dispatch", { key }), invoke("list_projects"), loadHarnesses()]);
  } catch (err) {
    $("#d-body", modal).innerHTML = errorHtml(err, "Could not prepare the agent");
    return;
  }
  if (!ui.modalOpen) return;
  if (note) {
    const quoted = note.text.split("\n").map((l) => `> ${l}`).join("\n");
    draft.prompt += `\n\n## Comment to act on\nFrom ${note.author} in Jira:\n${quoted}`;
  }
  const cfg = snap.config;
  const gitProjects = projects.filter((p) => p.isGit);
  // Default: the agent finds the repository. A project chosen last time stays chosen.
  const lastId = cfg.lastProjectId && gitProjects.find((p) => p.id === cfg.lastProjectId) ? cfg.lastProjectId : "";

  const verdict = readiness(key);
  const already =
    verdict?.verdict === "alreadyDone"
      ? `<div class="alert warning">${ic("checkCircle")}<div class="alert-body"><b>${esc(verdict.name)} says the code already does what the ticket asks</b>If it is true, the agent commits nothing.</div></div>`
      : "";
  const open = verdict?.verdict === "notReady" ? openQuestions(verdict) : [];
  const answered = verdict?.verdict === "notReady" ? verdict.missing.length - open.length : 0;
  const notReady = open.length
    ? `<div class="alert warning">${ic("help")}<div class="alert-body"><b>${esc(verdict.name)} says the ticket needs more information</b><ol class="d-missing">${open
        .map((m) => `<li>${esc(m)}</li>`)
        .join("")}</ol>The agent can start, but it may ask these questions or guess.${answered ? ` Your ${answered} answer${answered === 1 ? "" : "s"} go${answered === 1 ? "es" : ""} into the instructions.` : ""}</div></div>`
    : answered
      ? `<p class="help with-icon">${ic("checkCircle")}<span>Your answers to the questions of ${esc(verdict.name)} go into the instructions.</span></p>`
      : "";
  $("#d-body", modal).innerHTML = `
    ${already}${notReady}
    <div id="d-offline"></div>
    <div id="d-impl"></div>
    <div class="row2">
      <div class="field"><label>Repository</label>
        <select class="input" id="d-project">
          <option value="">Agent finds it</option>
          <optgroup label="Or choose a T3 Code project">
          ${optionsHtml(gitProjects.map((p) => [p.id, `${esc(p.title)} — ${esc(p.root)}`]), lastId)}
          </optgroup>
        </select>
      </div>
      <div class="field" id="d-base-field"><label>Worktree from</label><select class="input mono" id="d-base"><option>…</option></select></div>
    </div>
    <p class="help" id="d-repo-hint"></p>
    <div class="qa-row${hasQa ? "" : " hidden"}"><label class="check"><input type="checkbox" id="d-qa" ${hasQa && hasStep(lanes().find((l) => l.id === laneTarget(curBoard(), curBoard().automation?.afterAgent, agentLaneOf(curBoard()))), "startQa") ? "checked" : ""}><span>Then QA with <b id="d-qa-label"></b></span></label>
      <button type="button" class="btn ghost-muted xs" id="d-qa-change" aria-expanded="false" aria-controls="d-qa-picker">Change</button></div>
    <div id="d-qa-picker" class="qa-picker hidden"></div>
    <div class="qa-row"><label class="check"><input type="checkbox" id="d-mr" ${cfg.lastMrEarly ? "checked" : ""}><span>${hasQa ? "Open a draft merge request before QA" : "Open a merge request when the agent finishes"}</span></label></div>
    ${hasQa ? `<p class="help mr-help">On: a draft opens when the agent finishes, and becomes ready when QA passes.</p>` : ""}
    ${note ? `<p class="help with-icon">${ic("message")}<span>The instructions include the comment from ${esc(note.author)}.</span></p>` : ""}
    <details class="more" id="d-more" ${ui.moreOpen ? "open" : ""}><summary>${ic("chevronDown", "chev")}Instructions and branch</summary>
      <div class="stack">
        <div class="field"><label>New branch</label><input class="input mono" id="d-branch" value="${esc(draft.branch)}" spellcheck="false"></div>
        <div class="field"><label>Instructions for the agent <span class="hint">For this ticket only</span></label>
          <textarea class="input" id="d-prompt" rows="6" spellcheck="false">${esc(draft.prompt)}</textarea></div>
      </div>
    </details>`;

  const promptBox = $("#d-prompt", modal);
  const branchBox = $("#d-branch", modal);
  dirty = () => (promptBox.value !== draft.prompt || branchBox.value !== draft.branch ? "Discard your changes to the instructions?" : null);
  $("#d-more", modal).addEventListener("toggle", (e) => {
    ui.moreOpen = e.target.open;
    if (e.target.open) grow();
  });

  const impl = harnessPicker($("#d-impl", modal), harnesses, cfg.agents.implement, { other: true, seg: true });
  const qa = harnessPicker($("#d-qa-picker", modal), harnesses, cfg.agents.qa, { other: true });
  const qaLabel = () => ($("#d-qa-label", modal).textContent = harnessLabel(qa.value()) || "the machine's default harness");
  qaLabel();
  modal.addEventListener("change", (e) => e.target.closest("#d-qa-picker") && qaLabel());
  modal.addEventListener("input", (e) => e.target.closest("#d-qa-picker") && qaLabel());
  $("#d-qa-change", modal).onclick = (e) => {
    e.preventDefault();
    const open = $("#d-qa-picker", modal).classList.toggle("hidden") === false;
    e.currentTarget.setAttribute("aria-expanded", String(open));
    e.currentTarget.textContent = open ? "Done" : "Change";
  };

  // The instructions grow with their text instead of showing a resize grip.
  const grow = () => {
    promptBox.style.height = "auto";
    promptBox.style.height = `${Math.min(220, Math.max(120, promptBox.scrollHeight + 2))}px`;
  };
  promptBox.addEventListener("input", grow);
  grow();

  // Start works only when T3 Code runs.
  const startBtn = $("#d-start", modal);
  function syncStart() {
    const block = snap.t3Online ? "" : "T3 Code is not running. Open T3 Code, then start the agent.";
    $("#d-offline", modal).innerHTML = block ? `<div class="alert warning">${ic("alert")}<div class="alert-body">${esc(block)}</div></div>` : "";
    startBtn.disabled = !!block || startBtn.dataset.busy === "1";
    $("#d-note", modal).textContent = startNote();
  }

  const sel = $("#d-project", modal);
  const base = $("#d-base", modal);
  async function onRepoChange() {
    const auto = !sel.value;
    $("#d-base-field", modal).classList.toggle("hidden", auto);
    $("#d-repo-hint", modal).textContent = auto
      ? "The agent picks it from your T3 Code projects, or asks you."
      : "T3 Code makes a new worktree from the branch you choose.";
    if (auto) return;
    const root = gitProjects.find((p) => p.id === sel.value)?.root;
    try {
      const b = await invoke("list_branches", { root });
      const preferred = cfg.lastBaseBranch?.[sel.value];
      const pick = b.branches.includes(preferred) ? preferred : b.default;
      base.innerHTML = optionsHtml(b.branches.map((x) => [x, esc(x)]), pick);
    } catch (err) {
      base.innerHTML = `<option value="main">main</option>`;
      toast("Could not read the branches", err, "error");
    }
  }
  sel.addEventListener("change", onRepoChange);
  syncStart();
  await onRepoChange();

  async function start() {
    if (startBtn.disabled) return;
    const errBox = $("#d-error", modal);
    errBox.classList.add("hidden");
    const req = {
      key,
      projectId: sel.value || null,
      baseBranch: sel.value ? base.value : "",
      branch: branchBox.value.trim(),
      implement: impl.value(),
      qa: qa.value(),
      qaEnabled: $("#d-qa", modal).checked,
      mrEarly: $("#d-mr", modal).checked,
      prompt: promptBox.value,
      lane: dropLane,
      board: curBoard().id,
    };
    startBtn.dataset.busy = "1";
    startBtn.disabled = true;
    startBtn.innerHTML = `${spinner()}Starting…`;
    try {
      const s = await invoke("dispatch", { req });
      closeModal(true);
      applySnapshot(s);
      ui.drawerKey = key;
      ui.drawerReturn = key;
      ui.drawerTab = "agent";
      render();
      toast(`${key}: Implementing`, harnessLabel(req.implement));
    } catch (err) {
      // The error shows above the footer, where the user looks after a click on Start.
      showError(errBox, err, "Could not start the agent");
      delete startBtn.dataset.busy;
      startBtn.innerHTML = `${ic("play")}Start agent`;
      syncStart();
    }
  }
  startBtn.onclick = start;
  modal.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !["TEXTAREA", "BUTTON", "SUMMARY"].includes(e.target.tagName) && !startBtn.disabled) {
      e.preventDefault();
      start();
    }
  });
  // Drop, read the short block, press Enter: the start button has the focus.
  startBtn.focus();
}
