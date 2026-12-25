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

function sharpen(canvas, w, h) {
  const sharp = window.devicePixelRatio || 1;
  canvas.width = Math.round(w * sharp);
  canvas.height = Math.round(h * sharp);
  canvas.style.width = `${w}px`;
  canvas.style.height = `${h}px`;
  const g = canvas.getContext("2d");
  g.scale(sharp, sharp);
  return g;
}

const colourFor = (kind) =>
  getComputedStyle(document.documentElement).getPropertyValue(`--${kind}`).trim() || "#83919d";
const calm = matchMedia("(prefers-reduced-motion: reduce)");

// A small canvas with one or more slabs piled up: [[kind, thickness], ...].
function pile(width, height, slabs, a = width * 0.42) {
  const canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  canvas.paint = () => {
    const g = sharpen(canvas, width, height);
    const b = a * FLAT;
    let y = height - b - 4;
    shadow(g, width / 2, y, a);
    slabs.forEach(([kind, thick], i) => {
      y -= thick;
      slab(g, { x: width / 2 + (i % 2 ? 3 : -2), y, a: a - (i % 3) * 3, thick, colour: colourFor(kind), seed: i + thick });
    });
  };
  canvas.paint();
  return canvas;
}

class Stack {
  // layers, top first: { kind, name, size, note, id }. id is null when it
  // can't be opened.
  constructor(holder, layers, { free, freeNote, onPick, settle }) {
    this.holder = holder;
    this.layers = Stack.join(layers, 24).map((l, i) => ({ ...l, seed: i * 7 + 3, out: 0, drop: settle && !calm.matches ? 1 : 0 }));
    this.free = free;
    this.freeNote = freeNote;
    this.onPick = onPick;
    this.hover = null;
    this.picked = null;
    this.born = performance.now();
    this.canvas = document.createElement("canvas");
    this.canvas.setAttribute("role", "img");
    this.canvas.setAttribute("aria-label", "The drive as a stack of slabs. The same things are in the list beside it.");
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
  point(layer) {
    if (layer === this.hover) return;
    this.hover = layer;
    this.canvas.style.cursor = layer?.id != null ? "pointer" : "";
    this.wake();
  }

  at(e) {
    const g = this.canvas.getContext("2d");
    const sharp = window.devicePixelRatio || 1;
    const [x, y] = [e.offsetX * sharp, e.offsetY * sharp];
    return this.layers.find((l) => l.paths?.some((p) => g.isPointInPath(p, x, y))) || null;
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
  }

  wake() {
    if (!this.frame && !this.closed) this.frame = requestAnimationFrame((now) => this.draw(now));
  }

  draw(now) {
    this.frame = 0;
    if (!this.w || !this.h || !this.canvas.isConnected) return;
    const { x, a, layers } = this;
    const b = a * FLAT;
    const g = sharpen(this.canvas, this.w, this.h);
    const style = getComputedStyle(document.documentElement);
    const [ink, soft] = [style.getPropertyValue("--ink"), style.getPropertyValue("--soft")];
    const colours = {};
    let moving = false;

    let y = this.roof + this.gap;
    for (const l of layers) {
      l.top = y;
      y += l.thick;
      const goal = l === this.hover || (l.id != null && l.id === this.picked) ? 1 : 0;
      l.out = calm.matches ? goal : l.out + (goal - l.out) * 0.24;
      if (Math.abs(goal - l.out) > 0.01) moving = true; else l.out = goal;
    }
    shadow(g, x, y, a);

    // From the bottom up, so that each slab rests on the one below.
    const age = now - this.born;
    for (let i = layers.length - 1; i >= 0; i--) {
      const l = layers[i];
      if (l.drop) {
        // The stack is laid once, when a scan finishes.
        const t = Math.min(1, Math.max(0, (age - (layers.length - 1 - i) * 26) / 320));
        l.drop = t < 1 ? 1 : 0;
        if (l.drop) moving = true;
        if (!t) { l.paths = null; continue; }
        l.lift = (1 - t) ** 3 * 70;
        g.globalAlpha = Math.min(1, t * 2);
      } else l.lift = 0;
      const roll = dice(l.seed);
      const slide = l.out * a * 0.17;
      colours[l.kind] ??= colourFor(l.kind);
      l.paths = slab(g, {
        x: x + (roll() - 0.5) * 7 + slide,
        y: l.top - l.lift + slide * FLAT,
        a: a - roll() * 7,
        thick: l.thick,
        colour: shadeHex(colours[l.kind], 0.93 + roll() * 0.12),
        seed: l.seed,
        glow: l.out * 0.1,
      });
      g.globalAlpha = 1;
    }
    if (this.free) ghost(g, x, this.roof, a, this.gap, "rgba(150,175,195,.38)");
    if (this.labels) this.label(g, ink, soft);
    if (moving) this.wake();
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
      let text = name;
      while (text.length > 3 && g.measureText(text).width > wide) text = text.slice(0, -2).trimEnd() + "…";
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
    const middle = (l) => l.top + l.thick / 2;
    const first = this.hover || this.layers.find((l) => l.id != null && l.id === this.picked);
    if (first) put(middle(first), first.name, first.note, true);
    if (this.free && fits(this.roof + this.gap / 2)) put(this.roof + this.gap / 2, "Free", this.freeNote);
    for (const l of [...this.layers].sort((p, q) => q.size - p.size)) {
      if (l !== first && l.thick > 9 && !l.drop && fits(middle(l))) put(middle(l), l.name, l.note);
    }
  }
}

function shadeHex(hex, by) {
  const [r, g, b] = shade(hex, by).match(/\d+/g).map(Number);
  return "#" + ((1 << 24) | (r << 16) | (g << 8) | b).toString(16).slice(1);
}
