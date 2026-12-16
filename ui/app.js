"use strict";

/** True in a browser (Settings → App → Web access), false in the Prompt Factory window. */
const WEB = !window.__TAURI__;
const T = window.__TAURI__ || webBridge();
/**
 * Debug mode (`prompt-factory --debug`): boot() fills this from debug_info. Then each
 * command, its time and its error, and each UI error go to the Prompt Factory log.
 */
let DEBUG = null;
// Frequent calls that say nothing about a problem when they work.
const QUIET_CMDS = new Set(["get_state", "set_attention", "notify"]);
// Commands about a card or a setting of one board. They act on the board the
// viewer looks at, unless the call names another board.
const BOARD_CMDS = new Set(["move_ticket", "retry_hold", "status_moves", "set_jira_status", "set_status_sync", "set_filter", "autopilot_pause", "draft_dispatch"]);
const invoke = (cmd, args) => {
  if (BOARD_CMDS.has(cmd) && args && args.board == null) args = { ...args, board: curBoard().id };
  if (!DEBUG?.on || cmd.startsWith("debug_")) return T.core.invoke(cmd, args);
  const t0 = performance.now();
  const ms = () => Math.round(performance.now() - t0);
  return T.core.invoke(cmd, args).then(
    (v) => {
      if (!QUIET_CMDS.has(cmd) || ms() > 1000) debugLine("info", `${cmd}${debugArgs(args)} ok in ${ms()} ms`);
      return v;
    },
    (e) => {
      debugLine("error", `${cmd}${debugArgs(args)} failed in ${ms()} ms: ${e}`);
      throw e;
    }
  );
};
const debugBuf = [];
let debugTimer = 0;
function debugLine(level, text) {
  if (!DEBUG?.on) return;
  debugBuf.push({ level, text: `${WEB ? "[browser] " : ""}${String(text).slice(0, 4000)}` });
  if (debugBuf.length > 200) debugBuf.splice(0, debugBuf.length - 200);
  clearTimeout(debugTimer);
  debugTimer = setTimeout(() => {
    const lines = debugBuf.splice(0);
    if (lines.length) T.core.invoke("debug_log", { lines }).catch(() => {});
  }, level === "error" ? 0 : 800);
}
/** Command arguments for the log: secrets hidden, long values cut. */
function debugArgs(args) {
  if (!args || !Object.keys(args).length) return "";
  try {
    const s = JSON.stringify(args, (k, v) => (k && /token|secret|value|code|password/i.test(k) && typeof v === "string" && v ? "‹hidden›" : v));
    return ` ${s.length > 300 ? `${s.slice(0, 300)}…` : s}`;
  } catch (_) {
    return " (arguments)";
  }
}
/** An error's message and its stack, for the log. */
const errText = (e) => (e instanceof Error ? `${e.name}: ${e.message}${e.stack ? `\n${e.stack}` : ""}` : String(e));
window.addEventListener("error", (e) =>
  debugLine("error", `JS error: ${e.message}${String(e.filename || "").split("/").pop() ? ` at ${e.filename.split("/").pop()}:${e.lineno}:${e.colno}` : ""}${e.error?.stack ? `\n${e.error.stack}` : ""}`)
);
window.addEventListener("unhandledrejection", (e) => debugLine("error", `Promise rejected and not handled: ${errText(e.reason)}`));
for (const [name, level] of [["error", "error"], ["warn", "info"]]) {
  const orig = console[name].bind(console);
  console[name] = (...a) => {
    orig(...a);
    debugLine(level, `console.${name}: ${a.map((x) => (x instanceof Error ? errText(x) : x && typeof x === "object" ? debugArgs(x).trim() : String(x))).join(" ")}`);
  };
}
/** Where Prompt Factory keeps tokens: the keyring, or the file of debug mode. */
const secretHome = () => "the system keyring";

/**
 * The browser's stand-in for Tauri: commands go to `/api/invoke/<command>`,
 * snapshots come as server-sent events from `/api/events` (src/web.rs).
 */
function webBridge() {
  const handlers = {};
  let started = false;
  let lost = false;
  const fire = (name, payload) => (handlers[name] || []).forEach((f) => f({ payload }));
  // Desktop-only commands: the browser does them itself, or cannot.
  const local = {
    set_attention: ({ count }) => void (document.title = count > 0 ? `(${count}) Prompt Factory` : "Prompt Factory"),
    notify: () => {},
    open_path: () => Promise.reject("Folders open only in the Prompt Factory window, on the computer that runs Prompt Factory."),
  };
  async function call(cmd, args) {
    if (local[cmd]) return local[cmd](args || {});
    let res;
    try {
      res = await fetch(`/api/invoke/${cmd}`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(args || {}),
        credentials: "same-origin",
      });
    } catch (_) {
      throw "Prompt Factory does not answer. Make sure that it runs on its computer.";
    }
    if (res.status === 401) {
      location.reload();
      throw "Sign in again.";
    }
    const data = await res.json().catch(() => null);
    if (!res.ok) throw typeof data === "string" ? data : `Prompt Factory answered with error ${res.status}.`;
    return data;
  }
  function connect() {
    const es = new EventSource("/api/events");
    es.addEventListener("snapshot", (e) => fire("snapshot", JSON.parse(e.data)));
    es.onopen = () => {
      if (!lost) return;
      lost = false;
      toast("Connected to Prompt Factory again", "", "good");
      call("get_state").then((s) => fire("snapshot", s)).catch(() => {});
    };
    es.onerror = () => {
      if (!lost) {
        lost = true;
        toast("Lost the connection to Prompt Factory", "The page tries again. The Prompt Factory window must stay open.", "warn");
      }
      // A stream that the server ended (stop, new token) does not come back by itself.
      if (es.readyState !== EventSource.CLOSED) return;
      setTimeout(async () => {
        const r = await fetch("/api/invoke/get_state", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }).catch(() => null);
        if (r && r.status === 401) location.reload();
        else connect();
      }, 3000);
    };
  }
  return {
    core: { invoke: call },
    event: {
      listen: async (name, f) => {
        (handlers[name] ||= []).push(f);
        if (name === "snapshot" && !started) {
          started = true;
          connect();
        }
      },
    },
  };
}

// Board lanes come from Settings → Lanes. New boards start with these four;
// a board can remove any of them. This list is also the fallback before the first snapshot.
const DEFAULT_LANES = [
  { id: "todo", name: "To Do", actions: [], statuses: [] },
  { id: "inProgress", name: "In Progress", actions: [{ action: "startAgent", from: [], comment: "" }], statuses: [] },
  { id: "qa", name: "QA", actions: [{ action: "startQa", from: [], comment: "" }], statuses: [] },
  { id: "done", name: "Done", actions: [], statuses: [] },
];
/** All boards, in sidebar order. */
const boards = () => snap?.config?.boards || [];
/** The board this viewer looks at (each window and browser has its own). */
function curBoard() {
  const list = boards();
  return list.find((b) => b.id === ui.board) || list[0] || { id: "", name: "Board", icon: "kanban", lanes: DEFAULT_LANES, automation: {}, filter: {}, autopilot: {} };
}
const boardById = (id) => boards().find((b) => b.id === id) || null;
/** Opens a board. The open ticket panel closes when its ticket is not on that board. */
function setBoard(id) {
  if (!boardById(id) || id === curBoard().id) return;
  ui.board = id;
  store.set("board", id);
  ui.project = "all";
  ui.keep.clear();
  ui.laneMenu = null;
  ui.filterOpen = null;
  if (ui.drawerKey && !snap.tickets.some((t) => t.key === ui.drawerKey && t.board === id)) closeDrawer();
}
const lanes = () => (curBoard().lanes?.length ? curBoard().lanes : DEFAULT_LANES);
const lane = (id) => lanes().find((l) => l.id === id);
// Lane roles. No lane id has a meaning of its own: a role comes from the
// lane's place, its steps and the agent pipeline. Same rules as config.rs.
const laneHas = (l, action) => (l?.actions || []).some((s) => s.action === action);
function laneWith(b, first, action) {
  const L = b.lanes || [];
  const f = L.find((l) => l.id === first);
  return (f && laneHas(f, action) ? f : L.find((l) => laneHas(l, action)))?.id || "";
}
// Places: where a card goes after an agent, by place and not by lane id (config.rs `to`).
const TO_NEXT = "@next";
const TO_AGENT = "@agent";
/** The lane id of `target` (a lane id, TO_NEXT, TO_AGENT or "") for a card in `from`. "" = the card stays. */
function laneTarget(b, target, from) {
  const L = b.lanes || [];
  let id = target || "";
  if (id === TO_NEXT) {
    const i = L.findIndex((l) => l.id === from);
    id = i >= 0 ? L[i + 1]?.id || "" : "";
  } else if (id === TO_AGENT) id = agentLaneOf(b);
  return L.some((l) => l.id === id) ? id : "";
}
/** The lane where the implementation agent works ("" = none). */
const agentLaneOf = (b) => laneWith(b, b.automation?.afterFail, "startAgent");
/** The lane that starts QA ("" = none). */
const qaLaneOf = (b) => laneWith(b, laneTarget(b, b.automation?.afterAgent, agentLaneOf(b)), "startQa");
/** The lane for finished work: after a QA pass, else the last lane (also with no QA step). */
const doneLaneOf = (b) => {
  const L = b.lanes || [];
  const qa = qaLaneOf(b);
  return (qa && laneTarget(b, b.automation?.afterPass, qa)) || L[L.length - 1]?.id || "";
};
/** The lane for work in progress: the agent's lane, else the second of three or more, else the first. */
const workLaneOf = (b) => agentLaneOf(b) || (b.lanes || [])[(b.lanes || []).length > 2 ? 1 : 0]?.id || "";
/**
 * True when Jira never fills the lane, so Autopilot may take its tickets from
 * it: no status, drop status or label, and not the first, work or done lane
 * (tickets go there by their Jira category). Same as `Board::board_only`.
 */
const apLaneOk = (b, id) => {
  const l = (b.lanes || []).find((x) => x.id === id);
  return !!l && !(l.statuses || []).length && !l.dropStatus && !l.label && id !== b.lanes[0]?.id && id !== workLaneOf(b) && id !== doneLaneOf(b);
};
/** True when the run's board has a QA step. On a board with none, the agent's result is the end of the agent work. */
const boardHasQa = (r) => !!qaLaneOf(boardById(r?.board) || curBoard());
/** True when the run waits for the user. A finished agent waits only for QA, so not on a board with no QA step. */
const needsYou = (r) => !!r && NEEDS_YOU.has(r.phase) && (r.phase !== "implDone" || boardHasQa(r));
/** What happens after the agent's step, as one sentence ("" = the card stays). */
function afterAgentText(b) {
  const next = (b.lanes || []).find((l) => l.id === laneTarget(b, b.automation?.afterAgent, agentLaneOf(b)));
  if (!next) return "";
  return laneHas(next, "startQa") ? `Then a QA agent checks the work in ${next.name}.` : `Then the card moves to ${next.name}.`;
}
/** A lane status as Jira writes it: the statuses in a lane are lower case. */
const statusName = (k) => (snap?.tickets || []).find((t) => t.status?.toLowerCase() === k.toLowerCase())?.status || k;
/** The Jira status that a move into lane `l` sets, for a text ("" = none). Same order as pick_transition in engine.rs. */
function laneSetsText(l) {
  const can = (s) => !!s && !(l.viewOnly || []).some((v) => v.toLowerCase() === s.toLowerCase());
  if (can(l.dropStatus)) return statusName(l.dropStatus);
  const list = (l.statuses || []).filter(can);
  return list.length === 1 ? statusName(list[0]) : list.length ? `a status of ${l.name}` : "";
}
/** The Jira statuses of the board's tickets that the user put in no lane and not in "No lane". */
function unplacedStatuses(b) {
  const placed = new Set([...(b.noLane || []), ...(b.lanes || []).flatMap((l) => l.statuses || [])]);
  const out = new Map();
  for (const t of snap?.tickets || []) {
    if (t.board === b.id && !t.local && t.status && !placed.has(t.status.toLowerCase())) out.set(t.status.toLowerCase(), t.status);
  }
  return [...out.values()];
}
/** True when the card is in its board's done lane. */
function inDoneLane(t) {
  const b = boardById(t.board) || curBoard();
  return (b.lanes || []).length > 1 && t.column === doneLaneOf(b);
}
/** new | work | qa | done | "" — for the lane's icon and colour. */
function laneRole(l, b = curBoard()) {
  const L = b.lanes || [];
  if (L[0]?.id === l.id) return "new";
  if (L.length > 1 && doneLaneOf(b) === l.id) return "done";
  if (qaLaneOf(b) === l.id) return "qa";
  if (agentLaneOf(b) === l.id) return "work";
  return "";
}
// What a lane can run when a card enters it: the built-in steps, and the
// user's own actions (Settings → Actions) by id.
const BUILTIN_STEPS = {
  startAgent: { name: "Start the implementation agent", icon: "play", hint: "Start an agent" },
  startQa: { name: "Start the QA agent", icon: "shield", hint: "Start QA" },
  openMr: { name: "Open a merge request", icon: "gitMerge", hint: "Open a merge request" },
  comment: { name: "Add a Jira comment", icon: "message", hint: "Add a Jira comment" },
  merge: { name: "Merge when approved", icon: "gitMerge", hint: "Merge when approved" },
};
const KINDS = {
  agent: { name: "Agent", icon: "bot" },
  shell: { name: "Shell command", icon: "terminal" },
  webhook: { name: "Webhook", icon: "webhook" },
};
/** Name, icon and drop hint of a step id. `list`: the custom actions to look in. */
function stepInfo(id, list = snap?.config?.actions || [], board = curBoard()) {
  if (BUILTIN_STEPS[id]) return BUILTIN_STEPS[id];
  if (id.startsWith("stage:")) {
    const st = (board?.stages || []).find((x) => x.id === id.slice(6));
    return st ? { name: st.name, icon: "bot", hint: `Start ${st.name}`, kind: "Stage" } : { name: "Deleted stage", icon: "alert", hint: "" };
  }
  const a = list.find((x) => x.id === id);
  if (!a) return { name: "Deleted action", icon: "alert", hint: "" };
  return { name: a.name, icon: KINDS[a.kind]?.icon || "zap", hint: `Run ${a.name}`, kind: KINDS[a.kind]?.name };
}
/** Where a stage's agent works (Settings → Stages). */
const WORKSPACES = {
  none: { name: "No repository", text: "Reads only the card", short: "Works without a repository." },
  ticket: { name: "The ticket's work", text: "The implementation agent's worktree", short: "Works in the ticket's worktree." },
  repository: { name: "A repository", text: "A T3 Code project, read only", short: "Reads a repository." },
  branch: { name: "A new branch", text: "Its own worktree of a project", short: "Works on a new branch." },
  mergeRequest: { name: "The merge request", text: "A worktree with its code", short: "Works on the merge request's code." },
};
/** "approve → Done · changes → waits for you", for a stage. */
function outcomesLine(st, board = curBoard()) {
  const lane = (id) => (id === TO_NEXT ? "the next lane" : (board?.lanes || []).find((l) => l.id === id)?.name);
  return (st.outcomes || [])
    .map((o) => `${o.name} → ${[lane(o.lane), o.wait ? "waits for you" : ""].filter(Boolean).join(", ") || "stays"}`)
    .join(" · ");
}
/** The lane's steps for a card from the lane `from`. No `from`: all steps. */
const stepsFrom = (l, from) => (l?.actions || []).filter((s) => from == null || !s.from?.length || s.from.includes(from));
const hasStep = (l, id, from) => stepsFrom(l, from).some((s) => s.action === id);
const ACTIVE = new Set(["implementing", "qa"]);

let snap = null; // latest Snapshot from the backend
const ui = {
  /** The main area: "board", or "stats" (ui/stats.js). */
  view: "board",
  /** The number of unreadable saved files when the user hid their banner. */
  loadProblemsSeen: 0,
  // The Jira sync error that the user closed. A new error shows again.
  syncErrorSeen: "",
  /** The id of the board this viewer looks at. See curBoard(). */
  board: null,
  /** The status card of the ticket panel, open or closed, by "<key>|<state>". Unset: the default for the screen. */
  stateOpen: new Map(),
  /** Cards the user moved that the filter hides: they stay until the filter changes. */
  keep: new Set(),
  /** Answers the user types to a readiness check's questions: { [action run id]: [text] }. */
  answers: {},
  /** "Also add my answers to Jira", per action run id. */
  answersToJira: {},
  // Effect items the user unticked: "runId:effectId" → Set of item indexes.
  fxOff: {},
  /** The finding the user dismisses now: { key, i, text }. */
  dismiss: null,
  project: "all",
  search: "",
  drawerKey: null,
  drawerTab: "agent",
  drag: null,
  modalOpen: false,
  settingsOpen: false, // the Settings page covers the window (openSettings)
  harnesses: null,
  filterOpen: null, // name of the open filter menu
  composerOpen: null, // ticket key whose quiet "Message the agent" row is open
  /** The Thread tab's reads, by thread id: { data, at, error, loading, seen }. */
  threadData: {},
  /** The long messages that the user opened in the Thread tab, by item id. */
  threadOpen: new Set(),
  moreOpen: false, // start dialog: the "More" section
  lastAttention: -1,
  busy: new Set(), // "KEY:act" while a panel action runs
  drawerReturn: null, // the card to focus when the panel closes
  /** Comments, attachments and the marked-up description, by ticket: { at, data, error, loading }. */
  details: {},
  replyTo: null, // { key, id, author, authorId } while the Jira comment box answers a comment
};

// Per-viewer layout choices. Storage can be missing (private mode), so every access is guarded.
const store = {
  get(k, d = null) {
    try {
      return localStorage.getItem(`handoff.${k}`) ?? d;
    } catch (_) {
      return d;
    }
  },
  set(k, v) {
    try {
      localStorage.setItem(`handoff.${k}`, String(v));
    } catch (_) {}
  },
};

// ------------------------------------------------------------ icons
// Lucide icons (ISC licence), the set T3 Code uses. Inline SVG, so no assets to load.

const ICONS = {
  x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  more: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  settings:
    '<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
  palette:
    '<path d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z"/><circle cx="13.5" cy="6.5" r=".5" fill="currentColor"/><circle cx="17.5" cy="10.5" r=".5" fill="currentColor"/><circle cx="6.5" cy="12.5" r=".5" fill="currentColor"/><circle cx="8.5" cy="7.5" r=".5" fill="currentColor"/>',
  refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
  external: '<path d="M7 7h10v10"/><path d="M7 17 17 7"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  download: '<path d="M12 15V3"/><path d="m7 10 5 5 5-5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>',
  checkCircle: '<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>',
  xCircle: '<circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/>',
  alert: '<circle cx="12" cy="12" r="10"/><path d="M12 8v4"/><path d="M12 16h.01"/>',
  help: '<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>',
  loader: '<path d="M21 12a9 9 0 1 1-6.219-8.56"/>',
  branch: '<path d="M6 3v12"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  terminal: '<path d="m4 17 6-6-6-6"/><path d="M12 19h8"/>',
  webhook:
    '<path d="M18 16.98h-5.99c-1.1 0-1.95.94-2.48 1.9A4 4 0 0 1 2 17c.01-.7.2-1.4.57-2"/><path d="m6 17 3.13-5.78c.53-.97.1-2.18-.5-3.1a4 4 0 1 1 6.89-4.06"/><path d="m12 6 3.13 5.73C15.66 12.7 16.9 13 18 13a4 4 0 0 1 0 8"/>',
  arrowUp: '<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>',
  shield: '<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>',
  bug: '<path d="M12 20v-9"/><path d="M14 7a4 4 0 0 1 4 4v3a6 6 0 0 1-12 0v-3a4 4 0 0 1 4-4z"/><path d="M14.12 3.88 16 2"/><path d="M21 21a4 4 0 0 0-3.81-4"/><path d="M21 5a4 4 0 0 1-3.55 3.97"/><path d="M22 13h-4"/><path d="M3 21a4 4 0 0 1 3.81-4"/><path d="M3 5a4 4 0 0 0 3.55 3.97"/><path d="M6 13H2"/><path d="m8 2 1.88 1.88"/><path d="M9 7.13V6a3 3 0 1 1 6 0v1.13"/>',
  bookmark: '<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"/>',
  zap: '<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>',
  chevronsUp: '<path d="m17 11-5-5-5 5"/><path d="m17 18-5-5-5 5"/>',
  chevronUp: '<path d="m18 15-6-6-6 6"/>',
  chevronDown: '<path d="m6 9 6 6 6-6"/>',
  equal: '<path d="M5 9h14"/><path d="M5 15h14"/>',
  inbox: '<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>',
  kanban: '<path d="M6 5v11"/><path d="M12 5v6"/><path d="M18 5v14"/>',
  reply: '<polyline points="9 10 4 15 9 20"/><path d="M20 4v7a4 4 0 0 1-4 4H4"/>',
  rotate: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  bot: '<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/>',
  circle: '<circle cx="12" cy="12" r="10"/>',
  circleDashed:
    '<path d="M10.1 2.18a10 10 0 0 1 3.8 0"/><path d="M13.9 21.82a10 10 0 0 1-3.8 0"/><path d="M17.61 3.72a10 10 0 0 1 2.69 2.7"/><path d="M2.18 13.9a10 10 0 0 1 0-3.8"/><path d="M20.28 17.61a10 10 0 0 1-2.7 2.69"/><path d="M21.82 10.1a10 10 0 0 1 0 3.8"/><path d="M3.72 6.39a10 10 0 0 1 2.7-2.69"/><path d="M6.39 20.28a10 10 0 0 1-2.69-2.7"/>',
  circleHalf: '<circle cx="12" cy="12" r="10"/><path d="M12 2a10 10 0 0 1 0 20z" fill="currentColor" stroke="none"/>',
  ticket: '<path d="M2 9a3 3 0 0 1 0 6v2a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-2a3 3 0 0 1 0-6V7a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2Z"/><path d="M13 5v2"/><path d="M13 17v2"/><path d="M13 11v2"/>',
  thread: '<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>',
  list: '<path d="M3 12h.01"/><path d="M3 18h.01"/><path d="M3 6h.01"/><path d="M8 12h13"/><path d="M8 18h13"/><path d="M8 6h13"/>',
  sliders: '<path d="M10 5H3"/><path d="M12 19H3"/><path d="M14 3v4"/><path d="M16 17v4"/><path d="M21 12h-9"/><path d="M21 19h-5"/><path d="M21 5h-7"/><path d="M8 10v4"/><path d="M8 12H3"/>',
  columns: '<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/><path d="M15 3v18"/>',
  globe: '<circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>',
  link: '<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>',
  unlink: '<path d="m18.84 12.25 1.72-1.71h-.02a5.004 5.004 0 0 0-.12-7.07 5.006 5.006 0 0 0-6.95 0l-1.72 1.71"/><path d="m5.17 11.75-1.71 1.71a5.004 5.004 0 0 0 .12 7.07 5.006 5.006 0 0 0 6.95 0l1.71-1.71"/><path d="M8 2v3"/><path d="M2 8h3"/><path d="M16 19v3"/><path d="M19 16h3"/>',
  server: '<rect width="20" height="8" x="2" y="2" rx="2"/><rect width="20" height="8" x="2" y="14" rx="2"/><path d="M6 6h.01"/><path d="M6 18h.01"/>',
  gitMerge: '<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M6 21V9a9 9 0 0 0 9 9"/>',
  filter: '<path d="M22 3H2l8 9.46V19l4 2v-8.54z"/>',
  calendar: '<path d="M8 2v4"/><path d="M16 2v4"/><rect width="18" height="18" x="3" y="4" rx="2"/><path d="M3 10h18"/>',
  calendarPlus: '<path d="M8 2v4"/><path d="M16 2v4"/><path d="M21 13V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h8"/><path d="M3 10h18"/><path d="M16 19h6"/><path d="M19 16v6"/>',
  user: '<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>',
  repo: '<path d="M9 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v5"/><circle cx="13" cy="12" r="2"/><path d="M18 19c-2.8 0-5-2.2-5-5v8"/><circle cx="20" cy="19" r="2"/>',
  sprint: '<path d="M20 10c0-4.4-3.6-8-8-8s-8 3.6-8 8 3.6 8 8 8h8"/><path d="m16 14 4 4-4 4"/>',
  tag: '<path d="M12.59 2.59A2 2 0 0 0 11.17 2H4a2 2 0 0 0-2 2v7.17a2 2 0 0 0 .59 1.42l8.7 8.7a2.43 2.43 0 0 0 3.42 0l6.58-6.58a2.43 2.43 0 0 0 0-3.42z"/><circle cx="7.5" cy="7.5" r=".5" fill="currentColor"/>',
  box: '<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>',
  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
  upload: '<path d="M12 3v12"/><path d="m17 8-5-5-5 5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>',
  copy: '<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  arrowRight: '<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>',
  message: '<path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z"/>',
  stop: '<rect width="14" height="14" x="5" y="5" rx="2"/>',
  panelLeft: '<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>',
  paperclip: '<path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551"/>',
  image: '<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  pencil: '<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>',
  send: '<path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/><path d="m21.854 2.147-10.94 10.939"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
  chevronLeft: '<path d="m15 18-6-6 6-6"/>',
  chevronRight: '<path d="m9 18 6-6-6-6"/>',
  chart: '<path d="M3 3v16a2 2 0 0 0 2 2h16"/><path d="M18 17V9"/><path d="M13 17V5"/><path d="M8 17v-3"/>',
  pilot: '<polygon points="3 11 22 2 13 21 11 13 3 11"/>',
  pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
  clock: '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>',
  wallet: '<path d="M19 7V4a1 1 0 0 0-1-1H5a2 2 0 0 0 0 4h15a1 1 0 0 1 1 1v4h-3a2 2 0 0 0 0 4h3a1 1 0 0 0 1-1v-2a1 1 0 0 0-1-1"/><path d="M3 5v14a2 2 0 0 0 2 2h15a1 1 0 0 0 1-1v-4"/>',
  compass: '<circle cx="12" cy="12" r="10"/><path d="m16.24 7.76-2.12 6.36-6.36 2.12 2.12-6.36 6.36-2.12z"/>',
  eye: '<path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/>',
  monitor: '<rect width="20" height="14" x="2" y="3" rx="2"/><path d="M8 21h8"/><path d="M12 17v4"/>',
};

/** An inline Lucide icon. `cls` adds classes such as "spin". */
function ic(name, cls = "") {
  return `<svg class="i ${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name] || ""}</svg>`;
}
const spinner = () => `<span class="st spinner">${ic("loader")}</span>`;
// Static markup marks icon slots with data-icon.
document.querySelectorAll("[data-icon]").forEach((el) => (el.innerHTML = ic(el.dataset.icon)));

// ------------------------------------------------------------ helpers

const $ = (sel, root = document) => root.querySelector(sel);
const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const clip = (s, n) => {
  s = String(s ?? "").replace(/\s+/g, " ").trim();
  return s.length > n ? s.slice(0, n - 1) + "…" : s;
};
/** `<option>` tags for `[value, label]` pairs. The label is HTML. `cur` is the selected value. */
const optionsHtml = (pairs, cur) => pairs.map(([v, l]) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${l}</option>`).join("");
/** An error box with an icon. `title` is bold text before the error. */
const errorHtml = (err, title = "") => `<div class="alert error">${ic("alert")}<div class="alert-body">${title ? `<b>${title}</b>` : ""}${esc(err)}</div></div>`;
/** Shows `err` in the error box `box`, after the bold `title` when there is one. */
function showError(box, err, title = "") {
  if (title) box.innerHTML = `${ic("alert")}<div class="alert-body"><b>${esc(title)}</b>${esc(err)}</div>`;
  else box.textContent = String(err);
  box.classList.remove("hidden");
}
/**
 * Runs `fn` while `btn` shows a spinner and `label`. When `fn` fails, `errBox`
 * shows the error, after the bold `title` when there is one. Then the button
 * comes back as it was.
 */
async function busy(btn, label, errBox, fn, title = "") {
  const old = btn.innerHTML;
  errBox.classList.add("hidden");
  btn.disabled = true;
  btn.innerHTML = `${spinner()}${label}`;
  try {
    await fn();
  } catch (err) {
    showError(errBox, err, title);
  } finally {
    btn.disabled = false;
    btn.innerHTML = old;
  }
}
function ago(ts) {
  if (!ts) return "";
  const s = Math.max(0, (Date.now() - new Date(ts).getTime()) / 1000);
  if (s < 60) return `${Math.floor(s)}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
  return `${Math.floor(s / 86400)}d`;
}
/** Settings → App → Appearance → Timestamp format: the system's, 12-hour or 24-hour. */
function hourOpts() {
  const f = appearance().timestampFormat;
  return { hour: "numeric", minute: "2-digit", ...(f === "12-hour" ? { hour12: true } : f === "24-hour" ? { hourCycle: "h23" } : {}) };
}
function clock(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  const sameDay = d.toDateString() === new Date().toDateString();
  const t = d.toLocaleTimeString([], hourOpts());
  return sameDay ? t : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${t}`;
}
/** A date for a field: the year shows when it is not this year. */
function day(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return "";
  const year = d.getFullYear() !== new Date().getFullYear();
  const date = d.toLocaleDateString([], { month: "short", day: "numeric", ...(year ? { year: "numeric" } : {}) });
  return `${date}, ${d.toLocaleTimeString([], hourOpts())}`;
}
/** How long ago, in words: "today", "3 days ago", "2 months ago", "1 year ago". */
function since(ts) {
  const days = Math.floor((Date.now() - new Date(ts).getTime()) / 86400000);
  if (!(days >= 0)) return "";
  const n = (v, unit) => `${v} ${unit}${v === 1 ? "" : "s"} ago`;
  if (days < 1) return "today";
  if (days < 2) return "yesterday";
  if (days < 30) return n(days, "day");
  if (days < 365) return n(Math.floor(days / 30), "month");
  return n(Math.floor(days / 365), "year");
}
/** The date only: the year shows when it is not this year. */
function date(ts) {
  const d = new Date(ts);
  if (!ts || isNaN(d)) return "";
  return d.toLocaleDateString([], { month: "short", day: "numeric", ...(d.getFullYear() !== new Date().getFullYear() ? { year: "numeric" } : {}) });
}
function initials(name) {
  return String(name || "?").split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join("");
}
function typeClass(t) {
  t = (t || "").toLowerCase();
  if (t === "merge request") return "mr";
  if (t.includes("bug")) return "bug";
  if (t.includes("story")) return "story";
  if (t.includes("epic")) return "epic";
  return "task";
}
const TYPE_ICON = { bug: "bug", story: "bookmark", epic: "zap", task: "check", mr: "gitMerge" };
/** A card that a GitLab source made: its key is `group/app!12`. */
const isMrCard = (t) => !!t?.source && String(t.key).includes("!");
/** A key for tight places: `group/app!12` becomes `app!12`. Other keys stay. */
const keyLabel = (key) => (String(key).includes("!") ? String(key).split("/").pop() : key);
/** The short name of an MR card: `!12`, and its project. */
const mrRef = (t) => {
  const i = String(t.key).lastIndexOf("!");
  return { iid: t.key.slice(i), project: t.key.slice(0, i) };
};
function typeIcon(t) {
  const c = typeClass(t);
  return `<span class="type-ic ${c}" title="${esc(t)}">${ic(TYPE_ICON[c])}</span>`;
}
/** Jira priority as an icon: red double chevron, amber chevron, blue chevron, or equal bars. */
function prioIcon(p) {
  if (!p) return "";
  const s = p.toLowerCase();
  const [cls, name] = /highest|critical|blocker|urgent/.test(s)
    ? ["top", "chevronsUp"]
    : /high/.test(s)
      ? ["hi", "chevronUp"]
      : /low/.test(s)
        ? ["lo", "chevronDown"]
        : ["", "equal"];
  return `<span class="prio ${cls}" title="${esc(p)} priority">${ic(name)}</span>`;
}
/** A stable hue for a Jira project tile. */
/** The icons a board can have (Settings → Board). */
const BOARD_ICONS = ["kanban", "gitMerge", "bug", "shield", "ticket", "bot", "zap", "inbox", "list", "box", "terminal", "globe", "server", "eye", "compass"];
function tileColor(key) {
  let h = 0;
  for (const ch of String(key)) h = (h * 31 + ch.charCodeAt(0)) % 360;
  return `oklch(0.72 0.12 ${h})`;
}
const NEEDS_YOU = new Set(["needsInput", "needsYou", "failed", "implDone", "stopped"]);
function harnessLabel(h) {
  if (!h || !h.provider) return "";
  const prov = providerName(h.provider);
  const model = modelName(h.provider, h.model);
  const effort = (h.options || []).find((o) => o.value)?.value;
  return [prov, model, effort ? cap(effort) : ""].filter(Boolean).join(" · ");
}
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);
function providerName(id) {
  const h = (ui.harnesses || []).find((x) => x.id === id);
  return h ? h.name : { claudeAgent: "Claude", codex: "Codex", opencode: "OpenCode", cursor: "Cursor", antigravity: "Antigravity" }[id] || id;
}
function modelName(provider, slug) {
  const h = (ui.harnesses || []).find((x) => x.id === provider);
  const m = h && h.models.find((m) => m.slug === slug);
  return m ? m.name.replace(/^Claude\s+/, "") : slug;
}
async function openUrl(url) {
  if (!url) return;
  if (WEB) {
    // Open the tab now, while the click still allows a new window.
    const w = window.open("", "_blank");
    try {
      const to = await invoke("resolve_link", { url });
      if (w) {
        w.opener = null;
        w.location.href = to;
      } else window.open(to, "_blank", "noopener");
    } catch (e) {
      w?.close();
      toast("Could not open the link", e, "error");
    }
    return;
  }
  try {
    await invoke("open_url", { url });
  } catch (e) {
    toast("Could not open the link", e, "error");
  }
}
/** Replaces an element's HTML only when it changed, so text selection and scroll stay. */
function setHtml(el, html) {
  if (el._html === html) return;
  el._html = html;
  // A redraw must not take a text field away from the user while they type.
  const a = document.activeElement;
  const field = a && el.contains(a) ? a.dataset?.field : null;
  const sel = field ? [a.selectionStart, a.selectionEnd, a.scrollTop] : null;
  el.innerHTML = html;
  if (!field) return;
  const n = el.querySelector(`[data-field="${CSS.escape(field)}"]`);
  if (!n) return;
  n.focus({ preventScroll: true });
  try {
    n.setSelectionRange(sel[0], sel[1]);
  } catch (_) {}
  n.scrollTop = sel[2];
}
const TOAST_ICON = { error: "xCircle", good: "checkCircle", warn: "alert", "": "bot" };
const MAX_TOASTS = 3;
/**
 * A toast. `key`: a ticket that waits for the user. Such a toast stays until
 * a click, and the click opens the ticket.
 */
function toast(title, body = "", kind = "", { key = null, action = null } = {}) {
  const el = document.createElement("div");
  el.className = `toast ${kind} ${key ? "sticky" : ""}`;
  el.setAttribute("role", kind === "error" || key ? "alert" : "status");
  el.innerHTML = `<span class="st">${ic(TOAST_ICON[kind] || "bot")}</span><div class="tx"><b>${esc(title)}</b>${
    body ? `<span class="body">${esc(String(body))}</span>` : ""
  }${key ? `<span class="act">Open ${esc(keyLabel(key))} ${ic("arrowRight")}</span>` : ""}${
    action ? `<button class="btn outline xs t-act">${esc(action.label)}</button>` : ""
  }</div><button class="x" aria-label="Close">${ic("x")}</button>`;
  el.onclick = (e) => {
    el.remove();
    if (action && e.target.closest(".t-act")) return action.run();
    if (key && !e.target.closest(".x")) openTicket(key);
  };
  const box = $("#toasts");
  // A ticket toast replaces the old toast of the same ticket.
  if (key) box.querySelectorAll(`.toast[data-key="${CSS.escape(key)}"]`).forEach((t) => t.remove());
  if (key) el.dataset.key = key;
  // The same message again replaces the old toast, so a repeated error takes one place.
  el.dataset.msg = `${title}\n${body}`;
  box.querySelectorAll(".toast").forEach((t) => t.dataset.msg === el.dataset.msg && t.remove());
  box.appendChild(el);
  // Keep at most a few: drop the oldest that can go first.
  const all = [...box.children];
  for (const t of all) {
    if (box.children.length <= MAX_TOASTS) break;
    if (!t.classList.contains("sticky") || all.filter((x) => x.classList.contains("sticky")).length > MAX_TOASTS) t.remove();
  }
  if (!key) setTimeout(() => el.remove(), kind === "error" || action ? 10000 : 6000);
}
/** Copies text. The Clipboard API can be missing in the webview; then a hidden text area does it. */
async function copyText(text, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
  } catch (_) {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.cssText = "position:fixed;opacity:0";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
  toast(what, text, "good");
}

// ---- focus helpers for dialogs, the panel and menus

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex="-1"])';
function focusables(root) {
  return [...root.querySelectorAll(FOCUSABLE)].filter((el) => el.offsetParent !== null || el === document.activeElement);
}
/** Tab and Shift+Tab stay inside `root`. */
function trapFocus(root, e) {
  if (e.key !== "Tab") return;
  const f = focusables(root);
  if (!f.length) return;
  const first = f[0];
  const last = f[f.length - 1];
  if (e.shiftKey && document.activeElement === first) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && (document.activeElement === last || !root.contains(document.activeElement))) {
    e.preventDefault();
    first.focus();
  }
}
/** Arrow keys, Home and End move between the items of an open menu. */
document.addEventListener("keydown", (e) => {
  const menu = e.target.closest?.('[role="menu"]');
  if (!menu || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const items = [...menu.querySelectorAll('[role^="menuitem"]:not([disabled])')];
  if (!items.length) return;
  e.preventDefault();
  const i = items.indexOf(document.activeElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
  items[next].focus();
});
/** Each label in a field names its control, so a click on it works and screen readers read it. */
let labelSeq = 0;
function linkLabels(root) {
  root.querySelectorAll(".field").forEach((f) => {
    const label = f.querySelector(":scope > label");
    const ctl = f.querySelector(":scope > input, :scope > select, :scope > textarea, :scope > .seg");
    if (!label || !ctl) return;
    if (ctl.classList.contains("seg")) {
      if (!label.id) label.id = `lbl-${++labelSeq}`;
      ctl.setAttribute("role", "group");
      ctl.setAttribute("aria-labelledby", label.id);
      return;
    }
    if (!ctl.id) ctl.id = `fld-${++labelSeq}`;
    label.htmlFor = ctl.id;
  });
}

/**
 * The app's own confirm dialog, over any other dialog.
 * Resolves true when the user confirms.
 */
/**
 * Asks a question. Resolves true for `ok`, false for Cancel (or `no`), and
 * "alt" for the optional third button `alt`.
 */
function confirmDialog({ title, text = "", ok = "OK", danger = false, alt = "", no = "Cancel" }) {
  return new Promise((resolve) => {
    const back = document.activeElement;
    const layer = document.createElement("div");
    layer.className = "scrim confirm-layer";
    layer.innerHTML = `<div class="modal confirm" role="alertdialog" aria-modal="true" aria-labelledby="cf-t" aria-describedby="cf-p">
      <div class="mh"><div><h2 id="cf-t">${esc(title)}</h2>${text ? `<p id="cf-p">${esc(text)}</p>` : ""}</div></div>
      <div class="mf"><span class="spacer"></span><button class="btn ghost" data-cf="no">${esc(no)}</button>${alt ? `<button class="btn danger-outline" data-cf="alt">${esc(alt)}</button>` : ""}<button class="btn ${danger ? "danger-outline" : "primary"}" data-cf="yes">${esc(ok)}</button></div></div>`;
    const done = (v) => {
      layer.remove();
      back?.focus?.();
      resolve(v);
    };
    layer.addEventListener("pointerdown", (e) => e.target === layer && done(false));
    layer.addEventListener("click", (e) => {
      const b = e.target.closest("[data-cf]");
      if (b) done(b.dataset.cf === "alt" ? "alt" : b.dataset.cf === "yes");
    });
    layer.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Escape") done(false);
      trapFocus(layer, e);
    });
    document.body.appendChild(layer);
    layer.querySelector('[data-cf="yes"]').focus();
  });
}
/** The ticket's agent run when it is on the board the viewer looks at. */
function run(key) {
  const r = snap?.runs?.[key] || null;
  return r && (!r.board || r.board === curBoard().id) ? r : null;
}
/** The ticket's agent run on any board. */
function runAny(key) {
  return snap?.runs?.[key] || null;
}
/** The ticket's card on the board the viewer looks at, else its card on another board. */
function ticket(key) {
  const all = snap?.tickets || [];
  return all.find((t) => t.key === key && t.board === curBoard().id) || all.find((t) => t.key === key) || null;
}
/** The tickets of the board the viewer looks at. */
const boardTickets = () => (snap?.tickets || []).filter((t) => t.board === curBoard().id);
/**
 * Opens a ticket from outside its board (a notification, the sidebar, a
 * toast): first the board of its agent run, or `board`, or the board that
 * shows it, then the panel.
 */
function openTicket(key, board = null) {
  const r = runAny(key);
  const to = (board && boardById(board) && board) || (r?.board && boardById(r.board) && r.board) || (ticket(key)?.board ?? null);
  if (to && to !== curBoard().id) {
    setBoard(to);
    ui.view = "board";
    render();
  }
  if (ticket(key)) openDrawer(key);
}
function isBusy(r) {
  return !!r && (r.live || ACTIVE.has(r.phase));
}

/**
 * The agent thread that the panel shows for the card (the Thread tab, the
 * card's thread button, the T key): { id, link, label, kind, state, logId }.
 * kind: impl | qa | step (a stage or an action). state: input (waits for
 * the user), running, stopped, or "". In order: the thread that waits for the
 * user, works or was stopped; else the thread of the agent step of the
 * card's lane; else the agent that the user can message (the implementation
 * agent), else the newest step thread.
 */
function laneThread(t) {
  if (!t) return null;
  const r = run(t.key);
  const agentTh = (qa) => {
    const th = qa ? r?.qaThread : r?.implThread;
    if (!th?.id) return null;
    const mine = (r.waitingOn || "implement") === (qa ? "qa" : "implement");
    const state =
      r.phase === "needsInput" && mine ? "input" : r.phase === "stopped" && mine ? "stopped" : r.phase === (qa ? "qa" : "implementing") ? "running" : "";
    const b = boardById(r.board) || curBoard();
    const where = (b.lanes || []).find((l) => l.id === (qa ? qaLaneOf(b) : agentLaneOf(b)))?.name || "";
    return { id: th.id, link: th.link, kind: qa ? "qa" : "impl", label: qa ? "QA agent" : r.qaThread ? "Implementation agent" : "Agent", state, where };
  };
  const steps = (snap?.actionRuns || []).filter((x) => x.key === t.key && x.thread && (!x.board || x.board === t.board)).reverse();
  const stepTh = (x) => ({ id: x.thread, link: x.link, kind: "step", logId: x.id, label: x.name, where: x.lane || "", state: ["running", "input", "stopped"].includes(x.state) && !x.cleared ? x.state : "" });
  const impl = agentTh(false);
  const qa = agentTh(true);
  const all = [impl, qa, ...steps.map(stepTh)].filter(Boolean);
  const live = ["input", "running", "stopped"].map((s) => all.find((th) => th.state === s)).find(Boolean);
  if (live) return live;
  const l = lane(t.column);
  if (l) {
    if (qa && hasStep(l, "startQa")) return qa;
    if (impl && hasStep(l, "startAgent")) return impl;
    const x = steps.find((y) => y.lane === l.name);
    if (x) return stepTh(x);
  }
  return impl || all[0] || null;
}
/** What a thread does now, for a tooltip. */
const threadState = (th) => ({ input: "Waiting for you", running: "Working", stopped: "Stopped" })[th.state] || "";
/** Opens the card's agent thread in T3 Code (the `T` key). False when it has none. */
function openAgentThread(key) {
  const th = key && laneThread(ticket(key));
  if (th?.link) openUrl(th.link);
  return !!th?.link;
}

document.addEventListener("click", (e) => {
  const a = e.target.closest("[data-url]");
  if (a) {
    e.preventDefault();
    openUrl(a.dataset.url);
  }
});

// ------------------------------------------------------------ state flow

function applySnapshot(next) {
  // A command's answer can arrive after a newer event: keep the newer state.
  if (snap && next && next.seq < snap.seq) return;
  const prev = snap;
  snap = next;
  notifyChanges(prev, next);
  render();
  if (JSON.stringify(prev?.config?.appearance) !== JSON.stringify(next?.config?.appearance)) applyAppearance();
}

/**
 * Tells the user what changed. A ticket that now waits for the user gets a
 * toast that stays, and a desktop notification when the window is not in focus.
 */
function notifyChanges(prev, next) {
  if (!prev) return;
  const away = !document.hasFocus();
  const say = (key, title, body, kind, needsYou = false) => {
    toast(title, body, kind, needsYou ? { key } : {});
    if (needsYou && away) invoke("notify", { key, title, body: String(body || "") }).catch(() => {});
  };
  for (const [key, r] of Object.entries(next.runs || {})) {
    const pm = prev.runs?.[key]?.mr;
    if (r.mr && !pm) say(key, `${key}: merge request !${r.mr.iid}`, mrLine(r.mr), "good");
    else if (r.mr && pm && r.mr.pipelineStatus !== pm.pipelineStatus && r.mr.pipelineStatus === "failed") say(key, `${key}: pipeline failed`, `Merge request !${r.mr.iid}`, "error", true);
    else if (r.mr && pm && r.mr.state === "merged" && pm.state !== "merged") say(key, `${key}: merge request !${r.mr.iid} merged`, "", "good");
    if (r.mrStep === "error" && prev.runs?.[key]?.mrStep !== "error") say(key, `${key}: could not open the merge request`, clip(r.mrError, 160), "error", true);
  }
  const before = new Map((prev.actionRuns || []).map((x) => [x.id, x.state]));
  for (const x of next.actionRuns || []) {
    const was = before.get(x.id);
    if (x.state === "running" || (was && was !== "running")) continue;
    // A quick shell or webhook step of a move is quiet when it works; the panel lists it.
    const named = x.outcome ? `${x.name}: ${x.outcome}` : x.name;
    if (x.state === "ok") {
      if (x.kind === "agent" || x.kind === "stage" || !x.lane) say(x.key, x.kind === "stage" ? `${keyLabel(x.key)}: ${named}` : `${keyLabel(x.key)}: ${x.name} finished`, clip(x.detail, 140), "good");
    }
    else if (x.state === "waits") say(x.key, `${keyLabel(x.key)}: ${named}`, clip(x.detail, 140), "warn", true);
    else if (x.state === "input") say(x.key, `${keyLabel(x.key)}: ${x.name} waits for your answer`, "Answer it in the Thread tab.", "warn", true);
    else say(x.key, `${keyLabel(x.key)}: ${x.name} failed`, clip(x.detail, 160), "error");
  }
  for (const [key, r] of Object.entries(next.runs || {})) {
    const p = prev.runs?.[key];
    if (!p || (p.phase === r.phase && p.pendingRequests === r.pendingRequests)) continue;
    const title = `${key}: ${runLine(r)}`;
    if (r.phase === "needsInput") say(key, title, r.pendingRequests > 0 ? "Answer the approval in T3 Code." : clip(r.question, 140), "warn", true);
    else if (r.phase === "implDone") {
      if (boardHasQa(r)) say(key, title, "Automatic QA is off for this run. Start QA from the ticket.", "warn", true);
      else say(key, title, r.implThread?.branch || r.branch || "", "good");
    }
    else if (r.phase === "qa" && p.phase !== "qa") say(key, title, `QA agent: ${harnessLabel(r.qa)}`);
    else if (r.phase === "passed" && p.phase !== "passed") say(key, title, clip(r.qaSummary, 140), "good");
    else if (r.phase === "needsYou") say(key, title, r.question || "Send the findings back, or mark the ticket done.", "error", true);
    else if (r.phase === "failed") {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      say(key, title, ev ? ev.text : "", "error", true);
    } else if (r.phase === "implementing" && p.phase === "qa")
      say(key, `${key}: QA failed · ${r.findings.length} finding${r.findings.length === 1 ? "" : "s"}`, `Sent back to ${harnessLabel(r.implement)}.`, "warn");
  }
}

/**
 * The runs of all boards with their card: [ticket, run], one per run. The
 * card is the one on the run's board.
 */
function runCards() {
  const all = snap?.tickets || [];
  return Object.values(snap?.runs || {})
    .map((r) => [all.find((t) => t.key === r.key && t.board === r.board) || all.find((t) => t.key === r.key), r])
    .filter(([t]) => t);
}
/** Tickets that wait for the user on any board, the oldest wait first. */
function needsYouList() {
  const all = snap?.tickets || [];
  // A stage run that needs the user: the newest run of its stage on the card, on a card with no agent run.
  const newest = new Map();
  for (const x of snap?.actionRuns || []) if (x.kind === "stage") newest.set(`${x.board}|${x.key}|${x.action}`, x);
  const stages = [...newest.values()]
    .filter((x) => stageNeeds(x) && !snap.runs?.[x.key])
    .map((x) => [all.find((t) => t.key === x.key && t.board === x.board) || all.find((t) => t.key === x.key), { stage: x, key: x.key, board: x.board, phaseSince: x.finished }])
    .filter(([t]) => t);
  return [...runCards().filter(([, r]) => needsYou(r)), ...stages].sort((a, b) => String(a[1].phaseSince).localeCompare(String(b[1].phaseSince)));
}
/** The window title shows the count: "(2) Prompt Factory". */
function syncAttention() {
  const n = snap?.board ? needsYouList().length : 0;
  if (n === ui.lastAttention) return;
  const urgent = n > ui.lastAttention && ui.lastAttention >= 0;
  ui.lastAttention = n;
  invoke("set_attention", { count: n, urgent }).catch(() => {});
}

function render() {
  if (!snap) return;
  // The board shows with Jira, or without it when the user chose that. The
  // setup checklist shows before it, and also while T3 Code is not installed,
  // until the user skips it.
  const loading = snap.starting && !snap.board;
  const setup = !loading && (!snap.board || (!snap.t3Installed && !snap.config.setup?.skipped));
  const onBoard = !loading && !setup;
  $("#loading-view").classList.toggle("hidden", !loading);
  $("#connect-view").classList.toggle("hidden", !setup);
  $("#board-view").classList.toggle("hidden", !onBoard);
  if (loading) return;
  syncAttention();
  if (setup) return renderConnect();
  renderShell();
  if (!ui.drag) renderBoard();
  renderDrawer();
}

// ------------------------------------------------------------ connect

let connectFilled = false;
function renderConnect() {
  if (!connectFilled) {
    $("#c-site").value = snap.config.jira.site || "";
    $("#c-email").value = snap.config.jira.email || "";
    $("#c-token-hint").textContent = snap.config.jira.site ? "· leave empty to use the saved token" : "";
    connectFilled = true;
  }
  const errBox = $("#c-error");
  if (snap.syncError && snap.config.jira.site) {
    errBox.textContent = snap.syncError;
    errBox.classList.remove("hidden");
  }
  renderSetup();
}

$("#connect-form").addEventListener("submit", (e) => {
  e.preventDefault();
  busy($("#c-submit"), "Connecting…", $("#c-error"), async () => {
    const s = await invoke("connect_jira", {
      site: $("#c-site").value,
      email: $("#c-email").value,
      token: $("#c-token").value,
    });
    $("#c-token").value = "";
    applySnapshot(s);
    if (s.me) toast(`Connected as ${s.me.displayName}`, `${s.tickets.length} tickets on the board.`, "good");
  });
});

$("#c-local").addEventListener("click", async () => {
  try {
    applySnapshot(await invoke("use_without_jira"));
  } catch (err) {
    toast("Could not open the board", err, "error");
  }
});

// ------------------------------------------------------------ shell: sidebar and top bar

/**
 * The icon and tone of a run's state, shared by cards, sidebar rows and the panel.
 * Amber means "your turn" for every state that waits for the user; a failure
 * shows red only on its icon (`iconTone`).
 */
function runLook(r) {
  const st = (name) => `<span class="st">${ic(name)}</span>`;
  switch (r.phase) {
    case "implementing":
      return { tone: "run", iconTone: "run", icon: spinner() };
    case "qa":
      return { tone: "qa", iconTone: "qa", icon: spinner() };
    case "needsInput":
      return { tone: "wait", iconTone: "wait", icon: st(r.pendingRequests > 0 ? "alert" : "help") };
    case "implDone":
      return boardHasQa(r) ? { tone: "wait", iconTone: "wait", icon: st("shield") } : { tone: "pass", iconTone: "pass", icon: st("checkCircle") };
    case "passed":
      return { tone: "pass", iconTone: "pass", icon: st("checkCircle") };
    case "needsYou":
      return { tone: "wait", iconTone: "fail", icon: st("xCircle") };
    case "failed":
      return { tone: "wait", iconTone: "fail", icon: st("alert") };
    case "stopped":
      return { tone: "wait", iconTone: "wait", icon: st("stop") };
  }
  return { tone: "idle", iconTone: "idle", icon: st("circle") };
}
/** The user said the ticket is done (not QA). */
const doneByYou = (r) => r.phase === "passed" && /^Marked done by you/.test([...(r.events || [])].reverse().find((e) => e.kind === "pass")?.text || "");

/** The run's QA blockers. Older runs keep only the texts. */
const findingList = (r) => (r.findingInfo?.length ? r.findingInfo : (r.findings || []).map((text) => ({ text })));

/**
 * QA blockers with their proof: the ticket requirement and the evidence.
 * When the ticket waits for the user, each one can be dismissed with a reason.
 */
function findingsHtml(r) {
  const list = findingList(r);
  if (!list.length) return "";
  const canDismiss = r.phase === "needsYou";
  const proof = (f) =>
    f.requirement || f.evidence
      ? `<div class="f-proof">${f.requirement ? `<span><b>Ticket:</b> ${esc(f.requirement)}</span>` : ""}${f.evidence ? `<span><b>Evidence:</b> ${esc(f.evidence)}</span>` : ""}</div>`
      : "";
  const control = (f, i) => {
    if (!canDismiss) return "";
    if (f.dismissed)
      return `<div class="f-dismissed"><span>You dismissed it: ${esc(f.dismissed)}</span><button class="btn ghost-muted xs" data-act="undismiss:${i}">${ic("rotate")}Undo</button></div>`;
    const d = ui.dismiss;
    if (d && d.key === r.key && d.i === i)
      return `<form class="f-why" data-dismiss="${i}">
        <input class="input" name="why" data-field="why-${i}" maxlength="500" value="${esc(d.text)}" placeholder="Why? The next QA round reads this." aria-label="Why you dismiss finding ${i + 1}" autocomplete="off" />
        <button class="btn xs primary" type="submit">Dismiss</button>
        <button class="btn xs ghost-muted" type="button" data-act="dismiss-cancel">Cancel</button>
      </form>`;
    return `<button class="btn ghost-muted xs f-dismiss" data-act="dismiss:${i}" title="This finding does not go back, and QA must not report it again">${ic("x")}Dismiss</button>`;
  };
  return `<ol class="findings">${list
    .map((f, i) => `<li class="${f.dismissed ? "is-dismissed" : ""}"><span class="f-text">${esc(f.text)}</span>${proof(f)}${control(f, i)}</li>`)
    .join("")}</ol>`;
}

/** Findings that did not go back: minor ones and the reviewer's notes and drops. */
function notesHtml(r) {
  const n = r.notes?.length || 0;
  if (!n) return "";
  return `<details class="state-details notes"><summary>${n} note${n === 1 ? "" : "s"} that did not go back</summary><ul>${r.notes
    .map((x) => `<li>${esc(x)}</li>`)
    .join("")}</ul></details>`;
}

/**
 * The name of a run's state. One name per state, used on cards, in the
 * sidebar, the panel, toasts and notifications (DESIGN.md → State names).
 */
function runLine(r) {
  switch (r.phase) {
    case "implementing":
      if (r.fixing) return r.fixing === "conflicts" ? "Fixing merge conflicts" : "Fixing the pipeline";
      return r.round > 1 ? `Fixing QA findings · round ${r.round}` : "Working";
    case "qa":
      return `QA checking${r.round > 1 ? ` · round ${r.round}` : ""}`;
    case "needsInput":
      if (r.noChange) return "No code change needed";
      return r.pendingRequests > 0 ? "Waiting for approval" : r.waitingOn === "qa" ? "QA waiting for you" : "Waiting for you";
    case "implDone":
      return boardHasQa(r) ? "Ready for QA" : "Finished";
    case "passed":
      return doneByYou(r) ? "Marked done" : "QA passed";
    case "needsYou":
      return `QA failed · ${r.findings.length} finding${r.findings.length === 1 ? "" : "s"}`;
    case "failed":
      return "Failed";
    case "stopped":
      return r.waitingOn === "qa" ? "QA stopped" : "Stopped";
  }
  return r.phase;
}

/** One line about a merge request: "!12 · Pipeline passed · 1 of 2 approvals". */
function mrLine(mr) {
  const parts = [`!${mr.iid}`];
  // Only T3 Code's link is known.
  if (!mr.projectId) parts.push(mr.projectPath || "Linked in T3 Code");
  else if (mr.state === "merged") parts.push("Merged");
  else if (mr.state === "closed") parts.push("Closed");
  else {
    if (mr.draft) parts.push("Draft");
    const p = mr.pipelineStatus;
    if (p === "success") parts.push("Pipeline passed");
    else if (p === "failed") parts.push("Pipeline failed");
    else if (["running", "pending", "created", "preparing", "waiting_for_resource"].includes(p)) parts.push("Pipeline running");
    else if (p) parts.push(`Pipeline ${p.replace(/_/g, " ")}`);
    if (mr.approvalsRequired > 0) parts.push(`${mr.approvedBy} of ${mr.approvalsRequired} approvals`);
    else if (mr.approvedBy > 0) parts.push(`${mr.approvedBy} approval${mr.approvedBy === 1 ? "" : "s"}`);
    if (mr.hasConflicts) parts.push("Conflicts");
    else if (mr.rebaseInProgress) parts.push("Rebasing");
    else if (mr.behind > 0) parts.push(`${mr.behind} behind`);
    if (mr.trainStatus) parts.push("On the merge train");
    else if (mr.autoMerge) parts.push("Auto-merge");
  }
  return parts.join(" · ");
}
function mrTone(mr) {
  if (mr.state === "merged") return "pass";
  if (mr.state === "closed") return "idle";
  if (mr.pipelineStatus === "failed" || mr.hasConflicts) return "fail";
  if (mr.pipelineStatus === "success") return "pass";
  return "run";
}
/** The ticket's merge request: the run's, else one that GitLab search found. */
const ticketMr = (key) => snap.mrs?.[key] || null;

const PIPE_RUNNING = ["running", "pending", "created", "preparing", "waiting_for_resource", "scheduled"];
/** Why GitLab cannot merge now, from `detailed_merge_status`. "" = it can. */
function mrBlocker(mr, hasAgent) {
  if (mr.rebaseInProgress) return "GitLab is rebasing the branch.";
  if (mr.hasConflicts || mr.mergeStatus === "conflict")
    return `It has conflicts with ${mr.targetBranch}. A rebase in GitLab cannot fix them. ${
      hasAgent ? "The developer agent can fix them." : "Fix them in GitLab or on your computer."
    }`;
  const need = Math.max(0, mr.approvalsRequired - mr.approvedBy);
  const map = {
    mergeable: "",
    ci_still_running: "",
    not_approved: need ? `It needs ${need} more approval${need === 1 ? "" : "s"}.` : "It needs approval.",
    discussions_not_resolved: "Resolve all threads first.",
    need_rebase: `Rebase it onto ${mr.targetBranch} first.`,
    ci_must_pass: "The pipeline must pass first.",
    draft_status: "It is a draft. Mark it ready first.",
    requested_changes: "A reviewer requested changes.",
    merge_request_blocked: "Another merge request blocks it.",
    jira_association_missing: "GitLab needs a Jira key in the title or the description.",
    not_open: "It is not open.",
    merge_time: "A rule does not let it merge at this time.",
    security_policy_violations: "A security policy blocks it.",
    commits_status: "A commit status rule blocks it.",
    approvals_syncing: "GitLab is checking if it can merge.",
    checking: "GitLab is checking if it can merge.",
    unchecked: "GitLab is checking if it can merge.",
    preparing: "GitLab is checking if it can merge.",
  };
  return mr.mergeStatus in map ? map[mr.mergeStatus] : `GitLab cannot merge it: ${mr.mergeStatus.replace(/_/g, " ")}.`;
}

/** The Merge request tab: its state, why GitLab cannot merge yet, and what you can do. */
function mrBoxHtml(t, r, mr) {
  const open = mr.state === "opened";
  // Only T3 Code's link is known: GitLab is not connected, or did not answer yet.
  const basic = !mr.projectId;
  const badge = mr.state === "merged" ? ["pass", "Merged"] : mr.state === "closed" ? ["idle", "Closed"] : !mr.state ? ["idle", "State unknown"] : mr.draft ? ["idle", "Draft"] : ["run", "Open"];
  const p = mr.pipelineStatus;
  const pipe = !p
    ? ["idle", "No pipeline"]
    : p === "success"
      ? ["pass", "Passed"]
      : p === "failed"
        ? ["fail", "Failed"]
        : PIPE_RUNNING.includes(p)
          ? ["run", "Running"]
          : ["idle", p.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase())];
  const rows = [];
  const row = (label, value, tone = "") => rows.push(`<dt>${label}</dt><dd class="${tone ? `tone-${tone}` : ""}">${value}</dd>`);
  if (mr.sourceBranch) row("Branch", `<span class="mono">${esc(mr.sourceBranch)}</span><span class="sub">into <span class="mono">${esc(mr.targetBranch)}</span></span>`);
  if (mr.author) row("Author", esc(mr.author));
  if (open) row("Pipeline", mr.pipelineUrl ? `<a href="#" class="link" data-url="${esc(mr.pipelineUrl)}">${esc(pipe[1])}</a>` : esc(pipe[1]), pipe[0]);
  if (open && (mr.approvalsRequired > 0 || mr.approvedBy > 0))
    row("Approvals", mr.approvalsRequired > 0 ? `${mr.approvedBy} of ${mr.approvalsRequired}` : String(mr.approvedBy), mr.approvalsRequired > 0 && mr.approvedBy >= mr.approvalsRequired ? "pass" : "");
  if (open && !basic)
    mr.hasConflicts
      ? row("Target", `Conflicts with ${esc(mr.targetBranch)}`, "fail")
      : mr.rebaseInProgress
        ? row("Target", "Rebasing…", "run")
        : mr.behind > 0
          ? row("Target", `${mr.behind} commit${mr.behind === 1 ? "" : "s"} behind ${esc(mr.targetBranch)}`)
          : row("Target", `Up to date with ${esc(mr.targetBranch)}`, "pass");
  if (open && mr.trainStatus)
    row("Merge train", { merging: "Merging", merged: "Merged", fresh: "On the train", stale: "On the train (stale)", idle: "Waiting" }[mr.trainStatus] || esc(mr.trainStatus), "run");
  else if (open && mr.autoMerge) row("Auto-merge", mr.mergeTrains ? "Goes on the train when the pipeline passes" : "Merges when the pipeline passes", "run");

  let why = "";
  const acts = [];
  if (basic)
    why = snap.gitlab
      ? "Cannot read this merge request. Check the VPN and your GitLab token."
      : "Connect GitLab to see the pipeline and merge from here.";
  else if (open) {
    // The developer agent can fix the branch when its work is complete.
    const canFix = !!r?.implThread?.id && !isBusy(r) && ["passed", "implDone", "needsYou"].includes(r.phase);
    const blocker = mrBlocker(mr, canFix);
    const running = PIPE_RUNNING.includes(p);
    const onTrain = !!mr.trainStatus;
    if (r?.fixing && isBusy(r)) why = r.fixing === "conflicts" ? "The developer agent is fixing the merge conflicts." : "The developer agent is fixing the pipeline.";
    if (canFix && mr.hasConflicts) acts.push({ act: "fix-conflicts", label: "Fix the conflicts", icon: "bot" });
    if (canFix && p === "failed" && !mr.hasConflicts) acts.push({ act: "fix-pipeline", label: "Fix the pipeline", icon: "bot" });
    if (p === "failed" && mr.pipelineId && !(r?.fixing && isBusy(r))) acts.push({ act: "retry", label: "Retry the pipeline", icon: "refresh" });
    if (r?.fixing && isBusy(r)) {
      // Nothing more while the agent changes the branch.
    } else if (!mr.canMerge) why = "Your GitLab user cannot merge this merge request.";
    else if (onTrain) why = "";
    else if (mr.autoMerge) acts.push({ act: "cancel", label: "Cancel auto-merge", icon: "x" });
    else if (!blocker || (running && ["ci_must_pass", "ci_still_running", "not_approved", "discussions_not_resolved"].includes(mr.mergeStatus))) {
      // While the pipeline runs, GitLab can wait for it (auto-merge). Other blockers stay.
      if (running && blocker && mr.mergeStatus !== "ci_must_pass" && mr.mergeStatus !== "ci_still_running") why = blocker;
      else if (mr.mergeTrains)
        acts.push(running ? { act: "train", label: "Add to the train when the pipeline passes", icon: "gitMerge" } : { act: "train", label: "Add to merge train", icon: "gitMerge" });
      else acts.push(running ? { act: "auto", label: "Merge when the pipeline passes", icon: "gitMerge" } : { act: "merge", label: "Merge", icon: "gitMerge" });
    } else why = blocker;
    if (!mr.rebaseInProgress && !mr.hasConflicts && (mr.behind > 0 || mr.mergeStatus === "need_rebase") && !onTrain) acts.push({ act: "rebase", label: "Rebase", icon: "rotate" });
    if (mr.draft) acts.push({ act: "ready", label: "Mark as ready", icon: "checkCircle" });
    if (mr.mergeError && !mr.rebaseInProgress) why = [why, `Last GitLab error: ${mr.mergeError}`].filter(Boolean).join(" ");
  }
  const busy = (a) => ui.busy.has(`${t.key}:mr:${a}`);
  const btn = (a, i) =>
    `<button class="btn sm ${i === 0 && !["ready", "cancel", "retry"].includes(a.act) ? "primary" : "outline"}" data-mr-act="${a.act}" ${busy(a.act) ? "disabled" : ""}>${busy(a.act) ? spinner() : ic(a.icon)}${esc(a.label)}</button>`;
  if (basic && !snap.gitlab) acts.push({ act: "connect", label: "Connect GitLab", icon: "gitMerge" });
  const title = mr.title.replace(/^(draft:|\[draft\]|\(draft\))\s*/i, "");
  return `<section class="mr-tab" aria-label="Merge request !${mr.iid}">
    <div class="mr-h"><span class="mr-badge tone-${badge[0]}">${badge[1]}</span><span class="mr-ref">!${mr.iid}${mr.projectPath ? ` · ${esc(mr.projectPath)}` : ""}</span>
      <button class="btn ghost xs" data-url="${esc(mr.webUrl)}">${ic("gitMerge")}Open in GitLab${ic("external")}</button></div>
    ${title ? `<h3 class="mr-title">${esc(title)}</h3>` : ""}
    ${rows.length ? `<dl class="kv">${rows.join("")}</dl>` : ""}
    ${why || acts.length ? `<div class="mr-do">${why ? `<p class="mr-why">${esc(why)}</p>` : ""}${acts.length ? `<div class="mr-acts">${acts.map(btn).join("")}</div>` : ""}</div>` : ""}
  </section>`;
}

function sidebarTicketRow(t, r) {
  if (r.stage) return sidebarStageRow(t, r.stage);
  const look = runLook(r);
  const here = ui.drawerKey === t.key && (!r.board || r.board === curBoard().id);
  return sidebarRow(t, r.board, here, `<span class="tone-${look.iconTone}">${look.icon}</span>`, r.phaseSince, look.tone, runLine(r));
}

/** A Needs you row for a stage result that waits. */
function sidebarStageRow(t, x) {
  const tone = x.state === "failed" ? "fail" : "wait";
  const here = ui.drawerKey === t.key && x.board === curBoard().id;
  return sidebarRow(t, x.board, here, `<span class="tone-${tone}">${ic(x.state === "failed" ? "alert" : "help")}</span>`, x.finished, tone, stageNeedLine(x));
}

/** A sidebar row of a ticket: `icon` (HTML), the time since `ts`, and `line` in the colour of `tone`. */
function sidebarRow(t, board, here, icon, ts, tone, line) {
  // With more than one board, the row names the board of the run.
  const b = boards().length > 1 ? boardById(board) : null;
  return `<button class="sb-row sb-ticket ${here ? "on" : ""}" data-key="${esc(t.key)}" data-board="${esc(board || "")}" title="${esc(t.key)} · ${esc(t.summary)} · ${esc(line)}${b ? ` · ${esc(b.name)}` : ""}">
    ${icon}
    <span class="tx"><span class="top"><span class="k">${esc(keyLabel(t.key))}</span><span class="lbl">${esc(t.summary)}</span><span class="when">${ago(ts)}</span></span><span class="meta"><span class="tone-${tone}">${esc(line)}</span>${b ? `<span class="sb-board-tag">${esc(b.name)}</span>` : ""}</span></span>
  </button>`;
}

/** A board's small icon tile. */
const boardTile = (b) => `<span class="board-tile" style="--tile:${tileColor(b.id)}">${ic(b.icon || "kanban")}</span>`;

/** The Boards list at the top of the sidebar, and Stats. */
function boardsNavHtml() {
  const count = (id) => (snap.tickets || []).filter((t) => t.board === id).length;
  const stats = ui.view === "stats";
  const rows = boards()
    .map(
      (b) =>
        `<button class="sb-row ${!stats && b.id === curBoard().id ? "on" : ""}" data-board-open="${esc(b.id)}" data-open-board title="${esc(b.name)}">${boardTile(b)}<span class="lbl">${esc(b.name)}</span><span class="n">${count(b.id)}</span></button>`
    )
    .join("");
  return `<div class="sb-label">Boards</div>${rows}
    <button class="sb-row sb-quiet" data-new-board>${ic("plus")}<span class="lbl">New board</span></button>
    <div class="sb-views-gap"></div>
    <button class="sb-row ${stats ? "on" : ""}" data-open-stats>${ic("chart")}<span class="lbl">Stats</span></button>`;
}

function renderShell() {
  if (typeof renderAutopilot === "function") renderAutopilot();
  setHtml($("#sb-boards"), boardsNavHtml());
  const all = boardTickets();
  const projects = [...new Map(all.map((t) => [t.projectKey, t.projectName || t.projectKey])).entries()].sort((a, b) => a[0].localeCompare(b[0]));
  if (ui.project !== "all" && !projects.some(([k]) => k === ui.project)) ui.project = "all";

  const withRun = all.map((t) => [t, run(t.key)]).filter(([, r]) => r);
  const needs = needsYouList();
  const working = runCards().filter(([, r]) => isBusy(r) && !needsYou(r));

  const group = (label, count, rows, empty, hot) =>
    `<section class="sb-group"><div class="sb-label">${label}${count ? `<span class="n ${hot ? "tone-wait" : ""}">${count}</span>` : ""}</div>${rows || `<div class="sb-empty">${empty}</div>`}</section>`;
  const count = (key) => all.filter((t) => key === "all" || t.projectKey === key).length;

  setHtml(
    $("#sb-nav"),
    group("Needs you", needs.length, needs.map(([t, r]) => sidebarTicketRow(t, r)).join(""), "Nothing waits for you.", needs.length > 0) +
      group("Agents at work", working.length, working.map(([t, r]) => sidebarTicketRow(t, r)).join(""), "No agent is running.") +
      // One project needs no project list.
      (projects.length < 2 ? "" : group(
        "Projects",
        0,
        `<button class="sb-row ${ui.project === "all" ? "on" : ""}" data-project="all">${ic("kanban")}<span class="lbl">${snap.connected ? "All tickets" : "All tasks"}</span><span class="n">${count("all")}</span></button>` +
          projects
            .map(
              ([k, name]) =>
                `<button class="sb-row ${ui.project === k ? "on" : ""}" data-project="${esc(k)}" title="${esc(name)}"><span class="mono-tile" style="--tile:${tileColor(k)}">${esc(
                  k.slice(0, 2)
                )}</span><span class="lbl">${esc(name)}</span><span class="n">${count(k)}</span></button>`
            )
            .join(""),
        ""
      ))
  );


  const me = snap.me;
  let site = snap.config.jira.site || "";
  try {
    site = new URL(site).host;
  } catch (_) {}
  setHtml(
    $("#me"),
    me
      ? `<div class="avatar me" aria-hidden="true"></div><div class="who"><b>${esc(me.displayName)}</b><span>${esc(site)}</span></div>`
      : ""
  );

  // Top bar: where you are and what runs.
  const stats = ui.view === "stats";
  const project = ui.project === "all" ? "" : projects.find(([k]) => k === ui.project)?.[1] || ui.project;
  const name = stats ? "Stats" : curBoard().name;
  // The narrow window has no sidebar: the top bar picks the board.
  const pick = $("#tb-boards");
  pick.classList.toggle("hidden", boards().length < 2 || stats);
  setHtml(pick, optionsHtml(boards().map((b) => [b.id, esc(b.name)]), curBoard().id));
  pick.value = curBoard().id;
  // The narrow top bar has one button that switches between the board and Stats.
  const sw = $("#btn-view-compact");
  sw.toggleAttribute("data-open-stats", !stats);
  sw.toggleAttribute("data-open-board", stats);
  sw.title = sw.ariaLabel = stats ? "Board" : "Stats";
  sw.innerHTML = ic(stats ? "kanban" : "chart");
  const shown = visibleTickets().length;
  const inScope = count(ui.project);
  const narrowed = shown !== inScope;
  const busy = withRun.filter(([t, r]) => isBusy(r) && (ui.project === "all" || t.projectKey === ui.project)).length;
  const noun = snap.connected ? "ticket" : "task";
  // The number that matters most comes first: tickets that wait for you.
  setHtml(
    $("#topbar"),
    `<h1 class="${boards().length > 1 && !stats ? "tb-wide" : ""}">${esc(name)}</h1>${project && !stats ? `<span class="tb-part"><span class="sep"></span><span class="meta">${esc(project)}</span></span>` : ""}${
      needs.length
        ? `<span class="tb-part"><span class="sep"></span><button class="tb-needs" data-needs="${esc(needs[0][0].key)}" data-board="${esc(needs[0][1].board || "")}" title="${needs.length} need${needs.length === 1 ? "s" : ""} you. Open the ticket that waits longest." aria-label="${needs.length} need${needs.length === 1 ? "s" : ""} you. Open the ticket that waits longest.">${ic("help")}<span>${needs.length}<span class="tb-needs-txt"> need${needs.length === 1 ? "s" : ""} you</span></span></button></span>`
        : ""
    }<span class="tb-part tb-count${stats ? " hidden" : ""}"><span class="sep"></span><span class="meta">${narrowed ? `${shown} of ${inScope} ${noun}s` : `${shown} ${noun}${shown === 1 ? "" : "s"}`}</span></span>${
      busy
        ? `<span class="tb-part"><span class="sep"></span><span class="meta live" title="${busy} agent${busy === 1 ? "" : "s"} at work">${spinner()}<span class="live-txt">${busy} agent${busy === 1 ? "" : "s"} at work</span></span></span>`
        : ""
    }`
  );

  // A closed banner comes back after its problem goes away and then comes back.
  if (!snap.syncError) ui.syncErrorSeen = "";
  if (snap.t3Online && store.get("hiddenT3", "")) store.set("hiddenT3", "");
  setHtml(
    $("#banner"),
    (snap.syncError && ui.syncErrorSeen !== snap.syncError
      ? `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Jira sync failed</b>${esc(snap.syncError)}</div>${closeX("data-hide-sync", "Hide until the sync fails for another reason. The filter bar still shows Sync failed.")}</div>`
      : !snap.t3Online && store.get("hiddenT3", "") !== t3State()
        ? `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>T3 Code is not running</b>${
            snap.t3Installed ? "Agents cannot start until T3 Code runs again." : "T3 Code is not installed on this computer. Agents cannot start."
          }<div class="alert-acts">${
            snap.t3Installed && !WEB ? `<button class="btn outline sm" data-t3-start>${ic("play")}Start T3 Code</button>` : ""
          }<button class="btn ghost sm" data-open-setup>Open Setup</button></div></div>${closeX("data-hide-t3", snap.t3Installed ? "Hide until T3 Code runs and stops again" : "Hide until T3 Code is installed")}</div>`
        : ""
    ) +
      loadBanner() +
      statusBanner(stats)
  );
  renderFilters();
}

/** The close button of a board banner. A closed banner comes back only when its message changes. */
const closeX = (attr, title) => `<button class="btn ghost icon-xs alert-x" ${attr} title="${esc(title)}" aria-label="${esc(title)}">${ic("x")}</button>`;
/** Why T3 Code is not running: "missing" or "stopped". A closed T3 banner stays closed for the same reason. */
const t3State = () => (snap.t3Installed ? "stopped" : "missing");
/** Saved files that did not parse: the app started without them and kept each as `<name>.bad-<time>` (store.rs). */
function loadBanner() {
  const list = snap.loadProblems || [];
  if (!list.length || ui.loadProblemsSeen === list.length) return "";
  return `<div class="alert error">${ic("alert")}<div class="alert-body"><b>Prompt Factory could not read ${list.length === 1 ? "a saved file" : `${list.length} saved files`}</b>${list
    .map((x) => `<div>${esc(x)}</div>`)
    .join("")}</div>${closeX("data-hide-load", "Hide until another file cannot be read")}</div>`;
}
/** The board's Jira statuses with no lane: they show by category, and a move does not set them. */
function statusBanner(stats) {
  const loose = snap.connected && !stats ? unplacedStatuses(curBoard()) : [];
  // Hidden with the close button: it comes back when a status that was not hidden has no lane.
  const hidden = hiddenStatuses(curBoard().id);
  if (!loose.length || loose.every((x) => hidden.includes(x.toLowerCase()))) return "";
  const one = loose.length === 1;
  return `<div class="alert warning">${ic("alert")}<div class="alert-body"><b>${loose.length} Jira status${one ? " has" : "es have"} no lane on this board</b>${esc(loose.slice(0, 6).join(", "))}${
    loose.length > 6 ? ", …" : ""
  }. Until you choose, ${one ? "it shows" : "they show"} by Jira's category, and a move does not set ${one ? "it" : "them"}.<div class="alert-acts"><button class="btn outline sm" data-open-lanes>${ic("columns")}Choose lanes</button></div></div>${closeX("data-hide-statuses", "Hide until another status has no lane")}</div>`;
}
const hiddenStatuses = (board) => {
  try {
    const v = JSON.parse(store.get(`hiddenStatuses.${board}`, "[]"));
    return Array.isArray(v) ? v : [];
  } catch (_) {
    return [];
  }
};
$("#banner").addEventListener("click", (e) => {
  if (e.target.closest("[data-open-lanes]")) openSettings("board");
  if (e.target.closest("[data-hide-sync]")) {
    ui.syncErrorSeen = snap.syncError || "";
    render();
  }
  if (e.target.closest("[data-hide-t3]")) {
    store.set("hiddenT3", t3State());
    render();
  }
  if (e.target.closest("[data-hide-load]")) {
    // Hidden until another file cannot be read.
    ui.loadProblemsSeen = (snap.loadProblems || []).length;
    render();
  }
  if (e.target.closest("[data-hide-statuses]")) {
    const b = curBoard();
    store.set(`hiddenStatuses.${b.id}`, JSON.stringify(unplacedStatuses(b).map((x) => x.toLowerCase())));
    render();
  }
});

// ------------------------------------------------------------ filter bar

// The board filters work on the board's cards only. They change the view: Jira does not load again, and Autopilot does not use them.
const DAYS = [[0, "Any time"], [7, "Last 7 days"], [30, "Last 30 days"], [90, "Last 90 days"], [180, "Last 6 months"]];
const FILTERS = [
  { id: "statuses", label: "Status", icon: "circleHalf", values: (t) => [t.status] },
  { id: "types", label: "Type", icon: "bookmark", values: (t) => [t.issueType] },
  { id: "priorities", label: "Priority", icon: "chevronsUp", values: (t) => [t.priority] },
  { id: "assignees", label: "Assignee", icon: "user", values: (t) => [t.assignee || "Unassigned"] },
  { id: "labels", label: "Label", icon: "tag", values: (t) => t.labels, optional: true },
  { id: "components", label: "Component", icon: "box", values: (t) => t.components || [], optional: true },
  { id: "mrs", label: "Merge request", icon: "gitMerge", values: (t) => mrKinds(t), fixed: true },
  // The merge request of the card: a GitLab card's own, or the ticket's (agent or GitLab search).
  { id: "repos", label: "Repository", icon: "repo", values: (t) => [ticketMr(t.key)?.projectPath || (isMrCard(t) ? t.projectName : "")], optional: true },
  { id: "authors", label: "Author", icon: "user", values: (t) => [ticketMr(t.key)?.author || (isMrCard(t) ? t.reporter : "")], optional: true },
  { id: "pipelines", label: "Pipeline", icon: "play", values: (t) => [pipelineKind(ticketMr(t.key))], optional: true },
  // A GitLab card: when its merge request changed or was opened.
  { id: "updatedDays", label: "Updated", icon: "calendar", single: DAYS },
  { id: "createdDays", label: "Created", icon: "calendarPlus", single: DAYS },
];
const FILTER_BY_ID = Object.fromEntries(FILTERS.map((d) => [d.id, d]));
/** The pipeline filter's value of a merge request: Passed, Failed, Running, No pipeline, or GitLab's state. */
function pipelineKind(mr) {
  if (!mr) return "";
  const s = mr.pipelineStatus;
  if (!s) return "No pipeline";
  if (s === "success") return "Passed";
  if (s === "failed") return "Failed";
  if (PIPE_RUNNING.includes(s)) return "Running";
  return cap(s.replace(/_/g, " "));
}
/** A Jira or GitLab time in ms. Jira writes the zone as +hhmm; WebKit wants +hh:mm. */
const timeOf = (ts) => new Date(String(ts || "").replace(/([+-]\d\d)(\d\d)$/, "$1:$2")).getTime();

/** The options of the merge request filter, in menu order: [value, label, tooltip, short label for the chip]. */
const MR_KINDS = [
  ["open", "Open", "An open merge request that is ready for review"],
  ["draft", "Draft", "An open draft merge request"],
  ["merged", "Merged", "The merge request is merged"],
  ["mergedNotDone", "Merged, not Done in Jira", "Merged, but the Jira ticket is not Done.", "Merged, not Done"],
  ["closed", "Closed", "The merge request was closed without a merge"],
  ["none", "No merge request", "No merge request found"],
  ["unknown", "Not checked yet", "Not searched yet, or GitLab is not connected"],
];
const MR_KIND_LABEL = Object.fromEntries(MR_KINDS.map(([v, l]) => [v, l]));
let mrUnknownSet = { from: null, set: new Set() };
/** The merge request kinds of a ticket. A merged MR on a ticket that Jira does not show as done also gives `mergedNotDone`. */
function mrKinds(t) {
  const m = snap.mrs?.[t.key];
  if (!m) {
    if (mrUnknownSet.from !== snap.mrUnknown) mrUnknownSet = { from: snap.mrUnknown, set: new Set(snap.mrUnknown || []) };
    return [mrUnknownSet.set.has(t.key) ? "unknown" : "none"];
  }
  if (m.state === "merged") return t.statusCategory === "done" ? ["merged"] : ["merged", "mergedNotDone"];
  if (m.state === "closed") return ["closed"];
  return [m.draft ? "draft" : "open"];
}

/** The values a list filter can take, with how many tickets have each. */
function filterValues(def, f) {
  const counts = new Map();
  for (const t of boardTickets()) {
    if (ui.project !== "all" && t.projectKey !== ui.project) continue;
    for (const v of def.values(t)) if (v) counts.set(v, (counts.get(v) || 0) + 1);
  }
  for (const v of f[def.id]) if (!counts.has(v)) counts.set(v, 0);
  // The merge request kinds keep their own order.
  if (def.fixed) return MR_KINDS.filter(([v]) => counts.has(v)).map(([v]) => [v, counts.get(v)]);
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

function renderFilters() {
  const f = boardFilter();
  // The bar is drawn again on each change; keep the focus on the same control.
  const bar = $("#filterbar");
  const had = bar.contains(document.activeElement) ? document.activeElement : null;
  const keep = had && (had.id === "btn-sync" ? "#btn-sync" : had.dataset.opt != null ? `[data-opt="${CSS.escape(had.dataset.opt)}"]` : had.dataset.filter ? `[data-filter="${had.dataset.filter}"]` : had.dataset.filterClear ? "[data-filter-clear]" : null);
  const chips = FILTERS.map((def) => chipHtml(def, f, ui.filterOpen === def.id)).join("");
  const n = filterCount(f) + (ui.search ? 1 : 0);
  const label = `<span class="fb-label">${ic("filter")}<span class="fb-text">Filter</span></span>`;
  // Jira sync: the time of the last load, and the button that loads again. T3 Code
  // and sync problems show in the banner over the board.
  const syncText = snap.syncing ? "Syncing…" : snap.syncError ? "Sync failed" : snap.lastSync ? `Synced ${ago(snap.lastSync)} ago` : "Not synced";
  const sync = `<span class="fb-sync ${snap.syncError && !snap.syncing ? "bad" : ""}"${snap.syncError ? ` title="${esc(snap.syncError)}"` : ""}><span class="lbl">${syncText}</span><button class="btn ghost-muted icon-xs" id="btn-sync" title="Load the tickets from Jira again" aria-label="Load the tickets from Jira again" ${snap.syncing ? "disabled" : ""}>${snap.syncing ? spinner() : ic("refresh")}</button></span>`;
  // With Jira, Add from Jira is the main button: the board shows the tickets that the user adds.
  const add = `<button class="btn ${snap.connected ? "outline" : "primary"} xs fb-new" data-new-task title="New task (N)">${ic(snap.connected ? "pencil" : "plus")}<span class="fb-text">New task</span></button>`;
  const addJira = snap.connected ? `<button class="btn primary xs fb-new" data-add-jira title="Add from Jira (A)">${ic("plus")}<span class="fb-text">Add from Jira</span></button>` : "";
  setHtml(bar, `${addJira}${add}${label}${chips}${n ? `<button class="btn ghost-muted xs" data-filter-clear="1">Clear all</button>` : ""}${snap.connected ? sync : ""}`);
  const menu = ui.filterOpen && bar.querySelector(".fmenu");
  placeFilterMenu(menu);
  if (keep && bar.querySelector(keep) && !(menu && had?.dataset.filter)) bar.querySelector(keep).focus();
  else if (menu && had?.dataset.filter) menu.querySelector('[role^="menuitem"]')?.focus();
  else if (had && !bar.contains(document.activeElement)) bar.querySelector("[data-filter]")?.focus();
}

/**
 * In the compact view the filter row scrolls sideways, so it would cut off a
 * menu that opens under a chip. On a large screen the menu is then fixed under
 * its chip. (On a phone it is a sheet at the bottom: see styles.css.)
 */
function placeFilterMenu(menu) {
  if (!menu || !document.documentElement.classList.contains("compact") || PHONE?.matches) return;
  const chip = menu.parentElement.querySelector(".chip").getBoundingClientRect();
  menu.style.position = "fixed";
  menu.style.top = `${Math.round(chip.bottom + 6)}px`;
  menu.style.left = `${Math.round(Math.max(8, Math.min(chip.left, innerWidth - menu.offsetWidth - 8)))}px`;
}
// A fixed menu does not move with the row: close it when the row scrolls or the window changes size.
$("#filterbar").addEventListener("scroll", () => {
  if (ui.filterOpen && $("#filterbar .fmenu")?.style.position === "fixed") {
    ui.filterOpen = null;
    renderFilters();
  }
});
window.addEventListener("resize", () => {
  if (ui.filterOpen) renderFilters();
});

function chipHtml(def, f, open) {
    let active = false;
    let text = def.label;
    let menu = "";
    if (def.single) {
      const cur = def.single.find(([v]) => v === f[def.id]) || def.single[0];
      active = f[def.id] !== 0;
      if (active) text = `${def.label}: ${cur[1].replace("Last ", "")}`;
      if (open)
        menu = def.single
          .map(([v, l]) => `<button role="menuitemradio" aria-checked="${v === f[def.id]}" data-opt="${v}"><span class="box">${v === f[def.id] ? ic("check") : ""}</span><span class="lbl">${l}</span></button>`)
          .join("");
    } else {
      const vals = filterValues(def, f);
      const sel = f[def.id];
      active = sel.length > 0;
      if (def.optional && !vals.length) return "";
      // No GitLab and no agent merge requests: every ticket is "not checked", so the filter says nothing.
      if (def.fixed && !active && vals.every(([v]) => v === "unknown")) return "";
      const name = (v) => (def.fixed ? MR_KIND_LABEL[v] || v : v);
      const tip = (v) => (def.fixed ? MR_KINDS.find((k) => k[0] === v)?.[2] || "" : "");
      // The chip uses the short name of a merge request kind, when it has one.
      const short = (v) => (def.fixed ? MR_KINDS.find((k) => k[0] === v)?.[3] || name(v) : v);
      if (active) text = `${def.fixed ? "MR" : def.label}: ${sel.length === 1 ? short(sel[0]) : `${sel.length} selected`}`;
      if (open)
        menu =
          vals
            .map(([v, n]) => {
              const on = sel.includes(v);
              const t = tip(v);
              return `<button role="menuitemcheckbox" aria-checked="${on}" data-opt="${esc(v)}"${t ? ` title="${esc(t)}"` : ""}><span class="box">${on ? ic("check") : ""}</span><span class="lbl">${esc(name(v))}</span><span class="n">${n}</span></button>`;
            })
            .join("") + (active ? `<div class="sep"></div><button data-opt-clear="1"><span class="box"></span><span class="lbl">Clear ${esc(def.label.toLowerCase())}</span></button>` : "");
    }
    return `<div class="chip-wrap"><button class="chip ${active ? "on" : ""}" data-filter="${def.id}" aria-haspopup="menu" aria-expanded="${open}">${ic(def.icon)}<span class="tx">${esc(text)}</span>${ic("chevronDown", "chev")}</button>${
      open ? `<div class="menu fmenu" role="menu" aria-label="${esc(def.label)}" data-for="${def.id}">${menu || '<div class="fempty">No values on this board.</div>'}</div>` : ""
    }</div>`;
}

/** Saves the board filter. It changes only the view: Jira does not load again. */
async function applyFilter(f) {
  const prev = boardFilter();
  ui.keep.clear();
  const b = curBoard();
  b.filter = f;
  render();
  try {
    applySnapshot(await invoke("set_filter", { filter: f }));
  } catch (err) {
    b.filter = prev;
    toast("Could not apply the filter", err, "error");
    render();
  }
}
const LIST_FILTERS = ["statuses", "types", "priorities", "assignees", "labels", "components", "mrs", "repos", "authors", "pipelines"];
const NO_FILTER = { updatedDays: 0, createdDays: 0, ...Object.fromEntries(LIST_FILTERS.map((k) => [k, []])) };
/** Clear all: the filters and the search. */
function clearAll() {
  ui.filterOpen = null;
  if (ui.search) setSearch("");
  if (filterCount()) applyFilter({ ...NO_FILTER });
}

$("#filterbar").addEventListener("click", (e) => {
  if (e.target.closest("#btn-sync")) return syncNow();
  if (e.target.closest("[data-new-task]")) return openTaskDialog();
  if (e.target.closest("[data-add-jira]")) return openAddDialog();
  const f = boardFilter();
  if (e.target.closest("[data-filter-clear]")) return clearAll();
  const menu = e.target.closest(".fmenu");
  if (menu) {
    const def = FILTERS.find((d) => d.id === menu.dataset.for);
    const opt = e.target.closest("[data-opt]");
    if (e.target.closest("[data-opt-clear]")) {
      ui.filterOpen = null;
      return applyFilter({ ...f, [def.id]: [] });
    }
    if (!opt) return;
    if (def.single) {
      ui.filterOpen = null;
      return applyFilter({ ...f, [def.id]: Number(opt.dataset.opt) });
    }
    const v = opt.dataset.opt;
    const sel = f[def.id].includes(v) ? f[def.id].filter((x) => x !== v) : [...f[def.id], v];
    return applyFilter({ ...f, [def.id]: sel });
  }
  const chip = e.target.closest("[data-filter]");
  if (!chip) return;
  const def = FILTERS.find((d) => d.id === chip.dataset.filter);
  ui.filterOpen = ui.filterOpen === def.id ? null : def.id;
  renderFilters();
});
document.addEventListener("pointerdown", (e) => {
  if (ui.filterOpen && !e.target.closest(".chip-wrap")) {
    ui.filterOpen = null;
    renderFilters();
  }
});

// The narrow window has no sidebar: the top bar picks the board.
$("#tb-boards").addEventListener("change", (e) => {
  setBoard(e.target.value);
  render();
});
// A board row picks the board; the Stats handler (ui/stats.js) then shows the board.
$("#sb-boards").addEventListener("click", (e) => {
  const b = e.target.closest("[data-board-open]");
  if (b) setBoard(b.dataset.boardOpen);
  if (e.target.closest("[data-new-board]")) openNewBoard();
});
$("#sb-nav").addEventListener("click", (e) => {
  const p = e.target.closest("[data-project]");
  if (p) {
    ui.project = p.dataset.project;
    if (ui.view === "stats") return closeStats();
    return render();
  }
  const k = e.target.closest("[data-key]");
  if (k) openTicket(k.dataset.key, k.dataset.board || null);
});
/** The sidebar search and the narrow-window search are one search. */
function setSearch(text) {
  ui.search = text.trim().toLowerCase();
  // The search finds tickets on the board.
  if (ui.search && ui.view === "stats") closeStats();
  for (const id of ["#search", "#search-compact"]) if ($(id).value !== text) $(id).value = text;
  renderShell();
  renderBoard();
}
for (const id of ["#search", "#search-compact"]) {
  $(id).addEventListener("input", (e) => setSearch(e.target.value));
  $(id).addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    e.stopPropagation();
    if (e.target.value) setSearch("");
    else e.target.blur();
  });
}
const searchBox = () => ($("#search").offsetParent ? $("#search") : $("#search-compact"));
document.addEventListener("keydown", (e) => {
  if (e.key !== "/" || ui.modalOpen || ui.settingsOpen || /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "")) return;
  if ($("#board-view").classList.contains("hidden")) return;
  e.preventDefault();
  searchBox().focus();
});
// T opens the agent thread of the ticket in the panel (a focused card has its own T).
document.addEventListener("keydown", (e) => {
  if (e.key !== "t" || e.altKey || e.ctrlKey || e.metaKey || ui.modalOpen || ui.settingsOpen || !ui.drawerKey) return;
  if (/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "") || document.activeElement?.isContentEditable) return;
  if (e.target.closest?.("#board .card") || $("#board-view").classList.contains("hidden")) return;
  if (openAgentThread(ui.drawerKey)) e.preventDefault();
});
/** Loads the tickets from Jira again (the button at the end of the filter bar). */
async function syncNow() {
  if (snap.syncing) return;
  snap.syncing = true;
  renderFilters();
  try {
    applySnapshot(await invoke("refresh"));
  } catch (err) {
    toast("Jira sync failed", err, "error");
    try {
      applySnapshot(await invoke("get_state"));
    } catch (_) {}
  }
}
$("#btn-settings").addEventListener("click", () => openSettings());
$("#btn-settings-compact").addEventListener("click", () => openSettings());
$("#btn-debug").addEventListener("click", () => openSettings("debug"));
$("#topbar").addEventListener("click", (e) => {
  const b = e.target.closest("[data-needs]");
  if (b) openTicket(b.dataset.needs, b.dataset.board || null);
});

// ------------------------------------------------------------ layout

/** The sidebar can hide (button or Ctrl+B). The choice stays for the next start. */
function applySidebar() {
  const hidden = store.get("sidebar") === "hidden";
  document.body.classList.toggle("sb-hidden", hidden);
  const b = $("#btn-sidebar");
  const label = hidden ? "Show the sidebar" : "Hide the sidebar";
  b.title = `${label} (Ctrl+B)`;
  b.setAttribute("aria-label", label);
  syncDock();
}
function toggleSidebar() {
  store.set("sidebar", document.body.classList.contains("sb-hidden") ? "shown" : "hidden");
  applySidebar();
}
$("#btn-sidebar").addEventListener("click", toggleSidebar);
document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "b" || ui.modalOpen || ui.settingsOpen) return;
  if ($("#board-view").classList.contains("hidden")) return;
  e.preventDefault();
  toggleSidebar();
});

/*
 * The ticket panel's width: drag its left edge, or use the arrow keys on it.
 * The panel floats over the board and the filter bar. The width stays for the
 * next start.
 */
const DRAWER_DEFAULT = 520;
const DRAWER_MIN = 380;
let drawerWidth = Number(store.get("drawerWidth")) || DRAWER_DEFAULT;
const workWidth = () => $(".main").clientWidth || window.innerWidth;
const drawerMax = () => Math.max(DRAWER_MIN, Math.min(1100, workWidth() - 240));
const clampDrawer = (w) => Math.round(Math.max(DRAWER_MIN, Math.min(drawerMax(), w)));
function syncDock() {
  const w = clampDrawer(drawerWidth);
  document.documentElement.style.setProperty("--drawer-w", `${w}px`);
  const h = $("#drawer-resize");
  h.setAttribute("aria-valuenow", String(w));
  h.setAttribute("aria-valuemin", String(DRAWER_MIN));
  h.setAttribute("aria-valuemax", String(drawerMax()));
}
function setDrawerWidth(w) {
  drawerWidth = clampDrawer(w);
  store.set("drawerWidth", drawerWidth);
  syncDock();
}
window.addEventListener("resize", syncDock);
{
  const handle = $("#drawer-resize");
  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    const right = $("#drawer").getBoundingClientRect().right;
    document.body.classList.add("resizing");
    const move = (ev) => {
      drawerWidth = clampDrawer(right - ev.clientX);
      syncDock();
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      document.body.classList.remove("resizing");
      setDrawerWidth(drawerWidth);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  });
  handle.addEventListener("dblclick", () => setDrawerWidth(DRAWER_DEFAULT));
  handle.addEventListener("keydown", (e) => {
    const step = e.shiftKey ? 96 : 32;
    const w = clampDrawer(drawerWidth);
    const next = { ArrowLeft: w + step, ArrowRight: w - step, Home: drawerMax(), End: DRAWER_MIN, Enter: DRAWER_DEFAULT }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    setDrawerWidth(next);
  });
}

// ------------------------------------------------------------ board

/** The board filter. It works on the board's cards only. */
function boardFilter() {
  const f = curBoard().filter || {};
  return {
    updatedDays: f.updatedDays || 0,
    createdDays: f.createdDays || 0,
    ...Object.fromEntries(LIST_FILTERS.map((k) => [k, f[k] || []])),
  };
}
function filterCount(f = boardFilter()) {
  return (f.updatedDays ? 1 : 0) + (f.createdDays ? 1 : 0) + LIST_FILTERS.filter((k) => f[k].length).length;
}
/** The time `ts` is in the last `days` days (no time: yes). */
const within = (ts, days) => !days || !ts || !(timeOf(ts) < Date.now() - days * 864e5);
function passesFilter(t, f) {
  return within(t.created, f.createdDays) && within(t.updated, f.updatedDays) && LIST_FILTERS.every((k) => !f[k].length || FILTER_BY_ID[k].values(t).some((v) => f[k].includes(v)));
}
function visibleTickets() {
  const f = boardFilter();
  return boardTickets().filter((t) => {
    if (ui.project !== "all" && t.projectKey !== ui.project) return false;
    if (ui.search && !`${t.key} ${t.summary}`.toLowerCase().includes(ui.search)) return false;
    return passesFilter(t, f) || ui.keep.has(t.key);
  });
}

const ROLE_ICON = { new: "circleDashed", work: "circleHalf", qa: "shield", done: "checkCircle" };
const laneIcon = (l, list, b = curBoard()) => ROLE_ICON[laneRole(l, b)] || (l.actions?.length ? stepInfo(l.actions[0].action, list).icon : "circle");

/** What a drop on the lane does for a card from `from`, shown in the lane head during a drag. */
function dropHint(l, from) {
  const steps = stepsFrom(l, from);
  if (!steps.length) return `Move to ${l.name}`;
  const first = stepInfo(steps[0].action).hint || `Move to ${l.name}`;
  return steps.length > 1 ? `${first} + ${steps.length - 1} more` : first;
}
const waits = (t) => needsYou(run(t.key));

function renderBoard() {
  const tickets = visibleTickets();
  const board = $("#board");
  // No match for the search or the filters: one message for the whole board.
  if (!tickets.length && boardTickets().length && (ui.search || filterCount() > 0)) {
    const what = ui.search ? `No tickets match “${esc(clip(ui.search, 40))}”` : "No tickets match the filters";
    const btn = ui.search && !filterCount() ? "Clear search" : ui.search ? "Clear search and filters" : "Clear filters";
    board.classList.add("is-empty");
    setHtml(board, `<div class="board-empty">${ic(ui.search ? "search" : "filter")}<b>${what}</b><span>${boardTickets().length} tickets are loaded.</span><button class="btn outline sm" data-filter-clear-board="1">${btn}</button></div>`);
    return;
  }
  // No card yet: the board shows the tickets that the user adds.
  if (!boardTickets().length && snap.connected && snap.lastSync) {
    board.classList.add("is-empty");
    setHtml(
      board,
      `<div class="board-empty">${ic("kanban")}<b>This board has no tickets yet</b><span>Add the Jira tickets that you want to work on.</span><div class="board-empty-acts"><button class="btn primary sm" data-add-jira>${ic("plus")}Add from Jira</button><button class="btn outline sm" data-new-task>${ic("pencil")}New task</button></div></div>`
    );
    return;
  }
  board.classList.remove("is-empty");
  const all = lanes();
  board.style.setProperty("--lanes", String(all.length));
  const html = all.map((c, i) => {
    // Tickets that wait for you go to the top of their column, the oldest wait first.
    const list = tickets.filter((t) => t.column === c.id);
    const sorted = [...list.filter(waits).sort((a, b) => String(run(a.key).phaseSince).localeCompare(String(run(b.key).phaseSince))), ...list.filter((t) => !waits(t))];
    const cards = sorted.map(cardHtml).join("");
    // Autopilot's lane: the user drags cards in, Autopilot starts them.
    const apLane = curBoard().autopilot?.pickUp && curBoard().autopilot.fromLane === c.id && apLaneOk(curBoard(), c.id);
    let empty = "";
    if (!list.length) {
      const [icon, text] =
        c.id === lanes()[0]?.id && !boardTickets().length && !snap.connected
          ? ["plus", "No tasks yet. Click New task, or press N."]
          : apLane
            ? ["pilot", "Nothing waits for Autopilot"]
            : hasStep(c, "startAgent")
            ? ["play", "Drag a ticket here to start an agent"]
            : hasStep(c, "startQa")
              ? ["shield", qaLaneOf(curBoard()) === c.id && laneTarget(curBoard(), curBoard().automation?.afterAgent, agentLaneOf(curBoard())) === c.id ? "Tickets come here when an agent finishes" : "Drag a ticket here to start QA"]
              : [laneIcon(c), "No tickets"];
      empty = `<div class="col-empty">${ic(icon)}<span>${text}</span></div>`;
    }
    const open = ui.laneMenu === c.id;
    const item = (act, icon, label, danger = false) =>
      `<button role="menuitem" class="compact ${danger ? "danger" : ""}" data-lane-act="${act}" data-lane="${esc(c.id)}">${ic(icon)}<b>${label}</b></button>`;
    const menu = open
      ? `<div class="menu lane-menu" role="menu" aria-label="${esc(c.name)} lane">${item("new-task", "plus", "New task here…")}${snap.connected ? item("add-jira", "link", "Add from Jira…") : ""}<div class="sep"></div>${item("edit", "pencil", "Edit lane…")}${i > 0 ? item("left", "chevronLeft", "Move left") : ""}${
          i < all.length - 1 ? item("right", "chevronRight", "Move right") : ""
        }${all.length > 1 ? `<div class="sep"></div>${item("delete", "trash", "Delete lane", true)}` : ""}</div>`
      : "";
    return `<section class="col${apLane ? " ap-lane" : ""}" data-col="${esc(c.id)}" data-role="${laneRole(c)}" aria-label="${esc(c.name)}">
      <div class="col-h" data-drop="${esc(dropHint(c))}">${ic(apLane ? "pilot" : laneIcon(c))}<span class="col-name" title="${esc(c.name)}">${esc(c.name)}</span><span class="count">${list.length}</span>
        <span class="col-tools"><button class="btn ghost-muted icon-xs lane-btn" data-lane-menu="${esc(c.id)}" aria-label="${esc(c.name)} lane actions" title="Lane actions" aria-haspopup="menu" aria-expanded="${open}">${ic("more")}</button>${menu}</span></div>
      ${apLane ? `<div class="ap-lane-hint">${ic("pilot")}<span>Autopilot starts these, ${curBoard().autopilot.order === "oldest" ? "oldest first" : "by priority"}. Drag a card here to give it to Autopilot.</span></div>` : ""}
      <div class="col-list">${cards}${empty}</div>
    </section>`;
  }).join("");
  const add = `<button class="lane-add" data-lane-add="1" title="Add a lane" aria-label="Add a lane">${ic("plus")}</button>`;
  setHtml(board, html + add);
}

/**
 * The newest readiness verdict for a ticket with no agent run yet: a check
 * that runs now (`checking`), or the last check's verdict (`ready`, `notReady`,
 * `alreadyDone`: the code already does what the ticket asks).
 */
function readiness(key) {
  if (run(key)) return null;
  const list = (snap.actionRuns || []).filter((x) => x.key === key && x.kind === "agent");
  for (let i = list.length - 1; i >= 0; i--) {
    const x = list[i];
    if (x.alreadyDone) return { ...x, verdict: "alreadyDone" };
    if (x.ready === true || x.ready === false) return { ...x, verdict: x.ready ? "ready" : "notReady" };
    const a = (snap.config.actions || []).find((c) => c.id === x.action);
    if (x.state === "running" && a?.readiness) return { ...x, verdict: "checking" };
  }
  return null;
}
/** The lane where finished work goes: the lane after a QA pass, else Done, else the last lane. */
function doneLane() {
  const list = lanes();
  return list.find((l) => l.id === doneLaneOf(curBoard())) || list[list.length - 1];
}
/** What happens to the cards of a deleted lane. */
const LANE_DEL_TEXT = "Its cards go to the other lanes. Jira does not change.";
function needsLine(v) {
  const n = v.missing.length;
  const answered = n - openQuestions(v).length;
  return answered ? `${answered} of ${n} questions answered` : `${n} question${n === 1 ? "" : "s"} for the reporter`;
}
function readinessRow(v) {
  const [tone, icon, l1, l2] =
    v.verdict === "checking"
      ? ["run", spinner(), `${v.name} checks the ticket`, ""]
      : v.verdict === "ready"
        ? ["pass", ic("checkCircle"), "Ready to implement", v.name]
        : v.verdict === "alreadyDone"
          ? ["wait", ic("checkCircle"), "Already done in the code", v.name]
          : ["wait", ic("help"), "Needs information", needsLine(v)];
  return cardLineHtml(tone, icon, l1, l2);
}
/** A card's line for an agent or a stage: an icon, a line in the colour of `tone`, and an optional detail. */
function cardLineHtml(tone, icon, l1, l2) {
  return `<div class="card-agent"><span class="tone-${tone}">${icon}</span><div class="tx"><div class="l1 tone-${tone}">${esc(l1)}</div>${l2 ? `<div class="l2">${esc(l2)}</div>` : ""}</div></div>`;
}
/** The answer the user has for question `i`: typed now, else saved. */
function answerOf(v, i) {
  return ui.answers[v.id]?.[i] ?? v.answers?.[i] ?? "";
}
/** The questions that have no answer yet. */
function openQuestions(v) {
  return v.missing.filter((_, i) => !answerOf(v, i).trim());
}
/** The open questions of a "needs information" verdict, as text for Jira. */
function questionsText(v) {
  return `Before we start ${v.key}, we need this information:\n${openQuestions(v).map((m) => `- ${m}`).join("\n")}`;
}
function questionsHtml(v) {
  const items = v.missing
    .map(
      (m, i) => `<li><span class="q-text" id="q-${esc(v.id)}-${i}">${esc(m)}</span>
      <textarea class="input q-answer" rows="1" data-field="ans-${esc(v.id)}-${i}" data-answer="${i}" maxlength="4000" placeholder="Your answer, if you know it" aria-labelledby="q-${esc(v.id)}-${i}">${esc(answerOf(v, i))}</textarea></li>`
    )
    .join("");
  return `<ol class="findings questions" data-run="${esc(v.id)}">${items}</ol>
    <label class="check q-jira"><input type="checkbox" data-answers-jira ${ui.answersToJira[v.id] ? "checked" : ""}><span>Also add my answers to Jira as a comment</span></label>`;
}

/** The ticket's place in Autopilot's line on its board, from 1 (0: not in the line). */
const apPlace = (t) => ((boardById(t.board) || curBoard()).autopilot?.pickUp && snap.autopilot?.[t.board]?.places?.[t.key]) || 0;
/** 2 → "2nd". */
const ordinal = (n) => `${n}${n % 100 >= 11 && n % 100 <= 13 ? "th" : ["th", "st", "nd", "rd"][n % 10] || "th"}`;

function cardHtml(t) {
  const r = run(t.key);
  const needs = needsYou(r) || (!r && stageNeeds(stageNow(t)));
  const label = `${t.key}: ${t.summary}${r ? `. ${runLine(r)}` : ""}${apWhy(t) ? `. Autopilot does not start it now: ${apWhy(t)}` : ""}`;
  return `<article class="card ${needs ? "needs" : ""} ${ui.drawerKey === t.key ? "sel" : ""}" data-key="${esc(t.key)}" data-col="${t.column}" tabindex="0" role="button" aria-label="${esc(label)}">
    <div class="card-top">${t.issueType ? typeIcon(t.issueType) : ""}${
      isMrCard(t)
        ? `<span class="key">${esc(mrRef(t).iid)}</span><span class="tag-local tag-repo" title="${esc(mrRef(t).project)}">${esc(mrRef(t).project.split("/").slice(-2).join("/"))}</span>`
        : `<span class="key">${esc(t.key)}</span>${t.local ? '<span class="tag-local" title="A local task: only Prompt Factory has it">Local</span>' : ""}`
    }${r?.autopilot ? `<span class="ap-tag" title="Autopilot started this agent">${ic("pilot")}Auto</span>` : ""}${
      apPlace(t) ? `<span class="ap-tag place" title="Autopilot starts it ${apPlace(t) === 1 ? "next" : `as number ${apPlace(t)}`}, when an agent slot is free">${apPlace(t) === 1 ? "Next" : apPlace(t)}</span>` : ""
    }${isMrCard(t) ? "" : prioIcon(t.priority)}${cardThreadHtml(t)}</div>
    <div class="title">${esc(t.summary)}</div>
    ${r ? agentRow(r) : stageNow(t) ? stageRow(t) : ticketMr(t.key) ? `<div class="card-agent card-mr"><div class="tx">${mrLineHtml(ticketMr(t.key))}</div></div>` : readiness(t.key) ? readinessRow(readiness(t.key)) : ""}
    ${holdLineHtml(t)}${apLineHtml(t)}
  </article>`;
}

/** A thread's icon: it waits for you, works, stopped, or is idle. */
const threadIcon = (th) =>
  th.state === "input" ? `<span class="tone-wait">${ic("help")}</span>` : th.state === "running" ? spinner() : th.state === "stopped" ? `<span class="tone-wait">${ic("stop")}</span>` : ic("thread");

/** The panel's link to the card's agent thread in T3 Code (see laneThread). */
function threadLinksHtml(t) {
  const th = laneThread(t);
  if (!th?.link) return "";
  const tip = `Open it in T3 Code (T): ${[th.label, threadState(th)].filter(Boolean).join(" · ")}`;
  return `<button class="btn ghost xs th-open ${th.state ? `th-${th.state}` : ""}" data-url="${esc(th.link)}" title="${esc(tip)}">${threadIcon(th)}Agent thread${ic("external")}</button>`;
}

/**
 * The card's button to its agent thread in T3 Code, so the user can steer the
 * agent from the board. It always shows while an agent works or waits; for an
 * idle thread it shows when the pointer or the focus is on the card.
 */
function cardThreadHtml(t) {
  const th = laneThread(t);
  if (!th?.link) return "";
  const tip = `Open the agent thread in T3 Code (T): ${[th.label, threadState(th)].filter(Boolean).join(" · ")}`;
  return `<button class="card-thread ${th.state ? `live th-${th.state}` : ""}" data-url="${esc(th.link)}" title="${esc(tip)}" aria-label="${esc(tip)}">${ic("thread")}</button>`;
}

/**
 * Why Autopilot does not start a card of its lane now ("" when it does, or
 * the card is not in the lane): it had a run, a start failed, Autopilot is paused, outside the working hours, the budget
 * is used, the agent limit.
 */
function apWhy(t) {
  const b = boardById(t.board) || curBoard();
  const st = snap.autopilot?.[b.id];
  if (!b.autopilot?.pickUp || !st || st.state === "off" || isBusy(run(t.key))) return "";
  if (st.why?.[t.key]) return st.why[t.key];
  if (!st.places?.[t.key]) return "";
  return (
    {
      paused: "Autopilot is paused",
      hours: `Outside the working hours${st.hoursNote ? ` · ${st.hoursNote.toLowerCase()}` : ""}`,
      t3: "Waits for T3 Code",
      budget: "The daily budget is used",
      agents: `At the agent limit · ${st.working} of ${st.maxAgents} at work`,
    }[st.state] || ""
  );
}
/** One quiet line on the card with `apWhy`. */
function apLineHtml(t) {
  const why = apWhy(t);
  if (!why) return "";
  // A reason of the card itself (not of Autopilot's state): the alert icon.
  const card = !!snap.autopilot?.[(boardById(t.board) || curBoard()).id]?.why?.[t.key];
  return `<div class="card-jira" title="${esc(`Autopilot does not start it now: ${why}.`)}">${ic(card ? "alert" : "pilot")}<span>${esc(why)}</span></div>`;
}

/**
 * A card that the board holds where Jira's status does not put it: one quiet
 * line with the Jira status. Also when the status sync is off for the ticket.
 */
function holdLineHtml(t) {
  const h = t.hold;
  // Jira's status fits the lane (a middle lane with no status): nothing to say.
  if (!h || h.fits) return "";
  const why = h.unsynced
    ? "Status sync is off for this ticket"
    : h.boardOnly
      ? "Moved on the board only. Open the card to move it in Jira."
      : `Jira did not follow the card. ${h.reason}`;
  return `<div class="card-jira" title="${esc(why)}">${ic(h.unsynced ? "unlink" : "link")}<span>Jira: ${esc(t.status)}${h.unsynced ? " · sync off" : ""}</span></div>`;
}

/**
 * "Move in Jira", "Try Jira again" (`hold-retry`) or "Sync the status again"
 * (`sync-on`): Jira gets the lane where the board holds the card.
 */
async function holdToJira(key, what) {
  const retry = what === "hold-retry";
  const done = await act(() => invoke(retry ? "retry_hold" : "set_status_sync", retry ? { key } : { key, on: true }), {
    err: retry ? `Could not move ${key} in Jira` : `Could not turn the status sync on for ${key}`,
    btn: document.querySelector(`#drawer-head [data-act="${what}"]`),
  });
  if (!done) return;
  document.querySelectorAll(`#toasts .toast[data-offer="${CSS.escape(key)}"]`).forEach((t) => t.remove());
  const h = ticket(key)?.hold;
  if (h && !h.unsynced && !h.fits) toast(retry ? `Jira did not move ${key}` : `${key}: status sync on, but Jira did not follow`, `${h.reason} The card stays in ${lane(ticket(key).column)?.name || ""}.`, "warn");
  else toast(retry ? `${key}: Jira follows the board` : `${key}: status sync on`, "", "good");
}

/** JSON with sorted object keys: two values compare equal whatever their key order. */
function stableJson(v) {
  return JSON.stringify(v, (_, x) => (x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
}

/**
 * The Jira status at the top of the ticket panel: a button with a link icon
 * (broken when the board shows the card where Jira's status does not put it,
 * or the sync is off). Its menu says why and holds the ways to make them agree.
 */
function statusBadgeHtml(t) {
  if (t.local || !snap.connected) return `<span class="badge outline" title="${t.local ? "Lane" : "Jira status"}">${esc(t.status)}</span>`;
  const h = t.hold;
  const apart = !!h && (h.unsynced || !h.fits);
  const here = esc(lane(t.column)?.name || t.column);
  const st = `<b>${esc(t.status)}</b>`;
  const info = !h || !apart
    ? ""
    : h.unsynced
      ? `<p>Status sync is off. Jira says ${st}; the card stays where you put it.</p>`
      : h.boardOnly
        ? `<p>Jira says ${st}. The board shows <b>${here}</b>: you moved it on the board only.</p>`
        : `<p>Jira says ${st}. The board shows <b>${here}</b>.</p>${h.reason ? `<p class="why">${esc(h.reason)}</p>` : ""}`;
  const item = (act, icon, label, hint) =>
    `<button role="menuitem" data-act="${act}">${ic(icon)}<div><b>${esc(label)}</b><span>${esc(hint)}</span></div></button>`;
  const items = [];
  if (apart && !h.unsynced)
    items.push(h.boardOnly ? item("hold-retry", "link", "Move in Jira", `Jira gets a status of ${lane(t.column)?.name || "the card's lane"}.`) : item("hold-retry", "refresh", "Try Jira again", `Jira gets a status of ${lane(t.column)?.name || "the card's lane"}.`));
  items.push(item("hold-status", "list", "Set a Jira status…", "The moves that Jira allows now. The card stays here."));
  items.push(
    h?.unsynced
      ? item("sync-on", "link", "Sync the status again", "Jira gets the card's lane when it can.")
      : item("sync-off", "unlink", "Stop syncing the status", "The card stays where you put it.")
  );
  const open = ui.menuOpen === "status";
  const tip = apart ? (h.unsynced ? "Status sync is off" : "Jira and the board do not agree") : "Jira status";
  return `<div class="menu-wrap"><button class="badge outline status-btn ${apart ? "apart" : ""}" data-act="status-menu" title="${tip}" aria-haspopup="menu" aria-expanded="${open}">${ic(apart ? "unlink" : "link")}${esc(t.status)}${ic("chevronDown", "chev")}</button>
    <div class="menu status-menu ${open ? "" : "hidden"}" role="menu" aria-label="Jira status">${info ? `<div class="status-info">${info}</div>` : ""}${items.join("")}</div></div>`;
}

/** "Set a Jira status…": the moves Jira allows now. The card stays in its lane. */
async function openStatusDialog(key) {
  const t = ticket(key);
  if (!t) return;
  const here = lane(t.column)?.name || t.column;
  const modal = openModal(
    `${modalHead(`Set the Jira status of ${esc(key)}`, `Jira changes the status only. The card stays in ${esc(here)}.`, 'data-js="close"')}
    <div class="mb" id="js-body"><div class="loading">${spinner()}Reading the moves from Jira…</div></div>`
  );
  modal.addEventListener("click", async (e) => {
    if (e.target.closest('[data-js="close"]')) return closeModal();
    const b = e.target.closest("[data-tr]");
    if (!b || b.disabled) return;
    modal.querySelectorAll("[data-tr]").forEach((x) => (x.disabled = true));
    b.querySelector(".sm-ic").innerHTML = spinner();
    try {
      applySnapshot(await invoke("set_jira_status", { key, transition: b.dataset.tr }));
      closeModal(true);
      toast(`${key}: Jira status is ${b.dataset.to}`, "", "good");
    } catch (err) {
      closeModal(true);
      toast(`Could not set the Jira status of ${key}`, err, "error");
    }
  });
  const body = $("#js-body", modal);
  let moves;
  try {
    moves = await invoke("status_moves", { key });
  } catch (err) {
    if (body.isConnected) setHtml(body, errorHtml(err, "Could not read the moves"));
    return;
  }
  if (!body.isConnected) return;
  if (!moves.length) return setHtml(body, `<p class="muted">Jira allows no move from ${esc(t.status)}. Change the status in Jira.</p>`);
  setHtml(
    body,
    `<p class="help">Jira allows these moves from <b>${esc(t.status)}</b>.</p><div class="status-moves" role="list">${moves
      .map(
        (m) => `<button class="status-move" role="listitem" data-tr="${esc(m.id)}" data-to="${esc(m.toStatus)}"><span class="sm-ic">${ic(m.lane === t.column ? "check" : "arrowRight")}</span><span class="sm-tx"><b>${esc(m.toStatus)}</b><span>${
          `A status of ${esc(m.laneName)}${m.lane === t.column ? " · Jira and the board agree" : ""}`
        }${m.name && m.name !== m.toStatus ? ` · ${esc(m.name)}` : ""}</span></span></button>`
      )
      .join("")}</div>`
  );
  $("[data-tr]", modal)?.focus();
}

/** The agent's state on a card: an icon, one line, and a short detail. */
function agentRow(r) {
  const look = runLook(r);
  let detail = "";
  switch (r.phase) {
    case "implementing":
    case "qa":
      detail = harnessLabel(r.phase === "qa" ? r.qa : r.implement);
      break;
    case "needsInput":
      detail = clip(r.question, 120) || "Open the ticket to answer.";
      break;
    case "implDone":
      detail = boardHasQa(r) ? "Automatic QA is off. Open the ticket to start QA." : r.implThread?.branch || r.branch;
      break;
    case "passed":
      if (r.mrStep === "pushing") detail = "Opening the merge request…";
      else if (ticketMr(r.key)) return agentRowHtml(r, look, mrLineHtml(ticketMr(r.key)));
      else detail = r.implThread?.branch || r.branch;
      break;
    case "needsYou":
      detail = `After ${r.round} round${r.round === 1 ? "" : "s"}. Send the findings back, or mark the ticket done.`;
      break;
    case "failed": {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      detail = clip(ev ? ev.text : "", 100);
      break;
    }
  }
  return agentRowHtml(r, look, detail ? `<div class="l2 ${r.phase === "passed" && !r.mrStep ? "mono" : ""}">${esc(detail)}</div>` : "");
}
const mrLineHtml = (mr) => `<div class="l2 mr"><span class="tone-${mrTone(mr)}">${ic("gitMerge")}${esc(mrLine(mr))}</span></div>`;
function agentRowHtml(r, look, l2) {
  // How long it works, or how long it waits for you.
  const timed = (isBusy(r) && ACTIVE.has(r.phase)) || needsYou(r);
  const since = timed ? `<span class="since" title="${needsYou(r) ? "Waits for you since" : "Works since"} ${esc(clock(r.phaseSince))}">${ago(r.phaseSince)}</span>` : "";
  return `<div class="card-agent"><span class="tone-${look.iconTone}">${look.icon}</span><div class="tx"><div class="l1 tone-${look.tone}">${esc(runLine(r))}${since}</div>${l2}</div></div>`;
}

// ---- drag and drop (pointer events: works the same in every webview)

$("#board").addEventListener("click", (e) => {
  if (e.target.closest("[data-filter-clear-board]")) return clearAll();
  if (e.target.closest("[data-add-jira]")) return openAddDialog();
  if (e.target.closest("[data-new-task]")) return openTaskDialog();
  if (e.target.closest("[data-lane-add]")) return openSettings("board", { addLane: true });
  const tog = e.target.closest("[data-lane-menu]");
  if (tog) {
    ui.laneMenu = ui.laneMenu === tog.dataset.laneMenu ? null : tog.dataset.laneMenu;
    renderBoard();
    if (ui.laneMenu) $("#board .lane-menu [role=menuitem]")?.focus({ preventScroll: true });
    else $(`[data-lane-menu="${CSS.escape(tog.dataset.laneMenu)}"]`)?.focus();
    return;
  }
  const b = e.target.closest("[data-lane-act]");
  if (b) laneAction(b.dataset.laneAct, b.dataset.lane);
});
$("#board").addEventListener("keydown", (e) => {
  const m = e.target.closest(".lane-menu");
  if (!m || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  e.preventDefault();
  const items = [...m.querySelectorAll("[role=menuitem]")];
  const i = items.indexOf(document.activeElement);
  const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : (i + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
  items[next]?.focus();
});
document.addEventListener("pointerdown", (e) => {
  if (ui.laneMenu && !e.target.closest(".col-tools")) {
    ui.laneMenu = null;
    renderBoard();
  }
});

/** Saves a new lane list (move or delete from the board) at once. */
async function saveLanes(list, done) {
  try {
    const config = structuredClone(snap.config);
    const b = config.boards.find((x) => x.id === curBoard().id);
    if (b) b.lanes = list;
    applySnapshot(await invoke("save_settings", { config }));
    if (done) toast(done);
  } catch (err) {
    toast("Could not change the lanes", err, "error");
  }
}
async function laneAction(act, id) {
  ui.laneMenu = null;
  renderBoard();
  const list = structuredClone(lanes());
  const i = list.findIndex((l) => l.id === id);
  if (i < 0) return;
  if (act === "edit") return openSettings("board", { lane: id });
  if (act === "new-task") return openTaskDialog({ lane: id });
  if (act === "add-jira") return openAddDialog({ lane: id });
  if (act === "left" || act === "right") {
    const j = act === "left" ? i - 1 : i + 1;
    if (j < 0 || j >= list.length) return;
    [list[i], list[j]] = [list[j], list[i]];
    await saveLanes(list);
    return $(`[data-lane-menu="${CSS.escape(id)}"]`)?.focus();
  }
  if (act === "delete") {
    const a = curBoard().automation || {};
    // A place (the next lane, the agent's lane) follows the lanes: only a lane chosen by name stops working.
    const used = [a.afterAgent, a.afterPass, a.afterFail].includes(id);
    const ok = await confirmDialog({
      title: `Delete the ${list[i].name} lane?`,
      text: `${LANE_DEL_TEXT}${used ? " The agent pipeline stops moving tickets to it." : ""}`,
      ok: "Delete lane",
      danger: true,
    });
    if (!ok) return;
    list.splice(i, 1);
    await saveLanes(list, "Lane deleted");
  }
}
/**
 * Card drag. A mouse drags after a 6 px move. A finger must hold the card
 * still for TOUCH_HOLD ms first: a swipe scrolls the board, a tap opens the
 * card. Near the board's edges the board scrolls, so a far lane can take a drop.
 */
const TOUCH_HOLD = 350;
const TOUCH_SLOP = 10;
const EDGE = 48;
const boardScroll = () => $("#board").parentElement;

function beginDrag(d) {
  d.active = true;
  const rect = d.el.getBoundingClientRect();
  d.dx = d.x - rect.left;
  d.dy = d.y - rect.top;
  d.clone = d.el.cloneNode(true);
  d.clone.classList.add("drag-clone");
  d.clone.style.width = `${rect.width}px`;
  document.body.appendChild(d.clone);
  d.el.classList.add("ghosted");
  boardScroll().classList.add("drag-on");
  placeDrag(d, d.x, d.y);
}

/** Moves the clone to the pointer and marks the lane under it. */
function placeDrag(d, x, y) {
  d.px = x;
  d.py = y;
  d.clone.style.left = `${x - d.dx}px`;
  d.clone.style.top = `${y - d.dy}px`;
  const col = document.elementFromPoint(x, y)?.closest(".col");
  const over = col ? col.dataset.col : null;
  if (over !== d.over) {
    document.querySelectorAll(".col.drop").forEach((c) => c.classList.remove("drop"));
    if (col && over !== d.from) {
      col.classList.add("drop");
      const head = col.querySelector(".col-h");
      if (head && lane(over)) head.dataset.drop = dropHint(lane(over), d.from);
    }
    $("#board").classList.toggle("dragging", true);
    d.over = over;
  }
  // Near an edge of the board, scroll it (faster closer to the edge).
  const r = boardScroll().getBoundingClientRect();
  const speed = (gap) => Math.round(((EDGE - gap) / EDGE) * 14);
  d.vx = x < r.left + EDGE ? -speed(x - r.left) : x > r.right - EDGE ? speed(r.right - x) : 0;
  d.vy = y < r.top + EDGE ? -speed(y - r.top) : y > r.bottom - EDGE ? speed(r.bottom - y) : 0;
  if ((d.vx || d.vy) && !d.raf) d.raf = requestAnimationFrame(() => edgeScroll(d));
}
function edgeScroll(d) {
  d.raf = 0;
  if (ui.drag !== d || !(d.vx || d.vy)) return;
  boardScroll().scrollBy(d.vx, d.vy);
  placeDrag(d, d.px, d.py);
}

$("#board").addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  if (e.target.closest("button")) return;
  const card = e.target.closest(".card");
  if (!card) return;
  const d = { key: card.dataset.key, from: card.dataset.col, x: e.clientX, y: e.clientY, el: card, active: false, over: null, touch: e.pointerType !== "mouse" };
  ui.drag = d;
  if (d.touch) {
    // Hold to drag. Until then the browser may scroll (and then cancels this pointer).
    card.classList.add("holding");
    d.timer = setTimeout(() => {
      if (ui.drag !== d) return;
      card.classList.remove("holding");
      navigator.vibrate?.(12);
      beginDrag(d);
    }, TOUCH_HOLD);
    return;
  }
  try {
    card.setPointerCapture(e.pointerId);
  } catch (_) {
    // Synthetic or already-released pointers cannot be captured; the board still gets the events.
  }
});

$("#board").addEventListener("pointermove", (e) => {
  const d = ui.drag;
  if (!d) return;
  if (!d.active) {
    const moved = Math.hypot(e.clientX - d.x, e.clientY - d.y);
    // A finger that moves before the hold is a scroll, not a drag.
    if (d.touch) {
      if (moved > TOUCH_SLOP) endDrag(e, true);
      return;
    }
    if (moved < 6) return;
    beginDrag(d);
  }
  placeDrag(d, e.clientX, e.clientY);
});
// While a finger drags a card, the page must not scroll under it.
$("#board").addEventListener("touchmove", (e) => ui.drag?.active && e.cancelable && e.preventDefault(), { passive: false });
// A long press must not open the browser's menu on a card.
$("#board").addEventListener("contextmenu", (e) => ui.drag?.touch && e.preventDefault());

function endDrag(e, cancelled) {
  const d = ui.drag;
  if (!d) return;
  ui.drag = null;
  clearTimeout(d.timer);
  cancelAnimationFrame(d.raf);
  d.el.classList.remove("holding");
  boardScroll().classList.remove("drag-on");
  document.querySelectorAll(".col.drop").forEach((c) => c.classList.remove("drop"));
  $("#board").classList.remove("dragging");
  if (d.clone) d.clone.remove();
  d.el.classList.remove("ghosted");
  if (!d.active) {
    if (!cancelled) openDrawer(d.key);
    return;
  }
  $("#board")._html = null; // the drag changed the DOM; force a redraw
  if (!cancelled && d.over && d.over !== d.from) onDrop(d.key, d.from, d.over);
  else renderBoard();
}
$("#board").addEventListener("pointerup", (e) => endDrag(e, false));
$("#board").addEventListener("pointercancel", (e) => endDrag(e, true));

// ---- keyboard: move between cards, open, start

/** The cards as columns of elements, in screen order. */
function cardGrid() {
  return [...document.querySelectorAll("#board .col")].map((c) => [...c.querySelectorAll(".card")]);
}
function focusCard(key) {
  const el = key && document.querySelector(`#board .card[data-key="${CSS.escape(key)}"]`);
  if (el) {
    el.focus();
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  return !!el;
}
$("#board").addEventListener("keydown", (e) => {
  const card = e.target.closest(".card");
  if (!card || e.altKey || e.ctrlKey || e.metaKey) return;
  const key = card.dataset.key;
  // The card's thread button takes Enter and Space itself.
  if (e.target.closest("button") && (e.key === "Enter" || e.key === " ")) return;
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    return openDrawer(key);
  }
  if (e.key === "t") {
    e.preventDefault();
    if (!openAgentThread(key)) toast(`${key} has no agent thread`, "A thread link shows on the card when an agent starts on it.");
    return;
  }
  if (e.key === "s") {
    e.preventDefault();
    const r = run(key);
    if (isBusy(r)) return toast(`An agent is at work on ${key}`, "Wait until it stops.", "warn");
    return openDispatch(key);
  }
  const grid = cardGrid();
  const ci = grid.findIndex((col) => col.includes(card));
  const ri = grid[ci].indexOf(card);
  let target = null;
  if (e.key === "ArrowDown" || e.key === "j") target = grid[ci][ri + 1];
  else if (e.key === "ArrowUp" || e.key === "k") target = grid[ci][ri - 1];
  else if (e.key === "ArrowRight" || e.key === "l" || e.key === "ArrowLeft" || e.key === "h") {
    const step = e.key === "ArrowRight" || e.key === "l" ? 1 : -1;
    for (let c = ci + step; c >= 0 && c < grid.length; c += step)
      if (grid[c].length) {
        target = grid[c][Math.min(ri, grid[c].length - 1)];
        break;
      }
  } else return;
  e.preventDefault();
  if (target) focusCard(target.dataset.key);
});
// j, k or an arrow key with no focus starts at the selected card, or the first one.
document.addEventListener("keydown", (e) => {
  if (ui.modalOpen || ui.settingsOpen || e.target !== document.body || !["j", "k", "ArrowDown", "ArrowUp"].includes(e.key)) return;
  if ($("#board-view").classList.contains("hidden")) return;
  const first = document.querySelector("#board .card");
  if (!first) return;
  e.preventDefault();
  if (!focusCard(ui.drawerKey)) focusCard(first.dataset.key);
});

async function onDrop(key, from, to) {
  const r = run(key);
  const target = lane(to);
  const source = lane(from);
  // QA findings that wait go back to the agent (the backend does it); a card
  // that comes back from a QA lane with earlier agent work only moves. A card
  // with no agent work yet opens the start dialog from any lane.
  const findingsWait = r?.phase === "needsYou" && r.findings?.length;
  const backFromQa = hasStep(source, "startQa") && !!r?.implThread?.id;
  if (hasStep(target, "startAgent", from) && !isBusy(r) && !findingsWait && !backFromQa) {
    renderBoard();
    return openDispatch(key, { lane: to });
  }
  if (hasStep(target, "startQa", from) && r && !isBusy(r) && r.implThread?.id && r.phase !== "passed") {
    renderBoard();
    return act(() => invoke("move_ticket", { key, lane: to }), { ok: `${key}: QA checking`, err: `Could not start QA for ${key}` });
  }
  if (isBusy(r)) toast(`An agent is at work on ${key}`, "Moving the ticket in Jira does not stop the agent.", "warn");
  // Move the card at once; the backend confirms or the next snapshot corrects it.
  const t = ticket(key);
  if (t) t.column = to;
  renderBoard();
  try {
    applySnapshot(await invoke("move_ticket", { key, lane: to }));
    const h = ticket(key)?.hold;
    if (h && h.boardOnly && !h.fits && h.lane === to) {
      toast(`Moved ${key} to ${target?.name || to}`, `On the board only. Jira stays in ${ticket(key).status}.`, "", {
        action: { label: "Move in Jira too", run: () => holdToJira(key, "hold-retry") },
      });
      // holdToJira closes the offer when Jira moves another way (the ⋯ menu).
      $("#toasts").lastElementChild.dataset.offer = key;
    } else if (h && !h.unsynced && !h.fits && h.lane === to)
      toast(`Moved ${key} to ${target?.name || to}`, `${h.reason} The card stays where you put it.`, "warn");
    dropFeedback(key, from, target);
  } catch (err) {
    toast(`Could not move ${key}`, err, "error");
    try {
      applySnapshot(await invoke("get_state"));
    } catch (_) {}
  }
}

/**
 * After a move: say which lane steps started, and keep the card on the board
 * when the filter hides its new status (else it seems to go nowhere).
 */
function dropFeedback(key, from, target) {
  const t = ticket(key);
  if (!t || !target) return;
  const started = stepsFrom(target, from)
    .map((s) => (snap.config.actions || []).find((a) => a.id === s.action))
    .filter((a) => a?.kind === "agent")
    .map((a) => a.name);
  const f = boardFilter();
  const hidden = !passesFilter(t, f);
  if (hidden) ui.keep.add(key);
  if (!hidden && !started.length) return;
  const parts = [];
  if (started.length) parts.push(`${started.join(" and ")} started. The result shows on the card.`);
  if (hidden) {
    const why = f.statuses.length && !f.statuses.includes(t.status) ? `The Status filter hides "${t.status}"` : "The board filter hides it";
    parts.push(`${why}. The card stays until you change the filter.`);
  }
  const showStatus = hidden && f.statuses.length && !f.statuses.includes(t.status);
  toast(`${key} is in ${target.name}`, parts.join(" "), hidden ? "warn" : "", {
    action: showStatus ? { label: `Show "${t.status}" on the board`, run: () => applyFilter({ ...f, statuses: [...f.statuses, t.status] }) } : null,
  });
  renderBoard();
}

/**
 * Runs a backend action. `btn`: the button that asked for it; it shows a
 * spinner and cannot be clicked again until the action ends.
 */
async function act(fn, { ok = "", err: errTitle = "The action did not work", btn = null } = {}) {
  let label = null;
  if (btn) {
    if (btn.dataset.busy) return false;
    btn.dataset.busy = "1";
    label = btn.innerHTML;
    btn.disabled = true;
    btn.innerHTML = `${spinner()}${esc(btn.textContent.trim())}`;
  }
  try {
    applySnapshot(await fn());
    if (ok) toast(ok);
    return true;
  } catch (err) {
    toast(errTitle, err, "error");
    return false;
  } finally {
    // The panel may have been drawn again; then the old button is gone.
    if (btn && btn.isConnected) {
      btn.disabled = false;
      btn.innerHTML = label;
    }
    if (btn) delete btn.dataset.busy;
  }
}

/**
 * Runs `fn` while `id` is in ui.busy, so that the panel shows the button of
 * `id` as busy. Does nothing when `id` is busy already.
 */
async function whileBusy(id, fn) {
  if (ui.busy.has(id)) return;
  ui.busy.add(id);
  renderDrawer();
  try {
    await fn();
  } finally {
    ui.busy.delete(id);
    renderDrawer();
  }
}

// ------------------------------------------------------------ drawer

function openDrawer(key) {
  // A ticket opens on the board.
  if (ui.view === "stats") {
    ui.view = "board";
    document.body.classList.remove("view-stats");
  }
  ui.menuOpen = false;
  if (ui.dismiss?.key !== key) ui.dismiss = null;
  if (ui.drawerKey !== key) {
    $("#composer-text").value = "";
    ui.composerOpen = null;
  }
  if (ui.drawerKey !== key) {
    ui.replyTo = null;
    $("#jc-text").value = "";
  }
  ui.drawerKey = key;
  ui.drawerReturn = key;
  // A thread that works, waits for the user or stopped: the Thread tab first.
  ui.drawerTab = laneThread(ticket(key))?.state ? "thread" : run(key) ? "agent" : "ticket";
  loadDetails(key, { maxAge: 60_000 });
  render();
  // The focus goes into the panel, so the keyboard continues there.
  $("#drawer-title")?.focus({ preventScroll: true });
  // A docked panel leaves the board in view: show the selected card.
  document.querySelector(`#board .card[data-key="${CSS.escape(key)}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
function closeDrawer() {
  const back = ui.drawerReturn;
  ui.drawerKey = null;
  ui.dismiss = null;
  render();
  focusCard(back);
}

/** The panel tabs. "Thread" shows when the card has an agent thread, "Merge request" when it has one. */
const tabs = () => [...(laneThread(ticket(ui.drawerKey)) ? ["thread"] : []), "agent", "ticket", "comments", ...(ticketMr(ui.drawerKey) ? ["mr"] : [])];
function showTab(tab) {
  ui.drawerTab = tab;
  // Comments and attachments: read again when the copy is older than a minute.
  if (tab === "ticket" || tab === "comments") loadDetails(ui.drawerKey, { maxAge: 60_000 });
  renderDrawer();
}
$("#drawer-tabs").addEventListener("click", (e) => {
  const b = e.target.closest("[data-tab]");
  if (b) showTab(b.dataset.tab);
});
$("#drawer-tabs").addEventListener("keydown", (e) => {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  const list = tabs();
  const i = list.indexOf(ui.drawerTab) + (e.key === "ArrowRight" ? 1 : -1);
  showTab(list[(i + list.length) % list.length]);
  $(`#drawer-tabs [data-tab="${ui.drawerTab}"]`).focus();
});

function renderDrawer() {
  const drawer = $("#drawer");
  const t = ui.drawerKey && ticket(ui.drawerKey);
  syncDock();
  if (!t) {
    drawer.classList.add("hidden");
    return;
  }
  drawer.classList.remove("hidden");
  const r = run(t.key);
  const card = stateCard(t, r);
  // A card with a list (findings, questions, details) folds, so the tabs keep their room.
  // Closed by default on small screens; the user's choice stays for this ticket and state.
  const foldable = !!card.html;
  const ck = `${t.key}|${r ? r.phase : readiness(t.key)?.verdict || "none"}`;
  // Items to send stay in view: the user sees them before the send button.
  const open = !foldable || (ui.stateOpen.get(ck) ?? (card.keepOpen || !smallPanel()));
  const menu = menuItems(t, r);
  if (!menu.length && ui.menuOpen === "more") ui.menuOpen = false;
  const link = (url, icon, label) => `<button class="btn ghost xs" data-url="${esc(url)}">${ic(icon)}${esc(label)}${ic("external")}</button>`;
  const links = isMrCard(t)
    ? [link(t.url, "gitMerge", "GitLab")]
    : t.local
      ? [`<span class="tag-local" title="Only Prompt Factory has this task">Local task</span>`, ...(snap.connected ? [`<button class="btn ghost xs" data-act="to-jira">${ic("upload")}Create in Jira</button>`] : [])]
      : [link(t.url, "ticket", "Jira")];
  links.push(threadLinksHtml(t));

  const busyBtn = (act) => ui.busy.has(`${t.key}:${act}`);
  const actionBtn = (a, i) => {
    const kind = a.kind || (i === 0 ? "primary" : "outline");
    const pending = a.act && busyBtn(a.act);
    return `<button class="btn sm ${kind}" ${a.act ? `data-act="${a.act}"` : `data-url="${esc(a.url)}"`}${a.tip ? ` title="${esc(a.tip)}"` : ""} ${pending || a.disabled ? "disabled" : ""}>${
      pending ? spinner() : a.icon ? ic(a.icon) : ""
    }${esc(a.label)}</button>`;
  };
  const menuHtml = menu
    .map((m, i) => {
      if (m.head) return `${i ? '<div class="sep"></div>' : ""}<div class="menu-head">${esc(m.head)}</div>`;
      return `${m.danger && i > 0 ? '<div class="sep"></div>' : ""}<button role="menuitem" data-act="${m.act}" class="${m.danger ? "danger" : ""} ${m.compact ? "compact" : ""}">${ic(m.icon)}<div><b>${esc(m.label)}</b>${
        m.hint ? `<span>${esc(m.hint)}</span>` : ""
      }</div></button>`;
    })
    .join("");

  // One row: icon, title, short facts, actions. The explanation is the tooltip.
  // A card with a list shows its actions under the list while the list is open.
  const meta = open ? card.meta : card.sum || card.meta;
  const stateHead = `${card.icon}<span class="state-t"${card.tip ? ` title="${esc(card.tip)}"` : ""}>${esc(card.title)}</span>${
    meta ? `<span class="state-m" title="${esc(meta)}">${esc(meta)}</span>` : ""
  }`;
  const rowActs = !(foldable && open);
  const acts = card.actions.length ? `<div class="state-acts${rowActs ? "" : " below"}">${card.actions.map(actionBtn).join("")}</div>` : "";
  setHtml($("#drawer-head"), `
    <div class="dh-bar">${t.issueType ? typeIcon(t.issueType) : ""}<button class="key-copy" data-copy="${esc(t.key)}" data-copy-what="Ticket key copied" title="Copy ${esc(t.key)}">${esc(t.key)}${ic("copy")}</button>${statusBadgeHtml(t)}
      <span class="spacer"></span>
      ${
        menu.length
          ? `<div class="menu-wrap"><button class="btn ghost-muted icon-sm" data-act="menu" title="More actions" aria-label="More actions" aria-haspopup="menu" aria-expanded="${ui.menuOpen === "more"}">${ic("more")}</button>
        <div class="menu ${ui.menuOpen === "more" ? "" : "hidden"}" role="menu" aria-label="More actions">${menuHtml}</div></div>`
          : ""
      }
      <button class="btn ghost-muted icon-sm" data-act="close" title="Close (Esc)" aria-label="Close">${ic("x")}</button></div>
    <h2 id="drawer-title" tabindex="-1">${esc(t.summary)}</h2>
    ${
      t.reporter || t.created
        ? `<p class="dh-meta">${t.reporter ? `${isMrCard(t) ? "Opened" : "Reported"} by <b>${esc(t.reporter)}</b>` : ""}${t.reporter && t.created ? " · " : ""}${
            t.created ? `<time datetime="${esc(t.created)}" title="Created ${esc(day(t.created))}">${t.reporter ? "" : "Created "}${date(t.created)}</time>` : ""
          }</p>`
        : ""
    }
    <div class="dh-links">${links.join("")}</div>
    <div class="state ${card.tone}" role="status">
      <div class="state-row">${
        foldable
          ? `<button class="state-h state-toggle" data-act="state-toggle" data-ck="${esc(ck)}" data-field="state-toggle" aria-expanded="${open}" aria-controls="state-body" title="${open ? "Hide" : "Show"} the details">${stateHead}<span class="state-chev">${ic("chevronDown")}</span></button>`
          : `<div class="state-h">${stateHead}</div>`
      }${rowActs ? acts : ""}</div>
      ${foldable ? `<div class="state-body" id="state-body" ${open ? "" : "hidden"}>${card.html}</div>` : ""}
      ${rowActs ? "" : acts}
    </div>`);
  $("#drawer-head").querySelectorAll(".q-answer").forEach(growTextarea);
  // An open card that leaves the tabs too little room starts closed (until the user opens it).
  if (foldable && open && !card.keepOpen && !ui.stateOpen.has(ck) && $("#drawer-body").clientHeight < 240) {
    ui.stateOpen.set(ck, false);
    return renderDrawer();
  }

  const mr = ticketMr(t.key);
  if (!mr && ui.drawerTab === "mr") ui.drawerTab = r ? "agent" : "ticket";
  const th = laneThread(t);
  if (!th && ui.drawerTab === "thread") ui.drawerTab = r ? "agent" : "ticket";
  $("#tab-thread").classList.toggle("hidden", !th);
  $("#tab-mr").classList.toggle("hidden", !mr);
  $("#tab-mr-dot").className = mr ? `tab-dot tone-${mrTone(mr)}` : "tab-dot";
  $("#tab-mr").title = mr ? mrLine(mr) : "";
  document.querySelectorAll("#drawer-tabs button").forEach((b) => {
    const on = b.dataset.tab === ui.drawerTab;
    b.classList.toggle("on", on);
    b.setAttribute("aria-selected", String(on));
    b.tabIndex = on ? 0 : -1;
  });
  const details = ui.details[t.key];
  const nComments = details?.data?.comments.length;
  $("#tab-comments-count").textContent = nComments ? String(nComments) : "";
  const tabHtml = { thread: threadTab, agent: agentTab, ticket: ticketTab, comments: commentsTab, mr: (t, r) => mrBoxHtml(t, r, mr) }[ui.drawerTab] || agentTab;
  const bodyEl = $("#drawer-body");
  // The Thread tab follows the newest step while the user reads the end.
  const atEnd = bodyEl.scrollHeight - bodyEl.scrollTop - bodyEl.clientHeight < 80;
  setHtml(bodyEl, tabHtml(t, r));
  renderComposer(t, r);
  renderJiraComposer(t);

  // Scroll after the composers show, because they change the body's height.
  const view =
    ui.drawerTab === "thread" ? `${t.key}|thread|${th?.id}` : `${t.key}|${ui.drawerTab}|${r?.phase}|${r?.events.length}|${ui.drawerTab === "agent" ? "" : details?.at}`;
  if (ui.drawerView !== view) {
    ui.drawerView = view;
    const body = $("#drawer-body");
    // The newest step and the newest comment are at the bottom. The state card already shows what waits for you.
    if ((r && ui.drawerTab === "agent" && isBusy(r)) || ui.drawerTab === "comments" || ui.drawerTab === "thread") body.scrollTop = body.scrollHeight;
    else body.scrollTop = 0;
  } else if (ui.drawerTab === "thread" && atEnd) bodyEl.scrollTop = bodyEl.scrollHeight;
}

/** The thread the user talks to: the one that waits, else the implementation agent. */
function talkThread(r) {
  return r && ((r.phase === "needsInput" || r.phase === "stopped") && r.waitingOn === "qa" ? r.qaThread : r.implThread);
}

/**
 * The Thread tab's message box. It shows in full when the agent works (the
 * message steers it), waits for an answer, or stopped. In the other states
 * one row ("Message the agent…") opens it.
 */
function renderComposer(t, r) {
  const wrap = $("#composer");
  const th = ui.drawerTab === "thread" ? laneThread(t) : null;
  const approval = !!th && (ui.threadData[th.id]?.data?.approval || (th.kind !== "step" && th.state === "input" && r?.pendingRequests > 0));
  const can = !!th && !approval;
  wrap.classList.toggle("hidden", !can);
  if (!can) return;
  const answer = th.state === "input";
  const open = !!th.state || ui.composerOpen === t.key;
  $("#composer-quiet").classList.toggle("hidden", open);
  $(".composer", wrap).classList.toggle("hidden", !open);
  const box = $("#composer-text");
  const who = th.kind === "qa" ? "the QA agent" : th.kind === "step" ? th.label : "the agent";
  if (!box.dataset.sending) {
    const ph = answer ? "Answer the agent…" : th.state === "running" ? "Steer the agent…" : th.state === "stopped" ? "Tell the agent how to continue…" : `Message ${who}…`;
    box.placeholder = ph;
    box.setAttribute("aria-label", ph.replace("…", ""));
  }
  const qaAfter = !r || !boardHasQa(r) ? "" : r.qaEnabled ? "Then QA checks the work again." : "QA does not start by itself.";
  let hint = "";
  if (answer) hint = "Enter sends. Shift+Enter adds a line.";
  else if (th.state === "running") hint = "It reads your message at its next step.";
  else if (th.kind !== "impl") hint = th.state === "stopped" && th.kind === "qa" ? "The QA agent continues." : "It starts a new turn in T3 Code.";
  else if (r?.phase === "stopped") hint = `The agent continues on its branch. ${qaAfter}`;
  else if (r?.phase === "passed") hint = `The agent continues on its branch. ${qaAfter}${r.mr ? " The merge request changes only when the agent pushes again." : ""}`;
  else if (r?.phase === "needsYou") hint = `The agent works on your message. ${qaAfter}`;
  else if (r?.phase === "implDone") hint = `The agent continues on its branch. ${qaAfter}`;
  else if (r?.phase === "failed") hint = "The agent gets your message and continues.";
  $("#composer-hint").textContent = hint.trim();
  $("#composer-send").disabled = !box.value.trim() || !!box.dataset.sending;
  // The options of the question, as buttons.
  const opts = answer && th.kind !== "step" ? answerOptions(r?.question) : [];
  const chips = $("#composer-chips");
  chips.classList.toggle("hidden", !opts.length);
  setHtml(chips, opts.map((o) => `<button type="button" class="chip" data-opt="${esc(o.id)}" title="${esc(o.text)}"><b>${esc(o.id)}</b>${esc(clip(o.text, 48))}</button>`).join(""));
}
$("#composer-chips").addEventListener("click", (e) => {
  const b = e.target.closest("[data-opt]");
  if (!b) return;
  const box = $("#composer-text");
  box.value = b.dataset.opt;
  $("#composer-send").disabled = false;
  box.focus();
});

/** What is happening now, and the next step, for the panel's status card. */
/** A phone or a low window: the status card starts closed. */
const smallPanel = () => matchMedia("(max-width: 720px), (max-height: 700px)").matches;
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

function stateCard(t, r) {
  const spin = spinner();
  const st = (name) => `<span class="st">${ic(name)}</span>`;
  const repo = r ? r.projectTitle || (r.autoRepo ? "finding the repository" : "") : "";
  if (!r) {
    // A run on another board: one run for each ticket, so this board can not start one.
    const other = runAny(t.key);
    if (other) {
      const b = boardById(other.board);
      return {
        tone: needsYou(other) ? "wait" : "idle",
        icon: st("kanban"),
        title: `An agent works on it on ${b?.name || "another board"}`,
        meta: runLine(other),
        tip: "A ticket has one agent run at a time.",
        actions: [{ act: "open-other-board", label: `Open it on ${b?.name || "that board"}`, icon: "arrowRight" }],
      };
    }
    const sx = stageNow(t) || stageSent(t);
    if (sx) return stageCard(t, sx);
    if (inDoneLane(t)) return { tone: "idle", icon: st("checkCircle"), title: "This ticket is done", actions: [] };
    const v = readiness(t.key);
    const thread = v?.link ? [{ url: v.link, label: "Open the thread", icon: "external", kind: "ghost" }] : [];
    if (v?.verdict === "checking")
      return {
        tone: "run",
        icon: spin,
        title: `${v.name} checks the ticket`,
        meta: ago(v.started),
        tip: "Can an agent implement the ticket now?",
        actions: [{ act: "dispatch", label: "Start agent now", icon: "play", kind: "outline" }, ...thread],
      };
    if (v?.verdict === "alreadyDone") {
      const done = doneLane();
      return {
        tone: "wait",
        icon: st("checkCircle"),
        title: "Already done in the code",
        tip: `The code already does this. Check the evidence, then move the ticket to ${done.name}.`,
        html: v.detail ? `<div class="state-q">${esc(v.detail)}</div>` : "",
        sum: clip(v.detail || "", 90),
        actions: [
          { act: `move:${done.id}`, label: `Move to ${done.name}`, icon: "checkCircle" },
          { act: "dispatch", label: "Start agent anyway", icon: "play", kind: "ghost" },
          ...thread,
        ],
      };
    }
    if (v?.verdict === "notReady")
      return {
        tone: "wait",
        icon: st("help"),
        title: "The ticket needs more information",
        tip: `Answer what you know. Ask the reporter the rest.`,
        html: questionsHtml(v),
        sum: openQuestions(v).length ? plural(openQuestions(v).length, "open question") : "All questions answered",
        actions: [
          { act: "answers-check", label: "Check again", icon: "rotate" },
          { act: "post-questions", label: "Ask the rest in Jira", icon: "message", kind: "outline" },
          { act: "copy-questions", label: "Copy questions", icon: "copy", kind: "ghost" },
          { act: "answers-start", label: "Start agent", icon: "play", kind: "ghost" },
        ],
      };
    if (v?.verdict === "ready")
      return {
        tone: "pass",
        icon: st("checkCircle"),
        title: "Ready to implement",
        tip: `${v.name} found enough information. Its result goes into the agent's instructions.`,
        actions: [{ act: "dispatch", label: "Start agent", icon: "play" }, ...thread],
      };
    const start = { act: "dispatch", label: "Start agent", icon: "play", tip: `An agent implements it on a new branch. ${afterAgentText(boardById(t.board) || curBoard())}`.trim() };
    // In Autopilot's lane: its place in the line.
    const place = apPlace(t);
    if (place) return { tone: "idle", icon: `<span class="st tone-run">${ic("pilot")}</span>`, title: "Up next for Autopilot", meta: place === 1 ? "Next in line" : `${ordinal(place)} in line`, tip: "Autopilot starts it when an agent slot is free.", actions: [start] };
    return { tone: "idle", icon: st("bot"), title: "No agent yet", actions: [start] };
  }
  const branch = r.implThread?.branch || r.branch;
  // Where the user watches a working agent: the thread that does the work.
  const workLink = (qa) => (qa ? r.qaThread?.link : r.implThread?.link);
  const branchActs = () => {
    const acts = [];
    if (branch) acts.push({ act: "copy-branch", label: "Copy branch", icon: "copy", kind: "ghost" });
    if (r.implThread?.worktreePath) acts.push({ act: "open-worktree", label: "Open worktree", icon: "folder", kind: "ghost" });
    return acts;
  };
  const branchLine = () => [branch && `Branch ${branch}`, repo].filter(Boolean).join(" · ");
  switch (r.phase) {
    case "implementing":
    case "qa": {
      const qa = r.phase === "qa";
      const href = workLink(qa);
      const th = qa ? r.qaThread : r.implThread;
      return {
        tone: qa ? "qa" : "run",
        icon: spin,
        title: runLine(r),
        meta: [ago(r.phaseSince), harnessLabel(qa ? r.qa : r.implement), repo].filter(Boolean).join(" · "),
        actions: th?.id
          ? [{ act: "stop", label: "Stop", icon: "stop", kind: "danger-outline", tip: "Stop the agent. Its work stays." }]
          : href
            ? [{ url: href, label: "T3 Code", icon: "external", kind: "outline", tip: "Open the agent's thread in T3 Code" }]
            : [],
      };
    }
    case "stopped": {
      const qa = r.waitingOn === "qa";
      return {
        tone: "wait",
        icon: st("stop"),
        title: runLine(r),
        meta: `By you, ${ago(r.phaseSince)} ago`,
        actions: [
          { act: "continue", label: "Continue", icon: "play", tip: "Send the agent a message. It continues in the same thread." },
          qa ? { act: "qa", label: "Run QA again", icon: "shield", kind: "ghost" } : { act: "dispatch", label: "Start over", icon: "rotate", kind: "ghost" },
        ],
      };
    }
    case "needsInput": {
      const thread = talkThread(r);
      // The code already does what the ticket asks: no QA, no merge request.
      if (r.noChange)
        return {
          tone: "wait",
          icon: st("help"),
          title: runLine(r),
          html: r.question ? `<div class="state-q">${esc(r.question)}</div>` : "",
          sum: clip(r.question || "", 90),
          tip: "The agent changed nothing. Mark the ticket done, or reply to ask for a change.",
          actions: [{ act: "done", label: "Mark as done", icon: "checkCircle" }],
        };
      if (r.pendingRequests > 0)
        return {
          tone: "wait",
          icon: st("alert"),
          title: runLine(r),
          meta: "Answer it in T3 Code",
          tip: "Answer the approval in T3 Code.",
          actions: thread?.link ? [{ url: thread.link, label: "T3 Code", icon: "external", tip: "Open the agent's thread in T3 Code" }] : [],
        };
      return {
        tone: "wait",
        icon: st("help"),
        title: runLine(r),
        html: r.question ? `<div class="state-q">${esc(r.question)}</div>` : "",
        sum: clip(r.question || "", 90),
        meta: r.question ? "" : "See the last step below",
        tip: "Answer in the box at the bottom of the panel.",
        actions: [],
      };
    }
    case "implDone": {
      if (boardHasQa(r))
        return {
          tone: "wait",
          icon: st("shield"),
          title: runLine(r),
          meta: "Automatic QA is off",
          actions: [{ act: "qa", label: "Start QA", icon: "shield" }, ...branchActs()],
        };
      // A board with no QA step: the agent's result ends the agent work.
      const mr = r.mr ? [{ act: "tab-mr", label: `Merge request !${r.mr.iid}`, icon: "gitMerge", kind: "outline" }] : snap.gitlab && r.implThread?.id ? [{ act: "mr", label: "Open merge request", icon: "gitMerge" }] : [];
      return {
        tone: "pass",
        icon: st("checkCircle"),
        title: runLine(r),
        meta: branchLine(),
        actions: [...mr, ...branchActs()],
      };
    }
    case "passed": {
      const title = `${runLine(r)}${r.round > 1 ? ` in round ${r.round}` : ""}`;
      if (r.mrStep === "pushing")
        return { tone: "pass", icon: spin, title, meta: "Pushing the branch", tip: "The agent pushes the branch. Then Prompt Factory opens the merge request.", actions: [] };
      const canMr = snap.gitlab && r.implThread?.id;
      if (r.mr) {
        // The merge request section under this card shows the details.
        return {
          tone: "pass",
          icon: st("checkCircle"),
          title,
          meta: r.mr.state === "closed" ? "Merge request closed; the branch stays" : "",
          html: notesHtml(r),
          actions:
            r.mr.state === "closed" && canMr
              ? [{ act: "mr", label: "Open a new merge request", icon: "gitMerge" }]
              : [{ act: "tab-mr", label: `Merge request !${r.mr.iid}`, icon: "gitMerge", kind: "outline" }],
        };
      }
      const acts = canMr ? [{ act: "mr", label: r.mrStep === "error" ? "Try again" : "Open merge request", icon: "gitMerge" }] : [];
      if (r.mrStep === "error")
        return { tone: "fail", icon: st("alert"), title: "Could not open the merge request", meta: clip(r.mrError, 240), actions: [...acts, ...branchActs()] };
      return { tone: "pass", icon: st("checkCircle"), title, meta: branchLine(), html: notesHtml(r), actions: [...acts, ...branchActs()] };
    }
    case "needsYou": {
      const list = findingList(r);
      const kept = list.filter((f) => !f.dismissed).length;
      const all = list.length > 0 && kept === 0;
      const send = kept === list.length ? "Send findings back" : `Send ${kept} finding${kept === 1 ? "" : "s"} back`;
      return {
        tone: "wait",
        icon: `<span class="st tone-fail">${ic("xCircle")}</span>`,
        title: runLine(r),
        meta: all ? "All findings dismissed" : r.question || `Round ${r.round}`,
        tip: all
          ? "You dismissed all findings. Mark the ticket done, or run QA again."
          : "Send the findings back for one more round, or mark the ticket done.",
        html: findingsHtml(r) + notesHtml(r),
        // The title has the count; the summary shows what the first one says.
        sum:
          kept === list.length
            ? `${clip(list[0]?.text || "", 90)}${list.length > 1 ? ` · ${list.length - 1} more` : ""}`
            : `${kept} of ${plural(list.length, "finding")} to send back`,
        actions: all
          ? [{ act: "done", label: "Mark as done", icon: "checkCircle" }, ...(r.implThread?.id ? [{ act: "qa", label: "Run QA again", icon: "shield" }] : []), ...branchActs()]
          : [{ act: "sendback", label: send, icon: "reply" }, { act: "done", label: "Mark as done", icon: "checkCircle" }, ...branchActs()],
      };
    }
    case "failed": {
      const ev = [...r.events].reverse().find((e) => e.kind === "error");
      const hasThread = r.implThread?.id || r.qaThread?.id;
      return {
        tone: "wait",
        icon: `<span class="st tone-fail">${ic("alert")}</span>`,
        title: runLine(r),
        meta: ev ? ev.text.replace(/\.$/, "") : "The agent stopped with no result",
        html: ev?.detail ? `<details class="state-details"><summary>Details</summary><pre>${esc(ev.detail)}</pre></details>` : "",
        actions: hasThread
          ? [
              { act: "retry", label: "Ask for the result again", icon: "rotate" },
              { act: "dispatch", label: "Start over", icon: "play" },
            ]
          : [{ act: "dispatch", label: "Start again", icon: "play" }],
      };
    }
  }
  return { tone: "idle", icon: st("circle"), title: r.phase, actions: [] };
}

/** Rare or destructive actions, kept out of the way in the ⋯ menu. */
function menuItems(t, r) {
  const items = [];
  // While an agent works, the run has no menu items: the agent thread link steers or stops it.
  if (r && !isBusy(r)) {
    if ((r.phase === "passed" || r.phase === "needsYou") && r.implThread?.id) items.push({ act: "qa", icon: "shield", label: "Run QA again", hint: "A new QA agent checks the branch." });
    if (r.phase !== "passed" && r.phase !== "needsYou" && r.implThread?.id)
      items.push({ act: "done", icon: "checkCircle", label: "Mark as done", hint: boardHasQa(r) ? "No more QA rounds." : `The ticket moves to ${lane(doneLaneOf(curBoard()))?.name || "the last lane"}.` });
    if (!inDoneLane(t) && r.phase !== "needsInput")
      items.push({ act: "dispatch", icon: "rotate", label: "Start over with a new agent", hint: "New thread and new branch. The old ones stay." });
  }
  // The keyboard path for a drag: move the ticket in Jira.
  const moves = lanes().filter((c) => c.id !== t.column);
  items.push({ head: "Move to" });
  for (const c of moves) items.push({ act: `move:${c.id}`, icon: laneIcon(c), label: c.name, compact: true });
  const stages = boardById(t.board)?.stages || [];
  if (stages.length) {
    items.push({ head: "Run a stage" });
    for (const x of stages) items.push({ act: `run-stage:${x.id}`, icon: "bot", label: x.name, compact: true });
  }
  const own = snap.config.actions || [];
  if (own.length) {
    items.push({ head: "Run an action" });
    for (const a of own) items.push({ act: `run-action:${a.id}`, icon: KINDS[a.kind]?.icon || "zap", label: a.name, compact: true });
  }
  // A ticket with agent work has T3 threads: settle them when you finish with the ticket.
  if (snap.t3Online && (r || (snap.actionRuns || []).some((x) => x.key === t.key && x.link))) {
    items.push({ head: "Agent threads" });
    items.push({ act: "settle", icon: "inbox", label: "Settle agent threads", compact: true });
  }
  if (t.local && !isMrCard(t)) {
    items.push({ head: "Task" });
    items.push({ act: "edit-task", icon: "pencil", label: "Edit task…", compact: true });
    if (snap.connected && !isBusy(r)) items.push({ act: "to-jira", icon: "upload", label: "Create in Jira…", compact: true });
  }
  if (t.added && r?.board !== t.board) items.push({ act: "remove-added", icon: "x", label: "Remove from the board", compact: true });
  if (r && !isBusy(r)) items.push({ act: "forget", icon: "trash", label: "Forget this run", hint: "Stop tracking it. The T3 Code threads stay.", danger: true });
  if (t.local && !isMrCard(t) && !isBusy(r)) items.push({ act: "delete-task", icon: "trash", label: "Delete task", hint: "The task and its comments go.", danger: true });
  return items;
}

const EV_ICON = {
  start: ["run", "play"],
  jira: ["", "refresh"],
  warn: ["wait", "alert"],
  question: ["wait", "help"],
  answer: ["run", "reply"],
  stop: ["wait", "stop"],
  done: ["pass", "check"],
  qa: ["qa", "shield"],
  pass: ["pass", "check"],
  fail: ["fail", "x"],
  error: ["fail", "alert"],
  info: ["", "branch"],
  pr: ["pass", "gitMerge"],
  autopilot: ["run", "pilot"],
};

// Runs saved before the backend fix say "· low ·". Show the same casing as the rest of the UI.
const effortCase = (s) => s.replace(/ · (minimal|low|medium|high|xhigh|max)\b/g, (_, w) => ` · ${w[0].toUpperCase()}${w.slice(1)}`);
// Runs saved before the state names were fixed say "Agent asks a question".
const oldNames = (s) => s.replace(/^(QA agent|Agent) asks a question$/, (_, w) => (w === "QA agent" ? "QA agent waits for your answer" : "Waits for your answer"));
const isPath = (s) => /^\/\S+$/.test(String(s).trim());

/** One step of the timeline. `quiet`: the state card shows this detail. */
function evHtml(e, quiet) {
  const [cls, icon] = EV_ICON[e.kind] || EV_ICON.info;
  let body = "";
  if (!quiet && isPath(e.detail) && !e.items.length) {
    // A path: one line with a copy button, not a block.
    body = `<div class="ev-path"><span class="mono" title="${esc(e.detail)}">${esc(e.detail.trim().split("/").slice(-2).join("/"))}</span><button class="btn ghost-muted xs" data-copy="${esc(e.detail.trim())}" data-copy-what="Path copied" aria-label="Copy path">${ic("copy")}</button></div>`;
  } else if (!quiet && (e.detail || e.items.length)) {
    const long = e.detail.length > 420 || e.detail.split("\n").length > 6 || e.items.length > 4;
    body = `<div class="quote md ${long ? "clamp" : ""}">${mdHtml(e.detail)}${e.items.length ? `<ul>${e.items.map((x) => `<li>${mdInline(x)}</li>`).join("")}</ul>` : ""}</div>${
      long ? `<button class="more-btn" data-more aria-expanded="false">Show more</button>` : ""
    }`;
  }
  return `<div class="ev ${e.kind === "jira" ? "minor" : ""}"><div class="ic ${cls}">${ic(icon)}</div><div><div class="what"><span>${esc(oldNames(effortCase(e.text)))}</span><span class="when">${clock(e.at)}</span></div>${body}</div></div>`;
}

const ACTION_STATE = {
  running: ["run", "loader", "Running"],
  ok: ["pass", "check", "Finished"],
  failed: ["fail", "alert", "Failed"],
  input: ["wait", "help", "Waiting for you"],
  waits: ["wait", "help", "Waiting for you"],
  stopped: ["wait", "stop", "Stopped"],
};

// ------------------------------------------------------------ stage results

/** The card's stage runs on its board, oldest first. */
const stageRuns = (t) => (snap?.actionRuns || []).filter((x) => x.kind === "stage" && x.key === t.key && (!x.board || x.board === t.board));
/** The card's newest stage run, when it runs, waits, failed, or has a send
 * that did not end (a finished result whose send failed): what the card shows. */
function stageNow(t) {
  const list = stageRuns(t);
  const x = list[list.length - 1];
  return x && !x.cleared && (x.state !== "ok" || fxOpen(x).length) ? x : null;
}
/** The card's newest stage run when it finished and sent items: the panel
 * keeps it, with the links, until the user clicks Done. */
function stageSent(t) {
  const list = stageRuns(t);
  const x = list[list.length - 1];
  return x && !x.cleared && x.state === "ok" && (x.effects || []).some((er) => er.sent?.length) ? x : null;
}
/** Stage states that need the user: a result that waits, a question, a failure. */
const STAGE_NEEDS = new Set(["waits", "input", "failed", "stopped"]);
/** A stage run that needs the user: one of those states, or a send that failed. */
const stageNeeds = (x) => !!x && !x.cleared && (STAGE_NEEDS.has(x.state) || (x.effects || []).some((er) => er.state === "failed"));
/** The short line of a stage run that needs the user. */
const stageNeedLine = (x) =>
  x.state === "failed" ? `${x.name} failed` : x.state === "stopped" ? `${x.name} stopped` : x.state === "input" ? `${x.name} asks you` : fxNeedLine(x) || (x.outcome ? `${x.name}: ${x.outcome}` : x.name);
/** The stage of a stage run, from its board. */
const stageOf = (x) => (boardById(x.board)?.stages || curBoard().stages || []).find((s) => `stage:${s.id}` === x.action) || null;
/** A field value as text. */
function fieldText(v) {
  if (v == null || v === "") return "—";
  if (typeof v === "boolean") return v ? "Yes" : "No";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}
/** "summary", "file_path" → "File path". */
const fieldLabel = (n) => (n.charAt(0).toUpperCase() + n.slice(1)).replace(/_/g, " ");
/**
 * A stage's result fields: single values as a list of names and values, and
 * each list as numbered items. In an item, the longest text is the main line
 * and the other values go under it.
 */
/** One item of a result list: short values as badges, the main text, the other values under it. */
function itemHtml(it) {
  if (it == null || typeof it !== "object") return `<span class="sr-main">${esc(fieldText(it))}</span>`;
  const entries = Object.entries(it);
  const MAIN = ["text", "description", "problem", "message", "finding", "body", "comment", "title", "summary"];
  const texts = entries.filter(([, y]) => typeof y === "string");
  const main = MAIN.map((n) => texts.find(([k]) => k === n)).find(Boolean) || texts.sort((a, b) => b[1].length - a[1].length)[0];
  const rest = entries.filter((e) => e !== main);
  // A short choice-like value (one word, for example a severity) shows as a badge.
  const badges = rest.filter(([, y]) => typeof y === "string" && y.length <= 14 && /^[^\s/.:]+$/.test(y));
  const meta = rest.filter((e) => !badges.includes(e));
  return `${badges.map(([k, y]) => `<span class="badge outline sr-badge" title="${esc(fieldLabel(k))}">${esc(y)}</span>`).join("")}<span class="sr-main">${esc(main ? main[1] : "")}</span>${
    meta.length ? `<span class="sr-meta">${meta.map(([k, y]) => `<span><b>${esc(fieldLabel(k))}</b> <span class="mono">${esc(fieldText(y))}</span></span>`).join("")}</span>` : ""
  }`;
}
/** A stage result's fields. `skip`: list fields that an effect shows (with check boxes). */
function resultHtml(x, skip = new Set()) {
  const res = x.result && typeof x.result === "object" ? x.result : {};
  const defs = stageOf(x)?.fields?.length ? stageOf(x).fields : Object.keys(res).map((name) => ({ name, kind: Array.isArray(res[name]) ? "list" : "text" }));
  const single = [];
  const lists = [];
  for (const d of defs) {
    const v = res[d.name];
    if (v === undefined || skip.has(d.name)) continue;
    if (Array.isArray(v)) {
      const items = v.map((it) => `<li>${itemHtml(it)}</li>`);
      lists.push(`<div class="sr-list"><div class="sr-h">${esc(fieldLabel(d.name))} · ${v.length}</div>${v.length ? `<ol class="sr-items">${items.join("")}</ol>` : `<p class="help">None.</p>`}</div>`);
    } else single.push(`<dt>${esc(fieldLabel(d.name))}</dt><dd>${esc(fieldText(v))}</dd>`);
  }
  if (!single.length && !lists.length) return "";
  return `<div class="stage-res">${single.length ? `<dl class="kv sr-kv">${single.join("")}</dl>` : ""}${lists.join("")}</div>`;
}
// ------------------------------------------------------------ stage effects

/** The stage effect of an effect run. */
const fxOf = (x, er) => (stageOf(x)?.effects || []).find((e) => e.id === er.effect) || null;
/** The items of the effect's list in the result. */
const fxItems = (x, e) => (Array.isArray(x.result?.[e.list]) ? x.result[e.list] : []);
/** The effects of a result that wait for the user: asks, or failed. */
const fxOpen = (x) => (x.effects || []).filter((er) => er.state === "asks" || er.state === "failed" || er.state === "sending");
/** "2 comments", "1 bug". */
function fxNoun(e, n) {
  const w = e.kind === "jiraIssues" ? (e.issueType || "Bug").toLowerCase() : "comment";
  return `${n} ${w}${n === 1 ? "" : "s"}`;
}
/** The card's merge request as "!482", for the button. */
function fxMrRef(t) {
  const m = ticketMr(t.key);
  return m ? `!${m.iid}` : isMrCard(t) ? mrRef(t).iid : "the merge request";
}
/** The items the user chose: not sent yet, and not unticked. */
function fxChosen(x, e, er) {
  const off = ui.fxOff[`${x.id}:${er.effect}`] || new Set();
  return fxItems(x, e)
    .map((_, i) => i)
    .filter((i) => !off.has(i) && !(er.sent || []).some((s) => s.item === i));
}
/** The short line of a result that waits for its effects: "3 findings to post". */
function fxNeedLine(x) {
  const er = fxOpen(x)[0];
  const e = er && fxOf(x, er);
  if (!e) return "";
  const n = fxItems(x, e).length - (er.sent || []).length;
  return e.kind === "jiraIssues" ? `${fxNoun(e, n)} to create` : `${n} ${fieldLabel(e.list).toLowerCase()} to post`;
}
/** A Jira effect with no project of its own needs a Jira ticket: it uses the ticket's project. */
const fxNoProject = (t, e) => e.kind === "jiraIssues" && !e.project && (t.local || isMrCard(t));
/** The send button of an effect that waits. */
function fxAction(t, x, er) {
  const e = fxOf(x, er);
  if (!e || er.state === "sending") return null;
  const n = fxChosen(x, e, er).length;
  const label = e.kind === "jiraIssues" ? `Create ${n} Jira ${fxNoun(e, n).replace(/^\d+ /, "")}` : `Post ${fxNoun(e, n)} to ${fxMrRef(t)}`;
  return { act: `fx-send:${x.id}:${er.effect}`, label, icon: e.kind === "jiraIssues" ? "plus" : "send", disabled: !n || fxNoProject(t, e) };
}
/** What the effects of a result did, or the items to choose. */
function effectsHtml(t, x) {
  return (x.effects || [])
    .map((er) => {
      const e = fxOf(x, er);
      if (!e) return "";
      const items = fxItems(x, e);
      const sentAt = (i) => (er.sent || []).find((s) => s.item === i);
      const off = ui.fxOff[`${x.id}:${er.effect}`] || new Set();
      const open = er.state === "asks" || er.state === "failed" || er.state === "sending";
      const where =
        e.kind === "jiraIssues"
          ? fxNoProject(t, e)
            ? `Not a Jira ticket. Set the project of the effect in Settings → Stages.`
            : `Each item becomes a Jira ${esc(e.issueType || "Bug")} in ${e.project ? `project <b>${esc(e.project)}</b>` : `the ${esc(t.projectKey || "card's")} project`}${t.local || isMrCard(t) ? "" : `, linked to ${esc(t.key)}`}.`
          : `Each item becomes a comment on ${esc(fxMrRef(t))}, posted as you.`;
      const rows = items
        .map((it, i) => {
          const s = sentAt(i);
          // Sent: a check. Waits: a check box. Closed and not sent: a dash.
          const box = s
            ? `<span class="fx-mark sent" title="Sent">${ic("check")}</span>`
            : open
              ? `<input type="checkbox" data-fx-item="${i}" data-fx="${esc(x.id)}:${esc(er.effect)}" ${off.has(i) ? "" : "checked"} ${er.state === "sending" ? "disabled" : ""} aria-label="Send item ${i + 1}">`
              : `<span class="fx-mark" title="Not sent">–</span>`;
          const link = s ? `<button class="btn ghost xs fx-link" data-url="${esc(s.link)}">${esc(s.label)}${ic("external")}</button>` : "";
          return `<li class="${s ? "sent" : open ? "" : "unsent"}">${box}<div class="fx-body">${itemHtml(it)}${link}</div></li>`;
        })
        .join("");
      const head =
        er.state === "done"
          ? `${ic("checkCircle")}${e.kind === "jiraIssues" ? `Created ${fxNoun(e, (er.sent || []).length)}` : `Posted ${fxNoun(e, (er.sent || []).length)} to ${esc(fxMrRef(t))}`}`
          : er.state === "skipped"
            ? `${ic("x")}Not sent`
            : er.state === "sending"
              ? `${spinner()}${e.kind === "jiraIssues" ? "Creating the issues…" : "Posting the comments…"}`
              : `${ic(e.kind === "jiraIssues" ? "bug" : "message")}${esc(fieldLabel(e.list))} · choose what goes out`;
      return `<div class="fx ${er.state}"><div class="fx-h">${head}</div>
        <ul class="fx-items">${rows}</ul>
        ${er.error ? errorHtml(er.error) : ""}
        ${open ? `<p class="help fx-ask">${ic("info")}<span>Prompt Factory sends nothing until you click. ${where}</span></p>` : ""}</div>`;
    })
    .join("");
}
/** The stages that ran on the card, as a row of chips: the newest run of each stage. */
function stageBarHtml(t) {
  const seen = new Map();
  for (const x of stageRuns(t)) seen.set(x.action, x);
  if (!seen.size) return "";
  const chip = (x) => {
    const [cls, icon] = ACTION_STATE[x.state] || ACTION_STATE.failed;
    return `<span class="stg-chip ${cls}">${ic(icon, x.state === "running" ? "spin" : "")}${esc(x.name)}${x.outcome ? ` · ${esc(x.outcome)}` : ""}</span>`;
  };
  return `<div class="stage-bar">${[...seen.values()].map(chip).join(`<span class="sep">→</span>`)}</div>`;
}
/** The card's line for its stage: working, waiting for you, stopped, or failed. */
function stageRow(t) {
  const x = stageNow(t);
  if (!x) return "";
  const [tone, icon, l1, l2] =
    x.state === "running"
      ? ["run", spinner(), `${x.name} · ${ago(x.started)}`, WORKSPACES[stageOf(x)?.workspace]?.short || ""]
      : x.state === "waits" || x.state === "ok"
        ? ["wait", ic("help"), x.outcome ? `${x.name}: ${x.outcome}` : x.name, fxNeedLine(x) || "Waiting for you"]
        : x.state === "input"
          ? ["wait", ic("help"), x.name, "Waiting for you"]
          : x.state === "stopped"
            ? ["wait", ic("stop"), x.name, "Stopped"]
            : ["fail", ic("alert"), `${x.name} failed`, clip(x.detail || "", 80)];
  return cardLineHtml(tone, icon, l1, l2);
}
/** The panel's status card for a stage run (see stateCard). */
function stageCard(t, x) {
  const st = stageOf(x);
  const sid = x.action.slice(6);
  const thread = x.link ? [{ url: x.link, label: "Open the thread", icon: "external", kind: "ghost" }] : [];
  const again = st ? [{ act: `run-stage:${sid}`, label: "Run again", icon: "refresh", kind: "outline" }] : [];
  const dismiss = { act: `stage-done:${x.id}`, label: "Dismiss", icon: "x", kind: "ghost" };
  const bar = stageBarHtml(t);
  if (x.state === "running")
    return {
      tone: "run",
      icon: spinner(),
      title: `${x.name}: working`,
      meta: [ago(x.started), (WORKSPACES[st?.workspace]?.short || "").replace(/\.$/, "")].filter(Boolean).join(" · "),
      tip: "The result shows here.",
      html: bar,
      actions: x.thread ? [{ act: `stop-step:${x.id}`, label: "Stop", icon: "stop", kind: "danger-outline", tip: "Stop the agent. Its work stays." }] : thread,
    };
  if (x.state === "stopped")
    return { tone: "wait", icon: `<span class="st">${ic("stop")}</span>`, title: `${x.name}: stopped`, meta: `By you, ${ago(x.finished || x.started)} ago`, html: bar, actions: [...again, ...thread, dismiss] };
  if (x.state === "input")
    return { tone: "wait", icon: `<span class="st">${ic("help")}</span>`, title: `${x.name}: waiting for you`, meta: x.detail || "Answer it in the Thread tab", html: bar, actions: [...thread, dismiss] };
  if (x.state === "failed")
    return { tone: "fail", icon: `<span class="st">${ic("alert")}</span>`, title: `${x.name} failed`, meta: x.detail, html: bar, actions: [...again, ...thread, dismiss] };
  // Lists that an effect sends show once, with their check boxes.
  const fxLists = new Set((x.effects || []).map((er) => fxOf(x, er)?.list).filter(Boolean));
  const sends = fxOpen(x).map((er) => fxAction(t, x, er)).filter(Boolean);
  const finished = x.state === "ok" && !fxOpen(x).length;
  return {
    tone: finished ? "pass" : "wait",
    icon: `<span class="st">${ic(finished ? "checkCircle" : "help")}</span>`,
    title: x.outcome ? `${x.name}: ${x.outcome}` : `${x.name} gave no known outcome`,
    meta: x.detail,
    html: bar + resultHtml(x, fxLists) + effectsHtml(t, x),
    sum: fxNeedLine(x) || clip(x.detail || "", 90),
    // Open while items wait to go, and after a send, so the links to what went out show.
    keepOpen: fxOpen(x).length > 0 || (x.effects || []).some((er) => er.sent?.length),
    actions: [
      ...sends,
      { act: `stage-done:${x.id}`, label: sends.length ? "Done, send nothing" : "Done", icon: "check", kind: sends.length ? "outline" : undefined },
      ...again,
      ...thread,
    ],
  };
}
// ------------------------------------------------------------ thread tab

/** Reads the thread (T3 Code's newest steps) and draws the tab again. */
async function loadThread(key, th) {
  const c = (ui.threadData[th.id] ||= {});
  if (c.loading) return;
  c.loading = true;
  try {
    c.data = await invoke("thread_view", { key, thread: th.id });
    c.error = "";
  } catch (e) {
    c.error = String(e);
  }
  c.loading = false;
  c.at = Date.now();
  if (ui.drawerKey === key && ui.drawerTab === "thread") renderDrawer();
}
// While the tab shows: every 3 s when the agent works, else every 20 s.
setInterval(() => {
  if (!ui.drawerKey || ui.drawerTab !== "thread" || document.hidden) return;
  const t = ticket(ui.drawerKey);
  const th = laneThread(t);
  if (!th) return;
  const c = ui.threadData[th.id];
  const age = Date.now() - (c?.at || 0);
  if (age > (th.state === "running" || c?.data?.busy ? 2500 : 20000)) loadThread(t.key, th);
}, 1000);

/** The Thread tab: the messages, each tool step as one line, and what the agent does now. */
function threadTab(t) {
  const th = laneThread(t);
  if (!th) return "";
  const c = (ui.threadData[th.id] ||= {});
  // A new state on the board (it works, it asks, it stopped): read again now.
  if (c.seen !== th.state) {
    c.seen = th.state;
    if (!c.loading) setTimeout(() => loadThread(t.key, th));
  }
  // A step's Stop is here: the status card shows the run's state when the card has a run.
  const stop = th.state === "running" && th.kind === "step" ? `<button class="btn danger-outline xs" data-thread-stop>${ic("stop")}Stop</button>` : "";
  const head = `<div class="thr-bar"><span class="thr-who">${threadIcon(th)}<b>${esc(th.label)}</b>${th.where ? `<span>· ${esc(th.where)}</span>` : ""}</span><span class="spacer"></span>${stop}${
    th.link ? `<button class="btn ghost xs" data-url="${esc(th.link)}">${ic("external")}Open in T3 Code</button>` : ""
  }</div>`;
  const d = c.data;
  if (!d)
    return head + (c.error ? `<div class="empty-note">Could not read the thread: ${esc(c.error)}</div>` : `<div class="empty-note thr-loading">${spinner()}Reading the thread…</div>`);
  const parts = [];
  if (d.earlier) parts.push(`<p class="thr-earlier">Earlier steps are in T3 Code.</p>`);
  let tools = [];
  const flush = () => {
    if (tools.length) parts.push(`<div class="m-tools">${tools.join("")}</div>`);
    tools = [];
  };
  for (const it of d.items) {
    if (it.kind === "tool") {
      tools.push(
        `<div class="m-tool ${it.failed ? "failed" : ""}">${ic(it.icon || "zap")}<span class="v">${esc(it.verb)}</span>${it.text ? `<code title="${esc(it.text)}">${esc(it.text)}</code>` : ""}${
          it.failed ? `<span class="r">Failed</span>` : ""
        }</div>`
      );
      continue;
    }
    flush();
    const more = it.cut ? `<p class="m-cut">The message continues in T3 Code.</p>` : "";
    if (it.kind === "agent") parts.push(`<div class="m-agent md">${mdHtml(it.text)}${more}</div>`);
    else if (it.text.length > 400 || it.text.split("\n").length > 6)
      parts.push(
        `<details class="m-long" data-item="${esc(it.id)}" ${ui.threadOpen.has(it.id) ? "open" : ""}><summary>${ic("file")}<span>${esc(clip(it.text.split("\n").find((x) => x.trim()) || "", 100))}</span>${ic("chevronDown")}</summary><div class="md">${mdHtml(it.text)}${more}</div></details>`
      );
    else parts.push(`<div class="m-sent">${esc(it.text)}${more}</div>`);
  }
  flush();
  if (d.approval) parts.push(`<div class="m-live tone-wait">${ic("alert")}Waiting for approval in T3 Code</div>`);
  else if (d.busy) parts.push(`<div class="m-live">${spinner()}Working${d.started ? `<span class="t">${ago(d.started)}</span>` : ""}</div>`);
  if (!parts.length) parts.push(`<div class="empty-note">No messages yet.</div>`);
  return head + `<div class="thr">${parts.join("")}</div>`;
}
$("#drawer-body").addEventListener("click", (e) => {
  const b = e.target.closest("[data-thread-stop]");
  if (b && ui.drawerKey) stopAgent(ui.drawerKey, laneThread(ticket(ui.drawerKey)), b);
});
$("#drawer-body").addEventListener(
  "toggle",
  (e) => {
    const d = e.target.closest?.("details[data-item]");
    if (d) d.open ? ui.threadOpen.add(d.dataset.item) : ui.threadOpen.delete(d.dataset.item);
  },
  true
);

/** The options of an agent's question: lines like "A) …", "**B:** …". Two or more, from A. */
function answerOptions(q) {
  const out = [];
  for (const line of String(q || "").split("\n")) {
    const m = line.match(/^\s*(?:[-*]\s*)?(?:\*\*)?([A-F])\b(?:\s*\((?:recommended|default)\))?(?:\*\*)?\s*[).:\]\u2013\u2014-]\s*(?:\*\*)?\s*(\S.*)$/i);
    if (m && /[A-F]/.test(m[1]) && !out.some((o) => o.id === m[1])) out.push({ id: m[1], text: m[2].replace(/\*\*/g, "").trim() });
  }
  return out.length >= 2 && out[0].id === "A" ? out : [];
}

/** The lane steps and custom actions that ran for the ticket, newest first. */
function actionRunsHtml(t) {
  const list = (snap.actionRuns || []).filter((x) => x.key === t.key).slice(-8).reverse();
  if (!list.length) return "";
  const rows = list.map((x) => {
    const [cls, icon, label] = ACTION_STATE[x.state] || ACTION_STATE.failed;
    const why = [x.lane ? `Entered ${x.lane}` : "Run by hand", x.outcome ? `Outcome: ${x.outcome}` : ""].filter(Boolean).join(" · ");
    const long = x.detail.length > 420 || x.detail.split("\n").length > 6;
    const detail = x.detail
      ? `${
          x.kind === "shell" || x.kind === "webhook"
            ? `<div class="quote mono ${long ? "clamp" : ""}">${esc(x.detail)}</div>`
            : `<div class="quote md ${long ? "clamp" : ""}">${mdHtml(x.detail)}</div>`
        }${long ? `<button class="more-btn" data-more aria-expanded="false">Show more</button>` : ""}`
      : "";
    const link = x.link ? `<div><button class="btn ghost xs" data-url="${esc(x.link)}">${ic("thread")}Open the agent thread${ic("external")}</button></div>` : "";
    return `<div class="ev"><div class="ic ${cls}">${ic(icon, x.state === "running" ? "spin" : "")}</div><div class="ev-body"><div class="what"><span>${esc(x.name)}</span><span class="when">${clock(x.started)}</span></div>
      <div class="when">${esc(why)} · ${esc(label)}</div>${detail}${x.kind === "stage" && x.state !== "waits" ? resultHtml(x, new Set((x.effects || []).map((er) => fxOf(x, er)?.list).filter(Boolean))) + effectsHtml(t, x) : ""}${link}</div></div>`;
  });
  return `<div class="act-runs"><h4 class="sec-h">${ic("zap")}Stages and lane actions</h4><div class="tl">${rows.join("")}</div></div>`;
}

function agentTab(t, r) {
  const acts = actionRunsHtml(t);
  // The run is on another board: this board can not start a second one.
  const other = !r && runAny(t.key);
  if (other) {
    const b = boardById(other.board);
    return `<div class="empty-note other-board">${ic("kanban")}<div>An agent run for ${esc(t.key)} is on the <b>${esc(b?.name || "other")}</b> board: ${esc(runLine(other))}.
      <div><button type="button" class="btn outline xs" data-open-run="${esc(t.key)}" data-board="${esc(other.board)}">Open it there</button></div></div></div>${acts}`;
  }
  if (!r) {
    return `<div class="empty-note">The agent's steps show here after it starts.${
      t.column === lanes()[0]?.id && lane(agentLaneOf(curBoard())) ? ` You can also drag the card to ${esc(lane(agentLaneOf(curBoard())).name)}, or press S on the card.` : ""
    }</div>${acts}`;
  }
  const last = r.events.length - 1;
  // The state card shows the open question and the last error: no second copy here.
  const quiet = (e, i) => i === last && ((e.kind === "question" && r.phase === "needsInput") || (e.kind === "error" && r.phase === "failed"));
  const parts = [];
  for (let i = 0; i < r.events.length; ) {
    const e = r.events[i];
    if (e.kind === "jira") {
      // Jira steps in a row fold into one quiet line.
      let j = i;
      while (j < r.events.length && r.events[j].kind === "jira") j++;
      const run_ = r.events.slice(i, j);
      parts.push(
        run_.length > 1
          ? `<details class="ev-fold"><summary class="ev minor"><div class="ic">${ic("refresh")}</div><div><div class="what"><span>${run_.length} Jira updates</span><span class="when">${clock(run_[run_.length - 1].at)}</span></div></div></summary>${run_
              .map((x) => evHtml(x, false))
              .join("")}</details>`
          : evHtml(e, false)
      );
      i = j;
      continue;
    }
    // The state card lists the open findings: keep only the QA summary here.
    const listed = i === last && e.kind === "fail" && r.phase === "needsYou" && (r.findings || []).length;
    parts.push(evHtml(listed ? { ...e, items: [] } : e, quiet(e, i)));
    i++;
  }
  const live = isBusy(r)
    ? `<div class="ev"><div class="ic ${r.phase === "qa" ? "qa" : "run"}">${ic("loader", "spin")}</div><div><div class="what"><span>${esc(runLine(r))}</span><span class="when">${ago(r.phaseSince)}</span></div><div class="when">${esc(
        [r.projectTitle || "Finding the repository", r.implThread?.branch || r.branch].filter(Boolean).join(" · ")
      )}</div></div></div>`
    : "";
  return `<div class="tl">${parts.join("")}${live}</div>${acts}`;
}

function ticketTab(t, r) {
  const badges = (list) => list.map((l) => `<span class="badge">${esc(l)}</span>`).join(" ");
  const copyBtn = (text, what) => `<button class="btn ghost-muted xs icon-xs" data-copy="${esc(text)}" data-copy-what="${what}" aria-label="${what.replace(" copied", "")}: copy">${ic("copy")}</button>`;
  const branch = r ? r.implThread?.branch || r.branch : "";
  return `<dl class="kv">
      <dt>${t.local ? "Lane" : "Status"}</dt><dd>${esc(t.status)}</dd>
      ${isMrCard(t) ? "" : `<dt>Priority</dt><dd>${esc(t.priority || "—")}</dd>`}
      <dt>Project</dt><dd>${isMrCard(t) ? `${esc(t.projectName)} <span class="aside">· from a GitLab source</span>` : t.local ? 'Local task <span class="aside">· only in Prompt Factory</span>' : esc(t.projectName || t.projectKey)}</dd>
      ${(t.components || []).length ? `<dt>Components</dt><dd>${badges(t.components)}</dd>` : ""}
      ${t.labels.length ? `<dt>Labels</dt><dd>${badges(t.labels)}</dd>` : ""}
      ${isMrCard(t) ? `<dt>Author</dt><dd>${esc(t.reporter || "—")}</dd>` : t.local ? "" : `<dt>Reporter</dt><dd>${t.reporter ? esc(t.reporter) : '<span class="aside">None</span>'}</dd>`}
      ${t.created ? `<dt>Created</dt><dd><time datetime="${esc(t.created)}">${day(t.created)}</time> <span class="aside">· ${since(t.created)}</span></dd>` : ""}
      <dt>Updated</dt><dd><time datetime="${esc(t.updated)}">${day(t.updated)}</time></dd>
      ${
        r
          ? `<dt>Repository</dt><dd>${
              r.projectRoot
                ? `<span class="with-copy">${esc(r.projectTitle)}${copyBtn(r.projectRoot, "Path copied")}</span><span class="sub mono" title="${esc(r.projectRoot)}">${esc(r.projectRoot)}</span>`
                : "The agent is finding it"
            }</dd>${branch ? `<dt>Branch</dt><dd class="mono with-copy">${esc(branch)}${copyBtn(branch, "Branch copied")}</dd>` : ""}${
              r.mr ? `<dt>Merge request</dt><dd><a href="#" class="link" data-url="${esc(r.mr.webUrl)}">!${r.mr.iid}</a> · ${esc(mrLine(r.mr).replace(/^!\d+ · /, ""))}</dd>` : ""
            }`
          : ""
      }
    </dl>
    ${descHtml(t)}
    ${attachmentsHtml(ui.details[t.key])}`;
}

// ------------------------------------------------------------ Jira details: comments and attachments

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
  const qaNote = r && r.phase !== "passed" ? " QA did not pass on this ticket." : "";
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
  if (what === "delete-task") return deleteTask(key);
  if (what === "remove-added") {
    if (ui.drawerKey === key) closeDrawer();
    return act(() => invoke("remove_from_board", { board: ticket(key)?.board || curBoard().id, key }), { ok: `${key} removed from the board`, err: `Could not remove ${key}` });
  }
  if (what === "settle")
    return act(
      async () => {
        const res = await invoke("settle_threads", { key });
        toast(res.text);
        return res.snapshot;
      },
      { err: `Could not settle the agent threads of ${key}` }
    );
  if (what === "forget") {
    const yes = await confirmDialog({ title: `Forget the run of ${key}?`, text: "The T3 Code threads and the branch stay.", ok: "Forget run", danger: true });
    if (yes) act(() => invoke("forget_run", { key }), { err: `Could not forget the run of ${key}` });
    return;
  }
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

// ------------------------------------------------------------ modals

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
  } else if (ui.filterOpen) {
    ui.filterOpen = null;
    renderFilters();
  } else if (ui.dismiss) cancelDismiss(true);
  else if (ui.menuOpen) {
    ui.menuOpen = false;
    renderDrawer();
  } else if (ui.drawerKey) closeDrawer();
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

// ------------------------------------------------------------ dispatch dialog

/** `note`: a Jira comment { author, text } to add to the agent's instructions. */
/** `lane`: the lane the card was dropped on; the ticket moves there when the agent starts. */
async function openDispatch(key, { note = null, lane: dropLane = null } = {}) {
  const t = ticket(key);
  if (!t) return;
  // The lane where the agent works (a drop, else the board's agent lane), and the Jira status that the move sets.
  const startNote = () => {
    const to = lane(dropLane || agentLaneOf(curBoard()));
    if (!to || to.id === t.column) return "";
    const s = t.local ? "" : laneSetsText(to);
    return `The ${t.local ? "task" : "card"} moves to ${to.name}${s ? `, and Jira to ${s},` : ""} when the agent starts.`;
  };
  const hasQa = !!qaLaneOf(curBoard());
  let dirty = () => null;
  const modal = openModal(
    `
    ${modalHead(`Start an agent on ${esc(key)}`, esc(t.summary), 'id="d-close"')}
    <div class="mb" id="d-body"><div class="loading">${spinner()}Reading the ticket and T3 Code…</div></div>
    <div id="d-error" class="alert error mf-alert hidden" role="alert"></div>
    <div class="mf"><span class="note" id="d-note">${esc(startNote())}</span><span class="spacer"></span>
      <button class="btn ghost" id="d-cancel">Cancel</button><button class="btn primary" id="d-start" disabled>${ic("play")}Start agent</button></div>`,
    { guard: () => dirty() }
  );
  $("#d-cancel", modal).onclick = () => closeModal();
  $("#d-close", modal).onclick = () => closeModal();

  let draft, projects, harnesses;
  try {
    [draft, projects, harnesses] = await Promise.all([invoke("draft_dispatch", { key }), invoke("list_projects"), loadHarnesses()]);
  } catch (err) {
    $("#d-body", modal).innerHTML = errorHtml(err, "Could not prepare the agent");
    return;
  }
  if (!ui.modalOpen) return;
  if (note) {
    const quoted = note.text.split("\n").map((l) => `> ${l}`).join("\n");
    draft.prompt += `\n\n## Comment to act on\nFrom ${note.author} in Jira:\n${quoted}`;
  }
  const cfg = snap.config;
  const gitProjects = projects.filter((p) => p.isGit);
  // Default: the agent finds the repository. A project chosen last time stays chosen.
  const lastId = cfg.lastProjectId && gitProjects.find((p) => p.id === cfg.lastProjectId) ? cfg.lastProjectId : "";

  const verdict = readiness(key);
  const already =
    verdict?.verdict === "alreadyDone"
      ? `<div class="alert warning">${ic("checkCircle")}<div class="alert-body"><b>${esc(verdict.name)} says the code already does what the ticket asks</b>If it is true, the agent commits nothing.</div></div>`
      : "";
  const open = verdict?.verdict === "notReady" ? openQuestions(verdict) : [];
  const answered = verdict?.verdict === "notReady" ? verdict.missing.length - open.length : 0;
  const notReady = open.length
    ? `<div class="alert warning">${ic("help")}<div class="alert-body"><b>${esc(verdict.name)} says the ticket needs more information</b><ol class="d-missing">${open
        .map((m) => `<li>${esc(m)}</li>`)
        .join("")}</ol>The agent can start, but it may ask these questions or guess.${answered ? ` Your ${answered} answer${answered === 1 ? "" : "s"} go${answered === 1 ? "es" : ""} into the instructions.` : ""}</div></div>`
    : answered
      ? `<p class="help with-icon">${ic("checkCircle")}<span>Your answers to the questions of ${esc(verdict.name)} go into the instructions.</span></p>`
      : "";
  $("#d-body", modal).innerHTML = `
    ${already}${notReady}
    <div id="d-offline"></div>
    <div id="d-impl"></div>
    <div class="row2" id="d-repo-row">
      <div class="field"><label>Repository</label>
        <select class="input" id="d-project">
          <option value="">Agent finds it</option>
          <optgroup label="Or choose a T3 Code project">
          ${optionsHtml(gitProjects.map((p) => [p.id, `${esc(p.title)} — ${esc(p.root)}`]), lastId)}
          </optgroup>
        </select>
      </div>
      <div class="field" id="d-base-field"><label>Worktree from</label><select class="input mono" id="d-base"><option>…</option></select></div>
    </div>
    <p class="help" id="d-repo-hint"></p>
    <div class="qa-row${hasQa ? "" : " hidden"}"><label class="check"><input type="checkbox" id="d-qa" ${hasQa && hasStep(lanes().find((l) => l.id === laneTarget(curBoard(), curBoard().automation?.afterAgent, agentLaneOf(curBoard()))), "startQa") ? "checked" : ""}><span>Then QA with <b id="d-qa-label"></b></span></label>
      <button type="button" class="btn ghost-muted xs" id="d-qa-change" aria-expanded="false" aria-controls="d-qa-picker">Change</button></div>
    <div id="d-qa-picker" class="qa-picker hidden"></div>
    <div class="qa-row"><label class="check"><input type="checkbox" id="d-mr" ${cfg.lastMrEarly ? "checked" : ""}><span>${hasQa ? "Open a draft merge request before QA" : "Open a merge request when the agent finishes"}</span></label></div>
    ${hasQa ? `<p class="help mr-help">On: a draft opens when the agent finishes, and becomes ready when QA passes.</p>` : ""}
    ${note ? `<p class="help with-icon">${ic("message")}<span>The instructions include the comment from ${esc(note.author)}.</span></p>` : ""}
    <details class="more" id="d-more" ${ui.moreOpen ? "open" : ""}><summary>${ic("chevronDown", "chev")}Instructions and branch</summary>
      <div class="stack">
        <div class="field"><label>New branch</label><input class="input mono" id="d-branch" value="${esc(draft.branch)}" spellcheck="false"></div>
        <div class="field"><label>Instructions for the agent <span class="hint">For this ticket only</span></label>
          <textarea class="input" id="d-prompt" rows="6" spellcheck="false">${esc(draft.prompt)}</textarea></div>
      </div>
    </details>`;

  const promptBox = $("#d-prompt", modal);
  const branchBox = $("#d-branch", modal);
  dirty = () => (promptBox.value !== draft.prompt || branchBox.value !== draft.branch ? "Discard your changes to the instructions?" : null);
  $("#d-more", modal).addEventListener("toggle", (e) => {
    ui.moreOpen = e.target.open;
    if (e.target.open) grow();
  });

  const impl = harnessPicker($("#d-impl", modal), harnesses, cfg.agents.implement, { other: true, seg: true });
  const qa = harnessPicker($("#d-qa-picker", modal), harnesses, cfg.agents.qa, { other: true });
  const qaLabel = () => ($("#d-qa-label", modal).textContent = harnessLabel(qa.value()) || "the machine's default harness");
  qaLabel();
  modal.addEventListener("change", (e) => e.target.closest("#d-qa-picker") && qaLabel());
  modal.addEventListener("input", (e) => e.target.closest("#d-qa-picker") && qaLabel());
  $("#d-qa-change", modal).onclick = (e) => {
    e.preventDefault();
    const open = $("#d-qa-picker", modal).classList.toggle("hidden") === false;
    e.currentTarget.setAttribute("aria-expanded", String(open));
    e.currentTarget.textContent = open ? "Done" : "Change";
  };

  // The instructions grow with their text instead of showing a resize grip.
  const grow = () => {
    promptBox.style.height = "auto";
    promptBox.style.height = `${Math.min(220, Math.max(120, promptBox.scrollHeight + 2))}px`;
  };
  promptBox.addEventListener("input", grow);
  grow();

  // Start works only when T3 Code runs.
  const startBtn = $("#d-start", modal);
  function syncStart() {
    const block = snap.t3Online ? "" : "T3 Code is not running. Open T3 Code, then start the agent.";
    $("#d-offline", modal).innerHTML = block ? `<div class="alert warning">${ic("alert")}<div class="alert-body">${esc(block)}</div></div>` : "";
    startBtn.disabled = !!block || startBtn.dataset.busy === "1";
    $("#d-note", modal).textContent = startNote();
  }

  const sel = $("#d-project", modal);
  const base = $("#d-base", modal);
  async function onRepoChange() {
    const auto = !sel.value;
    $("#d-base-field", modal).classList.toggle("hidden", auto);
    $("#d-repo-hint", modal).textContent = auto
      ? "The agent picks it from your T3 Code projects, or asks you."
      : "T3 Code makes a new worktree from the branch you choose.";
    if (auto) return;
    const root = gitProjects.find((p) => p.id === sel.value)?.root;
    try {
      const b = await invoke("list_branches", { root });
      const preferred = cfg.lastBaseBranch?.[sel.value];
      const pick = b.branches.includes(preferred) ? preferred : b.default;
      base.innerHTML = optionsHtml(b.branches.map((x) => [x, esc(x)]), pick);
    } catch (err) {
      base.innerHTML = `<option value="main">main</option>`;
      toast("Could not read the branches", err, "error");
    }
  }
  sel.addEventListener("change", onRepoChange);
  syncStart();
  await onRepoChange();

  async function start() {
    if (startBtn.disabled) return;
    const errBox = $("#d-error", modal);
    errBox.classList.add("hidden");
    const req = {
      key,
      projectId: sel.value || null,
      baseBranch: sel.value ? base.value : "",
      branch: branchBox.value.trim(),
      implement: impl.value(),
      qa: qa.value(),
      qaEnabled: $("#d-qa", modal).checked,
      mrEarly: $("#d-mr", modal).checked,
      prompt: promptBox.value,
      lane: dropLane,
      board: curBoard().id,
    };
    startBtn.dataset.busy = "1";
    startBtn.disabled = true;
    startBtn.innerHTML = `${spinner()}Starting…`;
    try {
      const s = await invoke("dispatch", { req });
      closeModal(true);
      applySnapshot(s);
      ui.drawerKey = key;
      ui.drawerReturn = key;
      ui.drawerTab = "agent";
      render();
      toast(`${key}: Implementing`, harnessLabel(req.implement));
    } catch (err) {
      // The error shows above the footer, where the user looks after a click on Start.
      showError(errBox, err, "Could not start the agent");
      delete startBtn.dataset.busy;
      startBtn.innerHTML = `${ic("play")}Start agent`;
      syncStart();
    }
  }
  startBtn.onclick = start;
  modal.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !["TEXTAREA", "BUTTON", "SUMMARY"].includes(e.target.tagName) && !startBtn.disabled) {
      e.preventDefault();
      start();
    }
  });
  // Drop, read the short block, press Enter: the start button has the focus.
  startBtn.focus();
}

// ------------------------------------------------------------ new board

/** "Merge requests that wait for your review", for a GitLab source. */
function sourceLine(s) {
  const where = (s.projects || []).length ? ` in ${s.projects.join(", ")}` : "";
  const who = { reviewer: "that wait for your review", assignee: "assigned to you", author: "that you made", anyone: "" }[s.who] ?? "";
  return s.who === "anyone" ? `All open merge requests${where || " (add a project)"}` : `Merge requests ${who}${where}`;
}

/** What a board file or template gives: its sources, lanes, stages and effects, and the notes. */
function boardPreviewHtml(imp) {
  const b = imp.board;
  const stageName = (a) => b.stages.find((s) => `stage:${s.id}` === a)?.name;
  const srcs = (b.sources || []).map((s) => `GitLab: ${esc(sourceLine(s))}`);
  const lanes = b.lanes
    .map((l) => {
      const steps = l.actions.map((s) => stageName(s.action)).filter(Boolean);
      return `<span class="nb-lane">${esc(l.name)}${steps.length ? `<small>${ic("bot")}${esc(steps.join(", "))}</small>` : ""}</span>`;
    })
    .join(`<span class="nb-arrow" aria-hidden="true">${ic("chevronRight")}</span>`);
  const stages = b.stages.map(
    (st) => `<li><b>${esc(st.name)}</b> <span class="muted">· ${esc(WORKSPACES[st.workspace]?.short || "")}</span><br><span class="muted">${esc(outcomesLine(st, b))}</span></li>`
  );
  const effects = b.stages.flatMap((st) =>
    (st.effects || []).map((e) => {
      const what = e.kind === "jiraIssues" ? `creates a Jira ${e.issueType || "Bug"} from each item of ${e.list}` : `posts the ${e.list} as merge request comments`;
      return `<li><b>${esc(st.name)}</b> ${esc(what)}${e.when ? ` after the outcome ${esc(e.when)}` : ""}. ${e.ask ? "It asks you first." : "<b>It sends without asking.</b>"}</li>`;
    })
  );
  const actions = (imp.actions || []).map((a) => `<li><b>${esc(a.name)}</b> · ${esc(KINDS[a.kind]?.name || a.kind)}</li>`);
  const row = (k, v) => `<div class="nb-row"><span class="nb-k">${k}</span><div>${v}</div></div>`;
  const warns = imp.notes.filter((n) => n.warn);
  const infos = imp.notes.filter((n) => !n.warn);
  return `<div class="nb-prev">
      ${row("Sources", srcs.length ? srcs.join("<br>") : `<span class="muted">None. Add one in Settings → Board → Sources, or make local tasks.</span>`)}
      ${row("Lanes", `<div class="nb-lanes">${lanes}</div>`)}
      ${row("Stages", stages.length ? `<ul>${stages.join("")}</ul>` : `<span class="muted">None</span>`)}
      ${effects.length ? row("Effects", `<ul>${effects.join("")}</ul>`) : ""}
      ${actions.length ? row("Actions", `<ul>${actions.join("")}</ul>`) : ""}
    </div>
    ${warns.map((n) => `<div class="alert warning">${ic("alert")}<div class="alert-body">${esc(n.text)}${n.code ? `<pre class="nb-code">${esc(n.code)}</pre>` : ""}</div></div>`).join("")}
    ${infos.length ? `<ul class="nb-notes">${infos.map((n) => `<li>${esc(n.text)}${n.code ? `<pre class="nb-code">${esc(n.code)}</pre>` : ""}</li>`).join("")}</ul>` : ""}`;
}

/**
 * The New board dialog. A board starts empty, as the Development board, from
 * a template (merge request review, exploratory testing), as a copy of a
 * board, or from a board file. Settings changes it later.
 */
function openNewBoard() {
  const list = boards();
  const st = { from: "dev", copy: curBoard().id, imp: null, file: "", seq: 0, busy: false };
  const TPL = {
    dev: { icon: "kanban", name: "Development", text: "Your Jira tickets → implementation agent → QA → merge request." },
    mrReview: { icon: "gitMerge", name: "Merge request review", text: "Merge requests that wait for your review → an agent reviews → you post the findings." },
    exploratory: { icon: "compass", name: "Exploratory testing", text: "Tickets or test charters → a test plan → an agent tests in the browser → you file the bugs." },
    empty: { icon: "plus", name: "Empty board", text: "The four lanes, and nothing runs. No source: add one, or make local tasks." },
    copy: { icon: "copy", name: "Copy a board", text: "The same sources, lanes, stages and Autopilot as one of your boards." },
    file: { icon: "upload", name: "From a file", text: "A board that someone exported from Prompt Factory." },
  };
  const modal = openModal(
    `${modalHead("New board", "Start from one of these. You can change it later.")}
    <div class="mb nb">
      <div class="field"><label for="nb-name">Name</label><input class="input" id="nb-name" maxlength="60" placeholder="Development" style="max-width:360px"></div>
      <div class="field"><label>Start from</label><div class="nb-tpl" role="radiogroup" aria-label="Start from">${Object.entries(TPL)
        .map(([k, t]) => `<button type="button" role="radio" data-from="${k}" class="${k === "empty" || k === "file" ? "dash" : ""}"><b>${ic(t.icon)}${t.name}</b><span>${t.text}</span></button>`)
        .join("")}</div></div>
      <div class="field nb-copy hidden"><label for="nb-copy">Board to copy</label><select class="input" id="nb-copy" style="max-width:360px">${optionsHtml(
        list.map((b) => [b.id, esc(b.name)]),
        st.copy
      )}</select></div>
      <div class="field nb-file hidden"><label>Board file</label>
        <div class="nb-pick"><button type="button" class="btn outline sm" id="nb-pick">${ic("folder")}Choose a file…</button><span class="help" id="nb-fname">A <code>.pfboard.json</code> file.</span>
          <input type="file" id="nb-input" accept=".json,application/json" hidden></div>
        <details class="nb-paste"><summary>Paste the text of the file</summary><textarea class="input mono" id="nb-text" rows="5" spellcheck="false" placeholder='{"promptFactory": "board", …}'></textarea></details></div>
      <div id="nb-prev" class="nb-prev-wrap" aria-live="polite"></div>
      <div id="nb-err" class="alert error hidden" role="alert"></div>
    </div>
    <div class="mf"><span class="spacer"></span><button class="btn ghost" data-close>Cancel</button><button class="btn primary" id="nb-ok">${ic("plus")}Make the board</button></div>`,
    {
      wide: true,
      guard: () => ($("#nb-name").value.trim() || st.file ? "Discard the new board?" : null),
    }
  );
  const prev = $("#nb-prev", modal);
  const errBox = $("#nb-err", modal);
  const okBtn = $("#nb-ok", modal);
  const showErr = (title, err) => showError(errBox, err, title);
  const fallbackName = () =>
    ({ empty: "New board", copy: `${boardById($("#nb-copy", modal).value)?.name || "Board"} copy` })[st.from] || st.imp?.board.name || TPL[st.from]?.name || "Board";
  /** Reads the template or the file, and shows what it gives. */
  const load = async () => {
    const n = ++st.seq;
    st.imp = null;
    errBox.classList.add("hidden");
    prev.innerHTML = "";
    const tpl = st.from === "mrReview" || st.from === "exploratory";
    if (!tpl && !(st.from === "file" && st.file.trim())) return syncOk();
    prev.innerHTML = `<div class="loading">${spinner()}Reading…</div>`;
    try {
      const imp = tpl ? await invoke("board_template", { id: st.from }) : await invoke("board_import", { text: st.file });
      if (n !== st.seq) return;
      st.imp = imp;
      prev.innerHTML = boardPreviewHtml(imp);
    } catch (err) {
      if (n !== st.seq) return;
      prev.innerHTML = "";
      showErr(st.from === "file" ? "Could not read the board file" : "Could not read the template", err);
    }
    syncOk();
  };
  const syncOk = () => {
    // One operation at a time: a save keeps its button state.
    if (st.busy) return;
    okBtn.innerHTML = `${ic("plus")}Make the board`;
    okBtn.disabled = (st.from === "file" || st.from === "mrReview" || st.from === "exploratory") && !st.imp;
    $("#nb-name", modal).placeholder = fallbackName();
  };
  const sync = () => {
    modal.querySelectorAll("[data-from]").forEach((b) => {
      b.classList.toggle("on", b.dataset.from === st.from);
      b.setAttribute("aria-checked", String(b.dataset.from === st.from));
    });
    $(".nb-copy", modal).classList.toggle("hidden", st.from !== "copy");
    $(".nb-file", modal).classList.toggle("hidden", st.from !== "file");
    load();
  };
  const setFile = (text, name) => {
    st.file = text;
    $("#nb-fname", modal).textContent = name || "Pasted text";
    load();
  };
  sync();
  $("#nb-name", modal).focus();
  $("#nb-copy", modal).addEventListener("change", syncOk);
  $("#nb-input", modal).addEventListener("change", async (e) => {
    const f = e.target.files?.[0];
    e.target.value = "";
    if (!f) return;
    if (f.size > 1024 * 1024) return showErr("Could not read the board file", "The file is too large for a board file.");
    setFile(await f.text(), f.name);
  });
  let pasteTimer;
  $("#nb-text", modal).addEventListener("input", (e) => {
    clearTimeout(pasteTimer);
    pasteTimer = setTimeout(() => setFile(e.target.value, ""), 300);
  });
  modal.addEventListener("click", async (e) => {
    if (e.target.closest("[data-close]")) return closeModal();
    if (st.busy && e.target.closest("[data-from], #nb-ok")) return;
    const f = e.target.closest("[data-from]");
    if (f) {
      st.from = f.dataset.from;
      return sync();
    }
    if (e.target.closest("#nb-pick")) {
      if (WEB) return $("#nb-input", modal).click();
      try {
        const text = await invoke("board_file_pick");
        if (text != null) setFile(text, "The chosen file");
      } catch (err) {
        showErr("Could not read the board file", err);
      }
      return;
    }
    if (!e.target.closest("#nb-ok") || okBtn.disabled) return;
    const name = $("#nb-name", modal).value.trim() || fallbackName();
    // id "": Prompt Factory makes one from the name. Missing fields take the Development defaults.
    let board;
    let actions = [];
    if (st.imp) {
      board = { ...structuredClone(st.imp.board), name };
      actions = structuredClone(st.imp.actions || []);
    } else if (st.from === "copy") {
      board = { ...structuredClone(boardById($("#nb-copy", modal).value) || curBoard()), id: "", name };
      // As with an import, a copy runs nothing by itself: Autopilot starts
      // off, and new cards from its sources run no steps.
      delete board.autopilot;
      board.sources = (board.sources || []).map((s) => ({ ...s, runSteps: false }));
    }
    else if (st.from === "dev") board = { id: "", name, icon: "kanban" };
    else
      board = {
        id: "",
        name,
        icon: "box",
        lanes: DEFAULT_LANES.map((l) => ({ ...structuredClone(l), actions: [] })),
        automation: { afterAgent: TO_NEXT, afterPass: TO_NEXT, afterFail: TO_AGENT, maxRounds: 2, reviewFindings: true },
      };
    const before = new Set(list.map((b) => b.id));
    st.busy = true;
    okBtn.disabled = true;
    okBtn.innerHTML = `${spinner()}Making…`;
    try {
      const config = structuredClone(snap.config);
      config.boards.push(board);
      config.actions = [...(config.actions || []), ...actions];
      applySnapshot(await invoke("save_settings", { config }));
      const made = boards().find((b) => !before.has(b.id));
      closeModal(true);
      if (made) {
        setBoard(made.id);
        if (ui.view === "stats") closeStats();
        else render();
        toast(`${made.name} is ready`, (made.sources || []).length ? "Its cards load now." : snap.connected ? "Add tickets with Add from Jira, or make local tasks." : "Make local tasks, or connect Jira.", "good");
      }
    } catch (err) {
      st.busy = false;
      showErr("Could not make the board", err);
      syncOk();
    }
  });
  $("#nb-name", modal).addEventListener("keydown", (e) => {
    if (e.key === "Enter") okBtn.click();
  });
}

// ------------------------------------------------------------ settings

/**
 * Settings: a page that covers the window (#settings-root), with its own address
 * (#settings/<part>). Without `tab` (the Settings button), a phone shows the
 * list of pages first. `lane`: on the Lanes page, the lane to show. `addLane`:
 * add a new lane there.
 */
async function openSettings(tab, { lane: focusLane = null, addLane = false, action: focusAction = null, stage: focusStage = null } = {}) {
  const atMenu = tab === undefined;
  tab ||= "jira";
  if (ui.settingsOpen && !(await closeSettings())) return;
  const harnesses = await loadHarnesses().catch(() => []);
  const cfg = structuredClone(snap.config);
  // The board that the "This board" pages change. It starts as the open board.
  let bd = cfg.boards.find((b) => b.id === curBoard().id) || cfg.boards[0];
  const boardOpts = () => optionsHtml(cfg.boards.map((b) => [b.id, esc(b.name || "Board")]), bd.id);
  let pickers = {};
  // The agent roles on Settings → Agents, and the box of each picker.
  const ROLE_BOX = { implement: "#s-impl", qa: "#s-qa", reviewer: "#s-reviewer" };
  const collect = () => {
    for (const role in ROLE_BOX) if (pickers[role]) cfg.agents[role] = pickers[role].value();
    for (const [id, p] of Object.entries(pickers.actions || {})) {
      const a = cfg.actions.find((x) => x.id === id);
      if (a) a.harness = kept(a.harness, p);
    }
    if (pickers.stage && pickers.stageOf) pickers.stageOf.harness = kept(pickers.stageOf.harness, pickers.stage);
  };
  // An empty harness means "the implementation agent's". The picker shows those
  // values; the harness stays empty until the user changes the picker.
  const pick = (container, h) => {
    const p = harnessPicker(container, harnesses, h?.provider ? h : cfg.agents.implement);
    p.start = JSON.stringify(p.value());
    return p;
  };
  const kept = (h, p) => (h?.provider || JSON.stringify(p.value()) !== p.start ? p.value() : h);
  // Secret header values typed on the Actions page. They go to the keyring on Save.
  const secrets = {};
  // Webhook tests on the Actions page, by action id: the chosen ticket and the last result.
  const whKey = {};
  const whOut = {};
  /** The test row of a webhook: a ticket, Preview (sends nothing) and Send a test. */
  const whTestHtml = (a) => {
    const list = [...new Map((snap.tickets || []).map((t) => [t.key, t])).values()];
    if (!list.length) return `<div class="wh-test"><p class="help">Add a ticket to a board to test the webhook.</p></div>`;
    if (!list.some((t) => t.key === whKey[a.id])) whKey[a.id] = (list.find((t) => t.key === ui.drawerKey) || list.find((t) => snap.runs?.[t.key]) || list[0]).key;
    return `<div class="wh-test">
        <div class="wh-test-h"><label for="wh-key-${esc(a.id)}">Test with</label>
          <select class="input" id="wh-key-${esc(a.id)}" data-wh-key>${optionsHtml(list.map((t) => [t.key, `${esc(t.key)} · ${esc(clip(t.summary, 60))}`]), whKey[a.id])}</select>
          <button type="button" class="btn ghost sm" data-wh="preview">${ic("eye")}Preview</button>
          <button type="button" class="btn sm" data-wh="send">${ic("send")}Send a test</button></div>
        <p class="help">Preview sends nothing. Send a test adds the header <code>X-Prompt-Factory-Test: true</code>.</p>
        <div class="wh-out" data-wh-out aria-live="polite">${whOut[a.id] || ""}</div>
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
  // The 8 pages of the sidebar. A page with more parts shows them as tabs at its top.
  const PAGES = [
    { id: "boardinfo", label: "Board", icon: "kanban", board: true, parts: [["boardinfo", "General"], ["sources", "Sources"], ["export", "Export"]] },
    { id: "board", label: "Lanes", icon: "columns", board: true, parts: [["board", "Lanes"]] },
    { id: "stages", label: "Stages", icon: "bot", board: true, parts: [["stages", "Stages"]] },
    { id: "autopilot", label: "Autopilot", icon: "pilot", board: true, parts: [["autopilot", "Autopilot"]] },
    { id: "connections", label: "Connections", icon: "link", parts: [["setup", "Setup"], ["jira", "Jira"], ["gitlab", "GitLab"], ["git", "Git"]] },
    { id: "agents", label: "Agents", icon: "bot", parts: [["agents", "Agents"], ["prompts", "Prompts"]] },
    { id: "actions", label: "Actions", icon: "zap", parts: [["actions", "Actions"]] },
    {
      id: "app",
      label: "App",
      icon: "monitor",
      parts: [["appearance", "Appearance"], ...(WEB ? [] : [["web", "Web access"]]), ["about", "About"], ...(DEBUG?.on ? [["debug", "Debug"]] : [])],
    },
  ];
  const pageOf = (part) => PAGES.find((p) => p.parts.some(([id]) => id === part)) || PAGES[0];
  const sideBtn = (p) => `<button type="button" data-tab="${p.id}">${ic(p.icon)}<span>${p.label}</span>${ic("chevronRight", "sp-go")}</button>`;
  const backTo = ui.view === "stats" ? "Stats" : curBoard().name || "the board";
  ui.settingsReturn = document.activeElement;
  ui.settingsOpen = true;
  const root = $("#settings-root");
  root.innerHTML = `<div class="settings-page ${atMenu ? "at-menu" : ""}" role="region" aria-label="Settings">
      <nav class="side" id="s-side" aria-label="Settings pages">
        <button type="button" class="sp-back" id="s-close">${ic("chevronLeft")}<span>Back to <b>${esc(backTo)}</b></span></button>
        <div class="side-h">This board</div>
        <select class="input side-board" id="s-board" aria-label="The board these pages change">${boardOpts()}</select>
        ${PAGES.filter((p) => p.board).map(sideBtn).join("")}
        <div class="side-h">All boards</div>
        ${PAGES.filter((p) => !p.board).map(sideBtn).join("")}
      </nav>
      <div class="sp-main">
        <div class="sp-top"><button type="button" class="btn ghost-muted sm sp-menu" id="s-menu" aria-label="Back to the list of settings pages">${ic("chevronLeft")}Settings</button><div class="sp-crumb" id="s-crumb"></div></div>
        <div class="sp-head"><h1 id="s-title" tabindex="-1"></h1><p class="sp-instant hidden" id="s-instant">Changes on this page apply at once.</p>
          <div class="tabs s-parts hidden" id="s-parts" role="tablist" aria-label="Parts of this page"></div></div>
        <div class="smain" id="s-main"></div>
        <div class="sp-bar hidden" id="s-bar">
          <div id="s-err" class="alert error hidden" role="alert"></div>
          <div class="sp-bar-row" role="status"><span class="sp-dot" aria-hidden="true"></span><span id="s-count"></span><span class="note" id="s-note"></span><span class="spacer"></span><button type="button" class="btn ghost" id="s-cancel">Discard</button><button type="button" class="btn primary" id="s-save">Save</button></div>
        </div>
      </div>
    </div>`;
  const spage = root.firstElementChild;
  // The views under the page take no focus and no clicks.
  for (const v of document.querySelectorAll(".center-view, .shell")) v.setAttribute("inert", "");
  // Each time a part changes: link the labels to their fields, and hide a first
  // heading that says the title or the tab again (it stays for screen readers).
  new MutationObserver(() => {
    linkLabels(spage);
    const page = pageOf(tab);
    const names = [page.label, ...page.parts.filter(([id]) => id === tab).map(([, l]) => l)].map((x) => x.toLowerCase());
    const first = $("#s-main", spage)?.querySelector(":scope > h3:first-child, :scope > :first-child > h3:first-child");
    for (const h of spage.querySelectorAll("h3.sp-dup")) if (h !== first) h.classList.remove("sp-dup");
    first?.classList.toggle("sp-dup", names.includes(first.textContent.trim().toLowerCase()));
  }).observe(spage, { childList: true, subtree: true });

  // The parts of the config that this page saves. The connections, web access
  // and the board filters have their own commands (save_settings keeps them).
  const OWN = new Set(["jira", "gitlab", "web"]);
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  /** The number of changed settings: each top-level part, each part of a board, each secret. */
  const changeCount = () => {
    const was = snap.config;
    let n = Object.keys(secrets).length;
    for (const k of new Set([...Object.keys(was), ...Object.keys(cfg)])) if (k !== "boards" && !OWN.has(k) && !same(was[k], cfg[k])) n++;
    for (const id of new Set([...was.boards, ...cfg.boards].map((b) => b.id))) {
      const a = was.boards.find((b) => b.id === id);
      const b = cfg.boards.find((x) => x.id === id);
      if (!a || !b) n++;
      else for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) if (k !== "filter" && !same(a[k], b[k])) n++;
    }
    return n;
  };
  // Only after the user changed a field: the pickers fill in defaults themselves.
  const dirty = () => {
    collect();
    return touched && changeCount() > 0;
  };
  const bar = $("#s-bar", spage);
  const refreshBar = () => {
    if (!ui.settingsOpen || !spage.isConnected) return;
    const n = dirty() ? changeCount() : 0;
    bar.classList.toggle("hidden", !n);
    spage.classList.toggle("has-bar", !!n);
    $("#s-count", spage).textContent = n === 1 ? "1 change not saved" : `${n} changes not saved`;
    if (!n) $("#s-note", spage).textContent = "";
  };
  ui.settingsTick = refreshBar;
  /** Puts the page back to `conf` (after Save, or Discard) and draws the part again. */
  const resetTo = (conf) => {
    const id = bd.id;
    for (const k of Object.keys(cfg)) delete cfg[k];
    Object.assign(cfg, structuredClone(conf));
    bd = cfg.boards.find((b) => b.id === id) || cfg.boards[0];
    for (const k of Object.keys(secrets)) delete secrets[k];
    touched = false;
    pickers = {};
    if (ui.appearanceDraft) {
      ui.appearanceDraft = null;
      applyAppearance();
    }
    $("#s-board", spage).innerHTML = boardOpts();
    $("#s-err", spage).classList.add("hidden");
    const y = main.scrollTop;
    show(tab).then(() => (main.scrollTop = y));
    refreshBar();
  };
  const save = async () => {
    collect();
    applySnapshot(await invoke("save_settings", { config: cfg }));
    for (const [id, value] of Object.entries(secrets)) {
      if (cfg.actions.some((a) => a.id === id)) await invoke("set_action_secret", { id, value });
    }
    resetTo(snap.config);
    toast("Settings saved");
  };
  /** Before Settings closes: Save, Discard, or Stay. True when it can close. */
  ui.settingsLeave = async () => {
    if (!dirty()) return true;
    const n = changeCount();
    const answer = await confirmDialog({
      title: "Save your changes?",
      text: `${n === 1 ? "1 change is" : `${n} changes are`} not saved.`,
      ok: "Save",
      alt: "Discard",
      no: "Stay",
    });
    if (answer === "alt") return true;
    if (answer !== true) return false;
    try {
      await save();
      return true;
    } catch (err) {
      $("#s-err", spage).textContent = `Could not save the settings: ${err}`;
      $("#s-err", spage).classList.remove("hidden");
      return false;
    }
  };
  $("#s-close", spage).onclick = () => closeSettings();
  $("#s-cancel", spage).onclick = () => resetTo(snap.config);
  $("#s-menu", spage).onclick = () => {
    spage.classList.add("at-menu");
    $("#s-side button.on", spage)?.focus();
  };

  let statuses = null;
  // The Jira statuses of each board's projects (Settings → Lanes).
  const statusesOf = {};
  let touched = false;
  const main = $("#s-main", spage);
  for (const ev of ["input", "change"]) main.addEventListener(ev, () => (touched = true));
  /** Waits for what a page needs. On an error the page shows it, and the result is null. */
  const load = async (promise) => {
    try {
      return await promise;
    } catch (err) {
      main.innerHTML = errorHtml(err);
      return null;
    }
  };
  /** Types `text` into the text area at the cursor, as the user would. */
  const typeAt = (area, text) => {
    area.focus();
    area.setRangeText(text, area.selectionStart, area.selectionEnd, "end");
    area.dispatchEvent(new Event("input", { bubbles: true }));
  };
  /** Types the item that the user chose in the menu `sel` into `area`. Then the menu shows its first item again. */
  const typePick = (sel, area) => {
    const v = sel.value;
    sel.value = "";
    if (v && area) typeAt(area, v);
  };

  /**
   * Settings → Agents → Prompts: the templates for the implementation and QA agents.
   * An empty value in the config means the default. The fixed workflow rules
   * are not editable; the preview shows them after the template.
   */
  async function showPrompts() {
    const defs = (ui.promptDefaults ||= await load(invoke("prompt_defaults")));
    if (!defs || tab !== "prompts") return;
    cfg.prompts ||= { implement: "", qa: "" };
    const keys = [...new Set(snap.tickets.map((t) => t.key))];
    const first = ui.drawerKey && keys.includes(ui.drawerKey) ? ui.drawerKey : keys[0];
    const section = (kind, title, text) => {
      const vars = defs.placeholders
        .filter((v) => kind === "qa" || !v.qaOnly)
        .map((v) => `<button type="button" class="var-chip" data-var="${v.name}" title="${esc(v.help)}">{{${v.name}}}</button>`)
        .join("");
      return `<div class="tpl" data-kind="${kind}">
        <div class="tpl-h"><h3>${title}</h3><span class="badge tpl-changed hidden">Changed</span><span class="spacer"></span>
          <button type="button" class="btn ghost-muted xs" data-tpl-reset>${ic("rotate")}Reset to default</button></div>
        <p class="d">${text}</p>
        <div class="tpl-vars" role="group" aria-label="Insert a placeholder"><span class="tpl-vars-l">Insert</span>${vars}</div>
        <textarea class="input mono tpl-text" rows="13" spellcheck="false" aria-label="${title} template"></textarea>
        <div class="tpl-warn hidden" role="status"></div>
        <div class="tpl-foot"><span class="help">Prompt Factory adds the ${kind === "qa" ? "report rules" : "branch, commit and report rules"} after the template.</span><span class="spacer"></span>
          <button type="button" class="btn outline xs" data-tpl-preview ${first ? "" : 'disabled title="No tickets to preview with"'}>${ic("eye")}Preview</button></div>
        <div class="tpl-preview hidden" aria-live="polite"></div>
      </div>`;
    };
    main.innerHTML = `
      <div><h3>Prompt templates</h3><p class="d">What the agents get. Placeholders such as <code>{{ticket}}</code> take the ticket's data.</p>
        <div class="field inline"><label for="s-tpl-key">Preview with</label><select class="input" id="s-tpl-key" ${first ? "" : "disabled"}>${
          keys.map((k) => `<option ${k === first ? "selected" : ""}>${esc(k)}</option>`).join("") || "<option>No tickets</option>"
        }</select></div></div>
      ${section("implement", "Implementation agent", "Its first message. You can change it for one ticket in the start dialog.")}
      ${section("qa", "QA agent", "Its message. The preview uses example values.")}`;

    const timers = {};
    const warnings = (kind, text) => {
      if (!text.trim()) return ["Empty: Prompt Factory uses the default."];
      const used = [...text.matchAll(/\{\{\s*([^{}]*?)\s*\}\}/g)].map((m) => m[1]);
      const known = new Set(defs.placeholders.filter((v) => kind === "qa" || !v.qaOnly).map((v) => v.name));
      const unknown = [...new Set(used.filter((n) => !known.has(n)))];
      const out = [];
      if (unknown.length) out.push(`Unknown: ${unknown.map((n) => `{{${n}}}`).join(", ")}. Prompt Factory leaves ${unknown.length === 1 ? "it" : "them"} as text.`);
      if (!used.includes("ticket") && !used.includes("description")) out.push("No {{ticket}} or {{description}}: Prompt Factory adds the ticket at the end.");
      if (kind === "qa" && !used.includes("implementation")) out.push("No {{implementation}}: Prompt Factory adds where the change is at the end.");
      if (kind === "qa" && !used.includes("previous_findings")) out.push("No {{previous_findings}}: from round 2, Prompt Factory adds the last findings at the end.");
      return out;
    };
    const preview = async (sec) => {
      const kind = sec.dataset.kind;
      const box = $(".tpl-preview", sec);
      const key = $("#s-tpl-key", main).value;
      box.classList.remove("hidden");
      if (!box.innerHTML) box.innerHTML = `<div class="loading sm">${spinner()}Reading ${esc(key)} from Jira…</div>`;
      try {
        const p = await invoke("preview_prompt", { kind, template: cfg.prompts[kind], key });
        if (!box.isConnected) return;
        box.innerHTML = `<div class="pv-label">${ic("eye")}The message for ${esc(key)}</div><pre class="pv-body">${esc(p.body)}</pre>
          <div class="pv-label">${ic("info")}Added after it. The workflow needs it, so you cannot change it.</div><pre class="pv-fixed">${esc(p.fixed)}</pre>`;
      } catch (err) {
        if (box.isConnected) box.innerHTML = errorHtml(err, "No preview");
      }
    };
    const sync = (sec) => {
      const kind = sec.dataset.kind;
      const text = $(".tpl-text", sec).value;
      cfg.prompts[kind] = text.trim() === defs[kind].trim() ? "" : text;
      $(".tpl-changed", sec).classList.toggle("hidden", !cfg.prompts[kind].trim());
      $("[data-tpl-reset]", sec).disabled = !cfg.prompts[kind];
      const w = warnings(kind, text);
      const box = $(".tpl-warn", sec);
      box.classList.toggle("hidden", !w.length);
      box.innerHTML = w.map((x) => `<div>${ic("info")}<span>${esc(x)}</span></div>`).join("");
      // An open preview follows the edits.
      if (!$(".tpl-preview", sec).classList.contains("hidden")) {
        clearTimeout(timers[kind]);
        timers[kind] = setTimeout(() => preview(sec), 450);
      }
    };
    main.querySelectorAll(".tpl").forEach((sec) => {
      const kind = sec.dataset.kind;
      const area = $(".tpl-text", sec);
      area.value = cfg.prompts[kind] || defs[kind];
      area.addEventListener("input", () => sync(sec));
      sec.addEventListener("click", (e) => {
        const v = e.target.closest("[data-var]");
        if (v) typeAt(area, `{{${v.dataset.var}}}`);
        else if (e.target.closest("[data-tpl-reset]")) {
          area.value = defs[kind];
          area.dispatchEvent(new Event("input", { bubbles: true }));
        } else if (e.target.closest("[data-tpl-preview]")) preview(sec);
      });
      sync(sec);
    });
    $("#s-tpl-key", main).addEventListener("change", () =>
      main.querySelectorAll(".tpl").forEach((sec) => {
        if (!$(".tpl-preview", sec).classList.contains("hidden")) preview(sec);
      })
    );
  }

  /** A path with a button that copies it and, when `dir` is given, a button that opens the folder `dir`. */
  const pathRow = (label, path, dir) =>
    `<dt>${label}</dt><dd><span class="with-copy"><span class="mono path" dir="rtl" title="${esc(path)}"><bdi>${esc(path)}</bdi></span><button class="btn ghost-muted xs icon-xs" data-copy-path="${esc(path)}" aria-label="Copy the path" title="Copy the path">${ic("copy")}</button>${
      dir == null ? "" : `<button class="btn ghost-muted xs icon-xs" data-open-path="${esc(dir)}" aria-label="Open the folder" title="Open the folder">${ic("folder")}</button>`
    }</span></dd>`;
  /** Connects the buttons of the path rows. `why` gives the text of the warning when a folder does not open. */
  const pathButtons = (why) => {
    main.querySelectorAll("[data-copy-path]").forEach((b) => (b.onclick = () => copyText(b.dataset.copyPath, "Path copied")));
    main.querySelectorAll("[data-open-path]").forEach(
      (b) => (b.onclick = () => invoke("open_path", { path: b.dataset.openPath }).catch((e) => toast("Could not open the folder", why(e), "warn")))
    );
  };

  /** Settings → App → Debug (debug mode only): the files, a report to copy, and the live log. */
  async function showDebug() {
    const info = await invoke("debug_info").catch(() => DEBUG);
    if (tab !== "debug" || !info?.on) return;
    const fileRow = (label, file, dir) => pathRow(label, file, WEB ? null : dir);
    main.innerHTML = `
      <div><h3>Debug mode</h3><p class="d">Prompt Factory started with <code>--debug</code>. The log shows requests, CLI calls, run changes and errors, with no secrets.</p>
        <div class="dbg-acts"><button class="btn outline sm" id="d-report" title="Versions, connections, runs, settings and the last 300 log lines, for a bug report or a chat">${ic("copy")}Copy report</button>${
          WEB ? "" : `<button class="btn outline sm" id="d-inspect" title="The WebKit inspector of this window">${ic("terminal")}Open the inspector</button>`
        }</div></div>
      <div class="dbg-log-wrap">
        <div class="dbg-log-h"><h3>Log</h3><div class="tabs dbg-filter" role="radiogroup" aria-label="Lines to show"><button data-dl="all" class="on" role="radio" aria-checked="true">All</button><button data-dl="error" role="radio" aria-checked="false">Errors <span class="tab-count" id="d-errs">0</span></button></div></div>
        <div class="dbg-log" id="d-log" role="log" tabindex="0" aria-label="Debug log"><p class="dbg-empty">No lines yet.</p></div>
      </div>
      <div class="dbg-files"><h3>Files</h3>
        <dl class="kv about">
          ${fileRow("Log", info.logFile, info.logDir)}
          ${fileRow("Settings", info.configDir, info.configDir)}
          ${fileRow("Data", info.dataDir, info.dataDir)}
        </dl></div>`;
    pathButtons(String);
    $("#d-report", main).onclick = async () => {
      try {
        copyText(await invoke("debug_report"), "Report copied");
      } catch (e) {
        toast("Could not make the report", String(e), "error");
      }
    };
    const insp = $("#d-inspect", main);
    if (insp) insp.onclick = () => invoke("debug_inspector").catch((e) => toast("Could not open the inspector", String(e), "warn"));
    const box = $("#d-log", main);
    const lines = [];
    let after = 0;
    let only = "all";
    const row = (l) =>
      `<div class="dl ${l.level === "error" ? "err" : ""}"><span class="dl-t">${esc(l.time)}</span><span class="dl-a">${esc(l.area)}</span><span class="dl-x">${esc(l.text)}</span></div>`;
    const draw = (fresh) => {
      const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
      const pick = (ls) => ls.filter((l) => only === "all" || l.level === "error");
      if (!fresh) box.innerHTML = pick(lines).map(row).join("") || `<p class="dbg-empty">${only === "all" ? "No lines yet." : "No errors."}</p>`;
      else if (pick(fresh).length) {
        box.querySelector(".dbg-empty")?.remove();
        box.insertAdjacentHTML("beforeend", pick(fresh).map(row).join(""));
        while (box.children.length > 1500) box.firstElementChild.remove();
      }
      $("#d-errs", main).textContent = lines.filter((l) => l.level === "error").length;
      if (atEnd || !fresh) box.scrollTop = box.scrollHeight;
    };
    main.querySelectorAll("[data-dl]").forEach(
      (b) =>
        (b.onclick = () => {
          only = b.dataset.dl;
          main.querySelectorAll("[data-dl]").forEach((x) => {
            x.classList.toggle("on", x === b);
            x.setAttribute("aria-checked", x === b);
          });
          draw(null);
        })
    );
    // Poll while this page shows; stop when the part or Settings closes.
    const poll = async () => {
      if (tab !== "debug" || !box.isConnected) return;
      const fresh = await invoke("debug_tail", { after }).catch(() => []);
      if (fresh.length && box.isConnected) {
        after = fresh[fresh.length - 1].seq;
        lines.push(...fresh);
        if (lines.length > 2000) lines.splice(0, lines.length - 2000);
        draw(fresh);
      }
      setTimeout(poll, 1500);
    };
    poll();
  }

  async function showAbout() {
    const info = await load(invoke("app_info"));
    if (!info || tab !== "about") return;
    const built = info.built ? new Date(info.built * 1000) : null;
    const builtText = built ? built.toLocaleString([], { dateStyle: "medium", timeStyle: "short" }) : "Unknown";
    const commit = info.commit;
    const summary = `Prompt Factory ${info.version} · build ${built ? built.toISOString() : "unknown"} · ${info.profile} · commit ${info.commit || "none"} · Tauri ${info.tauri} · ${info.platform}`;
    main.innerHTML = `
      <div class="about-head"><span class="brand-mark lg" aria-hidden="true"></span><div><h3>Prompt Factory</h3><p class="d">Version ${esc(info.version)} · ${info.profile === "release" ? "Release build" : "Debug build"}</p></div></div>
      <dl class="kv about">
        <dt>Version</dt><dd class="mono">${esc(info.version)}</dd>
        <dt>Built</dt><dd>${esc(builtText)}</dd>
        <dt>Build type</dt><dd>${info.profile === "release" ? "Release" : "Debug"}</dd>
        <dt>Commit</dt>${commit ? `<dd class="mono">${esc(commit)}</dd>` : "<dd>No commit yet</dd>"}
        <dt>Tauri</dt><dd class="mono">${esc(info.tauri)}</dd>
        <dt>Platform</dt><dd class="mono">${esc(info.platform)}</dd>
        ${pathRow("Data", info.dataDir, info.dataDir)}
        ${info.cacheDir ? pathRow("Cache", info.cacheDir, info.cacheDir) : ""}
      </dl>
      <div><button class="btn outline sm" id="s-copy-info">${ic("copy")}Copy build information</button></div>
      <p class="help">Data holds your settings, the agent runs and the harness lists. Cache holds the Jira attachments you opened.</p>`;
    $("#s-copy-info", main).onclick = () => copyText(summary, "Build information copied");
    pathButtons((e) => (WEB ? e : "It does not exist yet."));
  }

  async function show(name) {
    tab = name;
    // Each page sets its own handlers; the last page's must not act on this one.
    main.onclick = main.oninput = main.onchange = main.onkeydown = null;
    const page = pageOf(name);
    spage.querySelectorAll("#s-side button").forEach((b) => {
      b.classList.toggle("on", b.dataset.tab === page.id);
      b.setAttribute("aria-current", b.dataset.tab === page.id ? "page" : "false");
    });
    const parts = $("#s-parts", spage);
    parts.classList.toggle("hidden", page.parts.length < 2);
    $("#s-title", spage).textContent = page.label;
    $("#s-menu", spage).innerHTML = `${ic("chevronLeft")}${esc(page.label)}`;
    $("#s-crumb", spage).innerHTML = `<span>Settings</span>${page.board ? `<span>${esc(bd.name || "Board")}</span>` : ""}<b>${esc(page.label)}</b>`;
    spage.dataset.page = page.id;
    ui.settingsTab = name;
    if (location.hash !== `#settings/${name}`) history.replaceState(history.state, "", `#settings/${name}`);
    parts.innerHTML = page.parts
      .map(([id, label]) => `<button role="tab" data-part="${id}" aria-selected="${id === name}" class="${id === name ? "on" : ""}">${label}</button>`)
      .join("");
    main.scrollTop = 0;
    // Setup, GitLab and Web access act at once (Connect); they have nothing to save.
    $("#s-instant", spage).classList.toggle("hidden", !["setup", "gitlab", "web"].includes(name));
    const pages = {
      setup: () => showSetupPage(main, () => tab === "setup"),
      about: showAbout,
      debug: showDebug,
      prompts: showPrompts,
      appearance: showAppearance,
      jira: showJira,
      agents: showAgents,
      boardinfo: showBoardInfo,
      sources: showSources,
      board: showBoard,
      stages: showStages,
      export: () => {
        collect();
        showExport();
      },
      autopilot: () => {
        collect();
        showAutopilotPage(main, cfg, bd, () => (touched = true));
      },
      actions: showActions,
      git: showGit,
      web: showWeb,
      gitlab: showGitLab,
    };
    await pages[name]?.();
  }

  /** Settings → Connections → Jira: the connection and the key of local tasks. */
  function showJira() {
    cfg.tasks ||= { keyPrefix: "PF", withoutJira: false };
    const local = `<div><h3>Local tasks</h3><p class="d">Tasks that only Prompt Factory has. They work like Jira tickets.</p>
        <div class="field"><label for="s-prefix">Key of new tasks</label><input class="input mono" id="s-prefix" value="${esc(cfg.tasks.keyPrefix || "PF")}" maxlength="10" spellcheck="false" style="max-width:140px">
        <p class="help">New tasks get this key and a number: ${esc((cfg.tasks.keyPrefix || "PF").toUpperCase())}-1, ${esc((cfg.tasks.keyPrefix || "PF").toUpperCase())}-2. Agents use the key in branch names. Letters and digits only.</p></div></div>`;
    if (snap.connected) {
      main.innerHTML = `
      <div><h3>Connection</h3><p class="d">Signed in as <b>${esc(snap.me?.displayName || "?")}</b> on <span class="mono">${esc(cfg.jira.site)}</span> (${snap.cloud ? "Jira Cloud" : "Data Center"}).</p>
        <button class="btn outline sm" id="s-disconnect">Disconnect and change token</button>
        <p class="help">Each board shows the Jira tickets that you add to it with Add from Jira.</p></div>${local}`;
      $("#s-disconnect", main).onclick = async () => {
        if (!(await confirmDialog({ title: "Disconnect from Jira?", text: "The saved token is deleted. Runs and local tasks stay.", ok: "Disconnect", danger: true }))) return;
        closeSettings(true);
        connectFilled = false;
        applySnapshot(await invoke("disconnect_jira"));
      };
    } else {
      main.innerHTML = `
      <div><h3>Connection</h3><p class="d">Jira is not connected. The board shows your local tasks.</p></div>
      <div class="field"><label for="s-site">Jira site</label><input class="input" id="s-site" placeholder="https://your-team.atlassian.net" value="${esc(cfg.jira.site || "")}" spellcheck="false"></div>
      <div class="field"><label for="s-email">Atlassian email <span class="hint">Jira Cloud only. Leave empty for a Data Center personal token.</span></label><input class="input" id="s-email" placeholder="you@company.com" value="${esc(cfg.jira.email || "")}" spellcheck="false"></div>
      <div class="field"><label for="s-token">API token</label><input class="input" id="s-token" type="password" placeholder="Paste the token" spellcheck="false"></div>
      <div id="s-jerr" class="alert error hidden" role="alert"></div>
      <div><button class="btn primary sm" id="s-connect">Connect</button></div>${local}`;
      $("#s-connect", main).onclick = (e) =>
        busy(e.currentTarget, "Connecting…", $("#s-jerr", main), async () => {
          const s2 = await invoke("connect_jira", { site: $("#s-site", main).value, email: $("#s-email", main).value, token: $("#s-token", main).value });
          applySnapshot(s2);
          toast(`Connected as ${s2.me?.displayName || "you"}`, `${s2.tickets.filter((t) => !t.local).length} Jira tickets on the board.`, "good");
          cfg.jira = structuredClone(s2.config.jira);
          show("jira");
        });
    }
    $("#s-prefix", main).addEventListener("input", (e) => (cfg.tasks.keyPrefix = e.target.value.replace(/[^A-Za-z0-9]/g, "")));
  }

  /** Settings → Agents: the default harness of each agent role. */
  function showAgents() {
    main.innerHTML = `<div><h3>Implementation agent</h3><p class="d">The default in the start dialog.</p><div id="s-impl"></div></div>
      <div><h3>QA agent</h3><p class="d">Checks the work against the ticket. A different model often finds more.</p><div id="s-qa"></div></div>
      <div><h3>Finding reviewer</h3><p class="d">Checks each QA blocker before it goes back. Blockers the ticket does not need become notes. A small model is enough.</p>
        <div id="s-reviewer"></div><p class="help">Each board turns the reviewer on or off in Settings → Lanes.</p></div>
      <p class="help">Turn harnesses on or off in T3 Code's settings.</p>`;
    for (const [role, box] of Object.entries(ROLE_BOX)) pickers[role] = harnessPicker($(box, main), harnesses, cfg.agents[role]);
  }
  /** A new stage on the edited board, with one outcome that waits for the user. */
  function newStage() {
    const st = {
      id: `stage-${Date.now().toString(36)}`,
      name: "New stage",
      harness: structuredClone(cfg.agents.implement),
      workspace: "none",
      projectId: "",
      prompt: "",
      fields: [],
      outcomes: [{ name: "done", when: "You finished the task.", lane: "", wait: true }],
      effects: [],
      newThread: false,
    };
    (bd.stages ||= []).push(st);
    touched = true;
    return st;
  }

  /**
   * Settings → Stages: the agent steps of the edited board. A lane step starts
   * a stage; the agent gives back a summary, an outcome and the result fields;
   * the outcome moves the card or makes it wait for the user.
   */
  async function showStages() {
    main.innerHTML = `<div class="loading">${spinner()}Loading…</div>`;
    const got = await load(Promise.all([invoke("action_info"), invoke("list_projects").catch(() => [])]));
    if (!got || tab !== "stages") return;
    const [info, projects] = got;
    bd.stages ||= [];
    const gitProjects = projects.filter((p) => p.isGit);
    let cur = (focusStage && bd.stages.some((x) => x.id === focusStage) ? focusStage : bd.stages[0]?.id) || null;
    focusStage = null;
    const stage = () => bd.stages.find((x) => x.id === cur);
    const usedIn = (st) => bd.lanes.filter((l) => l.actions.some((x) => x.action === `stage:${st.id}`)).map((l) => l.name);
    const KIND_NAMES = { text: "Text", number: "Number", flag: "Yes or no", choice: "Choice", list: "List" };
    const kindSel = (f, path, nested) =>
      `<select class="input" data-ff="kind" data-fpath="${path}" aria-label="Type of ${esc(f.name || "the field")}">${optionsHtml(
        Object.entries(KIND_NAMES).filter(([k]) => !(nested && k === "list")),
        f.kind
      )}</select>`;
    const fieldRow = (f, path, nested = false) => `<div class="stg-f ${nested ? "sub" : ""}">
        <input class="input mono" data-ff="name" data-fpath="${path}" value="${esc(f.name)}" placeholder="name" spellcheck="false" aria-label="Field name">
        ${kindSel(f, path, nested)}
        <input class="input" data-ff="help" data-fpath="${path}" value="${esc(f.help)}" placeholder="What goes in it, for the agent" aria-label="What goes in ${esc(f.name || "the field")}">
        <button type="button" class="btn ghost-muted icon-xs" data-f-del="${path}" aria-label="Delete the field" title="Delete">${ic("trash")}</button>
        ${f.kind === "choice" ? `<input class="input stg-choices" data-ff="choices" data-fpath="${path}" value="${esc((f.choices || []).join(", "))}" placeholder="The choices, with commas: low, high" aria-label="Choices">` : ""}
      </div>${
        f.kind === "list" && !nested
          ? `<div class="stg-items">${(f.items || []).map((x, j) => fieldRow(x, `${path}.${j}`, true)).join("")}<button type="button" class="btn ghost xs" data-f-add="${path}">${ic("plus")}Add a field to each item</button>${
              (f.items || []).length ? "" : `<p class="help">No item fields: each item is a text.</p>`
            }</div>`
          : ""
      }`;
    const outcomeRow = (o, i) => `<div class="stg-o">
        <input class="input mono" data-of="name" data-oi="${i}" value="${esc(o.name)}" placeholder="name" spellcheck="false" aria-label="Outcome name">
        <input class="input" data-of="when" data-oi="${i}" value="${esc(o.when)}" placeholder="When the agent chooses it" aria-label="When the agent chooses ${esc(o.name)}">
        <select class="input" data-of="lane" data-oi="${i}" aria-label="Lane after ${esc(o.name)}"><option value="">Stays in its lane</option>${optionsHtml(
          [[TO_NEXT, "Moves to the next lane"], ...bd.lanes.map((l) => [l.id, `Move to ${esc(l.name)}`])],
          o.lane
        )}</select>
        <label class="check"><input type="checkbox" data-of="wait" data-oi="${i}" ${o.wait ? "checked" : ""}><span>Waits for you</span></label>
        <button type="button" class="btn ghost-muted icon-xs" data-o-del="${i}" aria-label="Delete ${esc(o.name)}" title="Delete" ${stage().outcomes.length < 2 ? "disabled" : ""}>${ic("trash")}</button>
      </div>`;
    // Effects: what Prompt Factory does with the items of a list field.
    const listFields = (st) => st.fields.filter((f) => f.kind === "list" && f.name.trim());
    const itemFields = (st, e) => st.fields.find((f) => f.name === e.list)?.items || [];
    /** The item field for a role, by its name, like the app does. */
    const pickItem = (st, e, names, kinds) => {
      const items = itemFields(st, e);
      return (items.find((f) => names.includes(f.name.toLowerCase())) || items.find((f) => kinds.includes(f.kind)))?.name || "";
    };
    const fitEffect = (st, e) => {
      const lists = listFields(st);
      if (!lists.some((f) => f.name === e.list)) e.list = lists[0]?.name || "";
      const names = itemFields(st, e).map((f) => f.name);
      if (!names.includes(e.fileField)) e.fileField = pickItem(st, e, ["file", "path", "file_path"], []);
      if (!names.includes(e.lineField)) e.lineField = pickItem(st, e, ["line", "line_number"], ["number"]);
      if (!names.includes(e.titleField)) e.titleField = pickItem(st, e, ["title", "summary", "name"], []);
    };
    const FX_KINDS = { mrComments: "Comment on the merge request", jiraIssues: "Create Jira issues" };
    const itemSel = (st, e, i, key, none) =>
      `<select class="input" data-ef="${key}" data-ei="${i}"><option value="">${none}</option>${optionsHtml(
        itemFields(st, e).filter((f) => f.name.trim()).map((f) => [f.name, esc(f.name)]),
        e[key]
      )}</select>`;
    const effectRow = (st, e, i) => {
      fitEffect(st, e);
      const outcomes = st.outcomes.filter((o) => o.name.trim()).map((o) => [o.name, `When ${esc(o.name)}`]);
      const when = `<select class="input" data-ef="when" data-ei="${i}" aria-label="When"><option value="">Any outcome</option>${optionsHtml(outcomes, e.when)}</select>`;
      const kind = `<select class="input" data-ef="kind" data-ei="${i}" aria-label="What it does">${optionsHtml(Object.entries(FX_KINDS), e.kind)}</select>`;
      const lists = listFields(st).map((f) => [f.name, `Items of ${esc(f.name)}`]);
      const list = `<select class="input" data-ef="list" data-ei="${i}" aria-label="List field">${optionsHtml(lists, e.list)}</select>`;
      const more =
        e.kind === "jiraIssues"
          ? `<label class="stg-e-l"><span>Project</span><input class="input mono" data-ef="project" data-ei="${i}" value="${esc(e.project)}" placeholder="Same as the card" spellcheck="false"></label>
             <label class="stg-e-l"><span>Issue type</span><input class="input" data-ef="issueType" data-ei="${i}" value="${esc(e.issueType)}" placeholder="Bug"></label>
             <label class="stg-e-l"><span>Title from</span>${itemSel(st, e, i, "titleField", "The item's first line")}</label>`
          : `<label class="stg-e-l"><span>File from</span>${itemSel(st, e, i, "fileField", "No file: a general comment")}</label>
             <label class="stg-e-l"><span>Line from</span>${itemSel(st, e, i, "lineField", "No line")}</label>`;
      return `<div class="stg-e">
        <div class="stg-e-r">${when}${kind}${list}
          <label class="check"><input type="checkbox" data-ef="ask" data-ei="${i}" ${e.ask ? "checked" : ""}><span>Ask me first</span></label>
          <button type="button" class="btn ghost-muted icon-xs" data-e-del="${i}" aria-label="Delete the effect" title="Delete">${ic("trash")}</button></div>
        <div class="stg-e-r more">${more}</div>
        ${e.ask ? "" : `<p class="help warn-help">${ic("alert")}<span>Prompt Factory sends the items with no check by you, as soon as the stage ends.</span></p>`}
      </div>`;
    };
    const effectsField = (st) => {
      const lists = listFields(st);
      return `<div class="field"><label>Effects</label><p class="help">What happens to the items of a list field when the stage ends.</p>
          <div class="stg-es">${(st.effects || []).map((e, i) => effectRow(st, e, i)).join("")}</div>
          <div><button type="button" class="btn ghost xs" data-e-add ${lists.length ? "" : "disabled"}>${ic("plus")}Add an effect</button>${
            lists.length ? "" : `<p class="help">Add a List result field first, for example findings. An effect sends its items.</p>`
          }</div></div>`;
    };
    const insertMenu = () =>
      `<select class="input st-add ins-sel" data-stg-ins aria-label="Insert a placeholder"><option value="">Insert a placeholder…</option>${info.placeholders
        .map((v) => `<option value="{{${esc(v.name)}}}">{{${esc(v.name)}}} · ${esc(v.help)}</option>`)
        .join("")}</select>`;
    const editor = (st) => {
      const used = usedIn(st);
      const needsProject = st.workspace === "repository" || st.workspace === "branch";
      return `<div class="stg-ed">
        <div class="field"><label for="stg-name">Name</label><input class="input" id="stg-name" data-sf="name" value="${esc(st.name)}" maxlength="60" style="max-width:320px"></div>
        <div class="field"><label>Agent</label><div data-stg-harness></div></div>
        <div class="field"><label>Works in</label><div class="seg stg-ws" role="radiogroup" aria-label="Works in">${Object.entries(WORKSPACES)
          .map(([k, w]) => `<button type="button" role="radio" data-ws="${k}" class="${st.workspace === k ? "on" : ""}" aria-checked="${st.workspace === k}"><b>${w.name}</b><span>${w.text}</span></button>`)
          .join("")}</div>
          ${
            needsProject
              ? `<div class="field gap-top"><label for="stg-project">T3 Code project</label><select class="input" id="stg-project" data-sf="projectId"><option value="">Choose a project…</option>${optionsHtml(
                  gitProjects.map((p) => [p.id, `${esc(p.title)} — ${esc(p.root)}`]),
                  st.projectId
                )}</select></div>`
              : st.workspace === "mergeRequest"
                ? `<p class="help gap-top">The agent works in the T3 Code project of the merge request's repository, or clones it.</p>`
                : ""
          }
          ${
            st.workspace === "branch" || st.workspace === "mergeRequest"
              ? `<p class="help gap-top">Each run gets a new thread, because each run makes its own worktree.</p>`
              : `<label class="check gap-top"><input type="checkbox" data-sf-check="newThread" ${st.newThread ? "checked" : ""}><span>Start a new thread each run</span></label>
                 <p class="help check-help">Off: a new run goes to the thread of the last run, so the agent knows its earlier work.</p>`
          }</div>
        <div class="field"><div class="field-h"><label for="stg-prompt">Prompt</label>${insertMenu()}</div>
          <textarea class="input mono" id="stg-prompt" data-sf="prompt" rows="7" spellcheck="false" placeholder="For example: Review the change for {{key}} against the ticket. Report only real problems, each with its file and line.">${esc(st.prompt)}</textarea></div>
        <div class="field"><label>Outcomes</label><p class="help">The agent chooses one.</p>
          <div class="stg-os">${st.outcomes.map(outcomeRow).join("")}</div>
          <div><button type="button" class="btn ghost xs" data-o-add>${ic("plus")}Add an outcome</button></div></div>
        <div class="field"><label>Result fields</label><p class="help">What the agent gives back. Later stages get them.</p>
          <div class="stg-fs">${st.fields.map((f, i) => fieldRow(f, String(i))).join("")}</div>
          <div><button type="button" class="btn ghost xs" data-f-add="">${ic("plus")}Add a field</button></div></div>
        ${effectsField(st)}
        <div class="stg-foot"><p class="help">${
          used.length ? `Starts when a card enters ${used.map((n) => `<b>${esc(n)}</b>`).join(", ")}.` : "No lane starts it yet. Add it to a lane in Settings → Lanes, or run it from the ticket panel."
        }</p><span class="spacer"></span><button type="button" class="btn danger-outline sm" data-stg-del>${ic("trash")}Delete stage</button></div>
      </div>`;
    };
    const draw = () => {
      collect();
      const keepY = main.scrollTop;
      const act = document.activeElement;
      const actSel = act && main.contains(act) && act.id ? `#${CSS.escape(act.id)}` : null;
      const st = stage();
      const item = (x, i) =>
        `<button type="button" class="stg-item ${x.id === cur ? "on" : ""}" data-stg="${esc(x.id)}"><span class="num">${i + 1}</span><span class="tx"><b>${esc(x.name)}</b><span>${esc(outcomesLine(x, bd))}</span></span></button>`;
      main.innerHTML = `<div><h3>Stages</h3><p class="d">Agent steps for the lanes of this board. The outcome that the agent chooses moves the card.</p></div>
        <div class="stg">
          <div class="stg-list">${bd.stages.map(item).join("")}
            <button type="button" class="stg-item builtin" data-goto="board"><span class="num">${ic("play")}</span><span class="tx"><b>Implement and QA</b><span>Built in. Add them to a lane on the Lanes page.</span></span></button>
            <button type="button" class="btn ghost sm stg-add" data-stg-add>${ic("plus")}Add a stage</button></div>
          ${st ? editor(st) : `<div class="stg-ed stg-none"><p class="help">No stage yet. A stage can review a merge request, plan tests, or do anything that you can write as a prompt.</p><div><button type="button" class="btn primary sm" data-stg-add>${ic("plus")}Add a stage</button></div></div>`}
        </div>`;
      main.scrollTop = keepY;
      if (actSel) main.querySelector(actSel)?.focus({ preventScroll: true });
      pickers.stage = st ? pick(main.querySelector("[data-stg-harness]"), st.harness) : null;
      pickers.stageOf = st || null;
    };
    draw();
    const fieldAt = (path) => {
      const [i, j] = String(path).split(".").map(Number);
      const f = stage()?.fields[i];
      return j == null || Number.isNaN(j) ? f : f?.items?.[j];
    };
    main.oninput = (e) => {
      const t = e.target;
      const st = stage();
      if (!st) return;
      if (t.dataset.sf && t.tagName !== "SELECT") {
        st[t.dataset.sf] = t.value;
        if (t.dataset.sf === "name") {
          const b = main.querySelector(`[data-stg="${CSS.escape(st.id)}"] b`);
          if (b) b.textContent = t.value || "Stage";
        }
      }
      if (t.dataset.of && t.type !== "checkbox" && t.tagName !== "SELECT") st.outcomes[Number(t.dataset.oi)][t.dataset.of] = t.value;
      if (t.dataset.ef && t.tagName === "INPUT" && t.type !== "checkbox") {
        const e = st.effects[Number(t.dataset.ei)];
        e[t.dataset.ef] = t.dataset.ef === "project" ? t.value.toUpperCase() : t.value;
      }
      if (t.dataset.ff && t.tagName !== "SELECT") {
        const f = fieldAt(t.dataset.fpath);
        if (!f) return;
        if (t.dataset.ff === "choices") f.choices = t.value.split(",").map((x) => x.trim()).filter(Boolean);
        else f[t.dataset.ff] = t.value;
      }
    };
    main.onchange = (e) => {
      const t = e.target;
      const st = stage();
      if (!st) return;
      if (t.matches("[data-stg-ins]")) return typePick(t, $("#stg-prompt", main));
      if (t.dataset.sf === "projectId") st.projectId = t.value;
      if (t.dataset.sfCheck) {
        st[t.dataset.sfCheck] = t.checked;
        touched = true;
        return;
      }
      if (t.dataset.ef && (t.tagName === "SELECT" || t.type === "checkbox")) {
        const e = st.effects[Number(t.dataset.ei)];
        e[t.dataset.ef] = t.type === "checkbox" ? t.checked : t.value;
        touched = true;
        // The kind and the list change the other selects; "ask" shows or hides the warning.
        if (["kind", "list", "ask"].includes(t.dataset.ef)) {
          draw();
          main.querySelector(`[data-ef="${t.dataset.ef}"][data-ei="${t.dataset.ei}"]`)?.focus();
        }
        return;
      }
      if (t.dataset.of === "lane") st.outcomes[Number(t.dataset.oi)].lane = t.value;
      if (t.dataset.of === "wait") st.outcomes[Number(t.dataset.oi)].wait = t.checked;
      if (t.dataset.ff === "kind") {
        const f = fieldAt(t.dataset.fpath);
        if (!f) return;
        f.kind = t.value;
        f.choices ||= [];
        f.items ||= [];
        draw();
        main.querySelector(`[data-ff="${f.kind === "choice" ? "choices" : "kind"}"][data-fpath="${t.dataset.fpath}"]`)?.focus();
      }
      if (t.dataset.of === "lane" || t.dataset.of === "wait") {
        const it = main.querySelector(`[data-stg="${CSS.escape(st.id)}"] .tx span`);
        if (it) it.textContent = outcomesLine(st, bd);
      }
    };
    main.onclick = async (e) => {
      const t = e.target.closest("button");
      if (!t) return;
      const st = stage();
      if (t.dataset.stg) {
        cur = t.dataset.stg;
        return draw();
      }
      if (t.matches("[data-goto]")) return show(t.dataset.goto);
      if (t.matches("[data-stg-add]")) {
        collect();
        cur = newStage().id;
        draw();
        return $("#stg-name", main)?.select();
      }
      if (!st) return;
      touched = true;
      if (t.dataset.ws) {
        st.workspace = t.dataset.ws;
        draw();
        return main.querySelector(`[data-ws="${st.workspace}"]`)?.focus();
      }
      if (t.matches("[data-o-add]")) {
        st.outcomes.push({ name: "", when: "", lane: "", wait: true });
        draw();
        return main.querySelector(`[data-of="name"][data-oi="${st.outcomes.length - 1}"]`)?.focus();
      }
      if (t.dataset.oDel != null) {
        st.outcomes.splice(Number(t.dataset.oDel), 1);
        return draw();
      }
      if (t.matches("[data-e-add]")) {
        const e = { id: `effect-${Date.now().toString(36)}`, when: "", kind: "mrComments", list: "", ask: true, fileField: "", lineField: "", project: "", issueType: "Bug", titleField: "" };
        (st.effects ||= []).push(e);
        draw();
        return main.querySelector(`[data-ef="kind"][data-ei="${st.effects.length - 1}"]`)?.focus();
      }
      if (t.dataset.eDel != null) {
        st.effects.splice(Number(t.dataset.eDel), 1);
        return draw();
      }
      if (t.dataset.fAdd != null) {
        const blank = { name: "", kind: "text", help: "", choices: [], items: [] };
        let path;
        if (t.dataset.fAdd === "") {
          st.fields.push(blank);
          path = String(st.fields.length - 1);
        } else {
          const f = fieldAt(t.dataset.fAdd);
          (f.items ||= []).push(blank);
          path = `${t.dataset.fAdd}.${f.items.length - 1}`;
        }
        draw();
        return main.querySelector(`[data-ff="name"][data-fpath="${path}"]`)?.focus();
      }
      if (t.dataset.fDel != null) {
        const [i, j] = t.dataset.fDel.split(".").map(Number);
        if (j == null || Number.isNaN(j)) st.fields.splice(i, 1);
        else st.fields[i].items.splice(j, 1);
        return draw();
      }
      if (t.matches("[data-stg-del]")) {
        const used = usedIn(st);
        const yes = await confirmDialog({
          title: `Delete the ${st.name} stage?`,
          text: used.length ? `It is a step in ${used.join(", ")}. Those steps go too. Its results on the cards stay.` : "No lane starts it. Its results on the cards stay.",
          ok: "Delete stage",
          danger: true,
        });
        if (!yes) return;
        bd.stages = bd.stages.filter((x) => x !== st);
        for (const l of bd.lanes) l.actions = l.actions.filter((x) => x.action !== `stage:${st.id}`);
        cur = bd.stages[0]?.id || null;
        pickers.stage = null;
        pickers.stageOf = null;
        draw();
      }
    };
  }

  /**
   * Settings → Board → Export: the board as a board file. The file has the saved
   * board, so changes on the Settings page must be saved first.
   */
  function showExport() {
    const saved = snap.config.boards.find((b) => b.id === bd.id);
    const changed = !saved || stableJson(saved) !== stableJson(bd);
    const used = [...new Set(bd.lanes.flatMap((l) => l.actions.map((s) => s.action)))].map((id) => cfg.actions?.find((a) => a.id === id)).filter(Boolean);
    const effects = (bd.stages || []).reduce((k, st) => k + (st.effects || []).length, 0);
    main.innerHTML = `<div><h3>Export</h3><p class="d">Save ${esc(bd.name)} as a board file. Someone imports it with <b>New board → From a file</b>, and gets the same flow on their own board.</p></div>
      <div class="exp-box">
        <div class="exp-col"><b>${ic("check")}In the file</b><ul>
          ${(bd.sources || []).length ? `<li>${plural(bd.sources.length, "GitLab source")}</li>` : ""}
          <li>${plural(bd.lanes.length, "lane")} with their steps, and the agent pipeline</li>
          ${(bd.stages || []).length ? `<li>${plural(bd.stages.length, "stage")} with prompts, outcomes and result fields</li>` : ""}
          ${effects ? `<li>${plural(effects, "effect")}</li>` : ""}
          ${used.length ? `<li>The actions that the lanes use: ${used.map((a) => `<b>${esc(a.name)}</b> (${esc(KINDS[a.kind]?.name || a.kind)})`).join(", ")}</li>` : ""}
        </ul></div>
        <div class="exp-col"><b>${ic("x")}Not in the file</b><ul>
          <li>Cards, agent runs and stage results</li>
          <li>Tokens and passwords (a webhook keeps only the name of its secret header)</li>
          <li>Your filters and Autopilot settings</li>
          <li>The T3 Code projects of the stages, because they are of this computer</li>
        </ul></div>
      </div>
      ${
        changed
          ? `<div class="alert warning">${ic("alert")}<div class="alert-body">${saved ? "This board has changes that are not saved. The file has the saved board. Save first to export the changes." : "Save the new board first. Then you can export it."}</div></div>`
          : ""
      }
      ${
        used.some((a) => a.kind !== "agent")
          ? `<p class="help">The file has the commands and addresses of the shell and webhook actions. Share it only with people who may see them.</p>`
          : ""
      }
      <div class="exp-acts"><button type="button" class="btn primary sm" id="exp-save" ${saved ? "" : "disabled"}>${ic("download")}Save to a file…</button><button type="button" class="btn outline sm" id="exp-copy" ${saved ? "" : "disabled"}>${ic("copy")}Copy the text</button></div>`;
    const fileName = () => `${(saved.name || "board").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "board"}.pfboard.json`;
    $("#exp-save", main).onclick = async (e) => {
      const b = e.currentTarget;
      b.disabled = true;
      try {
        if (WEB) {
          const text = await invoke("board_export", { id: saved.id });
          const a = document.createElement("a");
          a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
          a.download = fileName();
          document.body.append(a);
          a.click();
          a.remove();
          setTimeout(() => URL.revokeObjectURL(a.href), 5000);
          toast("The board file is ready", `Your browser saves it as ${fileName()}.`, "good");
        } else {
          const path = await invoke("board_export_save", { id: saved.id });
          if (path) toast("Board exported", path, "good");
        }
      } catch (err) {
        toast("Could not export the board", String(err), "warn");
      }
      b.disabled = false;
    };
    $("#exp-copy", main).onclick = async () => {
      try {
        copyText(await invoke("board_export", { id: saved.id }), "Board file copied");
      } catch (err) {
        toast("Could not export the board", String(err), "warn");
      }
    };
  }

  /**
   * Settings → Board: the name and the icon of the edited board, and the
   * button that deletes it. Save keeps the changes.
   */
  function showBoardInfo() {
    const n = (snap.tickets || []).filter((t) => t.board === bd.id).length;
    const icons = BOARD_ICONS.map(
      (k) => `<button type="button" class="icon-pick ${bd.icon === k ? "on" : ""}" data-icon-pick="${k}" aria-pressed="${bd.icon === k}" aria-label="${k}" style="--tile:${tileColor(bd.id)}">${ic(k)}</button>`
    ).join("");
    main.innerHTML = `
      <div><h3>Board</h3><p class="d">Each board has its own sources, lanes, stages and Autopilot.</p>
        <div class="field"><label for="s-bname">Name</label><input class="input" id="s-bname" value="${esc(bd.name)}" maxlength="60" style="max-width:320px"></div>
        <div class="field"><label>Icon</label><div class="icon-picks" role="group" aria-label="Icon">${icons}</div></div></div>
      ${
        cfg.boards.length > 1
          ? `<div><h3>Delete the board</h3><p class="d">The board has ${n} card${n === 1 ? "" : "s"} now. Jira does not change. Its local tasks and agent runs go to ${esc(cfg.boards.find((b) => b !== bd)?.name || "")}.</p>
        <button type="button" class="btn danger-outline sm" id="s-bdel">${ic("trash")}Delete ${esc(bd.name)}</button></div>`
          : ""
      }`;
    main.oninput = (e) => {
      if (e.target.id === "s-bname") {
        bd.name = e.target.value;
        const opt = $(`#s-board option[value="${CSS.escape(bd.id)}"]`, spage);
        if (opt) opt.textContent = bd.name.trim() || "Board";
      }
    };
    main.onclick = async (e) => {
      const pick = e.target.closest("[data-icon-pick]");
      if (pick) {
        bd.icon = pick.dataset.iconPick;
        touched = true;
        main.querySelectorAll("[data-icon-pick]").forEach((b) => {
          b.classList.toggle("on", b === pick);
          b.setAttribute("aria-pressed", String(b === pick));
        });
        return;
      }
      if (e.target.closest("#s-bdel")) {
        const yes = await confirmDialog({
          title: `Delete the ${bd.name} board?`,
          text: "Its lanes, pipeline and Autopilot settings go when you save. Jira does not change. Its local tasks and agent runs go to the first board.",
          ok: "Delete board",
          danger: true,
        });
        if (!yes) return;
        cfg.boards = cfg.boards.filter((b) => b !== bd);
        bd = cfg.boards[0];
        touched = true;
        $("#s-board", spage).innerHTML = boardOpts();
        showBoardInfo();
        $("#s-note", spage).textContent = "Save to delete the board.";
      }
    };
  }
  /**
   * Settings → Board → Sources: where the cards of the edited board come from. The
   * Jira tickets that the user adds, and GitLab sources that make a card for
   * each open merge request they find. Local tasks are always there.
   */
  function showSources() {
    bd.sources ||= [];
    const lanes = bd.lanes || [];
    const laneOpts = (v) => optionsHtml(lanes.map((l) => [l.id, esc(l.name)]), v);
    const st = (src) => snap.sources?.[`${bd.id}|${src.id}`];
    const badge = (src) => {
      const x = st(src);
      if (!snap.gitlab) return `<span class="badge outline">GitLab is not connected</span>`;
      if (!x) return `<span class="badge outline">Not read yet</span>`;
      if (x.error) return `<span class="badge outline tone-fail">Failed</span>`;
      return `<span class="badge outline">${x.count} now</span>`;
    };
    const jiraNow = (snap.tickets || []).filter((t) => t.board === bd.id && !t.local).length;
    const WHO = { reviewer: "Review requested from me", assignee: "Assigned to me", author: "Made by me", anyone: "All in these projects" };
    const gitlabRow = (src, i) => {
      const x = st(src);
      return `<div class="src-row" data-src="${i}">
        <div class="src-h">${ic("gitMerge")}<b>GitLab merge requests</b><span class="spacer"></span>${badge(src)}<button type="button" class="btn ghost-muted icon-sm" data-src-del="${i}" aria-label="Remove this source" title="Remove this source">${ic("trash")}</button></div>
        ${x?.error ? errorHtml(x.error) : ""}
        <div class="src-grid">
          <label class="field"><span class="field-l">Which</span><select class="input" data-sf="who">${optionsHtml(Object.entries(WHO), src.who)}</select></label>
          <label class="field"><span class="field-l">Projects</span><input class="input mono" data-sf="projects" value="${esc((src.projects || []).join(", "))}" placeholder="${src.who === "anyone" ? "Needed: group/app, group/api" : "All your projects"}" spellcheck="false"></label>
          <label class="field"><span class="field-l">Labels</span><input class="input" data-sf="labels" value="${esc((src.labels || []).join(", "))}" placeholder="Any label"></label>
          <label class="check src-drafts"><input type="checkbox" data-sf="drafts" ${src.drafts ? "checked" : ""}><span>Also draft merge requests</span></label>
          <label class="field"><span class="field-l">New cards go to</span><select class="input" data-sf="lane">${laneOpts(src.lane || lanes[0]?.id)}</select></label>
          <label class="field"><span class="field-l">Merged or closed go to</span><select class="input" data-sf="doneLane">${laneOpts(src.doneLane || doneLaneOf(bd))}</select></label>
        </div>
        <label class="check"><input type="checkbox" data-sf="runSteps" ${src.runSteps ? "checked" : ""}><span>Run the steps of that lane when a card arrives<span class="help">For example, a review of each new merge request.</span></span></label>
      </div>`;
    };
    main.innerHTML = `
      <div><h3>Sources</h3><p class="d">Where the cards of this board come from. They load again every minute.</p></div>
      ${
        snap.connected
          ? `<div class="src-row">
        <div class="src-h">${ic("ticket")}<b>Jira tickets</b><span class="spacer"></span><span class="badge outline">${jiraNow} now</span></div>
        <p class="help">The tickets that you add with Add from Jira.</p>
        <label class="field"><span class="field-l">When a card moves to another lane</span><select class="input" id="s-jmoves" style="max-width:420px">${optionsHtml(
          [
            ["ask", "Move it on the board only, and offer the Jira move"],
            ["always", "Also move the ticket in Jira"],
          ],
          bd.jiraMoves || "ask"
        )}</select></label>
        <p class="help">With Autopilot on, the ticket always moves in Jira too.</p></div>`
          : ""
      }
      ${bd.sources.map(gitlabRow).join("")}
      ${
        bd.sources.length && !snap.gitlab
          ? `<p class="help">${ic("info")} Connect GitLab in <a href="#" class="link" data-go-tab="gitlab">Settings → Connections → GitLab</a>. Until then, these sources read nothing.</p>`
          : ""
      }
      <div class="src-row src-add"><div class="src-h">${ic("plus")}<b>Add a source</b></div>
        <div class="src-adds">
          <button type="button" class="btn outline sm" data-src-add="gitlab">${ic("gitMerge")}GitLab merge requests</button>
        </div>
        <p class="help">One card for each merge request. With "Run the steps", a stage of the lane can review each one.</p></div>`;
    const list = (v) => v.split(/[,\n]/).map((x) => x.trim()).filter(Boolean);
    main.oninput = main.onchange = (e) => {
      if (e.target.id === "s-jmoves") {
        bd.jiraMoves = e.target.value;
        touched = true;
        return;
      }
      const row = e.target.closest("[data-src]");
      const f = e.target.dataset.sf;
      if (!row || !f) return;
      const src = bd.sources[Number(row.dataset.src)];
      if (f === "projects" || f === "labels") src[f] = list(e.target.value);
      else if (f === "drafts" || f === "runSteps") src[f] = e.target.checked;
      else src[f] = e.target.value;
      if (f === "who" && e.type === "change") showSources();
    };
    main.onclick = (e) => {
      const add = e.target.closest("[data-src-add]");
      if (add) {
        touched = true;
        bd.sources.push({ id: `gitlab-${Date.now().toString(36)}`, who: "reviewer", projects: [], labels: [], drafts: false, lane: lanes[0]?.id || "", runSteps: false, doneLane: doneLaneOf(bd) });
        showSources();
        return;
      }
      const del = e.target.closest("[data-src-del]");
      if (del) {
        bd.sources.splice(Number(del.dataset.srcDel), 1);
        touched = true;
        showSources();
        return;
      }
      const go = e.target.closest("[data-go-tab]");
      if (go) {
        e.preventDefault();
        collect();
        pickers = {};
        show(go.dataset.goTab);
      }
    };
  }

  /**
   * Settings → Board: the lanes (Jira statuses, the status a drop sets, a
   * label, the action on enter) and the agent pipeline between them.
   */
  async function showBoard() {
    cfg.actions ||= [];
    if (addLane) {
      addLane = false;
      const id = `lane-${Date.now().toString(36)}`;
      // Before the done lane when it is the last one.
      const at = bd.lanes.length > 1 && bd.lanes[bd.lanes.length - 1].id === doneLaneOf(bd) ? bd.lanes.length - 1 : bd.lanes.length;
      bd.lanes.splice(at, 0, { id, name: "New lane", statuses: [], dropStatus: "", label: "", actions: [] });
      focusLane = id;
      touched = true;
    }
    main.innerHTML = `<div class="loading">${spinner()}Reading statuses from Jira…</div>`;
    let err = "";
    // The user can choose another board while Jira answers: only the page of
    // the board that is still chosen draws.
    const forBoard = bd;
    let read = [];
    try {
      // With no Jira there are no statuses: lanes hold local tasks only.
      statusesOf[forBoard.id] ||= snap.connected ? await invoke("jira_statuses", { board: forBoard.id }) : [];
      read = statusesOf[forBoard.id] || [];
    } catch (e) {
      err = String(e);
    }
    if (tab !== "board" || bd !== forBoard) return;
    statuses = read;
    bd.noLane ||= [];
    for (const l of bd.lanes) l.viewOnly ||= [];
    // Same rule as engine::category_lane: only Jira's category, never the status name.
    const categoryLane = (st) => (st.category === "new" ? bd.lanes[0]?.id || "" : st.category === "done" ? doneLaneOf(bd) : workLaneOf(bd));
    const owner = (name) => bd.lanes.find((l) => l.statuses.includes(name.toLowerCase()));
    const hidden = (name) => bd.noLane.includes(name.toLowerCase());
    const laneOf = (st) => owner(st.name)?.id || (hidden(st.name) ? "" : categoryLane(st));
    const nameOf = (id) => bd.lanes.find((l) => l.id === id)?.name || id;
    const whereNow = (st) => (owner(st.name) ? nameOf(owner(st.name).id) : hidden(st.name) ? "no lane" : "not chosen");
    // The Jira statuses, and the statuses that the lanes name but Jira does not list now.
    const allStatuses = () => {
      const list = [...statuses];
      const have = new Set(list.map((st) => st.name.toLowerCase()));
      for (const k of [...bd.lanes.flatMap((l) => l.statuses), ...bd.noLane]) {
        if (!have.has(k)) {
          have.add(k);
          list.push({ name: k, category: "" });
        }
      }
      return list;
    };
    const unplaced = () => allStatuses().filter((st) => !owner(st.name) && !hidden(st.name));
    /** Puts a status in a lane (`to` = lane id) or in "No lane" (`__none`). A status that closes the ticket starts as view only. */
    const placeStatus = (k, to) => {
      const st = allStatuses().find((x) => x.name.toLowerCase() === k);
      for (const x of bd.lanes) {
        x.statuses = x.statuses.filter((v) => v !== k);
        x.viewOnly = x.viewOnly.filter((v) => v !== k);
        if ((x.dropStatus || "").toLowerCase() === k) x.dropStatus = "";
      }
      bd.noLane = bd.noLane.filter((v) => v !== k);
      if (to === "__none") return bd.noLane.push(k);
      const x = bd.lanes.find((l) => l.id === to);
      if (!x) return;
      x.statuses.push(k);
      if (st?.category === "done") x.viewOnly.push(k);
    };
    const CAT = { new: "To do", indeterminate: "In progress", done: "Done" };
    const statusRow = (st) => {
      const k = st.name.toLowerCase();
      const l = owner(st.name);
      const none = hidden(st.name);
      const sets = !!l && !l.viewOnly.includes(k);
      const note = l
        ? (l.dropStatus || "").toLowerCase() === k
          ? `A drop on ${esc(l.name)} sets it.`
          : !sets
            ? "Shows only. A move does not set it."
            : st.category === "done"
              ? `<span class="warn">${ic("alert")}A move closes the ticket.</span>`
              : ""
        : none
          ? "Its tickets do not show on this board."
          : `<span class="warn">${ic("alert")}No lane yet. It shows in ${esc(nameOf(categoryLane(st)) || "the first lane")} by its Jira category.</span>`;
      return `<div class="st-row ${l || none ? "" : "loose"}" data-st="${esc(k)}" role="row">
        <div class="st-name" role="cell"><b>${esc(st.name)}</b><span class="st-cat">${st.category ? esc(CAT[st.category] || st.category) : "Not in Jira now"}</span></div>
        <div role="cell"><select class="input" data-st-lane aria-label="Lane of ${esc(st.name)}">${l || none ? "" : `<option value="" selected>Choose a lane…</option>`}${optionsHtml(
          [...bd.lanes.map((x) => [x.id, esc(x.name)]), ["__none", "No lane (hide)"]],
          none ? "__none" : l?.id
        )}</select></div>
        <label class="check st-set" role="cell"><input type="checkbox" data-st-set ${sets ? "checked" : ""} ${l ? "" : "disabled"}><span>A move sets it</span></label>
        <div class="st-note" role="cell">${note}</div></div>`;
    };
    const statusTable = () => {
      const list = allStatuses();
      if (!list.length) return "";
      const need = unplaced().length;
      return `<section class="st-map" aria-label="Jira statuses">
        <div class="st-map-h"><h3>Jira statuses</h3>${need ? `<span class="badge warn">${need} need${need === 1 ? "s" : ""} a lane</span>` : ""}<span class="spacer"></span>${
          need ? `<button type="button" class="btn outline sm" id="s-st-propose" title="To do → ${esc(nameOf(bd.lanes[0]?.id))}, Done → ${esc(nameOf(doneLaneOf(bd)))} (shows only), In progress → ${esc(nameOf(workLaneOf(bd)))}">${ic("check")}Use the proposals (${need})</button>` : ""
        }</div>
        <p class="d">Choose the lane of each Jira status.</p>
        <div class="st-table" role="table" aria-label="Jira statuses and their lanes">${list.map(statusRow).join("")}</div></section>`;
    };
    const stepHelp = (s) => {
      if (s.action.startsWith("stage:")) {
        const st = (bd.stages || []).find((x) => `stage:${x.id}` === s.action);
        if (!st) return "The stage is gone.";
        return esc(WORKSPACES[st.workspace]?.short || "");
      }
      const a = cfg.actions.find((x) => x.id === s.action);
      if (a) {
        if (a.kind === "shell") return a.command.trim() ? `Runs <code>${esc(clip(a.command.trim().split("\n")[0], 90))}</code>` : "No command yet. Add it in Settings → Actions.";
        if (a.kind === "webhook") return a.url.trim() ? `Posts to <code>${esc(clip(a.url.trim(), 90))}</code>` : "No address yet. Add it in Settings → Actions.";
        return a.prompt.trim()
          ? `An agent with your prompt${a.readiness ? ". It says if the ticket is ready to implement" : ""}${a.postComment ? ". Its summary goes to Jira as a comment" : ""}.`
          : "No prompt yet. Add it in Settings → Actions.";
      }
      return (
        {
          startAgent: "Opens the start dialog. QA findings that wait go back to the agent.",
          startQa: "Starts the QA agent on the agent's branch.",
          openMr: snap.gitlab
            ? "The agent pushes, then the merge request opens and Jira gets its link."
            : "The agent pushes and opens the merge request.",
          comment: "",
          merge: snap.gitlab
            ? "When the merge request is approved and its pipeline passed, Prompt Factory merges it. A merge cannot be undone."
            : "Connect GitLab in Settings → Connections → GitLab: this step needs it.",
        }[s.action] || ""
      );
    };
    // "Then": where the card goes when an agent step ends. The implementation
    // and QA settings are of the board; they show in each step that uses them.
    const A = () => bd.automation;
    const placeSel = (f, from, label, places) => {
      const v = A()[f] || "";
      const opts = places
        .map(([p, n]) => {
          const t = p ? laneTarget(bd, p, from) : "";
          const now = p === "" ? "" : t ? ` · ${nameOf(t)}` : " · the card stays";
          return `<option value="${p}" ${v === p ? "selected" : ""}>${n}${esc(now)}</option>`;
        })
        .join("");
      const lanesOpts = optionsHtml(bd.lanes.map((x) => [x.id, esc(x.name)]), v);
      return `<div class="field"><label>${label}</label><select class="input" data-pipe="${f}"><optgroup label="Where the lanes are now">${opts}</optgroup><optgroup label="Always this lane">${lanesOpts}</optgroup></select></div>`;
    };
    const NEXT_P = [TO_NEXT, "The next lane"];
    const STAY_P = ["", "Stay in its lane"];
    const AGENT_P = [TO_AGENT, "Back to the agent"];
    const thenHtml = (l, s) => {
      if (s.action === "startAgent") {
        const t = bd.lanes.find((x) => x.id === laneTarget(bd, A().afterAgent, l.id));
        const note = !t
          ? "The card stays in this lane."
          : laneHas(t, "startQa")
            ? `QA starts in <b>${esc(t.name)}</b>.`
            : laneHas(t, "startAgent")
              ? `<b>${esc(t.name)}</b> starts the agent too. The card goes there, and the agent does not start again.`
              : `Then the steps of <b>${esc(t.name)}</b> run.`;
        return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><div class="row2">${placeSel("afterAgent", l.id, "When the agent finishes", [NEXT_P, STAY_P])}<div></div></div><p class="help">${note}</p></div>`;
      }
      if (s.action === "startQa") {
        const back = bd.lanes.find((x) => x.id === laneTarget(bd, A().afterFail, l.id));
        const failNote = !back
          ? "The card stays here, and the findings wait for you."
          : laneHas(back, "startAgent")
            ? `The findings go back to the agent in <b>${esc(back.name)}</b>.`
            : `<b>${esc(back.name)}</b> does not start the agent, so the findings wait for you there.`;
        return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><div class="row2">${placeSel("afterPass", l.id, "When QA passes", [NEXT_P, STAY_P])}${placeSel("afterFail", l.id, "When QA finds blockers", [AGENT_P, STAY_P, NEXT_P])}</div>
          <p class="help">A pass also adds a Jira comment with the QA summary. Stay in its lane keeps the ticket in its QA status for your QA team. ${failNote}</p>
          <div class="field inline"><label>Rounds before Prompt Factory asks you</label><input type="number" class="input rounds" min="1" max="9" data-pipe-rounds value="${A().maxRounds}"></div>
          <label class="check"><input type="checkbox" data-pipe-review ${A().reviewFindings !== false ? "checked" : ""}><span>Check blockers before they go back</span></label>
          <p class="help">The finding reviewer checks each blocker first.</p></div>`;
      }
      const stg = s.action.startsWith("stage:") && (bd.stages || []).find((x) => `stage:${x.id}` === s.action);
      if (stg) {
        return `<div class="then"><div class="then-h">${ic("arrowRight")}Then</div><p class="help" style="margin:0">${esc(outcomesLine(stg, bd))}</p>
          <div><button type="button" class="btn ghost xs" data-step-stage="${esc(stg.id)}">${ic("pencil")}Change the outcomes in Settings → Stages</button></div></div>`;
      }
      return "";
    };
    const stepHtml = (l, s, j) => {
      const info = stepInfo(s.action, cfg.actions, bd);
      const others = bd.lanes.filter((x) => x.id !== l.id && !s.from.includes(x.id));
      const fromChips = s.from
        .map((f) => `<span class="st-chip">${esc(nameOf(f))}<button type="button" data-from-del="${esc(f)}" aria-label="Remove ${esc(nameOf(f))}" title="Remove">${ic("x")}</button></span>`)
        .join("");
      const fromAdd = others.length
        ? `<select class="input st-add" data-from-add aria-label="Run step ${j + 1} only for cards from a lane"><option value="">${s.from.length ? "Add a lane…" : "Any lane"}</option>${optionsHtml(
            others.map((x) => [x.id, esc(x.name)])
          )}</select>`
        : "";
      const hint = stepHelp(s);
      const own = cfg.actions.find((x) => x.id === s.action);
      return `<li class="step" data-step="${j}">
        <div class="step-h"><span class="step-n">${j + 1}</span>${ic(info.icon)}<b class="step-name">${esc(info.name)}</b>${info.kind ? `<span class="badge">${esc(info.kind)}</span>` : ""}<span class="spacer"></span>
          ${own ? `<button type="button" class="btn ghost-muted xs" data-step-edit="${esc(own.id)}" title="Edit in Settings → Actions">${ic("pencil")}Edit</button>` : ""}
          <button type="button" class="btn ghost-muted icon-xs" data-step-mv="-1" ${j === 0 ? "disabled" : ""} aria-label="Move step ${j + 1} up" title="Run earlier">${ic("chevronUp")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-step-mv="1" ${j === l.actions.length - 1 ? "disabled" : ""} aria-label="Move step ${j + 1} down" title="Run later">${ic("chevronDown")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-step-del aria-label="Remove step ${j + 1}" title="Remove step">${ic("x")}</button></div>
        ${s.action === "merge" ? "" : `<div class="step-from"><span class="step-from-l">Only for cards from</span>${fromChips}${fromAdd}</div>`}
        ${s.action === "comment" ? `<textarea class="input" data-step-comment rows="2" placeholder="For example: Blocked. Waiting for the API team." aria-label="Comment text">${esc(s.comment || "")}</textarea>` : ""}
        ${hint ? `<p class="help">${hint}</p>` : ""}
        ${thenHtml(l, s)}
      </li>`;
    };
    const stepAdd = (l) => {
      const has = (id) => l.actions.some((s) => s.action === id);
      const builtins = optionsHtml(Object.entries(BUILTIN_STEPS).filter(([id]) => id === "comment" || !has(id)).map(([id, b]) => [id, esc(b.name)]));
      const own = optionsHtml(cfg.actions.map((a) => [a.id, `${esc(a.name)} (${esc(KINDS[a.kind]?.name || a.kind)})`]));
      const stages = optionsHtml((bd.stages || []).filter((st) => !has(`stage:${st.id}`)).map((st) => [`stage:${st.id}`, esc(st.name)]));
      return `<select class="input st-add step-add" data-step-add aria-label="Add a step to ${esc(l.name)}"><option value="">Add a step…</option><optgroup label="Built-in">${builtins}</optgroup>${
        stages ? `<optgroup label="Stages of this board">${stages}</optgroup>` : ""
      }${own ? `<optgroup label="Your actions">${own}</optgroup>` : ""}<option value="__newstage">New stage…</option><option value="__new">New action…</option></select>`;
    };
    const laneHtml = (l, i) => {
      const mine = allStatuses().filter((st) => laneOf(st) === l.id);
      const autoHere = mine.filter((st) => !owner(st.name));
      const free = statuses.filter((st) => !owner(st.name));
      const chips = l.statuses
        .map((k) => {
          const st = statuses.find((x) => x.name.toLowerCase() === k);
          const view = l.viewOnly.includes(k);
          return `<span class="st-chip ${view ? "view" : ""}" ${view ? 'title="Shows only. A move does not set it."' : ""}>${view ? ic("eye") : ""}${esc(st?.name || k)}<button type="button" data-st-del="${esc(k)}" aria-label="Remove ${esc(st?.name || k)}" title="Remove">${ic("x")}</button></span>`;
        })
        .join("");
      const add = free.length
        ? `<select class="input st-add" data-st-add aria-label="Add a Jira status to ${esc(l.name)}"><option value="">Add a status…</option>${optionsHtml(
            free.map((st) => [st.name.toLowerCase(), `${esc(st.name)} (${esc(whereNow(st))})`])
          )}</select>`
        : "";
      const sets = mine.filter((st) => l.statuses.includes(st.name.toLowerCase()) && !l.viewOnly.includes(st.name.toLowerCase()));
      const drops = optionsHtml(sets.map((st) => [st.name, esc(st.name)]), sets.find((st) => st.name.toLowerCase() === (l.dropStatus || "").toLowerCase())?.name);
      const missingDrop = l.dropStatus && !mine.some((st) => st.name.toLowerCase() === l.dropStatus.toLowerCase());
      return `<section class="lane-ed ${focusLane === l.id ? "focus" : ""}" data-lane="${esc(l.id)}" data-role="${laneRole(l, bd)}" aria-label="${esc(l.name)} lane">
        <div class="lane-ed-h">${ic(laneIcon(l, cfg.actions, bd))}<input class="input lane-name" data-f="name" value="${esc(l.name)}" aria-label="Lane name" spellcheck="false"><span class="spacer"></span>
          <button type="button" class="btn ghost-muted icon-xs" data-mv="-1" ${i === 0 ? "disabled" : ""} aria-label="Move ${esc(l.name)} up" title="Move up">${ic("chevronUp")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-mv="1" ${i === bd.lanes.length - 1 ? "disabled" : ""} aria-label="Move ${esc(l.name)} down" title="Move down">${ic("chevronDown")}</button>
          <button type="button" class="btn ghost-muted icon-xs" data-lane-del ${bd.lanes.length < 2 ? 'disabled title="A board keeps at least one lane"' : 'title="Delete lane"'} aria-label="Delete ${esc(l.name)}">${ic("trash")}</button></div>
        <div class="field"><label>Jira statuses</label><div class="st-chips">${chips}${add}${!chips && !add ? `<span class="hint">No statuses.</span>` : ""}</div>
          ${autoHere.length ? `<p class="help">Also here until you choose their lane: ${autoHere.map((st) => esc(st.name)).join(", ")}. A move does not set them.</p>` : ""}</div>
        <div class="row2">
          <div class="field"><label>A drop sets the status</label><select class="input" data-f="dropStatus"><option value="">Any status of this lane</option>${drops}${
            missingDrop ? `<option value="${esc(l.dropStatus)}" selected>${esc(l.dropStatus)}</option>` : ""
          }</select></div>
          <div class="field"><label title="Tickets with this label show in this lane, also when Jira has no status for it">Label <span class="hint">optional</span></label><input class="input mono" data-f="label" value="${esc(l.label || "")}" placeholder="none" spellcheck="false" autocomplete="off"></div>
        </div>
        ${l.label ? `<p class="help">Tickets with the label <code>${esc(l.label)}</code> show here.</p>` : ""}
        <div class="field"><label>When a card enters, in order</label>
          ${l.actions.length ? `<ol class="steps">${l.actions.map((st, j) => stepHtml(l, st, j)).join("")}</ol>` : `<p class="help steps-none">Nothing runs. Prompt Factory only changes the Jira status.</p>`}
          <div>${stepAdd(l)}</div></div>
      </section>`;
    };
    // The path of a card, as the lanes and their agent steps make it now.
    const flowHtml = () => {
      const tag = (l) => [laneHas(l, "startAgent") ? "agent" : "", laneHas(l, "startQa") ? "QA agent" : "", ...(l.actions || []).filter((x) => x.action.startsWith("stage:")).map((x) => stepInfo(x.action, cfg.actions, bd).name)].filter(Boolean);
      const chips = bd.lanes
        .map((l) => {
          const t = tag(l);
          return `<span class="chip ${laneHas(l, "startQa") ? "qa" : t.length ? "ag" : ""}">${esc(l.name)}${t.length ? `<small> · ${esc(t.join(", "))}</small>` : ""}</span>`;
        })
        .join(`<span class="arr">→</span>`);
      const qa = bd.lanes.find((l) => laneHas(l, "startQa"));
      const back = qa && bd.lanes.find((x) => x.id === laneTarget(bd, A().afterFail, qa.id));
      return `<div class="flow" aria-label="The lanes in order">${chips}${back ? `<span class="arr">QA blockers:</span><span class="chip ag">${esc(back.name)}</span>` : ""}</div>`;
    };
    // Draws the page again and keeps the focus on the same control (Tab from a
    // name or label field moves on as normal).
    const draw = () => {
      const keepY = main.scrollTop;
      const act = document.activeElement;
      const actLane = act?.closest?.("[data-lane]")?.dataset.lane;
      const actSel = act?.id ? `#${CSS.escape(act.id)}` : act?.dataset?.f ? `[data-f="${act.dataset.f}"]` : act?.matches?.("[data-st-add]") ? "[data-st-add]" : null;
      main.innerHTML = `<div><h3>Lanes</h3><p class="d">A drop on a lane sets its Jira status and runs its steps. Changes made in Jira run nothing.</p>
          ${err ? errorHtml(err, "Could not read the statuses from Jira") : ""}</div>
        ${statusTable()}
        ${flowHtml()}
        <div class="lanes-ed">${bd.lanes.map(laneHtml).join("")}</div>
        <div><button type="button" class="btn outline sm" id="s-lane-add">${ic("plus")}Add lane</button></div>`;
      main.scrollTop = keepY;
      if (actSel && main.contains(act) === false) {
        const scope = actLane ? main.querySelector(`[data-lane="${CSS.escape(actLane)}"]`) : main;
        scope?.querySelector(actSel)?.focus({ preventScroll: true });
      }
    };
    draw();
    if (focusLane) {
      const el = main.querySelector(`[data-lane="${CSS.escape(focusLane)}"]`);
      el?.scrollIntoView({ block: "center" });
      const name = el?.querySelector(".lane-name");
      name?.focus();
      if (bd.lanes.find((l) => l.id === focusLane)?.name === "New lane") name?.select();
      focusLane = null;
    }
    const laneAt = (el) => bd.lanes.find((l) => l.id === el.closest("[data-lane]")?.dataset.lane);
    const stepAt = (el) => {
      const li = el.closest("[data-step]");
      return li ? laneAt(el)?.actions[Number(li.dataset.step)] : null;
    };
    // After a redraw: focus the same control of the same lane (and step).
    // Returns undefined when no such control is left (the caller can try another).
    const refocus = (l, sel, j = null) => {
      const el = main.querySelector(`[data-lane="${CSS.escape(l.id)}"] ${j == null ? "" : `[data-step="${j}"] `}${sel}`);
      el?.focus({ preventScroll: true });
      return el ? true : undefined;
    };
    main.oninput = (e) => {
      const l = laneAt(e.target);
      const f = e.target.dataset.f;
      if (l && (f === "name" || f === "label")) l[f] = e.target.value;
      if (e.target.matches("[data-step-comment]")) stepAt(e.target).comment = e.target.value;
    };
    main.onchange = (e) => {
      const t = e.target;
      if (t.matches("[data-pipe-review]")) return (A().reviewFindings = t.checked);
      if (t.matches("[data-pipe-rounds]")) return (A().maxRounds = Math.max(1, Math.min(9, parseInt(t.value, 10) || 1)));
      if (t.dataset.pipe) {
        A()[t.dataset.pipe] = t.value;
        touched = true;
        // The notes and the "· lane" names change with the choice.
        const l = laneAt(t);
        const j = Number(t.closest("[data-step]")?.dataset.step);
        draw();
        return l && refocus(l, `[data-pipe="${t.dataset.pipe}"]`, j);
      }
      const row = t.closest("[data-st]");
      if (row) {
        const k = row.dataset.st;
        if (t.matches("[data-st-lane]") && t.value) placeStatus(k, t.value);
        if (t.matches("[data-st-set]")) {
          const x = owner(k);
          if (x) x.viewOnly = t.checked ? x.viewOnly.filter((v) => v !== k) : [...x.viewOnly, k];
          if (x && !t.checked && (x.dropStatus || "").toLowerCase() === k) x.dropStatus = "";
        }
        const sel = t.matches("[data-st-set]") ? "[data-st-set]" : "[data-st-lane]";
        draw();
        main.querySelector(`[data-st="${CSS.escape(k)}"] ${sel}`)?.focus({ preventScroll: true });
        return;
      }
      const l = laneAt(t);
      if (!l) return;
      if (t.dataset.f === "dropStatus") l.dropStatus = t.value;
      else if (t.matches("[data-step-add]") && t.value) {
        if (t.value === "__newstage") {
          const st = newStage();
          l.actions.push({ action: `stage:${st.id}`, from: [], comment: "" });
          focusStage = st.id;
          return show("stages");
        }
        if (t.value === "__new") {
          const a = newAction();
          l.actions.push({ action: a.id, from: [], comment: "" });
          focusAction = a.id;
          return show("actions");
        }
        if (t.value === "merge") {
          // Merges cannot be undone: ask first.
          const lane = l;
          t.value = "";
          confirmDialog({
            title: "Merge when approved?",
            text: `Approved merge requests in ${lane.name} merge with no question when the pipeline passes. A merge cannot be undone.`,
            ok: "Add the step",
          }).then((yes) => {
            if (!yes) return;
            lane.actions.push({ action: "merge", from: [], comment: "" });
            draw();
          });
          return;
        }
        l.actions.push({ action: t.value, from: [], comment: "" });
        draw();
        if (t.value === "comment") refocus(l, "[data-step-comment]", l.actions.length - 1);
        else refocus(l, "[data-step-add]");
      } else if (t.matches("[data-from-add]") && t.value) {
        const j = Number(t.closest("[data-step]").dataset.step);
        l.actions[j].from.push(t.value);
        draw();
        refocus(l, "[data-from-add]", j);
      } else if (t.matches("[data-st-add]") && t.value) {
        placeStatus(t.value, l.id);
        draw();
        main.querySelector(`[data-lane="${CSS.escape(l.id)}"] [data-st-add]`)?.focus();
      }
    };
    main.onclick = async (e) => {
      if (e.target.closest("#s-st-propose")) {
        for (const st of unplaced()) placeStatus(st.name.toLowerCase(), categoryLane(st) || "__none");
        touched = true;
        draw();
        return main.querySelector(".st-map h3")?.scrollIntoView({ block: "nearest" });
      }
      if (e.target.closest("#s-lane-add")) {
        addLane = true;
        touched = true;
        return showBoard();
      }
      const b = e.target.closest("button");
      const l = b && laneAt(b);
      if (!l) return;
      const i = bd.lanes.indexOf(l);
      touched = true;
      const li = b.closest("[data-step]");
      const j = li ? Number(li.dataset.step) : -1;
      if (b.dataset.stepEdit) {
        focusAction = b.dataset.stepEdit;
        return show("actions");
      } else if (b.dataset.stepStage) {
        focusStage = b.dataset.stepStage;
        return show("stages");
      } else if (b.dataset.fromDel) {
        l.actions[j].from = l.actions[j].from.filter((f) => f !== b.dataset.fromDel);
        draw();
        refocus(l, "[data-from-add]", j);
      } else if (b.dataset.stepMv) {
        const k = j + Number(b.dataset.stepMv);
        if (k < 0 || k >= l.actions.length) return;
        [l.actions[j], l.actions[k]] = [l.actions[k], l.actions[j]];
        draw();
        refocus(l, `[data-step-mv="${b.dataset.stepMv}"]:not(:disabled)`, k) ?? refocus(l, "[data-step-mv]:not(:disabled)", k);
      } else if (b.matches("[data-step-del]")) {
        l.actions.splice(j, 1);
        draw();
        refocus(l, "[data-step-add]");
      } else if (b.dataset.stDel) {
        l.statuses = l.statuses.filter((k) => k !== b.dataset.stDel);
        l.viewOnly = l.viewOnly.filter((k) => k !== b.dataset.stDel);
        if (l.dropStatus.toLowerCase() === b.dataset.stDel) l.dropStatus = "";
        draw();
      } else if (b.dataset.mv) {
        const j = i + Number(b.dataset.mv);
        if (j < 0 || j >= bd.lanes.length) return;
        [bd.lanes[i], bd.lanes[j]] = [bd.lanes[j], bd.lanes[i]];
        draw();
        main.querySelector(`[data-lane="${CSS.escape(l.id)}"] [data-mv="${b.dataset.mv}"]:not(:disabled)`)?.focus();
      } else if (b.matches("[data-lane-del]")) {
        if (bd.lanes.length < 2) return;
        if (!(await confirmDialog({ title: `Delete the ${l.name} lane?`, text: `${LANE_DEL_TEXT} This happens when you save.`, ok: "Delete lane", danger: true }))) return;
        bd.lanes.splice(i, 1);
        for (const f of ["afterAgent", "afterPass", "afterFail"]) if (A()[f] === l.id) A()[f] = "";
        for (const x of bd.lanes) for (const st of x.actions) st.from = st.from.filter((f) => f !== l.id);
        draw();
      }
    };
  }

  function newAction() {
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
    touched = true;
    return a;
  }

  /**
   * Settings → Actions: the user's own actions. A lane runs them when a card
   * enters (Settings → Board); the ticket panel's ⋯ menu runs them by hand.
   */
  async function showActions() {
    const info = await load(invoke("action_info"));
    if (!info || tab !== "actions") return;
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
        const saved = info.secrets.includes(a.id);
        const typed = secrets[a.id];
        body = `<div class="field"><label>Address</label><input class="input mono" data-af="url" value="${esc(a.url)}" placeholder="https://hooks.example.com/prompt-factory" spellcheck="false" autocomplete="off"></div>
          <div class="field">${labelRow('Body <span class="hint">optional JSON</span>', "webhook", "Insert a placeholder…")}<textarea class="input mono" data-af="body" rows="5" spellcheck="false" placeholder='Empty: the default JSON. For example: {"text": "{{key}} entered {{lane}}"}'>${esc(a.body)}</textarea>
            <p class="help">Sent as a POST. Any answer other than 2xx means failed.</p></div>
          <div class="row2"><div class="field"><label>Secret header <span class="hint">optional</span></label><input class="input mono" data-af="secretHeader" value="${esc(a.secretHeader)}" placeholder="Authorization" spellcheck="false" autocomplete="off"></div>
            <div class="field"><label>Header value</label><input class="input mono" type="password" data-secret value="${esc(typed ?? "")}" placeholder="${
              typed === "" ? "Deleted on Save" : saved ? "Saved in the keyring. Type to change." : "Not saved"
            }" ${a.secretHeader ? "" : "disabled"} spellcheck="false" autocomplete="off"></div></div>
          ${whTestHtml(a)}`;
      }
      return `<section class="lane-ed act-ed ${focusAction === a.id ? "focus" : ""}" data-act-id="${esc(a.id)}" aria-label="${esc(a.name)} action">
        <div class="lane-ed-h">${ic(KINDS[a.kind]?.icon || "zap")}<input class="input lane-name" data-af="name" value="${esc(a.name)}" aria-label="Action name" spellcheck="false">
          <span class="spacer"></span><span class="hint used">${used.length ? `Runs in ${used.map((l) => esc(l.name)).join(", ")}` : "In no lane yet"}</span>
          <button type="button" class="btn ghost-muted icon-xs" data-act-del aria-label="Delete ${esc(a.name)}" title="Delete action">${ic("trash")}</button></div>
        ${seg}${body}
      </section>`;
    };
    const draw = () => {
      collect();
      pickers.actions = {};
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
        pickers.actions[a.id] = pick(box, a.harness);
      }
    };
    draw();
    if (focusAction) {
      const el = main.querySelector(`[data-act-id="${CSS.escape(focusAction)}"]`);
      el?.scrollIntoView({ block: "nearest" });
      const name = el?.querySelector('[data-af="name"]');
      name?.focus();
      if (cfg.actions.find((x) => x.id === focusAction)?.name === "New action") name?.select();
      focusAction = null;
    }
    const actAt = (el) => cfg.actions.find((x) => x.id === el.closest("[data-act-id]")?.dataset.actId);
    const field = (a, f) => main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-af="${f}"]`);
    main.oninput = (e) => {
      const t = e.target;
      const a = actAt(t);
      if (!a) return;
      if (t.matches("[data-secret]")) {
        secrets[a.id] = t.value;
        return;
      }
      const f = t.dataset.af;
      if (!f) return;
      if (f === "postComment" || f === "readiness" || f === "newThread") a[f] = t.checked;
      else if (f === "timeoutMinutes") a.timeoutMinutes = Math.max(1, Math.min(240, parseInt(t.value, 10) || 10));
      else a[f] = t.value;
      if (f === "secretHeader") {
        const v = main.querySelector(`[data-act-id="${CSS.escape(a.id)}"] [data-secret]`);
        if (v) v.disabled = !t.value.trim();
      }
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
        focusAction = newAction().id;
        return showActions();
      }
      const b = e.target.closest("button");
      const a = b && actAt(b);
      if (!a) return;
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
        touched = true;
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
        touched = true;
        draw();
      }
    };
  }

  /** Settings → App → Web access: serve the board to browsers, and MCP to bots. Applies at once. Not shown in a browser. */
  async function showWeb() {
    let st = await invoke("web_status");
    const ADDR = { "127.0.0.1": "This computer only", "0.0.0.0": "All networks of this computer" };
    const render = (err = "") => {
      if (tab !== "web") return;
      const addrOpts = { ...ADDR, ...(ADDR[st.address] ? {} : { [st.address]: st.address }) };
      const link = (u) => `${u}?token=${st.token}`;
      const mcpConfig = (u) =>
        JSON.stringify({ mcpServers: { "prompt-factory": { type: "http", url: `${u}mcp`, headers: { Authorization: `Bearer ${st.mcpToken}` } } } }, null, 2);
      // The default board and lane of bots: the saved ones, else the first.
      const mb = boardById(st.mcpBoard) || boards()[0];
      const ml = mb?.lanes.find((l) => l.id === st.mcpLane) || mb?.lanes[0];
      const calls = st.mcpCalls || {};
      const n = calls.bots?.length || 0;
      const callText = calls.last
        ? `${n === 1 ? "1 bot" : `${n} bots`} called in the last 24 hours. Last call ${ago(calls.last)} ago, by ${esc(calls.lastBot)}.`
        : "No bot has called since Prompt Factory started.";
      let state = "";
      if (st.running && st.enabled) {
        state += `<div><h3>Open it in a browser</h3><p class="d">${st.clients === 1 ? "1 browser page is open." : `${st.clients} browser pages are open.`} The access link signs the browser in once; then the plain address works.</p>
          <ul class="web-urls">${st.urls
            .map(
              (u) => `<li><span class="mono">${esc(u)}</span><button class="btn outline sm" data-web-copy="${esc(link(u))}">${ic("copy")}Copy access link</button></li>`
            )
            .join("")}</ul>
          <div class="gap-top"><button class="btn outline sm" id="w-token">${ic("rotate")}New token</button></div>
          <p class="help gap-top-sm">A new token signs out all browsers. Use it when a link went to the wrong person.</p></div>`;
      }
      if (st.running && st.mcp) {
        state += `<div class="mcp-box"><h3>${ic("bot")}MCP</h3><p class="d">A bot or AI agent adds tasks to your boards and follows them. It cannot change your settings.</p>
          <ul class="web-urls">${st.urls
            .map(
              (u) => `<li><span class="mono">${esc(u)}mcp</span><button class="btn outline sm" data-mcp-copy="${esc(mcpConfig(u))}">${ic("copy")}Copy MCP config</button></li>`
            )
            .join("")}</ul>
          <div class="row2 gap-top">
            <div class="field"><label for="w-mb">New tasks go to</label><select class="input" id="w-mb">${optionsHtml(
              boards().map((b) => [b.id, esc(b.name)]),
              mb?.id || ""
            )}</select></div>
            <div class="field"><label for="w-ml">Lane</label><select class="input" id="w-ml">${optionsHtml(
              (mb?.lanes || []).map((l) => [l.id, esc(l.name)]),
              ml?.id || ""
            )}</select></div>
          </div>
          <p class="help gap-top-sm">When the bot names no board or lane. A task in Autopilot's lane starts an agent.</p>
          <p class="help gap-top">${callText}</p>
          <div class="gap-top"><button class="btn outline sm" id="w-mcp-token">${ic("rotate")}New MCP token</button></div>
          <p class="help gap-top-sm">A new token stops all bots until you give them the new config.</p></div>`;
      }
      if (st.error && (st.enabled || st.mcp)) state = errorHtml(st.error, "The web server did not start");
      main.innerHTML = `
        <div><h3>Web access</h3><p class="d">Open the board in a browser on another computer or a phone, or let bots add tasks. This window must stay open.</p>
          <div class="alert warning">${ic("alert")}<div class="alert-body"><b>The access link gives full control</b>A person with the link can do all that you can do here. The connection is plain HTTP: use it only on a network that you trust, or through a VPN.</div></div></div>
        <div class="stack">
          <label class="check"><input type="checkbox" id="w-on" ${st.enabled ? "checked" : ""}><span>Serve the board to browsers</span></label>
          <label class="check"><input type="checkbox" id="w-mcp" ${st.mcp ? "checked" : ""}><span>Accept MCP connections from bots and agents</span></label>
          <div class="row2">
            <div class="field"><label for="w-addr">Who can connect</label><select class="input" id="w-addr">${optionsHtml(
              Object.entries(addrOpts).map(([v, l]) => [v, esc(l)]),
              st.address
            )}</select></div>
            <div class="field"><label for="w-port">Port</label><input class="input mono" id="w-port" type="number" min="1024" max="65535" value="${st.port}"></div>
          </div>
          ${err ? errorHtml(err, "Could not change web access") : ""}
        </div>
        ${state}`;
      const apply = async (e) => {
        const port = Number($("#w-port", main).value);
        const boardSel = $("#w-mb", main);
        // A new default board: its first lane.
        const mcpBoard = boardSel ? boardSel.value : st.mcpBoard;
        const mcpLane = e?.target === boardSel ? "" : $("#w-ml", main)?.value ?? st.mcpLane;
        try {
          st = await invoke("set_web", { enabled: $("#w-on", main).checked, address: $("#w-addr", main).value, port, mcp: $("#w-mcp", main).checked, mcpBoard, mcpLane });
          render();
        } catch (e) {
          render(String(e));
        }
      };
      for (const id of ["#w-on", "#w-mcp", "#w-addr", "#w-port", "#w-mb", "#w-ml"]) $(id, main)?.addEventListener("change", apply);
      main.querySelectorAll("[data-web-copy]").forEach((b) => (b.onclick = () => copyText(b.dataset.webCopy, "Access link copied")));
      main.querySelectorAll("[data-mcp-copy]").forEach((b) => (b.onclick = () => copyText(b.dataset.mcpCopy, "MCP config copied")));
      const tk = $("#w-token", main);
      if (tk)
        tk.onclick = async () => {
          if (!(await confirmDialog({ title: "Make a new token?", text: "All browsers must sign in again with the new access link.", ok: "New token", danger: true }))) return;
          st = await invoke("new_web_token");
          render();
          toast("New token made", "Copy the new access link for each browser.", "good");
        };
      const mt = $("#w-mcp-token", main);
      if (mt)
        mt.onclick = async () => {
          if (!(await confirmDialog({ title: "Make a new MCP token?", text: "All bots stop until you give them the new MCP config.", ok: "New MCP token", danger: true }))) return;
          st = await invoke("new_mcp_token");
          render();
          toast("New MCP token made", "Copy the new MCP config for each bot.", "good");
        };
    };
    render();
  }

  /**
   * Settings → App → Appearance: T3 Code's appearance choices where Prompt Factory has
   * the surface for them, and the compact view. Each change shows at once;
   * Discard, or leaving Settings without Save, puts the saved appearance back (closeSettings).
   */
  async function showAppearance() {
    cfg.appearance = { ...APPEARANCE, ...(cfg.appearance || {}) };
    const a = cfg.appearance;
    ui.appearanceDraft = a;
    await syncTheme(true);
    if (tab !== "appearance") return;
    const list = ui.themeList || { themes: [], userDir: "" };
    const good = list.themes.filter((t) => t.data);
    const bad = list.themes.filter((t) => !t.data);
    const t3 = ui.t3Theme || {};
    const sysDark = !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;
    const stock = good.find((t) => t.id === "t3-code");
    const base = stock ? (dark) => (dark ? stock.data.variants?.dark : stock.data.colors) : null;
    // A colour for an inline style: only colour characters, so a theme file cannot add CSS.
    const col = (v) => (typeof v === "string" && /^[#a-z0-9().,%\s/-]{1,80}$/i.test(v) ? v : "transparent");
    const prev = (c) =>
      `<span class="sb" style="background:${col(c.sidebar || c.surface)}"></span><span class="pane" style="background:${col(c.canvas)}"><span class="ln" style="width:70%;background:${col(c.text)}"></span><span class="ln" style="width:48%;background:${col(c.textMuted)}"></span><span class="ln" style="width:58%;background:${col(c.border)}"></span></span><span class="pill" style="background:${col(c.accent)}"></span>`;
    const t3Pal = Theme.resolve({ theme: "" }, t3, good);
    const t3Name = (() => {
      const id = String(t3.id || "");
      const hit = good.find((t) => t.id === id.replace(/^t3-(?!code|chat)/, "")) || (["system", "light", "dark", ""].includes(id) ? stock : null);
      return t3.file?.name || hit?.name || id || "T3 Code";
    })();
    const card = (id, name, sub, pal) =>
      `<button type="button" class="th-card ${a.theme === id ? "on" : ""}" data-theme-id="${esc(id)}" aria-pressed="${a.theme === id}">
        <span class="th-prev" aria-hidden="true">${pal ? prev(pal.colors) : ""}</span>
        <span class="th-name"><b>${esc(name)}</b><span>${esc(sub)}</span></span></button>`;
    const kinds = (t) => (t.data.variants?.dark ? "Light, dark" : t.data.appearance === "light" ? "Light" : t.data.canvas ? (t.data.appearance === "light" ? "Light" : "Dark") : "Light");
    const group = (source, title) => {
      const items = good.filter((t) => t.source === source);
      if (!items.length) return "";
      const wantDark = a.mode === "dark" || (a.mode !== "light" && sysDark);
      return `<div class="ap-group">${title}</div><div class="th-grid">${items.map((t) => card(t.id, t.name, kinds(t), Theme.palette(t.data, wantDark, base))).join("")}</div>`;
    };
    const chosen = good.find((t) => t.id === a.theme);
    const twoModes = chosen ? !!chosen.data.variants?.dark : false;
    const modeNote = !a.theme ? "Prompt Factory uses T3 Code's light or dark choice." : twoModes ? "For themes that have a light and a dark palette." : `${chosen?.name || "This theme"} has one palette.`;
    const seg = (key, opts, disabled = false) =>
      `<div class="seg" role="radiogroup">${opts.map(([v, l]) => `<button type="button" role="radio" data-ap="${key}" data-v="${v}" class="${a[key] === v ? "on" : ""}" aria-checked="${a[key] === v}" ${disabled ? "disabled" : ""}>${l}</button>`).join("")}</div>`;
    const range = (key, min, max, step, unit) =>
      `<output class="ap-out" id="ap-${key}-out">${a[key]}${unit}</output><input type="range" class="ap-range" data-ap="${key}" data-unit="${unit}" min="${min}" max="${max}" step="${step}" value="${a[key]}" aria-label="${key}">`;
    const row = (title, help, ctl) => `<div class="ap-row"><div><b>${title}</b>${help ? `<p class="help">${help}</p>` : ""}</div><div class="ap-ctl">${ctl}</div></div>`;
    const fontHint = (theirs, stockName) => (theirs ? `T3 Code: ${theirs}` : stockName);

    main.innerHTML = `
      <div><h3>Theme</h3>
        <div class="ap-group">T3 Code</div>
        <div class="th-grid">${card("", "Same as T3 Code", t3Name, t3Pal)}</div>
        ${group("handoff", "Prompt Factory")}${group("user", "Your themes")}${group("t3", "From T3 Code")}
        ${bad.length ? `<ul class="th-bad">${bad.map((t) => `<li><b>${esc(t.id)}.json</b>: ${esc(t.error)}</li>`).join("")}</ul>` : ""}
        <div class="th-acts">${WEB ? "" : `<button type="button" class="btn outline sm" id="ap-folder">${ic("folder")}Open themes folder</button>`}<button type="button" class="btn ghost-muted sm" id="ap-reload">${ic("rotate")}Read the files again</button></div>
        <p class="help">Add a theme: put a <code>.json</code> file in <code>${esc(list.userDir || "~/.config/handoff/themes")}</code>. T3 Code theme files also work.</p></div>
      <div class="ap-rows">
        ${row("Mode", modeNote, seg("mode", [["system", "System"], ["light", "Light"], ["dark", "Dark"]], !a.theme || !twoModes))}
        ${row("Contrast", "The contrast of borders and muted text.", range("contrast", 50, 200, 5, "%"))}
      </div>
      <div><h3>Layout</h3>
        <div class="ap-rows">
        ${row("Compact view", "Smaller text and controls, so more of the board fits.", `<input type="checkbox" class="switch" data-ap="compact" aria-label="Compact view" ${a.compact ? "checked" : ""}>`)}
        ${row("Panel animation", "How long the ticket panel and dialogs take to open. 0 turns it off.", range("panelAnimationMs", 0, 400, 20, " ms"))}
        </div></div>
      <div><h3>Text</h3>
        <div class="ap-rows">
        ${row("Interface font", "Everything outside code. Empty: T3 Code's font.", `<input class="input" data-ap="fontSans" value="${esc(a.fontSans)}" placeholder="${esc(fontHint(t3.fontSans, "Inter"))}" spellcheck="false" autocomplete="off" aria-label="Interface font">`)}
        ${row("Interface size", WEB ? "In the desktop app. In a browser, use the browser's zoom." : "16 is the normal size. The whole window grows or shrinks.", range("fontSize", 12, 20, 1, " px"))}
        ${row("Code font", "Ticket keys, branches, paths and code. Empty: T3 Code's font.", `<input class="input" data-ap="fontMono" value="${esc(a.fontMono)}" placeholder="${esc(fontHint(t3.fontMono, "JetBrains Mono"))}" spellcheck="false" autocomplete="off" aria-label="Code font">`)}
        ${row("Code size", "13 is the normal size.", range("fontSizeMono", 10, 18, 1, " px"))}
        ${row("Font smoothing", "Thinner text. It changes the text on macOS only.", `<input type="checkbox" class="switch" data-ap="fontSmoothing" aria-label="Font smoothing" ${a.fontSmoothing ? "checked" : ""}>`)}
        ${row("Timestamp format", "The time in the timeline and the comments.", `<select class="input" data-ap="timestampFormat" aria-label="Timestamp format">${optionsHtml([["locale", "System default"], ["12-hour", "12-hour"], ["24-hour", "24-hour"]], a.timestampFormat)}</select>`)}
        </div>
        <div class="th-acts"><button type="button" class="btn ghost-muted sm" id="ap-reset">${ic("rotate")}Reset all to default</button></div></div>`;

    const redraw = () => {
      const y = main.scrollTop;
      showAppearance().then(() => (main.scrollTop = y));
    };
    main.onclick = (e) => {
      // Not [data-theme]: <html> has that attribute too (theme.js).
      const th = e.target.closest(".th-card");
      if (th) {
        touched = true;
        a.theme = th.dataset.themeId;
        applyAppearance();
        return redraw();
      }
      const b = e.target.closest("button[data-ap]");
      if (b && !b.disabled) {
        touched = true;
        a[b.dataset.ap] = b.dataset.v;
        applyAppearance();
        return redraw();
      }
      if (e.target.closest("#ap-folder")) return invoke("open_themes_folder").catch((err) => toast("Could not open the themes folder", err, "error"));
      if (e.target.closest("#ap-reload")) return redraw();
      if (e.target.closest("#ap-reset")) {
        touched = true;
        Object.assign(a, APPEARANCE);
        applyAppearance();
        return redraw();
      }
    };
    main.oninput = (e) => {
      const el = e.target.closest("[data-ap]");
      if (!el || el.tagName === "BUTTON") return;
      const key = el.dataset.ap;
      if (el.type === "checkbox") a[key] = el.checked;
      else if (el.type === "range") {
        a[key] = Number(el.value);
        const out = $(`#ap-${key}-out`, main);
        if (out) out.textContent = `${el.value}${el.dataset.unit || ""}`;
      } else a[key] = el.value;
      applyAppearance();
    };
    main.onchange = main.oninput;
  }

  /** Settings → Connections → Git: the branch prefix and the attribution switch. */
  function showGit() {
    cfg.git ||= { branchPrefix: "factory/", attribution: false };
    const t = snap.tickets?.[0] || { key: "PAY-12", summary: "Fix refund retries" };
    main.innerHTML = `
      <div><h3>Branch names</h3>
        <div class="field"><label for="s-prefix">Branch prefix</label><input class="input mono" id="s-prefix" value="${esc(cfg.git.branchPrefix)}" placeholder="No prefix" spellcheck="false" autocomplete="off">
          <p class="help">Next branch: <code id="s-prefix-ex"></code>. Leave it empty for no prefix. A prefix that ends in a letter or a digit gets a <code>/</code>. Branches that exist keep their names.</p></div></div>
      <div><h3>Attribution</h3><p class="d">Credit lines that say Prompt Factory or an agent made the work.</p>
        <label class="check"><input type="checkbox" id="s-attr" ${cfg.git.attribution ? "checked" : ""}><span>Add attribution</span></label>
        <p class="help after-check">Off: no credit lines in Jira comments, merge requests or commits (for example <code>Co-Authored-By</code>).</p></div>`;
    const box = $("#s-prefix", main);
    const ex = () => ($("#s-prefix-ex", main).textContent = branchName(box.value, t.key, t.summary));
    box.addEventListener("input", () => {
      cfg.git.branchPrefix = box.value;
      ex();
    });
    $("#s-attr", main).addEventListener("change", (e) => (cfg.git.attribution = e.target.checked));
    ex();
  }

  function showGitLab() {
    const g = snap.gitlab;
    if (g) {
      main.innerHTML = `<div><h3>GitLab</h3><p class="d">${
        g.user ? `Signed in as <b>${esc(g.user.name || g.user.username)}</b> (@${esc(g.user.username)})` : "Connected"
      } on <span class="mono">${esc(g.url)}</span>.</p>
        ${g.error ? errorHtml(g.error, "GitLab does not answer") : ""}
        <button class="btn outline sm" id="s-gl-off">Disconnect and delete the token</button></div>
        <div><h3>What Prompt Factory does with it</h3><p class="d">The lane step "Open a merge request" opens one when QA passes. Cards show its pipeline and approvals.</p></div>`;
      $("#s-gl-off", main).onclick = async () => {
        if (!(await confirmDialog({ title: "Disconnect GitLab?", text: "Prompt Factory deletes the saved token and stops reading merge requests.", ok: "Disconnect", danger: true }))) return;
        applySnapshot(await invoke("disconnect_gitlab"));
        if (tab === "gitlab") showGitLab();
      };
      return;
    }
    main.innerHTML = `<div><h3>GitLab</h3><p class="d">Connect GitLab to open merge requests and see their pipelines.</p>
      <div class="stack">
        <div class="field"><label>GitLab URL</label><input class="input mono" id="s-gl-url" value="${esc(snap.config.gitlab?.url || "https://gitlab.com")}" spellcheck="false" autocomplete="off"></div>
        <div class="field"><label>Access token</label><input class="input mono" id="s-gl-token" type="password" spellcheck="false" autocomplete="off">
          <p class="help">A personal access token with the <code>api</code> scope. Make one in GitLab under Preferences → Access tokens. Prompt Factory keeps it in ${secretHome()}.</p></div>
        <div><button class="btn primary sm" id="s-gl-on">${ic("link")}Connect</button></div>
        <div id="s-gl-err" class="alert error hidden"></div>
      </div></div>`;
    $("#s-gl-on", main).onclick = () =>
      busy($("#s-gl-on", main), "Connecting…", $("#s-gl-err", main), async () => {
        applySnapshot(await invoke("connect_gitlab", { url: $("#s-gl-url", main).value, token: $("#s-gl-token", main).value }));
        toast("GitLab connected");
        if (tab === "gitlab") showGitLab();
      });
  }

  $("#s-board", spage).addEventListener("change", (e) => {
    collect();
    pickers = {};
    bd = cfg.boards.find((b) => b.id === e.target.value) || cfg.boards[0];
    if (pageOf(tab).board) show(tab);
  });
  // A page opens at its first part; a tab at the top opens another part.
  const go = (part) => {
    collect();
    pickers = {};
    show(part);
  };
  $("#s-side", spage).addEventListener("click", (e) => {
    const b = e.target.closest("[data-tab]");
    if (!b) return;
    spage.classList.remove("at-menu");
    go(PAGES.find((p) => p.id === b.dataset.tab).parts[0][0]);
  });
  ui.settingsGo = (part) => PAGES.some((p) => p.parts.some(([id]) => id === part)) && go(part);
  $("#s-parts", spage).addEventListener("click", (e) => {
    const b = e.target.closest("[data-part]");
    if (b) go(b.dataset.part);
  });
  $("#s-save", spage).onclick = () => busy($("#s-save", spage), "Saving…", $("#s-err", spage), save, "Could not save the settings");
  // A new address, so the Back button of a browser closes Settings.
  if (!location.hash.startsWith("#settings")) history.pushState(history.state, "", `#settings/${tab}`);
  await show(tab);
  (atMenu && spage.matches(".at-menu") && getComputedStyle($("#s-menu", spage)).display !== "none" ? $("#s-side button[data-tab]", spage) : $("#s-title", spage))?.focus({ preventScroll: true });
}

/** The same name as `prompts::branch_name` in Rust, for the preview in Settings → Connections → Git. */
function branchName(prefix, key, summary) {
  let p = "";
  for (const ch of prefix.trim()) {
    const c = /[A-Za-z0-9\-_./]/.test(ch) ? ch : "-";
    if ((c === "/" && p.endsWith("/")) || (c === "." && p.endsWith("."))) continue;
    p += c;
  }
  p = p.replace(/^[/.-]+/, "").replaceAll("/.", "/");
  if (/[A-Za-z0-9]$/.test(p)) p += "/";
  let slug = "";
  for (const ch of summary.toLowerCase()) {
    if (/[a-z0-9]/.test(ch)) slug += ch;
    else if (slug && !slug.endsWith("-")) slug += "-";
    if (slug.length >= 40) break;
  }
  slug = slug.replace(/^-+|-+$/g, "");
  const k = key.toLowerCase();
  return slug ? `${p}${k}-${slug}` : `${p}${k}`;
}

// ------------------------------------------------------------ boot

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
