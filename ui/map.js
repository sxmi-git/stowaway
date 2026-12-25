"use strict";
// Draws folders as nested blocks sized by how much space they take (a
// "squarified" treemap, after Bruls, Huizing and van Wijk).
// A block is [number, name, size, is file, [blocks inside]].

const KINDS = {
  "Video": ["#a8745f", "mp4 mkv avi mov wmv webm m4v ts bik bk2 usm"],
  "Pictures": ["#ad9b72", "jpg jpeg png gif webp heic bmp tif tiff psd raw dds svg"],
  "Sound": ["#9c7f9e", "mp3 flac wav m4a ogg opus aac wma wem bnk fsb"],
  "Programs": ["#6d8ba6", "exe dll sys msi msix ocx drv node pyd so"],
  "Archives and disks": ["#7e9c86", "zip 7z rar gz xz cab iso vhd vhdx vmdk wim esd bz2 zst jar"],
  "Game data": ["#8a92bb", "pak vpk ucas utoc bsa ba2 assets bundle rpf forge big wad gcf unity3d ress"],
  "Documents": ["#8fa8a8", "pdf doc docx xls xlsx ppt pptx txt csv epub md html"],
};
const OTHER = "#87949f";
const COLOURS = {};
for (const [colour, list] of Object.values(KINDS)) {
  for (const type of list.split(" ")) COLOURS[type] = colour;
}
const typeOf = (name) => {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
};
const colourOf = (type) => (Object.hasOwn(COLOURS, type) ? COLOURS[type] : OTHER);

// Splits a box between sizes, keeping the pieces as square as possible.
function squarify(sizes, x, y, w, h) {
  const total = sizes.reduce((a, b) => a + b, 0);
  const out = [];
  if (total <= 0 || w <= 0 || h <= 0) return out;
  const scale = (w * h) / total;
  const worst = (row, sum, side) => {
    const s2 = sum * sum;
    return Math.max((side * side * row[0]) / s2, s2 / (side * side * row[row.length - 1]));
  };
  let i = 0;
  while (i < sizes.length) {
    const side = Math.min(w, h);
    const row = [Math.max(sizes[i] * scale, 1e-9)];
    let sum = row[0];
    let next = i + 1;
    while (next < sizes.length) {
      const area = Math.max(sizes[next] * scale, 1e-9);
      if (worst([row[0], area], sum + area, side) > worst(row, sum, side)) break;
      row.push(area);
      sum += area;
      next++;
    }
    const thick = side > 0 ? sum / side : 0;
    let at = 0;
    for (const area of row) {
      const long = thick > 0 ? area / thick : 0;
      out.push(w >= h ? [x, y + at, thick, long] : [x + at, y, long, thick]);
      at += long;
    }
    if (w >= h) { x += thick; w -= thick; } else { y += thick; h -= thick; }
    i = next;
  }
  return out;
}

// Works out where every block goes. Folders come before what is in them.
function layOut(map, root, width, height) {
  const boxes = [];
  const place = (block, node, x, y, w, h) => {
    const [, name, size, file, inside] = block;
    const box = { name, size, file, node, x, y, w, h, title: 0 };
    boxes.push(box);
    if (!inside.length || w < 6 || h < 6) return;
    const inner = node.length > root.length;
    const title = inner && w > 60 && h > 40 ? 16 : 0;
    box.title = title;
    const pad = inner ? 2 : 0;
    const known = inside.reduce((sum, b) => sum + b[2], 0);
    // The last piece stands for everything too small to draw.
    const spots = squarify([...inside.map((b) => b[2]), Math.max(size - known, 0)],
      x + pad, y + pad + title, w - pad * 2, h - pad * 2 - title);
    inside.forEach((b, i) => {
      if (spots[i]) place(b, [...node, b[0]], ...spots[i]);
    });
  };
  place(map, root, 0, 0, width, height);
  return boxes;
}

// A block lit from the top left, so that neighbours stand apart.
function cushion(g, x, y, w, h, colour) {
  g.fillStyle = colour;
  g.fillRect(x, y, w, h);
  if (w < 4 || h < 4) return;
  const light = g.createRadialGradient(x + w * 0.3, y + h * 0.25, 0, x + w * 0.4, y + h * 0.4, Math.max(w, h) * 0.85);
  light.addColorStop(0, "rgba(255,255,255,.26)");
  light.addColorStop(0.45, "rgba(255,255,255,0)");
  light.addColorStop(1, "rgba(8,14,20,.42)");
  g.fillStyle = light;
  g.fillRect(x, y, w, h);
  g.strokeStyle = "rgba(8,14,20,.55)";
  g.lineWidth = 1;
  g.strokeRect(x + 0.5, y + 0.5, w - 1, h - 1);
}

class TreeMap {
  constructor(holder, { onPick, onHover, onOpen }) {
    this.holder = holder;
    this.canvas = this.sheet();
    // The outlines lie on top, so choosing a block doesn't draw them all again.
    this.over = document.createElement("i");
    this.over.className = "over";
    this.mark = document.createElement("i");
    this.mark.className = "mark";
    holder.append(this.over, this.mark);
    this.picked = "";
    this.root = [];
    this.boxes = [];
    this.spots = new Map();
    holder.onclick = (e) => {
      const box = this.at(e);
      if (box) onPick(box.node);
    };
    holder.ondblclick = (e) => {
      const box = this.at(e);
      if (box) onOpen(box.file ? box.node.slice(0, -1) : box.node);
    };
    holder.onmousemove = (e) => {
      const box = this.at(e);
      if (box === this.under) return;
      this.under = box;
      TreeMap.lay(this.over, box);
      onHover(box);
    };
    holder.onmouseleave = () => { this.under = null; TreeMap.lay(this.over, null); onHover(null); };
    this.watcher = new ResizeObserver(() => this.arrange());
    this.watcher.observe(holder);
  }

  sheet() {
    const canvas = document.createElement("canvas");
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", "Map of the folders. The same information is in the list above.");
    this.holder.prepend(canvas);
    return canvas;
  }

  // Shows a folder, `node`, with what is in it. Coming from a folder around
  // it or inside it, the view flies there.
  show(map, node) {
    this.land?.(); // anything still flying
    const old = this.map && { canvas: this.canvas, root: this.root, spots: this.spots };
    const deeper = old && node.length > old.root.length;
    this.map = map;
    this.root = node;
    if (!old) {
      this.arrange();
      move(this.canvas, [{ opacity: 0, transform: "scale(.985)" }, { opacity: 1, transform: "none" }], 320);
      return;
    }
    const fresh = this.canvas = this.sheet();
    this.arrange();
    const land = () => {
      if (this.land !== land) return;
      this.land = null;
      old.canvas.remove();
      for (const a of fresh.getAnimations()) a.cancel();
      fresh.style.zIndex = "";
    };
    this.land = land;
    if (node.join() === old.root.join()) {
      // The same folder with less in it.
      fresh.style.zIndex = 1;
      const change = move(fresh, [{ opacity: 0 }, { opacity: 1 }], 380, { easing: "ease-in-out" });
      change ? change.onfinish = land : land();
      return;
    }
    const small = (deeper ? old.spots.get(node.join()) : this.spots.get(old.root.join()));
    const { clientWidth: w, clientHeight: h } = this.holder;
    if (!small || !small.w || !small.h || calm()) return land();
    const [x, y] = [w / small.w, h / small.h];
    const far = `translate(${-small.x * x}px, ${-small.y * y}px) scale(${x}, ${y})`;
    const near = `translate(${small.x}px, ${small.y}px) scale(${1 / x}, ${1 / y})`;
    // The whole map and the folder's own map cover the same spot all the way.
    const [outer, inner] = deeper ? [old.canvas, this.canvas] : [this.canvas, old.canvas];
    const how = { easing: "cubic-bezier(.45,0,.15,1)", fill: "both", direction: deeper ? "normal" : "reverse" };
    outer.style.zIndex = 0;
    inner.style.zIndex = 1;
    outer.animate([{ transform: "none" }, { transform: far }], { duration: 420, ...how });
    const last = inner.animate([{ transform: near, opacity: 0 }, { opacity: 1, offset: 0.55 }, { transform: "none", opacity: 1 }], { duration: 420, ...how });
    last.onfinish = land;
  }

  pick(node) { this.picked = node.join(); TreeMap.lay(this.mark, node.length ? this.spots.get(this.picked) : null); }
  close() { this.watcher.disconnect(); }

  // Puts an outline around a block.
  static lay(line, box) {
    line.style.opacity = box ? 1 : 0;
    if (!box) return;
    Object.assign(line.style, { left: `${box.x}px`, top: `${box.y}px`, width: `${box.w}px`, height: `${box.h}px` });
  }

  at(e) {
    const frame = this.holder.getBoundingClientRect();
    const [x, y] = [e.clientX - frame.left - this.holder.clientLeft, e.clientY - frame.top - this.holder.clientTop];
    for (let i = this.boxes.length - 1; i > 0; i--) {
      const b = this.boxes[i];
      if (x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h) return b;
    }
    return null;
  }

  arrange() {
    const { clientWidth: w, clientHeight: h } = this.holder;
    if (!this.map || !w || !h) return;
    this.boxes = layOut(this.map, this.root, w, h);
    this.spots = new Map(this.boxes.map((b) => [b.node.join(), b]));
    this.draw();
    this.under = null;
    TreeMap.lay(this.over, null);
    TreeMap.lay(this.mark, this.picked ? this.spots.get(this.picked) : null);
  }

  draw() {
    const { clientWidth: w, clientHeight: h } = this.holder;
    const g = sharpen(this.canvas, w, h);
    const [face, edge, ink] = ["raised", "edge", "ink"].map(colourFor);
    g.textBaseline = "middle";
    g.font = '11px "Segoe UI Variable Text", "Segoe UI", sans-serif';
    for (const b of this.boxes) {
      if (b === this.boxes[0] || b.w < 1 || b.h < 1) continue;
      if (b.file) {
        cushion(g, b.x, b.y, b.w, b.h, colourOf(typeOf(b.name)));
      } else {
        g.fillStyle = face;
        g.fillRect(b.x, b.y, b.w, b.h);
        g.strokeStyle = edge;
        g.lineWidth = 1;
        if (b.w > 3 && b.h > 3) g.strokeRect(b.x + 0.5, b.y + 0.5, b.w - 1, b.h - 1);
      }
      if (b.title || (b.file && b.w > 60 && b.h > 18)) {
        g.save();
        g.beginPath();
        g.rect(b.x + 4, b.y, b.w - 8, b.h);
        g.clip();
        g.fillStyle = b.file ? "#171d22" : ink;
        g.fillText(b.name, b.x + 5, b.y + 9.5);
        g.restore();
      }
    }
  }
}
