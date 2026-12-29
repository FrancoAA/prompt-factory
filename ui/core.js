"use strict";
// The base of the page: the snapshot from the backend, the calls to it, and
// small helpers. The other files draw from `snap` and call `call()`.

/** The state from the backend (app.rs → Snapshot). Null until the first one. */
let snap = null;
/** The agents of T3 Code: providers with their models. */
let agents = [];

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (m) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[m]);
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
/** "PAY" of "PAY-12". */
const jiraProject = (key) => key.replace(/-\d+$/, "");

/** Sets the HTML of an element only when it changed: the focus and the scroll stay. */
function setHtml(el, html) {
  if (!el || el._html === html) return false;
  el._html = html;
  el.innerHTML = html;
  return true;
}

/** What the page remembers between two starts. */
const store = {
  get(key, or) {
    try {
      return JSON.parse(localStorage.getItem(key)) ?? or;
    } catch {
      return or;
    }
  },
  set(key, v) {
    try {
      localStorage.setItem(key, JSON.stringify(v));
    } catch {}
  },
};

// ---------------------------------------------------------------- backend

const tauri = window.__TAURI__;

/** Calls a command of the backend (api.rs). An error is its text. */
async function call(name, args = {}) {
  if (tauri) return tauri.core.invoke("call", { name, args });
  const r = await fetch(`/api/${name}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(args) });
  if (!r.ok) throw await r.text();
  return r.json();
}

/** Calls a command and shows its error in a toast. Undefined: it failed. */
async function tell(title, name, args) {
  try {
    return await call(name, args);
  } catch (e) {
    toast("error", title, e);
  }
}

function openUrl(url) {
  if (!tauri) return window.open(url, "_blank", "noopener");
  tauri.core.invoke("open_url", { url }).catch((e) => toast("error", "The link did not open", e));
}

/** Calls `got` with each new snapshot. */
function listen(got) {
  const take = (s) => {
    snap = s;
    got();
  };
  if (tauri) {
    tauri.event.listen("snapshot", (e) => take(JSON.parse(e.payload)));
    return call("snapshot").then(take);
  }
  // A browser (tests): it asks again and again.
  let last = "";
  const ask = async () => {
    try {
      const s = await call("snapshot");
      const text = JSON.stringify(s);
      if (text !== last) take(s);
      last = text;
    } catch {}
    setTimeout(ask, 500);
  };
  return ask();
}

// ---------------------------------------------------------------- time

function span(iso) {
  const min = Math.max(0, Math.floor((Date.now() - Date.parse(iso)) / 60000));
  if (Number.isNaN(min)) return "";
  if (min < 1) return "now";
  if (min < 60) return `${min} min`;
  if (min < 1440) return `${Math.floor(min / 60)} h`;
  return `${Math.floor(min / 1440)} d`;
}
const ago = (iso) => {
  const s = span(iso);
  return !s || s === "now" ? s : `${s} ago`;
};

// ---------------------------------------------------------------- toasts

const TONES = { good: ["checkCircle", "ok"], warn: ["alert", "wait"], error: ["xCircle", "bad"] };

/** Shows a message. `action`: { label, run } for one button. An error stays until it is closed. */
function toast(tone, title, text = "", action) {
  const el = document.createElement("div");
  const [icon, cls] = TONES[tone];
  el.className = "toast";
  el.innerHTML = `<span class="${cls}">${ic(icon)}</span><div><b>${esc(title)}</b>${text ? `<p>${esc(text)}</p>` : ""}</div>${action ? `<button class="btn" data-go>${esc(action.label)}</button>` : ""}<button class="ib" data-x aria-label="Close">${ic("x")}</button>`;
  const close = () => el.remove();
  el.querySelector("[data-x]").onclick = close;
  if (action)
    el.querySelector("[data-go]").onclick = () => {
      close();
      action.run();
    };
  $("#toasts").append(el);
  while ($("#toasts").children.length > 4) $("#toasts").firstChild.remove();
  if (tone !== "error") setTimeout(close, action ? 10000 : 6000);
}

/** The toasts of the backend, each one time. The old ones of a page load do not show again. */
let lastToast = null;
function backendToasts() {
  const list = snap.toasts;
  if (lastToast !== null) for (const t of list) if (t.seq > lastToast) toast(t.tone, t.title, t.text);
  lastToast = list.at(-1)?.seq ?? 0;
}

// ---------------------------------------------------------------- shared parts

const agentName = (id) => agents.find((a) => a.id === id)?.name || (id === "claudeAgent" ? "Claude" : id ? id[0].toUpperCase() + id.slice(1) : "Agent");
const projectName = (id) => snap.projects.find((p) => p.id === id)?.title || "Project";

/** The icon and the colour of a Jira issue type, from the words in its name. */
function typeIcon(name) {
  if (/bug|defect|incident|error/i.test(name)) return ic("bug", "t-bug");
  if (/story|feature|improvement|historia/i.test(name)) return ic("bookmark", "t-story");
  if (/epic|épica/i.test(name)) return ic("zap", "t-epic");
  return ic(name ? "task" : "ticket", name ? "t-task" : "");
}

const select = (id, options, value, label, more = "") =>
  `<span class="pick"><select data-f="${id}" aria-label="${esc(label)}" ${more}>${options
    .map(([v, l]) => `<option value="${esc(v)}" ${v === value ? "selected" : ""}>${esc(l)}</option>`)
    .join("")}</select>${ic("chevronDown")}</span>`;

const check = (id, on, title, small = "") =>
  `<label class="ck"><input type="checkbox" data-f="${id}" ${on ? "checked" : ""}><span><b>${title}</b>${small ? `<small>${small}</small>` : ""}</span></label>`;

async function wearTheme() {
  try {
    const { t3, files } = await call("theme");
    const draw = () => Theme.apply(Theme.resolve(t3, files), { sans: t3.fontSans, mono: t3.fontMono });
    draw();
    window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener("change", draw);
  } catch {}
}
