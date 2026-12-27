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
  flow: 0, // how many bytes of it are done
  fresh: false, // its result has just come in
  tree: null,
  stack: null,
  startup: null, // how Windows opens Stowaway: { start, menu }
  opening: !!window.known?.first, // a scan is about to start by itself
};

// What the program passes along at the start: settings, version, and the first
// thing to scan if there is one.
const known = window.known || { settings: {}, version: "" };
const settings = { look: "explained", inside: "stack", colour: "windows", motion: "windows", admin: false, remember: true, updates: true, first: null, full: true, ...known.settings };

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
  if (messageBox.textContent === (text || "") && messageBox.hidden === !text) return;
  const top = main.getBoundingClientRect().top;
  // What has popped out covers the page, so it says it as well.
  if (pop) { pop.note.textContent = text || ""; pop.note.hidden = !text; }
  messageBox.textContent = text || "";
  messageBox.hidden = !text;
  // The page makes room for it, or moves back up.
  const by = top - main.getBoundingClientRect().top;
  if (by) move(main, [{ transform: `translateY(${by}px)` }, { transform: "none" }], LONG, { easing: TRAVEL });
  if (text) appear(messageBox, { delay: by ? QUICK : 0, fill: "backwards" });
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
  markMenu();
  main.className = "";
  main.scrollTop = 0;
  if (state.page === "settings") return drawSettings();
  if (state.page === "space") return drawSpace();
  if (state.page === "search") return drawSearch();
  if (state.page === "copies") return drawCopies();
  if (state.page === "changes") return drawChanges();
  if (state.scan) return drawScan();
  if (!state.found) return state.opening ? main.replaceChildren() : drawStart();
  main.className = "fixed";
  if (settings.look === "tree") drawTree();
  else drawCut();
}

const seen = new Set(); // drives that have been drawn before

// The window itself never has those rights. Windows gives them to a second,
// smaller part that only reads drives.
const adminButton = () => state.admin
  ? el("p.soft", null, "On until you close Stowaway")
  : el("button.button", { onclick: () => ask("admin") }, icon("shield"), "Turn on");

// Windows asks first, if it hasn't yet, and then the drive is read again.
function seeAll(drive) {
  if (state.admin) return ask("scan", { drive });
  state.again = drive;
  ask("admin");
}

function drawStart() {
  const drives = state.drives;
  main.replaceChildren(el("div.start", null,
    el("h1", null, "What do you want to look through?"),
    el("p.soft", null, "Scanning only reads names and sizes. Nothing is changed or sent anywhere."),
    el("div.drives", null, (drives || []).map((d, i) =>
      el("button.drive.panel", { onclick: () => state.scan || ask("scan", { drive: d.letter }) },
        pour(210, 165, 6, { seed: i * 11, full: 1 - d.free / d.total, still: seen.has(d.letter) }),
        el("b", null, d.label ? `${d.label} (${d.letter})` : `Drive ${d.letter}`),
        el("span.soft", null, `${size(d.free)} free of ${size(d.total)}`)))),
    drives && !drives.length && el("p", null, "No drives were found."),
    newsPanel(false),
    el("div.wide.panel", null,
      el("div", null, el("h2", null, "Just one folder"),
        el("p.soft", null, "See what is taking up space inside any folder.")),
      el("button.button", { onclick: () => ask("scan_folder") }, icon("folder"), "Choose a folder")),
    el("div.wide.panel.gap", null,
      el("div", null, el("h2", null, "Scan as administrator"),
        el("p.soft", null, "Includes the folders Windows keeps private, and makes a first scan quicker.")),
      adminButton())));
  for (const d of drives || []) seen.add(d.letter);
}

function drawScan() {
  const s = state.scan;
  const line = el("p.soft");
  const picture = pour(300, 300, 20, { goal: 0 });
  main.replaceChildren(el("div.busy", null, picture,
    el("h1", null, `Looking through ${s.base}`), line,
    el("div.row-of-buttons", null, el("button.button", { onclick: () => ask("stop") }, "Stop"))));
  let bytes = 0;
  follow(line, () => s.bytes, (now) => { bytes = now; });
  follow(line, () => s.files, (files) => {
    line.textContent = `${count(Math.round(files), "file")} so far, taking up ${size(bytes)}.`;
    // A folder's size isn't known yet, so its block fills ever more slowly.
    picture.goal = Math.min(1, s.whole && s.drive
      ? bytes / Math.max(1, s.drive.total - s.drive.free)
      : 1 - 1 / (1 + files / 20000));
    picture.wake();
  });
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

function drawCut(was) {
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
  // After a deletion the figures go down together with the stack.
  if (was) {
    Object.keys(totals).filter((v) => totals[v] && totals[v] !== state.totals[v]).forEach((v) => {
      const figure = filters.querySelector(`.${v}`).firstChild;
      const from = state.totals[v] || 0;
      requestAnimationFrame(() => tween(figure, LONG * 1.5, (t) => { figure.textContent = size(from + (totals[v] - from) * t); }));
    });
  }
  state.totals = totals;

  const list = el("div.list.panel");
  const fill = () => {
    for (const button of filters.children) {
      button.setAttribute("aria-pressed", String(button.classList.contains(state.filter)));
    }
    const fresh = glide(list, list, itemOf, () => {
      list.replaceChildren(...f.items.flatMap((item, i) =>
        state.filter === "all" || item.verdict === state.filter ? [row(item, i)] : []));
      if (state.filter !== "all") return;
      const unseen = f.whole && f.drive ? Math.max(0, used - f.counted) : 0;
      list.append(el("p.soft.end", null,
        `Smaller things add up to ${size(f.small)}.`,
        // Rounding and disk blocks always leave a little; only mention a lot.
        unseen > used * 0.01 && (f.all
          ? ` Another ${size(unseen)} isn't in any file, such as the drive's own records.`
          : ` Another ${size(unseen)} is in places Windows keeps private, such as restore points and other accounts.`)),
        unseen > used * 0.01 && !f.all && el("button.button.after", { onclick: () => seeAll(f.base) }, icon("shield"), "Scan as administrator"));
    });
    // After a deletion the rows come from where they were in the old list.
    if (!was && !state.settle) for (const item of fresh) appear(item);
    state.stack?.filter(state.filter === "all" ? null : state.filter);
    state.stack?.pick(state.open < 0 ? null : state.open);
    was = null;
  };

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
    was,
    onPick: (i) => {
      if (state.filter !== "all" && state.filter !== f.items[i].verdict) { state.filter = "all"; fill(); }
      openItem(i);
    },
  });
  taggable(state.stack.canvas, (e) => {
    const i = state.stack?.at(e)?.id;
    return i != null && tagItem(f.items[i], i);
  });
  fill();
  if (state.settle) appear(main.querySelector(".side"), { duration: LONG });
}

// Shows the list again without what was deleted.
function recut() {
  const list = () => main.querySelector(".list");
  const top = list().scrollTop;
  const was = state.stack;
  was.close();
  const fresh = glide(list, main, (row) => row.dataset.key ?? "end", () => {
    if (!state.found.items.some((i) => i.verdict === state.filter)) state.filter = "all";
    drawCut(was);
    list().scrollTop = top;
  });
  for (const row of fresh) appear(row);
}

// Where an item is: its folder, or the one that holds all of its folders.
const around = (path) => path.slice(0, path.lastIndexOf("\\"));
const together = (item) => item.paths.length > 1 && item.paths.every((path) => around(path) === around(item.paths[0]));
const placeOf = (item) => together(item) ? around(item.paths[0])
  : item.paths.length > 1 ? `${item.paths[0]} and ${count(item.paths.length - 1, "more place")}` : item.paths[0];

function row(item, i) {
  const button = el("button", {
    "aria-haspopup": "dialog",
    onclick: () => openItem(i),
    onmouseenter: () => state.stack?.point(state.stack.layers.find((l) => l.id === i) || null),
    onmouseleave: () => state.stack?.point(null),
  },
    el("span.badge", null, icon(item.icon)),
    el("span.name", null, el("span.titled", null, el("b", null, item.name), tagsFor(...item.paths)), el("span", null, placeOf(item))),
    el("span.figure", null, size(item.size)));
  const box = el(`div.item.${item.verdict}`, { "data-item": i, "data-key": `${item.name}|${item.paths[0]}` }, button);
  return taggable(box, () => tagItem(item, i));
}

const tagItem = (item, i, n = null) => ({
  name: n == null ? item.name : item.paths[n], paths: n == null ? item.paths : [item.paths[n]], what: { item: [i, n] },
});

const itemOf = (node) => node.dataset.item ?? "end";

// What stands beside the contents of an item that has popped out. `apart` is
// how much of its folder has a line of its own in the list.
function about(item, i, apart) {
  const tools = {
    "recycle-bin": "Empty it in Free up space",
    "page-file": "Limit it in Free up space",
    hibernation: "Change it in Free up space",
  };
  const part = (term, text) => text && [el("div", null, el("dt", null, term), el("dd", null, text))];
  return [
    el("dl", null,
      part(VERDICTS[item.verdict], item.what || "Nobody has written an explanation for this yet. Look at what's in it before you decide, and right-click it to add a tag."),
      part("If you delete it", item.if_deleted),
      part("How to do it", item.how),
      apart > 0 && part("Listed by itself", `${size(apart)} in here has its own line in the list, so it isn't counted twice.`)),
    el("div.row-of-buttons", null,
      item.delete && el("button.button" + (item.verdict === "safe" ? ".main" : ""), { onclick: () => ask("delete_item", { item: i }) },
        icon("bin"), item.paths.length > 1 ? "Delete all of these" : "Delete"),
      el("button.button", { onclick: () => ask("open_item", { item: i, path: 0 }) }, icon("folder"), "Show in File Explorer"),
      item.compress && el("button.button", { onclick: () => aim("compress_item", { item: i }) }, icon("squeeze"), "Shrink in place"),
      item.compress && item.paths.length === 1 && el("button.button", { onclick: () => shift("move_item", { item: i }) }, icon("move"), "Move to another drive"),
      item.tool && el("button.button", { onclick: () => go("space") }, icon("squeeze"), tools[item.tool]),
      item.pattern && el("button.quiet", {
        title: "A starter file for adding this folder to Stowaway",
        onclick: (e) => copy(starter(item), e.target),
      }, "Copy a blank explanation"))];
}

// The small bin beside a path.
const toss = (path, onclick) =>
  el("button.toss", { title: "Delete this one", "aria-label": `Delete ${path}`, onclick }, icon("bin"));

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
  const rows = el("div", { role: "tree", "aria-label": "Folders", onkeydown: treeKeys });
  const holder = el("div.map");
  const where = el("span.soft", null, "Click a row or a block to select it. Right-click it to add a tag.");
  const buttons = el("div.row-of-buttons");
  const crumbs = el("div.crumbs", { role: "navigation", "aria-label": "Where the map is" });
  const under = el("span.soft.pointed");
  const head = (cells) => el("div.line.head", null, cells.map((c) => el("span", null, c)));

  main.replaceChildren(treeTop(f), el("div.tree", null,
    el("div.panes", null,
      el("div.pane.panel", null, head(["Folder", "Share of its folder", "Size", "Files"]), rows),
      el("div.pane.types.panel", null, head(["File type", "Size", "Files"]), el("div", null, typeLines(f)))),
    el("div.land.panel", null, el("div.map-head", null, crumbs, under), holder),
    el("div.under", null, where, buttons)));

  const tree = state.tree = {
    rows, where, buttons, crumbs, under, picked: null, waiting: null,
    back: [], // where the map was before each zoom
    at: new Map(), // each row by its place in the tree
    map: new TreeMap(holder, {
      onPick: reveal,
      onOpen: zoom,
      onHover(box) { under.textContent = box ? `${box.name}, ${size(box.size)}` : hintFor(tree); },
      pathOf,
    }),
    names: new Map([["", { name: f.base }]]),
  };
  taggable(holder, (e) => {
    const box = tree.map.at(e);
    if (!box?.node.length) return null;
    const path = pathOf(box.node);
    return { name: box.name, paths: [path], what: { node: box.node } };
  });
  under.textContent = hintFor(tree);
  rows.append(line([], { name: f.base, size: f.counted, files: f.files, file: false, open: true }));
  if (state.ready) startTree();
}

const hintFor = (tree) => (tree.back.length ? "Press Esc to zoom out" : "Double-click a folder to zoom in");

// Where the map is, one button for each folder on the way there.
function drawCrumbs() {
  const { crumbs, map, under, names } = state.tree;
  const steps = map.root.map((_, i) => map.root.slice(0, i + 1));
  crumbs.replaceChildren(...[[], ...steps].flatMap((node, i, all) => {
    const last = i === all.length - 1;
    const name = (names.get(node.join()) ?? { name: "…" }).name;
    return [i > 0 && el("i"), el("button", { "aria-current": last ? "location" : null, disabled: last, onclick: () => zoomTo(node) }, name)].filter(Boolean);
  }));
  crumbs.scrollLeft = crumbs.scrollWidth;
  under.textContent = hintFor(state.tree);
}

// Straight to a folder around the one the map shows.
function zoomTo(node) {
  const { tree } = state;
  tree.back = tree.back.filter((b) => b.length < node.length);
  tree.from = null;
  ask("map", { node });
}

function treeTop(f) {
  const [title, place] = heading(f);
  return el("div.top", null, el("div", null, el("h1", null, title), place && el("p.soft", null, place)), scanAgain());
}

// How the space is divided between types, as one strip above the list.
function typeStrip(f) {
  return el("div.strip", { "aria-hidden": "true" }, f.types.slice(0, 12).filter((t) => t.size).map((t) => {
    const piece = el("i", { title: t.name ? `.${t.name}` : "No type" });
    piece.style.flexGrow = t.size / Math.max(1, f.counted);
    piece.style.background = colourOf(t.name);
    return piece;
  }));
}

const typeLines = (f) => [typeStrip(f), ...f.types.map((t) => {
  const dot = el("i.dot");
  dot.style.background = colourOf(t.name);
  return el(t.name ? "button.line" : "div.line", t.name && {
    title: "Find these files", onclick: () => searchFor(`ext:${t.name} path:"${f.base}"`),
  }, el("span", null, dot, t.name ? `.${t.name}` : "No type"),
    el("span", null, size(t.size)), el("span", null, t.files.toLocaleString("en-GB")));
})];

function startTree() {
  const root = state.tree?.rows.firstChild;
  if (!root) return;
  ask("map", { node: [] });
  expand(root, true);
}

function pathOf(node) {
  // The map can show folders the list hasn't opened, so look in both.
  const { names, map } = state.tree;
  const name = (_, i) => {
    const key = node.slice(0, i + 1).join();
    return (names.get(key) ?? map.spots.get(key))?.name ?? "…";
  };
  return [state.found.base, ...node.map(name)].join("\\");
}

function zoom(node) {
  const { map } = state.tree;
  if (node.join() === map.root.join()) return;
  state.tree.from = map.root;
  ask("map", { node });
}

function zoomOut() {
  const node = state.tree?.back.pop();
  if (node) ask("map", { node });
}

function gotMap({ node, map }) {
  const tree = state.tree;
  if (!tree) return;
  // Kept only when it gets there, so a second press doesn't count twice.
  if (tree.from) tree.back.push(tree.from);
  tree.from = null;
  // Once zoomed in, the names of the folders around are no longer in the map.
  for (let i = 1; i <= node.length; i++) {
    const key = node.slice(0, i).join();
    const spot = tree.map.spots.get(key);
    if (spot && !tree.names.has(key)) tree.names.set(key, spot);
  }
  tree.map.show(map, node);
  drawCrumbs();
}

// `up` is the row of the folder it is in.
function line(node, kid, up) {
  const bar = el("i");
  const [part, bytes, files] = [el("span"), el("span"), el("span")];
  const path = pathOf(node);
  const row = el(kid.file ? "div.line" : "div.line.dir", {
    role: "treeitem", tabindex: node.length ? -1 : 0,
    "aria-level": node.length + 1, "aria-expanded": kid.open ? "false" : null, "aria-selected": "false",
    onclick: (e) => {
      choose(row);
      if (e.target.classList.contains("can")) expand(row);
    },
    ondblclick: (e) => { if (!e.target.classList.contains("can")) expand(row); },
  },
    el("div.name", null, el(kid.open ? "i.can" : "i"), icon(kid.file ? "doc" : node.length ? "folder" : "drive"), el("span", { title: kid.name }, kid.name), tagsFor(path)),
    el("div.share", null, el("span", null, bar), part), bytes, files);
  // A file is marked in the colour that it has in the map.
  if (kid.file) row.querySelector("svg").style.color = colourOf(typeOf(kid.name));
  taggable(row, () => {
    if (!row.node?.length) return null;
    choose(row);
    return { name: kid.name, paths: [path], what: { node: row.node } };
  });
  row.style.setProperty("--deep", node.length);
  Object.assign(row, { node, kid, up });
  row.write = () => {
    const share = !up ? 100 : up.kid.size ? (kid.size / up.kid.size) * 100 : 0;
    bar.style.width = `${share}%`;
    part.textContent = `${share.toFixed(share < 10 ? 1 : 0)}%`;
    bytes.textContent = size(kid.size);
    files.textContent = kid.file ? "" : kid.files.toLocaleString("en-GB");
  };
  row.write();
  state.tree?.at.set(node.join(), row);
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
  tree.where.replaceChildren(el("b", null, pathOf(row.node)), ` ${size(row.kid.size)}`);
  tree.buttons.replaceChildren(
    ...(row.node.length ? [el("button.button", { title: "Or press Delete", onclick: () => ask("delete_node", { node: row.node }) }, icon("bin"), "Delete")] : []),
    el("button.button", { onclick: () => ask("open_node", { node: row.node }) }, "Show in File Explorer"),
    ...(row.kid.file || !row.node.length ? [] : [
      el("button.button", { onclick: () => aim("compress_node", { node: row.node }) }, "Shrink in place"),
      el("button.button", { onclick: () => shift("move_node", { node: row.node }) }, "Move to another drive")]));
}

function expand(row, only) {
  if (!row.kid?.open) return;
  if (row.getAttribute("aria-expanded") === "true") {
    if (only) return;
    const many = fold(row);
    slideRows(row.nextSibling, many * ROW);
    return;
  }
  ask("kids", { node: row.node });
}

// Closes a folder in the list. Returns how many rows that took away.
function fold(row) {
  if (row.getAttribute("aria-expanded") !== "true") return 0;
  row.setAttribute("aria-expanded", "false");
  const gone = [];
  while (row.nextSibling && Number(row.nextSibling.ariaLevel) > row.node.length + 1) {
    const kid = row.nextSibling;
    if (kid === state.tree.picked) choose(row);
    if (kid.node) state.tree.at.delete(kid.node.join());
    kid.remove();
    gone.push(kid);
  }
  coverRows(row, gone);
  return gone.length;
}

// Shows what was just taken out a little longer, while the rows below move
// over it.
function coverRows(row, gone) {
  const pane = state.tree.rows.parentNode;
  const some = gone.slice(0, Math.ceil(pane.clientHeight / ROW));
  if (calm() || !some.length) return;
  const cover = el("div.leaving", { inert: true, "aria-hidden": "true" }, some);
  cover.style.top = `${row.offsetTop + ROW}px`;
  pane.append(cover);
  const far = Math.min(gone.length * ROW, pane.clientHeight);
  const rest = some.length * ROW - far;
  part(cover, [{ clipPath: `inset(0 0 ${rest}px)`, opacity: 1 }, { clipPath: `inset(0 0 ${rest + far}px)`, opacity: 0.4 }], LONG, () => cover.remove());
}

// Takes what was deleted out of the list and the map. Each cut says where it
// was and the new size of every folder on the way there.
function prune(cuts) {
  const tree = state.tree;
  const under = (node, cut) => node.length > cut.node.length && cut.node.every((n, i) => n === node[i]);
  for (const cut of cuts) {
    const { node, how, trail } = cut;
    trail.forEach(([bytes, files], i) => {
      const key = node.slice(0, i).join();
      for (const kid of [tree.at.get(key)?.kid, tree.names.get(key)]) if (kid) Object.assign(kid, { size: bytes, files });
    });
    if (how === "less") continue;
    for (const key of [...tree.names.keys()]) if (key.startsWith(`${node.join()},`)) tree.names.delete(key);
    const row = rowAt(node);
    if (!row) continue;
    const many = fold(row);
    const next = row.nextSibling;
    if (how === "gone" && node.length) {
      if (tree.picked === row) choose([next, row.previousSibling].find((r) => r?.node));
      tree.at.delete(node.join());
      row.remove();
      slideRows(next, (many + 1) * ROW);
    } else {
      slideRows(next, many * ROW);
      if (!row.kid.size) { row.kid.open = false; row.removeAttribute("aria-expanded"); row.querySelector(".can")?.classList.remove("can"); }
    }
  }
  // What is too small to be listed is whatever the others don't account for.
  const named = new Map();
  for (const { node, kid, up } of tree.rows.children) {
    if (!node || !up) continue;
    const sum = named.get(up) ?? named.set(up, { size: 0, files: 0 }).get(up);
    sum.size += kid.size;
    sum.files += kid.files;
  }
  for (const row of tree.rows.children) {
    if (!row.node) {
      const sum = named.get(row.up) ?? { size: 0, files: 0 };
      Object.assign(row.kid, { size: Math.max(0, row.up.kid.size - sum.size), files: Math.max(0, row.up.kid.files - sum.files) });
    }
    row.write();
  }
  if (tree.picked) choose(tree.picked);
  main.querySelector(".top").replaceWith(treeTop(state.found));
  main.querySelector(".types > :last-child").replaceChildren(...typeLines(state.found));

  // The map goes to the closest folder that is still there.
  let root = tree.map.root;
  for (const cut of cuts) {
    if (cut.how === "gone" && (under(root, cut) || root.join() === cut.node.join())) root = cut.node.slice(0, -1);
    else if (cut.how === "new" && under(root, cut)) root = cut.node;
  }
  tree.back = tree.back.filter((node) => node.length < root.length && !cuts.some((cut) => under(node, cut)));
  tree.from = null;
  ask("map", { node: root });
}

const rowAt = (node) => state.tree.at.get(node.join());

// Lets the rows from here on travel to their new place. They are all equally
// high, so only the ones in view need looking at.
const ROW = 29;
function slideRows(row, by) {
  const pane = state.tree.rows.parentNode;
  const far = Math.sign(by) * Math.min(Math.abs(by), pane.clientHeight);
  for (let left = Math.ceil(pane.clientHeight / ROW); row && left > 0; left--, row = row.nextSibling) {
    move(row, [{ transform: `translateY(${far}px)` }, { transform: "none" }], LONG, { easing: TRAVEL });
  }
}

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
  const lines = kids.shown.map((kid) => {
    const at = [...node, kid.at];
    state.tree.names.set(at.join(), kid);
    return line(at, kid, row);
  });
  if (kids.rest > 0) {
    const rest = line([...node, -1], { name: "Smaller files", size: kids.rest, files: kids.rest_files }, row);
    rest.node = null;
    state.tree.at.delete([...node, -1].join());
    rest.classList.add("soft");
    lines.push(rest);
  }
  const next = row.nextSibling;
  row.after(...lines);
  // The rows below lie on top of the new ones and uncover them.
  slideRows(next, -lines.length * ROW);
  for (const fresh of lines.slice(0, 40)) appear(fresh, { duration: LONG });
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
  else if (e.key === "Delete" && row.node.length) ask("delete_node", { node: row.node });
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
    onclick: () => { say(); state.working = working; state.flow = 0; ask(name, data); drawSpace(); },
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
  const top = main.scrollTop;
  main.replaceChildren(el("div.page", null,
    el("h1", null, "Free up space"),
    el("p.soft", null, "Nothing here happens until you press a button."),
    el("div.jobs", null, jobs),
    t && el("p.soft", null, "The hibernation and page files belong to Windows, so it asks for permission before changing them.")));
  main.scrollTop = top;
  for (const picture of main.querySelectorAll(".compare")) picture.play?.();
  state.fresh = false;
}

const HIGH = 62;

// Two piles beside each other. The second one gets to its height from the
// first when the result is new.
function compare(before, after, names) {
  const one = (name, bytes, kind) => {
    const thick = Math.max(4, before ? (bytes / before) * HIGH : HIGH);
    return el("div", null, pile(136, 122, [[kind, thick, 7]], 58), el("span.figure", null, size(bytes)), el("p.soft", null, name));
  };
  const second = one(names[1], after, "safe");
  const box = el("div.compare", null, one(names[0], before, "unknown"), second);
  if (state.fresh) box.play = () => {
    const [canvas, figure] = second.children;
    const thick = canvas.slabs[0][1];
    tween(canvas, LONG * 1.5, (t) => {
      canvas.slabs = [["safe", HIGH + (thick - HIGH) * t, 7]];
      canvas.paint();
      figure.textContent = size(before + (after - before) * t);
    });
  };
  return box;
}

// Two piles while a job runs: what is done goes from the first to the second.
function flowing(total, thick, thin, kind, names = []) {
  const [left, right] = [pile(136, 122, [], 58), pile(136, 122, [], 58)];
  const base = names.length ? [["unknown", 8, 3]] : [];
  const side = (canvas, name) => el("div", null, canvas, name && el("span.figure", null, name));
  const box = el("div.compare", null, side(left, names[0]), side(right, names[1]));
  box.play = () => follow(left, () => Math.min(1, state.flow / Math.max(total, 1)), (done) => {
    left.slabs = [...base, [kind, thick * (1 - done), 7]];
    right.slabs = [...base, ["safe", thin * done, 7]];
    left.paint();
    right.paint();
  });
  return box;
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
    state.line = el("p", null, working === "shrink" ? "Shrinking." : "Putting files back.");
    const [from, to] = t?.outcome ? [t.outcome.before, t.outcome.after] : [1, 1];
    const most = Math.max(from, to, 1);
    // When undoing, the last result is the wrong way round.
    const sides = working === "shrink" ? [from, to] : [Math.min(from, to), most];
    picture = flowing(sides[0], (sides[0] / most) * HIGH, (sides[1] / most) * HIGH, "unknown");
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
  const thick = m?.bytes ? Math.min(58, 8 + (m.bytes / 2 ** 30) * 1.2) : 34;
  const side = (kind, name) => el("div", null, pile(136, 122, kind ? [["unknown", 8], [kind, thick]] : [["unknown", 8]], 58),
    name && el("span.figure", null, name));
  const drive = (path) => path?.slice(0, 2).toUpperCase();
  const there = !!m?.moved;
  const box = (picture) => el("section.job.shrink.panel", null, el("div", null, body),
    picture ?? el("div.compare", null, side(there ? null : "yours", drive(m?.from)), side(there || !m ? "safe" : null, drive(m?.moved?.to || m?.to))));

  if (m) body.push(el("p.targets", null, m.from));
  if (working === "measure") {
    body.push(el("p", { role: "status" }, "Checking what is in it."));
    return box();
  }
  if (working === "move") {
    state.line = el("p", null, "Copying.");
    body.push(state.line, el("div.row-of-buttons", null, el("button.button", { onclick: () => ask("stop") }, "Stop")));
    return box(flowing(m?.bytes, thick, thick, "yours", [drive(m?.from), drive(m?.to)]));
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
        state.flow = 0;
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
      .forEach(([x, y, w, h], i) => tile(g, { name: "", x, y, w, h }, colourOf(types[i])));
  };
  canvas.paint();
  return canvas;
}

function smallList() {
  const canvas = el("canvas", { "aria-hidden": "true" });
  canvas.paint = () => {
    const g = sharpen(canvas, 250, 130);
    const [ink, bar] = [colourFor("ink"), colourFor("yours")];
    const line = (x, y, w, h, colour, seen) => {
      g.globalAlpha = seen;
      g.fillStyle = colour;
      g.beginPath();
      g.roundRect(x, y, w, h, h / 2);
      g.fill();
    };
    [[92, 1], [70, 0.55], [104, 0.34], [58, 0.2]].forEach(([name, share], i) => {
      const y = 10 + i * 31;
      line(0, y, name, 6, ink, 0.55);
      line(218, y, 32, 6, ink, 0.4);
      line(0, y + 13, 250, 5, ink, 0.1);
      line(0, y + 13, 250 * share, 5, bar, 1);
    });
  };
  canvas.paint();
  return canvas;
}

// The same page once more, where it was.
function redraw() {
  const at = main.scrollTop;
  draw();
  main.scrollTop = at;
}

// Windows keeps these, and they can be changed there as well.
function showStartup() {
  const now = state.startup;
  for (const input of main.querySelectorAll("[name=start]")) input.checked = input.value === now?.start;
  main.querySelector("[name=menu]").checked = !!now?.menu;
  main.querySelector(".beside").hidden = now?.start !== "clock";
}

function drawSettings() {
  const pick = (key, value) => el("input", {
    type: "radio", name: key, value, checked: settings[key] === value,
    onchange: () => {
      settings[key] = value;
      ask("save", settings);
      paint(true);
    },
  });
  const look = (key, value, name, note, picture) => el("label.choice.panel", null, pick(key, value),
    el("div.picture", null, picture), el("b", null, name), el("span.soft", null, note));
  const moving = (value, name) => el("label.choice.swatch.panel", null, pick("motion", value), name);
  const colour = (value, name, swatch) => el("label.choice.swatch.panel", null, pick("colour", value), el(`i.${swatch}`), name);
  const tick = (key, text) => el("label.tick", null, el("input", {
    type: "checkbox", checked: settings[key],
    onchange: (e) => { settings[key] = e.target.checked; ask("save", settings); },
  }), text);
  const start = (value, name) => el("label.choice.swatch.panel", null, el("input", {
    type: "radio", name: "start", value, onchange: () => ask("startup", { start: value, menu: null }),
  }), name);
  const first = (letter, name) => el("label.choice.swatch.panel", null, el("input", {
    type: "radio", name: "first", checked: settings.first === letter,
    onchange: () => { settings.first = letter; ask("save", settings); },
  }), name);
  const drives = (state.drives || []).filter((d) => d.fixed || d.letter[0] === settings.first);
  const room = el("p.soft");
  state.roomLine = room;
  ask("room");
  ask("startup", { start: null, menu: null });
  main.replaceChildren(el("div.page", null, el("h1", null, "Settings"),
    el("fieldset", null, el("legend", null, "How to show a scan"), el("div.looks", null,
      look("look", "explained", "Explained", "What each thing is and whether it can go, beside the drive as a stack.",
        pile(190, 160, [["keep", 17], ["yours", 34], ["yours", 14], ["unknown", 7], ["safe", 11]], 78)),
      look("look", "tree", "Folder tree and map", "Every folder with its size, and a block map underneath. Good if you know your way around.", smallMap()))),
    el("fieldset", null, el("legend", null, "When you press something in the list"), el("div.looks", null,
      look("inside", "stack", "Another stack", "It opens into a stack of its own, with a slab for each thing in it.",
        pile(190, 160, [["yours", 38], ["yours", 21], ["yours", 13], ["yours", 7], ["unknown", 6]], 78)),
      look("inside", "list", "A list", "Everything in it from large to small, with a bar for how much of it each takes up.", smallList()))),
    el("fieldset", null, el("legend", null, "Colours"), el("div.colours", null,
      colour("windows", "Same as Windows", "windows"), colour("light", "Light", "light"), colour("dark", "Dark", "dark-one"))),
    el("fieldset", null, el("legend", null, "Animations"), el("div.colours", null,
      moving("windows", "Same as Windows"), moving("on", "On"), moving("off", "Off"))),
    el("fieldset", null, el("legend", null, "When Windows starts"), el("div.colours", null,
      start("nothing", "Don't open"), start("clock", "Wait beside the clock"), start("window", "Open the window")),
      el("div.wide.panel.beside", { hidden: true }, el("div", null,
        el("p", null, "Only an icon, which opens Stowaway when you press it. It never scans by itself."),
        tick("full", "Tell me when a drive is almost full")))),
    el("fieldset", null, el("legend", null, "When Stowaway opens"), el("div.colours", null,
      first(null, "Let me choose"), drives.map((d) => first(d.letter[0], `Scan ${d.label ? `${d.label} (${d.letter})` : d.letter}`)))),
    el("fieldset", null, el("legend", null, "File Explorer"), el("div.wide.panel", null, el("div", null,
      el("p", null, "Right-click a folder or drive to see what is in it. Windows 11 has this under Show more options."),
      el("label.tick", null, el("input", {
        type: "checkbox", name: "menu", onchange: (e) => ask("startup", { start: null, menu: e.target.checked }),
      }), "Add Stowaway to the right-click menu")))),
    el("fieldset", null, el("legend", null, "Scanning again"), el("div.wide.panel", null,
      el("div", null,
        el("p", null, "Stowaway can remember the names and sizes on each drive. The next scan then only looks at what changed."),
        tick("remember", "Remember my drives"), room))),
    el("fieldset", null, el("legend", null, "Updates"), newsPanel(true)),
    el("fieldset", null, el("legend", null, "Administrator"), el("div.wide.panel", null,
      el("div", null,
        el("p", null, "Counts the folders Windows keeps private too, and makes a first scan quicker. Only the part of Stowaway that reads drives gets these rights."),
        tick("admin", "Always scan as administrator (Windows asks once each time you open Stowaway)")),
      adminButton())),
    el("p.soft.end", null, "No ads and no tracking. Looking for updates is the only thing Stowaway uses the internet for.")));
  showStartup();
}

const prefersDark = matchMedia("(prefers-color-scheme: dark)");
function paint(slowly) {
  const page = document.documentElement;
  const dark = settings.colour === "dark" || (settings.colour === "windows" && prefersDark.matches);
  page.classList.toggle("still", calm());
  const change = () => {
    page.classList.toggle("dark", dark);
    state.tree?.map.draw();
    state.stack?.repaint();
    pop?.stack?.repaint();
    for (const canvas of main.querySelectorAll("canvas")) canvas.paint?.();
  };
  const turned = page.classList.contains("dark") !== dark;
  if (slowly && turned && document.startViewTransition && !calm()) document.startViewTransition(change);
  else change();
  ask("look", { dark });
}
prefersDark.onchange = reduced.onchange = () => paint(true);

// ---- What the program says ------------------------------------------------

const hear = {
  drives({ drives }) { state.drives = drives; if (state.page === "storage" && !state.found && !state.scan) draw(); },
  scanning(s) {
    say();
    state.opening = false;
    state.scan = { ...s, bytes: 0, files: 0 };
    // A drive that is remembered is done before anyone could read this page.
    const scan = state.scan;
    setTimeout(() => {
      if (state.scan !== scan) return;
      state.page = "storage";
      draw();
      arrive(0);
    }, 450);
  },
  progress({ bytes, files }) {
    if (state.scan) {
      Object.assign(state.scan, { bytes, files });
    } else if (["shrink", "undo", "move"].includes(state.working) && state.line) {
      state.flow = bytes;
      state.line.textContent = `${count(files, "file")} done, ${size(bytes)} in all.`;
    } else if (state.working === "copies" && state.line) {
      state.line.textContent = state.comparing ? `Comparing files, ${size(bytes)} read so far.` : `Reading names, ${count(files, "file")} so far.`;
    }
  },
  stopped() { state.scan = null; ask("drives"); if (state.page === "storage") draw(); },
  found(f) {
    Object.assign(state, { scan: null, found: f, ready: false, filter: "all", open: -1, target: null });
    if (!["storage", "changes"].includes(state.page)) return;
    state.settle = true;
    draw();
    state.settle = false;
  },
  ready() { state.ready = true; startTree(); },
  kids: gotKids,
  map: gotMap,
  tools({ status, problem }) {
    const first = !state.tools;
    state.tools = status;
    if (problem) say(problem);
    if (state.page !== "space") return;
    drawSpace();
    if (first) for (const job of [...main.querySelectorAll(".job")].slice(2)) appear(job);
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
  room({ bytes }) {
    if (state.roomLine) state.roomLine.textContent = bytes ? `Takes up ${size(bytes)}, on this PC only.` : "Nothing is remembered yet.";
  },
  message({ text, busy }) {
    say(text);
    state.waits = busy && text;
    // The scan it was opened for didn't begin after all.
    if (state.opening) { state.opening = false; draw(); }
  },
  admin({ on, text }) {
    state.admin = on;
    if (text) say(text);
    if (state.page === "settings" || (state.page === "storage" && !state.found && !state.scan)) redraw();
    // Asked for beside a scan that couldn't see everything.
    const again = state.again;
    state.again = null;
    if (on && again) ask("scan", { drive: again });
  },
  startup({ start, menu, problem }) {
    state.startup = { start, menu };
    if (problem) say(problem);
    if (state.page === "settings") showStartup();
  },
  failed() { state.scan = null; state.opening = false; state.working = ""; find.reading = ""; say("Something went wrong, so that was stopped. Your files are fine. Try again."); draw(); },
  idle() {
    // It is done now, so there is nothing to wait for.
    if (state.waits && messageBox.textContent === state.waits) say();
    state.waits = "";
    if (!state.working) return;
    state.working = "";
    if (["space", "copies"].includes(state.page)) draw();
  },
};

function finish(result) {
  state.fresh = true;
  state.target = { paths: state.target?.paths || [], ...result };
  state.working = "";
  if (state.page === "space") drawSpace();
}

window.receive = (message) => hear[message.tell]?.(message);

function go(page) {
  const place = (name) => [...document.querySelectorAll("nav button")].findIndex((b) => b.dataset.page === name);
  const way = Math.sign(place(page) - place(state.page));
  pop?.box.close();
  state.page = page;
  if (page === "space") ask("tools");
  say();
  draw();
  arrive(way);
}

for (const button of document.querySelectorAll("nav button")) {
  button.prepend(icon(button.dataset.icon));
  button.onclick = () => go(button.dataset.page);
}
addEventListener("resize", markMenu);
addEventListener("keydown", (e) => {
  if (e.key === "Escape" && state.tree?.back.length && !e.defaultPrevented) zoomOut();
});
// The usual browser menu has nothing useful in it here.
addEventListener("contextmenu", (e) => e.preventDefault());
