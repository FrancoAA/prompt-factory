// The setup checklist: the first screen, and Settings → Setup.
// Loaded after app.js; uses its helpers (invoke, openModal, esc, ic, toast…).
//
// Steps: 1 install T3 Code, 2 run it (the background service), 3 an agent
// that is signed in, 4 T3 Code projects, 5 where the tickets come from.
// The backend checks each step again when the page asks (setup_state).

const setupUi = {
  state: null, // the last setup_state answer
  loading: false,
  error: "",
  loadedFor: "", // the snapshot facts at the last check: a change checks again
  open: 0, // a step that the user opened, though it is not the current step
  jiraOpen: false, // step 5 shows the Jira form
  busy: {}, // action → true while it runs
  rerender: null, // draws the page that shows the steps now
};

/** True while Settings → Setup shows. */
const suInSettings = () => !!document.querySelector("#s-main .set-steps");

const SU_WINDOW_ONLY = "Do this step in the Prompt Factory window.";

/** Checks all steps again. Several calls at the same time share one check. */
let suPending = null;
function refreshSetup() {
  if (suPending) return suPending;
  setupUi.loading = true;
  setupUi.rerender?.();
  suPending = invoke("setup_state")
    .then((st) => {
      setupUi.state = st;
      setupUi.error = "";
    })
    .catch((err) => (setupUi.error = String(err)))
    .finally(() => {
      setupUi.loading = false;
      suPending = null;
      setupUi.loadedFor = suFacts();
      setupUi.rerender?.();
    });
  return suPending;
}
const suFacts = () => (snap ? `${snap.t3Installed}|${snap.t3Online}` : "");

// ------------------------------------------------------------ the steps

function suCmd(text, label = "") {
  return `<div class="step-cmd">${label ? `<span class="su-lbl">${esc(label)}</span>` : ""}<code>${esc(text)}</code><button type="button" class="btn ghost-muted xs" data-su-copy="${esc(
    text
  )}" aria-label="Copy the command" title="Copy">${ic("copy")}</button></div>`;
}

function suStepHtml({ n, status, title, state, card = "", acts = "", openable = false }) {
  const dot = status === "done" ? ic("check") : status === "warn" ? "!" : n;
  const head = openable
    ? `<button type="button" class="link-btn" data-su="open-step" data-n="${n}"><b>${esc(title)}</b></button>`
    : `<b>${esc(title)}</b>`;
  return `<li class="su ${status}" data-step="${n}"><span class="step-dot">${dot}</span><div class="step-main"><div class="su-h">${head}${
    state ? `<span class="step-state">${esc(state)}</span>` : ""
  }</div>${card ? `<div class="step-card">${card}</div>` : ""}${acts ? `<div class="step-acts">${acts}</div>` : ""}</div></li>`;
}

const suBtn = (action, label, { kind = "outline", icon = "", extra = "" } = {}) =>
  `<button type="button" class="btn ${kind} sm" data-su="${action}" ${extra} ${setupUi.busy[action] ? "disabled" : ""}>${
    setupUi.busy[action] ? spinner() : icon ? ic(icon) : ""
  }${esc(label)}</button>`;

/** Ready agents: signed in, or installed when the sign-in cannot be checked. */
const suReady = (st) => st.agents.filter((a) => a.installed && a.signedIn !== false);

function suAgentRows(st) {
  return `<div class="agents">${st.agents
    .map((a) => {
      let status, tone, more = "";
      if (!a.installed) {
        status = "Not installed";
        tone = "off";
        more = `<div class="step-acts"><button type="button" class="btn ghost-muted xs" data-url="${esc(a.helpUrl)}">How to install ${esc(a.name)}${ic("external")}</button></div>`;
      } else if (a.signedIn === false) {
        status = "Installed · not signed in";
        tone = "no";
        more =
          suCmd(a.login) +
          (WEB ? "" : `<div class="step-acts">${suBtn(`terminal-${a.id}`, "Open a terminal and sign in", { icon: "terminal", extra: `data-agent="${a.id}"` })}</div>`);
      } else {
        status = a.signedIn ? "Ready" : "Installed";
        tone = "ok";
      }
      return `<div class="agent"><span class="an">${ic("bot")}${esc(a.name)}</span><span class="ast ${tone}">${status}</span>${more}</div>`;
    })
    .join("")}</div>`;
}

/**
 * Steps 1–4 for the setup state. `settings`: the Settings → Setup page,
 * where every step shows its tools; else the first-run checklist, where
 * only the current step (or one the user opened) shows them.
 */
function suSteps(st, { settings = false } = {}) {
  const t3 = st.t3;
  const ready = suReady(st);
  const steps = [];

  // 1. Install T3 Code.
  if (t3.installed) {
    steps.push({
      n: 1,
      status: "done",
      title: settings ? "T3 Code" : "Install T3 Code",
      state: settings ? [t3.version && `Version ${t3.version}`, t3.cli].filter(Boolean).join(" · ") : `Installed${t3.version ? ` · version ${t3.version}` : ""}`,
    });
  } else {
    steps.push({
      n: 1,
      status: "todo",
      title: "Install T3 Code",
      state: "Not found on this computer",
      card: `<p>T3 Code runs the coding agents on this computer. Prompt Factory installs it with the official installer from t3.codes.${WEB ? ` ${SU_WINDOW_ONLY}` : ""}</p>
        <div class="step-acts">${WEB ? "" : suBtn("install", "Install T3 Code", { kind: "primary", icon: "download" })}<button type="button" class="btn ghost sm" data-url="${esc(
          st.downloadPage
        )}">Download page${ic("external")}</button></div>
        ${suCmd(st.installCommand, "Runs")}
        <div class="su-install-slot"></div>`,
    });
  }

  // 2. Run T3 Code: the background service, or the T3 Code app.
  if (t3.running) {
    const tools =
      settings && !WEB
        ? t3.service
          ? `<div class="step-acts">${suBtn("service-restart", "Restart", { icon: "refresh" })}${suBtn("service-uninstall", "Stop and remove the service", { kind: "ghost" })}</div>`
          : t3.serviceSupported
            ? `<p>The background service starts T3 Code each time you log in, also when the T3 Code app is closed.</p><div class="step-acts">${suBtn("service-install", "Install the service", { icon: "play" })}</div>`
            : ""
        : "";
    steps.push({
      n: 2,
      status: "done",
      title: settings ? "Background service" : "Start T3 Code in the background",
      state: t3.service ? "Running · starts when you log in" : "Running in the T3 Code app",
      card: tools,
    });
  } else if (!t3.installed) {
    steps.push({ n: 2, status: "wait", title: "Start T3 Code in the background", state: "After step 1" });
  } else {
    const fix = t3.service
      ? `<p>The T3 Code background service is installed, but T3 Code does not run. Restart the service, or open the T3 Code app.</p>
         <div class="step-acts">${WEB ? "" : suBtn("service-restart", "Restart T3 Code", { kind: "primary", icon: "refresh" })}</div>${suCmd("t3 service restart")}`
      : t3.serviceSupported
        ? `<p>T3 Code must run so that agents can start. Prompt Factory installs T3 Code as a background service: it starts now and each time you log in.</p>
           <div class="step-acts">${WEB ? "" : suBtn("service-install", "Start T3 Code", { kind: "primary", icon: "play" })}</div>${suCmd("t3 service install")}`
        : `<p>Open the T3 Code app. This system has no T3 Code background service.</p>`;
    steps.push({
      n: 2,
      status: t3.service ? "warn" : "todo",
      title: settings ? "Background service" : "Start T3 Code in the background",
      state: t3.service ? "Installed, but not running" : "Not running",
      card: fix + (WEB ? `<p>${SU_WINDOW_ONLY}</p>` : ""),
    });
  }

  // 3. An agent that is signed in.
  const agentsCard = `<p>T3 Code needs one coding agent that is installed and signed in. The sign-in opens your browser.</p>${suAgentRows(st)}
    <div class="step-acts">${suBtn("check", "Check again", { kind: "ghost", icon: "refresh" })}</div>`;
  if (ready.length) {
    const others = st.agents.filter((a) => !ready.includes(a));
    steps.push({
      n: 3,
      status: "done",
      title: settings ? "Agents" : "Sign in to an agent",
      state: [`${ready.map((a) => a.name).join(", ")} ${ready.length === 1 ? "is" : "are"} ready`, settings && others.length ? `${others.map((a) => a.name).join(", ")}: not ready` : ""]
        .filter(Boolean)
        .join(" · "),
      card: settings ? agentsCard : "",
    });
  } else if (!t3.running && !settings) {
    steps.push({ n: 3, status: "wait", title: "Sign in to an agent", state: "After step 2" });
  } else {
    steps.push({ n: 3, status: "todo", title: settings ? "Agents" : "Sign in to an agent", state: "No agent is ready", card: agentsCard });
  }

  // 4. Repositories as T3 Code projects.
  const reposCard = (text) =>
    `${text ? `<p>${text}</p>` : ""}<div class="step-acts">${WEB ? "" : suBtn("repos", "Add a folder of repositories…", { kind: text ? "primary" : "outline", icon: "folder" })}</div>${
      WEB ? `<p>${SU_WINDOW_ONLY}</p>` : ""
    }<div class="su-repos-slot"></div>`;
  if (st.projects > 0) {
    steps.push({
      n: 4,
      status: "done",
      title: settings ? "Repositories" : "Add your repositories",
      state: `${st.projects} T3 Code project${st.projects === 1 ? "" : "s"}`,
      card: settings ? reposCard("") : "",
    });
  } else if (!t3.running) {
    steps.push({ n: 4, status: "wait", title: "Add your repositories", state: "After step 2" });
  } else {
    steps.push({
      n: 4,
      status: "todo",
      title: settings ? "Repositories" : "Add your repositories",
      state: "T3 Code has no projects",
      card: reposCard("The agent finds the repository of a ticket in your T3 Code projects. Choose the folder that has your repositories."),
    });
  }

  if (settings) {
    for (const s of steps) if (s.status === "todo") s.status = "now";
    return steps;
  }
  // The first step to do is the current one. Other open steps show their
  // tools only when the user opens them.
  const first = steps.find((s) => s.status === "todo" || s.status === "warn");
  for (const s of steps) {
    if (s === first) {
      if (s.status === "todo") s.status = "now";
    } else if (s.status === "todo" || s.status === "warn") {
      if (setupUi.open === s.n) {
        if (s.status === "todo") s.status = "now";
      } else {
        s.card = "";
        s.openable = true;
      }
    }
  }
  return steps;
}

// ------------------------------------------------------------ first run

function renderSetup() {
  setupUi.rerender = renderSetup;
  if (!setupUi.state && !setupUi.loading && !setupUi.error) refreshSetup();
  else if (setupUi.state && !setupUi.loading && setupUi.loadedFor !== suFacts()) refreshSetup();
  const list = $("#su-steps");
  const st = setupUi.state;
  let html;
  if (!st) {
    html = setupUi.error
      ? `<li><div class="alert error">${ic("alert")}<div class="alert-body"><b>Prompt Factory cannot check the setup</b>${esc(setupUi.error)}<div class="alert-acts">${suBtn("check", "Check again", {
          icon: "refresh",
        })}</div></div></div></li>`
      : `<li class="su-live">${spinner()}Checking this computer…</li>`;
  } else {
    html = suSteps(st).map(suStepHtml).join("");
  }
  if (list.dataset.html !== html) {
    list.innerHTML = html;
    list.dataset.html = html;
  }

  // Step 5: where the tickets come from. Its form is static, in index.html.
  const before = st ? suSteps(st) : [];
  const earlierOpen = !st || before.some((s) => s.status !== "done");
  const done = snap.board;
  const showForm = !done && (setupUi.jiraOpen || !earlierOpen);
  const li = $("#su-tickets");
  li.className = `su su-end ${done ? "done" : showForm ? "now" : ""}`;
  li.querySelector(".step-dot").innerHTML = done ? ic("check") : "5";
  $("#su-tickets-state").textContent = done
    ? snap.connected
      ? `Jira · ${String(snap.config.jira.site || "").replace(/^https?:\/\//, "")}`
      : "Local tasks"
    : "Jira, or tasks that you make here";
  $("#connect-form").classList.toggle("hidden", !showForm);
  $("#su-tickets-pick").classList.toggle("hidden", done || showForm);

  // With a ticket source, the checklist shows only because T3 Code is missing.
  $("#su-skip").textContent = done ? "Open the board" : "Skip for now";
}

$("#su-jira-open").addEventListener("click", () => {
  setupUi.jiraOpen = true;
  renderSetup();
  $("#c-site").focus();
});
$("#su-local").addEventListener("click", () => $("#c-local").click());
$("#su-skip").addEventListener("click", async () => {
  const btn = $("#su-skip");
  btn.disabled = true;
  try {
    // The board needs a ticket source: skipping uses local tasks.
    if (!snap.board) applySnapshot(await invoke("use_without_jira"));
    applySnapshot(await invoke("setup_skip", { skipped: true }));
  } catch (err) {
    toast("Could not open the board", err, "error");
  } finally {
    btn.disabled = false;
  }
});

// Back in the window: the user can have signed in or installed something.
let suFocusAt = 0;
window.addEventListener("focus", () => {
  const visible = !$("#connect-view").classList.contains("hidden") || suInSettings();
  if (!visible || Date.now() - suFocusAt < 3000) return;
  suFocusAt = Date.now();
  refreshSetup();
});

// ------------------------------------------------------------ actions

document.addEventListener("click", async (e) => {
  const copy = e.target.closest("[data-su-copy]");
  if (copy) return copyText(copy.dataset.suCopy, "Command copied");
  if (e.target.closest("[data-open-setup]")) return openSettings("setup");
  const start = e.target.closest("[data-t3-start]");
  if (start) return startT3FromBanner(start);
  const b = e.target.closest("[data-su]");
  if (!b || b.disabled) return;
  const act = b.dataset.su;
  if (act === "open-step") {
    setupUi.open = Number(b.dataset.n);
    return setupUi.rerender?.();
  }
  if (act === "check") return refreshSetup();
  if (act === "install") return openInstall(b);
  if (act === "repos") return openRepos(b);
  if (act.startsWith("service-")) return runService(act.slice(8));
  if (act.startsWith("terminal-")) return openSignIn(b.dataset.agent, act);
  if (act === "doctor-check") return runDoctor(false);
  if (act === "doctor-fix") return runDoctor(true);
});

async function suBusy(key, fn) {
  setupUi.busy[key] = true;
  setupUi.rerender?.();
  try {
    return await fn();
  } finally {
    delete setupUi.busy[key];
    setupUi.rerender?.();
  }
}

async function runService(action) {
  if (action === "uninstall") {
    const ok = await confirmDialog({
      title: "Stop and remove the T3 Code service?",
      text: "T3 Code stops, and does not start when you log in. Agents cannot start until T3 Code runs again. You can open the T3 Code app, or install the service again here.",
      ok: "Stop and remove",
      danger: true,
    });
    if (!ok) return;
  }
  await suBusy(`service-${action}`, async () => {
    try {
      await invoke("setup_service", { action });
      const done = { install: "T3 Code runs in the background", restart: "T3 Code restarted", uninstall: "The T3 Code service is removed" }[action];
      toast(done, action === "install" ? "It starts each time you log in." : "", "good");
    } catch (err) {
      toast(action === "uninstall" ? "Could not remove the service" : "Could not start T3 Code", err, "error");
    }
  });
  await refreshSetup();
}

async function startT3FromBanner(btn) {
  btn.disabled = true;
  btn.innerHTML = `${spinner()}Starting…`;
  try {
    const st = setupUi.state && !setupUi.loading ? setupUi.state : (await refreshSetup(), setupUi.state);
    if (st?.t3 && !st.t3.serviceSupported) {
      toast("Open the T3 Code app", "This system has no T3 Code background service.", "warn");
      return;
    }
    await invoke("setup_service", { action: st?.t3?.service ? "restart" : "install" });
    toast("T3 Code runs", st?.t3?.service ? "" : "It runs in the background and starts each time you log in.", "good");
  } catch (err) {
    toast("Could not start T3 Code", err, "error");
  } finally {
    render();
  }
}

async function openSignIn(agent, key) {
  await suBusy(key, async () => {
    try {
      await invoke("setup_open_terminal", { agent });
      toast("Sign in in the terminal", "Then come back here. Prompt Factory checks again.", "");
    } catch (err) {
      toast("Could not open a terminal", err, "warn");
    }
  });
}

// ------------------------------------------------------------ install T3 Code

/**
 * Runs the installer and shows its output. On the first screen it opens a
 * dialog; in Settings the output shows in step 1.
 */
async function openInstall() {
  const inSettings = suInSettings();
  let root;
  if (inSettings) {
    root = $("#s-main .su-install-slot");
    if (!root) return;
  } else {
    const modal = openModal(`<div class="mh sep"><div><h2>Install T3 Code</h2><p>Prompt Factory runs the official T3 Code installer. This can take a minute.</p></div><button class="btn ghost-muted icon-sm" data-close aria-label="Close">${ic(
      "x"
    )}</button></div>
      <div class="mb su-install-slot"></div>
      <div class="mf"><span class="spacer"></span><button class="btn ghost" data-inst-cancel>Stop</button><button class="btn primary hidden" data-inst-done>${ic("check")}Done</button></div>`);
    root = $(".su-install-slot", modal);
    $("[data-close]", modal).onclick = () => closeModal();
    $("[data-inst-done]", modal).onclick = () => closeModal(true);
    $("[data-inst-cancel]", modal).onclick = (e) => {
      if (e.currentTarget.dataset.closes) return closeModal(true);
      invoke("setup_cancel_install").catch(() => {});
    };
  }
  root.innerHTML = `<pre class="su-log" aria-live="polite"><span class="cmdl">$ ${esc(setupUi.state?.installCommand || "")}</span>
<span data-lines></span><div class="su-live" data-live>${spinner()}<span>Installing · 0:00</span></div></pre>`;
  const lines = $("[data-lines]", root);
  const live = $("[data-live]", root);
  const log = $(".su-log", root);
  const t0 = Date.now();
  const tick = setInterval(() => {
    const s = Math.floor((Date.now() - t0) / 1000);
    live.lastElementChild.textContent = `Installing · ${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }, 1000);
  const unlisten = await T.event.listen("setup-log", (ev) => {
    const { text, err } = ev.payload;
    const el = document.createElement("span");
    // Installers also print progress on stderr: only real warnings get the color.
    if (err && /^\s*(error|warning|warn|fatal)\b/i.test(text)) el.className = "errl";
    el.textContent = text + "\n";
    lines.appendChild(el);
    log.scrollTop = log.scrollHeight;
  });
  setupUi.busy.install = true;
  setupUi.rerender?.();
  let ok = false;
  try {
    const cli = await invoke("setup_install");
    ok = true;
    live.innerHTML = `${ic("checkCircle")}<span>T3 Code is installed: ${esc(cli)}</span>`;
    toast("T3 Code is installed", "Next: start it in the background.", "good");
  } catch (err) {
    live.innerHTML = `${ic("alert")}<span>${esc(err)}</span>`;
    live.classList.add("errl");
  } finally {
    clearInterval(tick);
    unlisten();
    delete setupUi.busy.install;
  }
  const modal = $("#modal-root .modal");
  if (modal && !inSettings) {
    // Success: Done. Failure: Close.
    $("[data-inst-done]", modal)?.classList.toggle("hidden", !ok);
    const c = $("[data-inst-cancel]", modal);
    if (c) {
      c.dataset.closes = "1";
      c.textContent = "Close";
      c.classList.toggle("hidden", ok);
    }
    (ok ? $("[data-inst-done]", modal) : c)?.focus();
  }
  await refreshSetup();
}

// ------------------------------------------------------------ repositories

/** Chooses a folder, finds the git repositories in it, and adds them as T3 Code projects. */
async function openRepos() {
  const inSettings = suInSettings();
  let body, foot, close;
  if (inSettings) {
    const slot = $("#s-main .su-repos-slot");
    if (!slot) return;
    slot.innerHTML = `<div class="su-inline"><div data-rb></div><div class="step-acts" data-rf></div></div>`;
    body = $("[data-rb]", slot);
    foot = $("[data-rf]", slot);
    close = () => (slot.innerHTML = "");
  } else {
    const modal = openModal(
      `<div class="mh sep"><div><h2>Add repositories to T3 Code</h2><p>Each repository becomes a T3 Code project. Agents can then work in it.</p></div><button class="btn ghost-muted icon-sm" data-close aria-label="Close">${ic(
        "x"
      )}</button></div><div class="mb" data-rb></div><div class="mf" data-rf></div>`
    );
    body = $("[data-rb]", modal);
    foot = $("[data-rf]", modal);
    close = () => closeModal(true);
    $("[data-close]", modal).onclick = () => closeModal(true);
  }
  const st = { folder: "", repos: null, scanning: false, error: "", picked: new Set(), adding: false };
  body.innerHTML = `<div class="field"><label for="su-folder">Folder</label>
      <div class="repo-folder"><input class="input mono" id="su-folder" spellcheck="false" placeholder="~/code"><button type="button" class="btn outline" data-pick>${ic("folder")}Choose…</button></div>
      <p class="help" data-found></p></div>
    <div data-list></div>
    <div class="alert error hidden" data-err role="alert" style="white-space: pre-line"></div>`;
  const input = $("#su-folder", body);

  const draw = () => {
    const found = $("[data-found]", body);
    const list = $("[data-list]", body);
    if (st.scanning) {
      found.innerHTML = `${spinner()} Prompt Factory looks for git repositories…`;
    } else if (st.repos) {
      found.textContent = st.repos.length
        ? `Prompt Factory found ${st.repos.length} git repositor${st.repos.length === 1 ? "y" : "ies"} in this folder and the folders under it.`
        : "";
    } else found.textContent = "";
    if (!st.repos) list.innerHTML = "";
    else if (!st.repos.length) list.innerHTML = `<div class="repo-list"><div class="repo-empty">No git repositories in this folder. Choose the folder that has your repositories.</div></div>`;
    else
      list.innerHTML = `<div class="repo-list">${st.repos
        .map(
          (r, i) =>
            `<label class="repo ${r.project ? "dim" : ""}"><input type="checkbox" data-i="${i}" ${r.project ? "disabled" : st.picked.has(r.path) ? "checked" : ""}><span class="min0"><span class="rn">${esc(
              r.name
            )}</span><span class="rp">${esc(r.display)}</span></span>${
              r.project ? `<span class="badge outline">Already a project</span>` : `<span class="rr">${esc(r.remote || "No remote")}</span>`
            }</label>`
        )
        .join("")}</div>`;
    const err = $("[data-err]", body);
    err.textContent = st.error;
    err.classList.toggle("hidden", !st.error);
    const n = st.picked.size;
    foot.innerHTML = `<span class="note">${n ? `T3 Code gets ${n} project${n === 1 ? "" : "s"}.` : ""}</span><span class="spacer"></span><button type="button" class="btn ghost ${inSettings ? "sm" : ""}" data-cancel>Cancel</button><button type="button" class="btn primary ${
      inSettings ? "sm" : ""
    }" data-add ${n && !st.adding ? "" : "disabled"}>${st.adding ? spinner() : ic("plus")}Add ${n || ""} project${n === 1 ? "" : "s"}</button>`;
    $("[data-cancel]", foot).onclick = close;
    $("[data-add]", foot).onclick = add;
  };

  const scan = async ({ again = false, keep = null } = {}) => {
    const folder = input.value.trim();
    if (!folder || (folder === st.folder && !again)) return;
    st.folder = folder;
    st.scanning = true;
    st.error = "";
    draw();
    try {
      const repos = await invoke("setup_scan", { folder });
      if (st.folder !== folder) return;
      st.repos = repos;
      // A repository with a remote is checked first; a folder with no remote is often a test.
      st.picked = new Set(repos.filter((r) => !r.project && (keep ? keep.has(r.path) : r.remote)).map((r) => r.path));
    } catch (err) {
      if (st.folder !== folder) return;
      st.repos = null;
      st.picked.clear();
      st.error = String(err);
    } finally {
      if (st.folder === folder) st.scanning = false;
      draw();
    }
  };

  async function add() {
    st.adding = true;
    st.error = "";
    draw();
    try {
      const res = await invoke("setup_add_projects", { paths: [...st.picked] });
      if (res.added.length) toast(`T3 Code has ${res.added.length} new project${res.added.length === 1 ? "" : "s"}`, res.added.join(", "), "good");
      if (res.failed.length) {
        const error = `T3 Code did not add ${res.failed.length === 1 ? "this folder" : "these folders"}:\n${res.failed.join("\n")}`;
        // Check the folder again: the added ones are projects now. The failed ones stay checked.
        const failed = new Set(res.failed.map((f) => f.split(": ")[0]));
        const keep = new Set(st.repos.filter((r) => failed.has(r.display)).map((r) => r.path));
        st.adding = false;
        await scan({ again: true, keep });
        st.error = error;
        draw();
      } else {
        close();
      }
    } catch (err) {
      st.error = String(err);
      st.adding = false;
      draw();
    }
    refreshSetup();
  }

  body.addEventListener("change", (e) => {
    const cb = e.target.closest("input[data-i]");
    if (!cb) return;
    const r = st.repos[Number(cb.dataset.i)];
    if (cb.checked) st.picked.add(r.path);
    else st.picked.delete(r.path);
    draw();
  });
  let deb = 0;
  input.addEventListener("input", () => {
    clearTimeout(deb);
    deb = setTimeout(scan, 500);
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      clearTimeout(deb);
      scan();
    }
  });
  $("[data-pick]", body).onclick = async () => {
    try {
      const picked = await invoke("setup_pick_folder", { start: input.value });
      if (picked) {
        input.value = picked;
        scan();
      }
    } catch (err) {
      toast("Could not open the folder dialog", err, "warn");
    }
  };
  draw();
  input.value = await invoke("setup_guess_folder").catch(() => "~");
  input.focus();
  scan();
}

// ------------------------------------------------------------ Settings → Setup

/** Settings → Setup. `alive`: false when the user went to another page. */
async function showSetupPage(main, alive) {
    const page = { doctor: null, doctorBusy: false, doctorFixed: false };
  const draw = () => {
    if (!alive() || !main.isConnected) {
      if (setupUi.rerender === draw) setupUi.rerender = null;
      return;
    }
    const st = setupUi.state;
    // Keep an open repository list or install log when the steps draw again.
    const keep = [...main.querySelectorAll(".su-repos-slot, .su-install-slot")].filter((el) => el.childElementCount);
    let steps;
    if (!st) {
      steps = setupUi.error
        ? `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Prompt Factory cannot check the setup</b>${esc(setupUi.error)}</div></div>`
        : `<div class="su-live">${spinner()}Checking this computer…</div>`;
    } else {
      const list = suSteps(st, { settings: true });
      list.push({
        n: 5,
        status: snap.board ? "done" : "now",
        title: "Tickets",
        state: snap.connected ? `Jira · ${String(snap.config.jira.site || "").replace(/^https?:\/\//, "")}` : snap.board ? "Local tasks · connect Jira on the Jira page" : "No ticket source",
      });
      steps = `<ol class="su-list set-steps">${list.map(suStepHtml).join("")}</ol>`;
    }
    const doctor = st?.t3.installed
      ? `<div class="su-doctor"><div class="sec-h">${ic("shield")}Repair</div>
          <p class="help" style="margin:0">T3 Code doctor checks the T3 Code data folder. First it only shows what it would repair.</p>
          ${
            WEB
              ? `<p class="help" style="margin:0">${SU_WINDOW_ONLY}</p>`
              : `<div class="step-acts">${
                  page.doctorBusy === "check"
                    ? `<button class="btn outline sm" disabled>${spinner()}Checking…</button>`
                    : `<button type="button" class="btn outline sm" data-su="doctor-check" ${page.doctorBusy ? "disabled" : ""}>${ic("refresh")}Check for problems</button>`
                }${
                  page.doctor && !page.doctorFixed
                    ? page.doctorBusy === "fix"
                      ? `<button class="btn primary sm" disabled>${spinner()}Repairing…</button>`
                      : `<button type="button" class="btn primary sm" data-su="doctor-fix" ${page.doctorBusy ? "disabled" : ""}>${ic("shield")}Repair</button>`
                    : ""
                }</div>`
          }
          ${page.doctor ? `<pre class="su-log">${esc(page.doctor)}</pre>` : ""}
        </div>`
      : "";
    main.innerHTML = `<div><h3>Setup</h3><p class="d">Prompt Factory checks these when you open this page.${
      setupUi.loading && st ? ` ${spinner()}` : ""
    }</p></div>${steps}${doctor}`;
    for (const el of keep) {
      const cls = el.classList.contains("su-repos-slot") ? ".su-repos-slot" : ".su-install-slot";
      main.querySelector(cls)?.replaceWith(el);
    }
  };
  setupUi.rerender = draw;
  ui.runDoctor = async (fix) => {
    if (fix) {
      const ok = await confirmDialog({
        title: "Repair the T3 Code data folder?",
        text: "T3 Code doctor applies the repairs it showed. It can pause and restart the background service.",
        ok: "Repair",
      });
      if (!ok) return;
    }
    page.doctorBusy = fix ? "fix" : "check";
    draw();
    try {
      page.doctor = (await invoke("setup_doctor", { fix })).trim() || (fix ? "Done." : "No problems found.");
      page.doctorFixed = fix;
      if (fix) toast("T3 Code doctor finished", "", "good");
    } catch (err) {
      page.doctor = String(err);
    } finally {
      page.doctorBusy = false;
      draw();
    }
    if (fix) refreshSetup();
  };
  draw();
  await refreshSetup();
}

function runDoctor(fix) {
  return ui.runDoctor?.(fix);
}
