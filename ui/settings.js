"use strict";
// The Settings pages.

/**
 * Settings: a page that covers the window (#settings-root), with its own address
 * (#settings/<part>). Without `tab` (the Settings button), a phone shows the
 * list of pages first. `lane`: on the Lanes page, the lane to show. `addLane`:
 * add a new lane there.
 */
async function openSettings(tab, { lane: focusLane = null, addLane = false, action: focusAction = null, stage: focusStage = null } = {}) {
  const atMenu = tab === undefined;
  tab ||= "jira";
  if (ui.settingsOpen && !(await closeSettings())) return;
  const harnesses = await loadHarnesses().catch(() => []);
  const cfg = structuredClone(snap.config);
  // The board that the "This board" pages change. It starts as the open board.
  let bd = cfg.boards.find((b) => b.id === curBoard().id) || cfg.boards[0];
  const boardOpts = () => optionsHtml(cfg.boards.map((b) => [b.id, esc(b.name || "Board")]), bd.id);
  let pickers = {};
  // The agent roles on Settings → Agents, and the box of each picker.
  const ROLE_BOX = { implement: "#s-impl", qa: "#s-qa", reviewer: "#s-reviewer" };
  const collect = () => {
    for (const role in ROLE_BOX) if (pickers[role]) cfg.agents[role] = pickers[role].value();
    for (const [id, p] of Object.entries(pickers.actions || {})) {
      const a = cfg.actions.find((x) => x.id === id);
      if (a) a.harness = kept(a.harness, p);
    }
    if (pickers.stage && pickers.stageOf) pickers.stageOf.harness = kept(pickers.stageOf.harness, pickers.stage);
  };
  // An empty harness means "the implementation agent's". The picker shows those
  // values; the harness stays empty until the user changes the picker.
  const pick = (container, h) => {
    const p = harnessPicker(container, harnesses, h?.provider ? h : cfg.agents.implement);
    p.start = JSON.stringify(p.value());
    return p;
  };
  const kept = (h, p) => (h?.provider || JSON.stringify(p.value()) !== p.start ? p.value() : h);
  // Secret header values typed on the Actions page. They go to the keyring on Save.
  const secrets = {};
  // Webhook tests on the Actions page, by action id: the chosen ticket and the last result.
  const whKey = {};
  const whOut = {};
  /** The test row of a webhook: a ticket, Preview (sends nothing) and Send a test. */
  const whTestHtml = (a) => {
    const list = [...new Map((snap.tickets || []).map((t) => [t.key, t])).values()];
    if (!list.length) return `<div class="wh-test"><p class="help">Add a ticket to a board to test the webhook.</p></div>`;
    if (!list.some((t) => t.key === whKey[a.id])) whKey[a.id] = (list.find((t) => t.key === ui.drawerKey) || list.find((t) => snap.runs?.[t.key]) || list[0]).key;
    return `<div class="wh-test">
        <div class="wh-test-h"><label for="wh-key-${esc(a.id)}">Test with</label>
          <select class="input" id="wh-key-${esc(a.id)}" data-wh-key>${optionsHtml(list.map((t) => [t.key, `${esc(t.key)} · ${esc(clip(t.summary, 60))}`]), whKey[a.id])}</select>
          <button type="button" class="btn ghost sm" data-wh="preview">${ic("eye")}Preview</button>
          <button type="button" class="btn sm" data-wh="send">${ic("send")}Send a test</button></div>
        <p class="help">Preview sends nothing. Send a test adds the header <code>X-Prompt-Factory-Test: true</code>.</p>
        <div class="wh-out" data-wh-out aria-live="polite">${whOut[a.id] || ""}</div>
      </div>`;
  };
  /** The result of a webhook test: the answer of a send, what stops it, then the request. */
  const whOutHtml = (r) => {
    const ok = r.status >= 200 && r.status < 300;
    const head = r.status
      ? `<div class="wh-status ${ok ? "ok" : "bad"}">${ic(ok ? "checkCircle" : "alert")}HTTP ${r.status} · ${ok ? "the webhook took the test" : "the webhook refused the test"}</div>`
      : "";
    const err = r.error ? `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>${r.status ? "" : "It cannot send"}</b>${esc(r.error)}</div></div>` : "";
    const headers = r.headers.map(([k, v]) => `${esc(k)}: ${esc(v)}`).join("\n");
    const answer = r.status ? `<div class="wh-l">Answer</div><pre class="wh-pre">${esc(r.response || "(empty)")}</pre>` : "";
    return `${head}${err}<div class="wh-l">POST ${esc(r.url || "(no address)")}</div><pre class="wh-pre">${headers}</pre><div class="wh-l">Body</div><pre class="wh-pre">${esc(r.body)}</pre>${answer}`;
  };
  // The 8 pages of the sidebar. A page with more parts shows them as tabs at its top.
  const PAGES = [
    { id: "boardinfo", label: "Board", icon: "kanban", board: true, parts: [["boardinfo", "General"], ["sources", "Sources"], ["export", "Export"]] },
    { id: "board", label: "Lanes", icon: "columns", board: true, parts: [["board", "Lanes"]] },
    { id: "stages", label: "Stages", icon: "bot", board: true, parts: [["stages", "Stages"]] },
    { id: "autopilot", label: "Autopilot", icon: "pilot", board: true, parts: [["autopilot", "Autopilot"]] },
    { id: "connections", label: "Connections", icon: "link", parts: [["setup", "Setup"], ["jira", "Jira"], ["gitlab", "GitLab"], ["git", "Git"]] },
    { id: "agents", label: "Agents", icon: "bot", parts: [["agents", "Agents"], ["prompts", "Prompts"]] },
    { id: "actions", label: "Actions", icon: "zap", parts: [["actions", "Actions"]] },
    {
      id: "app",
      label: "App",
      icon: "monitor",
      parts: [["appearance", "Appearance"], ...(WEB ? [] : [["web", "Web access"]]), ["about", "About"], ...(DEBUG?.on ? [["debug", "Debug"]] : [])],
    },
  ];
  const pageOf = (part) => PAGES.find((p) => p.parts.some(([id]) => id === part)) || PAGES[0];
  const sideBtn = (p) => `<button type="button" data-tab="${p.id}">${ic(p.icon)}<span>${p.label}</span>${ic("chevronRight", "sp-go")}</button>`;
  const backTo = ui.view === "stats" ? "Stats" : curBoard().name || "the board";
  ui.settingsReturn = document.activeElement;
  ui.settingsOpen = true;
  const root = $("#settings-root");
  root.innerHTML = `<div class="settings-page ${atMenu ? "at-menu" : ""}" role="region" aria-label="Settings">
      <nav class="side" id="s-side" aria-label="Settings pages">
        <button type="button" class="sp-back" id="s-close">${ic("chevronLeft")}<span>Back to <b>${esc(backTo)}</b></span></button>
        <div class="side-h">This board</div>
        <select class="input side-board" id="s-board" aria-label="The board these pages change">${boardOpts()}</select>
        ${PAGES.filter((p) => p.board).map(sideBtn).join("")}
        <div class="side-h">All boards</div>
        ${PAGES.filter((p) => !p.board).map(sideBtn).join("")}
      </nav>
      <div class="sp-main">
        <div class="sp-top"><button type="button" class="btn ghost-muted sm sp-menu" id="s-menu" aria-label="Back to the list of settings pages">${ic("chevronLeft")}Settings</button><div class="sp-crumb" id="s-crumb"></div></div>
        <div class="sp-head"><h1 id="s-title" tabindex="-1"></h1><p class="sp-instant hidden" id="s-instant">Changes on this page apply at once.</p>
          <div class="tabs s-parts hidden" id="s-parts" role="tablist" aria-label="Parts of this page"></div></div>
        <div class="smain" id="s-main"></div>
        <div class="sp-bar hidden" id="s-bar">
          <div id="s-err" class="alert error hidden" role="alert"></div>
          <div class="sp-bar-row" role="status"><span class="sp-dot" aria-hidden="true"></span><span id="s-count"></span><span class="note" id="s-note"></span><span class="spacer"></span><button type="button" class="btn ghost" id="s-cancel">Discard</button><button type="button" class="btn primary" id="s-save">Save</button></div>
        </div>
      </div>
    </div>`;
  const spage = root.firstElementChild;
  // The views under the page take no focus and no clicks.
  for (const v of document.querySelectorAll(".center-view, .shell")) v.setAttribute("inert", "");
  // Each time a part changes: link the labels to their fields, and hide a first
  // heading that says the title or the tab again (it stays for screen readers).
  new MutationObserver(() => {
    linkLabels(spage);
    const page = pageOf(tab);
    const names = [page.label, ...page.parts.filter(([id]) => id === tab).map(([, l]) => l)].map((x) => x.toLowerCase());
    const first = $("#s-main", spage)?.querySelector(":scope > h3:first-child, :scope > :first-child > h3:first-child");
    for (const h of spage.querySelectorAll("h3.sp-dup")) if (h !== first) h.classList.remove("sp-dup");
    first?.classList.toggle("sp-dup", names.includes(first.textContent.trim().toLowerCase()));
  }).observe(spage, { childList: true, subtree: true });

  // The parts of the config that this page saves. The connections and web
  // access have their own commands (save_settings keeps them).
  const OWN = new Set(["jira", "gitlab", "web"]);
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  /** The number of changed settings: each top-level part, each part of a board, each secret. */
  const changeCount = () => {
    const was = snap.config;
    let n = Object.keys(secrets).length;
    for (const k of new Set([...Object.keys(was), ...Object.keys(cfg)])) if (k !== "boards" && !OWN.has(k) && !same(was[k], cfg[k])) n++;
    for (const id of new Set([...was.boards, ...cfg.boards].map((b) => b.id))) {
      const a = was.boards.find((b) => b.id === id);
      const b = cfg.boards.find((x) => x.id === id);
      if (!a || !b) n++;
      else for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) if (!same(a[k], b[k])) n++;
    }
    return n;
  };
  // Only after the user changed a field: the pickers fill in defaults themselves.
  const dirty = () => {
    collect();
    return touched && changeCount() > 0;
  };
  const bar = $("#s-bar", spage);
  const refreshBar = () => {
    if (!ui.settingsOpen || !spage.isConnected) return;
    const n = dirty() ? changeCount() : 0;
    bar.classList.toggle("hidden", !n);
    spage.classList.toggle("has-bar", !!n);
    $("#s-count", spage).textContent = n === 1 ? "1 change not saved" : `${n} changes not saved`;
    if (!n) $("#s-note", spage).textContent = "";
  };
  ui.settingsTick = refreshBar;
  /** Puts the page back to `conf` (after Save, or Discard) and draws the part again. */
  const resetTo = (conf) => {
    const id = bd.id;
    for (const k of Object.keys(cfg)) delete cfg[k];
    Object.assign(cfg, structuredClone(conf));
    bd = cfg.boards.find((b) => b.id === id) || cfg.boards[0];
    for (const k of Object.keys(secrets)) delete secrets[k];
    touched = false;
    pickers = {};
    if (ui.appearanceDraft) {
      ui.appearanceDraft = null;
      applyAppearance();
    }
    $("#s-board", spage).innerHTML = boardOpts();
    $("#s-err", spage).classList.add("hidden");
    const y = main.scrollTop;
    show(tab).then(() => (main.scrollTop = y));
    refreshBar();
  };
  const save = async () => {
    collect();
    applySnapshot(await invoke("save_settings", { config: cfg }));
    for (const [id, value] of Object.entries(secrets)) {
      if (cfg.actions.some((a) => a.id === id)) await invoke("set_action_secret", { id, value });
    }
    resetTo(snap.config);
    toast("Settings saved");
  };
  /** Before Settings closes: Save, Discard, or Stay. True when it can close. */
  ui.settingsLeave = async () => {
    if (!dirty()) return true;
    const n = changeCount();
    const answer = await confirmDialog({
      title: "Save your changes?",
      text: `${n === 1 ? "1 change is" : `${n} changes are`} not saved.`,
      ok: "Save",
      alt: "Discard",
      no: "Stay",
    });
    if (answer === "alt") return true;
    if (answer !== true) return false;
    try {
      await save();
      return true;
    } catch (err) {
      $("#s-err", spage).textContent = `Could not save the settings: ${err}`;
      $("#s-err", spage).classList.remove("hidden");
      return false;
    }
  };
  $("#s-close", spage).onclick = () => closeSettings();
  $("#s-cancel", spage).onclick = () => resetTo(snap.config);
  $("#s-menu", spage).onclick = () => {
    spage.classList.add("at-menu");
    $("#s-side button.on", spage)?.focus();
  };

  let statuses = null;
  // The Jira statuses of each board's projects (Settings → Lanes).
  const statusesOf = {};
  let touched = false;
  const main = $("#s-main", spage);
  for (const ev of ["input", "change"]) main.addEventListener(ev, () => (touched = true));
  /** Waits for what a page needs. On an error the page shows it, and the result is null. */
  const load = async (promise) => {
    try {
      return await promise;
    } catch (err) {
      main.innerHTML = errorHtml(err);
      return null;
    }
  };
  /** Types `text` into the text area at the cursor, as the user would. */
  const typeAt = (area, text) => {
    area.focus();
    area.setRangeText(text, area.selectionStart, area.selectionEnd, "end");
    area.dispatchEvent(new Event("input", { bubbles: true }));
  };
  /** Types the item that the user chose in the menu `sel` into `area`. Then the menu shows its first item again. */
  const typePick = (sel, area) => {
    const v = sel.value;
    sel.value = "";
    if (v && area) typeAt(area, v);
  };

  /**
   * Settings → Agents → Prompts: the templates for the implementation and QA agents.
   * An empty value in the config means the default. The fixed workflow rules
   * are not editable; the preview shows them after the template.
   */
  async function showPrompts() {
    const defs = (ui.promptDefaults ||= await load(invoke("prompt_defaults")));
    if (!defs || tab !== "prompts") return;
    cfg.prompts ||= { implement: "", qa: "" };
    const keys = [...new Set(snap.tickets.map((t) => t.key))];
    const first = ui.drawerKey && keys.includes(ui.drawerKey) ? ui.drawerKey : keys[0];
    const section = (kind, title, text) => {
      const vars = defs.placeholders
        .filter((v) => kind === "qa" || !v.qaOnly)
        .map((v) => `<button type="button" class="var-chip" data-var="${v.name}" title="${esc(v.help)}">{{${v.name}}}</button>`)
        .join("");
      return `<div class="tpl" data-kind="${kind}">
        <div class="tpl-h"><h3>${title}</h3><span class="badge tpl-changed hidden">Changed</span><span class="spacer"></span>
          <button type="button" class="btn ghost-muted xs" data-tpl-reset>${ic("rotate")}Reset to default</button></div>
        <p class="d">${text}</p>
        <div class="tpl-vars" role="group" aria-label="Insert a placeholder"><span class="tpl-vars-l">Insert</span>${vars}</div>
        <textarea class="input mono tpl-text" rows="13" spellcheck="false" aria-label="${title} template"></textarea>
        <div class="tpl-warn hidden" role="status"></div>
        <div class="tpl-foot"><span class="help">Prompt Factory adds the ${kind === "qa" ? "report rules" : "branch, commit and report rules"} after the template.</span><span class="spacer"></span>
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
      ${section("qa", "QA agent", "Its message. The preview uses example values.")}`;

    const timers = {};
    const warnings = (kind, text) => {
      if (!text.trim()) return ["Empty: Prompt Factory uses the default."];
      const used = [...text.matchAll(/\{\{\s*([^{}]*?)\s*\}\}/g)].map((m) => m[1]);
      const known = new Set(defs.placeholders.filter((v) => kind === "qa" || !v.qaOnly).map((v) => v.name));
      const unknown = [...new Set(used.filter((n) => !known.has(n)))];
      const out = [];
      if (unknown.length) out.push(`Unknown: ${unknown.map((n) => `{{${n}}}`).join(", ")}. Prompt Factory leaves ${unknown.length === 1 ? "it" : "them"} as text.`);
      if (!used.includes("ticket") && !used.includes("description")) out.push("No {{ticket}} or {{description}}: Prompt Factory adds the ticket at the end.");
      if (kind === "qa" && !used.includes("implementation")) out.push("No {{implementation}}: Prompt Factory adds where the change is at the end.");
      if (kind === "qa" && !used.includes("previous_findings")) out.push("No {{previous_findings}}: from round 2, Prompt Factory adds the last findings at the end.");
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
  }

  /** A path with a button that copies it and, when `dir` is given, a button that opens the folder `dir`. */
  const pathRow = (label, path, dir) =>
    `<dt>${label}</dt><dd><span class="with-copy"><span class="mono path" dir="rtl" title="${esc(path)}"><bdi>${esc(path)}</bdi></span><button class="btn ghost-muted xs icon-xs" data-copy-path="${esc(path)}" aria-label="Copy the path" title="Copy the path">${ic("copy")}</button>${
      dir == null ? "" : `<button class="btn ghost-muted xs icon-xs" data-open-path="${esc(dir)}" aria-label="Open the folder" title="Open the folder">${ic("folder")}</button>`
    }</span></dd>`;
  /** Connects the buttons of the path rows. `why` gives the text of the warning when a folder does not open. */
  const pathButtons = (why) => {
    main.querySelectorAll("[data-copy-path]").forEach((b) => (b.onclick = () => copyText(b.dataset.copyPath, "Path copied")));
    main.querySelectorAll("[data-open-path]").forEach(
      (b) => (b.onclick = () => invoke("open_path", { path: b.dataset.openPath }).catch((e) => toast("Could not open the folder", why(e), "warn")))
    );
  };

  /** Settings → App → Debug (debug mode only): the files, a report to copy, and the live log. */
  async function showDebug() {
    const info = await invoke("debug_info").catch(() => DEBUG);
    if (tab !== "debug" || !info?.on) return;
    const fileRow = (label, file, dir) => pathRow(label, file, WEB ? null : dir);
    main.innerHTML = `
      <div><h3>Debug mode</h3><p class="d">Prompt Factory started with <code>--debug</code>. The log shows requests, CLI calls, run changes and errors, with no secrets.</p>
        <div class="dbg-acts"><button class="btn outline sm" id="d-report" title="Versions, connections, runs, settings and the last 300 log lines, for a bug report or a chat">${ic("copy")}Copy report</button>${
          WEB ? "" : `<button class="btn outline sm" id="d-inspect" title="The WebKit inspector of this window">${ic("terminal")}Open the inspector</button>`
        }</div></div>
      <div class="dbg-log-wrap">
        <div class="dbg-log-h"><h3>Log</h3><div class="tabs dbg-filter" role="radiogroup" aria-label="Lines to show"><button data-dl="all" class="on" role="radio" aria-checked="true">All</button><button data-dl="error" role="radio" aria-checked="false">Errors <span class="tab-count" id="d-errs">0</span></button></div></div>
        <div class="dbg-log" id="d-log" role="log" tabindex="0" aria-label="Debug log"><p class="dbg-empty">No lines yet.</p></div>
      </div>
      <div class="dbg-files"><h3>Files</h3>
        <dl class="kv about">
          ${fileRow("Log", info.logFile, info.logDir)}
          ${fileRow("Settings", info.configDir, info.configDir)}
          ${fileRow("Data", info.dataDir, info.dataDir)}
        </dl></div>`;
    pathButtons(String);
    $("#d-report", main).onclick = async () => {
      try {
        copyText(await invoke("debug_report"), "Report copied");
      } catch (e) {
        toast("Could not make the report", String(e), "error");
      }
    };
    const insp = $("#d-inspect", main);
    if (insp) insp.onclick = () => invoke("debug_inspector").catch((e) => toast("Could not open the inspector", String(e), "warn"));
    const box = $("#d-log", main);
    const lines = [];
    let after = 0;
    let only = "all";
    const row = (l) =>
      `<div class="dl ${l.level === "error" ? "err" : ""}"><span class="dl-t">${esc(l.time)}</span><span class="dl-a">${esc(l.area)}</span><span class="dl-x">${esc(l.text)}</span></div>`;
    const draw = (fresh) => {
      const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
      const pick = (ls) => ls.filter((l) => only === "all" || l.level === "error");
      if (!fresh) box.innerHTML = pick(lines).map(row).join("") || `<p class="dbg-empty">${only === "all" ? "No lines yet." : "No errors."}</p>`;
      else if (pick(fresh).length) {
        box.querySelector(".dbg-empty")?.remove();
        box.insertAdjacentHTML("beforeend", pick(fresh).map(row).join(""));
        while (box.children.length > 1500) box.firstElementChild.remove();
      }
      $("#d-errs", main).textContent = lines.filter((l) => l.level === "error").length;
      if (atEnd || !fresh) box.scrollTop = box.scrollHeight;
    };
    main.querySelectorAll("[data-dl]").forEach(
      (b) =>
        (b.onclick = () => {
          only = b.dataset.dl;
          main.querySelectorAll("[data-dl]").forEach((x) => {
            x.classList.toggle("on", x === b);
            x.setAttribute("aria-checked", x === b);
          });
          draw(null);
        })
    );
    // Poll while this page shows; stop when the part or Settings closes.
    const poll = async () => {
      if (tab !== "debug" || !box.isConnected) return;
      const fresh = await invoke("debug_tail", { after }).catch(() => []);
      if (fresh.length && box.isConnected) {
        after = fresh[fresh.length - 1].seq;
        lines.push(...fresh);
        if (lines.length > 2000) lines.splice(0, lines.length - 2000);
        draw(fresh);
      }
      setTimeout(poll, 1500);
    };
    poll();
  }

  async function showAbout() {
    const info = await load(invoke("app_info"));
    if (!info || tab !== "about") return;
    const built = info.built ? new Date(info.built * 1000) : null;
    const builtText = built ? built.toLocaleString([], { dateStyle: "medium", timeStyle: "short" }) : "Unknown";
    const commit = info.commit;
    const summary = `Prompt Factory ${info.version} · build ${built ? built.toISOString() : "unknown"} · ${info.profile} · commit ${info.commit || "none"} · Tauri ${info.tauri} · ${info.platform}`;
    main.innerHTML = `
      <div class="about-head"><span class="brand-mark lg" aria-hidden="true"></span><div><h3>Prompt Factory</h3><p class="d">Version ${esc(info.version)} · ${info.profile === "release" ? "Release build" : "Debug build"}</p></div></div>
      <dl class="kv about">
        <dt>Version</dt><dd class="mono">${esc(info.version)}</dd>
        <dt>Built</dt><dd>${esc(builtText)}</dd>
        <dt>Build type</dt><dd>${info.profile === "release" ? "Release" : "Debug"}</dd>
        <dt>Commit</dt>${commit ? `<dd class="mono">${esc(commit)}</dd>` : "<dd>No commit yet</dd>"}
        <dt>Tauri</dt><dd class="mono">${esc(info.tauri)}</dd>
        <dt>Platform</dt><dd class="mono">${esc(info.platform)}</dd>
        ${pathRow("Data", info.dataDir, info.dataDir)}
        ${info.cacheDir ? pathRow("Cache", info.cacheDir, info.cacheDir) : ""}
      </dl>
      <div><button class="btn outline sm" id="s-copy-info">${ic("copy")}Copy build information</button></div>
      <p class="help">Data holds your settings, the agent runs and the harness lists. Cache holds the Jira attachments you opened.</p>`;
    $("#s-copy-info", main).onclick = () => copyText(summary, "Build information copied");
    pathButtons((e) => (WEB ? e : "It does not exist yet."));
  }

  async function show(name) {
    tab = name;
    // Each page sets its own handlers; the last page's must not act on this one.
    main.onclick = main.oninput = main.onchange = main.onkeydown = null;
    const page = pageOf(name);
    spage.querySelectorAll("#s-side button").forEach((b) => {
      b.classList.toggle("on", b.dataset.tab === page.id);
      b.setAttribute("aria-current", b.dataset.tab === page.id ? "page" : "false");
    });
    const parts = $("#s-parts", spage);
    parts.classList.toggle("hidden", page.parts.length < 2);
    $("#s-title", spage).textContent = page.label;
    $("#s-menu", spage).innerHTML = `${ic("chevronLeft")}${esc(page.label)}`;
    $("#s-crumb", spage).innerHTML = `<span>Settings</span>${page.board ? `<span>${esc(bd.name || "Board")}</span>` : ""}<b>${esc(page.label)}</b>`;
    spage.dataset.page = page.id;
    ui.settingsTab = name;
    if (location.hash !== `#settings/${name}`) history.replaceState(history.state, "", `#settings/${name}`);
    parts.innerHTML = page.parts
      .map(([id, label]) => `<button role="tab" data-part="${id}" aria-selected="${id === name}" class="${id === name ? "on" : ""}">${label}</button>`)
      .join("");
    main.scrollTop = 0;
    // Setup, GitLab and Web access act at once (Connect); they have nothing to save.
    $("#s-instant", spage).classList.toggle("hidden", !["setup", "gitlab", "web"].includes(name));
    const pages = {
      setup: () => showSetupPage(main, () => tab === "setup"),
      about: showAbout,
      debug: showDebug,
      prompts: showPrompts,
      appearance: showAppearance,
      jira: showJira,
      agents: showAgents,
      boardinfo: showBoardInfo,
      sources: showSources,
      board: showBoard,
      stages: showStages,
      export: () => {
        collect();
        showExport();
      },
      autopilot: () => {
        collect();
        showAutopilotPage(main, cfg, bd, () => (touched = true));
      },
      actions: showActions,
      git: showGit,
      web: showWeb,
      gitlab: showGitLab,
    };
    await pages[name]?.();
  }

  /** Settings → Connections → Jira: the connection and the key of local tasks. */
  function showJira() {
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

  /** Settings → Agents: the default harness of each agent role. */
  function showAgents() {
    main.innerHTML = `<div><h3>Implementation agent</h3><p class="d">The default in the start dialog.</p><div id="s-impl"></div></div>
      <div><h3>QA agent</h3><p class="d">Checks the work against the ticket. A different model often finds more.</p><div id="s-qa"></div></div>
      <div><h3>Finding reviewer</h3><p class="d">Checks each QA blocker before it goes back. Blockers the ticket does not need become notes. A small model is enough.</p>
        <div id="s-reviewer"></div><p class="help">Each board turns the reviewer on or off in Settings → Lanes.</p></div>
      <p class="help">Turn harnesses on or off in T3 Code's settings.</p>`;
    for (const [role, box] of Object.entries(ROLE_BOX)) pickers[role] = harnessPicker($(box, main), harnesses, cfg.agents[role]);
  }
  /** A new stage on the edited board, with one outcome that waits for the user. */
  function newStage() {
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
    (bd.stages ||= []).push(st);
    touched = true;
    return st;
  }

  /**
   * Settings → Stages: the agent steps of the edited board. A lane step starts
   * a stage; the agent gives back a summary, an outcome and the result fields;
   * the outcome moves the card or makes it wait for the user.
   */
  async function showStages() {
    main.innerHTML = `<div class="loading">${spinner()}Loading…</div>`;
    const got = await load(Promise.all([invoke("action_info"), invoke("list_projects").catch(() => [])]));
    if (!got || tab !== "stages") return;
    const [info, projects] = got;
    bd.stages ||= [];
    const gitProjects = projects.filter((p) => p.isGit);
    let cur = (focusStage && bd.stages.some((x) => x.id === focusStage) ? focusStage : bd.stages[0]?.id) || null;
    focusStage = null;
    const stage = () => bd.stages.find((x) => x.id === cur);
    const usedIn = (st) => bd.lanes.filter((l) => l.actions.some((x) => x.action === `stage:${st.id}`)).map((l) => l.name);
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
          [[TO_NEXT, "Moves to the next lane"], ...bd.lanes.map((l) => [l.id, `Move to ${esc(l.name)}`])],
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
        <div class="field"><label>Outcomes</label><p class="help">The agent chooses one.</p>
          <div class="stg-os">${st.outcomes.map(outcomeRow).join("")}</div>
          <div><button type="button" class="btn ghost xs" data-o-add>${ic("plus")}Add an outcome</button></div></div>
        <div class="field"><label>Result fields</label><p class="help">What the agent gives back. Later stages get them.</p>
          <div class="stg-fs">${st.fields.map((f, i) => fieldRow(f, String(i))).join("")}</div>
          <div><button type="button" class="btn ghost xs" data-f-add="">${ic("plus")}Add a field</button></div></div>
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
        `<button type="button" class="stg-item ${x.id === cur ? "on" : ""}" data-stg="${esc(x.id)}"><span class="num">${i + 1}</span><span class="tx"><b>${esc(x.name)}</b><span>${esc(outcomesLine(x, bd))}</span></span></button>`;
      main.innerHTML = `<div><h3>Stages</h3><p class="d">Agent steps for the lanes of this board. The outcome that the agent chooses moves the card.</p></div>
        <div class="stg">
          <div class="stg-list">${bd.stages.map(item).join("")}
            <button type="button" class="stg-item builtin" data-goto="board"><span class="num">${ic("play")}</span><span class="tx"><b>Implement and QA</b><span>Built in. Add them to a lane on the Lanes page.</span></span></button>
            <button type="button" class="btn ghost sm stg-add" data-stg-add>${ic("plus")}Add a stage</button></div>
          ${st ? editor(st) : `<div class="stg-ed stg-none"><p class="help">No stage yet. A stage can review a merge request, plan tests, or do anything that you can write as a prompt.</p><div><button type="button" class="btn primary sm" data-stg-add>${ic("plus")}Add a stage</button></div></div>`}
        </div>`;
      main.scrollTop = keepY;
      if (actSel) main.querySelector(actSel)?.focus({ preventScroll: true });
      pickers.stage = st ? pick(main.querySelector("[data-stg-harness]"), st.harness) : null;
      pickers.stageOf = st || null;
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
        touched = true;
        return;
      }
      if (t.dataset.ef && (t.tagName === "SELECT" || t.type === "checkbox")) {
        const e = st.effects[Number(t.dataset.ei)];
        e[t.dataset.ef] = t.type === "checkbox" ? t.checked : t.value;
        touched = true;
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
        if (it) it.textContent = outcomesLine(st, bd);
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
        cur = newStage().id;
        draw();
        return $("#stg-name", main)?.select();
      }
      if (!st) return;
      touched = true;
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
        bd.stages = bd.stages.filter((x) => x !== st);
        for (const l of bd.lanes) l.actions = l.actions.filter((x) => x.action !== `stage:${st.id}`);
        cur = bd.stages[0]?.id || null;
        pickers.stage = null;
        pickers.stageOf = null;
        draw();
      }
    };
  }

  /**
   * Settings → Board → Export: the board as a board file. The file has the saved
   * board, so changes on the Settings page must be saved first.
   */
  function showExport() {
    const saved = snap.config.boards.find((b) => b.id === bd.id);
    const changed = !saved || stableJson(saved) !== stableJson(bd);
    const used = [...new Set(bd.lanes.flatMap((l) => l.actions.map((s) => s.action)))].map((id) => cfg.actions?.find((a) => a.id === id)).filter(Boolean);
    const effects = (bd.stages || []).reduce((k, st) => k + (st.effects || []).length, 0);
    main.innerHTML = `<div><h3>Export</h3><p class="d">Save ${esc(bd.name)} as a board file. Someone imports it with <b>New board → From a file</b>, and gets the same flow on their own board.</p></div>
      <div class="exp-box">
        <div class="exp-col"><b>${ic("check")}In the file</b><ul>
          ${(bd.sources || []).length ? `<li>${plural(bd.sources.length, "GitLab source")}</li>` : ""}
          <li>${plural(bd.lanes.length, "lane")} with their steps, and the agent pipeline</li>
          ${(bd.stages || []).length ? `<li>${plural(bd.stages.length, "stage")} with prompts, outcomes and result fields</li>` : ""}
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
   * Settings → Board: the name and the icon of the edited board, and the
   * button that deletes it. Save keeps the changes.
   */
  function showBoardInfo() {
    const n = (snap.tickets || []).filter((t) => t.board === bd.id).length;
    const icons = BOARD_ICONS.map(
      (k) => `<button type="button" class="icon-pick ${bd.icon === k ? "on" : ""}" data-icon-pick="${k}" aria-pressed="${bd.icon === k}" aria-label="${k}" style="--tile:${tileColor(bd.id)}">${ic(k)}</button>`
    ).join("");
    main.innerHTML = `
      <div><h3>Board</h3><p class="d">Each board has its own sources, lanes, stages and Autopilot.</p>
        <div class="field"><label for="s-bname">Name</label><input class="input" id="s-bname" value="${esc(bd.name)}" maxlength="60" style="max-width:320px"></div>
        <div class="field"><label>Icon</label><div class="icon-picks" role="group" aria-label="Icon">${icons}</div></div></div>
      ${
        cfg.boards.length > 1
          ? `<div><h3>Delete the board</h3><p class="d">The board has ${n} card${n === 1 ? "" : "s"} now. Jira does not change. Its local tasks and agent runs go to ${esc(cfg.boards.find((b) => b !== bd)?.name || "")}.</p>
        <button type="button" class="btn danger-outline sm" id="s-bdel">${ic("trash")}Delete ${esc(bd.name)}</button></div>`
          : ""
      }`;
    main.oninput = (e) => {
      if (e.target.id === "s-bname") {
        bd.name = e.target.value;
        const opt = $(`#s-board option[value="${CSS.escape(bd.id)}"]`, spage);
        if (opt) opt.textContent = bd.name.trim() || "Board";
      }
    };
    main.onclick = async (e) => {
      const pick = e.target.closest("[data-icon-pick]");
      if (pick) {
        bd.icon = pick.dataset.iconPick;
        touched = true;
        main.querySelectorAll("[data-icon-pick]").forEach((b) => {
          b.classList.toggle("on", b === pick);
          b.setAttribute("aria-pressed", String(b === pick));
        });
        return;
      }
      if (e.target.closest("#s-bdel")) {
        const yes = await confirmDialog({
          title: `Delete the ${bd.name} board?`,
          text: "Its lanes, pipeline and Autopilot settings go when you save. Jira does not change. Its local tasks and agent runs go to the first board.",
          ok: "Delete board",
          danger: true,
        });
        if (!yes) return;
        cfg.boards = cfg.boards.filter((b) => b !== bd);
        bd = cfg.boards[0];
        touched = true;
        $("#s-board", spage).innerHTML = boardOpts();
        showBoardInfo();
        $("#s-note", spage).textContent = "Save to delete the board.";
      }
    };
  }
  /**
   * Settings → Board → Sources: where the cards of the edited board come from. The
   * Jira tickets that the user adds, and GitLab sources that make a card for
   * each open merge request they find. Local tasks are always there.
   */
  function showSources() {
    bd.sources ||= [];
    const lanes = bd.lanes || [];
    const laneOpts = (v) => optionsHtml(lanes.map((l) => [l.id, esc(l.name)]), v);
    const st = (src) => snap.sources?.[`${bd.id}|${src.id}`];
    const badge = (src) => {
      const x = st(src);
      if (!snap.gitlab) return `<span class="badge outline">GitLab is not connected</span>`;
      if (!x) return `<span class="badge outline">Not read yet</span>`;
      if (x.error) return `<span class="badge outline tone-fail">Failed</span>`;
      return `<span class="badge outline">${x.count} now</span>`;
    };
    const jiraNow = (snap.tickets || []).filter((t) => t.board === bd.id && !t.local).length;
    const mrNow = (snap.tickets || []).filter((t) => t.board === bd.id && isMrCard(t) && !t.source).length;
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
          <label class="field"><span class="field-l">Merged or closed go to</span><select class="input" data-sf="doneLane">${laneOpts(src.doneLane || doneLaneOf(bd))}</select></label>
        </div>
        <label class="check"><input type="checkbox" data-sf="runSteps" ${src.runSteps ? "checked" : ""}><span>Run the steps of that lane when a card arrives<span class="help">For example, a review of each new merge request.</span></span></label>
      </div>`;
    };
    main.innerHTML = `
      <div><h3>Sources</h3><p class="d">Where the cards of this board come from. They load again every minute.</p></div>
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
          bd.jiraMoves || "ask"
        )}</select></label>
        <p class="help">With Autopilot on, the ticket always moves in Jira too.</p></div>`
          : ""
      }
      ${bd.sources.map(gitlabRow).join("")}
      ${
        bd.sources.length && !snap.gitlab
          ? `<p class="help">${ic("info")} Connect GitLab in <a href="#" class="link" data-go-tab="gitlab">Settings → Connections → GitLab</a>. Until then, these sources read nothing.</p>`
          : ""
      }
      <div class="src-row src-add"><div class="src-h">${ic("plus")}<b>Add a source</b></div>
        <div class="src-adds">
          <button type="button" class="btn outline sm" data-src-add="gitlab">${ic("gitMerge")}Automatic merge requests</button>
        </div>
        <p class="help">It adds a card for each merge request that it finds. With "Run the steps", a stage of the lane can review each one.</p></div>`;
    const list = (v) => v.split(/[,\n]/).map((x) => x.trim()).filter(Boolean);
    main.oninput = main.onchange = (e) => {
      if (e.target.id === "s-jmoves") {
        bd.jiraMoves = e.target.value;
        touched = true;
        return;
      }
      const row = e.target.closest("[data-src]");
      const f = e.target.dataset.sf;
      if (!row || !f) return;
      const src = bd.sources[Number(row.dataset.src)];
      if (f === "projects" || f === "labels") src[f] = list(e.target.value);
      else if (f === "drafts" || f === "runSteps") src[f] = e.target.checked;
      else src[f] = e.target.value;
      if (f === "who" && e.type === "change") showSources();
    };
    main.onclick = (e) => {
      const add = e.target.closest("[data-src-add]");
      if (add) {
        touched = true;
        bd.sources.push({ id: `gitlab-${Date.now().toString(36)}`, who: "reviewer", projects: [], labels: [], drafts: false, lane: lanes[0]?.id || "", runSteps: false, doneLane: doneLaneOf(bd) });
        showSources();
        return;
      }
      const del = e.target.closest("[data-src-del]");
      if (del) {
        bd.sources.splice(Number(del.dataset.srcDel), 1);
        touched = true;
        showSources();
        return;
      }
      const go = e.target.closest("[data-go-tab]");
      if (go) {
        e.preventDefault();
        collect();
        pickers = {};
        show(go.dataset.goTab);
      }
    };
  }

  /**
   * Settings → Board: the lanes (Jira statuses, the status a drop sets, a
   * label, the action on enter) and the agent pipeline between them.
   */
  async function showBoard() {
    cfg.actions ||= [];
    if (addLane) {
      addLane = false;
      const id = `lane-${Date.now().toString(36)}`;
      // Before the done lane when it is the last one.
      const at = bd.lanes.length > 1 && bd.lanes[bd.lanes.length - 1].id === doneLaneOf(bd) ? bd.lanes.length - 1 : bd.lanes.length;
      bd.lanes.splice(at, 0, { id, name: "New lane", statuses: [], dropStatus: "", label: "", actions: [] });
      focusLane = id;
      touched = true;
    }
    main.innerHTML = `<div class="loading">${spinner()}Reading statuses from Jira…</div>`;
    let err = "";
    // The user can choose another board while Jira answers: only the page of
    // the board that is still chosen draws.
    const forBoard = bd;
    let read = [];
    try {
      // With no Jira there are no statuses: lanes hold local tasks only.
      statusesOf[forBoard.id] ||= snap.connected ? await invoke("jira_statuses", { board: forBoard.id }) : [];
      read = statusesOf[forBoard.id] || [];
    } catch (e) {
      err = String(e);
    }
    if (tab !== "board" || bd !== forBoard) return;
    statuses = read;
    bd.noLane ||= [];
    for (const l of bd.lanes) l.viewOnly ||= [];
    // Same rule as engine::category_lane: only Jira's category, never the status name.
    const categoryLane = (st) => (st.category === "new" ? bd.lanes[0]?.id || "" : st.category === "done" ? doneLaneOf(bd) : workLaneOf(bd));
    const owner = (name) => bd.lanes.find((l) => l.statuses.includes(name.toLowerCase()));
    const hidden = (name) => bd.noLane.includes(name.toLowerCase());
    const laneOf = (st) => owner(st.name)?.id || (hidden(st.name) ? "" : categoryLane(st));
    const nameOf = (id) => bd.lanes.find((l) => l.id === id)?.name || id;
    const whereNow = (st) => (owner(st.name) ? nameOf(owner(st.name).id) : hidden(st.name) ? "no lane" : "not chosen");
    // The Jira statuses, and the statuses that the lanes name but Jira does not list now.
    const allStatuses = () => {
      const list = [...statuses];
      const have = new Set(list.map((st) => st.name.toLowerCase()));
      for (const k of [...bd.lanes.flatMap((l) => l.statuses), ...bd.noLane]) {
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
      for (const x of bd.lanes) {
        x.statuses = x.statuses.filter((v) => v !== k);
        x.viewOnly = x.viewOnly.filter((v) => v !== k);
        if ((x.dropStatus || "").toLowerCase() === k) x.dropStatus = "";
      }
      bd.noLane = bd.noLane.filter((v) => v !== k);
      if (to === "__none") return bd.noLane.push(k);
      const x = bd.lanes.find((l) => l.id === to);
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
          [...bd.lanes.map((x) => [x.id, esc(x.name)]), ["__none", "No lane (hide)"]],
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
          need ? `<button type="button" class="btn outline sm" id="s-st-propose" title="To do → ${esc(nameOf(bd.lanes[0]?.id))}, Done → ${esc(nameOf(doneLaneOf(bd)))} (shows only), In progress → ${esc(nameOf(workLaneOf(bd)))}">${ic("check")}Use the proposals (${need})</button>` : ""
        }</div>
        <p class="d">Choose the lane of each Jira status.</p>
        <div class="st-table" role="table" aria-label="Jira statuses and their lanes">${list.map(statusRow).join("")}</div></section>`;
    };
    const stepHelp = (s) => {
      if (s.action.startsWith("stage:")) {
        const st = (bd.stages || []).find((x) => `stage:${x.id}` === s.action);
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
    const A = () => bd.automation;
    const placeSel = (f, from, label, places) => {
      const v = A()[f] || "";
      const opts = places
        .map(([p, n]) => {
          const t = p ? laneTarget(bd, p, from) : "";
          const now = p === "" ? "" : t ? ` · ${nameOf(t)}` : " · the card stays";
          return `<option value="${p}" ${v === p ? "selected" : ""}>${n}${esc(now)}</option>`;
        })
        .join("");
      const lanesOpts = optionsHtml(bd.lanes.map((x) => [x.id, esc(x.name)]), v);
      return `<div class="field"><label>${label}</label><select class="input" data-pipe="${f}"><optgroup label="Where the lanes are now">${opts}</optgroup><optgroup label="Always this lane">${lanesOpts}</optgroup></select></div>`;
    };
    const NEXT_P = [TO_NEXT, "The next lane"];
    const STAY_P = ["", "Stay in its lane"];
    const AGENT_P = [TO_AGENT, "Back to the agent"];
    const thenHtml = (l, s) => {
      if (s.action === "startAgent") {
        const t = bd.lanes.find((x) => x.id === laneTarget(bd, A().afterAgent, l.id));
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
        const back = bd.lanes.find((x) => x.id === laneTarget(bd, A().afterFail, l.id));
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
      const stg = s.action.startsWith("stage:") && (bd.stages || []).find((x) => `stage:${x.id}` === s.action);
      if (stg) {
        return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><p class="help" style="margin:0">${esc(outcomesLine(stg, bd))}</p>
          <div><button type="button" class="btn ghost xs" data-step-stage="${esc(stg.id)}">${ic("pencil")}Change the outcomes in Settings → Stages</button></div></div>`;
      }
      return "";
    };
    const stepHtml = (l, s, j) => {
      const info = stepInfo(s.action, cfg.actions, bd);
      const others = bd.lanes.filter((x) => x.id !== l.id && !s.from.includes(x.id));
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
      const stages = optionsHtml((bd.stages || []).filter((st) => !has(`stage:${st.id}`)).map((st) => [`stage:${st.id}`, esc(st.name)]));
      return `<select class="input st-add step-add" data-step-add aria-label="Add a step to ${esc(l.name)}"><option value="">Add a step…</option><optgroup label="Built-in">${builtins}</optgroup>${
        stages ? `<optgroup label="Stages of this board">${stages}</optgroup>` : ""
      }${own ? `<optgroup label="Your actions">${own}</optgroup>` : ""}<option value="__newstage">New stage…</option><option value="__new">New action…</option></select>`;
    };
    const laneHtml = (l, i) => {
      const mine = allStatuses().filter((st) => laneOf(st) === l.id);
      const autoHere = mine.filter((st) => !owner(st.name));
      const free = statuses.filter((st) => !owner(st.name));
      const chips = l.statuses
        .map((k) => {
          const st = statuses.find((x) => x.name.toLowerCase() === k);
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
      return `<section class="lane-ed ${focusLane === l.id ? "focus" : ""}" data-lane="${esc(l.id)}" data-role="${laneRole(l, bd)}" aria-label="${esc(l.name)} lane">
        <div class="lane-ed-h">${ic(laneIcon(l, cfg.actions, bd))}<input class="input lane-name" data-f="name" value="${esc(l.name)}" aria-label="Lane name" spellcheck="false"><span class="spacer"></span>
          <button type="button" class="btn ghost-muted icon-xs" data-mv="-1" ${i === 0 ? "disabled" : ""} aria-label="Move ${esc(l.name)} up" title="Move up">${ic("chevronUp")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-mv="1" ${i === bd.lanes.length - 1 ? "disabled" : ""} aria-label="Move ${esc(l.name)} down" title="Move down">${ic("chevronDown")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-lane-del ${bd.lanes.length < 2 ? 'disabled title="A board keeps at least one lane"' : 'title="Delete lane"'} aria-label="Delete ${esc(l.name)}">${ic("trash")}</button></div>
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
      const tag = (l) => [laneHas(l, "startAgent") ? "agent" : "", laneHas(l, "startQa") ? "QA agent" : "", ...(l.actions || []).filter((x) => x.action.startsWith("stage:")).map((x) => stepInfo(x.action, cfg.actions, bd).name)].filter(Boolean);
      const chips = bd.lanes
        .map((l) => {
          const t = tag(l);
          return `<span class="chip ${laneHas(l, "startQa") ? "qa" : t.length ? "ag" : ""}">${esc(l.name)}${t.length ? `<small> · ${esc(t.join(", "))}</small>` : ""}</span>`;
        })
        .join(`<span class="arr">→</span>`);
      const qa = bd.lanes.find((l) => laneHas(l, "startQa"));
      const back = qa && bd.lanes.find((x) => x.id === laneTarget(bd, A().afterFail, qa.id));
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
        <div class="lanes-ed">${bd.lanes.map(laneHtml).join("")}</div>
        <div><button type="button" class="btn outline sm" id="s-lane-add">${ic("plus")}Add lane</button></div>`;
      main.scrollTop = keepY;
      if (actSel && main.contains(act) === false) {
        const scope = actLane ? main.querySelector(`[data-lane="${CSS.escape(actLane)}"]`) : main;
        scope?.querySelector(actSel)?.focus({ preventScroll: true });
      }
    };
    draw();
    if (focusLane) {
      const el = main.querySelector(`[data-lane="${CSS.escape(focusLane)}"]`);
      el?.scrollIntoView({ block: "center" });
      const name = el?.querySelector(".lane-name");
      name?.focus();
      if (bd.lanes.find((l) => l.id === focusLane)?.name === "New lane") name?.select();
      focusLane = null;
    }
    const laneAt = (el) => bd.lanes.find((l) => l.id === el.closest("[data-lane]")?.dataset.lane);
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
        touched = true;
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
          const st = newStage();
          l.actions.push({ action: `stage:${st.id}`, from: [], comment: "" });
          focusStage = st.id;
          return show("stages");
        }
        if (t.value === "__new") {
          const a = newAction();
          l.actions.push({ action: a.id, from: [], comment: "" });
          focusAction = a.id;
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
        touched = true;
        draw();
        return main.querySelector(".st-map h3")?.scrollIntoView({ block: "nearest" });
      }
      if (e.target.closest("#s-lane-add")) {
        addLane = true;
        touched = true;
        return showBoard();
      }
      const b = e.target.closest("button");
      const l = b && laneAt(b);
      if (!l) return;
      const i = bd.lanes.indexOf(l);
      touched = true;
      const li = b.closest("[data-step]");
      const j = li ? Number(li.dataset.step) : -1;
      if (b.dataset.stepEdit) {
        focusAction = b.dataset.stepEdit;
        return show("actions");
      } else if (b.dataset.stepStage) {
        focusStage = b.dataset.stepStage;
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
        if (j < 0 || j >= bd.lanes.length) return;
        [bd.lanes[i], bd.lanes[j]] = [bd.lanes[j], bd.lanes[i]];
        draw();
        main.querySelector(`[data-lane="${CSS.escape(l.id)}"] [data-mv="${b.dataset.mv}"]:not(:disabled)`)?.focus();
      } else if (b.matches("[data-lane-del]")) {
        if (bd.lanes.length < 2) return;
        if (!(await confirmDialog({ title: `Delete the ${l.name} lane?`, text: `${LANE_DEL_TEXT} This happens when you save.`, ok: "Delete lane", danger: true }))) return;
        bd.lanes.splice(i, 1);
        for (const f of ["afterAgent", "afterPass", "afterFail"]) if (A()[f] === l.id) A()[f] = "";
        for (const x of bd.lanes) for (const st of x.actions) st.from = st.from.filter((f) => f !== l.id);
        draw();
      }
    };
  }

  function newAction() {
    const a = {
      id: `act-${Date.now().toString(36)}`,
      name: "New action",
      kind: "agent",
      harness: structuredClone(cfg.agents.implement),
      prompt: "",
      postComment: false,
      readiness: false,
      newThread: false,
      command: "",
      folder: "",
      timeoutMinutes: 10,
      url: "",
      body: "",
      secretHeader: "",
    };
    cfg.actions.push(a);
    touched = true;
    return a;
  }

  /**
   * Settings → Actions: the user's own actions. A lane runs them when a card
   * enters (Settings → Board); the ticket panel's ⋯ menu runs them by hand.
   */
  async function showActions() {
    const info = await load(invoke("action_info"));
    if (!info || tab !== "actions") return;
    cfg.actions ||= [];
    // The lanes that run the action, on all boards. With more than one board, the name says the board.
    const usedIn = (a) =>
      cfg.boards.flatMap((b) =>
        b.lanes.filter((l) => l.actions.some((st) => st.action === a.id)).map((l) => ({ name: cfg.boards.length > 1 ? `${b.name} · ${l.name}` : l.name }))
      );
    // One "Insert" menu per editor: 20 chips would bury the fields.
    const TICKET_VARS = new Set(["ticket", "key", "summary", "url", "type", "priority", "project", "labels", "components", "description", "comments"]);
    const insertMenu = (kind, label) => {
      // The placeholders of the ticket (`ticket` true) or the others.
      const vars = (ticket) => optionsHtml(info.placeholders.filter((v) => TICKET_VARS.has(v.name) === ticket).map((v) => [`{{${v.name}}}`, esc(`{{${v.name}}} · ${v.help}`)]));
      const items =
        kind === "shell"
          ? optionsHtml(info.shellVars.map((v) => [`$${v}`, esc(`$${v}`)]))
          : `<optgroup label="Ticket">${vars(true)}</optgroup><optgroup label="Move and agent">${vars(false)}</optgroup>`;
      return `<select class="input st-add ins-sel" data-ins-sel aria-label="Insert a ${kind === "shell" ? "variable" : "placeholder"}"><option value="">${label}</option>${items}</select>`;
    };
    const labelRow = (text, kind, menuLabel) => `<div class="field-h"><label>${text}</label>${insertMenu(kind, menuLabel)}</div>`;
    const actHtml = (a) => {
      const used = usedIn(a);
      const seg = `<div class="seg kind-seg" role="group" aria-label="Kind">${Object.entries(KINDS)
        .map(([k, x]) => `<button type="button" data-kind="${k}" class="${a.kind === k ? "on" : ""}" aria-pressed="${a.kind === k}">${ic(x.icon)}${x.name}</button>`)
        .join("")}</div>`;
      let body = "";
      if (a.kind === "agent") {
        body = `<div data-harness></div>
          <div class="field">${labelRow("Prompt", "agent", "Insert a placeholder…")}<textarea class="input mono" data-af="prompt" rows="7" spellcheck="false" placeholder="For example: Write release notes for {{key}} from the changes on {{branch}}. Keep them short.">${esc(a.prompt)}</textarea></div>
          <label class="check"><input type="checkbox" data-af="postComment" ${a.postComment ? "checked" : ""}><span>Add the agent's summary to the Jira ticket as a comment</span></label>
          <label class="check"><input type="checkbox" data-af="readiness" ${a.readiness ? "checked" : ""}><span>Readiness check: is the ticket ready to implement?</span></label>
          <p class="help check-help">The card shows "Ready to implement", "Needs information" or "Already done in the code".</p>
          <label class="check"><input type="checkbox" data-af="newThread" ${a.newThread ? "checked" : ""}><span>Start a new thread each run</span></label>
          <p class="help check-help">Off: a new run goes to the thread of the last run, so the agent knows its earlier work.</p>`;
      } else if (a.kind === "shell") {
        body = `<div class="field">${labelRow("Command", "shell", "Insert a variable…")}<textarea class="input mono" data-af="command" rows="3" spellcheck="false" placeholder="For example: notify-send &quot;$HANDOFF_KEY entered $HANDOFF_LANE&quot;">${esc(a.command)}</textarea>
            <p class="help">Runs with <code>sh</code> on this machine. Ticket values are in environment variables. Exit code 0 means done.</p></div>
          <div class="row2"><div class="field"><label>Folder <span class="hint">optional</span></label><input class="input mono" data-af="folder" value="${esc(a.folder)}" placeholder="The agent's worktree, else your home folder" spellcheck="false" autocomplete="off"></div>
            <div class="field"><label>Time limit (minutes)</label><input type="number" class="input rounds" data-af="timeoutMinutes" min="1" max="240" value="${a.timeoutMinutes || 10}"></div></div>`;
      } else {
        const saved = info.secrets.includes(a.id);
        const typed = secrets[a.id];
        body = `<div class="field"><label>Address</label><input class="input mono" data-af="url" value="${esc(a.url)}" placeholder="https://hooks.example.com/prompt-factory" spellcheck="false" autocomplete="off"></div>
          <div class="field">${labelRow('Body <span class="hint">optional JSON</span>', "webhook", "Insert a placeholder…")}<textarea class="input mono" data-af="body" rows="5" spellcheck="false" placeholder='Empty: the default JSON. For example: {"text": "{{key}} entered {{lane}}"}'>${esc(a.body)}</textarea>
            <p class="help">Sent as a POST. Any answer other than 2xx means failed.</p></div>
          <div class="row2"><div class="field"><label>Secret header <span class="hint">optional</span></label><input class="input mono" data-af="secretHeader" value="${esc(a.secretHeader)}" placeholder="Authorization" spellcheck="false" autocomplete="off"></div>
            <div class="field"><label>Header value</label><input class="input mono" type="password" data-secret value="${esc(typed ?? "")}" placeholder="${
              typed === "" ? "Deleted on Save" : saved ? "Saved in the keyring. Type to change." : "Not saved"
            }" ${a.secretHeader ? "" : "disabled"} spellcheck="false" autocomplete="off"></div></div>
          ${whTestHtml(a)}`;
      }
      return `<section class="lane-ed act-ed ${focusAction === a.id ? "focus" : ""}" data-act-id="${esc(a.id)}" aria-label="${esc(a.name)} action">
        <div class="lane-ed-h">${ic(KINDS[a.kind]?.icon || "zap")}<input class="input lane-name" data-af="name" value="${esc(a.name)}" aria-label="Action name" spellcheck="false">
          <span class="spacer"></span><span class="hint used">${used.length ? `Runs in ${used.map((l) => esc(l.name)).join(", ")}` : "In no lane yet"}</span>
          <button type="button" class="btn ghost-muted icon-xs" data-act-del aria-label="Delete ${esc(a.name)}" title="Delete action">${ic("trash")}</button></div>
        ${seg}${body}
      </section>`;
    };
    const draw = () => {
      collect();
      pickers.actions = {};
      const keepY = main.scrollTop;
      main.innerHTML = `<div><h3>Actions</h3><p class="d">Your own lane steps: an agent with your prompt, a shell command, or a webhook.</p></div>
        ${
          cfg.actions.length
            ? `<div class="lanes-ed">${cfg.actions.map(actHtml).join("")}</div>`
            : `<div class="acts-empty">${ic("zap")}<b>No actions yet</b><span>For example: release notes, a preview deploy, or a Slack message.</span></div>`
        }
        <div><button type="button" class="btn outline sm" id="s-act-add">${ic("plus")}Add action</button></div>`;
      main.scrollTop = keepY;
      for (const a of cfg.actions.filter((x) => x.kind === "agent")) {
        const box = main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-harness]`);
        pickers.actions[a.id] = pick(box, a.harness);
      }
    };
    draw();
    if (focusAction) {
      const el = main.querySelector(`[data-act-id="${CSS.escape(focusAction)}"]`);
      el?.scrollIntoView({ block: "nearest" });
      const name = el?.querySelector('[data-af="name"]');
      name?.focus();
      if (cfg.actions.find((x) => x.id === focusAction)?.name === "New action") name?.select();
      focusAction = null;
    }
    const actAt = (el) => cfg.actions.find((x) => x.id === el.closest("[data-act-id]")?.dataset.actId);
    const field = (a, f) => main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-af="${f}"]`);
    main.oninput = (e) => {
      const t = e.target;
      const a = actAt(t);
      if (!a) return;
      if (t.matches("[data-secret]")) {
        secrets[a.id] = t.value;
        return;
      }
      const f = t.dataset.af;
      if (!f) return;
      if (f === "postComment" || f === "readiness" || f === "newThread") a[f] = t.checked;
      else if (f === "timeoutMinutes") a.timeoutMinutes = Math.max(1, Math.min(240, parseInt(t.value, 10) || 10));
      else a[f] = t.value;
      if (f === "secretHeader") {
        const v = main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-secret]`);
        if (v) v.disabled = !t.value.trim();
      }
    };
    main.onchange = (e) => {
      const t = e.target;
      if (t.matches("[data-wh-key]")) {
        const a = actAt(t);
        if (a) whKey[a.id] = t.value;
        return;
      }
      if (t.matches("[data-ins-sel]")) {
        const a = actAt(t);
        return typePick(t, a && field(a, a.kind === "agent" ? "prompt" : a.kind === "shell" ? "command" : "body"));
      }
      main.oninput(e);
    };
    main.onclick = async (e) => {
      if (e.target.closest("#s-act-add")) {
        focusAction = newAction().id;
        return showActions();
      }
      const b = e.target.closest("button");
      const a = b && actAt(b);
      if (!a) return;
      if (b.dataset.wh) {
        if (b.disabled) return;
        collect();
        const label = b.innerHTML;
        b.disabled = true;
        b.innerHTML = `${spinner()}${esc(b.textContent.trim())}`;
        try {
          const r = await invoke("test_webhook", { action: a, key: whKey[a.id], send: b.dataset.wh === "send", secret: secrets[a.id] || null });
          whOut[a.id] = whOutHtml(r);
        } catch (err) {
          whOut[a.id] = errorHtml(err, "The test did not run");
        } finally {
          b.disabled = false;
          b.innerHTML = label;
        }
        const out = main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-wh-out]`);
        if (out) out.innerHTML = whOut[a.id];
        return;
      }
      if (b.dataset.kind && b.dataset.kind !== a.kind) {
        a.kind = b.dataset.kind;
        touched = true;
        draw();
        main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-kind="${a.kind}"]`)?.focus();
      } else if (b.matches("[data-act-del]")) {
        const used = usedIn(a);
        const yes = await confirmDialog({
          title: `Delete the ${a.name} action?`,
          text: used.length ? `It is a step in ${used.map((l) => l.name).join(", ")}. Those steps go too.` : "No lane uses it.",
          ok: "Delete action",
          danger: true,
        });
        if (!yes) return;
        collect();
        cfg.actions = cfg.actions.filter((x) => x !== a);
        for (const b of cfg.boards) for (const l of b.lanes) l.actions = l.actions.filter((st) => st.action !== a.id);
        delete secrets[a.id];
        touched = true;
        draw();
      }
    };
  }

  /** Settings → App → Web access: serve the board to browsers, and MCP to bots. Applies at once. Not shown in a browser. */
  async function showWeb() {
    let st = await invoke("web_status");
    const ADDR = { "127.0.0.1": "This computer only", "0.0.0.0": "All networks of this computer" };
    const render = (err = "") => {
      if (tab !== "web") return;
      const addrOpts = { ...ADDR, ...(ADDR[st.address] ? {} : { [st.address]: st.address }) };
      const link = (u) => `${u}?token=${st.token}`;
      const mcpConfig = (u) =>
        JSON.stringify({ mcpServers: { "prompt-factory": { type: "http", url: `${u}mcp`, headers: { Authorization: `Bearer ${st.mcpToken}` } } } }, null, 2);
      // The default board and lane of bots: the saved ones, else the first.
      const mb = boardById(st.mcpBoard) || boards()[0];
      const ml = mb?.lanes.find((l) => l.id === st.mcpLane) || mb?.lanes[0];
      const calls = st.mcpCalls || {};
      const n = calls.bots?.length || 0;
      const callText = calls.last
        ? `${n === 1 ? "1 bot" : `${n} bots`} called in the last 24 hours. Last call ${ago(calls.last)} ago, by ${esc(calls.lastBot)}.`
        : "No bot has called since Prompt Factory started.";
      let state = "";
      if (st.running && st.enabled) {
        state += `<div><h3>Open it in a browser</h3><p class="d">${st.clients === 1 ? "1 browser page is open." : `${st.clients} browser pages are open.`} The access link signs the browser in once; then the plain address works.</p>
          <ul class="web-urls">${st.urls
            .map(
              (u) => `<li><span class="mono">${esc(u)}</span><button class="btn outline sm" data-web-copy="${esc(link(u))}">${ic("copy")}Copy access link</button></li>`
            )
            .join("")}</ul>
          <div class="gap-top"><button class="btn outline sm" id="w-token">${ic("rotate")}New token</button></div>
          <p class="help gap-top-sm">A new token signs out all browsers. Use it when a link went to the wrong person.</p></div>`;
      }
      if (st.running && st.mcp) {
        state += `<div class="mcp-box"><h3>${ic("bot")}MCP</h3><p class="d">A bot or AI agent adds tasks to your boards and follows them. It cannot change your settings.</p>
          <ul class="web-urls">${st.urls
            .map(
              (u) => `<li><span class="mono">${esc(u)}mcp</span><button class="btn outline sm" data-mcp-copy="${esc(mcpConfig(u))}">${ic("copy")}Copy MCP config</button></li>`
            )
            .join("")}</ul>
          <div class="row2 gap-top">
            <div class="field"><label for="w-mb">New tasks go to</label><select class="input" id="w-mb">${optionsHtml(
              boards().map((b) => [b.id, esc(b.name)]),
              mb?.id || ""
            )}</select></div>
            <div class="field"><label for="w-ml">Lane</label><select class="input" id="w-ml">${optionsHtml(
              (mb?.lanes || []).map((l) => [l.id, esc(l.name)]),
              ml?.id || ""
            )}</select></div>
          </div>
          <p class="help gap-top-sm">When the bot names no board or lane. A task in Autopilot's lane starts an agent.</p>
          <p class="help gap-top">${callText}</p>
          <div class="gap-top"><button class="btn outline sm" id="w-mcp-token">${ic("rotate")}New MCP token</button></div>
          <p class="help gap-top-sm">A new token stops all bots until you give them the new config.</p></div>`;
      }
      if (st.error && (st.enabled || st.mcp)) state = errorHtml(st.error, "The web server did not start");
      main.innerHTML = `
        <div><h3>Web access</h3><p class="d">Open the board in a browser on another computer or a phone, or let bots add tasks. This window must stay open.</p>
          <div class="alert warning">${ic("alert")}<div class="alert-body"><b>The access link gives full control</b>A person with the link can do all that you can do here. The connection is plain HTTP: use it only on a network that you trust, or through a VPN.</div></div></div>
        <div class="stack">
          <label class="check"><input type="checkbox" id="w-on" ${st.enabled ? "checked" : ""}><span>Serve the board to browsers</span></label>
          <label class="check"><input type="checkbox" id="w-mcp" ${st.mcp ? "checked" : ""}><span>Accept MCP connections from bots and agents</span></label>
          <div class="row2">
            <div class="field"><label for="w-addr">Who can connect</label><select class="input" id="w-addr">${optionsHtml(
              Object.entries(addrOpts).map(([v, l]) => [v, esc(l)]),
              st.address
            )}</select></div>
            <div class="field"><label for="w-port">Port</label><input class="input mono" id="w-port" type="number" min="1024" max="65535" value="${st.port}"></div>
          </div>
          ${err ? errorHtml(err, "Could not change web access") : ""}
        </div>
        ${state}`;
      const apply = async (e) => {
        const port = Number($("#w-port", main).value);
        const boardSel = $("#w-mb", main);
        // A new default board: its first lane.
        const mcpBoard = boardSel ? boardSel.value : st.mcpBoard;
        const mcpLane = e?.target === boardSel ? "" : $("#w-ml", main)?.value ?? st.mcpLane;
        try {
          st = await invoke("set_web", { enabled: $("#w-on", main).checked, address: $("#w-addr", main).value, port, mcp: $("#w-mcp", main).checked, mcpBoard, mcpLane });
          render();
        } catch (e) {
          render(String(e));
        }
      };
      for (const id of ["#w-on", "#w-mcp", "#w-addr", "#w-port", "#w-mb", "#w-ml"]) $(id, main)?.addEventListener("change", apply);
      main.querySelectorAll("[data-web-copy]").forEach((b) => (b.onclick = () => copyText(b.dataset.webCopy, "Access link copied")));
      main.querySelectorAll("[data-mcp-copy]").forEach((b) => (b.onclick = () => copyText(b.dataset.mcpCopy, "MCP config copied")));
      const tk = $("#w-token", main);
      if (tk)
        tk.onclick = async () => {
          if (!(await confirmDialog({ title: "Make a new token?", text: "All browsers must sign in again with the new access link.", ok: "New token", danger: true }))) return;
          st = await invoke("new_web_token");
          render();
          toast("New token made", "Copy the new access link for each browser.", "good");
        };
      const mt = $("#w-mcp-token", main);
      if (mt)
        mt.onclick = async () => {
          if (!(await confirmDialog({ title: "Make a new MCP token?", text: "All bots stop until you give them the new MCP config.", ok: "New MCP token", danger: true }))) return;
          st = await invoke("new_mcp_token");
          render();
          toast("New MCP token made", "Copy the new MCP config for each bot.", "good");
        };
    };
    render();
  }

  /**
   * Settings → App → Appearance: T3 Code's appearance choices where Prompt Factory has
   * the surface for them, and the compact view. Each change shows at once;
   * Discard, or leaving Settings without Save, puts the saved appearance back (closeSettings).
   */
  async function showAppearance() {
    cfg.appearance = { ...APPEARANCE, ...(cfg.appearance || {}) };
    const a = cfg.appearance;
    ui.appearanceDraft = a;
    await syncTheme(true);
    if (tab !== "appearance") return;
    const list = ui.themeList || { themes: [], userDir: "" };
    const good = list.themes.filter((t) => t.data);
    const bad = list.themes.filter((t) => !t.data);
    const t3 = ui.t3Theme || {};
    const sysDark = !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;
    const stock = good.find((t) => t.id === "t3-code");
    const base = stock ? (dark) => (dark ? stock.data.variants?.dark : stock.data.colors) : null;
    // A colour for an inline style: only colour characters, so a theme file cannot add CSS.
    const col = (v) => (typeof v === "string" && /^[#a-z0-9().,%\s/-]{1,80}$/i.test(v) ? v : "transparent");
    const prev = (c) =>
      `<span class="sb" style="background:${col(c.sidebar || c.surface)}"></span><span class="pane" style="background:${col(c.canvas)}"><span class="ln" style="width:70%;background:${col(c.text)}"></span><span class="ln" style="width:48%;background:${col(c.textMuted)}"></span><span class="ln" style="width:58%;background:${col(c.border)}"></span></span><span class="pill" style="background:${col(c.accent)}"></span>`;
    const t3Pal = Theme.resolve({ theme: "" }, t3, good);
    const t3Name = (() => {
      const id = String(t3.id || "");
      const hit = good.find((t) => t.id === id.replace(/^t3-(?!code|chat)/, "")) || (["system", "light", "dark", ""].includes(id) ? stock : null);
      return t3.file?.name || hit?.name || id || "T3 Code";
    })();
    const card = (id, name, sub, pal) =>
      `<button type="button" class="th-card ${a.theme === id ? "on" : ""}" data-theme-id="${esc(id)}" aria-pressed="${a.theme === id}">
        <span class="th-prev" aria-hidden="true">${pal ? prev(pal.colors) : ""}</span>
        <span class="th-name"><b>${esc(name)}</b><span>${esc(sub)}</span></span></button>`;
    const kinds = (t) => (t.data.variants?.dark ? "Light, dark" : t.data.appearance === "light" ? "Light" : t.data.canvas ? (t.data.appearance === "light" ? "Light" : "Dark") : "Light");
    const group = (source, title) => {
      const items = good.filter((t) => t.source === source);
      if (!items.length) return "";
      const wantDark = a.mode === "dark" || (a.mode !== "light" && sysDark);
      return `<div class="ap-group">${title}</div><div class="th-grid">${items.map((t) => card(t.id, t.name, kinds(t), Theme.palette(t.data, wantDark, base))).join("")}</div>`;
    };
    const chosen = good.find((t) => t.id === a.theme);
    const twoModes = chosen ? !!chosen.data.variants?.dark : false;
    const modeNote = !a.theme ? "Prompt Factory uses T3 Code's light or dark choice." : twoModes ? "For themes that have a light and a dark palette." : `${chosen?.name || "This theme"} has one palette.`;
    const seg = (key, opts, disabled = false) =>
      `<div class="seg" role="radiogroup">${opts.map(([v, l]) => `<button type="button" role="radio" data-ap="${key}" data-v="${v}" class="${a[key] === v ? "on" : ""}" aria-checked="${a[key] === v}" ${disabled ? "disabled" : ""}>${l}</button>`).join("")}</div>`;
    const range = (key, min, max, step, unit) =>
      `<output class="ap-out" id="ap-${key}-out">${a[key]}${unit}</output><input type="range" class="ap-range" data-ap="${key}" data-unit="${unit}" min="${min}" max="${max}" step="${step}" value="${a[key]}" aria-label="${key}">`;
    const row = (title, help, ctl) => `<div class="ap-row"><div><b>${title}</b>${help ? `<p class="help">${help}</p>` : ""}</div><div class="ap-ctl">${ctl}</div></div>`;
    const fontHint = (theirs, stockName) => (theirs ? `T3 Code: ${theirs}` : stockName);

    main.innerHTML = `
      <div><h3>Theme</h3>
        <div class="ap-group">T3 Code</div>
        <div class="th-grid">${card("", "Same as T3 Code", t3Name, t3Pal)}</div>
        ${group("handoff", "Prompt Factory")}${group("user", "Your themes")}${group("t3", "From T3 Code")}
        ${bad.length ? `<ul class="th-bad">${bad.map((t) => `<li><b>${esc(t.id)}.json</b>: ${esc(t.error)}</li>`).join("")}</ul>` : ""}
        <div class="th-acts">${WEB ? "" : `<button type="button" class="btn outline sm" id="ap-folder">${ic("folder")}Open themes folder</button>`}<button type="button" class="btn ghost-muted sm" id="ap-reload">${ic("rotate")}Read the files again</button></div>
        <p class="help">Add a theme: put a <code>.json</code> file in <code>${esc(list.userDir || "~/.config/handoff/themes")}</code>. T3 Code theme files also work.</p></div>
      <div class="ap-rows">
        ${row("Mode", modeNote, seg("mode", [["system", "System"], ["light", "Light"], ["dark", "Dark"]], !a.theme || !twoModes))}
        ${row("Contrast", "The contrast of borders and muted text.", range("contrast", 50, 200, 5, "%"))}
      </div>
      <div><h3>Layout</h3>
        <div class="ap-rows">
        ${row("Compact view", "Smaller text and controls, so more of the board fits.", `<input type="checkbox" class="switch" data-ap="compact" aria-label="Compact view" ${a.compact ? "checked" : ""}>`)}
        ${row("Panel animation", "How long the ticket panel and dialogs take to open. 0 turns it off.", range("panelAnimationMs", 0, 400, 20, " ms"))}
        </div></div>
      <div><h3>Text</h3>
        <div class="ap-rows">
        ${row("Interface font", "Everything outside code. Empty: T3 Code's font.", `<input class="input" data-ap="fontSans" value="${esc(a.fontSans)}" placeholder="${esc(fontHint(t3.fontSans, "Inter"))}" spellcheck="false" autocomplete="off" aria-label="Interface font">`)}
        ${row("Interface size", WEB ? "In the desktop app. In a browser, use the browser's zoom." : "16 is the normal size. The whole window grows or shrinks.", range("fontSize", 12, 20, 1, " px"))}
        ${row("Code font", "Ticket keys, branches, paths and code. Empty: T3 Code's font.", `<input class="input" data-ap="fontMono" value="${esc(a.fontMono)}" placeholder="${esc(fontHint(t3.fontMono, "JetBrains Mono"))}" spellcheck="false" autocomplete="off" aria-label="Code font">`)}
        ${row("Code size", "13 is the normal size.", range("fontSizeMono", 10, 18, 1, " px"))}
        ${row("Font smoothing", "Thinner text. It changes the text on macOS only.", `<input type="checkbox" class="switch" data-ap="fontSmoothing" aria-label="Font smoothing" ${a.fontSmoothing ? "checked" : ""}>`)}
        ${row("Timestamp format", "The time in the timeline and the comments.", `<select class="input" data-ap="timestampFormat" aria-label="Timestamp format">${optionsHtml([["locale", "System default"], ["12-hour", "12-hour"], ["24-hour", "24-hour"]], a.timestampFormat)}</select>`)}
        </div>
        <div class="th-acts"><button type="button" class="btn ghost-muted sm" id="ap-reset">${ic("rotate")}Reset all to default</button></div></div>`;

    const redraw = () => {
      const y = main.scrollTop;
      showAppearance().then(() => (main.scrollTop = y));
    };
    main.onclick = (e) => {
      // Not [data-theme]: <html> has that attribute too (theme.js).
      const th = e.target.closest(".th-card");
      if (th) {
        touched = true;
        a.theme = th.dataset.themeId;
        applyAppearance();
        return redraw();
      }
      const b = e.target.closest("button[data-ap]");
      if (b && !b.disabled) {
        touched = true;
        a[b.dataset.ap] = b.dataset.v;
        applyAppearance();
        return redraw();
      }
      if (e.target.closest("#ap-folder")) return invoke("open_themes_folder").catch((err) => toast("Could not open the themes folder", err, "error"));
      if (e.target.closest("#ap-reload")) return redraw();
      if (e.target.closest("#ap-reset")) {
        touched = true;
        Object.assign(a, APPEARANCE);
        applyAppearance();
        return redraw();
      }
    };
    main.oninput = (e) => {
      const el = e.target.closest("[data-ap]");
      if (!el || el.tagName === "BUTTON") return;
      const key = el.dataset.ap;
      if (el.type === "checkbox") a[key] = el.checked;
      else if (el.type === "range") {
        a[key] = Number(el.value);
        const out = $(`#ap-${key}-out`, main);
        if (out) out.textContent = `${el.value}${el.dataset.unit || ""}`;
      } else a[key] = el.value;
      applyAppearance();
    };
    main.onchange = main.oninput;
  }

  /** Settings → Connections → Git: the branch prefix and the attribution switch. */
  function showGit() {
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

  function showGitLab() {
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
        if (tab === "gitlab") showGitLab();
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
        if (tab === "gitlab") showGitLab();
      });
  }

  $("#s-board", spage).addEventListener("change", (e) => {
    collect();
    pickers = {};
    bd = cfg.boards.find((b) => b.id === e.target.value) || cfg.boards[0];
    if (pageOf(tab).board) show(tab);
  });
  // A page opens at its first part; a tab at the top opens another part.
  const go = (part) => {
    collect();
    pickers = {};
    show(part);
  };
  $("#s-side", spage).addEventListener("click", (e) => {
    const b = e.target.closest("[data-tab]");
    if (!b) return;
    spage.classList.remove("at-menu");
    go(PAGES.find((p) => p.id === b.dataset.tab).parts[0][0]);
  });
  ui.settingsGo = (part) => PAGES.some((p) => p.parts.some(([id]) => id === part)) && go(part);
  $("#s-parts", spage).addEventListener("click", (e) => {
    const b = e.target.closest("[data-part]");
    if (b) go(b.dataset.part);
  });
  $("#s-save", spage).onclick = () => busy($("#s-save", spage), "Saving…", $("#s-err", spage), save, "Could not save the settings");
  // A new address, so the Back button of a browser closes Settings.
  if (!location.hash.startsWith("#settings")) history.pushState(history.state, "", `#settings/${tab}`);
  await show(tab);
  (atMenu && spage.matches(".at-menu") && getComputedStyle($("#s-menu", spage)).display !== "none" ? $("#s-side button[data-tab]", spage) : $("#s-title", spage))?.focus({ preventScroll: true });
}

/** The same name as `prompts::branch_name` in Rust, for the preview in Settings → Connections → Git. */
function branchName(prefix, key, summary) {
  let p = "";
  for (const ch of prefix.trim()) {
    const c = /[A-Za-z0-9\-_./]/.test(ch) ? ch : "-";
    if ((c === "/" && p.endsWith("/")) || (c === "." && p.endsWith("."))) continue;
    p += c;
  }
  p = p.replace(/^[/.-]+/, "").replaceAll("/.", "/");
  if (/[A-Za-z0-9]$/.test(p)) p += "/";
  let slug = "";
  for (const ch of summary.toLowerCase()) {
    if (/[a-z0-9]/.test(ch)) slug += ch;
    else if (slug && !slug.endsWith("-")) slug += "-";
    if (slug.length >= 40) break;
  }
  slug = slug.replace(/^-+|-+$/g, "");
  const k = key.toLowerCase();
  return slug ? `${p}${k}-${slug}` : `${p}${k}`;
}
