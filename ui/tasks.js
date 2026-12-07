// New task dialog: make a local task (only in Prompt Factory) or a Jira issue,
// edit a local task, and make a Jira issue from a local task.
// Loaded after app.js; uses its helpers (invoke, openModal, esc, ic, toast…).

const TASK_TYPES = ["Task", "Bug", "Story"];
const TASK_PRIORITIES = ["Highest", "High", "Medium", "Low", "Lowest"];

/** True for a local task (it lives only in Prompt Factory). */
const isLocal = (t) => !!t?.local;

/**
 * Opens the dialog.
 * - `lane`: the lane of a new task (from a lane menu).
 * - `edit`: the key of a local task to change.
 * - `toJira`: the key of a local task to make in Jira.
 */
async function openTaskDialog({ lane = "", edit = "", toJira = "" } = {}) {
  const src = edit || toJira ? ticket(edit || toJira) : null;
  if ((edit || toJira) && !src) return;
  // Jira only when it is connected, and never when a local task is edited.
  const canJira = !!snap.connected && !edit;
  const st = {
    where: toJira ? "jira" : canJira && store.get("newTask.where") === "jira" ? "jira" : "local",
    projects: null, // [{ key, name }] once loaded
    types: {}, // project key → [{ id, name }]
    screens: {}, // `${project}|${type}` → { onScreen, fields, priorities }
    project: "",
    type: "",
    busy: false,
    error: "",
  };
  const first = lanes()[0]?.id || "";
  const val = {
    summary: src?.summary || "",
    description: src?.description || "",
    issueType: src?.issueType || "Task",
    priority: src?.priority || "Medium",
    labels: (src?.labels || []).join(", "),
    lane: lane && lanes().some((l) => l.id === lane) ? lane : first,
    assign: true,
    start: false,
    fields: {}, // Jira field id → value
  };
  const start = JSON.stringify(val);
  const title = edit ? `Edit ${edit}` : toJira ? `Create ${toJira} in Jira` : "New task";
  const lead = edit
    ? "A local task. Only Prompt Factory has it."
    : toJira
      ? "Jira gets the title, the description and the comments. The agent run, its threads and its branch stay with the task."
      : "Add a task to the board.";
  const modal = openModal(
    `<div class="mh sep"><div><h2>${esc(title)}</h2><p>${esc(lead)}</p></div><button class="btn ghost-muted icon-sm" data-nt="close" aria-label="Close">${ic("x")}</button></div>
    <div class="mb" id="nt-body"></div>
    <div id="nt-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf" id="nt-foot"></div>`,
    { wide: false, guard: () => (JSON.stringify(val) !== start && !st.busy ? "Discard the new task?" : null) }
  );
  const body = $("#nt-body", modal);
  const foot = $("#nt-foot", modal);

  const opt = (v, label, cur) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${esc(label)}</option>`;
  const screen = () => st.screens[`${st.project}|${st.type}`];
  const onScreen = (id) => !screen() || screen().onScreen.includes(id);

  function jiraFieldHtml(f) {
    const cur = val.fields[f.id];
    const id = `nt-f-${f.id}`;
    const label = `<label for="${esc(id)}">${esc(f.name)} <span class="hint">Jira needs it</span></label>`;
    if (f.kind === "unsupported")
      return `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>Jira needs "${esc(f.name)}"</b>Prompt Factory cannot fill this kind of field. Create the task in Prompt Factory only, or make it in Jira.</div></div>`;
    if (f.kind === "select")
      return `<div class="field">${label}<select class="input" id="${esc(id)}" data-jf="${esc(f.id)}"><option value="">Choose…</option>${f.options.map((o) => opt(o.id, o.name, cur || "")).join("")}</select></div>`;
    if (f.kind === "multiselect")
      return `<div class="field"><span class="field-l">${esc(f.name)} <span class="hint">Jira needs it</span></span><div class="nt-checks" role="group" aria-label="${esc(f.name)}">${f.options
        .map((o) => `<label class="check"><input type="checkbox" data-jfm="${esc(f.id)}" value="${esc(o.id)}" ${(cur || []).includes(o.id) ? "checked" : ""}><span>${esc(o.name)}</span></label>`)
        .join("")}</div></div>`;
    if (f.kind === "textarea") return `<div class="field">${label}<textarea class="input" id="${esc(id)}" data-jf="${esc(f.id)}" rows="3">${esc(cur || "")}</textarea></div>`;
    const type = f.kind === "number" ? "number" : f.kind === "date" ? "date" : "text";
    return `<div class="field">${label}<input class="input" type="${type}" id="${esc(id)}" data-jf="${esc(f.id)}" value="${esc(cur || "")}"></div>`;
  }

  function render() {
    const jira = st.where === "jira";
    const seg =
      canJira && !toJira
        ? `<div class="field"><label>Create in</label><div class="seg nt-where" role="radiogroup" aria-label="Create in">${[
            ["local", "Prompt Factory only"],
            ["jira", "Jira"],
          ]
            .map(([v, l]) => `<button type="button" role="radio" data-where="${v}" class="${st.where === v ? "on" : ""}" aria-checked="${st.where === v}">${l}</button>`)
            .join("")}</div>${
            jira ? "" : `<p class="help">A local task works like a Jira ticket: agents, QA and merge requests. You can create it in Jira later.</p>`
          }</div>`
        : "";
    let jiraTop = "";
    let extra = "";
    if (jira) {
      if (!st.projects) jiraTop = `<div class="loading">${spinner()}Reading the Jira projects…</div>`;
      else {
        const types = st.types[st.project];
        jiraTop = `<div class="row2"><div class="field"><label for="nt-project">Jira project</label><select class="input" id="nt-project">${st.projects
          .map((p) => opt(p.key, `${p.key} · ${p.name}`, st.project))
          .join("")}</select></div><div class="field"><label for="nt-type">Issue type</label>${
          types
            ? `<select class="input" id="nt-type">${types.map((t) => opt(t.id, t.name, st.type)).join("")}</select>`
            : `<div class="loading sm">${spinner()}Reading…</div>`
        }</div></div>`;
        const sc = screen();
        if (types && !sc) extra = `<div class="loading">${spinner()}Reading the fields of the create screen…</div>`;
        else if (sc) extra = sc.fields.map(jiraFieldHtml).join("");
      }
    }
    const prios = jira ? screen()?.priorities || [] : TASK_PRIORITIES;
    const showPrio = !jira || (onScreen("priority") && prios.length);
    const showLabels = !jira || onScreen("labels");
    const showDesc = !jira || onScreen("description");
    const row = (a, b) => (a && b ? `<div class="row2">${a}${b}</div>` : a || b || "");
    const typeField = jira
      ? ""
      : `<div class="field"><label for="nt-itype">Type</label><select class="input" id="nt-itype">${TASK_TYPES.map((t) => opt(t, t, val.issueType)).join("")}</select></div>`;
    const prioField = showPrio
      ? `<div class="field"><label for="nt-prio">Priority</label><select class="input" id="nt-prio">${prios.map((p) => opt(p, p, prios.includes(val.priority) ? val.priority : prios.includes("Medium") ? "Medium" : prios[0])).join("")}</select></div>`
      : "";
    const laneField =
      !edit && !toJira
        ? `<div class="field"><label for="nt-lane">Lane</label><select class="input" id="nt-lane">${lanes().map((l) => opt(l.id, l.name, val.lane)).join("")}</select></div>`
        : "";
    const labelField = showLabels
      ? `<div class="field"><label for="nt-labels">Labels</label><input class="input" id="nt-labels" value="${esc(val.labels)}" placeholder="frontend, settings" spellcheck="false"></div>`
      : "";
    const assign = jira ? `<label class="check"><input type="checkbox" id="nt-assign" ${val.assign ? "checked" : ""}><span>Assign it to me, so it shows on my board</span></label>` : "";
    setHtml(
      body,
      `<div class="stack">
        ${seg}${jiraTop}
        <div class="field"><label for="nt-summary">Title</label><input class="input" id="nt-summary" value="${esc(val.summary)}" placeholder="What must change?" autocomplete="off"></div>
        ${
          showDesc
            ? `<div class="field"><label for="nt-desc">Description <span class="hint">${jira ? "Jira gets it as plain text." : "Markdown. The agent reads it as the ticket."}</span></label><textarea class="input" id="nt-desc" rows="7" placeholder="What the agent must know: the problem, where it is, and when the work is done.">${esc(val.description)}</textarea></div>`
            : ""
        }
        ${row(typeField, prioField)}
        ${row(laneField, labelField)}
        ${extra}${assign}
      </div>`
    );
    const blocked = jira && (screen()?.fields || []).some((f) => f.kind === "unsupported");
    const ready = !st.busy && val.summary.trim() && (!jira || (screen() && !blocked));
    const label = edit ? "Save" : toJira ? "Create in Jira" : jira ? "Create in Jira" : "Create task";
    const startBox = !edit && !toJira ? `<label class="check nt-start"><input type="checkbox" id="nt-start" ${val.start ? "checked" : ""}><span>Start an agent after it is made</span></label>` : "";
    setHtml(
      foot,
      `${startBox}<span class="spacer"></span><button class="btn ghost" data-nt="cancel">Cancel</button><button class="btn primary" data-nt="ok" ${ready ? "" : "disabled"}>${
        st.busy ? spinner() : edit ? ic("check") : ic("plus")
      }${label}</button>`
    );
    const err = $("#nt-error", modal);
    err.textContent = st.error;
    err.classList.toggle("hidden", !st.error);
  }

  async function loadProjects() {
    if (st.projects) return;
    try {
      st.projects = await invoke("jira_projects");
    } catch (e) {
      st.projects = [];
      st.error = `Could not read the Jira projects. ${e}`;
    }
    if (!ui.modalOpen) return;
    // Default: the last project, else the project with the most tickets on the board.
    const counts = {};
    for (const t of boardTickets()) if (!t.local) counts[t.projectKey] = (counts[t.projectKey] || 0) + 1;
    const fav = store.get("newTask.project") || Object.entries(counts).sort((a, b) => b[1] - a[1])[0]?.[0];
    st.project = st.projects.find((p) => p.key === fav)?.key || st.projects[0]?.key || "";
    render();
    await loadTypes();
  }
  async function loadTypes() {
    const p = st.project;
    if (!p) return;
    if (!st.types[p]) {
      try {
        st.types[p] = await invoke("jira_issue_types", { project: p });
      } catch (e) {
        st.types[p] = [];
        st.error = `Could not read the issue types of ${p}. ${e}`;
      }
    }
    if (!ui.modalOpen || st.project !== p) return;
    const types = st.types[p];
    const want = toJira ? src.issueType : store.get("newTask.type") || "Task";
    st.type = (types.find((t) => t.name.toLowerCase() === want.toLowerCase()) || types.find((t) => t.name === "Task") || types[0])?.id || "";
    render();
    await loadScreen();
  }
  async function loadScreen() {
    const k = `${st.project}|${st.type}`;
    if (!st.type || st.screens[k]) return render();
    try {
      st.screens[k] = await invoke("jira_create_fields", { project: st.project, issueType: st.type });
    } catch (e) {
      st.screens[k] = { onScreen: [], fields: [], priorities: [] };
      st.error = `Could not read the create screen. ${e}`;
    }
    if (ui.modalOpen) render();
  }

  async function submit() {
    if (st.busy) return;
    st.error = "";
    st.busy = true;
    render();
    const labels = val.labels.split(/[,\s]+/).map((l) => l.trim()).filter(Boolean);
    try {
      let key;
      if (edit) {
        applySnapshot(await invoke("edit_task", { key: edit, fields: { summary: val.summary, description: val.description, issueType: val.issueType, priority: val.priority, labels } }));
        key = edit;
        toast(`${key} saved`, "", "good");
      } else if (st.where === "jira") {
        const issue = {
          project: st.project,
          issueType: st.type,
          summary: val.summary,
          description: val.description,
          priority: val.priority,
          labels,
          assignToMe: val.assign,
          fields: val.fields,
          lane: toJira ? "" : val.lane,
          board: curBoard().id,
        };
        store.set("newTask.project", st.project);
        store.set("newTask.type", st.types[st.project]?.find((t) => t.id === st.type)?.name || "");
        const res = toJira ? await invoke("task_to_jira", { key: toJira, issue }) : await invoke("create_jira_issue", { issue });
        applySnapshot(res.snapshot);
        key = res.key;
        const made = toJira ? `${toJira} is now ${key} in Jira` : `${key} created in Jira`;
        if (res.problem) toast(made, res.problem, "warn");
        else toast(made, "", "good");
      } else {
        const res = await invoke("create_task", { fields: { summary: val.summary, description: val.description, issueType: val.issueType, priority: val.priority, labels, lane: val.lane, board: curBoard().id } });
        applySnapshot(res.snapshot);
        key = res.key;
        toast(`${key} created`, "", "good");
      }
      if (!edit && !toJira) store.set("newTask.where", st.where);
      st.busy = false;
      closeModal(true);
      if (val.start && ticket(key)) return openDispatch(key);
      if (ticket(key)) openDrawer(key);
    } catch (e) {
      st.busy = false;
      st.error = String(e);
      render();
    }
  }

  modal.addEventListener("input", (e) => {
    const t = e.target;
    if (t.id === "nt-summary") val.summary = t.value;
    else if (t.id === "nt-desc") val.description = t.value;
    else if (t.id === "nt-labels") val.labels = t.value;
    else if (t.dataset.jf) val.fields[t.dataset.jf] = t.value;
    else return;
    // Only the button follows the typing; the fields are not drawn again.
    const ok = $('[data-nt="ok"]', modal);
    const jira = st.where === "jira";
    const blocked = jira && (screen()?.fields || []).some((f) => f.kind === "unsupported");
    if (ok) ok.disabled = st.busy || !val.summary.trim() || (jira && (!screen() || blocked));
  });
  modal.addEventListener("change", async (e) => {
    const t = e.target;
    if (t.id === "nt-itype") val.issueType = t.value;
    else if (t.id === "nt-prio") val.priority = t.value;
    else if (t.id === "nt-lane") val.lane = t.value;
    else if (t.id === "nt-assign") val.assign = t.checked;
    else if (t.id === "nt-start") val.start = t.checked;
    else if (t.dataset.jfm) val.fields[t.dataset.jfm] = [...modal.querySelectorAll(`[data-jfm="${CSS.escape(t.dataset.jfm)}"]:checked`)].map((x) => x.value);
    else if (t.id === "nt-project") {
      st.project = t.value;
      st.type = "";
      val.fields = {};
      render();
      await loadTypes();
    } else if (t.id === "nt-type") {
      st.type = t.value;
      val.fields = {};
      render();
      await loadScreen();
    }
  });
  modal.addEventListener("click", async (e) => {
    const b = e.target.closest("[data-nt], [data-where]");
    if (!b) return;
    if (b.dataset.where) {
      if (st.where === b.dataset.where) return;
      st.where = b.dataset.where;
      st.error = "";
      render();
      if (st.where === "jira") await loadProjects();
      return;
    }
    if (b.dataset.nt === "close" || b.dataset.nt === "cancel") return closeModal();
    if (b.dataset.nt === "ok") return submit();
  });
  modal.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      if (!$('[data-nt="ok"]', modal)?.disabled) submit();
    }
  });

  render();
  $("#nt-summary", modal)?.focus();
  if (st.where === "jira") await loadProjects();
}

/** Deletes a local task after a question. */
async function deleteTask(key) {
  const r = run(key);
  const yes = await confirmDialog({
    title: `Delete ${key}?`,
    text: `Prompt Factory deletes the task and its comments${r ? " and stops tracking its agent run. The T3 Code threads and the branch stay" : ""}. You cannot undo this.`,
    ok: "Delete task",
    danger: true,
  });
  if (!yes) return;
  try {
    applySnapshot(await invoke("delete_task", { key }));
    if (ui.drawerKey === key) closeDrawer();
    toast(`${key} deleted`);
  } catch (e) {
    toast(`Could not delete ${key}`, e, "error");
  }
}

// "N" makes a new task, like "/" finds one.
document.addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() !== "n" || e.ctrlKey || e.metaKey || e.altKey || ui.modalOpen) return;
  if (/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "") || document.activeElement?.isContentEditable) return;
  if ($("#board-view").classList.contains("hidden")) return;
  e.preventDefault();
  openTaskDialog();
});
