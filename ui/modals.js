"use strict";
// Dialogs, and the way in and out of Settings.

/**
 * The head of a dialog: the title, a short text and the close button. Title
 * and text are HTML. `close` is the attribute that the close button gets.
 */
const modalHead = (title, lead, close = "data-close") =>
  `<div class="mh sep"><div><h2>${title}</h2><p>${lead}</p></div><button class="btn ghost-muted icon-sm" ${close} aria-label="Close">${ic("x")}</button></div>`;
/**
 * Opens a dialog. `guard`: a function that returns a question when closing
 * would lose the user's edits; the user then confirms first.
 */
function openModal(html, { wide = false, guard = null } = {}) {
  ui.modalOpen = true;
  ui.modalGuard = guard;
  ui.modalReturn = document.activeElement;
  const root = $("#modal-root");
  root.innerHTML = `<div class="scrim"><div class="modal ${wide ? "wide" : ""}" role="dialog" aria-modal="true" aria-labelledby="modal-title">${html}</div></div>`;
  const modal = root.querySelector(".modal");
  modal.querySelector(".mh h2")?.setAttribute("id", "modal-title");
  root.querySelector(".scrim").addEventListener("pointerdown", (e) => {
    if (e.target.classList.contains("scrim")) closeModal();
  });
  modal.addEventListener("keydown", (e) => trapFocus(modal, e));
  // Labels are linked to their fields each time the dialog's content changes.
  new MutationObserver(() => linkLabels(modal)).observe(modal, { childList: true, subtree: true });
  return modal;
}
/** Closes the dialog. Without `force`, a guard can ask the user first. */
async function closeModal(force = false) {
  if (!ui.modalOpen) return;
  const ask = !force && ui.modalGuard?.();
  if (ask && !(await confirmDialog({ title: ask, text: "Your changes in this dialog are lost.", ok: "Discard", danger: true }))) return;
  ui.modalOpen = false;
  ui.modalGuard = null;
  $("#modal-root").innerHTML = "";
  const back = ui.modalReturn;
  ui.modalReturn = null;
  if (back?.isConnected) back.focus();
  else focusCard(ui.drawerKey);
}

/**
 * Closes the Settings page. Without `force`, it asks first when there are
 * changes that are not saved (Save, Discard, Stay). Resolves true when it closed.
 */
async function closeSettings(force = false) {
  if (!ui.settingsOpen) return true;
  if (!force && ui.settingsLeave && !(await ui.settingsLeave())) return false;
  ui.settingsOpen = false;
  ui.settingsLeave = ui.settingsTick = ui.settingsGo = null;
  $("#settings-root").innerHTML = "";
  for (const v of document.querySelectorAll(".center-view, .shell")) v.removeAttribute("inert");
  if (ui.appearanceDraft) {
    ui.appearanceDraft = null;
    applyAppearance();
  }
  if (location.hash.startsWith("#settings")) history.replaceState(history.state, "", location.pathname + location.search);
  const back = ui.settingsReturn;
  ui.settingsReturn = null;
  if (back?.isConnected) back.focus();
  else focusCard(ui.drawerKey);
  return true;
}
/** The part in the address (#settings/<part>), or "". */
const settingsPart = () => /^#settings\/([a-z]+)$/.exec(location.hash)?.[1] || "";
// Back and Forward of a browser: leave Settings (it asks about changes), open it, or go to another part.
window.addEventListener("popstate", async () => {
  const part = settingsPart();
  if (ui.settingsOpen && !part) {
    if (!(await closeSettings())) history.pushState(history.state, "", `#settings/${ui.settingsTab}`);
  } else if (part && !ui.settingsOpen) openSettings(part);
  else if (part) ui.settingsGo?.(part);
});
// The save bar follows the changes. Some changes come from a click, or after a dialog.
for (const ev of ["input", "change", "click", "keyup"]) document.addEventListener(ev, () => ui.settingsOpen && setTimeout(() => ui.settingsTick?.()));
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  // In an answer field, Escape only leaves the field: the text stays.
  if (!ui.modalOpen && e.target.matches?.(".q-answer")) return e.target.blur();
  if (ui.modalOpen) closeModal();
  else if (ui.settingsOpen) {
    e.preventDefault();
    // In a text field, Escape only leaves the field; the next one leaves Settings.
    if (e.target.matches?.("input:not([type=checkbox]):not([type=radio]):not([type=range]), textarea")) e.target.blur();
    else closeSettings();
  }
  else if (ui.laneMenu) {
    const id = ui.laneMenu;
    ui.laneMenu = null;
    renderBoard();
    $(`[data-lane-menu="${CSS.escape(id)}"]`)?.focus();
  } else if (ui.pickMenu) openPickMenu(false);
  else if (ui.dismiss) cancelDismiss(true);
  else if (ui.menuOpen) {
    ui.menuOpen = false;
    renderDrawer();
  } else if (ui.picked.size) clearPicked();
  else if (ui.drawerKey) closeDrawer();
});

async function loadHarnesses() {
  ui.harnesses = await invoke("list_harnesses");
  return ui.harnesses;
}

const OTHER = "__other";

/**
 * A harness picker: provider, model and option selects.
 * `other`: adds an "Other" choice with free text, for a harness that is not in
 * the list. Empty text there means the default of the machine.
 */
function harnessPicker(container, harnesses, value, { seg = false, other = false } = {}) {
  const state = {
    provider: value?.provider || "",
    model: value?.model || "",
    options: [...(value?.options || [])],
  };
  const enabled = harnesses.filter((h) => h.enabled);
  const off = harnesses.filter((h) => !h.enabled);
  // Free text for a harness that is not in the list. Kept when the user looks at other choices.
  const typed = { provider: "", model: "" };
  if (!enabled.find((h) => h.id === state.provider)) {
    const known = harnesses.find((h) => h.id === state.provider);
    if (other && (!known || !enabled.length)) {
      typed.provider = state.provider;
      typed.model = state.model;
      state.provider = OTHER;
    } else state.provider = enabled[0]?.id || (other ? OTHER : "");
  }

  function harness() {
    return harnesses.find((h) => h.id === state.provider);
  }
  function model() {
    return harness()?.models.find((m) => m.slug === state.model);
  }
  function fixModel() {
    if (state.provider === OTHER) return;
    const h = harness();
    if (h && h.models.length && !h.models.find((m) => m.slug === state.model)) state.model = h.defaultModel || h.models[0].slug;
    const m = model();
    const opts = [];
    for (const o of m?.options || []) {
      const cur = state.options.find((x) => x.id === o.id)?.value;
      const pick = o.choices.find((c) => c.id === cur) || o.choices.find((c) => c.isDefault) || o.choices[0];
      if (pick) opts.push({ id: o.id, value: pick.id });
    }
    state.options = opts;
  }
  function draw() {
    fixModel();
    const h = harness();
    const m = model();
    const isOther = state.provider === OTHER;
    const prov = seg
      ? `<div class="seg">${enabled
          .map((x) => `<button type="button" data-prov="${esc(x.id)}" class="${x.id === state.provider ? "on" : ""}" aria-pressed="${x.id === state.provider}">${esc(x.name)}</button>`)
          .join("")}${
          other
            ? `<button type="button" data-prov="${OTHER}" class="${isOther ? "on" : ""}" aria-pressed="${isOther}" title="Enter a harness id that is not in the list">${enabled.length ? "Other" : "Default or other"}</button>`
            : ""
        }</div>`
      : `<select class="input" data-role="prov">${optionsHtml([...enabled.map((x) => [x.id, esc(x.name)]), ...(other ? [[OTHER, "Other…"]] : [])], state.provider)}</select>`;
    const offNote = off.length
      ? `<p class="help">Off in T3 Code: ${off.map((x) => esc(x.name)).join(", ")}.</p>`
      : "";
    if (isOther) {
      const fields = `<div class="row2"><div class="field"><label>Harness id</label><input class="input mono" data-role="other-prov" placeholder="${
        enabled.length ? "for example cursor" : "Machine default"
      }" value="${esc(typed.provider)}" spellcheck="false" autocomplete="off"></div>
        <div class="field"><label>Model id</label><input class="input mono" data-role="other-model" placeholder="Default model" value="${esc(typed.model)}" spellcheck="false" autocomplete="off"></div></div>
        <p class="help">${
          enabled.length || !other
            ? "Enter the ids as T3 Code shows them in its settings, for example cursor and gpt-5.5."
            : "Leave both empty to use that machine's default harness and model."
        }</p>`;
      container.innerHTML = `<div class="field"><label>Harness</label>${prov}</div>${fields}${seg ? offNote : ""}`;
      return;
    }
    const modelField = h?.models.length
      ? `<select class="input" data-role="model">${optionsHtml(h.models.map((x) => [x.slug, esc(x.name)]), state.model)}</select>`
      : `<input class="input mono" data-role="model-text" placeholder="provider/model" value="${esc(state.model)}" spellcheck="false">`;
    const optFields = (m?.options || [])
      .map(
        (o) => `<div class="field"><label>${esc(o.label)}</label><select class="input" data-opt="${esc(o.id)}">${optionsHtml(
          o.choices.map((c) => [c.id, esc(c.label)]),
          state.options.find((x) => x.id === o.id)?.value
        )}</select></div>`
      )
      .join("");
    // One option (most harnesses: reasoning) fits on the same row as harness and model.
    const oneOpt = (m?.options || []).length === 1;
    container.innerHTML = seg
      ? `<div class="field"><label>Harness</label>${prov}</div><div class="row2"><div class="field"><label>Model</label>${modelField}</div>${optFields || "<div></div>"}</div>`
      : oneOpt
        ? `<div class="row3"><div class="field"><label>Harness</label>${prov}</div><div class="field"><label>Model</label>${modelField}</div>${optFields}</div>`
        : `<div class="row2"><div class="field"><label>Harness</label>${prov}</div><div class="field"><label>Model</label>${modelField}</div></div>${
            optFields ? `<div class="row2">${optFields}</div>` : ""
          }`;
  }
  container.classList.add("stack");
  container.addEventListener("click", (e) => {
    const b = e.target.closest("[data-prov]");
    if (!b || b.disabled) return;
    state.provider = b.dataset.prov;
    state.model = "";
    draw();
    container.dispatchEvent(new Event("change", { bubbles: true }));
  });
  container.addEventListener("change", (e) => {
    const el = e.target;
    if (el === container) return;
    if (el.dataset.role === "prov") {
      state.provider = el.value;
      state.model = "";
    } else if (el.dataset.role === "model") state.model = el.value;
    else if (el.dataset.opt) {
      const o = state.options.find((x) => x.id === el.dataset.opt);
      if (o) o.value = el.value;
    } else return;
    draw();
  });
  container.addEventListener("input", (e) => {
    const role = e.target.dataset.role;
    if (role === "model-text") state.model = e.target.value.trim();
    else if (role === "other-prov") typed.provider = e.target.value.trim();
    else if (role === "other-model") typed.model = e.target.value.trim();
  });
  draw();
  return {
    value: () =>
      state.provider === OTHER
        ? { provider: typed.provider, model: typed.provider ? typed.model : "", options: [] }
        : { provider: state.provider, model: state.model, options: state.options },
  };
}
