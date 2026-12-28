"use strict";
// Settings → Actions: the lane actions of the user, and the webhook test.
// Each page is a function that gets `ctx` from openSettings (settings.js).

/** The test row of a webhook: a ticket, Preview (sends nothing) and Send a test. */
const whTestHtml = (ctx, a) => {
  const list = [...new Map((snap.tickets || []).map((t) => [t.key, t])).values()];
  if (!list.length) return `<div class="wh-test"><p class="help">Add a ticket to a board to test the webhook.</p></div>`;
  if (!list.some((t) => t.key === ctx.whKey[a.id])) ctx.whKey[a.id] = (list.find((t) => t.key === ui.drawerKey) || list.find((t) => snap.runs?.[t.key]) || list[0]).key;
  return `<div class="wh-test">
      <div class="wh-test-h"><label for="wh-key-${esc(a.id)}">Test with</label>
        <select class="input" id="wh-key-${esc(a.id)}" data-wh-key>${optionsHtml(list.map((t) => [t.key, `${esc(t.key)} · ${esc(clip(t.summary, 60))}`]), ctx.whKey[a.id])}</select>
        <button type="button" class="btn ghost sm" data-wh="preview">${ic("eye")}Preview</button>
        <button type="button" class="btn sm" data-wh="send">${ic("send")}Send a test</button></div>
      <p class="help">Preview sends nothing. Send a test adds the header <code>X-Prompt-Factory-Test: true</code>.</p>
      <div class="wh-out" data-wh-out aria-live="polite">${ctx.whOut[a.id] || ""}</div>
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

function newAction(ctx) {
  const { cfg } = ctx;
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
  ctx.touched = true;
  return a;
}

/**
 * Settings → Actions: the user's own actions. A lane runs them when a card
 * enters (Settings → Board); the ticket panel's ⋯ menu runs them by hand.
 */
async function showActions(ctx) {
  const { cfg, collect, secrets, whKey, whOut, main } = ctx;
  const info = await loadInto(ctx, invoke("action_info"));
  if (!info || ctx.tab !== "actions") return;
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
      body = `<div class="field"><label>Address</label><input class="input mono" data-af="url" value="${esc(a.url)}" placeholder="https://hooks.example.com/prompt-factory" spellcheck="false" autocomplete="off"></div>
        <div class="field">${labelRow('Body <span class="hint">optional JSON</span>', "webhook", "Insert a placeholder…")}<textarea class="input mono" data-af="body" rows="5" spellcheck="false" placeholder='Empty: the default JSON. For example: {"text": "{{key}} entered {{lane}}"}'>${esc(a.body)}</textarea>
          <p class="help">Sent as a POST. Any answer other than 2xx means failed.</p></div>
        <div class="row2"><div class="field"><label>Secret header <span class="hint">optional</span></label><input class="input mono" data-af="secretHeader" value="${esc(a.secretHeader)}" placeholder="Authorization" spellcheck="false" autocomplete="off"></div>
          <div class="field"><label>Header value</label><div class="secret-in"><input class="input mono" type="password" data-secret value="${esc(secrets[a.id] ?? "")}" spellcheck="false" autocomplete="off"><button type="button" class="btn ghost-muted icon-xs" data-eye></button></div></div></div>
        ${whTestHtml(ctx, a)}`;
    }
    return `<section class="lane-ed act-ed ${ctx.focusAction === a.id ? "focus" : ""}" data-act-id="${esc(a.id)}" aria-label="${esc(a.name)} action">
      <div class="lane-ed-h">${ic(KINDS[a.kind]?.icon || "zap")}<input class="input lane-name" data-af="name" value="${esc(a.name)}" aria-label="Action name" spellcheck="false">
        <span class="spacer"></span><span class="hint used">${used.length ? `Runs in ${used.map((l) => esc(l.name)).join(", ")}` : "In no lane yet"}</span>
        <button type="button" class="btn ghost-muted icon-xs" data-act-del aria-label="Delete ${esc(a.name)}" title="Delete action">${ic("trash")}</button></div>
      ${seg}${body}
    </section>`;
  };
  // The saved header values that the eye shows now, by action id. They are not changes.
  let shown = {};
  /** The Header value field and its eye: what they say and if they work. */
  const drawSecret = (a) => {
    const box = main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] .secret-in`);
    if (!box) return;
    const [input, eye] = box.children;
    const saved = info.secrets.includes(a.id);
    const typed = secrets[a.id];
    const on = input.type === "text";
    input.disabled = !a.secretHeader.trim();
    input.placeholder = !saved ? "Not saved" : typed === "" ? "Deleted on Save" : "Saved in the keyring. Type to change.";
    const windowOnly = WEB && saved && typed === undefined;
    eye.disabled = !on && (input.disabled || windowOnly || !(typed ?? saved));
    eye.title = on ? "Hide the value" : windowOnly ? "The saved value shows only in the Prompt Factory window" : "Show the value";
    eye.setAttribute("aria-label", eye.title);
    eye.innerHTML = ic(on ? "eyeOff" : "eye");
  };
  /** The eye: shows the typed value, else the one in the keyring. Again: hides it. */
  const toggleSecret = async (a, eye) => {
    const input = eye.previousElementSibling;
    if (input.type === "text") {
      input.type = "password";
      if (secrets[a.id] === undefined) input.value = "";
      delete shown[a.id];
      return drawSecret(a);
    }
    if (secrets[a.id] === undefined) {
      eye.disabled = true;
      try {
        const value = await invoke("action_secret", { id: a.id });
        if (!input.isConnected) return;
        // The user can type while the keyring answers.
        if (secrets[a.id] === undefined) input.value = shown[a.id] = value;
      } catch (err) {
        toast("Could not show the value", err, "error");
        return drawSecret(a);
      }
    }
    input.type = "text";
    drawSecret(a);
  };
  const draw = () => {
    collect();
    shown = {};
    ctx.pickers.actions = {};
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
      ctx.pickers.actions[a.id] = stepPicker(ctx, box, a.harness);
    }
    cfg.actions.forEach(drawSecret);
  };
  draw();
  if (ctx.focusAction) {
    const el = main.querySelector(`[data-act-id="${CSS.escape(ctx.focusAction)}"]`);
    el?.scrollIntoView({ block: "nearest" });
    const name = el?.querySelector('[data-af="name"]');
    name?.focus();
    if (cfg.actions.find((x) => x.id === ctx.focusAction)?.name === "New action") name?.select();
    ctx.focusAction = null;
  }
  const actAt = (el) => cfg.actions.find((x) => x.id === el.closest("[data-act-id]")?.dataset.actId);
  const field = (a, f) => main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-af="${f}"]`);
  main.oninput = (e) => {
    const t = e.target;
    const a = actAt(t);
    if (!a) return;
    if (t.matches("[data-secret]")) {
      if (t.value === shown[a.id]) delete secrets[a.id];
      else secrets[a.id] = t.value;
      return drawSecret(a);
    }
    const f = t.dataset.af;
    if (!f) return;
    if (f === "postComment" || f === "readiness" || f === "newThread") a[f] = t.checked;
    else if (f === "timeoutMinutes") a.timeoutMinutes = Math.max(1, Math.min(240, parseInt(t.value, 10) || 10));
    else a[f] = t.value;
    if (f === "secretHeader") drawSecret(a);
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
      ctx.focusAction = newAction(ctx).id;
      return showActions(ctx);
    }
    const b = e.target.closest("button");
    const a = b && actAt(b);
    if (!a) return;
    if (b.matches("[data-eye]")) return toggleSecret(a, b);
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
      ctx.touched = true;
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
      ctx.touched = true;
      draw();
    }
  };
}
