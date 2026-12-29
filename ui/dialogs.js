"use strict";
// The dialogs of the board: start threads, write to an agent, the end of a
// ticket, and the default prompt.

/**
 * Opens a dialog. `cls`: its size. `acts`: what the buttons with `data-do` run; "close" is always there.
 * Returns { el, close, run }: `run` waits for a promise, and shows its error in the dialog.
 */
function openDialog(cls, html, acts = {}) {
  $("#layer dialog")?.close();
  const el = document.createElement("dialog");
  el.className = `panel dlg ${cls}`;
  el.innerHTML = html;
  $("#layer").append(el);
  const close = () => el.close();
  el.addEventListener("close", () => el.remove());
  const run = async (work) => {
    const err = $(".derr", el);
    err.hidden = true;
    el.classList.add("busy");
    try {
      await work();
      close();
    } catch (e) {
      err.textContent = String(e);
      err.hidden = false;
    }
    el.classList.remove("busy");
  };
  el.addEventListener("click", (e) => {
    const b = e.target.closest("[data-do]");
    if (b) b.dataset.do === "close" ? close() : acts[b.dataset.do]?.(b);
  });
  // Ctrl+Enter: the main button, also from a text field.
  el.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) $(".btn.pri", el)?.click();
  });
  el.showModal();
  return { el, close, run };
}
const dialogHead = (title, sub = "") => `<div class="dh"><div><h2>${title}</h2>${sub ? `<p>${sub}</p>` : ""}</div><button class="ib" data-do="close" aria-label="Close">${ic("x")}</button></div>`;
const dialogFoot = (note, ok) => `<div class="alert derr" hidden></div><div class="df"><span class="note">${note}</span><button class="btn" data-do="close">Cancel</button>${ok}</div>`;

// ---------------------------------------------------------------- start

const defaultPrompt = () => snap.config.prompt || snap.defaultPrompt;
/** All agents as [value, label], and the parts of a value. */
const agentList = () => agents.flatMap((a) => a.models.map((m) => [`${a.id}|${m.slug}`, `${a.name} · ${m.name.replace(/^Claude /, "")}`]));
const modelOf = (value) => {
  const i = value.indexOf("|");
  const a = agents.find((x) => x.id === value.slice(0, i));
  return { provider: value.slice(0, i), model: value.slice(i + 1), info: a?.models.find((m) => m.slug === value.slice(i + 1)) };
};
const firstAgent = () => {
  const c = snap.config.agent;
  const last = `${c.provider}|${c.model}`;
  if (agentList().some(([v]) => v === last)) return last;
  const a = agents.find((x) => x.defaultModel);
  return a ? `${a.id}|${a.defaultModel}` : "";
};

/** Starts a thread for each ticket. With no tickets: for a written task. */
function startDialog(tickets) {
  tickets = [...tickets];
  const task = !tickets.length;
  const known = new Set(snap.projects.map((p) => p.id));
  const lastProject = (key) => (known.has(snap.config.projects[key]) ? snap.config.projects[key] : "");
  /** The choices: by ticket key ("" is the task) and for all. */
  const proj = Object.fromEntries(task ? [["", lastProject("")]] : tickets.map((t) => [t.key, lastProject(t.project)]));
  const st = { agent: firstAgent(), effort: null, base: null, branches: {}, moves: {}, move: snap.config.moveOnStart, to: {} };
  const projects = [["", "Agent finds it"], ...snap.projects.filter((p) => !p.scratch).map((p) => [p.id, p.title])];
  const jiraProjects = () => [...new Set(tickets.map((t) => t.project))];

  const n = tickets.length;
  const d = openDialog(
    "start",
    `${task ? dialogHead("New thread", "For work that has no Jira ticket.") : dialogHead(n > 1 ? `Start <span id="dn">${n}</span> threads` : "Start a thread", n > 1 ? "Each ticket gets its own thread and its own card." : "The ticket gets a thread in T3 Code and a card in Working.")}
    <div class="db">
      ${task ? `<label class="fld"><span class="lb">What must the agent do?</span><textarea id="dtask" autofocus></textarea></label>` : `<div class="tks" id="dtks"></div>`}
      <div class="two" id="dtwo"></div>
      ${task ? "" : `<div class="fld"><span class="lb">Prompt<em class="chg">Changed for this start</em><span class="grow"></span><button class="lnk chg" data-do="undo">Undo</button><button class="lnk chg" data-do="keep">Save as default</button></span><textarea class="code" id="dprompt" spellcheck="false" aria-label="Prompt"></textarea><span class="hint">Each thread gets the text of its own ticket in place of {{ticket}}.</span></div><div id="dmove"></div>`}
    </div>${dialogFoot('<span id="dnote"></span>', `<button class="btn pri" data-do="go" ${task ? "" : "autofocus"}>${ic("play")}<span id="dgo"></span></button>`)}`,
    {
      drop: (b) => {
        tickets = tickets.filter((t) => t.key !== b.dataset.key);
        delete proj[b.dataset.key];
        $(".btn.pri", d.el).focus();
        draw();
      },
      undo: () => {
        prompt.value = defaultPrompt();
        changed();
      },
      keep: async () => {
        await tell("The prompt was not saved", "save_prompt", { text: prompt.value });
        changed();
      },
      go: () =>
        d.run(async () => {
          const { provider, model, info } = modelOf(st.agent);
          const o = info?.options[0];
          await call("start", {
            tickets: tickets.map((t) => ({ key: t.key, summary: t.summary, url: t.url, issueType: t.issueType, project: proj[t.key] })),
            task: task ? $("#dtask").value : "",
            project: proj[""] ?? "",
            agent: { provider, model, options: o && st.effort ? [{ id: o.id, value: st.effort }] : [] },
            base: oneProject() ? st.base || "" : "",
            prompt: task || !isChanged() ? "" : prompt.value,
            moveTickets: st.move && !task,
            moveTo: task || !st.move ? {} : Object.fromEntries(jiraProjects().map((p) => [p, st.to[p] || ""])),
          });
          tickets.forEach((t) => J.pick.delete(t.key));
          drawJira();
          // The list shows the new status after the tickets moved.
          if (!task && st.move) look(8000);
        }),
    }
  );
  const prompt = $("#dprompt", d.el);
  const isChanged = () => prompt.value.trim() !== defaultPrompt().trim();
  const changed = () => d.el.classList.toggle("changed", isChanged());
  if (prompt) prompt.value = defaultPrompt();

  /** The project, when all starts have the same one. */
  const oneProject = () => {
    const all = new Set(Object.values(proj));
    const id = [...all][0];
    return all.size === 1 && id ? snap.projects.find((p) => p.id === id && p.isGit) : null;
  };

  function draw() {
    if (!d.el.isConnected) return;
    if (!task) {
      const one = tickets.length === 1;
      setHtml(
        $("#dtks", d.el),
        tickets
          .map(
            (t) =>
              `<div class="tkr ${one ? "one" : ""}"><span>${typeIcon(t.issueType)}</span><span class="key">${esc(t.key)}</span><span class="nm" title="${esc(t.summary)}">${esc(t.summary)}</span>${select(`project:${t.key}`, projects, proj[t.key], `Project for ${t.key}`)}${one ? "" : `<button class="ib" data-do="drop" data-key="${esc(t.key)}" title="Remove from this start" aria-label="Remove ${esc(t.key)}">${ic("x")}</button>`}</div>`
          )
          .join("")
      );
      if ($("#dn", d.el)) $("#dn", d.el).textContent = tickets.length;
    }
    const p = oneProject();
    const branches = p && st.branches[p.id];
    if (p && !(p.id in st.branches)) readBranches(p.id);
    const base = branches ? (branches.branches.includes(st.base ?? snap.config.bases[p.id]) ? (st.base ?? snap.config.bases[p.id]) : "") : "";
    st.base = base;
    const m = modelOf(st.agent);
    const o = m.info?.options[0];
    const last = snap.config.agent;
    const effort = o && (o.choices.find((c) => c.id === st.effort) || (last.model === m.model && o.choices.find((c) => c.id === last.options[0]?.value)) || o.choices.find((c) => c.isDefault))?.id;
    st.effort = effort || null;
    const field = (label, html) => `<div class="fld"><span class="lb">${label}</span>${html}</div>`;
    setHtml(
      $("#dtwo", d.el),
      (task ? field("Project", select("project:", projects, proj[""], "Project")) : "") +
        field("Agent", select("agent", agents.length ? agentList() : [["", "Default of T3 Code"]], st.agent, "Agent")) +
        (o ? field(esc(o.label), select("effort", o.choices.map((c) => [c.id, c.label]), effort, o.label)) : "") +
        field("Worktree from", select("base", [["", branches ? `Default branch (${branches.default})` : "Default branch"], ...(branches?.branches || []).filter((b) => b !== branches.default).map((b) => [b, b])], base, "Worktree from", branches ? "" : "disabled"))
    );
    if (!task) drawMove();
    const count = task ? 1 : tickets.length;
    const wait = Math.max(0, count - snap.free);
    $("#dnote", d.el).textContent = !wait ? "" : wait < count ? `${wait} wait${wait === 1 ? "s" : ""} for a free agent.` : `${count > 1 ? "All wait" : "It waits"} for a free agent.`;
    $("#dgo", d.el).textContent = count > 1 ? `Start ${count} threads` : "Start thread";
  }

  /** "Move the tickets in Jira": a status for each Jira project. */
  function drawMove() {
    const list = jiraProjects();
    for (const p of list) if (!(p in st.moves)) readMoves(p);
    const rows = list.map((p) => {
      const m = st.moves[p];
      const name = list.length > 1 ? `<span class="key">${esc(p)}</span>` : "";
      if (!m) return `<div class="mv">${name}${ic("loader", "spin")}Reads Jira</div>`;
      if (m.error) return `<div class="mv">${name}${esc(m.error)}</div>`;
      const all = [...new Set([...(st.to[p] ? [st.to[p]] : []), ...m.to])];
      return `<div class="mv">${name}To ${select(`to:${p}`, [["", "Do not move"], ...all.map((x) => [x, x])], st.to[p], `Status for ${p}`)}</div>`;
    });
    setHtml($("#dmove", d.el), check("move", st.move, tickets.length > 1 ? "Move the tickets in Jira" : "Move the ticket in Jira", "When the thread starts.") + (st.move ? `<div class="mvs">${rows.join("")}</div>` : ""));
  }
  async function readMoves(p) {
    st.moves[p] = null;
    try {
      st.moves[p] = await call("moves", { key: tickets.find((t) => t.project === p).key });
      st.to[p] = st.moves[p].start;
    } catch (e) {
      st.moves[p] = { error: String(e) };
    }
    draw();
  }
  async function readBranches(id) {
    st.branches[id] = null;
    st.branches[id] = await call("branches", { project: id }).catch(() => null);
    draw();
  }

  d.el.addEventListener("input", (e) => e.target === prompt && changed());
  d.el.addEventListener("change", (e) => {
    const f = e.target.dataset.f;
    if (!f) return;
    const v = e.target.value;
    if (f.startsWith("project:")) {
      proj[f.slice(8)] = v;
      st.base = null;
    } else if (f.startsWith("to:")) st.to[f.slice(3)] = v;
    else if (f === "agent") Object.assign(st, { agent: v, effort: null });
    else if (f === "move") st.move = e.target.checked;
    else st[f] = v;
    draw();
    // The same field again: its row can be new.
    if (!e.target.isConnected) $(`[data-f="${CSS.escape(f)}"]`, d.el)?.focus();
  });
  draw();
  $("[autofocus]", d.el).focus();
}

// ---------------------------------------------------------------- message and answer

function messageDialog(c) {
  const asks = c.state === "asks";
  const d = openDialog(
    "small",
    `${dialogHead(asks ? "Answer the agent" : "Message to the agent", esc([c.key, c.title].filter(Boolean).join(" · ")))}
    <div class="db">${asks ? `<div class="quote">${esc(c.question.text)}</div>` : ""}<textarea id="dmsg" aria-label="Text" placeholder="${asks ? "Your answer" : "What must the agent do now?"}"></textarea></div>
    ${dialogFoot(asks ? "" : "The card goes to Working.", `<button class="btn pri" data-do="go">Send</button>`)}`,
    { go: () => d.run(() => call("message", { thread: c.id, text: $("#dmsg").value })) }
  );
  $("#dmsg").focus();
}

// ---------------------------------------------------------------- the end of a ticket

/** The first drop on Done of a Jira project: which status does the ticket get? */
async function doneDialog(c) {
  const p = jiraProject(c.key);
  const d = openDialog(
    "small",
    `${dialogHead(`Settle ${esc(c.key)}`, esc(c.title))}
    <div class="db"><div class="fld"><span class="lb">Move the ticket in Jira to</span><div id="dto"><div class="mv">${ic("loader", "spin")}Reads Jira</div></div></div>${check("remember", true, `Do the same for all ${esc(p)} tickets`, "You can change it in Settings.")}</div>
    ${dialogFoot("The thread settles in T3 Code.", `<button class="btn pri" data-do="go">Settle</button>`)}`,
    {
      go: () => {
        const status = $("[data-f=to]", d.el)?.value ?? "";
        const remember = !!$("[data-f=to]", d.el) && $("[data-f=remember]", d.el).checked;
        d.close();
        finish(c, status, remember);
      },
    }
  );
  $(".btn.pri", d.el).focus();
  let html;
  try {
    const m = await call("moves", { key: c.key });
    html = select("to", [["", `Do not move (${m.status})`], ...m.to.map((x) => [x, x])], m.done, "Status");
  } catch (e) {
    html = `<div class="alert">${esc(e)}</div>`;
  }
  setHtml($("#dto", d.el), html);
}

// ---------------------------------------------------------------- the default prompt

function promptDialog() {
  const d = openDialog(
    "prm",
    `${dialogHead("Default prompt", "Each ticket that you start gets this text. The app adds the branch and commit rules.")}
    <div class="db"><textarea class="code" id="dtext" spellcheck="false" aria-label="Prompt"></textarea>
    <div class="phs">${snap.placeholders.map(([p, help]) => `<button class="ph" data-do="put" data-name="${p}" title="${esc(help)}">{{${p}}}</button>`).join("")}</div></div>
    <div class="alert derr" hidden></div><div class="df"><button class="btn" data-do="orig">Original text</button><span class="grow"></span><button class="btn" data-do="close">Cancel</button><button class="btn pri" data-do="go">Save</button></div>`,
    {
      put: (b) => {
        text.setRangeText(`{{${b.dataset.name}}}`, text.selectionStart, text.selectionEnd, "end");
        text.focus();
      },
      orig: () => (text.value = snap.defaultPrompt),
      go: () => d.run(() => call("save_prompt", { text: text.value })),
    }
  );
  const text = $("#dtext", d.el);
  text.value = defaultPrompt();
  text.setSelectionRange(0, 0);
  text.focus();
}
