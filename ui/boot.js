"use strict";
// The appearance, and the start of the app. Loaded last.

// ------------------------------------------------------------ appearance

/** Settings → App → Appearance: the defaults (config.rs, Appearance). */
const APPEARANCE = {
  theme: "", mode: "system", contrast: 100, fontSans: "", fontMono: "", fontSize: 16, fontSizeMono: 13,
  fontSmoothing: true, panelAnimationMs: 220, timestampFormat: "locale", compact: false,
};
/** Phones always have the compact view (styles.css). */
const PHONE = window.matchMedia?.("(max-width: 560px)");

/** The appearance to wear: the one being changed in Settings, else the saved one. */
function appearance() {
  return { ...APPEARANCE, ...(snap?.config?.appearance || {}), ...(ui.appearanceDraft || {}) };
}

let zoomNow = 1;
/** Wears the appearance: theme, contrast, fonts, sizes, compact view, animation. */
function applyAppearance() {
  const a = appearance();
  let pal = Theme.resolve(a, ui.t3Theme, ui.themeList?.themes);
  if (pal) pal = { ...pal, colors: Theme.withContrast(pal.colors, a.contrast) };
  Theme.apply(pal, { sans: a.fontSans || ui.t3Theme?.fontSans || "", mono: a.fontMono || ui.t3Theme?.fontMono || "" });
  const root = document.documentElement;
  root.classList.toggle("compact", !!a.compact || !!PHONE?.matches);
  root.classList.toggle("no-smooth", !a.fontSmoothing);
  root.style.setProperty("--mono-scale", String(a.fontSizeMono / 13));
  root.style.setProperty("--panel-ms", `${a.panelAnimationMs}ms`);
  // The interface size zooms the desktop app's page. A browser has its own zoom.
  const zoom = a.fontSize / 16;
  if (!WEB && zoom !== zoomNow) {
    zoomNow = zoom;
    invoke("set_zoom", { scale: zoom }).catch(() => {});
  }
}

/**
 * Reads T3 Code's theme and the theme files again, then wears the appearance.
 * On focus, so a theme changed in T3 Code or a new theme file shows at once.
 */
let themeSig = "";
async function syncTheme(force = false) {
  const [t3, list] = await Promise.all([invoke("t3_theme").catch(() => null), invoke("list_themes").catch(() => null)]);
  const sig = JSON.stringify([t3, list]);
  if (sig === themeSig && !force) return;
  themeSig = sig;
  ui.t3Theme = t3;
  ui.themeList = list;
  applyAppearance();
}
window.addEventListener("focus", () => syncTheme());
window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", () => syncTheme(true));
PHONE?.addEventListener?.("change", () => applyAppearance());

(async function boot() {
  DEBUG = await T.core.invoke("debug_info").catch(() => null);
  if (DEBUG?.on) {
    $("#btn-debug").classList.remove("hidden");
    debugLine("info", `UI started${WEB ? " in a browser" : ""}, ${innerWidth}×${innerHeight}, ${navigator.userAgent}`);
  }
  document.querySelectorAll(".token-home").forEach((el) => (el.textContent = secretHome()));
  applySidebar();
  ui.board = store.get("board");
  await syncTheme();
  try {
    await T.event.listen("snapshot", (e) => applySnapshot(e.payload));
    // A click on a desktop notification opens its ticket.
    await T.event.listen("open-ticket", (e) => openTicket(e.payload));
    await T.event.listen("ask-close", (e) => askClose(e.payload));
    loadHarnesses().catch(() => {});
    applySnapshot(await invoke("get_state"));
    // A reload keeps the Settings page that was open. The address without it goes
    // first in the history, so Back closes Settings and stays in the app.
    const part = settingsPart();
    if (part) {
      history.replaceState(history.state, "", location.pathname + location.search);
      openSettings(part);
    }
  } catch (err) {
    document.body.innerHTML = `<div class="center-view"><div class="alert error">Prompt Factory could not start: ${esc(err)}</div></div>`;
  }
})();
