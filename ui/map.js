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
function layOut(map, width, height) {
  const boxes = [];
  const place = (block, node, x, y, w, h) => {
    const [, name, size, file, inside] = block;
    const box = { name, size, file, node, x, y, w, h, title: 0 };
    boxes.push(box);
    if (!inside.length || w < 6 || h < 6) return;
    const title = node.length && w > 60 && h > 40 ? 16 : 0;
    box.title = title;
    const pad = node.length ? 2 : 0;
    const known = inside.reduce((sum, b) => sum + b[2], 0);
    // The last piece stands for everything too small to draw.
    const spots = squarify([...inside.map((b) => b[2]), Math.max(size - known, 0)],
      x + pad, y + pad + title, w - pad * 2, h - pad * 2 - title);
    inside.forEach((b, i) => {
      if (spots[i]) place(b, [...node, b[0]], ...spots[i]);
    });
  };
  place(map, [], 0, 0, width, height);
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
  constructor(holder, onPick, onHover) {
    this.canvas = document.createElement("canvas");
    this.canvas.setAttribute("role", "img");
    this.canvas.setAttribute("aria-label", "Map of the folders. The same information is in the list above.");
    holder.append(this.canvas);
    this.holder = holder;
    this.picked = "";
    this.boxes = [];
    this.canvas.onclick = (e) => {
      const box = this.at(e);
      if (box) onPick(box.node);
    };
    this.canvas.onmousemove = (e) => onHover(this.at(e));
    this.canvas.onmouseleave = () => onHover(null);
    this.watcher = new ResizeObserver(() => this.arrange());
    this.watcher.observe(holder);
  }

  show(map) { this.map = map; this.arrange(); }
  pick(node) { this.picked = node.join(); this.draw(); }
  close() { this.watcher.disconnect(); }

  at(e) {
    for (let i = this.boxes.length - 1; i > 0; i--) {
      const b = this.boxes[i];
      if (e.offsetX >= b.x && e.offsetX < b.x + b.w && e.offsetY >= b.y && e.offsetY < b.y + b.h) return b;
    }
    return null;
  }

  arrange() {
    const { clientWidth: w, clientHeight: h } = this.holder;
    if (!this.map || !w || !h) return;
    this.boxes = layOut(this.map, w, h);
    this.draw();
  }

  draw() {
    const { clientWidth: w, clientHeight: h } = this.holder;
    const sharp = window.devicePixelRatio || 1;
    this.canvas.width = Math.round(w * sharp);
    this.canvas.height = Math.round(h * sharp);
    const g = this.canvas.getContext("2d");
    g.scale(sharp, sharp);
    const style = getComputedStyle(document.documentElement);
    const [face, edge, ink] = ["--raised", "--edge", "--ink"].map((n) => style.getPropertyValue(n));
    g.textBaseline = "middle";
    g.font = '11px "Segoe UI Variable Text", "Segoe UI", sans-serif';
    let picked = null;
    for (const b of this.boxes) {
      if (b.node.join() === this.picked && b.node.length) picked = b;
      if (!b.node.length || b.w < 1 || b.h < 1) continue;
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
    if (picked) {
      g.strokeStyle = ink;
      g.lineWidth = 3;
      g.strokeRect(picked.x + 1.5, picked.y + 1.5, Math.max(picked.w - 3, 1), Math.max(picked.h - 3, 1));
    }
  }
}
