"use strict";
// Settings of the app: appearance, system, web access, about and debug.
// Each page is a function that gets `ctx` from openSettings (settings.js).

/**
 * Settings → App → Appearance: T3 Code's appearance choices where Prompt Factory has
 * the surface for them, and the compact view. Each change shows at once;
 * Discard, or leaving Settings without Save, puts the saved appearance back (closeSettings).
 */
async function showAppearance(ctx) {
  const { cfg, main } = ctx;
  cfg.appearance = { ...APPEARANCE, ...(cfg.appearance || {}) };
  const a = cfg.appearance;
  ui.appearanceDraft = a;
  await syncTheme(true);
  if (ctx.tab !== "appearance") return;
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
  const fontHint = (theirs, stockName) => (theirs ? `T3 Code: ${theirs}` : stockName);

  main.innerHTML = `
    <div><h3>Theme</h3>
      <div class="ap-group">T3 Code</div>
      <div class="th-grid">${card("", "Same as T3 Code", t3Name, t3Pal)}</div>
      ${group("handoff", "Prompt Factory")}${group("user", "Your themes")}${group("t3", "From T3 Code")}
      ${bad.length ? `<ul class="th-bad">${bad.map((t) => `<li><b>${esc(t.id)}.json</b>: ${esc(t.error)}</li>`).join("")}</ul>` : ""}
      <div class="th-acts">${WEB ? "" : `<button type="button" class="btn outline sm" id="ap-folder">${ic("folder")}Open themes folder</button>`}<button type="button" class="btn ghost-muted sm" id="ap-reload">${ic("rotate")}Read the files again</button></div>
      <p class="help">Add a theme: put a <code>.json</code> file in <code>${esc(list.userDir || "~/.config/handoff/themes")}</code>. T3 Code theme files also work.</p></div>
    <div class="s-cols"><div class="s-part">
    <div><h3>Colors</h3>
      <div class="ap-rows">
      ${settingRow("Mode", modeNote, seg("mode", [["system", "System"], ["light", "Light"], ["dark", "Dark"]], !a.theme || !twoModes))}
      ${settingRow("Contrast", "The contrast of borders and muted text.", range("contrast", 50, 200, 5, "%"))}
      </div></div>
    <div><h3>Layout</h3>
      <div class="ap-rows">
      ${settingRow("Compact view", "Smaller text and controls, so more of the board fits.", `<input type="checkbox" class="switch" data-ap="compact" aria-label="Compact view" ${a.compact ? "checked" : ""}>`)}
      ${settingRow("Panel animation", "How long the ticket panel and dialogs take to open. 0 turns it off.", range("panelAnimationMs", 0, 400, 20, " ms"))}
      </div></div></div>
    <div><h3>Text</h3>
      <div class="ap-rows">
      ${settingRow("Interface font", "Everything outside code. Empty: T3 Code's font.", `<input class="input" data-ap="fontSans" value="${esc(a.fontSans)}" placeholder="${esc(fontHint(t3.fontSans, "Inter"))}" spellcheck="false" autocomplete="off" aria-label="Interface font">`)}
      ${settingRow("Interface size", WEB ? "In the desktop app. In a browser, use the browser's zoom." : "16 is the normal size. The whole window grows or shrinks.", range("fontSize", 12, 20, 1, " px"))}
      ${settingRow("Code font", "Ticket keys, branches, paths and code. Empty: T3 Code's font.", `<input class="input" data-ap="fontMono" value="${esc(a.fontMono)}" placeholder="${esc(fontHint(t3.fontMono, "JetBrains Mono"))}" spellcheck="false" autocomplete="off" aria-label="Code font">`)}
      ${settingRow("Code size", "13 is the normal size.", range("fontSizeMono", 10, 18, 1, " px"))}
      ${settingRow("Font smoothing", "Thinner text. It changes the text on macOS only.", `<input type="checkbox" class="switch" data-ap="fontSmoothing" aria-label="Font smoothing" ${a.fontSmoothing ? "checked" : ""}>`)}
      ${settingRow("Timestamp format", "The time in the timeline and the comments.", `<select class="input" data-ap="timestampFormat" aria-label="Timestamp format">${optionsHtml([["locale", "System default"], ["12-hour", "12-hour"], ["24-hour", "24-hour"]], a.timestampFormat)}</select>`)}
      </div>
      <div class="th-acts"><button type="button" class="btn ghost-muted sm" id="ap-reset">${ic("rotate")}Reset all to default</button></div></div></div>`;

  const redraw = () => {
    const y = main.scrollTop;
    showAppearance(ctx).then(() => (main.scrollTop = y));
  };
  main.onclick = (e) => {
    // Not [data-theme]: <html> has that attribute too (theme.js).
    const th = e.target.closest(".th-card");
    if (th) {
      ctx.touched = true;
      a.theme = th.dataset.themeId;
      applyAppearance();
      return redraw();
    }
    const b = e.target.closest("button[data-ap]");
    if (b && !b.disabled) {
      ctx.touched = true;
      a[b.dataset.ap] = b.dataset.v;
      applyAppearance();
      return redraw();
    }
    if (e.target.closest("#ap-folder")) return invoke("open_themes_folder").catch((err) => toast("Could not open the themes folder", err, "error"));
    if (e.target.closest("#ap-reload")) return redraw();
    if (e.target.closest("#ap-reset")) {
      ctx.touched = true;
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

/** The rows of a page: a title, one sentence of help, and a control. */
const settingRow = (title, help, ctl) => `<div class="ap-row"><div><b>${title}</b>${help ? `<p class="help">${help}</p>` : ""}</div><div class="ap-ctl">${ctl}</div></div>`;

/** Settings → App → System: work in the background, and notifications. Applies at once. Not shown in a browser. */
async function showSystem(ctx) {
  const { main } = ctx;
  let st = await loadInto(ctx, invoke("system_status"));
  if (!st || ctx.tab !== "system") return;
  const actions = (snap.config.actions || []).filter((a) => a.kind !== "agent");
  const render = (err = "") => {
    if (ctx.tab !== "system") return;
    const s = st.settings;
    const sw = (id, label, on) => `<input type="checkbox" class="switch" id="${id}" aria-label="${label}" ${on ? "checked" : ""}>`;
    const chosen = actions.some((a) => a.id === s.notifyAction) ? s.notifyAction : "";
    main.innerHTML = `<div class="s-cols">
      <div><h3>Background</h3><div class="ap-rows">
        ${settingRow(
          "When I close the window",
          st.tray ? "Agents, Autopilot and web access need Prompt Factory to run." : "This desktop has no tray icon. To show the window again, start Prompt Factory again.",
          `<select class="input sys-pick" id="sy-close" aria-label="When I close the window">${optionsHtml([["ask", "Ask while something works"], ["background", "Keep running in the background"], ["quit", "Quit"]], s.onClose)}</select>`
        )}
        ${st.autostart == null ? "" : settingRow("Start when I sign in", "It starts in the background, with no window.", sw("sy-auto", "Start when I sign in", st.autostart))}
      </div></div>
      <div><h3>Notifications</h3><div class="ap-rows">
        ${settingRow("A ticket needs you", "A question, an approval, failed QA, a failed pipeline or an error.", sw("sy-needs", "Notify when a ticket needs you", s.notifyNeeds))}
        ${settingRow("New review comments", "Somebody comments on the merge request of an agent.", sw("sy-review", "Notify about new review comments", s.notifyReview))}
        ${settingRow("An agent finished", "The work is complete, or QA passed.", sw("sy-done", "Notify when an agent finished", s.notifyDone))}
        ${settingRow(
          "Also run an action",
          actions.length ? "For example, a webhook to Slack or to your phone." : "First make a webhook or a command in Settings → Actions.",
          `<select class="input sys-pick" id="sy-action" aria-label="Also run an action" ${actions.length ? "" : "disabled"}>${optionsHtml([["", "None"], ...actions.map((a) => [a.id, esc(a.name)])], chosen)}</select>`
        )}
      </div>
      <div class="th-acts"><button type="button" class="btn outline sm" id="sy-test">${ic("send")}Send a test</button></div>
      ${err ? errorHtml(err, "Could not do this") : ""}</div></div>`;
    const apply = async () => {
      const settings = { ...st.settings, onClose: $("#sy-close", main).value, notifyNeeds: $("#sy-needs", main).checked, notifyDone: $("#sy-done", main).checked, notifyReview: $("#sy-review", main).checked, notifyAction: $("#sy-action", main).value };
      try {
        st = await invoke("set_system", { settings, autostart: $("#sy-auto", main)?.checked ?? null });
      } catch (e) {
        st = await invoke("system_status").catch(() => st);
        render(String(e));
      }
    };
    for (const id of ["#sy-close", "#sy-auto", "#sy-needs", "#sy-done", "#sy-review", "#sy-action"]) $(id, main)?.addEventListener("change", apply);
    $("#sy-test", main).onclick = async () => {
      try {
        await invoke("test_notification");
        toast("Test sent", "If you do not see it, check the notification settings of your system.");
      } catch (e) {
        render(String(e));
      }
    };
  };
  render();
}

/** The close button while something works (src/background.rs): continue with no window, or quit. */
async function askClose(what) {
  const { choice, checked } = await confirmDialog({
    title: "Keep Prompt Factory running?",
    text: `${what}. When you quit, agents continue in T3 Code, but QA and the next steps wait.`,
    ok: "Keep running",
    alt: "Quit",
    check: "Do not ask again",
  });
  const answer = choice === "alt" ? "quit" : choice ? "background" : "stay";
  invoke("close_answer", { answer, remember: checked }).catch((e) => toast("Could not close the window", e, "error"));
}

/** Settings → App → Web access: serve the board to browsers, and MCP to bots. Applies at once. Not shown in a browser. */
async function showWeb(ctx) {
  const { main } = ctx;
  let st = await invoke("web_status");
  const ADDR = { "127.0.0.1": "This computer only", "0.0.0.0": "All networks of this computer" };
  const render = (err = "") => {
    if (ctx.tab !== "web") return;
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
    main.innerHTML = `<div class="s-cols">
      <div><h3>Web access</h3><p class="d">Open the board in a browser on another computer or a phone, or let bots add tasks. Prompt Factory must keep running.</p>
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
      </div></div>
      ${state ? `<div class="s-cols">${state}</div>` : ""}`;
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

async function showAbout(ctx) {
  const { main } = ctx;
  const info = await loadInto(ctx, invoke("app_info"));
  if (!info || ctx.tab !== "about") return;
  const built = info.built ? new Date(info.built * 1000) : null;
  const builtText = built ? built.toLocaleString([], { dateStyle: "medium", timeStyle: "short" }) : "Unknown";
  const commit = info.commit;
  const summary = `Prompt Factory ${info.version} · build ${built ? built.toISOString() : "unknown"} · ${info.profile} · commit ${info.commit || "none"} · Tauri ${info.tauri} · ${info.platform}`;
  main.innerHTML = `
    <div class="about-head"><span class="brand-mark lg" aria-hidden="true"></span><div><h3>Prompt Factory</h3><p class="d">Version ${esc(info.version)} · ${info.profile === "release" ? "Release build" : "Debug build"}</p></div></div>
    <div class="s-cols"><div class="ap-rows" id="s-updates"></div>
    <div><dl class="kv about">
      <dt>Version</dt><dd class="mono">${esc(info.version)}</dd>
      <dt>Built</dt><dd>${esc(builtText)}</dd>
      <dt>Build type</dt><dd>${info.profile === "release" ? "Release" : "Debug"}</dd>
      <dt>Commit</dt>${commit ? `<dd class="mono">${esc(commit)}</dd>` : "<dd>No commit yet</dd>"}
      <dt>Tauri</dt><dd class="mono">${esc(info.tauri)}</dd>
      <dt>Platform</dt><dd class="mono">${esc(info.platform)}</dd>
      ${pathRow("Data", info.dataDir, info.dataDir)}
      ${info.cacheDir ? pathRow("Cache", info.cacheDir, info.cacheDir) : ""}
    </dl>
    <p class="help gap-top">Data holds your settings, the agent runs and the harness lists. Cache holds the Jira attachments you opened.</p>
    <div class="gap-top"><button class="btn outline sm" id="s-copy-info">${ic("copy")}Copy build information</button></div></div></div>`;
  const updates = () => {
    const u = snap.updates;
    const [title, help] = u.version
      ? [`Version ${esc(u.version)} is available`, u.download ? "Quit Prompt Factory before you install it." : "The release page says how to install it."]
      : u.error
        ? ["Could not look for a new version", esc(u.error)]
        : u.checked
          ? ["You have the newest version", `Checked ${ago(u.checked)} ago.`]
          : ["Not checked yet", ""];
    $("#s-updates", main).innerHTML =
      settingRow(title, help, u.version ? updateActs(u) : `<button class="btn outline sm" id="s-check">${ic("refresh")}Check now</button>`) +
      (WEB ? "" : settingRow("Look for new versions", "Prompt Factory asks GitHub one time a day.", `<input type="checkbox" class="switch" id="s-look" aria-label="Look for new versions" ${snap.config.system.checkUpdates ? "checked" : ""}>`));
    const check = async (btn) => {
      await act(() => invoke("check_updates"), { err: "Could not look for a new version", btn });
      if (ctx.tab === "about") updates();
    };
    const now = $("#s-check", main);
    if (now) now.onclick = () => check(now);
    const look = $("#s-look", main);
    if (look)
      look.onchange = async () => {
        const on = look.checked;
        try {
          await invoke("set_system", { settings: { ...snap.config.system, checkUpdates: on }, autostart: null });
          if (on) await check(null);
        } catch (e) {
          look.checked = !on;
          toast("Could not save this", e, "error");
        }
      };
  };
  updates();
  $("#s-copy-info", main).onclick = () => copyText(summary, "Build information copied");
  pathButtons(ctx, (e) => (WEB ? e : "It does not exist yet."));
}

/** Settings → App → Debug (debug mode only): the files, a report to copy, and the live log. */
async function showDebug(ctx) {
  const { main } = ctx;
  const info = await invoke("debug_info").catch(() => DEBUG);
  if (ctx.tab !== "debug" || !info?.on) return;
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
  pathButtons(ctx, String);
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
    if (ctx.tab !== "debug" || !box.isConnected) return;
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
