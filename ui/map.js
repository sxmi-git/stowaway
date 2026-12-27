"use strict";
// Draws folders as nested blocks sized by how much space they take (a
// "squarified" treemap, after Bruls, Huizing and van Wijk).
// A block is [number, name, size, is file, [blocks inside]].

const KINDS = {
  "Video": ["#c08b77", "mp4 mkv avi mov wmv webm m4v ts bik bk2 usm"],
  "Pictures": ["#c2af82", "jpg jpeg png gif webp heic bmp tif tiff psd raw dds svg"],
  "Sound": ["#ae92b2", "mp3 flac wav m4a ogg opus aac wma wem bnk fsb"],
  "Programs": ["#7f9fbb", "exe dll sys msi msix ocx drv node pyd so"],
  "Archives and disks": ["#8db298", "zip 7z rar gz xz cab iso vhd vhdx vmdk wim esd bz2 zst jar"],
  "Game data": ["#9ba4d0", "pak vpk ucas utoc bsa ba2 assets bundle rpf forge big wad gcf unity3d ress"],
  "Documents": ["#94bcbc", "pdf doc docx xls xlsx ppt pptx txt csv epub md html"],
};
const OTHER = "#96a4b0";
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

// Works out where every block goes. Folders come before what is in them. When
// all of a folder is one other folder they share a title, as in "a \ b", so
// that a long way down doesn't use up the room.
function layOut(map, root, base, width, height) {
  const TITLE = 19;
  const boxes = [];
  const place = (block, node, path, x, y, w, h, joined) => {
    const [, name, size, file, inside] = block;
    const box = { name, size, file, node, path, x, y, w, h, title: null, joined, deep: node.length - root.length };
    boxes.push(box);
    if (!inside.length || w < 8 || h < 8) return;
    const inner = node.length > root.length && !joined;
    const titled = inner && w > 46 && h > 38;
    const only = (b) => (b[4].length === 1 && !b[4][0][3] && b[4][0][4].length && b[4][0][2] >= b[2] * 0.97 ? b[4][0] : null);
    if (titled) {
      box.title = [name];
      for (let b = only(block); b; b = only(b)) box.title.push(b[1]);
    }
    const pad = inner ? (w > 30 && h > 30 ? 3 : 1) : 0;
    const top = titled ? TITLE : pad;
    const [ix, iy, iw, ih] = [x + pad, y + top, w - pad * 2, h - top - pad];
    const alone = (titled || joined) && only(block);
    if (alone) return place(alone, [...node, alone[0]], `${path}\\${alone[1]}`, ix, iy, iw, ih, true);
    const known = inside.reduce((sum, b) => sum + b[2], 0);
    // The last piece stands for everything too small to draw.
    const spots = squarify([...inside.map((b) => b[2]), Math.max(size - known, 0)], ix, iy, iw, ih);
    inside.forEach((b, i) => {
      if (spots[i]) place(b, [...node, b[0]], `${path}\\${b[1]}`, ...spots[i], false);
    });
  };
  place(map, root, base, 0, 0, width, height, false);
  return boxes;
}

const LETTERS = '"Segoe UI Variable Text", "Segoe UI", sans-serif';

// Writes a text no wider than `most`, with … where it is cut off.
function fitText(g, text, x, y, most) {
  if (g.measureText(text).width > most) {
    let end = Math.floor(text.length * most / g.measureText(text).width);
    while (end > 0 && g.measureText(`${text.slice(0, end)}…`).width > most) end--;
    if (end < 2) return;
    text = `${text.slice(0, end).trimEnd()}…`;
  }
  g.fillText(text, x, y);
}

// Of a long way down the first and the last folder say the most.
function fitTitle(g, names, x, y, most) {
  const last = names.at(-1);
  const ways = [names.join(" \\ "), ...(names.length > 2 ? [`${names[0]} \\ … \\ ${last}`] : []), ...(names.length > 1 ? [`… \\ ${last}`] : [])];
  fitText(g, ways.find((way) => g.measureText(way).width <= most) ?? last, x, y, most);
}

// A small dot in the colour of a tag.
function dot(g, x, y, colour, around) {
  g.beginPath();
  g.arc(x, y, 3.5, 0, 7);
  g.fillStyle = colour;
  g.fill();
  if (!around) return;
  g.strokeStyle = around;
  g.lineWidth = 1.5;
  g.stroke();
}

// A file: a flat piece of slate, a little lighter along the top.
function tile(g, b, colour, less = 0) {
  // Neighbours stand apart by what shows between them.
  const gap = b.w > 5 && b.h > 5 ? 1 : b.w > 2.5 && b.h > 2.5 ? 0.5 : 0;
  const [x, y, w, h] = [b.x + gap, b.y + gap, b.w - gap * 2, b.h - gap * 2];
  g.fillStyle = colour;
  if (w < 9 || h < 9) return g.fillRect(x, y, w, h);
  g.beginPath();
  g.roundRect(x, y, w, h, Math.min(4, w / 6, h / 6));
  g.fill();
  const light = g.createLinearGradient(0, y, 0, y + h);
  light.addColorStop(0, "rgba(255,255,255,.16)");
  light.addColorStop(0.5, "rgba(255,255,255,0)");
  light.addColorStop(1, "rgba(10,18,26,.16)");
  g.fillStyle = light;
  g.fill();
  if (!b.name || w < 44 || h < 20) return;
  g.fillStyle = "#12181d";
  g.font = `600 11.5px ${LETTERS}`;
  fitText(g, b.name, x + 7, y + 12, w - 14 - less);
  if (h < 38 || w < 54) return;
  g.font = `11px ${LETTERS}`;
  g.fillStyle = "rgba(18,24,29,.78)";
  fitText(g, size(b.size), x + 7, y + 27, w - 14);
}

class TreeMap {
  constructor(holder, { onPick, onHover, onOpen, pathOf }) {
    this.holder = holder;
    this.pathOf = pathOf;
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
      appear(this.canvas, { duration: LONG });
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
      const change = move(fresh, [{ opacity: 0 }, { opacity: 1 }], LONG, { easing: "ease-in-out" });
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
    const how = { duration: LONG * 1.25, easing: deeper ? TRAVEL : TRAVEL_BACK, fill: "both", direction: deeper ? "normal" : "reverse" };
    outer.style.zIndex = 0;
    inner.style.zIndex = 1;
    // What is around it goes early, before its names are stretched much.
    outer.animate([{ transform: "none", opacity: 1 }, { opacity: 0, offset: 0.5 }, { transform: far, opacity: 0 }], how);
    const last = inner.animate([{ transform: near, opacity: 0 }, { opacity: 1, offset: 0.55 }, { transform: "none", opacity: 1 }], how);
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
    this.boxes = layOut(this.map, this.root, this.pathOf(this.root), w, h);
    this.spots = new Map(this.boxes.map((b) => [b.node.join(), b]));
    this.draw();
    this.under = null;
    TreeMap.lay(this.over, null);
    TreeMap.lay(this.mark, this.picked ? this.spots.get(this.picked) : null);
  }

  draw() {
    const { clientWidth: w, clientHeight: h } = this.holder;
    if (!w || !h) return;
    const g = sharpen(this.canvas, w, h);
    const [panel, ink, soft] = ["panel", "ink", "soft"].map(colourFor);
    // Each folder is a shade further from the panel than the one around it.
    const face = Array.from({ length: 9 }, (_, i) => blend(panel, ink, 0.05 + i * 0.035));
    const hues = Array.from({ length: 6 }, (_, i) => colourFor(`hue-${i}`));
    const tagged = (b) => (tags.size && b.w > 16 && b.h > 16 ? tagsOf(b.path)[0] : null);
    g.textBaseline = "middle";
    for (const b of this.boxes) {
      if (b.deep === 0 || b.joined || b.w < 1 || b.h < 1) continue;
      const tag = tagged(b);
      if (b.file) {
        tile(g, b, colourOf(typeOf(b.name)), tag ? 14 : 0);
        if (tag) dot(g, b.x + b.w - 10, b.y + 12, hues[hueOf(tag)], "rgba(18,24,29,.75)");
        continue;
      }
      const gap = b.w > 8 && b.h > 8 ? 1 : 0;
      g.fillStyle = face[Math.min(b.deep - 1, 8)];
      g.beginPath();
      g.roundRect(b.x + gap, b.y + gap, b.w - gap * 2, b.h - gap * 2, Math.min(6, b.w / 6, b.h / 6));
      g.fill();
      if (!b.title) continue;
      const sum = size(b.size);
      g.font = `11px ${LETTERS}`;
      const wide = b.w > 130 ? g.measureText(sum).width + 14 : 0;
      if (wide) { g.fillStyle = soft; g.fillText(sum, b.x + b.w - wide + 6, b.y + 11); }
      g.fillStyle = ink;
      g.font = `600 11.5px ${LETTERS}`;
      const aside = tag ? 12 : 0;
      if (tag) dot(g, b.x + 11, b.y + 11, hues[hueOf(tag)]);
      fitTitle(g, b.title, b.x + 8 + aside, b.y + 11, b.w - 14 - wide - aside);
    }
  }
}
