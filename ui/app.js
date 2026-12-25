"use strict";
// The page. It asks the program for things with ask() and hears back through
// receive(). Names from the disk only ever go in as text, never as HTML.

const main = document.getElementById("main");
const messageBox = document.getElementById("message");

const VERDICTS = {
  safe: "Safe to delete",
  yours: "Your call",
  keep: "Leave alone",
  unknown: "Not explained yet",
};
// Loose on top, bedrock at the bottom.
const ORDER = ["safe", "unknown", "yours", "keep"];

const state = {
  page: "storage",
  drives: null,
  scan: null, // running: { base, drive, whole, bytes, files }
  found: null,
  ready: false,
  filter: "all",
  open: -1,
  tools: null,
  target: null, // compression: { paths, problem, outcome, done }
  mover: null, // moving: { from, files, bytes, to, link, problem, moved }
  working: "", // which job on "Free up space" is running
  tree: null,
  stack: null,
};

// What the program passes along at the start: settings, admin and version.
const known = window.known || { settings: {}, admin: false, version: "" };
const settings = { look: "explained", colour: "windows", admin: false, ...known.settings };

const ask = (name, data = {}) => window.ipc.postMessage(JSON.stringify({ ask: name, ...data }));

// el("p.soft", { title: "x" }, "text", child, ...)
function el(kind, props, ...children) {
  const [tag, ...classes] = kind.split(".");
  const node = document.createElement(tag);
  if (classes.length) node.className = classes.join(" ");
  for (const [key, value] of Object.entries(props || {})) {
    if (key.startsWith("on")) node[key] = value;
    else if (value === true) node.setAttribute(key, "");
    else if (value !== false && value != null) node.setAttribute(key, value);
  }
  node.append(...children.flat().filter((c) => c != null && c !== false));
  return node;
}

function size(bytes) {
  // The same sums as Windows: 1 GB is 1024 MB.
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (bytes >= 1024 && unit < 4) { bytes /= 1024; unit++; }
  const digits = unit > 1 && bytes < 100 ? 1 : 0;
  if (unit && Number(bytes.toFixed(digits)) >= 1024 && unit < 4) { bytes /= 1024; unit++; }
  return `${bytes.toFixed(digits)} ${units[unit]}`;
}
const count = (n, one, many = one + "s") => `${n.toLocaleString("en-GB")} ${n === 1 ? one : many}`;

function say(text) {
  messageBox.textContent = text || "";
  messageBox.hidden = !text;
}

// ---- Drawing a page -------------------------------------------------------

function draw() {
  state.tree?.map.close();
  state.tree = null;
  state.stack?.close();
  state.stack = null;
  for (const button of document.querySelectorAll("nav button")) {
    const here = button.dataset.page === state.page;
    here ? button.setAttribute("aria-current", "page") : button.removeAttribute("aria-current");
  }
  main.className = "";
  main.scrollTop = 0;
  if (state.page === "settings") return drawSettings();
  if (state.page === "space") return drawSpace();
  if (state.page === "search") return drawSearch();
  if (state.page === "copies") return drawCopies();
  if (state.page === "changes") return drawChanges();
  if (state.scan) return drawScan();
  if (!state.found) return drawStart();
  main.className = "fixed";
  if (settings.look === "tree") drawTree();
  else drawCut();
}

// A drive as a clear block, filled with slate as far as it is full.
function block(width, height, full, slabs, seed = 0) {
  const canvas = el("canvas", { "aria-hidden": "true" });
  canvas.paint = (now = full) => {
    const g = sharpen(canvas, width, height);
    const a = width * 0.4;
    const b = a * FLAT;
    const room = height - b * 2 - 14;
    const floor = height - b - 8;
    const x = width / 2;
    shadow(g, x, floor, a);
    let y = floor;
    // Plain slate: nothing is known about what is inside yet.
    const rock = colourFor("unknown");
    const height1 = (room * now) / slabs;
    if (now > 0) {
      for (let i = 0; i < slabs; i++) {
        y -= height1;
        slab(g, { x: x + ((i * 5) % 4) - 2, y, a: a - 2 - ((i * 3) % 5), thick: height1, colour: shadeHex(rock, 0.82 + ((i * 7) % 5) * 0.06), seed: seed + i });
      }
    }
    if (now < 1) ghost(g, x, floor - room, a, room * (1 - now), "rgba(140,165,185,.5)");
  };
  canvas.paint();
  return canvas;
}

function drawStart() {
  const drives = state.drives;
  main.replaceChildren(el("div.start", null,
    el("h1", null, "What do you want to look through?"),
    el("p.soft", null, "Scanning only reads names and sizes. Nothing is changed or sent anywhere."),
    el("div.drives", null, (drives || []).map((d, i) =>
      el("button.drive.panel", { onclick: () => ask("scan", { drive: d.letter }) },
        block(210, 165, 1 - d.free / d.total, 6, i * 11),
        el("b", null, d.label ? `${d.label} (${d.letter})` : `Drive ${d.letter}`),
        el("span.soft", null, `${size(d.free)} free of ${size(d.total)}`)))),
    drives && !drives.length && el("p", null, "No drives were found."),
    el("div.wide.panel", null,
      el("div", null, el("h2", null, "Just one folder"),
        el("p.soft", null, "See what is taking up space inside any folder.")),
      el("button.button", { onclick: () => ask("scan_folder") }, icon("folder"), "Choose a folder")),
    !known.admin && el("div.wide.panel.gap", null,
      el("div", null, el("h2", null, "Scan as administrator"),
        el("p.soft", null, "Much faster on most drives, and it includes the folders Windows keeps private.")),
      el("button.button", { onclick: () => ask("admin") }, icon("shield"), "Restart as administrator"))));
}

function drawScan() {
  const s = state.scan;
  const line = el("p.soft", { role: "status" });
  const picture = block(300, 300, 0, 14);
  main.replaceChildren(el("div.busy", null, picture,
    el("h1", null, `Looking through ${s.base}`), line,
    el("div.row-of-buttons", null, el("button.button", { onclick: () => ask("stop") }, "Stop"))));
  s.update = () => {
    line.textContent = `${count(s.files, "file")} so far, taking up ${size(s.bytes)}.`;
    // A folder's size isn't known yet, so its block fills ever more slowly.
    const full = s.whole && s.drive
      ? s.bytes / Math.max(1, s.drive.total - s.drive.free)
      : 1 - 1 / (1 + s.files / 20000);
    picture.paint(Math.min(1, full));
  };
  s.update();
}

// What was scanned, its size, and for a folder where it is.
function heading(f) {
  if (f.whole && f.drive) return [`${f.base} has ${size(f.drive.free)} free of ${size(f.drive.total)}`, ""];
  return [`${f.base.split("\\").pop()} takes up ${size(f.counted)}`, f.base];
}

const scanAgain = () => el("button.button", {
  onclick: () => { state.found = null; say(); ask("drives"); draw(); },
}, icon("drive"), "Scan something else");

// ---- The explained look ---------------------------------------------------

function drawCut() {
  const f = state.found;
  const totals = { safe: 0, yours: 0, keep: 0, unknown: 0 };
  for (const item of f.items) totals[item.verdict] += item.size;

  const used = f.whole && f.drive ? f.drive.total - f.drive.free : f.counted;
  const [title, place] = heading(f);
  const safe = totals.safe
    ? `${size(totals.safe)} of what's here is safe to delete.`
    : "Nothing large here is known to be safe to delete.";

  const filters = el("div.totals", { role: "group", "aria-label": "Show only" },
    Object.keys(totals).filter((v) => totals[v]).map((v) => el(`button.total.panel.${v}`, {
      "aria-pressed": String(state.filter === v),
      onclick: () => { state.filter = state.filter === v ? "all" : v; state.open = -1; fill(); },
    }, el("span.figure", null, size(totals[v])), VERDICTS[v])));

  const list = el("div.list.panel");
  const fill = () => {
    for (const button of filters.children) {
      button.setAttribute("aria-pressed", String(button.classList.contains(state.filter)));
    }
    list.replaceChildren(...f.items.flatMap((item, i) =>
      state.filter === "all" || item.verdict === state.filter ? [row(item, i)] : []));
    if (state.filter === "all") {
      const unseen = f.whole && f.drive ? Math.max(0, used - f.counted) : 0;
      list.append(el("p.soft.end", null,
        `Smaller things add up to ${size(f.small)}.`,
        // Rounding and disk blocks always leave a little; only mention a lot.
        unseen > used * 0.01 && ` Another ${size(unseen)} is in places Windows keeps private, such as restore points and other accounts.${known.admin ? "" : " Scan as administrator to see those."}`));
    }
    state.stack?.pick(state.open < 0 ? null : state.open);
  };
  state.fill = fill;

  const holder = el("div.stack");
  main.replaceChildren(
    el("div.top", null, el("div", null, el("h1", null, title), place && el("p.soft.targets", null, place), el("p.soft", null, safe)), scanAgain()),
    el("div.cut", null, holder, el("div.side", null, filters, list)));

  const layers = ORDER.flatMap((v) => f.items.flatMap((item, i) =>
    item.verdict === v ? [{ kind: v, name: item.name, size: item.size, note: size(item.size), id: i }] : []));
  const rest = used - layers.reduce((sum, l) => sum + l.size, 0);
  if (rest > 0) layers.push({ kind: "edge", name: "Everything else", size: rest, note: size(rest), id: null });
  state.stack = new Stack(holder, layers, {
    free: f.whole && f.drive ? f.drive.free : 0,
    freeNote: f.drive ? size(f.drive.free) : "",
    settle: !!state.settle,
    onPick: (i) => {
      if (state.filter !== "all" && state.filter !== f.items[i].verdict) { state.filter = "all"; fill(); }
      toggle(i, true);
    },
  });
  fill();
}

function row(item, i) {
  const open = state.open === i;
  const button = el("button", {
    "aria-expanded": String(open),
    onclick: () => toggle(i),
    onmouseenter: () => state.stack?.point(state.stack.layers.find((l) => l.id === i) || null),
    onmouseleave: () => state.stack?.point(null),
  },
    el("span.badge", null, icon(item.icon)),
    el("span.name", null, el("b", null, item.name), el("span", null, item.paths[0])),
    el("span.figure", null, size(item.size)));
  const box = el(`div.item.${item.verdict}`, { "data-item": i }, button);
  if (open) { box.classList.add("open"); box.append(about(item, i)); }
  return box;
}

function toggle(i, scroll) {
  const last = state.open;
  state.open = last === i && !scroll ? -1 : i;
  for (const at of new Set([last, i])) {
    const old = main.querySelector(`.item[data-item="${at}"]`);
    if (!old) continue;
    const had = old.contains(document.activeElement);
    const now = row(state.found.items[at], at);
    old.replaceWith(now);
    if (had) now.firstChild.focus();
    if (scroll && at === i) now.scrollIntoView({ block: "nearest" });
  }
  state.stack?.pick(state.open < 0 ? null : state.open);
}

function about(item, i) {
  const tools = {
    "recycle-bin": "Empty it in Free up space",
    "page-file": "Limit it in Free up space",
    hibernation: "Change it in Free up space",
  };
  const PATHS = 5;
  const part = (term, text) => text && [el("div", null, el("dt", null, term), el("dd", null, text))];
  return el("div.about", null,
    el("dl", null,
      part(VERDICTS[item.verdict], item.what || "Nobody has written an explanation for this yet. Look inside before you decide."),
      part("If you delete it", item.if_deleted),
      part("How to do it", item.how)),
    item.paths.length > 1 && el("ul.paths", null,
      item.paths.slice(0, PATHS).map((path, n) => el("li", null,
        el("button", { title: "Show in File Explorer", onclick: () => ask("open_item", { item: i, path: n }) }, path))),
      item.paths.length > PATHS && el("li.soft", null, `and ${item.paths.length - PATHS} more`)),
    el("div.row-of-buttons", null,
      el("button.button", { onclick: () => ask("open_item", { item: i, path: 0 }) }, icon("folder"), "Show in File Explorer"),
      item.compress && el("button.button", { onclick: () => aim("compress_item", { item: i }) }, icon("squeeze"), "Shrink in place"),
      item.compress && item.paths.length === 1 && el("button.button", { onclick: () => shift("move_item", { item: i }) }, icon("move"), "Move to another drive"),
      item.tool && el("button.button", { onclick: () => go("space") }, icon("squeeze"), tools[item.tool]),
      item.pattern && el("button.quiet", {
        title: "A starter file for adding this folder to Stowaway",
        onclick: (e) => copy(starter(item), e.target),
      }, "Copy a blank explanation")));
}

// A file ready to be filled in and sent to the project.
function starter(item) {
  return [
    `name = ${JSON.stringify(item.name)}`,
    'verdict = "yours" # safe, yours or keep',
    `paths = [${JSON.stringify(item.pattern)}]`,
    'what = ""',
    'if_deleted = ""',
    'how = ""',
    'icon = "folder"',
    "",
  ].join("\n");
}

function copy(text, button) {
  const box = el("textarea");
  box.value = text;
  document.body.append(box);
  box.select();
  const worked = document.execCommand("copy");
  box.remove();
  button.textContent = worked ? "Copied" : "Couldn't copy";
}

// ---- The tree and map look ------------------------------------------------

function drawTree() {
  const f = state.found;
  const rows = el("div", { role: "tree", "aria-label": "Folders" });
  const holder = el("div.map.panel");
  const where = el("span.soft", null, "Click a block or a row. Double-click a row to open a folder.");
  const buttons = el("div.row-of-buttons");
  const head = (cells) => el("div.line.head", null, cells.map((c) => el("span", null, c)));

  const [title, place] = heading(f);
  main.replaceChildren(el("div.top", null, el("div", null, el("h1", null, title), place && el("p.soft", null, place)), scanAgain()), el("div.tree", null,
    el("div.panes", null,
      el("div.pane.panel", null, head(["Folder", "Share of its folder", "Size", "Files"]), rows),
      el("div.pane.types.panel", null, head(["File type", "Size", "Files"]), f.types.map((t) => {
        const dot = el("i.dot");
        dot.style.background = colourOf(t.name);
        return el(t.name ? "button.line" : "div.line", t.name && {
          title: "Find these files", onclick: () => searchFor(`ext:${t.name} path:"${f.base}"`),
        }, el("span", null, dot, t.name ? `.${t.name}` : "No type"),
          el("span", null, size(t.size)), el("span", null, t.files.toLocaleString("en-GB")));
      }))),
    holder,
    el("div.under", null, where, buttons)));

  const tree = state.tree = {
    rows, where, buttons, picked: null, waiting: null, hint: where.textContent,
    map: new TreeMap(holder, (node) => reveal(node), (box) => {
      where.textContent = box ? `${pathOf(box.node)}  ${size(box.size)}` : tree.hint;
    }),
    names: new Map([["", { name: f.base }]]),
  };
  rows.append(line([], { name: f.base, size: f.counted, files: f.files, file: false, open: true }, f.counted));
  if (state.ready) startTree();
}

function startTree() {
  const root = state.tree?.rows.firstChild;
  if (!root) return;
  ask("map", { node: [] });
  expand(root, true);
}

function pathOf(node) {
  // The map can show folders the list hasn't opened, so look in both.
  const names = [state.found.base];
  let block = state.tree.map.map;
  for (let i = 0; i < node.length; i++) {
    const known = state.tree.names.get(node.slice(0, i + 1).join());
    block = block?.[4].find((b) => b[0] === node[i]);
    names.push(known ? known.name : block ? block[1] : "…");
  }
  return names.join("\\");
}

function line(node, kid, around) {
  const share = around ? (kid.size / around) * 100 : 0;
  const bar = el("i");
  bar.style.width = `${share}%`;
  const row = el("div.line", {
    role: "treeitem", tabindex: node.length ? -1 : 0,
    "aria-level": node.length + 1, "aria-expanded": kid.open ? "false" : null, "aria-selected": "false",
    onclick: (e) => {
      choose(row);
      if (e.target.classList.contains("can")) expand(row);
    },
    ondblclick: (e) => { if (!e.target.classList.contains("can")) expand(row); },
  },
    el("div.name", null, el(kid.open ? "i.can" : "i"), icon(kid.file ? "doc" : node.length ? "folder" : "drive"), el("span", { title: kid.name }, kid.name)),
    el("div.share", null, bar, el("span", null, `${share.toFixed(share < 10 ? 1 : 0)}%`)),
    el("span", null, size(kid.size)),
    el("span", null, kid.file ? "" : kid.files.toLocaleString("en-GB")));
  row.style.setProperty("--deep", node.length);
  row.node = node;
  row.kid = kid;
  return row;
}

function choose(row) {
  const tree = state.tree;
  if (!row.node) return;
  if (tree.picked) { tree.picked.setAttribute("aria-selected", "false"); tree.picked.tabIndex = -1; }
  tree.picked = row;
  row.setAttribute("aria-selected", "true");
  row.tabIndex = 0;
  row.focus({ preventScroll: true });
  row.scrollIntoView({ block: "nearest" });
  tree.map.pick(row.node);
  tree.hint = `${pathOf(row.node)}  ${size(row.kid.size)}`;
  tree.where.textContent = tree.hint;
  tree.buttons.replaceChildren(
    el("button.button", { onclick: () => ask("open_node", { node: row.node }) }, "Show in File Explorer"),
    ...(row.kid.file || !row.node.length ? [] : [
      el("button.button", { onclick: () => aim("compress_node", { node: row.node }) }, "Shrink in place"),
      el("button.button", { onclick: () => shift("move_node", { node: row.node }) }, "Move to another drive")]));
}

function expand(row, only) {
  if (!row.kid?.open) return;
  if (row.getAttribute("aria-expanded") === "true") {
    if (only) return;
    row.setAttribute("aria-expanded", "false");
    const deep = row.node.length;
    while (row.nextSibling && Number(row.nextSibling.ariaLevel) > deep + 1) {
      const gone = row.nextSibling;
      if (gone === state.tree.picked) choose(row);
      gone.remove();
    }
    return;
  }
  ask("kids", { node: row.node });
}

const rowAt = (node) => [...state.tree.rows.children].find((r) => r.node?.join() === node.join());

// Opens folders one after another until the wanted row is there.
function reveal(node) {
  const tree = state.tree;
  tree.waiting = null;
  for (let i = 0; i <= node.length; i++) {
    const row = rowAt(node.slice(0, i));
    if (!row) return;
    if (i === node.length) return choose(row);
    if (row.getAttribute("aria-expanded") !== "true") {
      tree.waiting = node;
      return expand(row, true);
    }
  }
}

function gotKids({ node, kids }) {
  const row = state.tree && rowAt(node);
  if (!row || row.getAttribute("aria-expanded") === "true") return;
  row.setAttribute("aria-expanded", "true");
  const lines = kids.shown.map((kid, i) => {
    state.tree.names.set([...node, i].join(), kid);
    return line([...node, i], kid, row.kid.size);
  });
  if (kids.rest > 0) {
    const rest = line([...node, -1], { name: "Smaller files", size: kids.rest, files: kids.rest_files }, row.kid.size);
    rest.node = null;
    rest.classList.add("soft");
    lines.push(rest);
  }
  row.after(...lines);
  if (state.tree.waiting) reveal(state.tree.waiting);
}

function treeKeys(e) {
  const row = e.target.closest?.(".line[role=treeitem]");
  if (!row || !state.tree) return;
  const open = row.getAttribute("aria-expanded");
  const near = (way) => {
    let next = row[way];
    while (next && !next.node) next = next[way];
    if (next) choose(next);
  };
  if (e.key === "ArrowDown") near("nextSibling");
  else if (e.key === "ArrowUp") near("previousSibling");
  else if (e.key === "ArrowRight") open === "false" ? expand(row) : open && near("nextSibling");
  else if (e.key === "ArrowLeft") {
    if (open === "true") expand(row);
    else if (row.node?.length) choose(rowAt(row.node.slice(0, -1)));
  } else if (e.key === "Enter") ask("open_node", { node: row.node });
  else return;
  e.preventDefault();
}

// ---- Free up space --------------------------------------------------------

function aim(name, data) {
  state.target = null;
  state.mover = null;
  state.working = "aim";
  ask(name, data);
  go("space");
}

// The same for moving a folder.
function shift(name, data) {
  state.mover = null;
  state.working = "measure";
  ask(name, data);
  go("space");
}

function act(label, name, data, working, primary) {
  return el(primary ? "button.button.main" : "button.button", {
    disabled: !!state.working || !!state.scan,
    onclick: () => { say(); state.working = working; ask(name, data); drawSpace(); },
  }, label);
}

// The slab in each picture is as thick as the file is large.
function job(title, kind, bytes, text, ...buttons) {
  const thick = bytes ? Math.min(52, 5 + (bytes / 2 ** 30) * 2.6) : 0;
  return el("section.job.panel", null,
    pile(190, 128, thick ? [["unknown", 6], [kind, thick]] : [["unknown", 6]], 76),
    el("h2", null, title), el("span.figure", null, size(bytes)), el("p.soft", null, text),
    buttons.some(Boolean) && el("div.row-of-buttons", null, buttons));
}

function drawSpace() {
  const t = state.tools;
  const jobs = [drawMove(), drawShrink()];
  // What was just started from a scan comes first.
  if (state.target && !state.mover) jobs.reverse();
  if (t) {
    jobs.push(job("Recycle Bin", "yours", t.bin_size,
      t.bin_items
        ? `Holds ${count(t.bin_items, "deleted item")} from all your drives. Emptying it can't be undone, so Windows asks you to confirm.`
        : "It's empty.",
      t.bin_items > 0 && act("Empty the Recycle Bin", "empty_bin", {}, "bin")));

    jobs.push(job("Hibernation file", "yours", t.hibernation_size, {
      full: "Windows saves memory to this file when the PC hibernates, and for fast start-up. The smaller version keeps fast start-up but not hibernation.",
      reduced: "This is the smaller version. Fast start-up works, hibernation doesn't.",
      off: "Hibernation and fast start-up are off, so there is no file.",
    }[t.hibernation],
      t.hibernation === "full" && act("Make it smaller", "hibernation", { to: "reduced" }, "hibernation"),
      t.hibernation !== "off" && act("Turn it off", "hibernation", { to: "off" }, "hibernation"),
      t.hibernation !== "full" && act(t.hibernation === "off" ? "Turn it on" : "Bring hibernation back", "hibernation", { to: "full" }, "hibernation")));

    jobs.push(job("Page file", "keep", t.page_size, {
      automatic: t.page_limit
        ? `Windows uses this when memory runs short. Going by the most this PC has needed since it last started, up to ${t.page_limit} GB is enough. If a program ever says memory is low, put it back.`
        : "Windows uses this when memory runs short. It's already about as small as it should be.",
      limited: "You have limited this file. If a program says memory is low, let Windows choose the size again.",
      custom: "This was set up by hand, so Stowaway leaves it alone. You can change it in Windows' advanced system settings.",
    }[t.page],
      t.page === "automatic" && t.page_limit > 0 && act(`Limit it to ${t.page_limit} GB`, "page_file", { limit: true }, "page"),
      t.page === "limited" && act("Let Windows choose", "page_file", { limit: false }, "page")));
  }
  main.replaceChildren(el("div.page", null,
    el("h1", null, "Free up space"),
    el("p.soft", null, "Nothing here happens until you press a button."),
    el("div.jobs", null, jobs),
    t && el("p.soft", null, "The hibernation and page files belong to Windows, so it asks for permission before changing them.")));
}

function compare(before, after, names) {
  const HIGH = 62;
  const one = (name, bytes, kind) => {
    const thick = Math.max(4, before ? (bytes / before) * HIGH : HIGH);
    return el("div", null, pile(136, 122, [[kind, thick]], 58), el("span.figure", null, size(bytes)), el("p.soft", null, name));
  };
  return el("div.compare", null, one(names[0], before, "unknown"), one(names[1], after, "safe"));
}

function drawShrink() {
  const t = state.target;
  const working = state.working;
  const body = [el("h2", null, "Shrink a folder in place"), el("p.soft", null,
    "Windows can store files in a smaller form that every program still opens as normal. It works well on games and programs, and hardly at all on videos, photos and music. You can undo it.")];
  let picture = compare(100 * 2 ** 30, 63 * 2 ** 30, ["", ""]);
  for (const text of picture.querySelectorAll(".figure, p")) text.remove();
  const box = () => el("section.job.shrink.panel", null, el("div", null, body), picture);
  const choose = (label) => el("div.row-of-buttons", null, act(label, "compress_pick", {}, "pick", true));

  if (t) body.push(el("p.targets", null, t.paths.slice(0, 3).join(", ") + (t.paths.length > 3 ? ` and ${t.paths.length - 3} more` : "")));
  if (working === "aim") {
    body.push(el("p", { role: "status" }, "Working out how much it would save."));
    return box();
  }
  if (working === "shrink" || working === "undo") {
    state.line = el("p", { role: "status" }, working === "shrink" ? "Shrinking." : "Putting files back.");
    body.push(state.line, el("div.row-of-buttons", null, el("button.button", { onclick: () => ask("stop") }, "Stop")));
    return box();
  }
  if (t?.problem) body.push(el("p", null, t.problem));
  if (!t?.outcome) {
    body.push(choose("Choose a folder"));
    return box();
  }

  const { before, after, changed, refused, already } = t.outcome;
  const saved = before - after;
  const worth = saved > before * 0.02 && saved > 2 ** 20;
  const early = t.stopped ? "Stopped early. " : "";
  if (t.done === "shrunk") {
    body.push(el("p", null, `${early}Saved ${size(Math.max(0, saved))} across ${count(changed, "file")}.`,
      refused > 0 && ` ${count(refused, "file")} couldn't be changed, because they are in use or need an administrator.`));
  } else if (t.done === "undone") {
    body.push(el("p", null, `${early}${count(changed, "file")} back to full size.`,
      refused > 0 && ` ${count(refused, "file")} couldn't be changed, because they are in use or need an administrator.`));
  } else if (!worth) {
    body.push(el("p", null, already
      ? "This folder is already shrunk."
      : "Shrinking this folder would save almost nothing, so it isn't worth doing."));
  }
  picture = compare(before, after, t.done ? ["Before", "Now"] : ["Now", "After, roughly"]);
  body.push(el("div.row-of-buttons", null,
    !t.done && worth && act(`Shrink and save about ${size(saved)}`, "shrink", {}, "shrink", true),
    ((!t.done && already > 0) || (t.done === "shrunk" && changed > 0)) && act("Undo", "undo", {}, "undo"),
    act("Choose another folder", "compress_pick", {}, "pick")));
  return box();
}

function drawMove() {
  const m = state.mover;
  const working = state.working;
  const body = [el("h2", null, "Move a folder to another drive"), el("p.soft", null,
    "The folder is copied and every file compared before the original is removed. A link can stay behind, so games and programs still find it where it was.")];
  const thick = m?.bytes ? Math.min(58, 8 + (m.bytes / 2 ** 30) * 1.200) : 34;
  const side = (kind, name) => el("div", null, pile(136, 122, kind ? [["unknown", 8], [kind, thick]] : [["unknown", 8]], 58),
    name && el("span.figure", null, name));
  const drive = (path) => path?.slice(0, 2).toUpperCase();
  const there = !!m?.moved;
  const box = () => el("section.job.shrink.panel", null, el("div", null, body),
    el("div.compare", null, side(there ? null : "yours", drive(m?.from)), side(there || !m ? "safe" : null, drive(m?.moved?.to || m?.to))));

  if (m) body.push(el("p.targets", null, m.from));
  if (working === "measure") {
    body.push(el("p", { role: "status" }, "Checking what is in it."));
    return box();
  }
  if (working === "move") {
    state.line = el("p", { role: "status" }, "Copying.");
    body.push(state.line, el("div.row-of-buttons", null, el("button.button", { onclick: () => ask("stop") }, "Stop")));
    return box();
  }
  if (there) {
    const { files, bytes, to, link, leftover } = m.moved;
    body.push(el("p", null, `Moved ${count(files, "file")}, ${size(bytes)}, to ${to}.`,
      link && " The old place now links to it. Don't delete the new folder, because that is where the files are."),
      leftover && el("p", null, `Some of the original couldn't be deleted. The copy is complete, so you can delete ${leftover} yourself.`),
      el("div.row-of-buttons", null, act("Move another folder", "move_pick", {}, "pick")));
    return box();
  }
  if (m?.files != null) body.push(el("p.soft", null, `${count(m.files, "file")}, ${size(m.bytes)}`));
  if (m?.to) body.push(el("p", null, `It will go to ${m.to}`));
  if (m?.problem) body.push(el("p", null, m.problem));

  const ready = m?.to && !m.problem;
  let link = null;
  if (ready && m.link) {
    link = el("input", { type: "checkbox", id: "link", checked: true });
    body.push(el("label.tick", null, link, "Leave a link so programs still find it"));
  }
  body.push(el("div.row-of-buttons", null,
    ready && el("button.button.main", {
      disabled: !!working,
      onclick: () => {
        const leave = !!link?.checked;
        say();
        state.working = "move";
        ask("move", { link: leave });
        drawSpace();
      },
    }, "Move it"),
    m?.files != null && act(m.to ? "Put it somewhere else" : "Choose where to put it", "move_to", {}, "pick", !ready),
    act(m ? "Choose another folder" : "Choose a folder", "move_pick", {}, "pick", !m)));
  return box();
}

// ---- Settings -------------------------------------------------------------

function smallMap() {
  const canvas = el("canvas", { "aria-hidden": "true" });
  canvas.paint = () => {
    const g = sharpen(canvas, 250, 130);
    const types = ["pak", "mp4", "dll", "zip", "jpg", "wav", "exe", "bin", "pak", "mp4", "cab", "dll"];
    squarify([34, 22, 17, 13, 11, 9, 7, 6, 5, 4, 3, 2], 0, 0, 250, 130)
      .forEach(([x, y, w, h], i) => cushion(g, x, y, w, h, colourOf(types[i])));
  };
  canvas.paint();
  return canvas;
}

function drawSettings() {
  const pick = (key, value) => el("input", {
    type: "radio", name: key, value, checked: settings[key] === value,
    onchange: () => {
      settings[key] = value;
      ask("save", settings);
      paint();
    },
  });
  const look = (value, name, note, picture) => el("label.choice.panel", null, pick("look", value),
    el("div.picture", null, picture), el("b", null, name), el("span.soft", null, note));
  const colour = (value, name, swatch) => el("label.choice.swatch.panel", null, pick("colour", value), el(`i.${swatch}`), name);
  main.replaceChildren(el("div.page", null, el("h1", null, "Settings"),
    el("fieldset", null, el("legend", null, "How to show a scan"), el("div.looks", null,
      look("explained", "Explained", "What each thing is and whether it can go, beside the drive as a stack.",
        pile(190, 160, [["keep", 17], ["yours", 34], ["yours", 14], ["unknown", 7], ["safe", 11]], 78)),
      look("tree", "Folder tree and map", "Every folder with its size, and a block map underneath. Good if you know your way around.", smallMap()))),
    el("fieldset", null, el("legend", null, "Colours"), el("div.colours", null,
      colour("windows", "Same as Windows", "windows"), colour("light", "Light", "light"), colour("dark", "Dark", "dark-one"))),
    el("fieldset", null, el("legend", null, "Administrator"), el("div.wide.panel", null,
      el("div", null,
        el("p", null, known.admin ? "Stowaway is running as administrator." : "Drives are read much faster, and folders Windows keeps private are counted too."),
        el("label.tick", null, el("input", {
          type: "checkbox", checked: settings.admin,
          onchange: (e) => { settings.admin = e.target.checked; ask("save", settings); },
        }), "Always open as administrator (Windows asks each time)")),
      !known.admin && el("button.button", { onclick: () => ask("admin") }, icon("shield"), "Restart as administrator"))),
    el("p.soft.end", null, `Stowaway ${known.version}. It works offline and has no ads or tracking. It remembers folder sizes from earlier scans on this PC only.`)));
}

const prefersDark = matchMedia("(prefers-color-scheme: dark)");
function paint() {
  const dark = settings.colour === "dark" || (settings.colour === "windows" && prefersDark.matches);
  document.documentElement.classList.toggle("dark", dark);
  ask("look", { dark });
  state.tree?.map.draw();
  state.stack?.wake();
  for (const canvas of main.querySelectorAll("canvas")) canvas.paint?.();
}
prefersDark.onchange = paint;

// ---- What the program says ------------------------------------------------

const hear = {
  drives({ drives }) { state.drives = drives; if (state.page === "storage" && !state.found && !state.scan) draw(); },
  scanning(s) {
    say();
    state.scan = { ...s, bytes: 0, files: 0 };
    state.page = "storage";
    draw();
  },
  progress({ bytes, files }) {
    if (state.scan) {
      Object.assign(state.scan, { bytes, files });
      if (state.page === "storage") state.scan.update?.();
    } else if (["shrink", "undo", "move"].includes(state.working) && state.line) {
      state.line.textContent = `${count(files, "file")} done, ${size(bytes)} in all.`;
    } else if (state.working === "copies" && state.line) {
      state.line.textContent = state.comparing ? `Comparing files, ${size(bytes)} read so far.` : `Reading names, ${count(files, "file")} so far.`;
    }
  },
  stopped() { state.scan = null; ask("drives"); draw(); },
  found(f) {
    Object.assign(state, { scan: null, found: f, ready: false, filter: "all", open: -1, target: null });
    state.settle = true;
    draw();
    state.settle = false;
  },
  ready() { state.ready = true; startTree(); },
  kids: gotKids,
  map({ map }) { state.tree?.map.show(map); },
  tools({ status, problem }) {
    state.tools = status;
    if (problem) say(problem);
    if (state.page === "space") drawSpace();
  },
  target({ paths, problem }) {
    state.target = { paths, problem };
    state.working = problem ? "" : "aim";
    if (state.page === "space") drawSpace();
  },
  estimate({ outcome }) { finish({ outcome }); },
  shrunk({ outcome, stopped }) { finish({ outcome, stopped, done: "shrunk" }); },
  undone({ outcome, stopped }) { finish({ outcome, stopped, done: "undone" }); },
  move_from(m) {
    state.mover = m;
    state.working = m.files == null && !m.problem ? "measure" : "";
    if (state.page === "space") drawSpace();
  },
  move_to({ to, link, problem }) {
    Object.assign(state.mover ??= {}, { to, link, problem });
    state.working = "";
    if (state.page === "space") drawSpace();
  },
  moved({ moved }) {
    state.mover = { ...state.mover, moved };
    state.working = "";
    if (state.page === "space") drawSpace();
  },
  message({ text }) { say(text); },
  failed() { state.scan = null; state.working = ""; find.reading = ""; say("Something went wrong, so that was stopped. Your files are fine. Try again."); draw(); },
  idle() {
    if (!state.working) return;
    state.working = "";
    if (["space", "copies"].includes(state.page)) draw();
  },
};

function finish(result) {
  state.target = { paths: state.target?.paths || [], ...result };
  state.working = "";
  if (state.page === "space") drawSpace();
}

window.receive = (message) => hear[message.tell]?.(message);

function go(page) {
  state.page = page;
  if (page === "space") ask("tools");
  say();
  draw();
}

for (const button of document.querySelectorAll("nav button")) {
  button.prepend(icon(button.dataset.icon));
  button.onclick = () => go(button.dataset.page);
}
// The usual browser menu has nothing useful in it here.
addEventListener("contextmenu", (e) => e.preventDefault());
