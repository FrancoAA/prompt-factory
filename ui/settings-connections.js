"use strict";
// Settings: Jira, Git, GitLab, the agents and their prompts.
// Each page is a function that gets `ctx` from openSettings (settings.js).

/** Settings → Connections → Jira: the connection and the key of local tasks. */
function showJira(ctx) {
  const { cfg, main, show } = ctx;
  cfg.tasks ||= { keyPrefix: "PF", withoutJira: false };
  const local = `<div><h3>Local tasks</h3><p class="d">Tasks that only Prompt Factory has. They work like Jira tickets.</p>
      <div class="field"><label for="s-prefix">Key of new tasks</label><input class="input mono" id="s-prefix" value="${esc(cfg.tasks.keyPrefix || "PF")}" maxlength="10" spellcheck="false" style="max-width:140px">
      <p class="help">New tasks get this key and a number: ${esc((cfg.tasks.keyPrefix || "PF").toUpperCase())}-1, ${esc((cfg.tasks.keyPrefix || "PF").toUpperCase())}-2. Agents use the key in branch names. Letters and digits only.</p></div></div>`;
  if (snap.connected) {
    main.innerHTML = `
    <div><h3>Connection</h3><p class="d">Signed in as <b>${esc(snap.me?.displayName || "?")}</b> on <span class="mono">${esc(cfg.jira.site)}</span> (${snap.cloud ? "Jira Cloud" : "Data Center"}).</p>
      <button class="btn outline sm" id="s-disconnect">Disconnect and change token</button>
      <p class="help">Each board shows the Jira tickets that you add to it with Add from Jira.</p></div>${local}`;
    $("#s-disconnect", main).onclick = async () => {
      if (!(await confirmDialog({ title: "Disconnect from Jira?", text: "The saved token is deleted. Runs and local tasks stay.", ok: "Disconnect", danger: true }))) return;
      closeSettings(true);
      connectFilled = false;
      applySnapshot(await invoke("disconnect_jira"));
    };
  } else {
    main.innerHTML = `
    <div><h3>Connection</h3><p class="d">Jira is not connected. The board shows your local tasks.</p></div>
    <div class="field"><label for="s-site">Jira site</label><input class="input" id="s-site" placeholder="https://your-team.atlassian.net" value="${esc(cfg.jira.site || "")}" spellcheck="false"></div>
    <div class="field"><label for="s-email">Atlassian email <span class="hint">Jira Cloud only. Leave empty for a Data Center personal token.</span></label><input class="input" id="s-email" placeholder="you@company.com" value="${esc(cfg.jira.email || "")}" spellcheck="false"></div>
    <div class="field"><label for="s-token">API token</label><input class="input" id="s-token" type="password" placeholder="Paste the token" spellcheck="false"></div>
    <div id="s-jerr" class="alert error hidden" role="alert"></div>
    <div><button class="btn primary sm" id="s-connect">Connect</button></div>${local}`;
    $("#s-connect", main).onclick = (e) =>
      busy(e.currentTarget, "Connecting…", $("#s-jerr", main), async () => {
        const s2 = await invoke("connect_jira", { site: $("#s-site", main).value, email: $("#s-email", main).value, token: $("#s-token", main).value });
        applySnapshot(s2);
        toast(`Connected as ${s2.me?.displayName || "you"}`, `${s2.tickets.filter((t) => !t.local).length} Jira tickets on the board.`, "good");
        cfg.jira = structuredClone(s2.config.jira);
        show("jira");
      });
  }
  $("#s-prefix", main).addEventListener("input", (e) => (cfg.tasks.keyPrefix = e.target.value.replace(/[^A-Za-z0-9]/g, "")));
}

/** Settings → Connections → Git: the branch prefix and the attribution switch. */
function showGit(ctx) {
  const { cfg, main } = ctx;
  cfg.git ||= { branchPrefix: "factory/", attribution: false };
  const t = snap.tickets?.[0] || { key: "PAY-12", summary: "Fix refund retries" };
  main.innerHTML = `
    <div><h3>Branch names</h3>
      <div class="field"><label for="s-prefix">Branch prefix</label><input class="input mono" id="s-prefix" value="${esc(cfg.git.branchPrefix)}" placeholder="No prefix" spellcheck="false" autocomplete="off">
        <p class="help">Next branch: <code id="s-prefix-ex"></code>. Leave it empty for no prefix. A prefix that ends in a letter or a digit gets a <code>/</code>. Branches that exist keep their names.</p></div></div>
    <div><h3>Attribution</h3><p class="d">Credit lines that say Prompt Factory or an agent made the work.</p>
      <label class="check"><input type="checkbox" id="s-attr" ${cfg.git.attribution ? "checked" : ""}><span>Add attribution</span></label>
      <p class="help after-check">Off: no credit lines in Jira comments, merge requests or commits (for example <code>Co-Authored-By</code>).</p></div>`;
  const box = $("#s-prefix", main);
  const ex = () => ($("#s-prefix-ex", main).textContent = branchName(box.value, t.key, t.summary));
  box.addEventListener("input", () => {
    cfg.git.branchPrefix = box.value;
    ex();
  });
  $("#s-attr", main).addEventListener("change", (e) => (cfg.git.attribution = e.target.checked));
  ex();
}

function showGitLab(ctx) {
  const { main } = ctx;
  const g = snap.gitlab;
  if (g) {
    main.innerHTML = `<div><h3>GitLab</h3><p class="d">${
      g.user ? `Signed in as <b>${esc(g.user.name || g.user.username)}</b> (@${esc(g.user.username)})` : "Connected"
    } on <span class="mono">${esc(g.url)}</span>.</p>
      ${g.error ? errorHtml(g.error, "GitLab does not answer") : ""}
      <button class="btn outline sm" id="s-gl-off">Disconnect and delete the token</button></div>
      <div><h3>What Prompt Factory does with it</h3><p class="d">The lane step "Open a merge request" opens one when QA passes. Cards show its pipeline and approvals.</p></div>`;
    $("#s-gl-off", main).onclick = async () => {
      if (!(await confirmDialog({ title: "Disconnect GitLab?", text: "Prompt Factory deletes the saved token and stops reading merge requests.", ok: "Disconnect", danger: true }))) return;
      applySnapshot(await invoke("disconnect_gitlab"));
      if (ctx.tab === "gitlab") showGitLab(ctx);
    };
    return;
  }
  main.innerHTML = `<div><h3>GitLab</h3><p class="d">Connect GitLab to open merge requests and see their pipelines.</p>
    <div class="stack">
      <div class="field"><label>GitLab URL</label><input class="input mono" id="s-gl-url" value="${esc(snap.config.gitlab?.url || "https://gitlab.com")}" spellcheck="false" autocomplete="off"></div>
      <div class="field"><label>Access token</label><input class="input mono" id="s-gl-token" type="password" spellcheck="false" autocomplete="off">
        <p class="help">A personal access token with the <code>api</code> scope. Make one in GitLab under Preferences → Access tokens. Prompt Factory keeps it in ${secretHome()}.</p></div>
      <div><button class="btn primary sm" id="s-gl-on">${ic("link")}Connect</button></div>
      <div id="s-gl-err" class="alert error hidden"></div>
    </div></div>`;
  $("#s-gl-on", main).onclick = () =>
    busy($("#s-gl-on", main), "Connecting…", $("#s-gl-err", main), async () => {
      applySnapshot(await invoke("connect_gitlab", { url: $("#s-gl-url", main).value, token: $("#s-gl-token", main).value }));
      toast("GitLab connected");
      if (ctx.tab === "gitlab") showGitLab(ctx);
    });
}

/** Settings → Agents: the default harness of each agent role. */
function showAgents(ctx) {
  const { harnesses, cfg, ROLE_BOX, main } = ctx;
  main.innerHTML = `<div><h3>Implementation agent</h3><p class="d">The default in the start dialog.</p><div id="s-impl"></div></div>
    <div><h3>QA agent</h3><p class="d">Checks the work against the ticket. A different model often finds more.</p><div id="s-qa"></div></div>
    <div><h3>Finding reviewer</h3><p class="d">Checks each QA blocker before it goes back. Blockers the ticket does not need become notes. A small model is enough.</p>
      <div id="s-reviewer"></div><p class="help">Each board turns the reviewer on or off in Settings → Lanes.</p></div>
    <p class="help">Turn harnesses on or off in T3 Code's settings.</p>`;
  for (const [role, box] of Object.entries(ROLE_BOX)) ctx.pickers[role] = harnessPicker($(box, main), harnesses, cfg.agents[role]);
}

/**
 * Settings → Agents → Prompts: the templates of the four agents. The finding
 * reviewer and the stand-in decide for the user, so their rules are here too.
 * An empty value in the config means the default. The fixed workflow rules
 * are not editable; the preview shows them after the template.
 */
async function showPrompts(ctx) {
  const { cfg, main } = ctx;
  const defs = (ui.promptDefaults ||= await loadInto(ctx, invoke("prompt_defaults")));
  if (!defs || ctx.tab !== "prompts") return;
  const keys = [...new Set(snap.tickets.map((t) => t.key))];
  const first = ui.drawerKey && keys.includes(ui.drawerKey) ? ui.drawerKey : keys[0];
  const placeholders = (kind) => defs.placeholders.filter((v) => !v.only.length || v.only.includes(kind));
  const section = (kind, title, text) => {
    const vars = placeholders(kind)
      .map((v) => `<button type="button" class="var-chip" data-var="${v.name}" title="${esc(v.help)}">{{${v.name}}}</button>`)
      .join("");
    return `<div class="tpl" data-kind="${kind}">
      <div class="tpl-h"><h3>${title}</h3><span class="badge tpl-changed hidden">Changed</span><span class="spacer"></span>
        <button type="button" class="btn ghost-muted xs" data-tpl-reset>${ic("rotate")}Reset to default</button></div>
      <p class="d">${text}</p>
      <div class="tpl-vars" role="group" aria-label="Insert a placeholder"><span class="tpl-vars-l">Insert</span>${vars}</div>
      <textarea class="input mono tpl-text" rows="13" spellcheck="false" aria-label="${title} template"></textarea>
      <div class="tpl-warn hidden" role="status"></div>
      <div class="tpl-foot"><span class="help">Prompt Factory adds the ${kind === "implement" ? "branch, commit and report rules" : "report rules"} after the template.</span><span class="spacer"></span>
        <button type="button" class="btn outline xs" data-tpl-preview ${first ? "" : 'disabled title="No tickets to preview with"'}>${ic("eye")}Preview</button></div>
      <div class="tpl-preview hidden" aria-live="polite"></div>
    </div>`;
  };
  main.innerHTML = `
    <div><h3>Prompt templates</h3><p class="d">What the agents get. Placeholders such as <code>{{ticket}}</code> take the ticket's data.</p>
      <div class="field inline"><label for="s-tpl-key">Preview with</label><select class="input" id="s-tpl-key" ${first ? "" : "disabled"}>${
        keys.map((k) => `<option ${k === first ? "selected" : ""}>${esc(k)}</option>`).join("") || "<option>No tickets</option>"
      }</select></div></div>
    ${section("implement", "Implementation agent", "Its first message. You can change it for one ticket in the start dialog.")}
    ${section("qa", "QA agent", "Its message. The preview uses example values.")}
    ${section("review", "Finding reviewer", "It decides which QA findings go back to the developer. Each board turns it on or off in Settings → Lanes.")}
    ${section("standin", "Stand-in", "It answers the agents' questions for you when a board's Autopilot has <b>Stand-in answers</b>. It uses the QA agent's model.")}`;

  const timers = {};
  // What the agent cannot work without: Prompt Factory adds it when the template leaves it out.
  const needs = {
    implement: [],
    qa: [["implementation", "Prompt Factory adds where the change is at the end."], ["previous_findings", "from round 2, Prompt Factory adds the last findings at the end."]],
    review: [["findings", "Prompt Factory adds the findings at the end."], ["previous_findings", "from round 2, Prompt Factory adds the developer's replies at the end."]],
    standin: [["question", "Prompt Factory adds the question at the end."], ["work", "Prompt Factory adds the agent's work at the end."]],
  };
  const warnings = (kind, text) => {
    if (!text.trim()) return ["Empty: Prompt Factory uses the default."];
    const used = [...text.matchAll(/\{\{\s*([^{}]*?)\s*\}\}/g)].map((m) => m[1]);
    const known = new Set(placeholders(kind).map((v) => v.name));
    const unknown = [...new Set(used.filter((n) => !known.has(n)))];
    const out = [];
    if (unknown.length) out.push(`Unknown: ${unknown.map((n) => `{{${n}}}`).join(", ")}. Prompt Factory leaves ${unknown.length === 1 ? "it" : "them"} as text.`);
    if (!used.includes("ticket") && !used.includes("description")) out.push("No {{ticket}} or {{description}}: Prompt Factory adds the ticket at the end.");
    for (const [name, then] of needs[kind]) if (!used.includes(name)) out.push(`No {{${name}}}: ${then}`);
    return out;
  };
  const preview = async (sec) => {
    const kind = sec.dataset.kind;
    const box = $(".tpl-preview", sec);
    const key = $("#s-tpl-key", main).value;
    box.classList.remove("hidden");
    if (!box.innerHTML) box.innerHTML = `<div class="loading sm">${spinner()}Reading ${esc(key)} from Jira…</div>`;
    try {
      const p = await invoke("preview_prompt", { kind, template: cfg.prompts[kind], key });
      if (!box.isConnected) return;
      box.innerHTML = `<div class="pv-label">${ic("eye")}The message for ${esc(key)}</div><pre class="pv-body">${esc(p.body)}</pre>
        <div class="pv-label">${ic("info")}Added after it. The workflow needs it, so you cannot change it.</div><pre class="pv-fixed">${esc(p.fixed)}</pre>`;
    } catch (err) {
      if (box.isConnected) box.innerHTML = errorHtml(err, "No preview");
    }
  };
  const sync = (sec) => {
    const kind = sec.dataset.kind;
    const text = $(".tpl-text", sec).value;
    cfg.prompts[kind] = text.trim() === defs[kind].trim() ? "" : text;
    $(".tpl-changed", sec).classList.toggle("hidden", !cfg.prompts[kind].trim());
    $("[data-tpl-reset]", sec).disabled = !cfg.prompts[kind];
    const w = warnings(kind, text);
    const box = $(".tpl-warn", sec);
    box.classList.toggle("hidden", !w.length);
    box.innerHTML = w.map((x) => `<div>${ic("info")}<span>${esc(x)}</span></div>`).join("");
    // An open preview follows the edits.
    if (!$(".tpl-preview", sec).classList.contains("hidden")) {
      clearTimeout(timers[kind]);
      timers[kind] = setTimeout(() => preview(sec), 450);
    }
  };
  main.querySelectorAll(".tpl").forEach((sec) => {
    const kind = sec.dataset.kind;
    const area = $(".tpl-text", sec);
    area.value = cfg.prompts[kind] || defs[kind];
    area.addEventListener("input", () => sync(sec));
    sec.addEventListener("click", (e) => {
      const v = e.target.closest("[data-var]");
      if (v) typeAt(area, `{{${v.dataset.var}}}`);
      else if (e.target.closest("[data-tpl-reset]")) {
        area.value = defs[kind];
        area.dispatchEvent(new Event("input", { bubbles: true }));
      } else if (e.target.closest("[data-tpl-preview]")) preview(sec);
    });
    sync(sec);
  });
  $("#s-tpl-key", main).addEventListener("change", () =>
    main.querySelectorAll(".tpl").forEach((sec) => {
      if (!$(".tpl-preview", sec).classList.contains("hidden")) preview(sec);
    })
  );
  // From the Autopilot page: the prompt of the agent that decides.
  if (ui.promptAt) $(`.tpl[data-kind="${ui.promptAt}"]`, main)?.scrollIntoView();
  ui.promptAt = null;
}
