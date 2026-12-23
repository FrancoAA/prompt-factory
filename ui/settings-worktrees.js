"use strict";
// Settings → App → Worktrees: the git worktrees of the agents (src/worktrees.rs).

/** The words and the colour of each state. `n`: the changes or commits. */
const WT_STATES = {
  merged: () => ["Merged", "tone-pass"],
  closed: () => ["Merge request closed", ""],
  open: () => ["Not merged", ""],
  nothing: () => ["No new commits", ""],
  working: () => ["An agent works", "tone-run"],
  waits: () => ["Waits for your answer", "tone-wait"],
  project: () => ["A T3 Code project uses it", ""],
  changes: (n) => [`${plural(n, "change")} not committed`, "tone-wait"],
  commits: (n) => [`${plural(n, "commit")} not pushed`, "tone-wait"],
  unknown: () => ["Git could not read it", "tone-fail"],
};

/** "1.8 GB" */
const sizeText = (bytes) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`);

/** The switch applies at once. Each removal checks the worktree again. */
async function showWorktrees(ctx) {
  const { main } = ctx;
  let list = null;
  let error = "";
  const sizes = {}; // path → bytes, or null when it could not be read
  const going = new Set(); // the paths that are being removed
  const here = () => ctx.tab === "worktrees" && ctx.spage.isConnected;
  const sum = (items) => (items.every((w) => w.path in sizes) ? sizeText(items.reduce((n, w) => n + (sizes[w.path] || 0), 0)) : "");
  const merged = () => list.filter((w) => w.state === "merged" && !going.has(w.path));

  const row = (w) => {
    const [text, tone] = (WT_STATES[w.state] || WT_STATES.unknown)(w.count);
    const size = w.path in sizes ? (sizes[w.path] == null ? "?" : sizeText(sizes[w.path])) : "…";
    const act = going.has(w.path)
      ? `<span class="wt-stays">${spinner()}Removing…</span>`
      : w.stays
        ? '<span class="wt-stays">Stays</span>'
        : `<button type="button" class="btn outline sm" data-wt="${esc(w.path)}" aria-label="Remove the worktree of ${esc(w.title)}">Remove</button>`;
    return `<li><div class="wt-name" title="${esc(w.path)}"><b>${esc(w.title)}</b><span class="mono">${esc(w.branch || "No branch")}</span></div>
      <span class="wt-size">${size}</span><span class="wt-state ${tone}">${text}</span><div class="wt-act">${act}</div></li>`;
  };
  const listHtml = () => {
    if (error) return errorHtml(error, "Could not read the worktrees");
    if (!list) return `<p class="d wt-wait">${spinner()}Looking for worktrees…</p>`;
    if (!list.length) return '<p class="d">No worktrees. T3 Code makes one when an agent starts on a ticket.</p>';
    const done = merged();
    const total = sum(list);
    const back = sum(done);
    return `<div class="wt-head"><h3>${plural(list.length, "worktree")}</h3><span class="wt-size">${total}</span>
        ${done.length ? `<button type="button" class="btn outline sm" id="wt-merged" ${going.size ? "disabled" : ""}>${ic("trash")}Remove ${done.length} merged${back ? ` (${back})` : ""}</button>` : ""}</div>
      <ul class="wt-list">${list.map(row).join("")}</ul>`;
  };
  const render = () => {
    if (!here()) return;
    const on = snap.config.worktrees.removeAfterMerge;
    const help = snap.gitlab || on ? "When GitLab merges the merge request, its worktree and local branch go." : "This needs GitLab. Connect it in Settings → Connections.";
    // The button that has the focus comes back with it.
    const at = document.activeElement?.dataset?.wt || document.activeElement?.id;
    main.innerHTML = `<div class="ap-rows">${settingRow("Remove after the merge", help, `<input type="checkbox" class="switch" id="wt-auto" aria-label="Remove after the merge" ${on ? "checked" : ""} ${snap.gitlab || on ? "" : "disabled"}>`)}</div>
      <div id="wt-box" aria-live="polite">${listHtml()}</div>`;
    if (at) [...main.querySelectorAll("button, input")].find((b) => b.dataset.wt === at || b.id === at)?.focus({ preventScroll: true });
    $("#wt-auto", main).onchange = async (e) => {
      await act(() => invoke("set_remove_worktrees", { on: e.target.checked }), { err: "Could not save this" });
      render();
    };
  };
  const load = async () => {
    try {
      list = await invoke("list_worktrees");
      error = "";
    } catch (e) {
      error = String(e);
    }
    render();
    // Three at a time: each one reads all files of a folder.
    const todo = (list || []).filter((w) => !(w.path in sizes));
    const next = async () => {
      for (let w; here() && (w = todo.shift()); ) {
        sizes[w.path] = await invoke("worktree_size", { path: w.path }).catch(() => null);
        render();
      }
    };
    await Promise.all([next(), next(), next()]);
  };
  /** One after the other. The list shows each one that goes. */
  const remove = async (items) => {
    items.forEach((w) => going.add(w.path));
    render();
    let failed = false;
    for (const w of items) {
      try {
        await invoke("remove_worktree", { path: w.path });
        list = list.filter((x) => x.path !== w.path);
      } catch (e) {
        failed = true;
        toast(`Could not remove ${w.branch || w.title}`, e, "error");
      }
      going.delete(w.path);
      render();
    }
    if (failed && here()) await load();
  };
  main.onclick = async (e) => {
    const one = e.target.closest("[data-wt]");
    if (one) {
      const w = list.find((x) => x.path === one.dataset.wt);
      const text = w.state === "merged" ? "The folder and the local branch go." : "The folder goes. The branch stays.";
      if (await confirmDialog({ title: "Remove this worktree?", text: `${w.title}. ${text} Files that git ignores go too.`, ok: "Remove", danger: true })) remove([w]);
    }
    if (e.target.closest("#wt-merged")) {
      const items = merged();
      const title = items.length === 1 ? "Remove 1 merged worktree?" : `Remove ${items.length} merged worktrees?`;
      if (await confirmDialog({ title, text: "The folders and their local branches go. Files that git ignores go too.", ok: "Remove", danger: true })) remove(items);
    }
  };
  render();
  await load();
}
