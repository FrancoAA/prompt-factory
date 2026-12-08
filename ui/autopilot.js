// Autopilot: the button in the top bar, its panel, the full log, and
// Settings → Autopilot. The backend is src/autopilot.rs.
// Loaded after app.js; uses its helpers (invoke, openModal, esc, ic, toast…).

const apUi = { open: false };

/** What each preset switches on. The other settings stay as they are. */
const AP_PRESETS = {
  assist: { title: "Assist", text: "You start each ticket. As before.", pickUp: false, qaFail: "stop", retries: 0, fixPipeline: false, fixConflicts: false, questions: "wait" },
  supervised: { title: "Supervised", text: "Tickets flow. You answer questions and merge.", pickUp: true, qaFail: "lane", retries: 2, fixPipeline: true, fixConflicts: true, questions: "wait" },
  full: { title: "Full", text: "A stand-in also answers questions. You merge.", pickUp: true, qaFail: "lane", retries: 2, fixPipeline: true, fixConflicts: true, questions: "standin" },
};
// Merges are not here: the "Merge when approved" lane step does them (Settings → Lanes).

/** A lane for cards that QA failed: a lane named like "Blocked" that starts nothing. */
function apGuessLane(cfg) {
  const lanes = cfg.lanes || [];
  const hit = lanes.find((l) => /block|rework|stuck|hold|needs/i.test(l.name) && !(l.actions || []).some((a) => a.action === "startAgent" || a.action === "startQa"));
  return hit?.id || "";
}

function apApplyPreset(cfg, name) {
  const p = AP_PRESETS[name];
  const ap = cfg.autopilot;
  ap.preset = name;
  ap.pickUp = p.pickUp;
  ap.retries = p.retries;
  ap.fixPipeline = p.fixPipeline;
  ap.fixConflicts = p.fixConflicts;
  ap.questions = p.questions;
  if (p.qaFail === "lane") {
    ap.qaFailLane = cfg.lanes.some((l) => l.id === ap.qaFailLane) ? ap.qaFailLane : apGuessLane(cfg);
    ap.qaFail = ap.qaFailLane ? "lane" : "stop";
  } else ap.qaFail = "stop";
}

/** The differences from the chosen preset, in words. */
function apChanges(cfg) {
  const ap = cfg.autopilot;
  const p = AP_PRESETS[ap.preset] || AP_PRESETS.assist;
  const out = [];
  if (ap.pickUp !== p.pickUp) out.push(ap.pickUp ? "starts tickets" : "starts no tickets");
  if (ap.qaFail !== p.qaFail) out.push(ap.qaFail === "lane" ? "moves cards after failed QA" : "does not move cards after failed QA");
  if ((ap.retries > 0) !== (p.retries > 0)) out.push(ap.retries > 0 ? "tries failed runs again" : "does not try failed runs again");
  else if (ap.retries !== p.retries) out.push(`tries ${ap.retries} time${ap.retries === 1 ? "" : "s"}, not ${p.retries}`);
  if (!!ap.fixPipeline !== p.fixPipeline) out.push(ap.fixPipeline ? "fixes failed pipelines" : "does not fix failed pipelines");
  if (!!ap.fixConflicts !== p.fixConflicts) out.push(ap.fixConflicts ? "fixes merge conflicts" : "does not fix merge conflicts");
  if ((ap.questions || "wait") !== p.questions) out.push(ap.questions === "standin" ? "lets a stand-in answer questions" : "leaves questions to you");
  return out;
}

// ------------------------------------------------------------ top bar

const AP_LOG_ICON = { start: ["run", "play"], retry: ["", "refresh"], move: ["wait", "arrowRight"], error: ["fail", "alert"], pause: ["", "pause"], fix: ["run", "gitMerge"], stop: ["wait", "alert"], answer: ["run", "message"], ask: ["wait", "help"], merge: ["pass", "gitMerge"], mark: ["run", "pilot"] };

function apPillHtml(st, ap) {
  const agents = `<span class="dim">· ${st.working} of ${st.maxAgents} agent${st.maxAgents === 1 ? "" : "s"}</span>`;
  switch (st.state) {
    case "paused":
      return { cls: "paused", html: `${ic("pause")}Autopilot paused` };
    case "hours":
      return { cls: "paused", html: `${ic("clock")}Autopilot<span class="dim">· ${esc(st.hoursNote.toLowerCase())}</span>` };
    case "budget":
      return { cls: "waits", html: `${ic("wallet")}Autopilot waits<span class="dim">· budget used</span>` };
    case "t3":
      return { cls: "waits", html: `${ic("alert")}Autopilot waits<span class="dim">· T3 Code is not running</span>` };
    default:
      return { cls: "on", html: `${ic("pilot")}Autopilot${ap.pickUp ? agents : ""}` };
  }
}

/** Draws the button (and the open panel). renderShell calls it. */
function renderAutopilot() {
  const slot = $("#ap-slot");
  if (!slot) return;
  const st = snap.autopilot?.[curBoard().id];
  if (!st || st.state === "off") {
    slot.innerHTML = "";
    apClose();
    return;
  }
  const { cls, html } = apPillHtml(st, curBoard().autopilot || {});
  const btn = `<button type="button" class="ap-pill ${cls}" id="ap-btn" aria-haspopup="dialog" aria-expanded="${apUi.open}" title="Autopilot">${html}</button>`;
  if (slot.dataset.html !== btn) {
    slot.innerHTML = btn;
    slot.dataset.html = btn;
  }
  if (apUi.open) apDrawPanel();
}

function apClose() {
  apUi.open = false;
  $("#ap-pop")?.remove();
  $("#ap-btn")?.setAttribute("aria-expanded", "false");
}

function apDrawPanel() {
  const st = snap.autopilot?.[curBoard().id];
  const ap = curBoard().autopilot || {};
  if (!st) return apClose();
  let pop = $("#ap-pop");
  if (!pop) {
    pop = document.createElement("div");
    pop.id = "ap-pop";
    pop.className = "ap-pop";
    pop.setAttribute("role", "dialog");
    pop.setAttribute("aria-label", "Autopilot");
    document.body.appendChild(pop);
  }
  const r = $("#ap-btn").getBoundingClientRect();
  const w = Math.min(400, window.innerWidth - 24);
  pop.style.width = `${w}px`;
  pop.style.top = `${r.bottom + 6}px`;
  pop.style.left = `${Math.max(12, Math.min(r.right - w, window.innerWidth - w - 12))}px`;

  const title = { on: "Autopilot is on", paused: "Autopilot is paused", hours: "Outside the working hours", t3: "Waits for T3 Code", budget: "The daily budget is used", agents: "All agent slots are in use" }[st.state] || "Autopilot";
  const meta = [];
  if (ap.pickUp) meta.push(`${ic("bot")}${st.working} of ${st.maxAgents} agent${st.maxAgents === 1 ? "" : "s"}`);
  if (st.budget > 0) meta.push(`${ic("wallet")}${st.spent == null ? "Counting the cost…" : `${fmtCost(st.spent)} of ${fmtCost(st.budget)} today`}`);
  if (st.hoursNote) meta.push(`${ic("clock")}${esc(st.hoursNote)}`);
  const pct = st.budget > 0 && st.spent != null ? Math.min(100, (st.spent / st.budget) * 100) : null;
  const preset = `${AP_PRESETS[ap.preset]?.title || "Assist"}${apChanges(curBoard()).length ? " · changed" : ""}`;

  const row = (n, x) =>
    `<button type="button" class="ap-qr ${x.reason ? "skip" : ""}" data-ap-open="${esc(x.key)}" title="${esc(x.reason || x.summary)}"><span class="n">${n}</span><span class="k">${esc(x.key)}</span><span class="t">${esc(
      x.summary
    )}</span>${x.marked && !x.reason ? `<span class="sub ready" title="Ready for Autopilot">${ic("pilot")}Ready</span>` : `<span class="sub">${esc(x.reason ? x.reason : x.priority)}</span>`}</button>`;
  // Only the "Only tickets with" rules stop it: a mark lets Autopilot take it.
  const q = (n, x) =>
    x.markable
      ? `<div class="ap-qrow">${row(n, x)}<button type="button" class="btn outline xs ap-mk" data-ap-ready="${esc(x.key)}" title="Ready for Autopilot: Autopilot starts it when an agent slot is free">${ic("pilot")}Ready</button></div>`
      : row(n, x);
  // Autopilot starts only the tickets that the board filters show.
  const hidden = st.hidden
    ? `<p class="help ap-hidden">${ic("filter")}${st.hidden === 1 ? "1 ticket" : `${st.hidden} tickets`} in this lane ${st.hidden === 1 ? "is" : "are"} hidden by the filters. Autopilot does not start ${st.hidden === 1 ? "it" : "them"}.</p>`
    : "";
  const next = ap.pickUp
    ? `<section><div class="ap-lbl">Next in ${esc(laneName(ap.fromLane) || "the first lane")}</div><div class="ap-q">${
        st.next.length || st.skipped.length
          ? st.next.map((x, i) => q(i + 1, x)).join("") + st.skipped.slice(0, 3).map((x) => q("", x)).join("")
          : `<p class="help" style="margin:0">${st.hidden ? "No ticket that the filters show waits in this lane." : "No ticket waits in this lane."}</p>`
      }</div>${hidden}</section>`
    : "";
  const log = st.log.length
    ? st.log
        .map((e) => {
          const [tone, icon] = AP_LOG_ICON[e.kind] || ["", "info"];
          return `<div class="ap-lr"><span class="ic ${tone}">${ic(icon)}</span><div>${esc(e.text)}${e.detail ? `<div class="sub">${esc(clip(e.detail, 90))}</div>` : ""}</div><span class="when">${clock(e.at)}</span></div>`;
        })
        .join("")
    : `<p class="help" style="margin:0">Nothing yet. Each step Autopilot does shows here and on the card.</p>`;
  const html = `
    <section><div class="ap-hd">${ic({ paused: "pause", hours: "clock", budget: "wallet", t3: "alert" }[st.state] || "pilot")}<b>${title}</b><span class="badge outline">${esc(preset)}</span><input type="checkbox" class="switch" id="ap-switch" aria-label="Autopilot on" ${st.state === "paused" ? "" : "checked"}></div>
      ${meta.length ? `<div class="ap-meta">${meta.map((m) => `<span>${m}</span>`).join("")}</div>` : ""}
      ${pct != null ? `<div class="ap-meter ${pct >= 100 ? "full" : ""}"><i style="width:${pct.toFixed(1)}%"></i></div>` : ""}</section>
    ${next}
    <section><div class="ap-lbl">What it did</div><div class="ap-log">${log}</div></section>
    <div class="ap-foot"><button type="button" class="btn outline sm" id="ap-pause">${st.state === "paused" ? `${ic("play")}Start again` : `${ic("pause")}Pause`}</button><span class="spacer"></span><button type="button" class="btn ghost sm" id="ap-full">Full log</button><button type="button" class="btn ghost sm" id="ap-settings">${ic(
      "settings"
    )}Settings</button></div>`;
  if (pop.dataset.html !== html) {
    pop.innerHTML = html;
    pop.dataset.html = html;
  }
}

const laneName = (id) => (lanes().find((l) => l.id === id) || lanes()[0])?.name || "";

async function apSetPaused(paused) {
  try {
    applySnapshot(await invoke("autopilot_pause", { paused }));
    const on = boards().length > 1 ? ` on ${curBoard().name}` : "";
    toast(paused ? `Autopilot paused${on}` : `Autopilot is on${on}`, paused ? "Agents that work now continue." : "", paused ? "" : "good");
  } catch (err) {
    toast("Could not change Autopilot", err, "error");
  }
}

document.addEventListener("click", (e) => {
  if (e.target.closest("#ap-btn")) {
    apUi.open = !apUi.open;
    if (apUi.open) {
      $("#ap-btn").setAttribute("aria-expanded", "true");
      apDrawPanel();
    } else apClose();
    return;
  }
  const pop = e.target.closest("#ap-pop");
  if (!pop) {
    if (apUi.open) apClose();
    return;
  }
  if (e.target.closest("#ap-pause")) return apSetPaused(snap.autopilot?.[curBoard().id]?.state !== "paused");
  if (e.target.closest("#ap-settings")) {
    apClose();
    return openSettings("autopilot");
  }
  if (e.target.closest("#ap-full")) {
    apClose();
    return openAutopilotLog();
  }
  const mk = e.target.closest("[data-ap-ready]");
  if (mk) {
    const key = mk.dataset.apReady;
    return act(() => invoke("autopilot_ready", { key, ready: true }), { ok: `${key} is ready for Autopilot`, err: "Could not change the mark", btn: mk });
  }
  const open = e.target.closest("[data-ap-open]");
  if (open) {
    apClose();
    openTicket(open.dataset.apOpen);
  }
});
document.addEventListener("change", (e) => {
  if (e.target.id === "ap-switch") apSetPaused(!e.target.checked);
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && apUi.open) {
    apClose();
    $("#ap-btn")?.focus();
  }
});
window.addEventListener("resize", () => apUi.open && apDrawPanel());

async function openAutopilotLog() {
  const modal = openModal(
    `${modalHead("Autopilot log", "Each step Autopilot did, newest first. Prompt Factory keeps the last 300.")}<div class="mb" id="ap-log-body"><div class="su-live">${spinner()}Loading…</div></div>`,
    { wide: true }
  );
  $("[data-close]", modal).onclick = () => closeModal();
  let list;
  try {
    list = await invoke("autopilot_log");
  } catch (err) {
    $("#ap-log-body", modal).innerHTML = errorHtml(err);
    return;
  }
  $("#ap-log-body", modal).innerHTML = list.length
    ? `<div class="ap-log ap-log-full">${list
        .map((e) => {
          const [tone, icon] = AP_LOG_ICON[e.kind] || ["", "info"];
          const key = e.key ? `<button type="button" class="link-btn mono" data-log-key="${esc(e.key)}" data-log-board="${esc(e.board || "")}">${esc(e.key)}</button> · ` : "";
          const bd = boards().length > 1 && boardById(e.board);
          const where = bd ? `${esc(bd.name)} · ` : "";
          return `<div class="ap-lr"><span class="ic ${tone}">${ic(icon)}</span><div>${esc(e.text)}<div class="sub">${where}${key}${esc(e.detail)}</div></div><span class="when">${day(e.at)}</span></div>`;
        })
        .join("")}</div>`
    : `<p class="help">Nothing yet.</p>`;
  modal.addEventListener("click", (e) => {
    const k = e.target.closest("[data-log-key]");
    if (!k) return;
    closeModal(true);
    openTicket(k.dataset.logKey, k.dataset.logBoard || null);
  });
}

// ------------------------------------------------------------ Settings → Autopilot

const AP_FIELDS = [
  ["label", "Label"],
  ["type", "Type"],
  ["priority", "Priority"],
  ["component", "Component"],
  ["project", "Project"],
];

/** The values the board's tickets have for a rule field: the suggestions. */
function apKnownValues(field) {
  const vals = new Set();
  for (const t of boardTickets()) {
    if (field === "label") (t.labels || []).forEach((v) => vals.add(v));
    else if (field === "component") (t.components || []).forEach((v) => vals.add(v));
    else if (field === "type") t.issueType && vals.add(t.issueType);
    else if (field === "priority") t.priority && vals.add(t.priority);
    else if (field === "project") t.projectKey && vals.add(t.projectKey);
  }
  return [...vals].sort();
}

/**
 * Settings → Autopilot for board `b`. `cfg` is the settings dialog's copy
 * and `b` is a board in it: Save keeps them.
 * `changed` tells the dialog that the user changed something.
 */
function showAutopilotPage(main, cfg, b, changed) {
  b.autopilot ||= {};
  const ap = b.autopilot;
  const adding = { only: null, never: null }; // field of the open "Add a rule" form

  const sw = (key, on, label) => `<input type="checkbox" class="switch" data-apk="${key}" aria-label="${esc(label)}" ${on ? "checked" : ""}>`;
  const row = (title, help, ctl, cls = "") => `<div class="ap-row ${cls}"><div><b>${title}</b>${help ? `<p class="help">${help}</p>` : ""}</div><div class="ap-ctl">${ctl}</div></div>`;
  const seg = (key, opts, value) =>
    `<div class="seg ap-seg" role="radiogroup">${opts
      .map(([v, l]) => `<button type="button" role="radio" data-apseg="${key}" data-v="${v}" class="${value === v ? "on" : ""}" aria-checked="${value === v}">${l}</button>`)
      .join("")}</div>`;
  const laneSel = (key, value, label) =>
    `<select class="input" data-apk="${key}" aria-label="${esc(label)}" style="width:170px">${optionsHtml(
      b.lanes.map((l) => [l.id, esc(l.name)]),
      value
    )}</select>`;
  const num = (key, v, min, max, label, step = 1) =>
    `<input type="number" class="input" data-apk="${key}" value="${v}" min="${min}" max="${max}" step="${step}" aria-label="${esc(label)}">`;
  const times = () => {
    const out = [];
    for (let h = 0; h < 24; h++) for (const m of ["00", "30"]) out.push(`${String(h).padStart(2, "0")}:${m}`);
    return out;
  };
  const timeSel = (key, v, label) =>
    `<select class="input" data-apk="${key}" aria-label="${esc(label)}" style="width:86px">${times()
      .map((t) => `<option ${t === v ? "selected" : ""}>${t}</option>`)
      .join("")}</select>`;
  const rules = (kind) => {
    const list = ap[kind] || [];
    const chips = list
      .map(
        (r, i) =>
          `<span class="ap-chip">${ic("tag")}${esc(AP_FIELDS.find((f) => f[0] === r.field)?.[1] || r.field)}: ${esc(r.value)}<button type="button" class="btn ghost-muted xs" data-rule-del="${kind}" data-i="${i}" aria-label="Remove the rule ${esc(
            r.value
          )}">${ic("x")}</button></span>`
      )
      .join("");
    const f = adding[kind];
    const add = f
      ? `<span class="ap-rule-form"><select class="input" data-rule-field="${kind}" aria-label="Field">${optionsHtml(AP_FIELDS, f)}</select><input class="input" data-rule-value="${kind}" list="ap-vals-${kind}" placeholder="Value" aria-label="Value" spellcheck="false"><datalist id="ap-vals-${kind}">${apKnownValues(f)
          .map((v) => `<option value="${esc(v)}">`)
          .join("")}</datalist><button type="button" class="btn outline xs" data-rule-ok="${kind}">Add</button><button type="button" class="btn ghost-muted xs" data-rule-cancel="${kind}" aria-label="Cancel">${ic("x")}</button></span>`
      : `<button type="button" class="ap-chip add" data-rule-add="${kind}">${ic("plus")}Add a rule</button>`;
    return `<div class="ap-chips">${chips}${add}</div>`;
  };

  const draw = () => {
    const changes = apChanges(b);
    const presetName = AP_PRESETS[ap.preset]?.title || "Assist";
    const rounds = b.automation.maxRounds || 2;
    const st = snap.autopilot?.[b.id] || {};
    const agent = cfg.agents.implement;
    const agentText = esc(harnessLabel(agent) || "The default agent");
    main.innerHTML = `
      <div><h3>Autopilot</h3><p class="d">Autopilot does steps that wait for you. Each step it does goes on the card's timeline and in the Autopilot log. The Autopilot button in the top bar pauses it.</p>
        <div class="seg ap-presets" role="radiogroup" aria-label="Preset">${Object.entries(AP_PRESETS)
          .map(([k, p]) => `<button type="button" role="radio" data-preset="${k}" class="${ap.preset === k ? "on" : ""}" aria-checked="${ap.preset === k}"><b>${p.title}</b><span>${p.text}</span></button>`)
          .join("")}</div>
        <div class="ap-custom">${ic("sliders")}${
          changes.length ? `${presetName}, with ${changes.length === 1 ? "1 change" : `${changes.length} changes`}: Autopilot ${changes.join(", ")}.` : `${presetName}, as the preset sets it.`
        }</div>
      </div>
      <div class="ap-sec"><h3>Pick up tickets</h3>
        <div class="ap-rows">
          ${row("Start tickets without me", "When an agent slot is free, Autopilot starts the next ticket. It skips the start dialog: the agent finds the repository, with the agents of Settings → Agents, and QA checks the work.", sw("pickUp", ap.pickUp, "Start tickets without me"))}
          ${
            ap.pickUp
              ? `${row("From lane", "", laneSel("fromLane", ap.fromLane || b.lanes[0]?.id, "From lane"), "sub")}
                 ${row("Only tickets with", "Rules of one field are alternatives. Rules of different fields must all match.", rules("only"), "sub")}
                 ${row("Never tickets with", "", rules("never"), "sub")}
                 ${row("Order", "", `<select class="input" data-apk="order" aria-label="Order" style="width:190px"><option value="priority" ${ap.order !== "oldest" ? "selected" : ""}>Priority, then oldest</option><option value="oldest" ${ap.order === "oldest" ? "selected" : ""}>Oldest first</option></select>`, "sub")}
                 ${row("Agent", `${agentText}. Change it on the Agents page.`, `<button type="button" class="btn ghost sm" data-goto="agents">${ic("bot")}Agents</button>`, "sub")}`
              : ""
          }
        </div>
      </div>
      <div class="ap-sec"><h3>When something needs you</h3>
        <div class="ap-rows">
          ${row(
            "An agent asks a question",
            `${
              ap.questions === "standin"
                ? `A stand-in agent reads the ticket, the code and the question, and answers only when it is sure. Else the question waits for you. It uses the QA agent of Settings → Agents, at most 3 times for a ticket. Each answer shows on the timeline.`
                : "The question waits for you."
            }`,
            seg("questions", [["wait", "Wait for me"], ["standin", "Stand-in answers"]], ap.questions || "wait")
          )}
          ${
            // Only a board with a QA step has QA rounds.
            b.lanes.some((l) => laneHas(l, "startQa"))
              ? `${row(`QA fails ${rounds} round${rounds === 1 ? "" : "s"}`, `${ap.qaFail === "lane" ? "Autopilot moves the card with the open findings, and the run waits there for you." : "The run waits on its card for you."} The number of rounds is in the QA step on the Lanes page.`, seg("qaFail", [["stop", "Stop and ask me"], ["lane", "Move to a lane"]], ap.qaFail))}
          ${ap.qaFail === "lane" ? row("Lane", b.lanes.some((l) => l.id === ap.qaFailLane) ? "" : "Choose a lane. Make a lane such as Blocked on the Lanes page.", laneSel("qaFailLane", ap.qaFailLane, "Lane for failed QA"), "sub") : ""}`
              : ""
          }
          ${row("A run fails", "When T3 Code or its CLI failed, for example T3 Code stopped. A failure of the agent's work is not tried again.", `<div class="ap-inl">Try again ${num("retries", ap.retries, 0, 5, "Tries")} times, wait ${num("retryWaitMin", ap.retryWaitMin, 1, 120, "Minutes to wait")} min</div>`)}
        </div>
      </div>
      <div class="ap-sec"><h3>Merge requests</h3>
        ${snap.gitlab ? "" : `<p class="help ap-note">${ic("info")}Autopilot reads the pipeline and the conflicts from GitLab. Connect GitLab in Settings → GitLab.</p>`}
        <p class="help ap-note">${ic("gitMerge")}<span>To merge after approval, add the step <b>Merge when approved</b> to a lane in Settings → Lanes. The pause holds those merges too.</span></p>
        <div class="ap-rows">
          ${row(
            "Fix a failed pipeline",
            "When the work is done and the pipeline of its merge request fails, Autopilot sends the failed jobs and the end of their logs to the developer agent. QA does not run again.",
            `<div class="ap-inl">${ap.fixPipeline ? `Up to ${num("pipelineTries", ap.pipelineTries, 1, 5, "Pipeline fixes for one ticket")} times` : ""}${sw("fixPipeline", ap.fixPipeline, "Fix a failed pipeline")}</div>`
          )}
          ${row(
            "Fix merge conflicts",
            "Autopilot asks the developer agent to rebase onto the target branch and fix the conflicts. At most 2 times for a ticket.",
            sw("fixConflicts", ap.fixConflicts, "Fix merge conflicts")
          )}
        </div>
      </div>
      <div class="ap-sec"><h3>Limits</h3>
        <div class="ap-rows">
          ${row("Agents at the same time", "Autopilot starts no ticket when this many agents work. Agents you start count too.", `<div class="ap-inl">${num("maxAgents", ap.maxAgents, 1, 20, "Agents at the same time")}</div>`)}
          ${row(
            "Daily budget",
            `${st.spent != null ? `Today: ${fmtCost(st.spent)}, with the prices of the Stats page. ` : ""}When the budget is used, Autopilot starts nothing and tries nothing again. Agents that work continue. 0: no budget.`,
            `<div class="ap-inl">$ ${num("dailyBudget", ap.dailyBudget, 0, 10000, "Daily budget in dollars", 1)}</div>`
          )}
          ${row(
            "Working hours",
            "Outside these hours Autopilot starts nothing and tries nothing again. Agents that work continue.",
            `<div class="ap-inl">${
              ap.hours.on
                ? `<select class="input" data-apk="hours.days" aria-label="Days" style="width:110px"><option value="weekdays" ${ap.hours.days !== "every" ? "selected" : ""}>Mon–Fri</option><option value="every" ${ap.hours.days === "every" ? "selected" : ""}>Every day</option></select>${timeSel("hours.start", ap.hours.start, "Start")}–${timeSel("hours.end", ap.hours.end, "End")}`
                : ""
            }${sw("hours.on", ap.hours.on, "Working hours")}</div>`
          )}
        </div>
      </div>`;
  };

  const set = (key, v) => {
    const [a, b] = key.split(".");
    if (b) ap[a][b] = v;
    else ap[a] = v;
    // A change to a preset's switch: the line under the presets says it.
    changed();
  };
  main.onchange = (e) => {
    const el = e.target;
    if (el.dataset.apk) {
      const k = el.dataset.apk;
      let v = el.type === "checkbox" ? el.checked : el.value;
      if (el.type === "number") v = Math.max(Number(el.min) || 0, Math.min(Number(el.max) || 1e9, Number(el.value) || 0));
      if (k === "pickUp" && v && !ap.fromLane) ap.fromLane = b.lanes[0]?.id || "";
      set(k, v);
      if (el.type !== "number") draw();
    } else if (el.dataset.ruleField) {
      adding[el.dataset.ruleField] = el.value;
      draw();
      main.querySelector(`[data-rule-value="${el.dataset.ruleField}"]`)?.focus();
    }
  };
  const addRule = (kind) => {
    const input = main.querySelector(`[data-rule-value="${kind}"]`);
    const value = input?.value.trim();
    if (!value) return input?.focus();
    ap[kind] = [...(ap[kind] || []), { field: adding[kind], value }];
    adding[kind] = null;
    changed();
    draw();
  };
  main.onclick = (e) => {
    const p = e.target.closest("[data-preset]");
    if (p) {
      apApplyPreset(b, p.dataset.preset);
      changed();
      return draw();
    }
    const sg = e.target.closest("[data-apseg]");
    if (sg) {
      set(sg.dataset.apseg, sg.dataset.v);
      if (sg.dataset.apseg === "qaFail" && sg.dataset.v === "lane" && !b.lanes.some((l) => l.id === ap.qaFailLane)) ap.qaFailLane = apGuessLane(b) || "";
      return draw();
    }
    const add = e.target.closest("[data-rule-add]");
    if (add) {
      adding[add.dataset.ruleAdd] = "label";
      draw();
      return main.querySelector(`[data-rule-value="${add.dataset.ruleAdd}"]`)?.focus();
    }
    const ok = e.target.closest("[data-rule-ok]");
    if (ok) return addRule(ok.dataset.ruleOk);
    const cancel = e.target.closest("[data-rule-cancel]");
    if (cancel) {
      adding[cancel.dataset.ruleCancel] = null;
      return draw();
    }
    const del = e.target.closest("[data-rule-del]");
    if (del) {
      ap[del.dataset.ruleDel].splice(Number(del.dataset.i), 1);
      changed();
      return draw();
    }
    const go = e.target.closest("[data-goto]");
    if (go) $(`#s-side [data-tab="${go.dataset.goto}"]`)?.click();
  };
  main.onkeydown = (e) => {
    const v = e.target.closest("[data-rule-value]");
    if (v && e.key === "Enter") {
      e.preventDefault();
      addRule(v.dataset.ruleValue);
    }
  };
  draw();
}
