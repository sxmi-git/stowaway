"use strict";
// Draws a drive as a stack of slate slabs, each as thick as the space it
// stands for. Also the single slabs used on the other pages.

// The same numbers for the same seed, so a slab looks the same every time.
function dice(seed) {
  let s = (seed + 1) * 2654435761 >>> 0;
  return () => {
    s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0;
    return s / 4294967296;
  };
}

function shade(hex, by) {
  const n = parseInt(hex.trim().slice(1), 16);
  const part = (shift) => {
    const c = (n >> shift) & 255;
    return Math.round(by < 1 ? c * by : c + (255 - c) * (by - 1));
  };
  return `rgb(${part(16)} ${part(8)} ${part(0)})`;
}

const FLAT = 0.4; // How far the stack is seen from above.

// One slab. (x, y) is the middle of its top face, a is half its width.
function slab(g, { x, y, a, thick, colour, seed, glow = 0 }) {
  const b = a * FLAT;
  const roll = dice(seed);
  // Slate splits unevenly, so the edges wander a little.
  const STEPS = 7;
  const rough = Math.min(1.6, thick / 6);
  const edge = () => Array.from({ length: STEPS + 1 }, (_, i) => (i % STEPS ? (roll() - 0.5) * 2 * rough : 0));
  const [topLeft, topRight, lowLeft, lowRight] = [edge(), edge(), edge(), edge()];

  const face = (side, top, low, light) => {
    // From the outer corner to the front corner.
    const at = (i) => [x + side * a * (1 - i / STEPS), y + b * (i / STEPS)];
    const path = new Path2D();
    top.forEach((d, i) => path.lineTo(at(i)[0], at(i)[1] + d));
    for (let i = STEPS; i >= 0; i--) path.lineTo(at(i)[0], at(i)[1] + thick + low[i]);
    path.closePath();
    g.fillStyle = shade(colour, light + glow);
    g.fill(path);
    if (thick < 5) return path;
    g.save();
    g.clip(path);
    // The fine layers inside the rock.
    const lines = Math.min(26, Math.floor(thick / 3.2));
    for (let n = 0; n < lines; n++) {
      const h = roll() * thick;
      const from = roll() * 0.7;
      const to = from + 0.15 + roll() * 0.6;
      g.beginPath();
      for (let t = from; t <= Math.min(to, 1) + 0.001; t += 0.12) {
        g.lineTo(x + side * a * (1 - t), y + b * t + h + (roll() - 0.5) * 1.4);
      }
      g.strokeStyle = roll() > 0.45 ? `rgba(8,14,20,${0.08 + roll() * 0.16})` : `rgba(255,255,255,${0.04 + roll() * 0.1})`;
      g.lineWidth = 0.6 + roll() * 0.9;
      g.stroke();
    }
    g.restore();
    return path;
  };
  const left = face(-1, topLeft, lowLeft, 0.86);
  const right = face(1, topRight, lowRight, 0.64);

  const top = new Path2D();
  top.moveTo(x - a, y);
  topLeft.forEach((d, i) => top.lineTo(x - a * (1 - i / STEPS), y + b * (i / STEPS) + d));
  for (let i = STEPS; i >= 0; i--) top.lineTo(x + a * (1 - i / STEPS), y + b * (i / STEPS) + topRight[i]);
  top.lineTo(x, y - b);
  top.closePath();
  g.fillStyle = shade(colour, 1.08 + glow);
  g.fill(top);
  g.save();
  g.clip(top);
  for (let n = 0; n < 16; n++) {
    const [px, py] = [x + (roll() - 0.5) * 2 * a, y + (roll() - 0.5) * 2 * b];
    g.beginPath();
    g.ellipse(px, py, a * (0.06 + roll() * 0.3), b * (0.02 + roll() * 0.09), (roll() - 0.5) * 0.5, 0, 7);
    g.fillStyle = roll() > 0.5 ? "rgba(8,14,20,.055)" : "rgba(255,255,255,.06)";
    g.fill();
  }
  g.restore();
  // Light catches the front edges.
  g.beginPath();
  topLeft.forEach((d, i) => g.lineTo(x - a * (1 - i / STEPS), y + b * (i / STEPS) + d));
  for (let i = STEPS; i >= 0; i--) g.lineTo(x + a * (1 - i / STEPS), y + b * (i / STEPS) + topRight[i]);
  g.strokeStyle = `rgba(255,255,255,${0.26 + glow})`;
  g.lineWidth = 0.9;
  g.stroke();
  return [top, left, right];
}

function shadow(g, x, y, a) {
  g.save();
  g.translate(x, y);
  g.scale(1, FLAT);
  const dark = g.createRadialGradient(0, 0, a * 0.3, 0, 0, a * 1.3);
  dark.addColorStop(0, "rgba(6,10,14,.5)");
  dark.addColorStop(1, "rgba(6,10,14,0)");
  g.fillStyle = dark;
  g.fillRect(-a * 1.4, -a * 1.4, a * 2.8, a * 2.8);
  g.restore();
}

// Empty space, drawn as the edges of a clear block.
function ghost(g, x, y, a, tall, line) {
  const b = a * FLAT;
  const corners = [[x - a, y], [x, y + b], [x + a, y], [x, y - b]];
  g.beginPath();
  corners.forEach(([px, py]) => g.lineTo(px, py));
  g.closePath();
  g.fillStyle = "rgba(150,175,195,.07)";
  g.fill();
  for (const [px, py] of corners.slice(0, 3)) { g.moveTo(px, py); g.lineTo(px, py + tall); }
  g.strokeStyle = line;
  g.lineWidth = 1;
  g.stroke();
}

// Gets a canvas ready to be drawn on, clear and as sharp as the screen.
function sharpen(canvas, w, h) {
  const sharp = window.devicePixelRatio || 1;
  const [x, y] = [Math.round(w * sharp), Math.round(h * sharp)];
  // Setting a size is slow, even when it is the same one.
  if (canvas.width !== x || canvas.height !== y) {
    canvas.width = x;
    canvas.height = y;
    canvas.style.width = `${w}px`;
    canvas.style.height = `${h}px`;
  }
  const g = canvas.getContext("2d");
  g.setTransform(sharp, 0, 0, sharp, 0, 0);
  g.clearRect(0, 0, w, h);
  return g;
}

const colourFor = (kind) =>
  getComputedStyle(document.documentElement).getPropertyValue(`--${kind}`).trim() || "#83919d";

// A slab as a finished picture. Drawing one takes a while, showing it doesn't.
function carve(a, thick, colour, seed, glow) {
  const EDGE = 5;
  const sharp = window.devicePixelRatio || 1;
  const [left, top] = [a + EDGE, a * FLAT + EDGE];
  const [w, h] = [Math.ceil(left * 2 * sharp), Math.ceil((top * 2 + thick) * sharp)];
  const canvas = new OffscreenCanvas(w, h);
  const g = canvas.getContext("2d");
  g.scale(sharp, sharp);
  const paths = slab(g, { x: left, y: top, a, thick, colour, seed, glow });
  return { picture: canvas.transferToImageBitmap(), paths, left, top, w: w / sharp, h: h / sharp };
}
const place = (g, s, x, y) => g.drawImage(s.picture, x - s.left, y - s.top, s.w, s.h);

// A slab comes down the last bit of the way and settles, without a bounce.
// t is in seconds.
const LAND = 0.42;
const above = (t, from) => (t < LAND ? from * (1 - eased(t / LAND)) : 0);
const landed = (t) => t >= LAND;

// A clear block that slabs drop into, as far as `goal` says it is full.
// `still` puts them there at once.
function pour(width, high, slabs, { seed = 0, full = 1, goal = 1, still = false } = {}) {
  const canvas = el("canvas", { "aria-hidden": "true" });
  const a = width * 0.4;
  const b = a * FLAT;
  const room = high - b * 2 - 14;
  const floor = high - b - 8;
  const thick = (room * full) / slabs;
  const drops = [];
  let [pictures, frame, last] = [[], 0, 0];
  const draw = (now) => {
    frame = 0;
    if (now && !canvas.isConnected) return;
    const want = Math.min(slabs, Math.floor(canvas.goal * slabs + 0.001));
    // One after the other, even when a lot was found at once.
    while (drops.length < want && (calm() || still || now - last >= 36)) {
      drops.push(calm() || still ? -9 : now / 1000);
      last = now;
    }
    const g = sharpen(canvas, width, high);
    shadow(g, width / 2, floor, a);
    if (full < 1 || goal < 1) ghost(g, width / 2, floor - room, a, room, "rgba(140,165,185,.42)");
    let moving = drops.length < want;
    drops.forEach((start, i) => {
      const t = now / 1000 - start;
      const s = pictures[i] ??= carve(a - 2 - ((i * 3) % 5), thick, shadeHex(colourFor("unknown"), 0.82 + ((i * 7) % 5) * 0.06), seed + i, 0);
      if (!landed(t)) moving = true;
      const up = above(t, 26);
      g.globalAlpha = Math.min(1, t * 6);
      place(g, s, width / 2 + ((i * 5) % 4) - 2, floor - thick * (i + 1) - up);
      g.globalAlpha = 1;
    });
    if (moving) wake();
  };
  const wake = () => { frame ||= requestAnimationFrame(draw); };
  canvas.goal = goal;
  canvas.wake = wake;
  canvas.paint = () => { pictures = []; wake(); };
  draw(0);
  wake();
  return canvas;
}

// A small canvas with one or more slabs piled up: [[kind, thickness], ...].
function pile(width, height, slabs, a = width * 0.42) {
  const canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  canvas.slabs = slabs;
  canvas.paint = () => {
    const g = sharpen(canvas, width, height);
    const b = a * FLAT;
    let y = height - b - 4;
    shadow(g, width / 2, y, a);
    canvas.slabs.forEach(([kind, thick, seed], i) => {
      if (thick <= 0) return;
      y -= thick;
      slab(g, { x: width / 2 + (i % 2 ? 3 : -2), y, a: a - (i % 3) * 3, thick, colour: colourFor(kind), seed: seed ?? i + Math.round(thick) });
    });
  };
  canvas.paint();
  return canvas;
}

// Brings a slab further out of its stack, or back, and says whether it still
// moves. A spring that doesn't swing, in small steps so that it is the same at
// any rate.
function lean(l, goal, passed) {
  for (let left = passed; left > 0 && !calm(); left -= 0.004) {
    const step = Math.min(left, 0.004);
    l.speed += ((goal - l.out) * 520 - l.speed * 45.6) * step;
    l.out += l.speed * step;
  }
  if (!calm() && Math.abs(goal - l.out) + Math.abs(l.speed) * 0.02 > 0.004) return true;
  l.out = goal;
  l.speed = 0;
  return false;
}

class Stack {
  // layers, top first: { kind, name, size, note, id }. id is null when it
  // can't be opened.
  // `was` is the stack this one takes over from, when something was deleted.
  constructor(holder, layers, { free, freeNote, onPick, settle, was }) {
    this.holder = holder;
    this.layers = Stack.join(layers, 24).map((l, i) => ({ ...l, seed: i * 7 + 3, out: 0, speed: 0, dull: 0 }));
    this.free = free;
    this.freeNote = freeNote;
    this.onPick = onPick;
    this.hover = null;
    this.picked = null;
    this.only = null;
    // The stack is laid once, when a scan finishes.
    this.laying = !!settle && !calm();
    this.born = 0;
    // What is gone slides out, and then the slabs above it come down.
    this.was = calm() || !was?.layers.every((l) => l.plain) ? null : was.layers;
    this.gone = [];
    this.names = this.laying ? 0 : 1;
    this.canvas = document.createElement("canvas");
    this.canvas.setAttribute("role", "img");
    this.canvas.setAttribute("aria-label", "The drive as a stack of slabs. The same things are in the list beside it.");
    this.cut = new Map(); // names shortened to fit, so they are measured once
    this.pencil = new OffscreenCanvas(1, 1).getContext("2d");
    holder.replaceChildren(this.canvas);
    this.canvas.onmousemove = (e) => this.point(this.at(e));
    this.canvas.onmouseleave = () => this.point(null);
    this.canvas.onclick = (e) => {
      const layer = this.at(e);
      if (layer?.id != null) onPick(layer.id);
    };
    this.watcher = new ResizeObserver(() => { this.arrange(); this.wake(); });
    this.watcher.observe(holder);
  }

  close() { this.watcher.disconnect(); cancelAnimationFrame(this.frame); this.frame = 0; this.closed = true; }
  pick(id) { this.picked = id; this.wake(); }
  // Draws attention to one kind, or to all with null.
  filter(kind) { this.only = kind; this.wake(); }
  // The colours have changed.
  repaint() { for (const l of this.layers) l.plain = l.lit = l.faint = null; this.wake(); }
  point(layer) {
    if (layer === this.hover) return;
    this.hover = layer;
    this.canvas.style.cursor = layer?.id != null ? "pointer" : "";
    this.wake();
  }

  // Works out who left and how far everybody above has to come down.
  replace() {
    const same = (l, o) => l.name === o.name && l.kind === o.kind;
    this.gone = [];
    let raised = 0;
    let under = -1;
    // From the bottom up. The bottom stays put.
    for (const o of [...this.was].reverse()) {
      const i = this.layers.findIndex((l) => same(l, o));
      if (i >= 0) {
        Object.assign(this.layers[i], { seed: o.seed, lift: raised });
        under = i;
      } else if (under >= 0) {
        // Drawn right after the slab it rested on.
        this.gone.push({ plain: o.plain, thick: o.thick, x: o.x, y: this.layers[under].top - raised - o.thick, on: under });
        raised += o.thick;
      }
    }
    this.was = null;
    this.left = 0;
  }

  at(e) {
    if (this.laying) return null;
    return this.layers.find((l) => l.plain?.paths.some((p) =>
      this.pencil.isPointInPath(p, e.offsetX - l.x + l.plain.left, e.offsetY - l.y + l.plain.top))) || null;
  }

  // Too many thin slabs would not fit, so the smallest of each kind are joined.
  static join(layers, most) {
    const large = new Set([...layers].sort((p, q) => q.size - p.size).slice(0, most));
    const out = [];
    for (const [i, l] of layers.entries()) {
      if (large.has(l)) { out.push(l); continue; }
      let rest = out.find((o) => o.joined && o.kind === l.kind);
      if (!rest) out.push(rest = { kind: l.kind, size: 0, id: null, joined: 0 });
      rest.joined++;
      rest.size += l.size;
      if (layers[i + 1]?.kind !== l.kind) out.push(...out.splice(out.indexOf(rest), 1));
    }
    for (const l of out) {
      if (l.joined) Object.assign(l, { name: l.joined === 1 ? "1 smaller thing" : `${l.joined} smaller things`, note: size(l.size) });
    }
    return out;
  }

  arrange() {
    const w = this.w = this.holder.clientWidth;
    const h = this.h = this.holder.clientHeight;
    if (!w || !h) return;
    this.labels = w > 330;
    this.a = Math.min(this.labels ? (w - 150) / 2 : w / 2 - 22, h * 0.36, 150);
    const b = this.a * FLAT;
    this.x = this.labels ? this.a + 8 : w / 2 - 8;
    const room = h - b * 2 - 34;
    const total = this.layers.reduce((s, l) => s + l.size, 0) + (this.free || 0);
    const LEAST = 5;
    const thick = this.layers.map((l) => (l.size / Math.max(total, 1)) * room);
    const small = thick.filter((t) => t < LEAST).length * LEAST;
    const large = thick.filter((t) => t >= LEAST).reduce((s, t) => s + t, 0);
    this.gap = this.free ? Math.max(24, (this.free / total) * room) : 0;
    const squeeze = Math.min(1, Math.max(0.1, (room - small - this.gap) / Math.max(large, 1)));
    this.layers.forEach((l, i) => { l.thick = thick[i] < LEAST ? LEAST : Math.max(LEAST, thick[i] * squeeze); });
    this.roof = b + 10;
    this.repaint();
  }

  wake() {
    if (!this.frame && !this.closed) this.frame = requestAnimationFrame((now) => this.draw(now));
  }

  draw(now) {
    this.frame = 0;
    if (!this.w || !this.h || !this.canvas.isConnected) return;
    const { x, a, layers } = this;
    const g = sharpen(this.canvas, this.w, this.h);
    this.born ||= now;
    // After a rest the clock starts again, so nothing jumps.
    const passed = Math.min(0.04, (now - (this.last || now)) / 1000);
    this.last = now;
    let moving = false;

    let y = this.roof + this.gap;
    for (const l of layers) {
      l.top = y;
      y += l.thick;
      const kind = !this.only || l.kind === this.only;
      const goal = l === this.hover || (l.id != null && l.id === this.picked) ? 1 : this.only && kind ? 0.4 : 0;
      const dull = kind ? 0 : 1;
      if (lean(l, goal, passed)) moving = true;
      if (calm()) { l.dull = dull; continue; }
      l.dull += (dull - l.dull) * (1 - Math.exp(-passed * 14));
      if (Math.abs(dull - l.dull) > 0.01) moving = true; else l.dull = dull;
    }
    shadow(g, x, y, a);
    if (this.was) this.replace();
    this.left ||= now;
    const since = (now - this.left) / 1000;
    const AWAY = 0.24;
    const leave = (on) => {
      for (const o of this.gone) {
        if (o.on !== on) continue;
        const t = Math.min(1, since / AWAY);
        const out = t * t * a * 0.4;
        g.globalAlpha = 1 - t;
        place(g, o.plain, o.x + out, o.y + out * FLAT);
        g.globalAlpha = 1;
      }
      moving ||= this.gone.length > 0;
    };
    if (since > AWAY) this.gone = [];

    // From the bottom up, so that each slab rests on the one below.
    const age = (now - this.born) / 1000;
    let falling = false;
    const colours = {};
    for (let i = layers.length - 1; i >= 0; i--) {
      if (i < layers.length - 1) leave(i + 1);
      const l = layers[i];
      const roll = dice(l.seed);
      const [aside, width, tone] = [(roll() - 0.5) * 7, a - roll() * 7, 0.93 + roll() * 0.12];
      const colour = () => shadeHex(colours[l.kind] ??= colourFor(l.kind), tone);
      let up = 0;
      g.globalAlpha = 1;
      if (this.laying) {
        const t = age - (layers.length - 1 - i) * 0.02;
        if (!landed(t)) falling = true;
        if (t <= 0) continue;
        up = above(t, 30);
        g.globalAlpha = Math.min(1, t * 6);
      }
      if (l.lift) {
        const t = Math.max(0, since - AWAY * 0.6);
        up = above(t, l.lift);
        if (landed(t)) l.lift = 0;
        moving = true;
      }
      l.up = up;
      const slide = l.out * a * 0.11;
      l.x = x + aside + slide;
      l.y = l.top - up + slide * FLAT;
      l.plain ??= carve(width, l.thick, colour(), l.seed, 0);
      place(g, l.plain, l.x, l.y);
      if (l.out > 0.01) {
        l.lit ??= carve(width, l.thick, colour(), l.seed, 0.1);
        g.globalAlpha = Math.min(1, l.out);
        place(g, l.lit, l.x, l.y);
      }
      if (l.dull > 0) {
        l.faint ??= carve(width, l.thick, blend(colour(), colourFor("ground"), 0.78), l.seed, 0);
        g.globalAlpha = l.dull;
        place(g, l.faint, l.x, l.y);
      }
    }
    leave(0);
    g.globalAlpha = 1;
    if (this.laying && !falling) this.laying = false;
    if (this.free) ghost(g, x, this.roof, a, this.gap, "rgba(150,175,195,.38)");
    if (this.labels && !this.laying) {
      this.names = calm() ? 1 : Math.min(1, this.names + passed * 5);
      g.globalAlpha = this.names;
      this.label(g, colourFor("ink"), colourFor("soft"));
      g.globalAlpha = 1;
      if (this.names < 1) moving = true;
    }
    if (moving || this.laying) this.wake(); else this.last = 0;
  }

  // Names beside the thicker slabs, never on top of each other.
  label(g, ink, soft) {
    const left = this.x + this.a + 20;
    const wide = this.w - left - 2;
    const write = (y, name, size, strong) => {
      g.beginPath();
      g.moveTo(this.x + this.a + 3, y);
      g.lineTo(left - 5, y);
      g.strokeStyle = soft;
      g.lineWidth = strong ? 1.5 : 0.7;
      g.stroke();
      g.textBaseline = "middle";
      g.font = `${strong ? 600 : 400} 12px "Segoe UI Variable Text", "Segoe UI", sans-serif`;
      const key = `${wide} ${strong} ${name}`;
      let text = this.cut.get(key) ?? name;
      while (text.length > 3 && g.measureText(text).width > wide) text = text.slice(0, -2).trimEnd() + "…";
      this.cut.set(key, text);
      g.fillStyle = ink;
      g.fillText(text, left, y - 6);
      g.font = '11px "Segoe UI Variable Text", "Segoe UI", sans-serif';
      g.fillStyle = soft;
      g.fillText(size, left, y + 8);
    };
    const HIGH = 31;
    const taken = [];
    const fits = (y) => taken.every((t) => Math.abs(t - y) >= HIGH);
    const put = (y, ...rest) => { taken.push(y); write(y, ...rest); };
    // Together with its slab, when that comes down.
    const middle = (l) => l.top + l.thick / 2 - (l.up || 0);
    const first = this.hover || this.layers.find((l) => l.id != null && l.id === this.picked);
    if (first) put(middle(first), first.name, first.note, true);
    if (this.free && fits(this.roof + this.gap / 2)) put(this.roof + this.gap / 2, "Free", this.freeNote);
    for (const l of [...this.layers].sort((p, q) => q.size - p.size)) {
      if (l !== first && l.thick > 9 && fits(middle(l))) put(middle(l), l.name, l.note);
    }
  }
}

// Part of the way from one colour to another.
function blend(from, to, by) {
  const [p, q] = [from, to].map((c) => parseInt(c.slice(1), 16));
  const part = (shift) => Math.round(((p >> shift) & 255) * (1 - by) + ((q >> shift) & 255) * by) << shift;
  return "#" + ((1 << 24) | part(16) | part(8) | part(0)).toString(16).slice(1);
}

function shadeHex(hex, by) {
  const [r, g, b] = shade(hex, by).match(/\d+/g).map(Number);
  return "#" + ((1 << 24) | (r << 16) | (g << 8) | b).toString(16).slice(1);
}
