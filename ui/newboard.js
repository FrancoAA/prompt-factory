"use strict";
// The New board dialog.

/** "Merge requests that wait for your review", for a GitLab source. */
function sourceLine(s) {
  const where = (s.projects || []).length ? ` in ${s.projects.join(", ")}` : "";
  const who = { reviewer: "that wait for your review", assignee: "assigned to you", author: "that you made", anyone: "" }[s.who] ?? "";
  return s.who === "anyone" ? `All open merge requests${where || " (add a project)"}` : `Merge requests ${who}${where}`;
}

/** What a board file or template gives: its sources, lanes, stages and effects, and the notes. */
function boardPreviewHtml(imp) {
  const b = imp.board;
  const stageName = (a) => b.stages.find((s) => `stage:${s.id}` === a)?.name;
  const srcs = (b.sources || []).map((s) => `GitLab: ${esc(sourceLine(s))}`);
  const lanes = b.lanes
    .map((l) => {
      const steps = l.actions.map((s) => stageName(s.action)).filter(Boolean);
      return `<span class="nb-lane">${esc(l.name)}${steps.length ? `<small>${ic("bot")}${esc(steps.join(", "))}</small>` : ""}</span>`;
    })
    .join(`<span class="nb-arrow" aria-hidden="true">${ic("chevronRight")}</span>`);
  const stages = b.stages.map(
    (st) => `<li><b>${esc(st.name)}</b> <span class="muted">· ${esc(WORKSPACES[st.workspace]?.short || "")}</span><br><span class="muted">${esc(outcomesLine(st, b))}</span></li>`
  );
  const effects = b.stages.flatMap((st) =>
    (st.effects || []).map((e) => {
      const what = e.kind === "jiraIssues" ? `creates a Jira ${e.issueType || "Bug"} from each item of ${e.list}` : `posts the ${e.list} as merge request comments`;
      return `<li><b>${esc(st.name)}</b> ${esc(what)}${e.when ? ` after the outcome ${esc(e.when)}` : ""}. ${e.ask ? "It asks you first." : "<b>It sends without asking.</b>"}</li>`;
    })
  );
  const actions = (imp.actions || []).map((a) => `<li><b>${esc(a.name)}</b> · ${esc(KINDS[a.kind]?.name || a.kind)}</li>`);
  const row = (k, v) => `<div class="nb-row"><span class="nb-k">${k}</span><div>${v}</div></div>`;
  const warns = imp.notes.filter((n) => n.warn);
  const infos = imp.notes.filter((n) => !n.warn);
  return `<div class="nb-prev">
      ${row("Sources", srcs.length ? srcs.join("<br>") : mrBoard(b) ? "The GitLab merge requests that you add" : `<span class="muted">None. Add one in Settings → Board → Sources, or make local tasks.</span>`)}
      ${row("Lanes", `<div class="nb-lanes">${lanes}</div>`)}
      ${row("Stages", stages.length ? `<ul>${stages.join("")}</ul>` : `<span class="muted">None</span>`)}
      ${effects.length ? row("Effects", `<ul>${effects.join("")}</ul>`) : ""}
      ${actions.length ? row("Actions", `<ul>${actions.join("")}</ul>`) : ""}
    </div>
    ${warns.map((n) => `<div class="alert warning">${ic("alert")}<div class="alert-body">${esc(n.text)}${n.code ? `<pre class="nb-code">${esc(n.code)}</pre>` : ""}</div></div>`).join("")}
    ${infos.length ? `<ul class="nb-notes">${infos.map((n) => `<li>${esc(n.text)}${n.code ? `<pre class="nb-code">${esc(n.code)}</pre>` : ""}</li>`).join("")}</ul>` : ""}`;
}

/**
 * The New board dialog. A board starts empty, as the Development board, from
 * a template (merge request review, exploratory testing), as a copy of a
 * board, or from a board file. Settings changes it later.
 */
function openNewBoard() {
  const list = boards();
  const st = { from: "dev", copy: curBoard().id, imp: null, file: "", seq: 0, busy: false };
  const TPL = {
    dev: { icon: "kanban", name: "Development", text: "Your Jira tickets → implementation agent → QA → merge request." },
    mrReview: { icon: "gitMerge", name: "Merge request review", text: "You add merge requests → an agent reviews → you post the findings." },
    exploratory: { icon: "compass", name: "Exploratory testing", text: "Tickets or test charters → a test plan → an agent tests in the browser → you file the bugs." },
    empty: { icon: "plus", name: "Empty board", text: "The four lanes, and nothing runs. No source: add one, or make local tasks." },
    copy: { icon: "copy", name: "Copy a board", text: "The same sources, lanes, stages and Autopilot as one of your boards." },
    file: { icon: "upload", name: "From a file", text: "A board that someone exported from Prompt Factory." },
  };
  const modal = openModal(
    `${modalHead("New board", "Start from one of these. You can change it later.")}
    <div class="mb nb">
      <div class="field"><label for="nb-name">Name</label><input class="input" id="nb-name" maxlength="60" placeholder="Development" style="max-width:360px"></div>
      <div class="field"><label>Start from</label><div class="nb-tpl" role="radiogroup" aria-label="Start from">${Object.entries(TPL)
        .map(([k, t]) => `<button type="button" role="radio" data-from="${k}" class="${k === "empty" || k === "file" ? "dash" : ""}"><b>${ic(t.icon)}${t.name}</b><span>${t.text}</span></button>`)
        .join("")}</div></div>
      <div class="field nb-copy hidden"><label for="nb-copy">Board to copy</label><select class="input" id="nb-copy" style="max-width:360px">${optionsHtml(
        list.map((b) => [b.id, esc(b.name)]),
        st.copy
      )}</select></div>
      <div class="field nb-file hidden"><label>Board file</label>
        <div class="nb-pick"><button type="button" class="btn outline sm" id="nb-pick">${ic("folder")}Choose a file…</button><span class="help" id="nb-fname">A <code>.pfboard.json</code> file.</span>
          <input type="file" id="nb-input" accept=".json,application/json" hidden></div>
        <details class="nb-paste"><summary>Paste the text of the file</summary><textarea class="input mono" id="nb-text" rows="5" spellcheck="false" placeholder='{"promptFactory": "board", …}'></textarea></details></div>
      <div id="nb-prev" class="nb-prev-wrap" aria-live="polite"></div>
      <div id="nb-err" class="alert error hidden" role="alert"></div>
    </div>
    <div class="mf"><span class="spacer"></span><button class="btn ghost" data-close>Cancel</button><button class="btn primary" id="nb-ok">${ic("plus")}Make the board</button></div>`,
    {
      wide: true,
      guard: () => ($("#nb-name").value.trim() || st.file ? "Discard the new board?" : null),
    }
  );
  const prev = $("#nb-prev", modal);
  const errBox = $("#nb-err", modal);
  const okBtn = $("#nb-ok", modal);
  const showErr = (title, err) => showError(errBox, err, title);
  const fallbackName = () =>
    ({ empty: "New board", copy: `${boardById($("#nb-copy", modal).value)?.name || "Board"} copy` })[st.from] || st.imp?.board.name || TPL[st.from]?.name || "Board";
  /** Reads the template or the file, and shows what it gives. */
  const load = async () => {
    const n = ++st.seq;
    st.imp = null;
    errBox.classList.add("hidden");
    prev.innerHTML = "";
    const tpl = st.from === "mrReview" || st.from === "exploratory";
    if (!tpl && !(st.from === "file" && st.file.trim())) return syncOk();
    prev.innerHTML = `<div class="loading">${spinner()}Reading…</div>`;
    try {
      const imp = tpl ? await invoke("board_template", { id: st.from }) : await invoke("board_import", { text: st.file });
      if (n !== st.seq) return;
      st.imp = imp;
      prev.innerHTML = boardPreviewHtml(imp);
    } catch (err) {
      if (n !== st.seq) return;
      prev.innerHTML = "";
      showErr(st.from === "file" ? "Could not read the board file" : "Could not read the template", err);
    }
    syncOk();
  };
  const syncOk = () => {
    // One operation at a time: a save keeps its button state.
    if (st.busy) return;
    okBtn.innerHTML = `${ic("plus")}Make the board`;
    okBtn.disabled = (st.from === "file" || st.from === "mrReview" || st.from === "exploratory") && !st.imp;
    $("#nb-name", modal).placeholder = fallbackName();
  };
  const sync = () => {
    modal.querySelectorAll("[data-from]").forEach((b) => {
      b.classList.toggle("on", b.dataset.from === st.from);
      b.setAttribute("aria-checked", String(b.dataset.from === st.from));
    });
    $(".nb-copy", modal).classList.toggle("hidden", st.from !== "copy");
    $(".nb-file", modal).classList.toggle("hidden", st.from !== "file");
    load();
  };
  const setFile = (text, name) => {
    st.file = text;
    $("#nb-fname", modal).textContent = name || "Pasted text";
    load();
  };
  sync();
  $("#nb-name", modal).focus();
  $("#nb-copy", modal).addEventListener("change", syncOk);
  $("#nb-input", modal).addEventListener("change", async (e) => {
    const f = e.target.files?.[0];
    e.target.value = "";
    if (!f) return;
    if (f.size > 1024 * 1024) return showErr("Could not read the board file", "The file is too large for a board file.");
    setFile(await f.text(), f.name);
  });
  let pasteTimer;
  $("#nb-text", modal).addEventListener("input", (e) => {
    clearTimeout(pasteTimer);
    pasteTimer = setTimeout(() => setFile(e.target.value, ""), 300);
  });
  modal.addEventListener("click", async (e) => {
    if (e.target.closest("[data-close]")) return closeModal();
    if (st.busy && e.target.closest("[data-from], #nb-ok")) return;
    const f = e.target.closest("[data-from]");
    if (f) {
      st.from = f.dataset.from;
      return sync();
    }
    if (e.target.closest("#nb-pick")) {
      if (WEB) return $("#nb-input", modal).click();
      try {
        const text = await invoke("board_file_pick");
        if (text != null) setFile(text, "The chosen file");
      } catch (err) {
        showErr("Could not read the board file", err);
      }
      return;
    }
    if (!e.target.closest("#nb-ok") || okBtn.disabled) return;
    const name = $("#nb-name", modal).value.trim() || fallbackName();
    // id "": Prompt Factory makes one from the name. Missing fields take the Development defaults.
    let board;
    let actions = [];
    if (st.imp) {
      board = { ...structuredClone(st.imp.board), name };
      actions = structuredClone(st.imp.actions || []);
    } else if (st.from === "copy") {
      board = { ...structuredClone(boardById($("#nb-copy", modal).value) || curBoard()), id: "", name };
      // As with an import, a copy runs nothing by itself: Autopilot starts
      // off, and new cards from its sources run no steps.
      delete board.autopilot;
      board.sources = (board.sources || []).map((s) => ({ ...s, runSteps: false }));
    }
    else if (st.from === "dev") board = { id: "", name, icon: "kanban" };
    else
      board = {
        id: "",
        name,
        icon: "box",
        lanes: DEFAULT_LANES.map((l) => ({ ...structuredClone(l), actions: [] })),
        automation: { afterAgent: TO_NEXT, afterPass: TO_NEXT, afterFail: TO_AGENT, maxRounds: 2, reviewFindings: true },
      };
    const before = new Set(list.map((b) => b.id));
    st.busy = true;
    okBtn.disabled = true;
    okBtn.innerHTML = `${spinner()}Making…`;
    try {
      const config = structuredClone(snap.config);
      config.boards.push(board);
      config.actions = [...(config.actions || []), ...actions];
      applySnapshot(await invoke("save_settings", { config }));
      const made = boards().find((b) => !before.has(b.id));
      closeModal(true);
      if (made) {
        setBoard(made.id);
        if (ui.view === "stats") closeStats();
        else render();
        toast(`${made.name} is ready`, (made.sources || []).length ? "Its cards load now." : mrBoard(made) ? (snap.gitlab ? "Add merge requests to review." : "Connect GitLab to add merge requests.") : snap.connected ? "Add tickets with Add from Jira, or make local tasks." : "Make local tasks, or connect Jira.", "good");
      }
    } catch (err) {
      st.busy = false;
      showErr("Could not make the board", err);
      syncOk();
    }
  });
  $("#nb-name", modal).addEventListener("keydown", (e) => {
    if (e.key === "Enter") okBtn.click();
  });
}
