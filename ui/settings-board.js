"use strict";
// Settings of one board: its name, its sources, its lanes, and the board file.
// Each page is a function that gets `ctx` from openSettings (settings.js).

/**
 * Settings → Board: the name and the icon of the edited board, and the
 * button that deletes it. Save keeps the changes.
 */
function showBoardInfo(ctx) {
  const { cfg, boardOpts, spage, main } = ctx;
  const n = (snap.tickets || []).filter((t) => t.board === ctx.bd.id).length;
  const icons = BOARD_ICONS.map(
    (k) => `<button type="button" class="icon-pick ${ctx.bd.icon === k ? "on" : ""}" data-icon-pick="${k}" aria-pressed="${ctx.bd.icon === k}" aria-label="${k}" style="--tile:${tileColor(ctx.bd.id)}">${ic(k)}</button>`
  ).join("");
  main.innerHTML = `<div class="s-cols">
    <div><h3>Board</h3><p class="d">Each board has its own sources, lanes, stages and Autopilot.</p>
      <div class="field"><label for="s-bname">Name</label><input class="input" id="s-bname" value="${esc(ctx.bd.name)}" maxlength="60" style="max-width:320px"></div>
      <div class="field gap-top"><label>Icon</label><div class="icon-picks" role="group" aria-label="Icon">${icons}</div></div></div>
    ${
      cfg.boards.length > 1
        ? `<div><h3>Delete the board</h3><p class="d">The board has ${n} card${n === 1 ? "" : "s"} now. Jira does not change. Its local tasks and agent runs go to ${esc(cfg.boards.find((b) => b !== ctx.bd)?.name || "")}.</p>
      <button type="button" class="btn danger-outline sm" id="s-bdel">${ic("trash")}Delete ${esc(ctx.bd.name)}</button></div>`
        : ""
    }</div>`;
  main.oninput = (e) => {
    if (e.target.id === "s-bname") {
      ctx.bd.name = e.target.value;
      const opt = $(`#s-board option[value="${CSS.escape(ctx.bd.id)}"]`, spage);
      if (opt) opt.textContent = ctx.bd.name.trim() || "Board";
    }
  };
  main.onclick = async (e) => {
    const pick = e.target.closest("[data-icon-pick]");
    if (pick) {
      ctx.bd.icon = pick.dataset.iconPick;
      ctx.touched = true;
      main.querySelectorAll("[data-icon-pick]").forEach((b) => {
        b.classList.toggle("on", b === pick);
        b.setAttribute("aria-pressed", String(b === pick));
      });
      return;
    }
    if (e.target.closest("#s-bdel")) {
      const yes = await confirmDialog({
        title: `Delete the ${ctx.bd.name} board?`,
        text: "Its lanes, pipeline and Autopilot settings go when you save. Jira does not change. Its local tasks and agent runs go to the first board.",
        ok: "Delete board",
        danger: true,
      });
      if (!yes) return;
      cfg.boards = cfg.boards.filter((b) => b !== ctx.bd);
      ctx.bd = cfg.boards[0];
      ctx.touched = true;
      $("#s-board", spage).innerHTML = boardOpts();
      showBoardInfo(ctx);
      $("#s-note", spage).textContent = "Save to delete the board.";
    }
  };
}

/**
 * Settings → Board → Sources: where the cards of the edited board come from. The
 * Jira tickets that the user adds, and GitLab sources that make a card for
 * each open merge request they find. Local tasks are always there.
 */
function showSources(ctx) {
  const { collect, main, show } = ctx;
  ctx.bd.sources ||= [];
  const lanes = ctx.bd.lanes || [];
  const laneOpts = (v) => optionsHtml(lanes.map((l) => [l.id, esc(l.name)]), v);
  const st = (src) => snap.sources?.[`${ctx.bd.id}|${src.id}`];
  const badge = (src) => {
    const x = st(src);
    if (!snap.gitlab) return `<span class="badge outline">GitLab is not connected</span>`;
    if (!x) return `<span class="badge outline">Not read yet</span>`;
    if (x.error) return `<span class="badge outline tone-fail">Failed</span>`;
    return `<span class="badge outline">${x.count} now</span>`;
  };
  const jiraNow = (snap.tickets || []).filter((t) => t.board === ctx.bd.id && !t.local).length;
  const mrNow = (snap.tickets || []).filter((t) => t.board === ctx.bd.id && isMrCard(t) && !t.source).length;
  const WHO = { reviewer: "Review requested from me", assignee: "Assigned to me", author: "Made by me", anyone: "All in these projects" };
  const gitlabRow = (src, i) => {
    const x = st(src);
    return `<div class="src-row" data-src="${i}">
      <div class="src-h">${ic("gitMerge")}<b>Automatic merge requests</b><span class="spacer"></span>${badge(src)}<button type="button" class="btn ghost-muted icon-sm" data-src-del="${i}" aria-label="Remove this source" title="Remove this source">${ic("trash")}</button></div>
      ${x?.error ? errorHtml(x.error) : ""}
      <div class="src-grid">
        <label class="field"><span class="field-l">Which</span><select class="input" data-sf="who">${optionsHtml(Object.entries(WHO), src.who)}</select></label>
        <label class="field"><span class="field-l">Projects</span><input class="input mono" data-sf="projects" value="${esc((src.projects || []).join(", "))}" placeholder="${src.who === "anyone" ? "Needed: group/app, group/api" : "All your projects"}" spellcheck="false"></label>
        <label class="field"><span class="field-l">Labels</span><input class="input" data-sf="labels" value="${esc((src.labels || []).join(", "))}" placeholder="Any label"></label>
        <label class="check src-drafts"><input type="checkbox" data-sf="drafts" ${src.drafts ? "checked" : ""}><span>Also draft merge requests</span></label>
        <label class="field"><span class="field-l">New cards go to</span><select class="input" data-sf="lane">${laneOpts(src.lane || lanes[0]?.id)}</select></label>
        <label class="field"><span class="field-l">Merged or closed go to</span><select class="input" data-sf="doneLane">${laneOpts(src.doneLane || doneLaneOf(ctx.bd))}</select></label>
      </div>
      <label class="check"><input type="checkbox" data-sf="runSteps" ${src.runSteps ? "checked" : ""}><span>Run the steps of that lane when a card arrives<span class="help">For example, a review of each new merge request.</span></span></label>
    </div>`;
  };
  main.innerHTML = `
    <div><h3>Sources</h3><p class="d">Where the cards of this board come from. They load again every minute.</p></div>
    <div class="s-cols cards">
    ${
      snap.gitlab
        ? `<div class="src-row">
      <div class="src-h">${ic("gitMerge")}<b>Merge requests that you add</b><span class="spacer"></span><span class="badge outline">${mrNow} now</span></div>
      <p class="help">The ones that you add with Add merge requests. They stay until you remove them.</p></div>`
        : ""
    }
    ${
      snap.connected
        ? `<div class="src-row">
      <div class="src-h">${ic("ticket")}<b>Jira tickets</b><span class="spacer"></span><span class="badge outline">${jiraNow} now</span></div>
      <p class="help">The tickets that you add with Add from Jira.</p>
      <label class="field"><span class="field-l">When a card moves to another lane</span><select class="input" id="s-jmoves" style="max-width:420px">${optionsHtml(
        [
          ["ask", "Move it on the board only, and offer the Jira move"],
          ["always", "Also move the ticket in Jira"],
        ],
        ctx.bd.jiraMoves || "ask"
      )}</select></label>
      <p class="help">With Autopilot on, the ticket always moves in Jira too.</p></div>`
        : ""
    }
    ${ctx.bd.sources.map(gitlabRow).join("")}
    ${
      ctx.bd.sources.length && !snap.gitlab
        ? `<p class="help">${ic("info")} Connect GitLab in <a href="#" class="link" data-go-tab="gitlab">Settings → Connections → GitLab</a>. Until then, these sources read nothing.</p>`
        : ""
    }
    <div class="src-row src-add"><div class="src-h">${ic("plus")}<b>Add a source</b></div>
      <div class="src-adds">
        <button type="button" class="btn outline sm" data-src-add="gitlab">${ic("gitMerge")}Automatic merge requests</button>
      </div>
      <p class="help">It adds a card for each merge request that it finds. With "Run the steps", a stage of the lane can review each one.</p></div></div>`;
  const list = (v) => v.split(/[,\n]/).map((x) => x.trim()).filter(Boolean);
  main.oninput = main.onchange = (e) => {
    if (e.target.id === "s-jmoves") {
      ctx.bd.jiraMoves = e.target.value;
      ctx.touched = true;
      return;
    }
    const row = e.target.closest("[data-src]");
    const f = e.target.dataset.sf;
    if (!row || !f) return;
    const src = ctx.bd.sources[Number(row.dataset.src)];
    if (f === "projects" || f === "labels") src[f] = list(e.target.value);
    else if (f === "drafts" || f === "runSteps") src[f] = e.target.checked;
    else src[f] = e.target.value;
    if (f === "who" && e.type === "change") showSources(ctx);
  };
  main.onclick = (e) => {
    const add = e.target.closest("[data-src-add]");
    if (add) {
      ctx.touched = true;
      ctx.bd.sources.push({ id: `gitlab-${Date.now().toString(36)}`, who: "reviewer", projects: [], labels: [], drafts: false, lane: lanes[0]?.id || "", runSteps: false, doneLane: doneLaneOf(ctx.bd) });
      showSources(ctx);
      return;
    }
    const del = e.target.closest("[data-src-del]");
    if (del) {
      ctx.bd.sources.splice(Number(del.dataset.srcDel), 1);
      ctx.touched = true;
      showSources(ctx);
      return;
    }
    const go = e.target.closest("[data-go-tab]");
    if (go) {
      e.preventDefault();
      collect();
      ctx.pickers = {};
      show(go.dataset.goTab);
    }
  };
}

/**
 * Settings → Board → Export: the board as a board file. The file has the saved
 * board, so changes on the Settings page must be saved first.
 */
function showExport(ctx) {
  const { cfg, main } = ctx;
  const saved = snap.config.boards.find((b) => b.id === ctx.bd.id);
  const changed = !saved || stableJson(saved) !== stableJson(ctx.bd);
  const used = [...new Set(ctx.bd.lanes.flatMap((l) => l.actions.map((s) => s.action)))].map((id) => cfg.actions?.find((a) => a.id === id)).filter(Boolean);
  const effects = (ctx.bd.stages || []).reduce((k, st) => k + (st.effects || []).length, 0);
  main.innerHTML = `<div><h3>Export</h3><p class="d">Save ${esc(ctx.bd.name)} as a board file. Someone imports it with <b>New board → From a file</b>, and gets the same flow on their own board.</p></div>
    <div class="exp-box">
      <div class="exp-col"><b>${ic("check")}In the file</b><ul>
        ${(ctx.bd.sources || []).length ? `<li>${plural(ctx.bd.sources.length, "GitLab source")}</li>` : ""}
        <li>${plural(ctx.bd.lanes.length, "lane")} with their steps, and the agent pipeline</li>
        ${(ctx.bd.stages || []).length ? `<li>${plural(ctx.bd.stages.length, "stage")} with prompts, outcomes and result fields</li>` : ""}
        ${effects ? `<li>${plural(effects, "effect")}</li>` : ""}
        ${used.length ? `<li>The actions that the lanes use: ${used.map((a) => `<b>${esc(a.name)}</b> (${esc(KINDS[a.kind]?.name || a.kind)})`).join(", ")}</li>` : ""}
      </ul></div>
      <div class="exp-col"><b>${ic("x")}Not in the file</b><ul>
        <li>Cards, agent runs and stage results</li>
        <li>Tokens and passwords (a webhook keeps only the name of its secret header)</li>
        <li>Your Autopilot settings</li>
        <li>The T3 Code projects of the stages, because they are of this computer</li>
      </ul></div>
    </div>
    ${
      changed
        ? `<div class="alert warning">${ic("alert")}<div class="alert-body">${saved ? "This board has changes that are not saved. The file has the saved board. Save first to export the changes." : "Save the new board first. Then you can export it."}</div></div>`
        : ""
    }
    ${
      used.some((a) => a.kind !== "agent")
        ? `<p class="help">The file has the commands and addresses of the shell and webhook actions. Share it only with people who may see them.</p>`
        : ""
    }
    <div class="exp-acts"><button type="button" class="btn primary sm" id="exp-save" ${saved ? "" : "disabled"}>${ic("download")}Save to a file…</button><button type="button" class="btn outline sm" id="exp-copy" ${saved ? "" : "disabled"}>${ic("copy")}Copy the text</button></div>`;
  const fileName = () => `${(saved.name || "board").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "board"}.pfboard.json`;
  $("#exp-save", main).onclick = async (e) => {
    const b = e.currentTarget;
    b.disabled = true;
    try {
      if (WEB) {
        const text = await invoke("board_export", { id: saved.id });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
        a.download = fileName();
        document.body.append(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(a.href), 5000);
        toast("The board file is ready", `Your browser saves it as ${fileName()}.`, "good");
      } else {
        const path = await invoke("board_export_save", { id: saved.id });
        if (path) toast("Board exported", path, "good");
      }
    } catch (err) {
      toast("Could not export the board", String(err), "warn");
    }
    b.disabled = false;
  };
  $("#exp-copy", main).onclick = async () => {
    try {
      copyText(await invoke("board_export", { id: saved.id }), "Board file copied");
    } catch (err) {
      toast("Could not export the board", String(err), "warn");
    }
  };
}

/**
 * Settings → Board: the lanes (Jira statuses, the status a drop sets, a
 * label, the action on enter) and the agent pipeline between them.
 */
async function showBoard(ctx) {
  const { cfg, statusesOf, main, show } = ctx;
  cfg.actions ||= [];
  if (ctx.addLane) {
    ctx.addLane = false;
    const id = `lane-${Date.now().toString(36)}`;
    // Before the done lane when it is the last one.
    const at = ctx.bd.lanes.length > 1 && ctx.bd.lanes[ctx.bd.lanes.length - 1].id === doneLaneOf(ctx.bd) ? ctx.bd.lanes.length - 1 : ctx.bd.lanes.length;
    ctx.bd.lanes.splice(at, 0, { id, name: "New lane", statuses: [], dropStatus: "", label: "", actions: [] });
    ctx.focusLane = id;
    ctx.touched = true;
  }
  main.innerHTML = `<div class="loading">${spinner()}Reading statuses from Jira…</div>`;
  let err = "";
  // The user can choose another board while Jira answers: only the page of
  // the board that is still chosen draws.
  const forBoard = ctx.bd;
  let read = [];
  try {
    // With no Jira there are no statuses: lanes hold local tasks only.
    statusesOf[forBoard.id] ||= snap.connected ? await invoke("jira_statuses", { board: forBoard.id }) : [];
    read = statusesOf[forBoard.id] || [];
  } catch (e) {
    err = String(e);
  }
  if (ctx.tab !== "board" || ctx.bd !== forBoard) return;
  ctx.statuses = read;
  ctx.bd.noLane ||= [];
  for (const l of ctx.bd.lanes) l.viewOnly ||= [];
  // Same rule as engine::category_lane: only Jira's category, never the status name.
  const categoryLane = (st) => (st.category === "new" ? ctx.bd.lanes[0]?.id || "" : st.category === "done" ? doneLaneOf(ctx.bd) : workLaneOf(ctx.bd));
  const owner = (name) => ctx.bd.lanes.find((l) => l.statuses.includes(name.toLowerCase()));
  const hidden = (name) => ctx.bd.noLane.includes(name.toLowerCase());
  const laneOf = (st) => owner(st.name)?.id || (hidden(st.name) ? "" : categoryLane(st));
  const nameOf = (id) => ctx.bd.lanes.find((l) => l.id === id)?.name || id;
  const whereNow = (st) => (owner(st.name) ? nameOf(owner(st.name).id) : hidden(st.name) ? "no lane" : "not chosen");
  // The Jira statuses, and the statuses that the lanes name but Jira does not list now.
  const allStatuses = () => {
    const list = [...ctx.statuses];
    const have = new Set(list.map((st) => st.name.toLowerCase()));
    for (const k of [...ctx.bd.lanes.flatMap((l) => l.statuses), ...ctx.bd.noLane]) {
      if (!have.has(k)) {
        have.add(k);
        list.push({ name: k, category: "" });
      }
    }
    return list;
  };
  const unplaced = () => allStatuses().filter((st) => !owner(st.name) && !hidden(st.name));
  /** Puts a status in a lane (`to` = lane id) or in "No lane" (`__none`). A status that closes the ticket starts as view only. */
  const placeStatus = (k, to) => {
    const st = allStatuses().find((x) => x.name.toLowerCase() === k);
    for (const x of ctx.bd.lanes) {
      x.statuses = x.statuses.filter((v) => v !== k);
      x.viewOnly = x.viewOnly.filter((v) => v !== k);
      if ((x.dropStatus || "").toLowerCase() === k) x.dropStatus = "";
    }
    ctx.bd.noLane = ctx.bd.noLane.filter((v) => v !== k);
    if (to === "__none") return ctx.bd.noLane.push(k);
    const x = ctx.bd.lanes.find((l) => l.id === to);
    if (!x) return;
    x.statuses.push(k);
    if (st?.category === "done") x.viewOnly.push(k);
  };
  const CAT = { new: "To do", indeterminate: "In progress", done: "Done" };
  const statusRow = (st) => {
    const k = st.name.toLowerCase();
    const l = owner(st.name);
    const none = hidden(st.name);
    const sets = !!l && !l.viewOnly.includes(k);
    const note = l
      ? (l.dropStatus || "").toLowerCase() === k
        ? `A drop on ${esc(l.name)} sets it.`
        : !sets
          ? "Shows only. A move does not set it."
          : st.category === "done"
            ? `<span class="warn">${ic("alert")}A move closes the ticket.</span>`
            : ""
      : none
        ? "Its tickets do not show on this board."
        : `<span class="warn">${ic("alert")}No lane yet. It shows in ${esc(nameOf(categoryLane(st)) || "the first lane")} by its Jira category.</span>`;
    return `<div class="st-row ${l || none ? "" : "loose"}" data-st="${esc(k)}" role="row">
      <div class="st-name" role="cell"><b>${esc(st.name)}</b><span class="st-cat">${st.category ? esc(CAT[st.category] || st.category) : "Not in Jira now"}</span></div>
      <div role="cell"><select class="input" data-st-lane aria-label="Lane of ${esc(st.name)}">${l || none ? "" : `<option value="" selected>Choose a lane…</option>`}${optionsHtml(
        [...ctx.bd.lanes.map((x) => [x.id, esc(x.name)]), ["__none", "No lane (hide)"]],
        none ? "__none" : l?.id
      )}</select></div>
      <label class="check st-set" role="cell"><input type="checkbox" data-st-set ${sets ? "checked" : ""} ${l ? "" : "disabled"}><span>A move sets it</span></label>
      <div class="st-note" role="cell">${note}</div></div>`;
  };
  const statusTable = () => {
    const list = allStatuses();
    if (!list.length) return "";
    const need = unplaced().length;
    return `<section class="st-map" aria-label="Jira statuses">
      <div class="st-map-h"><h3>Jira statuses</h3>${need ? `<span class="badge warn">${need} need${need === 1 ? "s" : ""} a lane</span>` : ""}<span class="spacer"></span>${
        need ? `<button type="button" class="btn outline sm" id="s-st-propose" title="To do → ${esc(nameOf(ctx.bd.lanes[0]?.id))}, Done → ${esc(nameOf(doneLaneOf(ctx.bd)))} (shows only), In progress → ${esc(nameOf(workLaneOf(ctx.bd)))}">${ic("check")}Use the proposals (${need})</button>` : ""
      }</div>
      <p class="d">Choose the lane of each Jira status.</p>
      <div class="st-table" role="table" aria-label="Jira statuses and their lanes">${list.map(statusRow).join("")}</div></section>`;
  };
  const stepHelp = (s) => {
    if (s.action.startsWith("stage:")) {
      const st = (ctx.bd.stages || []).find((x) => `stage:${x.id}` === s.action);
      if (!st) return "The stage is gone.";
      return esc(WORKSPACES[st.workspace]?.short || "");
    }
    const a = cfg.actions.find((x) => x.id === s.action);
    if (a) {
      if (a.kind === "shell") return a.command.trim() ? `Runs <code>${esc(clip(a.command.trim().split("\n")[0], 90))}</code>` : "No command yet. Add it in Settings → Actions.";
      if (a.kind === "webhook") return a.url.trim() ? `Posts to <code>${esc(clip(a.url.trim(), 90))}</code>` : "No address yet. Add it in Settings → Actions.";
      return a.prompt.trim()
        ? `An agent with your prompt${a.readiness ? ". It says if the ticket is ready to implement" : ""}${a.postComment ? ". Its summary goes to Jira as a comment" : ""}.`
        : "No prompt yet. Add it in Settings → Actions.";
    }
    return (
      {
        startAgent: "Opens the start dialog. QA findings that wait go back to the agent.",
        startQa: "Starts the QA agent on the agent's branch.",
        openMr: snap.gitlab
          ? "The agent pushes, then the merge request opens and Jira gets its link."
          : "The agent pushes and opens the merge request.",
        comment: "",
        merge: snap.gitlab
          ? "When the merge request is approved and its pipeline passed, Prompt Factory merges it. A merge cannot be undone."
          : "Connect GitLab in Settings → Connections → GitLab: this step needs it.",
      }[s.action] || ""
    );
  };
  // "Then": where the card goes when an agent step ends. The implementation
  // and QA settings are of the board; they show in each step that uses them.
  const A = () => ctx.bd.automation;
  const placeSel = (f, from, label, places) => {
    const v = A()[f] || "";
    const opts = places
      .map(([p, n]) => {
        const t = p ? laneTarget(ctx.bd, p, from) : "";
        const now = p === "" ? "" : t ? ` · ${nameOf(t)}` : " · the card stays";
        return `<option value="${p}" ${v === p ? "selected" : ""}>${n}${esc(now)}</option>`;
      })
      .join("");
    const lanesOpts = optionsHtml(ctx.bd.lanes.map((x) => [x.id, esc(x.name)]), v);
    return `<div class="field"><label>${label}</label><select class="input" data-pipe="${f}"><optgroup label="Where the lanes are now">${opts}</optgroup><optgroup label="Always this lane">${lanesOpts}</optgroup></select></div>`;
  };
  const NEXT_P = [TO_NEXT, "The next lane"];
  const STAY_P = ["", "Stay in its lane"];
  const AGENT_P = [TO_AGENT, "Back to the agent"];
  const thenHtml = (l, s) => {
    if (s.action === "startAgent") {
      const t = ctx.bd.lanes.find((x) => x.id === laneTarget(ctx.bd, A().afterAgent, l.id));
      const note = !t
        ? "The card stays in this lane."
        : laneHas(t, "startQa")
          ? `QA starts in <b>${esc(t.name)}</b>.`
          : laneHas(t, "startAgent")
            ? `<b>${esc(t.name)}</b> starts the agent too. The card goes there, and the agent does not start again.`
            : `Then the steps of <b>${esc(t.name)}</b> run.`;
      return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><div class="row2">${placeSel("afterAgent", l.id, "When the agent finishes", [NEXT_P, STAY_P])}<div></div></div><p class="help">${note}</p></div>`;
    }
    if (s.action === "startQa") {
      const back = ctx.bd.lanes.find((x) => x.id === laneTarget(ctx.bd, A().afterFail, l.id));
      const failNote = !back
        ? "The card stays here, and the findings wait for you."
        : laneHas(back, "startAgent")
          ? `The findings go back to the agent in <b>${esc(back.name)}</b>.`
          : `<b>${esc(back.name)}</b> does not start the agent, so the findings wait for you there.`;
      return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><div class="row2">${placeSel("afterPass", l.id, "When QA passes", [NEXT_P, STAY_P])}${placeSel("afterFail", l.id, "When QA finds blockers", [AGENT_P, STAY_P, NEXT_P])}</div>
        <p class="help">A pass also adds a Jira comment with the QA summary. Stay in its lane keeps the ticket in its QA status for your QA team. ${failNote}</p>
        <div class="field inline"><label>Rounds before Prompt Factory asks you</label><input type="number" class="input rounds" min="1" max="9" data-pipe-rounds value="${A().maxRounds}"></div>
        <label class="check"><input type="checkbox" data-pipe-review ${A().reviewFindings !== false ? "checked" : ""}><span>Check blockers before they go back</span></label>
        <p class="help">The finding reviewer checks each blocker first.</p></div>`;
    }
    const stg = s.action.startsWith("stage:") && (ctx.bd.stages || []).find((x) => `stage:${x.id}` === s.action);
    if (stg) {
      return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><p class="help" style="margin:0">${esc(outcomesLine(stg, ctx.bd))}</p>
        <div><button type="button" class="btn ghost xs" data-step-stage="${esc(stg.id)}">${ic("pencil")}Change the outcomes in Settings → Stages</button></div></div>`;
    }
    return "";
  };
  const stepHtml = (l, s, j) => {
    const info = stepInfo(s.action, cfg.actions, ctx.bd);
    const others = ctx.bd.lanes.filter((x) => x.id !== l.id && !s.from.includes(x.id));
    const fromChips = s.from
      .map((f) => `<span class="st-chip">${esc(nameOf(f))}<button type="button" data-from-del="${esc(f)}" aria-label="Remove ${esc(nameOf(f))}" title="Remove">${ic("x")}</button></span>`)
      .join("");
    const fromAdd = others.length
      ? `<select class="input st-add" data-from-add aria-label="Run step ${j + 1} only for cards from a lane"><option value="">${s.from.length ? "Add a lane…" : "Any lane"}</option>${optionsHtml(
          others.map((x) => [x.id, esc(x.name)])
        )}</select>`
      : "";
    const hint = stepHelp(s);
    const own = cfg.actions.find((x) => x.id === s.action);
    return `<li class="step" data-step="${j}">
      <div class="step-h"><span class="step-n">${j + 1}</span>${ic(info.icon)}<b class="step-name">${esc(info.name)}</b>${info.kind ? `<span class="badge">${esc(info.kind)}</span>` : ""}<span class="spacer"></span>
        ${own ? `<button type="button" class="btn ghost-muted xs" data-step-edit="${esc(own.id)}" title="Edit in Settings → Actions">${ic("pencil")}Edit</button>` : ""}
        <button type="button" class="btn ghost-muted icon-xs" data-step-mv="-1" ${j === 0 ? "disabled" : ""} aria-label="Move step ${j + 1} up" title="Run earlier">${ic("chevronUp")}</button>
        <button type="button" class="btn ghost-muted icon-xs" data-step-mv="1" ${j === l.actions.length - 1 ? "disabled" : ""} aria-label="Move step ${j + 1} down" title="Run later">${ic("chevronDown")}</button>
        <button type="button" class="btn ghost-muted icon-xs" data-step-del aria-label="Remove step ${j + 1}" title="Remove step">${ic("x")}</button></div>
      ${s.action === "merge" ? "" : `<div class="step-from"><span class="step-from-l">Only for cards from</span>${fromChips}${fromAdd}</div>`}
      ${s.action === "comment" ? `<textarea class="input" data-step-comment rows="2" placeholder="For example: Blocked. Waiting for the API team." aria-label="Comment text">${esc(s.comment || "")}</textarea>` : ""}
      ${hint ? `<p class="help">${hint}</p>` : ""}
      ${thenHtml(l, s)}
    </li>`;
  };
  const stepAdd = (l) => {
    const has = (id) => l.actions.some((s) => s.action === id);
    const builtins = optionsHtml(Object.entries(BUILTIN_STEPS).filter(([id]) => id === "comment" || !has(id)).map(([id, b]) => [id, esc(b.name)]));
    const own = optionsHtml(cfg.actions.map((a) => [a.id, `${esc(a.name)} (${esc(KINDS[a.kind]?.name || a.kind)})`]));
    const stages = optionsHtml((ctx.bd.stages || []).filter((st) => !has(`stage:${st.id}`)).map((st) => [`stage:${st.id}`, esc(st.name)]));
    return `<select class="input st-add step-add" data-step-add aria-label="Add a step to ${esc(l.name)}"><option value="">Add a step…</option><optgroup label="Built-in">${builtins}</optgroup>${
      stages ? `<optgroup label="Stages of this board">${stages}</optgroup>` : ""
    }${own ? `<optgroup label="Your actions">${own}</optgroup>` : ""}<option value="__newstage">New stage…</option><option value="__new">New action…</option></select>`;
  };
  const laneHtml = (l, i) => {
    const mine = allStatuses().filter((st) => laneOf(st) === l.id);
    const autoHere = mine.filter((st) => !owner(st.name));
    const free = ctx.statuses.filter((st) => !owner(st.name));
    const chips = l.statuses
      .map((k) => {
        const st = ctx.statuses.find((x) => x.name.toLowerCase() === k);
        const view = l.viewOnly.includes(k);
        return `<span class="st-chip ${view ? "view" : ""}" ${view ? 'title="Shows only. A move does not set it."' : ""}>${view ? ic("eye") : ""}${esc(st?.name || k)}<button type="button" data-st-del="${esc(k)}" aria-label="Remove ${esc(st?.name || k)}" title="Remove">${ic("x")}</button></span>`;
      })
      .join("");
    const add = free.length
      ? `<select class="input st-add" data-st-add aria-label="Add a Jira status to ${esc(l.name)}"><option value="">Add a status…</option>${optionsHtml(
          free.map((st) => [st.name.toLowerCase(), `${esc(st.name)} (${esc(whereNow(st))})`])
        )}</select>`
      : "";
    const sets = mine.filter((st) => l.statuses.includes(st.name.toLowerCase()) && !l.viewOnly.includes(st.name.toLowerCase()));
    const drops = optionsHtml(sets.map((st) => [st.name, esc(st.name)]), sets.find((st) => st.name.toLowerCase() === (l.dropStatus || "").toLowerCase())?.name);
    const missingDrop = l.dropStatus && !mine.some((st) => st.name.toLowerCase() === l.dropStatus.toLowerCase());
    return `<section class="lane-ed ${ctx.focusLane === l.id ? "focus" : ""}" data-lane="${esc(l.id)}" data-role="${laneRole(l, ctx.bd)}" aria-label="${esc(l.name)} lane">
      <div class="lane-ed-h">${ic(laneIcon(l, cfg.actions, ctx.bd))}<input class="input lane-name" data-f="name" value="${esc(l.name)}" aria-label="Lane name" spellcheck="false"><span class="spacer"></span>
        <button type="button" class="btn ghost-muted icon-xs" data-mv="-1" ${i === 0 ? "disabled" : ""} aria-label="Move ${esc(l.name)} up" title="Move up">${ic("chevronUp")}</button>
        <button type="button" class="btn ghost-muted icon-xs" data-mv="1" ${i === ctx.bd.lanes.length - 1 ? "disabled" : ""} aria-label="Move ${esc(l.name)} down" title="Move down">${ic("chevronDown")}</button>
        <button type="button" class="btn ghost-muted icon-xs" data-lane-del ${ctx.bd.lanes.length < 2 ? 'disabled title="A board keeps at least one lane"' : 'title="Delete lane"'} aria-label="Delete ${esc(l.name)}">${ic("trash")}</button></div>
      <div class="field"><label>Jira statuses</label><div class="st-chips">${chips}${add}${!chips && !add ? `<span class="hint">No statuses.</span>` : ""}</div>
        ${autoHere.length ? `<p class="help">Also here until you choose their lane: ${autoHere.map((st) => esc(st.name)).join(", ")}. A move does not set them.</p>` : ""}</div>
      <div class="row2">
        <div class="field"><label>A drop sets the status</label><select class="input" data-f="dropStatus"><option value="">Any status of this lane</option>${drops}${
          missingDrop ? `<option value="${esc(l.dropStatus)}" selected>${esc(l.dropStatus)}</option>` : ""
        }</select></div>
        <div class="field"><label title="Tickets with this label show in this lane, also when Jira has no status for it">Label <span class="hint">optional</span></label><input class="input mono" data-f="label" value="${esc(l.label || "")}" placeholder="none" spellcheck="false" autocomplete="off"></div>
      </div>
      ${l.label ? `<p class="help">Tickets with the label <code>${esc(l.label)}</code> show here.</p>` : ""}
      <div class="field"><label>When a card enters, in order</label>
        ${l.actions.length ? `<ol class="steps">${l.actions.map((st, j) => stepHtml(l, st, j)).join("")}</ol>` : `<p class="help steps-none">Nothing runs. Prompt Factory only changes the Jira status.</p>`}
        <div>${stepAdd(l)}</div></div>
    </section>`;
  };
  // The path of a card, as the lanes and their agent steps make it now.
  const flowHtml = () => {
    const tag = (l) => [laneHas(l, "startAgent") ? "agent" : "", laneHas(l, "startQa") ? "QA agent" : "", ...(l.actions || []).filter((x) => x.action.startsWith("stage:")).map((x) => stepInfo(x.action, cfg.actions, ctx.bd).name)].filter(Boolean);
    const chips = ctx.bd.lanes
      .map((l) => {
        const t = tag(l);
        return `<span class="chip ${laneHas(l, "startQa") ? "qa" : t.length ? "ag" : ""}">${esc(l.name)}${t.length ? `<small> · ${esc(t.join(", "))}</small>` : ""}</span>`;
      })
      .join(`<span class="arr">→</span>`);
    const qa = ctx.bd.lanes.find((l) => laneHas(l, "startQa"));
    const back = qa && ctx.bd.lanes.find((x) => x.id === laneTarget(ctx.bd, A().afterFail, qa.id));
    return `<div class="flow" aria-label="The lanes in order">${chips}${back ? `<span class="arr">QA blockers:</span><span class="chip ag">${esc(back.name)}</span>` : ""}</div>`;
  };
  // Draws the page again and keeps the focus on the same control (Tab from a
  // name or label field moves on as normal).
  const draw = () => {
    const keepY = main.scrollTop;
    const act = document.activeElement;
    const actLane = act?.closest?.("[data-lane]")?.dataset.lane;
    const actSel = act?.id ? `#${CSS.escape(act.id)}` : act?.dataset?.f ? `[data-f="${act.dataset.f}"]` : act?.matches?.("[data-st-add]") ? "[data-st-add]" : null;
    main.innerHTML = `<div><h3>Lanes</h3><p class="d">A drop on a lane sets its Jira status and runs its steps. Changes made in Jira run nothing.</p>
        ${err ? errorHtml(err, "Could not read the statuses from Jira") : ""}</div>
      ${statusTable()}
      ${flowHtml()}
      <div class="lanes-ed">${ctx.bd.lanes.map(laneHtml).join("")}</div>
      <div><button type="button" class="btn outline sm" id="s-lane-add">${ic("plus")}Add lane</button></div>`;
    main.scrollTop = keepY;
    if (actSel && main.contains(act) === false) {
      const scope = actLane ? main.querySelector(`[data-lane="${CSS.escape(actLane)}"]`) : main;
      scope?.querySelector(actSel)?.focus({ preventScroll: true });
    }
  };
  draw();
  if (ctx.focusLane) {
    const el = main.querySelector(`[data-lane="${CSS.escape(ctx.focusLane)}"]`);
    el?.scrollIntoView({ block: "center" });
    const name = el?.querySelector(".lane-name");
    name?.focus();
    if (ctx.bd.lanes.find((l) => l.id === ctx.focusLane)?.name === "New lane") name?.select();
    ctx.focusLane = null;
  }
  const laneAt = (el) => ctx.bd.lanes.find((l) => l.id === el.closest("[data-lane]")?.dataset.lane);
  const stepAt = (el) => {
    const li = el.closest("[data-step]");
    return li ? laneAt(el)?.actions[Number(li.dataset.step)] : null;
  };
  // After a redraw: focus the same control of the same lane (and step).
  // Returns undefined when no such control is left (the caller can try another).
  const refocus = (l, sel, j = null) => {
    const el = main.querySelector(`[data-lane="${CSS.escape(l.id)}"] ${j == null ? "" : `[data-step="${j}"] `}${sel}`);
    el?.focus({ preventScroll: true });
    return el ? true : undefined;
  };
  main.oninput = (e) => {
    const l = laneAt(e.target);
    const f = e.target.dataset.f;
    if (l && (f === "name" || f === "label")) l[f] = e.target.value;
    if (e.target.matches("[data-step-comment]")) stepAt(e.target).comment = e.target.value;
  };
  main.onchange = (e) => {
    const t = e.target;
    if (t.matches("[data-pipe-review]")) return (A().reviewFindings = t.checked);
    if (t.matches("[data-pipe-rounds]")) return (A().maxRounds = Math.max(1, Math.min(9, parseInt(t.value, 10) || 1)));
    if (t.dataset.pipe) {
      A()[t.dataset.pipe] = t.value;
      ctx.touched = true;
      // The notes and the "· lane" names change with the choice.
      const l = laneAt(t);
      const j = Number(t.closest("[data-step]")?.dataset.step);
      draw();
      return l && refocus(l, `[data-pipe="${t.dataset.pipe}"]`, j);
    }
    const row = t.closest("[data-st]");
    if (row) {
      const k = row.dataset.st;
      if (t.matches("[data-st-lane]") && t.value) placeStatus(k, t.value);
      if (t.matches("[data-st-set]")) {
        const x = owner(k);
        if (x) x.viewOnly = t.checked ? x.viewOnly.filter((v) => v !== k) : [...x.viewOnly, k];
        if (x && !t.checked && (x.dropStatus || "").toLowerCase() === k) x.dropStatus = "";
      }
      const sel = t.matches("[data-st-set]") ? "[data-st-set]" : "[data-st-lane]";
      draw();
      main.querySelector(`[data-st="${CSS.escape(k)}"] ${sel}`)?.focus({ preventScroll: true });
      return;
    }
    const l = laneAt(t);
    if (!l) return;
    if (t.dataset.f === "dropStatus") l.dropStatus = t.value;
    else if (t.matches("[data-step-add]") && t.value) {
      if (t.value === "__newstage") {
        const st = newStage(ctx);
        l.actions.push({ action: `stage:${st.id}`, from: [], comment: "" });
        ctx.focusStage = st.id;
        return show("stages");
      }
      if (t.value === "__new") {
        const a = newAction(ctx);
        l.actions.push({ action: a.id, from: [], comment: "" });
        ctx.focusAction = a.id;
        return show("actions");
      }
      if (t.value === "merge") {
        // Merges cannot be undone: ask first.
        const lane = l;
        t.value = "";
        confirmDialog({
          title: "Merge when approved?",
          text: `Approved merge requests in ${lane.name} merge with no question when the pipeline passes. A merge cannot be undone.`,
          ok: "Add the step",
        }).then((yes) => {
          if (!yes) return;
          lane.actions.push({ action: "merge", from: [], comment: "" });
          draw();
        });
        return;
      }
      l.actions.push({ action: t.value, from: [], comment: "" });
      draw();
      if (t.value === "comment") refocus(l, "[data-step-comment]", l.actions.length - 1);
      else refocus(l, "[data-step-add]");
    } else if (t.matches("[data-from-add]") && t.value) {
      const j = Number(t.closest("[data-step]").dataset.step);
      l.actions[j].from.push(t.value);
      draw();
      refocus(l, "[data-from-add]", j);
    } else if (t.matches("[data-st-add]") && t.value) {
      placeStatus(t.value, l.id);
      draw();
      main.querySelector(`[data-lane="${CSS.escape(l.id)}"] [data-st-add]`)?.focus();
    }
  };
  main.onclick = async (e) => {
    if (e.target.closest("#s-st-propose")) {
      for (const st of unplaced()) placeStatus(st.name.toLowerCase(), categoryLane(st) || "__none");
      ctx.touched = true;
      draw();
      return main.querySelector(".st-map h3")?.scrollIntoView({ block: "nearest" });
    }
    if (e.target.closest("#s-lane-add")) {
      ctx.addLane = true;
      ctx.touched = true;
      return showBoard(ctx);
    }
    const b = e.target.closest("button");
    const l = b && laneAt(b);
    if (!l) return;
    const i = ctx.bd.lanes.indexOf(l);
    ctx.touched = true;
    const li = b.closest("[data-step]");
    const j = li ? Number(li.dataset.step) : -1;
    if (b.dataset.stepEdit) {
      ctx.focusAction = b.dataset.stepEdit;
      return show("actions");
    } else if (b.dataset.stepStage) {
      ctx.focusStage = b.dataset.stepStage;
      return show("stages");
    } else if (b.dataset.fromDel) {
      l.actions[j].from = l.actions[j].from.filter((f) => f !== b.dataset.fromDel);
      draw();
      refocus(l, "[data-from-add]", j);
    } else if (b.dataset.stepMv) {
      const k = j + Number(b.dataset.stepMv);
      if (k < 0 || k >= l.actions.length) return;
      [l.actions[j], l.actions[k]] = [l.actions[k], l.actions[j]];
      draw();
      refocus(l, `[data-step-mv="${b.dataset.stepMv}"]:not(:disabled)`, k) ?? refocus(l, "[data-step-mv]:not(:disabled)", k);
    } else if (b.matches("[data-step-del]")) {
      l.actions.splice(j, 1);
      draw();
      refocus(l, "[data-step-add]");
    } else if (b.dataset.stDel) {
      l.statuses = l.statuses.filter((k) => k !== b.dataset.stDel);
      l.viewOnly = l.viewOnly.filter((k) => k !== b.dataset.stDel);
      if (l.dropStatus.toLowerCase() === b.dataset.stDel) l.dropStatus = "";
      draw();
    } else if (b.dataset.mv) {
      const j = i + Number(b.dataset.mv);
      if (j < 0 || j >= ctx.bd.lanes.length) return;
      [ctx.bd.lanes[i], ctx.bd.lanes[j]] = [ctx.bd.lanes[j], ctx.bd.lanes[i]];
      draw();
      main.querySelector(`[data-lane="${CSS.escape(l.id)}"] [data-mv="${b.dataset.mv}"]:not(:disabled)`)?.focus();
    } else if (b.matches("[data-lane-del]")) {
      if (ctx.bd.lanes.length < 2) return;
      if (!(await confirmDialog({ title: `Delete the ${l.name} lane?`, text: `${LANE_DEL_TEXT} This happens when you save.`, ok: "Delete lane", danger: true }))) return;
      ctx.bd.lanes.splice(i, 1);
      for (const f of ["afterAgent", "afterPass", "afterFail"]) if (A()[f] === l.id) A()[f] = "";
      for (const x of ctx.bd.lanes) for (const st of x.actions) st.from = st.from.filter((f) => f !== l.id);
      draw();
    }
  };
}
