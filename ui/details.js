"use strict";
// Jira details in the ticket panel: the description, comments and attachments, and the
// panel's actions.

/** Jira files need the Jira credentials, so the backend serves them (src/files.rs). */
const FILE_ORIGIN = WEB ? "/files" : /Windows|Android/.test(navigator.userAgent) ? "http://jira-file.localhost" : "jira-file://localhost";
const fileUrl = (id, thumb = false) => `${FILE_ORIGIN}/${encodeURIComponent(id)}${thumb ? "/thumb" : ""}`;
const isImage = (a) => /^image\//.test(a.mimeType || "");
function fileSize(n) {
  if (!n) return "";
  const units = ["B", "KB", "MB", "GB"];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${i && n < 10 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

/**
 * Reads the ticket's comments, attachments and description (with its images)
 * from Jira. `maxAge`: keep a copy younger than this. The caller draws the panel.
 */
function loadDetails(key, { maxAge = 0 } = {}) {
  if (!key) return Promise.resolve();
  const cur = ui.details[key];
  if (cur?.loading) return cur.loading;
  if (cur?.data && Date.now() - cur.at < maxAge) return Promise.resolve();
  const entry = (ui.details[key] = { ...cur, error: null });
  entry.loading = invoke("ticket_details", { key })
    .then((data) => {
      entry.data = data;
      entry.at = Date.now();
    })
    .catch((err) => {
      entry.error = String(err);
    })
    .finally(() => {
      entry.loading = null;
      if (ui.drawerKey === key) renderDrawer();
    });
  return entry.loading;
}

// Image markers in Jira text: `!att:<id>!` from the backend, `!file.png|thumbnail!` from Data Center.
const MARKER = /!(?:att:(\d+)|([^!\n|]{1,200}?\.[A-Za-z0-9]{2,5}))(?:\|[^!\n]*)?!/g;
function findAtt(m, atts) {
  return m[1] ? atts.find((a) => a.id === m[1]) : atts.find((a) => a.filename.toLowerCase() === m[2].trim().toLowerCase());
}
function linkify(text) {
  return esc(text).replace(/https?:\/\/[^\s<>"']+[^\s<>"'.,;:!?)\]]/g, (u) => `<a href="#" class="link" data-url="${u}">${u}</a>`);
}
/**
 * An agent's text as HTML, with the light Markdown that agents write:
 * paragraphs, `- ` and `1.` lists, ``` code blocks, `code`, **bold** and
 * links. File paths and commit SHAs in plain text show as code. All text is
 * escaped: no HTML from the agent gets through.
 */
function mdHtml(text) {
  const lines = String(text || "").replace(/\r\n?/g, "\n").split("\n");
  const out = [];
  let para = [];
  let list = null; // { tag, items }
  const flushPara = () => {
    if (para.length) out.push(`<p>${para.map(mdInline).join("<br>")}</p>`);
    para = [];
  };
  const flushList = () => {
    if (list) out.push(`<${list.tag}>${list.items.map((x) => `<li>${mdInline(x)}</li>`).join("")}</${list.tag}>`);
    list = null;
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*```/.test(line)) {
      flushPara();
      flushList();
      const code = [];
      while (++i < lines.length && !/^\s*```/.test(lines[i])) code.push(lines[i]);
      out.push(`<pre class="md-pre"><code>${esc(code.join("\n"))}</code></pre>`);
      continue;
    }
    const bullet = line.match(/^\s*[-*+]\s+(.*)$/);
    const num = line.match(/^\s*\d{1,3}[.)]\s+(.*)$/);
    if (bullet || num) {
      flushPara();
      const tag = bullet ? "ul" : "ol";
      if (list && list.tag !== tag) flushList();
      if (!list) list = { tag, items: [] };
      list.items.push((bullet || num)[1]);
      continue;
    }
    if (!line.trim()) {
      flushPara();
      flushList();
      continue;
    }
    // A line under a list item that is indented belongs to the item.
    if (list && /^\s{2,}\S/.test(line)) {
      list.items[list.items.length - 1] += ` ${line.trim()}`;
      continue;
    }
    flushList();
    const head = line.match(/^#{1,6}\s+(.*)$/);
    if (head) {
      flushPara();
      out.push(`<p class="md-h">${mdInline(head[1])}</p>`);
      continue;
    }
    para.push(line);
  }
  flushPara();
  flushList();
  return out.join("");
}
/** One line of agent Markdown: `code`, links, then **bold**, paths and SHAs. */
function mdInline(s) {
  const re = /`([^`\n]+)`|\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<>"'`]+[^\s<>"'`.,;:!?)\]])/g;
  let out = "";
  let last = 0;
  for (const m of s.matchAll(re)) {
    out += mdText(s.slice(last, m.index));
    if (m[1] != null) out += `<code>${esc(m[1])}</code>`;
    else if (m[2] != null) out += `<a href="#" class="link" data-url="${esc(m[3])}">${esc(m[2])}</a>`;
    else out += `<a href="#" class="link" data-url="${esc(m[4])}">${esc(m[4])}</a>`;
    last = m.index + m[0].length;
  }
  return out + mdText(s.slice(last));
}
/** Plain agent text: escaped, with **bold**, and paths and commit SHAs as code. */
function mdText(s) {
  return esc(s)
    .replace(/\*\*(?=\S)(.+?)(?<=\S)\*\*/g, "<b>$1</b>")
    .replace(/(^|[\s(])((?:~|\.{1,2})?\/[\w.@+-]+(?:\/[\w.@+-]+)+\/?)|\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{7,40}\b/g, (m, pre, path) => {
      if (!path) return `<code>${m}</code>`;
      // A full stop or comma at the end is the sentence's, not the path's.
      const end = path.match(/[.,]+$/)?.[0] || "";
      return `${pre}<code class="md-path">${path.slice(0, path.length - end.length)}</code>${end}`;
    });
}

/** Jira text as HTML: escaped, with clickable links, and the images in their place. */
function richHtml(text, atts = []) {
  text = String(text);
  let out = "";
  let last = 0;
  for (const m of text.matchAll(MARKER)) {
    const a = findAtt(m, atts);
    // A wiki "!name.ext!" that is no attachment is ordinary text.
    if (!a && m[2]) continue;
    out += linkify(text.slice(last, m.index));
    last = m.index + m[0].length;
    if (!a) out += `<span class="att-missing">${ic("image")}Image</span>`;
    else if (isImage(a))
      out += `<button class="att-inline" data-att="${esc(a.id)}" title="${esc(a.filename)}" aria-label="Open the image ${esc(a.filename)}"><img src="${fileUrl(a.id)}" alt="${esc(a.filename)}" loading="lazy"></button>`;
    else out += `<button class="att-chip" data-att="${esc(a.id)}">${ic("paperclip")}${esc(a.filename)}</button>`;
  }
  return out + linkify(text.slice(last));
}
/** Jira text for the clipboard and for agents: images become "[image: name]". */
function plainText(text, atts = []) {
  return String(text).replace(MARKER, (...m) => {
    const a = findAtt(m, atts);
    return a ? `[${isImage(a) ? "image" : "file"}: ${a.filename}]` : m[2] ? m[0] : "[image]";
  });
}

function descHtml(t) {
  const data = ui.details[t.key]?.data;
  const text = data ? data.description : t.description;
  return `<div class="desc rich">${text ? richHtml(text, data?.attachments) : '<span class="muted">No description.</span>'}</div>`;
}

function attachmentsHtml(d) {
  const head = (n) => `<div class="sec-h">${ic("paperclip")}<span>Attachments</span>${n ? `<span class="count">${n}</span>` : ""}</div>`;
  if (!d?.data) {
    if (d?.error)
      return `<section class="att-sec">${head()}<div class="alert error">${ic("alert")}<div class="alert-body"><b>Could not read the attachments</b>${esc(d.error)}<div><button class="btn outline xs" data-details-retry>Try again</button></div></div></div></section>`;
    return `<section class="att-sec">${head()}<div class="loading sm">${spinner()}Reading attachments…</div></section>`;
  }
  const list = d.data.attachments;
  if (!list.length) return "";
  const imgs = list.filter(isImage);
  const files = list.filter((a) => !isImage(a));
  return `<section class="att-sec" aria-label="Attachments">${head(list.length)}
    ${
      imgs.length
        ? `<div class="att-grid">${imgs
            .map(
              (a) => `<button class="att-thumb" data-att="${esc(a.id)}" title="${esc(a.filename)} · ${fileSize(a.size)}" aria-label="Open the image ${esc(a.filename)}">
              <img src="${fileUrl(a.id, a.hasThumbnail)}" alt="" loading="lazy"><span>${esc(a.filename)}</span></button>`
            )
            .join("")}</div>`
        : ""
    }
    ${
      files.length
        ? `<div class="att-files">${files
            .map(
              (a) => `<button class="att-file" data-att="${esc(a.id)}" title="Open ${esc(a.filename)}">${ic("file")}<span class="nm">${esc(a.filename)}</span><span class="meta">${fileSize(a.size)}</span>${ic("external")}</button>`
            )
            .join("")}</div>`
        : ""
    }</section>`;
}

/** Why "Send to agent" cannot run now, or "" when it can. */
function forwardBlock(r) {
  if (isBusy(r)) return "The agent is at work. Send the comment when it stops.";
  if (r.phase === "needsInput" && r.waitingOn === "qa") return "The QA agent waits for your answer. Answer it first.";
  return "";
}

function commentHtml(t, r, c, atts) {
  const mine = c.authorId === "local:me" || (!!snap.me?.accountId && c.authorId === snap.me.accountId);
  const edited = c.updated && c.updated.slice(0, 19) !== c.created.slice(0, 19);
  const btn = (act, icon, label, { text = true, extra = "" } = {}) =>
    `<button class="btn ghost-muted xs ${text ? "" : "icon-xs"}" data-cmt="${act}" ${text ? "" : `aria-label="${label}" title="${label}"`} ${extra}>${ic(icon)}${text ? label : ""}</button>`;
  let agentBtn;
  if (r?.implThread?.id) {
    const why = forwardBlock(r);
    const pending = ui.busy.has(`${t.key}:forward:${c.id}`);
    agentBtn = `<button class="btn ghost-muted xs ${why ? "is-off" : ""}" data-cmt="forward" ${why ? `aria-disabled="true" data-why="${esc(why)}" title="${esc(why)}"` : 'title="Send this comment to the agent as more work"'} ${pending ? "disabled" : ""}>${
      pending ? spinner() : ic("send")
    }Send to agent</button>`;
  } else agentBtn = btn("start", "play", "Start agent with this");
  return `<article class="cmt" data-cid="${esc(c.id)}">
    <div class="cmt-h">${mine ? '<span class="avatar me" aria-hidden="true"></span>' : `<span class="avatar">${esc(initials(c.author || "?"))}</span>`}<b>${esc(c.author || "Unknown")}</b>${mine && c.author !== "You" ? '<span class="badge">You</span>' : ""}
      <span class="when">${clock(c.created)}${edited ? " · edited" : ""}</span></div>
    <div class="cmt-body rich">${richHtml(c.body, atts)}</div>
    <div class="cmt-acts">${t.local ? "" : btn("reply", "reply", "Reply")}${agentBtn}<span class="spacer"></span>${btn("copy", "copy", "Copy the comment", { text: false })}${t.local ? "" : btn("open", "external", "Open in Jira", { text: false })}${
      mine ? btn("delete", "trash", "Delete the comment", { text: false, extra: 'data-danger="1"' }) : ""
    }</div>
  </article>`;
}

function commentsTab(t, r) {
  const d = ui.details[t.key];
  if (!d?.data) {
    if (d?.error)
      return `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Could not read the comments</b>${esc(d.error)}<div><button class="btn outline xs" data-details-retry>Try again</button></div></div></div>`;
    return `<div class="loading">${spinner()}${t.local ? "Reading comments…" : "Reading comments from Jira…"}</div>`;
  }
  const list = d.data.comments;
  const head = `<div class="cmt-top"><span>${list.length ? `${list.length} comment${list.length === 1 ? "" : "s"}` : "No comments yet"}</span><span class="spacer"></span>
    <button class="btn ghost-muted xs" data-details-retry title="${t.local ? "Read the comments again" : "Read the comments again from Jira"}" ${d.loading ? "disabled" : ""}>${d.loading ? spinner() : ic("refresh")}Refresh</button></div>`;
  if (!list.length) return `${head}<div class="empty-note">${t.local ? "Write the first comment below. Only Prompt Factory keeps it." : "Write the first comment below. It posts to Jira as you."}</div>`;
  return `${head}<div class="cmts">${list.map((c) => commentHtml(t, r, c, d.data.attachments)).join("")}</div>`;
}

/** The Jira comment box: on the Comments tab only. */
function renderJiraComposer(t) {
  const wrap = $("#jcomposer");
  const show = ui.drawerTab === "comments" && !!ui.details[t.key]?.data;
  wrap.classList.toggle("hidden", !show);
  if (!show) return;
  const rt = ui.replyTo?.key === t.key ? ui.replyTo : null;
  const chip = $("#jc-reply");
  chip.classList.toggle("hidden", !rt);
  setHtml(
    chip,
    rt
      ? `${ic("reply")}<span>Reply to <b>${esc(rt.author)}</b>${rt.authorId ? ". Jira tells them." : ""}</span><button class="btn ghost-muted icon-xs" data-reply-cancel aria-label="Cancel the reply" title="Cancel the reply">${ic("x")}</button>`
      : ""
  );
  $("#jc-hint").textContent = t.local ? "Only Prompt Factory keeps it. Ctrl+Enter sends." : "Posts to Jira as you. Ctrl+Enter sends.";
  const box = $("#jc-text");
  if (!box.dataset.sending) {
    box.placeholder = rt ? `Reply to ${rt.author}…` : t.local ? "Comment…" : "Comment in Jira…";
    box.setAttribute("aria-label", rt ? `Reply to ${rt.author} in Jira` : t.local ? "Comment" : "Comment in Jira");
  }
  $("#jc-send").disabled = !box.value.trim() || !!box.dataset.sending;
}

async function sendJiraComment() {
  const key = ui.drawerKey;
  const box = $("#jc-text");
  const text = box.value.trim();
  if (!key || !text || box.dataset.sending) return;
  const rt = ui.replyTo?.key === key ? ui.replyTo : null;
  const send = $("#jc-send");
  box.dataset.sending = "1";
  box.disabled = true;
  send.disabled = true;
  send.innerHTML = spinner();
  let ok = false;
  try {
    await invoke("add_comment", { key, text, replyTo: rt?.authorId ? { id: rt.authorId, name: rt.author } : null });
    ok = true;
    box.value = "";
    box.style.height = "auto";
    ui.replyTo = null;
    toast(`Comment posted on ${key}`, "", "good");
  } catch (err) {
    toast(`Could not post the comment on ${key}`, err, "error");
  }
  delete box.dataset.sending;
  box.disabled = false;
  send.innerHTML = ic("arrowUp");
  if (ok) {
    ui.drawerView = null; // show the new comment at the bottom
    await loadDetails(key);
  }
  renderDrawer();
  box.focus();
}
$("#jc-send").addEventListener("click", sendJiraComment);
$("#jc-text").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    sendJiraComment();
  } else if (e.key === "Escape" && ui.replyTo) {
    e.stopPropagation();
    ui.replyTo = null;
    renderDrawer();
  }
});
$("#jc-text").addEventListener("input", (e) => {
  e.target.style.height = "auto";
  e.target.style.height = `${Math.min(200, e.target.scrollHeight)}px`;
  $("#jc-send").disabled = !e.target.value.trim();
});
$("#jc-reply").addEventListener("click", (e) => {
  if (!e.target.closest("[data-reply-cancel]")) return;
  ui.replyTo = null;
  renderDrawer();
  $("#jc-text").focus();
});

async function commentAction(b) {
  const key = ui.drawerKey;
  const t = ticket(key);
  const d = ui.details[key]?.data;
  const c = d?.comments.find((x) => x.id === b.closest("[data-cid]")?.dataset.cid);
  if (!t || !c) return;
  const text = plainText(c.body, d.attachments);
  switch (b.dataset.cmt) {
    case "reply":
      ui.replyTo = { key, id: c.id, author: c.author, authorId: c.authorId };
      renderDrawer();
      $("#jc-text").focus();
      return;
    case "copy":
      return copyText(text, "Comment copied");
    case "open":
      return openUrl(`${t.url}?focusedCommentId=${encodeURIComponent(c.id)}`);
    case "start":
      return openDispatch(key, { note: { author: c.author, text } });
    case "forward": {
      if (b.getAttribute("aria-disabled") === "true") return toast(b.dataset.why, "", "warn");
      return whileBusy(`${key}:forward:${c.id}`, () =>
        act(() => invoke("forward_comment", { key, author: c.author, text }), {
          ok: `Sent the comment to the agent of ${key}`,
          err: `Could not send the comment to the agent of ${key}`,
        })
      );
    }
    case "delete": {
      const yes = await confirmDialog({ title: "Delete your comment in Jira?", text: "Jira deletes it for everyone. You cannot undo this.", ok: "Delete comment", danger: true });
      if (!yes) return;
      try {
        await invoke("delete_comment", { key, id: c.id });
        toast(`Comment deleted on ${key}`, "", "good");
      } catch (err) {
        return toast(`Could not delete the comment on ${key}`, err, "error");
      }
      await loadDetails(key);
    }
  }
}

/** Images open in the viewer. Other files open in their own app. */
function openAttachment(key, id) {
  const a = ui.details[key]?.data?.attachments.find((x) => x.id === id);
  if (a && isImage(a)) return openViewer(key, id);
  return openFile(id, a?.filename || "the attachment");
}
async function openFile(id, name) {
  if (WEB) {
    // The browser downloads the file; it does not open it in an app here.
    const a = document.createElement("a");
    a.href = `/files/${encodeURIComponent(id)}/download`;
    a.download = "";
    document.body.appendChild(a);
    a.click();
    a.remove();
    return;
  }
  try {
    const how = await invoke("open_attachment", { id });
    if (how === "folder") toast(`Opened the folder of ${name}`, "This type of file can run code, so Prompt Factory does not open it.", "warn");
  } catch (err) {
    toast(`Could not open ${name}`, err, "error");
  }
}

function openViewer(key, id) {
  const imgs = (ui.details[key]?.data?.attachments || []).filter(isImage);
  if (!imgs.length) return;
  let i = Math.max(0, imgs.findIndex((a) => a.id === id));
  const modal = openModal(
    `<div class="mh"><div><h2></h2><p class="v-meta"></p></div><button class="btn ghost-muted icon-sm" data-v="close" aria-label="Close">${ic("x")}</button></div>
    <div class="viewer">
      <button class="btn outline icon-sm v-nav" data-v="prev" aria-label="Previous image">${ic("chevronLeft")}</button>
      <img class="v-img" alt="">
      <button class="btn outline icon-sm v-nav" data-v="next" aria-label="Next image">${ic("chevronRight")}</button>
    </div>
    <div class="mf"><span class="note v-count"></span><span class="spacer"></span><button class="btn outline" data-v="open">${ic("external")}Open in image app</button></div>`,
    { wide: true }
  );
  modal.classList.add("viewer-modal");
  const show = () => {
    const a = imgs[i];
    $(".mh h2", modal).textContent = a.filename;
    $(".v-meta", modal).textContent = [fileSize(a.size), a.author, clock(a.created)].filter(Boolean).join(" · ");
    const img = $(".v-img", modal);
    img.classList.remove("broken");
    img.src = fileUrl(a.id);
    img.alt = a.filename;
    $(".v-count", modal).textContent = imgs.length > 1 ? `${i + 1} of ${imgs.length}. Left and right arrow keys move.` : "";
    modal.querySelectorAll(".v-nav").forEach((b) => b.classList.toggle("hidden", imgs.length < 2));
  };
  const step = (n) => {
    i = (i + n + imgs.length) % imgs.length;
    show();
  };
  modal.addEventListener("click", (e) => {
    const v = e.target.closest("[data-v]")?.dataset.v;
    if (v === "close") closeModal();
    else if (v === "prev") step(-1);
    else if (v === "next") step(1);
    else if (v === "open") openFile(imgs[i].id, imgs[i].filename);
  });
  modal.addEventListener("keydown", (e) => {
    if (e.key === "ArrowLeft") step(-1);
    else if (e.key === "ArrowRight") step(1);
  });
  show();
  $('[data-v="close"]', modal).focus();
}

// An image that does not load shows a plain box with its name, not a broken icon.
document.addEventListener(
  "error",
  (e) => {
    const img = e.target;
    if (img.tagName !== "IMG") return;
    img.classList.add("broken");
    img.closest(".att-inline, .att-thumb")?.classList.add("broken");
  },
  true
);

/** Merge, rebase, merge train and the rest. The ones you cannot undo ask first. */
async function mrAct(key, action) {
  const mr = ticketMr(key);
  if (!mr) return;
  const r = run(key);
  const waits = openReviews(key);
  const qaNote = `${r && r.phase !== "passed" ? " QA did not pass on this ticket." : ""}${waits ? ` ${waits} review comment${waits === 1 ? " is" : "s are"} not answered.` : ""}`;
  const ask = {
    merge: { title: `Merge !${mr.iid} into ${mr.targetBranch}?`, text: `GitLab merges ${mr.sourceBranch} now. You cannot undo a merge.${qaNote}`, ok: "Merge" },
    auto: { title: `Merge !${mr.iid} when its pipeline passes?`, text: `GitLab merges it into ${mr.targetBranch} without asking again.${qaNote}`, ok: "Set auto-merge" },
    train: {
      title: `Add !${mr.iid} to the merge train?`,
      text: `GitLab tests it with the merge requests ahead, then merges it into ${mr.targetBranch}.${PIPE_RUNNING.includes(mr.pipelineStatus) ? " It goes on the train when its pipeline passes." : ""}${qaNote}`,
      ok: "Add to merge train",
    },
    rebase: {
      title: `Rebase !${mr.iid} onto ${mr.targetBranch}?`,
      text: `${mr.sourceBranch} goes on top of ${mr.targetBranch}, and a new pipeline starts.`,
      ok: "Rebase",
    },
    "fix-pipeline": {
      title: `Ask the agent to fix the pipeline of !${mr.iid}?`,
      text: "The developer agent gets the failed job logs, fixes the cause and pushes. QA does not run again.",
      ok: "Fix the pipeline",
    },
    "fix-conflicts": {
      title: `Ask the agent to fix the conflicts of !${mr.iid}?`,
      text: `The developer agent rebases onto ${mr.targetBranch}, fixes the conflicts and pushes. QA does not run again.`,
      ok: "Fix the conflicts",
    },
  }[action];
  if (ask && !(await confirmDialog(ask))) return;
  const done = {
    merge: `${key}: merge started`,
    auto: `${key}: auto-merge set`,
    train: `${key}: on the merge train`,
    rebase: `${key}: rebased`,
    cancel: `${key}: auto-merge canceled`,
    ready: `${key}: ready for review`,
    retry: `${key}: pipeline started again`,
    "fix-pipeline": `${key}: fixing the pipeline`,
    "fix-conflicts": `${key}: fixing merge conflicts`,
  }[action];
  const fix = action.startsWith("fix-") ? action.slice(4) : "";
  const fn = () => (fix ? invoke("fix_mr", { key, what: fix }) : invoke("mr_action", { key, action }));
  await whileBusy(`${key}:mr:${action}`, () => act(fn, { ok: done, err: `Could not do that on !${mr.iid}` }));
}

/** Stops dismissing a finding. `refocus`: put focus back on its button. */
function cancelDismiss(refocus) {
  const i = ui.dismiss?.i;
  ui.dismiss = null;
  renderDrawer();
  if (refocus) $(`#drawer-head [data-act="dismiss:${i}"]`)?.focus();
}
$("#drawer-head").addEventListener("input", (e) => {
  if (ui.dismiss && e.target.name === "why") ui.dismiss.text = e.target.value;
  const ans = e.target.closest("[data-answer]");
  if (ans) {
    const id = ans.closest("[data-run]").dataset.run;
    const v = readiness(ui.drawerKey);
    if (!v || v.id !== id) return;
    const list = (ui.answers[id] ||= v.missing.map((_, i) => answerOf(v, i)));
    list[Number(ans.dataset.answer)] = ans.value;
    growTextarea(ans);
    // The card line counts the answers.
    renderBoard();
  }
});
$("#drawer-head").addEventListener("change", (e) => {
  if (e.target.matches("[data-fx-item]")) {
    const k = e.target.dataset.fx;
    const off = (ui.fxOff[k] ||= new Set());
    const i = Number(e.target.dataset.fxItem);
    if (e.target.checked) off.delete(i);
    else off.add(i);
    // The button counts the chosen items.
    return renderDrawer();
  }
  if (!e.target.matches("[data-answers-jira]")) return;
  const id = e.target.closest(".state")?.querySelector("[data-run]")?.dataset.run;
  if (id) ui.answersToJira[id] = e.target.checked;
});
/** A text area grows with its text, up to a limit (CSS max-height). */
function growTextarea(el) {
  el.style.height = "auto";
  el.style.height = `${el.scrollHeight + 2}px`;
}
$("#drawer-head").addEventListener("submit", (e) => {
  const form = e.target.closest("form[data-dismiss]");
  if (!form) return;
  e.preventDefault();
  const key = ui.drawerKey;
  const index = Number(form.dataset.dismiss);
  const reason = form.elements.why.value.trim();
  ui.dismiss = null;
  act(() => invoke("dismiss_finding", { key, index, reason }), { err: `Could not dismiss the finding` });
});

/**
 * Stops an agent after the user confirms: `th` is a step's thread
 * ({ id, kind: "step", label }), or { kind: "run" } for the run's agent that works.
 */
async function stopAgent(key, th, btn) {
  const r = run(key);
  // The state card's Stop: the run's agent that works.
  if (th?.kind === "run") {
    const qa = r?.phase === "qa";
    th = { kind: qa ? "qa" : "impl", id: (qa ? r?.qaThread : r?.implThread)?.id };
  }
  if (!th?.id) return;
  const branch = r?.implThread?.branch || r?.branch;
  const yes = await confirmDialog({
    title: th.kind === "step" ? `Stop ${th.label}?` : `Stop the ${th.kind === "qa" ? "QA agent" : "agent"} of ${key}?`,
    text:
      th.kind === "step"
        ? "The agent stops now. The card does not move."
        : th.kind === "qa"
          ? "The QA agent stops now. Nothing more happens until you continue or run QA again."
          : `The agent stops now. Its work stays${branch ? ` on branch ${branch}` : ""}. Nothing more happens until you continue or start over.`,
    ok: "Stop agent",
    danger: true,
  });
  if (!yes) return;
  return act(() => invoke("thread_stop", { key, thread: th.id }), { ok: `${key}: stopped`, err: `Could not stop the agent of ${key}`, btn: btn?.isConnected ? btn : null });
}

/** Actions from the panel head, its menu and the state card. */
const ACT = {
  qa: (key) => ({ fn: () => invoke("start_qa", { key }), ok: `${key}: QA checking`, err: `Could not start QA for ${key}` }),
  sendback: (key) => ({ fn: () => invoke("retry_run", { key }), err: `Could not send the findings for ${key}` }),
  retry: (key) => ({ fn: () => invoke("retry_run", { key }), err: `Could not ask the agent of ${key} for its result` }),
  mr: (key) => ({ fn: () => invoke("open_mr", { key }), ok: `Opening a merge request for ${key}`, err: `Could not open a merge request for ${key}` }),
};

$("#drawer-head").addEventListener("click", async (e) => {
  const copy = e.target.closest("[data-copy]");
  if (copy) return copyText(copy.dataset.copy, copy.dataset.copyWhat || "Copied");
  const b = e.target.closest("[data-act]");
  if (!b) return;
  const key = ui.drawerKey;
  const what = b.dataset.act;
  if (what === "state-toggle") {
    ui.stateOpen.set(b.dataset.ck, b.getAttribute("aria-expanded") !== "true");
    return renderDrawer();
  }
  if (what === "menu" || what === "status-menu") {
    const name = { menu: "more", "status-menu": "status" }[what];
    ui.menuOpen = ui.menuOpen === name ? false : name;
    renderDrawer();
    if (ui.menuOpen) $("#drawer-head .menu:not(.hidden) [role=menuitem]")?.focus();
    return;
  }
  if (ui.menuOpen) {
    ui.menuOpen = false;
    renderDrawer();
  }
  const r = run(key);
  if (what === "close") return closeDrawer();
  if (what.startsWith("dismiss:")) {
    ui.dismiss = { key, i: Number(what.slice(8)), text: "" };
    renderDrawer();
    return $("#drawer-head .f-why input")?.focus();
  }
  if (what === "dismiss-cancel") return cancelDismiss(true);
  if (what.startsWith("undismiss:"))
    return act(() => invoke("dismiss_finding", { key, index: Number(what.slice(10)), reason: null }), { err: `Could not undo the dismissal` });
  if (what === "dispatch") return openDispatch(key);
  if (what === "continue") {
    ui.composerOpen = key;
    showTab("thread");
    return $("#composer-text").focus();
  }
  if (what === "stop") return stopAgent(key, { kind: "run" }, b);
  if (what.startsWith("stop-step:")) {
    const x = (snap.actionRuns || []).find((y) => y.id === what.slice(10));
    return x && stopAgent(key, { id: x.thread, kind: "step", label: x.name }, b);
  }
  if (what === "answers-check" || what === "answers-start") {
    const v = readiness(key);
    if (v?.verdict !== "notReady") return;
    const answers = v.missing.map((_, i) => answerOf(v, i));
    const check = what === "answers-check";
    const saved = await act(
      () => invoke("answer_questions", { key, runId: v.id, answers, checkAgain: check, toJira: !!ui.answersToJira[v.id] }),
      {
        ok: check ? `${key}: ${v.name} checks again${answers.some((a) => a.trim()) ? " with your answers" : ""}` : "",
        err: "Could not save the answers",
        btn: document.querySelector(`#drawer-head [data-act="${what}"]`),
      }
    );
    if (!saved) return;
    delete ui.answers[v.id];
    if (!check) return openDispatch(key);
    return;
  }
  if (what === "copy-questions" || what === "post-questions") {
    const v = readiness(key);
    if (!v?.missing?.length) return;
    if (!openQuestions(v).length) return toast("You answered all the questions", "Click Check again.");
    if (what === "copy-questions") return copyText(questionsText(v), "Questions copied");
    const yes = await confirmDialog({
      title: `Ask the questions in ${key}?`,
      text: ticket(key)?.local
        ? `A comment with the ${openQuestions(v).length} question${openQuestions(v).length === 1 ? "" : "s"} that have no answer here.`
        : `A Jira comment with the ${openQuestions(v).length} question${openQuestions(v).length === 1 ? "" : "s"} that have no answer here. Everyone on the ticket can see it.`,
      ok: "Add the comment",
    });
    if (!yes) return;
    return act(() => invoke("add_comment", { key, text: questionsText(v), replyTo: null }).then(() => invoke("get_state")), {
      ok: ticket(key)?.local ? `${key}: questions added as a comment` : `${key}: questions added to Jira`,
      err: "Could not add the comment",
    });
  }
  if (what === "open-other-board") return openTicket(key, runAny(key)?.board || null);
  if (what === "copy-branch") return copyText(r.implThread?.branch || r.branch, "Branch copied");
  if (what === "open-worktree")
    return invoke("open_path", { path: r.implThread.worktreePath }).catch((err) => toast("Could not open the worktree", err, "error"));
  if (what.startsWith("move:")) {
    const t = ticket(key);
    return onDrop(key, t.column, what.slice(5));
  }
  if (what.startsWith("run-stage:")) {
    const t = ticket(key);
    const x = (boardById(t?.board)?.stages || []).find((y) => y.id === what.slice(10));
    if (!x) return;
    return act(() => invoke("run_stage", { key, stage: x.id, board: t.board }), { ok: `${key}: ${x.name} started`, err: `Could not run ${x.name} for ${key}` });
  }
  if (what.startsWith("stage-done:")) return act(() => invoke("stage_done", { id: what.slice(11) }), { err: "Could not mark the result as done" });
  if (what.startsWith("fx-send:")) {
    const [id, effect] = what.slice(8).split(":");
    const x = (snap.actionRuns || []).find((y) => y.id === id);
    const er = x?.effects?.find((y) => y.effect === effect);
    const e = er && fxOf(x, er);
    if (!e) return;
    const items = fxChosen(x, e, er);
    if (!items.length) return;
    return act(() => invoke("stage_effect_send", { id, effect, items }), { err: e.kind === "jiraIssues" ? "Could not create the issues" : "Could not post the comments", btn: b });
  }
  if (what.startsWith("run-action:")) {
    const a = (snap.config.actions || []).find((x) => x.id === what.slice(11));
    if (!a) return;
    return act(() => invoke("run_action", { key, action: a.id }), { ok: `${key}: ${a.name} started`, err: `Could not run ${a.name} for ${key}` });
  }
  if (what === "done") {
    const to = doneLane().name;
    const yes = await confirmDialog({
      title: `Mark ${key} as done?`,
      text: r?.noChange
        ? `The ticket moves to ${to}. No merge request opens.`
        : `QA stops and the ticket moves to ${to}. Open findings become notes.`,
      ok: "Mark as done",
    });
    if (yes) act(() => invoke("mark_done", { key }), { ok: `${key}: Marked done`, err: `Could not mark ${key} as done` });
    return;
  }
  const maxRounds = boardById(r?.board)?.automation?.maxRounds || curBoard().automation?.maxRounds || 2;
  if (what === "sendback" && r && r.round >= maxRounds) {
    const yes = await confirmDialog({
      title: `Start round ${r.round + 1}?`,
      text: `QA ran ${r.round} round${r.round === 1 ? "" : "s"}, and the limit is ${maxRounds}.`,
      ok: "Send findings back",
    });
    if (!yes) return;
  }
  if (what === "hold-status") return openStatusDialog(key);
  if (what === "hold-retry" || what === "sync-on") return holdToJira(key, what);
  if (what === "sync-off")
    return act(() => invoke("set_status_sync", { key, on: false }), { ok: `${key}: status sync off`, err: `Could not turn the status sync off for ${key}` });
  if (what === "tab-mr") return showTab("mr");
  if (what === "edit-task") return openTaskDialog({ edit: key });
  if (what === "to-jira") return openTaskDialog({ toJira: key });
  if (what === "remove-card") return removeCards([key]);
  if (what === "settle")
    return act(
      async () => {
        const res = await invoke("settle_threads", { key });
        toast(res.text);
        return res.snapshot;
      },
      { err: `Could not settle the agent threads of ${key}` }
    );
  const spec = ACT[what]?.(key);
  if (spec) await whileBusy(`${key}:${what}`, () => act(spec.fn, spec));
});
$("#drawer-body").addEventListener("click", (e) => {
  const mrb = e.target.closest("[data-mr-act]");
  if (mrb) return mrb.dataset.mrAct === "connect" ? openSettings("gitlab") : mrAct(ui.drawerKey, mrb.dataset.mrAct);
  const copy = e.target.closest("[data-copy]");
  if (copy) return copyText(copy.dataset.copy, copy.dataset.copyWhat || "Copied");
  const att = e.target.closest("[data-att]");
  if (att) return openAttachment(ui.drawerKey, att.dataset.att);
  if (e.target.closest("[data-details-retry]")) {
    loadDetails(ui.drawerKey);
    return renderDrawer();
  }
  const cmt = e.target.closest("[data-cmt]");
  if (cmt) return commentAction(cmt);
  const more = e.target.closest("[data-more]");
  if (more) {
    const q = more.previousElementSibling;
    const open = q.classList.toggle("open");
    more.textContent = open ? "Show less" : "Show more";
    more.setAttribute("aria-expanded", String(open));
  }
});
// Close the ⋯ menu or the status menu on a click anywhere else.
document.addEventListener("pointerdown", (e) => {
  if (ui.menuOpen && !e.target.closest(".menu-wrap")) {
    ui.menuOpen = false;
    renderDrawer();
  }
});

/** Sends at once: the text leaves the box and the box locks; on an error the text comes back. */
async function sendComposer() {
  const key = ui.drawerKey;
  const box = $("#composer-text");
  const text = box.value.trim();
  if (!key || !text || box.dataset.sending) return;
  const send = $("#composer-send");
  box.dataset.sending = "1";
  box.value = "";
  box.style.height = "auto";
  box.disabled = true;
  send.disabled = true;
  send.innerHTML = spinner();
  const th = laneThread(ticket(key));
  const ok = th && (await act(() => invoke("thread_send", { key, thread: th.id, text }), { err: `Could not send the message to the agent of ${key}` }));
  delete box.dataset.sending;
  box.disabled = false;
  send.innerHTML = ic("arrowUp");
  if (!ok) {
    box.value = text;
    box.focus();
  } else {
    ui.composerOpen = null;
    // The thread shows the message after T3 Code has it.
    setTimeout(() => ui.drawerKey === key && loadThread(key, th), 700);
  }
  renderDrawer();
}
$("#composer-send").addEventListener("click", sendComposer);
$("#composer-quiet").addEventListener("click", () => {
  ui.composerOpen = ui.drawerKey;
  renderDrawer();
  $("#composer-text").focus();
});
$("#composer-text").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    sendComposer();
  }
});
$("#composer-text").addEventListener("input", (e) => {
  e.target.style.height = "auto";
  e.target.style.height = `${Math.min(160, e.target.scrollHeight)}px`;
  $("#composer-send").disabled = !e.target.value.trim();
});
// The panel keeps Tab inside it while it overlays the board on a narrow window.
// "Open it there": the ticket's run is on another board.
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-open-run]");
  if (b) openTicket(b.dataset.openRun, b.dataset.board || null);
});
$("#drawer").addEventListener("keydown", (e) => {
  if (getComputedStyle($("#drawer")).position === "absolute") trapFocus($("#drawer"), e);
});
