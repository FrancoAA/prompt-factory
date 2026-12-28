"use strict";
// The board's motion: a card that changes its lane (an agent, Autopilot, Jira
// or a button moved it) flies to its new place, and the other cards make room.
// A redraw makes new card elements, so each motion goes on with the new ones.

const FLY_MS = 640; // plus a little more for a longer way
const SLIDE_MS = 460;
const LIFT = 0.16; // the part of a flight that lifts the card
const LAND = 0.14; // the part that puts it down
const EASE_SLIDE = "cubic-bezier(0.32, 0.72, 0, 1)";
/** The colour of the ring on a card that lands, by the lane's role. */
const RING = { work: "--run-text", qa: "--qa", done: "--success" };
const lessMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)");

/** What the board showed last: the board, its lanes, and the lane of each card. */
let shown = null;
/** The motions that run, by id: a card's key, or `count:` and `empty:` with the lane. */
const motions = new Map();

/** A card that the user dropped: it is under the pointer already, so it does not fly. */
function noFlight(key, to) {
  shown?.at.set(key, to);
  motions.delete(key);
}

/** Draws the board's HTML. Cards that changed their lane since the last time fly there. */
function drawBoard(board, html) {
  const was = shown;
  shown = { board: curBoard().id, lanes: lanes().map((l) => l.id).join(), at: new Map(visibleTickets().map((t) => [t.key, t.column])) };
  if (board._html === html) return;
  const now = performance.now();
  for (const [id, m] of motions) if (now - m.start >= m.ms) motions.delete(id);
  // Another board, or other lanes: that is a new picture, not a move.
  const same = was && was.board === shown.board && was.lanes === shown.lanes;
  if (!same || lessMotion?.matches || document.hidden || !board.offsetWidth) motions.clear();
  const moved = new Set(same ? [...shown.at].filter(([key, col]) => was.at.has(key) && was.at.get(key) !== col).map(([key]) => key) : []);
  if ((!moved.size && !motions.size) || lessMotion?.matches || document.hidden || !board.offsetWidth) return setHtml(board, html);

  const from = cardPlaces(board);
  setHtml(board, html);
  const to = cardPlaces(board);
  let n = 0;
  for (const [key, b] of to) {
    const a = from.get(key);
    const m = motions.get(key);
    const far = a && Math.hypot(a.x - b.x, a.y - b.y) > 1;
    if (moved.has(key) && far) {
      // Many at a time start one after the other, but the last one does not wait long.
      const wait = Math.min(n++ * 80, 480);
      const ms = fly(key, b.el, a, b, wait, m?.flies);
      land(board, b.el.dataset.col, was.at.get(key), wait + ms);
    } else if (m && Math.hypot(m.x - b.x, m.y - b.y) <= 1) play(m, b.el);
    // Its place changed on the way: go on from where it is now.
    else if (m?.flies && far) fly(key, b.el, a, b, 0, true);
    else if ((m || moved.size) && far) slide(key, b.el, a, b, moved.size ? 100 : 0);
    else motions.delete(key);
  }
  for (const [id, m] of motions) {
    if (m.find) play(m, m.find());
    else if (!to.has(id)) motions.delete(id);
  }
}

/** Where each card is on the board, also in the middle of a motion (a lift and a tilt keep the centre). */
function cardPlaces(board) {
  const sc = board.parentElement;
  return new Map(
    [...board.querySelectorAll(".card")].map((el) => {
      const r = el.getBoundingClientRect();
      return [el.dataset.key, { el, x: r.left + (r.width - el.offsetWidth) / 2 + sc.scrollLeft, y: r.top + (r.height - el.offsetHeight) / 2 + sc.scrollTop }];
    })
  );
}

/** Plays a motion on `el`, from its start or, after a redraw, from where it was. */
function play(m, el) {
  m.anims?.forEach((a) => a.cancel());
  const t = performance.now() - m.start;
  m.anims = !el ? [] : m.parts.map(([frames, opts]) => {
    const a = el.animate(frames, { fill: "backwards", ...opts });
    a.currentTime = t;
    return a;
  });
}
function startMotion(id, el, parts, more = {}) {
  motions.get(id)?.anims?.forEach((a) => a.cancel());
  const m = { parts, start: performance.now(), ms: Math.max(...parts.map(([, o]) => (o.delay || 0) + o.duration)), ...more };
  motions.set(id, m);
  play(m, el);
}

/**
 * Lifts the card, carries it in a low arc with a small tilt, as the card of a
 * drag, and puts it down. `up`: it is in the air already. Returns the time.
 */
function fly(key, el, a, b, delay, up) {
  const dx = a.x - b.x;
  const dy = a.y - b.y;
  const way = Math.hypot(dx, dy);
  const ms = Math.min(1000, FLY_MS + way * 0.22);
  const lift = up ? 0 : LIFT;
  const arc = Math.min(40, way * 0.08);
  const N = 32;
  const path = Array.from({ length: N + 1 }, (_, i) => {
    const t = i / N;
    const u = Math.min(1, Math.max(0, (t - lift) / (1 - lift - LAND)));
    const p = u < 0.5 ? 4 * u ** 3 : 1 - (2 - 2 * u) ** 3 / 2;
    const h = t > 1 - LAND ? (1 - t) / LAND : t < lift ? t / lift : 1; // the height above the board
    const wave = Math.sin(Math.PI * p);
    return {
      transform: `translate(${(dx * (1 - p)).toFixed(2)}px, ${(dy * (1 - p) - arc * wave).toFixed(2)}px) rotate(${(-Math.sign(dx) * 1.8 * wave).toFixed(2)}deg) scale(${(1 + 0.035 * h * (2 - h)).toFixed(4)})`,
      zIndex: 4,
    };
  });
  // The card keeps its own shadow (the amber edge of a card that waits) under the others.
  const own = getComputedStyle(el).boxShadow;
  const base = own === "none" ? "" : `${own}, `;
  const ring = (size, part) => `${base}0 0 0 ${size}px color-mix(in srgb, var(${RING[laneRole(lane(el.dataset.col))] || "--accent"}) ${part}%, transparent)`;
  startMotion(
    key,
    el,
    [
      [path, { duration: ms, delay }],
      [[{}, { offset: 0.2, boxShadow: `${base}var(--shadow-pop)` }, { offset: 0.85, boxShadow: `${base}var(--shadow-pop)` }, {}], { duration: ms, delay }],
      [[{ boxShadow: ring(0, 70) }, { offset: 0.25, boxShadow: ring(3, 60) }, { boxShadow: ring(7, 0) }], { duration: 760, delay: delay + ms - 60, fill: "none", easing: "ease-out" }],
    ],
    { x: b.x, y: b.y, flies: true }
  );
  return ms;
}
/** A card that makes room, or closes a gap. */
function slide(key, el, a, b, delay) {
  startMotion(key, el, [[[{ transform: `translate(${a.x - b.x}px, ${a.y - b.y}px)` }, { transform: "none" }], { duration: SLIDE_MS, delay, easing: EASE_SLIDE }]], { x: b.x, y: b.y });
}
/** The new lane's number jumps when the card lands. The text of a lane that is empty now comes when the card is away. */
function land(board, to, from, ms) {
  const part = (col, sel) => () => board.querySelector(`.col[data-col="${CSS.escape(col)}"] ${sel}`);
  const count = part(to, ".count");
  startMotion(`count:${to}`, count(), [[[{ scale: 1 }, { scale: 1.35, color: "var(--text)" }, { scale: 1 }], { duration: 420, delay: ms - 80, easing: "ease-out" }]], { find: count });
  const empty = part(from, ".col-empty");
  if (empty()) startMotion(`empty:${from}`, empty(), [[[{ opacity: 0 }, { opacity: 1 }], { duration: 300, delay: 260 }]], { find: empty });
}
