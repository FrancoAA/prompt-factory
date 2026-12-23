// The review comments in the Merge request tab: what the reviewers wrote in
// GitLab, and the button that sends the ticked comments to the developer
// agent. The backend is src/engine/reviews.rs.

/** The comments on the ticket's merge request that are not resolved. */
const reviewsOf = (key) => snap.reviews?.[key] || [];
/** The ones that wait: the card counts them. */
const openReviews = (key) => reviewsOf(key).filter((c) => c.open).length;

/** What the user ticked and wrote, by ticket. A new reply makes a new tick, so its default applies again. */
const reviewUi = (key) => (ui.reviews[key] ||= { ticks: {}, note: "" });
const reviewId = (c) => `${c.id}|${c.note}`;
const reviewTicked = (key, c) => reviewUi(key).ticks[reviewId(c)] ?? c.open;
const reviewPicked = (key) => reviewsOf(key).filter((c) => reviewTicked(key, c));

/** Why the comments cannot go to the agent now. "" = they can. */
function reviewBlocker(r) {
  if (isBusy(r)) return r.fixing === "review" ? "The developer agent works on the review comments." : "An agent is at work on this ticket.";
  if (!["passed", "implDone", "needsYou"].includes(r.phase)) return "The agent must complete its work first.";
  return "";
}

/** GitLab text as HTML. An image shows as its name: it needs a sign-in to GitLab. */
const reviewText = (s) => mdHtml(String(s).replace(/!\[([^\]\n]*)\]\([^)\n]*\)(\{[^}\n]*\})?/g, (_, alt) => `(image${alt ? `: ${alt}` : ""})`));

function reviewRow(key, c, i) {
  const on = reviewTicked(key, c);
  const long = c.body.length > 600 || c.body.split("\n").length > 8;
  const last = c.replies.at(-1);
  const place = c.path ? `${c.path}${c.line ? `:${c.line}` : ""}` : "";
  const when = c.sent ? `<span class="when" title="Sent ${esc(clock(c.sent))}">Sent ${ago(c.sent)} ago</span>` : `<span class="when" title="${esc(clock(c.created))}">${ago(c.created)}</span>`;
  return `<li class="rc ${c.sent ? "sent" : ""}">
    <input type="checkbox" data-rc="${i}" data-field="rc-${esc(c.id)}" ${on ? "checked" : ""} aria-label="Send the comment of ${esc(c.author)}${place ? ` on ${esc(place)}` : ""}">
    <div class="rc-h"><b>${esc(c.author)}</b> <a href="#" class="link ${place ? "mono" : ""}" data-url="${esc(c.url)}" title="Open it in GitLab">${esc(place || "Not on a line")}</a></div>${when}
    <div class="rc-b"><div class="quote md ${long ? "clamp" : ""}">${reviewText(c.body)}</div>${long ? `<button class="more-btn" data-more aria-expanded="false">Show more</button>` : ""}
      ${last ? `<p class="rc-r">${c.replies.length === 1 ? "1 reply" : `${c.replies.length} replies`} · ${esc(last.author)}: ${esc(clip(last.body, 200))}</p>` : ""}
      ${c.answer ? `<p class="rc-a">${ic("bot")}<span>${mdInline(c.answer)}</span><button class="btn ghost-muted xs" data-copy="${esc(c.answer)}" data-copy-what="Answer copied" title="Copy the agent's answer" aria-label="Copy the agent's answer">${ic("copy")}</button></p>` : ""}
    </div>
  </li>`;
}

/** The section in the Merge request tab. Empty when there is no comment, or no agent to send it to. */
function reviewsHtml(key, r) {
  const list = reviewsOf(key);
  if (!r || !list.length) return "";
  return `<section class="rcs" aria-label="Review comments">
    <div class="sec-h">${ic("message")}<span>Review comments</span><span class="count">${list.length}</span></div>
    <ul class="rc-list">${list.map((c, i) => reviewRow(key, c, i)).join("")}</ul>
    <textarea class="input" rows="2" data-rc-note data-field="rc-note" placeholder="Add a note for the agent (optional)" aria-label="Note for the agent">${esc(reviewUi(key).note)}</textarea>
    <div class="rc-send">${reviewSendHtml(key, r)}</div>
  </section>`;
}
function reviewSendHtml(key, r) {
  const n = reviewPicked(key).length;
  const why = reviewBlocker(r);
  const busy = ui.busy.has(`${key}:review`);
  return `<button class="btn sm ${openReviews(key) ? "primary" : "outline"}" data-rc-send data-field="rc-send" ${why || busy || !n ? "disabled" : ""}>${busy ? spinner() : ic("bot")}${n ? `Send ${n} to the agent` : "Send to the agent"}</button>${
    why ? `<span class="muted">${esc(why)}</span>` : n ? "" : '<span class="muted">Tick a comment first.</span>'
  }`;
}

async function sendReviews(key) {
  const picked = reviewPicked(key);
  if (!picked.length) return;
  const note = reviewUi(key).note;
  const n = picked.length;
  await whileBusy(`${key}:review`, async () => {
    const ok = await act(() => invoke("send_review", { key, ids: picked.map((c) => c.id), note }), {
      ok: `${keyLabel(key)}: ${n} comment${n === 1 ? "" : "s"} sent to the agent`,
      err: `Could not send the comments of ${keyLabel(key)}`,
    });
    // The note went with them.
    if (ok) delete ui.reviews[key];
  });
}

$("#drawer-body").addEventListener("change", (e) => {
  if (!e.target.matches("[data-rc]")) return;
  const key = ui.drawerKey;
  const c = reviewsOf(key)[Number(e.target.dataset.rc)];
  if (!c) return;
  reviewUi(key).ticks[reviewId(c)] = e.target.checked;
  // Only the button changes: a full redraw would close the long comments.
  $("#drawer-body .rc-send").innerHTML = reviewSendHtml(key, run(key));
});
$("#drawer-body").addEventListener("input", (e) => {
  if (e.target.matches("[data-rc-note]")) reviewUi(ui.drawerKey).note = e.target.value;
});
$("#drawer-body").addEventListener("click", (e) => {
  if (e.target.closest("[data-rc-send]")) sendReviews(ui.drawerKey);
});
