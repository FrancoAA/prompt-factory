"use strict";
// Settings → Stages.
// Each page is a function that gets `ctx` from openSettings (settings.js).

/** A new stage on the edited board, with one outcome that waits for the user. */
function newStage(ctx) {
  const { cfg } = ctx;
  const st = {
    id: `stage-${Date.now().toString(36)}`,
    name: "New stage",
    harness: structuredClone(cfg.agents.implement),
    workspace: "none",
    projectId: "",
    prompt: "",
    fields: [],
    outcomes: [{ name: "done", when: "You finished the task.", lane: "", wait: true }],
    effects: [],
    newThread: false,
  };
  (ctx.bd.stages ||= []).push(st);
  ctx.touched = true;
  return st;
}

/**
 * Settings → Stages: the agent steps of the edited board. A lane step starts
 * a stage; the agent gives back a summary, an outcome and the result fields;
 * the outcome moves the card or makes it wait for the user.
 */
async function showStages(ctx) {
  const { collect, main, show } = ctx;
  main.innerHTML = `<div class="loading">${spinner()}Loading…</div>`;
  const got = await loadInto(ctx, Promise.all([invoke("action_info"), invoke("list_projects").catch(() => [])]));
  if (!got || ctx.tab !== "stages") return;
  const [info, projects] = got;
  ctx.bd.stages ||= [];
  const gitProjects = projects.filter((p) => p.isGit);
  let cur = (ctx.focusStage && ctx.bd.stages.some((x) => x.id === ctx.focusStage) ? ctx.focusStage : ctx.bd.stages[0]?.id) || null;
  ctx.focusStage = null;
  const stage = () => ctx.bd.stages.find((x) => x.id === cur);
  const usedIn = (st) => ctx.bd.lanes.filter((l) => l.actions.some((x) => x.action === `stage:${st.id}`)).map((l) => l.name);
  const KIND_NAMES = { text: "Text", number: "Number", flag: "Yes or no", choice: "Choice", list: "List" };
  const kindSel = (f, path, nested) =>
    `<select class="input" data-ff="kind" data-fpath="${path}" aria-label="Type of ${esc(f.name || "the field")}">${optionsHtml(
      Object.entries(KIND_NAMES).filter(([k]) => !(nested && k === "list")),
      f.kind
    )}</select>`;
  const fieldRow = (f, path, nested = false) => `<div class="stg-f ${nested ? "sub" : ""}">
      <input class="input mono" data-ff="name" data-fpath="${path}" value="${esc(f.name)}" placeholder="name" spellcheck="false" aria-label="Field name">
      ${kindSel(f, path, nested)}
      <input class="input" data-ff="help" data-fpath="${path}" value="${esc(f.help)}" placeholder="What goes in it, for the agent" aria-label="What goes in ${esc(f.name || "the field")}">
      <button type="button" class="btn ghost-muted icon-xs" data-f-del="${path}" aria-label="Delete the field" title="Delete">${ic("trash")}</button>
      ${f.kind === "choice" ? `<input class="input stg-choices" data-ff="choices" data-fpath="${path}" value="${esc((f.choices || []).join(", "))}" placeholder="The choices, with commas: low, high" aria-label="Choices">` : ""}
    </div>${
      f.kind === "list" && !nested
        ? `<div class="stg-items">${(f.items || []).map((x, j) => fieldRow(x, `${path}.${j}`, true)).join("")}<button type="button" class="btn ghost xs" data-f-add="${path}">${ic("plus")}Add a field to each item</button>${
            (f.items || []).length ? "" : `<p class="help">No item fields: each item is a text.</p>`
          }</div>`
        : ""
    }`;
  const outcomeRow = (o, i) => `<div class="stg-o">
      <input class="input mono" data-of="name" data-oi="${i}" value="${esc(o.name)}" placeholder="name" spellcheck="false" aria-label="Outcome name">
      <input class="input" data-of="when" data-oi="${i}" value="${esc(o.when)}" placeholder="When the agent chooses it" aria-label="When the agent chooses ${esc(o.name)}">
      <select class="input" data-of="lane" data-oi="${i}" aria-label="Lane after ${esc(o.name)}"><option value="">Stays in its lane</option>${optionsHtml(
        [[TO_NEXT, "Moves to the next lane"], ...ctx.bd.lanes.map((l) => [l.id, `Move to ${esc(l.name)}`])],
        o.lane
      )}</select>
      <label class="check"><input type="checkbox" data-of="wait" data-oi="${i}" ${o.wait ? "checked" : ""}><span>Waits for you</span></label>
      <button type="button" class="btn ghost-muted icon-xs" data-o-del="${i}" aria-label="Delete ${esc(o.name)}" title="Delete" ${stage().outcomes.length < 2 ? "disabled" : ""}>${ic("trash")}</button>
    </div>`;
  // Effects: what Prompt Factory does with the items of a list field.
  const listFields = (st) => st.fields.filter((f) => f.kind === "list" && f.name.trim());
  const itemFields = (st, e) => st.fields.find((f) => f.name === e.list)?.items || [];
  /** The item field for a role, by its name, like the app does. */
  const pickItem = (st, e, names, kinds) => {
    const items = itemFields(st, e);
    return (items.find((f) => names.includes(f.name.toLowerCase())) || items.find((f) => kinds.includes(f.kind)))?.name || "";
  };
  const fitEffect = (st, e) => {
    const lists = listFields(st);
    if (!lists.some((f) => f.name === e.list)) e.list = lists[0]?.name || "";
    const names = itemFields(st, e).map((f) => f.name);
    if (!names.includes(e.fileField)) e.fileField = pickItem(st, e, ["file", "path", "file_path"], []);
    if (!names.includes(e.lineField)) e.lineField = pickItem(st, e, ["line", "line_number"], ["number"]);
    if (!names.includes(e.titleField)) e.titleField = pickItem(st, e, ["title", "summary", "name"], []);
  };
  const FX_KINDS = { mrComments: "Comment on the merge request", jiraIssues: "Create Jira issues" };
  const itemSel = (st, e, i, key, none) =>
    `<select class="input" data-ef="${key}" data-ei="${i}"><option value="">${none}</option>${optionsHtml(
      itemFields(st, e).filter((f) => f.name.trim()).map((f) => [f.name, esc(f.name)]),
      e[key]
    )}</select>`;
  const effectRow = (st, e, i) => {
    fitEffect(st, e);
    const outcomes = st.outcomes.filter((o) => o.name.trim()).map((o) => [o.name, `When ${esc(o.name)}`]);
    const when = `<select class="input" data-ef="when" data-ei="${i}" aria-label="When"><option value="">Any outcome</option>${optionsHtml(outcomes, e.when)}</select>`;
    const kind = `<select class="input" data-ef="kind" data-ei="${i}" aria-label="What it does">${optionsHtml(Object.entries(FX_KINDS), e.kind)}</select>`;
    const lists = listFields(st).map((f) => [f.name, `Items of ${esc(f.name)}`]);
    const list = `<select class="input" data-ef="list" data-ei="${i}" aria-label="List field">${optionsHtml(lists, e.list)}</select>`;
    const more =
      e.kind === "jiraIssues"
        ? `<label class="stg-e-l"><span>Project</span><input class="input mono" data-ef="project" data-ei="${i}" value="${esc(e.project)}" placeholder="Same as the card" spellcheck="false"></label>
           <label class="stg-e-l"><span>Issue type</span><input class="input" data-ef="issueType" data-ei="${i}" value="${esc(e.issueType)}" placeholder="Bug"></label>
           <label class="stg-e-l"><span>Title from</span>${itemSel(st, e, i, "titleField", "The item's first line")}</label>`
        : `<label class="stg-e-l"><span>File from</span>${itemSel(st, e, i, "fileField", "No file: a general comment")}</label>
           <label class="stg-e-l"><span>Line from</span>${itemSel(st, e, i, "lineField", "No line")}</label>`;
    return `<div class="stg-e">
      <div class="stg-e-r">${when}${kind}${list}
        <label class="check"><input type="checkbox" data-ef="ask" data-ei="${i}" ${e.ask ? "checked" : ""}><span>Ask me first</span></label>
        <button type="button" class="btn ghost-muted icon-xs" data-e-del="${i}" aria-label="Delete the effect" title="Delete">${ic("trash")}</button></div>
      <div class="stg-e-r more">${more}</div>
      ${e.ask ? "" : `<p class="help warn-help">${ic("alert")}<span>Prompt Factory sends the items with no check by you, as soon as the stage ends.</span></p>`}
    </div>`;
  };
  const effectsField = (st) => {
    const lists = listFields(st);
    return `<div class="field"><label>Effects</label><p class="help">What happens to the items of a list field when the stage ends.</p>
        <div class="stg-es">${(st.effects || []).map((e, i) => effectRow(st, e, i)).join("")}</div>
        <div><button type="button" class="btn ghost xs" data-e-add ${lists.length ? "" : "disabled"}>${ic("plus")}Add an effect</button>${
          lists.length ? "" : `<p class="help">Add a List result field first, for example findings. An effect sends its items.</p>`
        }</div></div>`;
  };
  const insertMenu = () =>
    `<select class="input st-add ins-sel" data-stg-ins aria-label="Insert a placeholder"><option value="">Insert a placeholder…</option>${info.placeholders
      .map((v) => `<option value="{{${esc(v.name)}}}">{{${esc(v.name)}}} · ${esc(v.help)}</option>`)
      .join("")}</select>`;
  const editor = (st) => {
    const used = usedIn(st);
    const needsProject = st.workspace === "repository" || st.workspace === "branch";
    return `<div class="stg-ed">
      <div class="field"><label for="stg-name">Name</label><input class="input" id="stg-name" data-sf="name" value="${esc(st.name)}" maxlength="60" style="max-width:320px"></div>
      <div class="field"><label>Agent</label><div data-stg-harness></div></div>
      <div class="field"><label>Works in</label><div class="seg stg-ws" role="radiogroup" aria-label="Works in">${Object.entries(WORKSPACES)
        .map(([k, w]) => `<button type="button" role="radio" data-ws="${k}" class="${st.workspace === k ? "on" : ""}" aria-checked="${st.workspace === k}"><b>${w.name}</b><span>${w.text}</span></button>`)
        .join("")}</div>
        ${
          needsProject
            ? `<div class="field gap-top"><label for="stg-project">T3 Code project</label><select class="input" id="stg-project" data-sf="projectId"><option value="">Choose a project…</option>${optionsHtml(
                gitProjects.map((p) => [p.id, `${esc(p.title)} — ${esc(p.root)}`]),
                st.projectId
              )}</select></div>`
            : st.workspace === "mergeRequest"
              ? `<p class="help gap-top">The agent works in the T3 Code project of the merge request's repository, or clones it.</p>`
              : ""
        }
        ${
          st.workspace === "branch" || st.workspace === "mergeRequest"
            ? `<p class="help gap-top">Each run gets a new thread, because each run makes its own worktree.</p>`
            : `<label class="check gap-top"><input type="checkbox" data-sf-check="newThread" ${st.newThread ? "checked" : ""}><span>Start a new thread each run</span></label>
               <p class="help check-help">Off: a new run goes to the thread of the last run, so the agent knows its earlier work.</p>`
        }</div>
      <div class="field"><div class="field-h"><label for="stg-prompt">Prompt</label>${insertMenu()}</div>
        <textarea class="input mono" id="stg-prompt" data-sf="prompt" rows="7" spellcheck="false" placeholder="For example: Review the change for {{key}} against the ticket. Report only real problems, each with its file and line.">${esc(st.prompt)}</textarea></div>
      <div class="s-cols"><div class="field"><label>Outcomes</label><p class="help">The agent chooses one.</p>
        <div class="stg-os">${st.outcomes.map(outcomeRow).join("")}</div>
        <div><button type="button" class="btn ghost xs" data-o-add>${ic("plus")}Add an outcome</button></div></div>
      <div class="field"><label>Result fields</label><p class="help">What the agent gives back. Later stages get them.</p>
        <div class="stg-fs">${st.fields.map((f, i) => fieldRow(f, String(i))).join("")}</div>
        <div><button type="button" class="btn ghost xs" data-f-add="">${ic("plus")}Add a field</button></div></div></div>
      ${effectsField(st)}
      <div class="stg-foot"><p class="help">${
        used.length ? `Starts when a card enters ${used.map((n) => `<b>${esc(n)}</b>`).join(", ")}.` : "No lane starts it yet. Add it to a lane in Settings → Lanes, or run it from the ticket panel."
      }</p><span class="spacer"></span><button type="button" class="btn danger-outline sm" data-stg-del>${ic("trash")}Delete stage</button></div>
    </div>`;
  };
  const draw = () => {
    collect();
    const keepY = main.scrollTop;
    const act = document.activeElement;
    const actSel = act && main.contains(act) && act.id ? `#${CSS.escape(act.id)}` : null;
    const st = stage();
    const item = (x, i) =>
      `<button type="button" class="stg-item ${x.id === cur ? "on" : ""}" data-stg="${esc(x.id)}"><span class="num">${i + 1}</span><span class="tx"><b>${esc(x.name)}</b><span>${esc(outcomesLine(x, ctx.bd))}</span></span></button>`;
    main.innerHTML = `<div><h3>Stages</h3><p class="d">Agent steps for the lanes of this board. The outcome that the agent chooses moves the card.</p></div>
      <div class="stg">
        <div class="stg-list">${ctx.bd.stages.map(item).join("")}
          <button type="button" class="stg-item builtin" data-goto="board"><span class="num">${ic("play")}</span><span class="tx"><b>Implement and QA</b><span>Built in. Add them to a lane on the Lanes page.</span></span></button>
          <button type="button" class="btn ghost sm stg-add" data-stg-add>${ic("plus")}Add a stage</button></div>
        ${st ? editor(st) : `<div class="stg-ed stg-none"><p class="help">No stage yet. A stage can review a merge request, plan tests, or do anything that you can write as a prompt.</p><div><button type="button" class="btn primary sm" data-stg-add>${ic("plus")}Add a stage</button></div></div>`}
      </div>`;
    main.scrollTop = keepY;
    if (actSel) main.querySelector(actSel)?.focus({ preventScroll: true });
    ctx.pickers.stage = st ? stepPicker(ctx, main.querySelector("[data-stg-harness]"), st.harness) : null;
    ctx.pickers.stageOf = st || null;
  };
  draw();
  const fieldAt = (path) => {
    const [i, j] = String(path).split(".").map(Number);
    const f = stage()?.fields[i];
    return j == null || Number.isNaN(j) ? f : f?.items?.[j];
  };
  main.oninput = (e) => {
    const t = e.target;
    const st = stage();
    if (!st) return;
    if (t.dataset.sf && t.tagName !== "SELECT") {
      st[t.dataset.sf] = t.value;
      if (t.dataset.sf === "name") {
        const b = main.querySelector(`[data-stg="${CSS.escape(st.id)}"] b`);
        if (b) b.textContent = t.value || "Stage";
      }
    }
    if (t.dataset.of && t.type !== "checkbox" && t.tagName !== "SELECT") st.outcomes[Number(t.dataset.oi)][t.dataset.of] = t.value;
    if (t.dataset.ef && t.tagName === "INPUT" && t.type !== "checkbox") {
      const e = st.effects[Number(t.dataset.ei)];
      e[t.dataset.ef] = t.dataset.ef === "project" ? t.value.toUpperCase() : t.value;
    }
    if (t.dataset.ff && t.tagName !== "SELECT") {
      const f = fieldAt(t.dataset.fpath);
      if (!f) return;
      if (t.dataset.ff === "choices") f.choices = t.value.split(",").map((x) => x.trim()).filter(Boolean);
      else f[t.dataset.ff] = t.value;
    }
  };
  main.onchange = (e) => {
    const t = e.target;
    const st = stage();
    if (!st) return;
    if (t.matches("[data-stg-ins]")) return typePick(t, $("#stg-prompt", main));
    if (t.dataset.sf === "projectId") st.projectId = t.value;
    if (t.dataset.sfCheck) {
      st[t.dataset.sfCheck] = t.checked;
      ctx.touched = true;
      return;
    }
    if (t.dataset.ef && (t.tagName === "SELECT" || t.type === "checkbox")) {
      const e = st.effects[Number(t.dataset.ei)];
      e[t.dataset.ef] = t.type === "checkbox" ? t.checked : t.value;
      ctx.touched = true;
      // The kind and the list change the other selects; "ask" shows or hides the warning.
      if (["kind", "list", "ask"].includes(t.dataset.ef)) {
        draw();
        main.querySelector(`[data-ef="${t.dataset.ef}"][data-ei="${t.dataset.ei}"]`)?.focus();
      }
      return;
    }
    if (t.dataset.of === "lane") st.outcomes[Number(t.dataset.oi)].lane = t.value;
    if (t.dataset.of === "wait") st.outcomes[Number(t.dataset.oi)].wait = t.checked;
    if (t.dataset.ff === "kind") {
      const f = fieldAt(t.dataset.fpath);
      if (!f) return;
      f.kind = t.value;
      f.choices ||= [];
      f.items ||= [];
      draw();
      main.querySelector(`[data-ff="${f.kind === "choice" ? "choices" : "kind"}"][data-fpath="${t.dataset.fpath}"]`)?.focus();
    }
    if (t.dataset.of === "lane" || t.dataset.of === "wait") {
      const it = main.querySelector(`[data-stg="${CSS.escape(st.id)}"] .tx span`);
      if (it) it.textContent = outcomesLine(st, ctx.bd);
    }
  };
  main.onclick = async (e) => {
    const t = e.target.closest("button");
    if (!t) return;
    const st = stage();
    if (t.dataset.stg) {
      cur = t.dataset.stg;
      return draw();
    }
    if (t.matches("[data-goto]")) return show(t.dataset.goto);
    if (t.matches("[data-stg-add]")) {
      collect();
      cur = newStage(ctx).id;
      draw();
      return $("#stg-name", main)?.select();
    }
    if (!st) return;
    ctx.touched = true;
    if (t.dataset.ws) {
      st.workspace = t.dataset.ws;
      draw();
      return main.querySelector(`[data-ws="${st.workspace}"]`)?.focus();
    }
    if (t.matches("[data-o-add]")) {
      st.outcomes.push({ name: "", when: "", lane: "", wait: true });
      draw();
      return main.querySelector(`[data-of="name"][data-oi="${st.outcomes.length - 1}"]`)?.focus();
    }
    if (t.dataset.oDel != null) {
      st.outcomes.splice(Number(t.dataset.oDel), 1);
      return draw();
    }
    if (t.matches("[data-e-add]")) {
      const e = { id: `effect-${Date.now().toString(36)}`, when: "", kind: "mrComments", list: "", ask: true, fileField: "", lineField: "", project: "", issueType: "Bug", titleField: "" };
      (st.effects ||= []).push(e);
      draw();
      return main.querySelector(`[data-ef="kind"][data-ei="${st.effects.length - 1}"]`)?.focus();
    }
    if (t.dataset.eDel != null) {
      st.effects.splice(Number(t.dataset.eDel), 1);
      return draw();
    }
    if (t.dataset.fAdd != null) {
      const blank = { name: "", kind: "text", help: "", choices: [], items: [] };
      let path;
      if (t.dataset.fAdd === "") {
        st.fields.push(blank);
        path = String(st.fields.length - 1);
      } else {
        const f = fieldAt(t.dataset.fAdd);
        (f.items ||= []).push(blank);
        path = `${t.dataset.fAdd}.${f.items.length - 1}`;
      }
      draw();
      return main.querySelector(`[data-ff="name"][data-fpath="${path}"]`)?.focus();
    }
    if (t.dataset.fDel != null) {
      const [i, j] = t.dataset.fDel.split(".").map(Number);
      if (j == null || Number.isNaN(j)) st.fields.splice(i, 1);
      else st.fields[i].items.splice(j, 1);
      return draw();
    }
    if (t.matches("[data-stg-del]")) {
      const used = usedIn(st);
      const yes = await confirmDialog({
        title: `Delete the ${st.name} stage?`,
        text: used.length ? `It is a step in ${used.join(", ")}. Those steps go too. Its results on the cards stay.` : "No lane starts it. Its results on the cards stay.",
        ok: "Delete stage",
        danger: true,
      });
      if (!yes) return;
      ctx.bd.stages = ctx.bd.stages.filter((x) => x !== st);
      for (const l of ctx.bd.lanes) l.actions = l.actions.filter((x) => x.action !== `stage:${st.id}`);
      cur = ctx.bd.stages[0]?.id || null;
      ctx.pickers.stage = null;
      ctx.pickers.stageOf = null;
      draw();
    }
  };
}
