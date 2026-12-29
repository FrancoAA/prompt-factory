"use strict";
// The settings: one dialog. The connections change at once, the rest on Save.

function settingsDialog() {
  const c = snap.config;
  const done = { ...c.doneStatus };
  const d = openDialog(
    "set",
    `${dialogHead("Settings")}
    <div class="db">
      <section id="sjira"></section>
      <section id="sgitlab"></section>
      <section><h3>Threads</h3>
        <label class="row"><span><b>Agents at the same time</b><small>The other starts wait in Working.</small></span><input id="smax" type="number" min="1" max="20" value="${c.maxAgents}"></label>
        <label class="row"><span><b>Branch prefix</b><small>Before each new branch, for example jdoe/.</small></span><input id="sprefix" value="${esc(c.branchPrefix)}" placeholder="None" autocomplete="off" spellcheck="false"></label>
        ${check("attribution", c.attribution, "Agents can add their credit lines", "In commits and merge requests.")}
      </section>
      <section><h3>Jira, when the work ends</h3>
        <div id="sdone"></div>
        ${check("merge", c.doneOnMerge, "Also when the merge request is merged", "The ticket gets the status from this list.")}
      </section>
    </div>
    <div class="alert derr" hidden></div><div class="df"><span class="note">Version ${esc(snap.version)}</span><button class="btn" data-do="close">Cancel</button><button class="btn pri" data-do="go">Save</button></div>`,
    {
      nojira: () => tell("Jira stays connected", "disconnect_jira").then(draw),
      nogitlab: () => tell("GitLab stays connected", "disconnect_gitlab").then(draw),
      gitlab: async () => {
        const err = $("#sgerr", d.el);
        err.hidden = true;
        try {
          await call("connect_gitlab", { url: $("#sgurl", d.el).value, token: $("#sgtoken", d.el).value });
          snap = await call("snapshot");
        } catch (e) {
          err.textContent = String(e);
          err.hidden = false;
        }
        draw();
      },
      forget: (b) => {
        delete done[b.dataset.key];
        draw();
      },
      go: () =>
        d.run(() =>
          call("save_settings", {
            maxAgents: +$("#smax", d.el).value || 1,
            branchPrefix: $("#sprefix", d.el).value,
            attribution: $("[data-f=attribution]", d.el).checked,
            doneOnMerge: $("[data-f=merge]", d.el).checked,
            doneStatus: done,
          })
        ),
    }
  );
  const account = (name, a, off) =>
    `<h3>${name}</h3><div class="row"><span><b>${esc(a.site.replace(/^https?:\/\//, ""))}</b><small class="${a.error ? "bad" : ""}">${esc(a.error || a.name || "Connects")}</small></span><button class="btn" data-do="${off}">Disconnect</button></div>`;
  async function draw() {
    snap = await call("snapshot");
    if (!d.el.isConnected) return;
    setHtml($("#sjira", d.el), snap.jira ? account("Jira", snap.jira, "nojira") : `<h3>Jira</h3><p>Not connected. Use the form in the list on the left.</p>`);
    setHtml(
      $("#sgitlab", d.el),
      snap.gitlab
        ? account("GitLab", snap.gitlab, "nogitlab")
        : `<h3>GitLab</h3><p>Optional. The cards show the pipeline and the approvals.</p><div class="two"><input id="sgurl" placeholder="gitlab.com" aria-label="GitLab URL" autocomplete="off" spellcheck="false"><input id="sgtoken" type="password" placeholder="Token with read_api" aria-label="GitLab token" autocomplete="off"><button class="btn" data-do="gitlab">Connect</button></div><div class="alert" id="sgerr" hidden></div>`
    );
    const list = Object.entries(done);
    setHtml(
      $("#sdone", d.el),
      list.map(([k, v]) => `<div class="row"><span><b>${esc(k)}</b> tickets: ${v ? `move to <b>${esc(v)}</b>` : "do not move"}</span><button class="btn" data-do="forget" data-key="${esc(k)}">Ask again</button></div>`).join("") ||
        `<p>The board asks for the status when you drop the first ticket of a project on Done.</p>`
    );
    drawAll();
  }
  draw();
}
