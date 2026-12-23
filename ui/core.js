"use strict";
// The start of the UI: the backend calls, the boards, lanes and their roles, and the view
// state.

/** True in a browser (Settings → App → Web access), false in the Prompt Factory window. */
const WEB = !window.__TAURI__;
const T = window.__TAURI__ || webBridge();
/**
 * Debug mode (`prompt-factory --debug`): boot() fills this from debug_info. Then each
 * command, its time and its error, and each UI error go to the Prompt Factory log.
 */
let DEBUG = null;
// Frequent calls that say nothing about a problem when they work.
const QUIET_CMDS = new Set(["get_state"]);
// Commands about a card or a setting of one board. They act on the board the
// viewer looks at, unless the call names another board.
const BOARD_CMDS = new Set(["move_ticket", "retry_hold", "status_moves", "set_jira_status", "set_status_sync", "autopilot_pause", "draft_dispatch", "order_cards", "start_agent"]);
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
        toast("Lost the connection to Prompt Factory", "The page tries again. Prompt Factory must run on its computer.", "warn");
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
  return list.find((b) => b.id === ui.board) || list[0] || { id: "", name: "Board", icon: "kanban", lanes: DEFAULT_LANES, automation: {}, autopilot: {} };
}
const boardById = (id) => boards().find((b) => b.id === id) || null;
/** Opens a board. The open ticket panel closes when its ticket is not on that board. */
function setBoard(id) {
  if (!boardById(id) || id === curBoard().id) return;
  ui.board = id;
  store.set("board", id);
  ui.project = "all";
  ui.laneMenu = null;
  ui.picked.clear();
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
/** The Jira status that a move into lane `l` sets, for a text ("" = none). Same order as pick_transition in engine/lanes.rs. */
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
  /** Answers the user types to a readiness check's questions: { [action run id]: [text] }. */
  answers: {},
  /** "Also add my answers to Jira", per action run id. */
  answersToJira: {},
  // Effect items the user unticked: "runId:effectId" → Set of item indexes.
  fxOff: {},
  /** Review comments, by ticket: what the user ticked, and the note for the agent (ui/reviews.js). */
  reviews: {},
  /** The finding the user dismisses now: { key, i, text }. */
  dismiss: null,
  project: "all",
  search: "",
  drawerKey: null,
  drawerTab: "agent",
  drag: null,
  /** The selected cards (ui/many.js): keys, the last one that the user took, the open Move to menu, and the text while the bar works. */
  picked: new Set(),
  pickFrom: null,
  pickMenu: false,
  pickWork: "",
  modalOpen: false,
  settingsOpen: false, // the Settings page covers the window (openSettings)
  harnesses: null,
  composerOpen: null, // ticket key whose quiet "Message the agent" row is open
  /** The Thread tab's reads, by thread id: { data, at, error, loading, seen }. */
  threadData: {},
  /** The long messages that the user opened in the Thread tab, by item id. */
  threadOpen: new Set(),
  moreOpen: false, // start dialog: the "More" section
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
