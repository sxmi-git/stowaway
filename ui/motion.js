"use strict";
// Movement. Finished pictures are moved about by the graphics card, and
// canvases only put ready-made pictures in place, so that everything runs at
// the full rate of the screen, whatever that is. Nothing runs while still.

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const calm = () => settings.motion === "off" || (settings.motion !== "on" && reduced.matches);

// A weight on a spring, as a CSS easing. Lower `firm` swings further past.
const springy = (firm) => {
  const swing = Math.sqrt(1 - firm * firm);
  const points = Array.from({ length: 33 }, (_, i) => {
    const t = (i / 32) * (5 / firm);
    const at = 1 - Math.exp(-firm * t) * (Math.cos(swing * t) + (firm / swing) * Math.sin(swing * t));
    return (i === 32 ? 1 : at).toFixed(4);
  });
  return `linear(${points.join()})`;
};
const SETTLE = springy(0.82);
const EASE = "cubic-bezier(.2,.75,.2,1)";

const move = (node, frames, duration = 260, more = {}) =>
  calm() || !node ? null : node.animate(frames, { duration, easing: EASE, ...more });

// Calls step(0 to 1) once a frame until time is up or the thing is gone.
function tween(node, duration, step) {
  if (calm()) return step(1);
  let start = 0;
  const frame = (now) => {
    if (!node.isConnected) return;
    start ||= now;
    const t = Math.min(1, (now - start) / duration);
    step(1 - (1 - t) ** 3);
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
    move(row, [{ transform: `translateY(${by}px)` }, { transform: "none" }], 340, { easing: SETTLE, id: "glide" });
  }
  return fresh;
}

// The page that was just opened comes in from the side its button is on.
function arrive(way) {
  move(main, [{ opacity: 0, transform: `translateY(${way * 22}px)` }, { opacity: 1, transform: "none" }], 300);
}

// Slides the marker in the menu to the page that is open.
function markMenu() {
  const here = document.querySelector("nav [aria-current]");
  const mark = document.getElementById("here");
  if (!here) return;
  mark.style.transform = `translateY(${here.offsetTop}px)`;
  mark.style.height = `${here.offsetHeight}px`;
}
