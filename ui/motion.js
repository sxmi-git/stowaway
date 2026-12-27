"use strict";
// Movement. Finished pictures are moved about by the graphics card, and
// canvases only put ready-made pictures in place, so that everything runs at
// the full rate of the screen, whatever that is. Nothing runs while still.

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const calm = () => settings.motion === "off" || (settings.motion !== "on" && reduced.matches);

// One set of speeds and curves for everything, here and as variables in
// style.css. Nothing swings past where it is going.
const QUICK = 130; // answers to the pointer, and whatever goes away
const SOON = 220; // something appears
const LONG = 340; // something travels
const REST = "cubic-bezier(.22, 1, .36, 1)"; // comes in and settles
const TRAVEL = "cubic-bezier(.4, 0, .1, 1)"; // sets off gently as well
const TRAVEL_BACK = "cubic-bezier(.9, 0, .6, 1)"; // feels the same when played backwards
const eased = (t) => 1 - (1 - t) ** 4;

const move = (node, frames, duration = SOON, more = {}) =>
  calm() || !node ? null : node.animate(frames, { duration, easing: REST, ...more });
const appear = (node, more) => move(node, [{ opacity: 0 }, { opacity: 1 }], SOON, { easing: "ease-out", ...more });

// Lets something go before it is taken away.
function part(node, frames, duration, gone) {
  const last = move(node, frames, duration, { easing: TRAVEL, fill: "forwards" });
  if (!last) return gone();
  last.onfinish = last.oncancel = gone;
}

// Calls step(0 to 1) once a frame until time is up or the thing is gone.
function tween(node, duration, step) {
  if (calm()) return step(1);
  let start = 0;
  const frame = (now) => {
    if (!node.isConnected) return;
    start ||= now;
    const t = Math.min(1, (now - start) / duration);
    step(eased(t));
    if (t < 1) requestAnimationFrame(frame);
  };
  step(0);
  requestAnimationFrame(frame);
}

// Keeps a number close behind goal(), which only changes now and then. The
// same on every screen, because it goes by time and not by frames.
function follow(node, goal, show) {
  let [at, last, shown] = [0, 0, null];
  const frame = (now) => {
    if (last && !node.isConnected) return;
    const to = goal();
    const passed = Math.min(50, now - (last || now));
    last = now;
    at = calm() ? to : at + (to - at) * (1 - Math.exp(-passed / 90));
    if (Math.abs(to - at) < Math.abs(to) * 1e-4) at = to;
    if (at !== shown) show(shown = at);
    requestAnimationFrame(frame);
  };
  show(0);
  requestAnimationFrame(frame);
}

// Makes a change to a list, then lets every row travel from where it was.
// Rows are told apart by `name(row)`. Returns the rows that are new. When the
// change makes a new list as well, `list` is a function that finds it.
function glide(list, view, name, change) {
  const rows = () => (typeof list === "function" ? list() : list).children;
  if (calm()) { change(); return []; }
  const frame = view.getBoundingClientRect();
  const seen = (top, height) => top < frame.bottom && top + height > frame.top;
  const before = new Map();
  for (const row of rows()) before.set(name(row), row.getBoundingClientRect().top);
  change();
  const moves = [];
  const fresh = [];
  for (const row of rows()) {
    // Anything still on its way sets off again from where it had got to.
    for (const a of row.getAnimations()) if (a.id === "glide") a.cancel();
  }
  for (const row of rows()) {
    const { top, height } = row.getBoundingClientRect();
    const old = before.get(name(row));
    if (old === undefined) { if (seen(top, height)) fresh.push(row); continue; }
    const by = Math.max(-frame.height, Math.min(frame.height, old - top));
    if (Math.abs(by) > 0.5 && (seen(top, height) || seen(top + by, height))) moves.push([row, by]);
  }
  for (const [row, by] of moves) {
    move(row, [{ transform: `translateY(${by}px)` }, { transform: "none" }], LONG, { easing: TRAVEL, id: "glide" });
  }
  return fresh;
}

// The page that was just opened comes in from the side its button is on.
function arrive(way) {
  move(main, [{ opacity: 0, transform: `translateY(${way * 8}px)` }, { opacity: 1, transform: "none" }], SOON);
}

// Slides the marker in the menu to the page that is open.
function markMenu() {
  const here = document.querySelector("nav [aria-current]");
  const mark = document.getElementById("here");
  if (!here) return;
  mark.style.transform = `translateY(${here.offsetTop}px)`;
  mark.style.height = `${here.offsetHeight}px`;
}
