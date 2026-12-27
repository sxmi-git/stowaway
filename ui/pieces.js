"use strict";
// What is in something, as a stack of its own. Every slab has a line of text
// beside it, and a slab that is opened unfolds into what is in there.

const LINE = 36; // how much room the text beside a slab needs
const UNFOLD = 420;
// Sets off gently, gets going quickly and settles.
const swing = (t) => { const s = 1 - (1 - t) ** 3; return s * s * (3 - 2 * s); };
const between = (from, to, t) => from + (to - from) * t;
const span = (t, from, to) => Math.max(0, Math.min(1, (t - from) / (to - from)));

class Pieces {
  static most(holder) { return Math.max(3, Math.floor((holder.clientHeight - 24) / LINE)); }

  // layers, top first: { key, size, colour, row }, where `row` is the text.
  // `was` is the stack this one takes over from: `way` 1 goes into its slab
  // `through`, -1 goes back out into this one's, and 0 stays in the same place.
  constructor(holder, layers, { was, way = 0, through, wait = 0, still, onPick, about } = {}) {
    this.holder = holder;
    this.layers = layers.map((l, i) => ({ ...l, seed: i * 11 + 5, out: 0, speed: 0 }));
    this.wait = wait;
    this.born = 0;
    this.canvas = el("canvas", { "aria-hidden": "true" });
    this.pencil = new OffscreenCanvas(1, 1).getContext("2d");
    holder.prepend(this.canvas);
    this.arrange();
    const moved = !calm() && was?.w === this.w && was.h === this.h;
    this.parts = moved ? this.turn(was, way, through) : null;
    this.laying = !was && !still && !calm();
    this.goes = !!this.parts;
    this.parts ??= this.rest();
    was?.close();

    this.canvas.onmousemove = (e) => this.point(this.at(e));
    this.canvas.onmouseleave = () => this.point(null);
    this.canvas.onclick = (e) => { const l = this.at(e); if (l) onPick(l); };
    taggable(this.canvas, (e) => { const l = this.at(e); return l && about(l); });
    for (const l of this.layers) {
      l.row.addEventListener("mouseenter", () => this.point(l));
      l.row.addEventListener("mouseleave", () => this.point(null));
      l.row.addEventListener("focusin", (e) => { if (e.target.matches(":focus-visible")) this.point(l); });
      l.row.addEventListener("focusout", () => this.point(null));
    }
    this.wake();
  }

  close() { cancelAnimationFrame(this.frame); this.frame = 0; this.closed = true; this.canvas.remove(); }
  repaint() { this.carve(); this.wake(); }
  rest() { return [...this.layers].reverse().map((l) => ({ l, top: () => l.top, thick: () => l.thick, show: () => 1 })); }

  point(layer) {
    if (layer === this.hover) return;
    this.hover?.row.classList.remove("near");
    this.hover = layer;
    layer?.row.classList.add("near");
    this.canvas.style.cursor = layer?.open ? "pointer" : "";
    this.wake();
  }

  at(e) {
    if (this.goes || this.laying) return null;
    return this.layers.find((l) => l.plain.paths.some((p) =>
      this.pencil.isPointInPath(p, e.offsetX - l.x + l.plain.left, e.offsetY - l.y + l.plain.top))) || null;
  }

  arrange() {
    const [w, h] = [this.w, this.h] = [this.holder.clientWidth, this.holder.clientHeight];
    const n = this.layers.length;
    const a = this.a = Math.max(20, Math.min(w * (w < 560 ? 0.19 : 0.235), h * 0.33, 138));
    const b = a * FLAT;
    this.x = a + 18;
    this.left = this.x + a + (w < 560 ? 32 : 46); // where the text begins
    const floor = h - b - 16;
    const room = Math.min(floor - b - 12, 70 + n * 62);
    const total = Math.max(1, this.layers.reduce((s, l) => s + l.size, 0));
    const LEAST = 6;
    const wanted = this.layers.map((l) => (l.size / total) * room);
    const small = wanted.filter((t) => t < LEAST).length * LEAST;
    const large = wanted.reduce((s, t) => s + (t < LEAST ? 0 : t), 0);
    const thick = wanted.map((t) => (t < LEAST ? LEAST : Math.max(LEAST, t * (room - small) / Math.max(1, large))));
    this.high = thick.reduce((s, t) => s + t, 0);
    let y = this.top = floor - this.high;
    this.layers.forEach((l, i) => { l.top = y; l.thick = thick[i]; y += thick[i]; });
    this.spread();
    this.carve();
  }

  // Where the middle of `n` lines can be without going past an edge.
  within(n, middle) {
    const half = (n * LINE) / 2 + 8;
    return Math.max(half, Math.min(this.h - half, middle));
  }

  // Each text goes next to its slab, or as near as the others leave room.
  spread() {
    const groups = [];
    for (const [i, l] of this.layers.entries()) {
      let g = { from: i, n: 1, middle: l.top + l.thick / 2 };
      for (let up = groups.at(-1); up && g.middle - up.middle < (g.n + up.n) * LINE / 2; up = groups.at(-1)) {
        groups.pop();
        g = { from: up.from, n: up.n + g.n, middle: (up.middle * up.n + g.middle * g.n) / (up.n + g.n) };
      }
      // Never past the edge. A group that is moved can touch the one above.
      g.middle = this.within(g.n, g.middle);
      const up = groups.at(-1);
      if (up && g.middle - up.middle < (g.n + up.n) * LINE / 2) {
        groups.pop();
        const n = up.n + g.n;
        g = { from: up.from, n, middle: this.within(n, (up.middle * up.n + g.middle * g.n) / n) };
      }
      groups.push(g);
    }
    for (const g of groups) {
      for (let k = 0; k < g.n; k++) {
        const l = this.layers[g.from + k];
        l.say = g.middle + (k - (g.n - 1) / 2) * LINE;
        l.row.style.top = `${l.say - LINE / 2}px`;
        l.row.style.left = `${this.left}px`;
      }
    }
  }

  carve() {
    for (const l of this.layers) {
      const roll = dice(l.seed);
      const [aside, width, tone] = [(roll() - 0.5) * 7, this.a - roll() * 7, 0.94 + roll() * 0.1];
      Object.assign(l, { aside, width, made: Math.max(l.thick, l.made ?? 0), tint: shadeHex(l.colour(), tone), lit: null });
      l.plain = carve(width, l.made, l.tint, l.seed, 0);
    }
  }

  // Works out where every slab comes from and goes to, from the bottom up.
  turn(was, way, through) {
    const up = (list) => [...list].reverse();
    const still = (l) => ({ l, top: () => l.top, thick: () => l.thick });
    if (!way) {
      const old = new Map(was.layers.map((l) => [l.key, l]));
      const parts = [];
      const late = (t) => swing(span(t, 0.25, 1));
      for (const l of up(this.layers)) {
        const o = old.get(l.key);
        old.delete(l.key);
        if (o && o.thick > l.made) { l.made = o.thick; l.plain = carve(l.width, l.made, l.tint, l.seed, 0); }
        parts.push(o ? { l, top: (t) => between(o.top, l.top, late(t)), thick: (t) => between(o.thick, l.thick, late(t)), show: () => 1 }
          : { ...still(l), show: (t) => late(t) });
      }
      // What was deleted slides out from between the others.
      for (const o of old.values()) {
        const gone = { ...still(o), show: (t) => 1 - span(t, 0, 0.45), aside: (t) => span(t, 0, 0.45) ** 2 * this.a * 0.5 };
        const on = parts.findIndex((p) => (was.layers.find((l) => l.key === p.l.key)?.top ?? Infinity) < o.top);
        parts.splice(on < 0 ? parts.length : on, 0, gone);
      }
      return parts;
    }
    const [inner, outer] = way > 0 ? [this, was] : [was, this];
    const at = outer.layers.findIndex((l) => l.key === through);
    const host = outer.layers[at];
    if (!host || !inner.high) return null;
    // `open` is how far the slab has unfolded.
    const open = (t) => (way > 0 ? swing(t) : 1 - swing(t));
    const small = host.thick / inner.high;
    const inside = up(inner.layers).map((l) => ({
      l,
      top: (t) => between(host.top + (l.top - inner.top) * small, l.top, open(t)),
      thick: (t) => between(l.thick * small, l.thick, open(t)),
      show: (t) => (way > 0 ? span(open(t), 0, 0.12) : 1),
    }));
    // The slabs above and below it make room, and are gone by then.
    const [rise, sink] = [inner.top - host.top - 26, inner.top + inner.high - host.top - host.thick + 26];
    const beside = (list, by) => up(list).map((l) => ({
      l, top: (t) => l.top + by * open(t), thick: () => l.thick, show: (t) => 1 - span(open(t), 0.05, 0.62),
    }));
    const whole = { ...still(host), show: (t) => (way > 0 ? (open(t) < 0.12 ? 1 : 0) : 1 - span(open(t), 0, 0.12)) };
    const middle = way > 0 ? [whole, ...inside] : [...inside, whole];
    return [...beside(outer.layers.slice(at + 1), sink), ...middle, ...beside(outer.layers.slice(0, at), rise)];
  }

  wake() {
    if (!this.frame && !this.closed) this.frame = requestAnimationFrame((now) => this.draw(now));
  }

  draw(now) {
    this.frame = 0;
    if (!this.w || !this.canvas.isConnected) return;
    const g = sharpen(this.canvas, this.w, this.h);
    this.born ||= now;
    const passed = Math.min(0.04, (now - (this.last || now)) / 1000);
    this.last = now;
    const age = now - this.born - this.wait;
    const t = this.goes ? span(age, 0, UNFOLD) : 1;
    let moving = false;
    for (const l of this.layers) if (lean(l, l === this.hover ? 1 : 0, passed)) moving = true;

    shadow(g, this.x, this.top + this.high, this.a);
    let falling = false;
    this.parts.forEach(({ l, top, thick, show, aside }, i) => {
      let [up, alpha] = [0, show(t)];
      if (this.laying) {
        const s = age / 1000 - i * Math.min(0.035, 0.3 / this.parts.length);
        if (!landed(s)) falling = true;
        up = s > 0 ? above(s, 34) : 0;
        alpha = Math.max(0, Math.min(1, s * 14));
      }
      l.seen = alpha;
      const slide = l.out * this.a * 0.11 + (aside?.(t) ?? 0);
      l.x = this.x + l.aside + slide;
      l.y = top(t) - up + slide * FLAT;
      if (alpha <= 0) return;
      const thin = thick(t);
      g.globalAlpha = alpha;
      Pieces.lay(g, l.plain, l, thin);
      if (l.out > 0.01) {
        l.lit ??= carve(l.width, l.made, l.tint, l.seed, 0.1);
        g.globalAlpha = alpha * Math.min(1, l.out);
        Pieces.lay(g, l.lit, l, thin);
      }
    });
    if (this.laying && !falling) this.laying = false;
    // Once more without the slabs that were only there for the change.
    if (this.goes && t >= 1) { this.goes = false; this.parts = this.rest(); moving = true; }

    // From each slab to its text.
    const soft = colourFor("soft");
    for (const l of this.layers) {
      const y = l.y + l.thick / 2;
      g.globalAlpha = (this.goes ? span(t, 0.6, 1) : l.seen) * between(0.55, 1, Math.min(1, l.out));
      g.beginPath();
      g.moveTo(l.x + l.width + 3, y);
      g.lineTo(this.left - 18, y);
      g.lineTo(this.left - 5, l.say);
      g.strokeStyle = soft;
      g.lineWidth = between(0.8, 1.6, Math.min(1, l.out));
      g.stroke();
    }
    g.globalAlpha = 1;
    if (moving || this.laying || this.goes) this.wake(); else this.last = 0;
  }

  // A slab that is only `thin` thick for now, cut from the finished picture.
  static lay(g, picture, l, thin) {
    if (thin >= l.made - 0.5) return place(g, picture, l.x, l.y);
    const [a, b, x, y] = [l.width + 2, l.width * FLAT + 2, l.x, l.y];
    g.save();
    g.beginPath();
    for (const [px, py] of [[x - a, y], [x, y - b], [x + a, y], [x + a, y + thin], [x, y + b + thin], [x - a, y + thin]]) g.lineTo(px, py);
    g.closePath();
    g.clip();
    place(g, picture, x, y);
    g.restore();
  }
}
