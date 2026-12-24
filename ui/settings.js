"use strict";
// Settings: the frame of the page, Save and Discard, and helpers for its pages
// (settings-connections.js, -board.js, -stages.js, -actions.js, -app.js, -worktrees.js).

/**
 * Settings: a page that covers the window (#settings-root), with its own address
 * (#settings/<part>). Without `tab` (the Settings button), a phone shows the
 * list of pages first. `lane`: on the Lanes page, the lane to show. `addLane`:
 * add a new lane there.
 */
async function openSettings(tab, { lane = null, addLane = false, action = null, stage = null } = {}) {
  const atMenu = tab === undefined;
  if (ui.settingsOpen && !(await closeSettings())) return;
  const harnesses = await loadHarnesses().catch(() => []);
  const cfg = structuredClone(snap.config);
  // What the pages share. The page functions (settings-*.js) get it as their first argument.
  const ctx = {
    tab: tab || "jira", // the open part
    bd: cfg.boards.find((b) => b.id === curBoard().id) || cfg.boards[0], // the board that the "This board" pages change
    pickers: {}, // the agent pickers of the open page
    touched: false, // the user changed a field
    statuses: null, // the Jira statuses, after the Lanes page read them
    focusLane: lane, // what a page shows first, one time
    addLane,
    focusAction: action,
    focusStage: stage,
  };
  const boardOpts = () => optionsHtml(cfg.boards.map((b) => [b.id, esc(b.name || "Board")]), ctx.bd.id);
  // The agent roles on Settings → Agents, and the box of each picker.
  const ROLE_BOX = { implement: "#s-impl", qa: "#s-qa", reviewer: "#s-reviewer" };
  const collect = () => {
    for (const role in ROLE_BOX) if (ctx.pickers[role]) cfg.agents[role] = ctx.pickers[role].value();
    for (const [id, p] of Object.entries(ctx.pickers.actions || {})) {
      const a = cfg.actions.find((x) => x.id === id);
      if (a) a.harness = kept(a.harness, p);
    }
    if (ctx.pickers.stage && ctx.pickers.stageOf) ctx.pickers.stageOf.harness = kept(ctx.pickers.stageOf.harness, ctx.pickers.stage);
  };
  const kept = (h, p) => (h?.provider || JSON.stringify(p.value()) !== p.start ? p.value() : h);
  // Secret header values typed on the Actions page. They go to the keyring on Save.
  const secrets = {};
  // Webhook tests on the Actions page, by action id: the chosen ticket and the last result.
  const whKey = {};
  const whOut = {};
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
      parts: [["appearance", "Appearance"], ...(WEB ? [] : [["system", "System"]]), ["worktrees", "Worktrees"], ...(WEB ? [] : [["web", "Web access"]]), ["about", "About"], ...(DEBUG?.on ? [["debug", "Debug"]] : [])],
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
    const page = pageOf(ctx.tab);
    const names = [page.label, ...page.parts.filter(([id]) => id === ctx.tab).map(([, l]) => l)].map((x) => x.toLowerCase());
    const first = $("#s-main", spage)?.querySelector(":scope > h3:first-child, :scope > :first-child > h3:first-child, :scope > .s-cols:first-child > :first-child > h3:first-child");
    for (const h of spage.querySelectorAll("h3.sp-dup")) if (h !== first) h.classList.remove("sp-dup");
    first?.classList.toggle("sp-dup", names.includes(first.textContent.trim().toLowerCase()));
  }).observe(spage, { childList: true, subtree: true });

  // The parts of the config that this page saves. The connections, web access,
  // System and Worktrees have their own commands (save_settings keeps them).
  const OWN = new Set(["jira", "gitlab", "web", "system", "worktrees"]);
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
    return ctx.touched && changeCount() > 0;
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
    const id = ctx.bd.id;
    for (const k of Object.keys(cfg)) delete cfg[k];
    Object.assign(cfg, structuredClone(conf));
    ctx.bd = cfg.boards.find((b) => b.id === id) || cfg.boards[0];
    for (const k of Object.keys(secrets)) delete secrets[k];
    ctx.touched = false;
    ctx.pickers = {};
    if (ui.appearanceDraft) {
      ui.appearanceDraft = null;
      applyAppearance();
    }
    $("#s-board", spage).innerHTML = boardOpts();
    $("#s-err", spage).classList.add("hidden");
    const y = main.scrollTop;
    show(ctx.tab).then(() => (main.scrollTop = y));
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

  // The Jira statuses of each board's projects (Settings → Lanes).
  const statusesOf = {};
  const main = $("#s-main", spage);
  for (const ev of ["input", "change"]) main.addEventListener(ev, () => (ctx.touched = true));
  Object.assign(ctx, { cfg, harnesses, secrets, whKey, whOut, statusesOf, ROLE_BOX, spage, main, boardOpts, collect, show });

  async function show(name) {
    ctx.tab = name;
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
    $("#s-crumb", spage).innerHTML = `<span>Settings</span>${page.board ? `<span>${esc(ctx.bd.name || "Board")}</span>` : ""}<b>${esc(page.label)}</b>`;
    spage.dataset.page = page.id;
    ui.settingsTab = name;
    if (location.hash !== `#settings/${name}`) history.replaceState(history.state, "", `#settings/${name}`);
    parts.innerHTML = page.parts
      .map(([id, label]) => `<button role="tab" data-part="${id}" aria-selected="${id === name}" class="${id === name ? "on" : ""}">${label}</button>`)
      .join("");
    parts.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    main.scrollTop = 0;
    // These pages act at once; they have nothing to save.
    $("#s-instant", spage).classList.toggle("hidden", !["setup", "gitlab", "system", "worktrees", "web"].includes(name));
    const pages = {
      setup: () => showSetupPage(main, () => ctx.tab === "setup"),
      about: () => showAbout(ctx),
      debug: () => showDebug(ctx),
      prompts: () => showPrompts(ctx),
      appearance: () => showAppearance(ctx),
      jira: () => showJira(ctx),
      agents: () => showAgents(ctx),
      boardinfo: () => showBoardInfo(ctx),
      sources: () => showSources(ctx),
      board: () => showBoard(ctx),
      stages: () => showStages(ctx),
      export: () => {
        collect();
        showExport(ctx);
      },
      autopilot: () => {
        collect();
        showAutopilotPage(main, cfg, ctx.bd, () => (ctx.touched = true));
      },
      actions: () => showActions(ctx),
      git: () => showGit(ctx),
      system: () => showSystem(ctx),
      worktrees: () => showWorktrees(ctx),
      web: () => showWeb(ctx),
      gitlab: () => showGitLab(ctx),
    };
    await pages[name]?.();
  }

  $("#s-board", spage).addEventListener("change", (e) => {
    collect();
    ctx.pickers = {};
    ctx.bd = cfg.boards.find((b) => b.id === e.target.value) || cfg.boards[0];
    if (pageOf(ctx.tab).board) show(ctx.tab);
  });
  // A page opens at its first part; a tab at the top opens another part.
  const go = (part) => {
    collect();
    ctx.pickers = {};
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
  if (!location.hash.startsWith("#settings")) history.pushState(history.state, "", `#settings/${ctx.tab}`);
  await show(ctx.tab);
  (atMenu && spage.matches(".at-menu") && getComputedStyle($("#s-menu", spage)).display !== "none" ? $("#s-side button[data-tab]", spage) : $("#s-title", spage))?.focus({ preventScroll: true });
}

/** Waits for what a page needs. On an error the page shows it, and the result is null. */
const loadInto = async (ctx, promise) => {
  try {
    return await promise;
  } catch (err) {
    ctx.main.innerHTML = errorHtml(err);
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

// An empty harness means "the implementation agent's". The picker shows those
// values; the harness stays empty until the user changes the picker.
const stepPicker = (ctx, container, h) => {
  const p = harnessPicker(container, ctx.harnesses, h?.provider ? h : ctx.cfg.agents.implement);
  p.start = JSON.stringify(p.value());
  return p;
};

/** A path with a button that copies it and, when `dir` is given, a button that opens the folder `dir`. */
const pathRow = (label, path, dir) =>
  `<dt>${label}</dt><dd><span class="with-copy"><span class="mono path" dir="rtl" title="${esc(path)}"><bdi>${esc(path)}</bdi></span><button class="btn ghost-muted xs icon-xs" data-copy-path="${esc(path)}" aria-label="Copy the path" title="Copy the path">${ic("copy")}</button>${
    dir == null ? "" : `<button class="btn ghost-muted xs icon-xs" data-open-path="${esc(dir)}" aria-label="Open the folder" title="Open the folder">${ic("folder")}</button>`
  }</span></dd>`;

/** Connects the buttons of the path rows. `why` gives the text of the warning when a folder does not open. */
const pathButtons = (ctx, why) => {
  ctx.main.querySelectorAll("[data-copy-path]").forEach((b) => (b.onclick = () => copyText(b.dataset.copyPath, "Path copied")));
  ctx.main.querySelectorAll("[data-open-path]").forEach(
    (b) => (b.onclick = () => invoke("open_path", { path: b.dataset.openPath }).catch((e) => toast("Could not open the folder", why(e), "warn")))
  );
};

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
