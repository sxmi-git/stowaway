"use strict";
// Pressing something in the list makes it pop out, with everything that is in
// it and how much each part takes up: as another stack, or as a list if that is
// what Settings says. Folders in there open in the same place.

// What has popped out: { box, item, i, told, trail, ... }. `trail` is the way
// in, one { name, path, node, size, files } for each folder that was opened.
// One with `skip` is the slab of smaller things: the same folder without its
// so many largest parts.
let pop = null;
const stacked = () => settings.inside !== "list";

const rowOf = (i) => main.querySelector(`.item[data-item="${i}"]`);

function openItem(i) {
  if (pop) return;
  rowOf(i)?.scrollIntoView({ block: "nearest" });
  state.open = i;
  state.stack?.pick(i);
  // It pops out once it is known what is in it, so that it has its full size.
  ask("inside", { item: i });
}

function popOut(told) {
  const item = state.found.items[told.item];
  const box = el("dialog.pop", { "aria-labelledby": "popped" });
  const crumbs = el("div.crumbs", { role: "navigation", "aria-label": "Where you are" });
  const [sum, list, aside] = [el("span.soft"), el("div.parts"), el("div.aside")];
  const note = el("p.note", { role: "status", hidden: true });
  const figure = el("span.figure", null, size(item.size));
  const where = el("span");
  pop = { box, item, i: told.item, told, trail: [], crumbs, sum, list, aside, note, figure, where };
  const some = told.parts.length > 1 || (told.kids && (told.kids.shown.length > 0 || told.kids.rest > 0));
  const within = some && el("div.within", null, el("div.pop-where", null, crumbs, sum), list);
  const shut = el("button.shut", { title: "Close", "aria-label": "Close", onclick: popBack }, icon("close"));
  box.classList.add(item.verdict);
  box.classList.toggle("bare", !some);
  box.append(
    el("div.pop-head", { tabindex: -1, autofocus: true }, el("span.badge", null, icon(item.icon)),
      el("span.name", null, el("span.titled", null, el("b", { id: "popped" }, item.name), tagsFor(...item.paths)), where),
      figure, shut),
    note, el("div.pop-body", null, ...[within, aside].filter(Boolean)));
  box.onkeydown = popKeys;
  // A press beside it.
  box.onpointerdown = (e) => { if (e.target === box) popBack(); };
  box.oncancel = (e) => { if (e.target === box) e.preventDefault(); };
  box.onclose = (e) => { if (e.target === box) popDone(box); };
  taggable(box.firstChild, () => tagItem(pop.item, pop.i));
  list.classList.toggle("stacked", stacked());
  document.body.append(box);
  box.showModal();
  fillPop({ wait: calm() ? 0 : SOON });
  if (stacked() && some) {
    // A smaller window has room for fewer slabs.
    pop.watcher = new ResizeObserver(() => {
      if (pop?.box === box && box.open && !pop.going && pop.stack && (pop.stack.w !== list.clientWidth || pop.stack.h !== list.clientHeight)) fillPop({ still: true });
    });
    pop.watcher.observe(list);
  }
  (list.querySelector("button.go") ?? shut).focus({ preventScroll: true, focusVisible: false });

  // It grows out of its row, whose place is empty for as long as it is out.
  const way = travelled();
  if (way) {
    move(box, [way.box, OUT], LONG, { easing: TRAVEL, id: "pop" });
    move(figure, [way.figure, { transform: "none" }], LONG, { easing: TRAVEL });
    rowOf(pop.i).classList.add("away");
    for (const part of [within, aside, shut]) appear(part, { delay: QUICK, fill: "backwards" });
  } else appear(box);
  move(box, SHADE, LONG, { pseudoElement: "::backdrop", easing: "ease-out" });
  if (stacked()) showRows(SOON + 60);
  else growBars(QUICK);
}

const OUT = { transform: "none", clipPath: "inset(-70px -70px -70px -70px round 12px)" };
const SHADE = [{ opacity: 0 }, { opacity: 1 }];

// How the box has to be moved and cut to lie exactly on its row.
function travelled() {
  const row = rowOf(pop.i);
  if (!row || calm()) return null;
  const [a, b, view] = [row, pop.box, row.parentNode].map((node) => node.getBoundingClientRect());
  if (a.bottom <= view.top || a.top >= view.bottom || !b.width) return null;
  const EDGE = 11; // between the edge of the box and where the row's own would be
  const right = Math.max(0, b.width - EDGE - a.width);
  const bottom = Math.max(0, b.height - EDGE - a.height);
  return {
    box: { transform: `translate(${a.left - b.left - EDGE}px, ${a.top - b.top - EDGE}px)`, clipPath: `inset(${EDGE}px ${right}px ${bottom}px ${EDGE}px round 8px)` },
    // The size stays at the right-hand edge.
    figure: { transform: `translateX(${Math.min(0, 41 - right)}px)` },
  };
}

// Back into its row.
function popBack() {
  if (!pop || pop.going) return;
  const { box, figure, trail } = pop;
  pop.going = true;
  // The row shows the thing itself, not a folder in it.
  if (trail.length) figure.textContent = size(pop.item.size);
  const way = travelled();
  const gone = () => box.close();
  if (!way) return part(box, [{ opacity: 1 }, { opacity: 0 }], QUICK, gone);
  for (const inner of [box.lastChild, box.querySelector(".shut")]) move(inner, [{ opacity: 1 }, { opacity: 0 }], QUICK, { fill: "forwards", easing: "ease-out" });
  move(figure, [{ transform: "none" }, way.figure], SOON, { easing: TRAVEL, fill: "forwards" });
  move(box, [...SHADE].reverse(), SOON, { pseudoElement: "::backdrop", fill: "forwards", easing: "ease-out" });
  part(box, [OUT, way.box], SOON, gone);
}

function popDone(box) {
  box.remove();
  if (pop?.box !== box) return;
  pop.watcher?.disconnect();
  pop.stack?.close();
  const row = rowOf(pop.i);
  pop = null;
  state.open = -1;
  state.stack?.pick(null);
  row?.classList.remove("away");
  row?.firstChild.focus({ preventScroll: true, focusVisible: false });
}

function popKeys(e) {
  // The keys of the page behind it are not meant.
  e.stopPropagation();
  if (tagger || !pop || pop.going) return;
  const deep = pop.trail.length;
  if (e.key === "Escape" || (e.key === "Backspace" && deep)) {
    e.preventDefault();
    return deep ? popTo(deep - 1) : popBack();
  }
  const way = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!way) return;
  e.preventDefault();
  const rows = [...pop.list.querySelectorAll(".go")];
  const at = rows.indexOf(document.activeElement.closest(".piece")?.querySelector(".go"));
  rows[Math.max(0, Math.min(rows.length - 1, at + way))]?.focus();
}

// ---- What is in it ----------------------------------------------------------

// Opens a folder in there. It is shown once its contents have arrived.
function popInto(step) {
  if (pop.going || pop.wait) return;
  pop.wait = { trail: [...pop.trail, step], way: 1, through: step.key };
  if (step.skip) turnPop(pop.kids);
  else ask("kids", { node: step.node });
}

// Back out, to so many folders deep.
function popTo(deep) {
  if (pop.going || pop.wait) return;
  const trail = pop.trail.slice(0, deep);
  pop.wait = { trail, way: -1, through: pop.trail[deep]?.key };
  const folder = folderIn(trail);
  if (folder) ask("kids", { node: folder.node });
  else turnPop();
}

// Puts what has arrived in the place of what was there.
function turnPop(kids) {
  const { wait, box, list } = pop;
  const was = box.offsetHeight;
  const old = calm() ? null : list.cloneNode(true);
  old?.querySelector("canvas")?.remove();
  const top = list.scrollTop;
  Object.assign(pop, { trail: wait.trail, kids, wait: null });
  fillPop(wait);
  list.scrollTop = 0;
  if (old) {
    old.classList.add("turning");
    old.inert = true;
    list.after(old);
    old.style.top = `${list.offsetTop}px`;
    old.scrollTop = top;
    part(old, [{ opacity: 1, transform: "none" }, { opacity: 0, transform: `translateX(${wait.way * -26}px)` }], QUICK, () => old.remove());
  }
  if (stacked()) showRows(QUICK);
  else move(list, [{ opacity: 0, transform: `translateX(${wait.way * 32}px)` }, { opacity: 1, transform: "none" }], SOON);
  appear(pop.aside);
  const now = box.offsetHeight;
  if (was !== now) move(box, [{ height: `${was}px` }, { height: `${now}px` }], SOON);
  if (!stacked()) growBars();
  // Back at the one that was open, or at the first one.
  const from = wait.way < 0 && [...list.children].find((row) => row.dataset.key === wait.through)?.querySelector("button.go");
  (from || (list.querySelector("button.go") ?? pop.crumbs.querySelector("button")))?.focus({ preventScroll: true, focusVisible: false });
}

// The folder that is open. Nothing while that is the item itself.
const folderIn = (trail) => trail.findLast((step) => !step.skip);

// Everything in what is open, the largest first.
function partsOf({ item, told, trail, kids }) {
  const open = folderIn(trail);
  const from = open ?? (told.parts.length === 1 ? told.parts[0] : null);
  const inside = open ? kids : told.kids;
  let all;
  if (!inside) {
    // One of many places, such as each game of a launcher.
    const apart = !together(item);
    all = told.parts.map((k) => ({ ...k, key: k.path, about: apart && around(k.path), picture: k.file ? "doc" : item.icon }));
  } else {
    all = inside.shown.map((k) => ({ ...k, node: [...from.node, k.at], path: `${from.path}\\${k.name}` })).map((k) => ({ ...k, key: k.path }));
    if (inside.rest > 0) all.push({ key: "small", name: "Smaller files", size: inside.rest, files: inside.rest_files, small: true });
  }
  return all.slice(trail.at(-1)?.skip ?? 0);
}

const sumOf = (parts, what) => parts.reduce((sum, k) => sum + k[what], 0);

function fillPop(how = {}) {
  const { item, i, told, trail, list, aside, crumbs, sum, figure, where } = pop;
  const here = trail.at(-1);
  const folder = folderIn(trail);
  let parts = partsOf(pop);
  if (here?.skip) Object.assign(here, { size: sumOf(parts, "size"), files: sumOf(parts, "files") });
  const all = here ? here.size : sumOf(told.parts, "size");
  const most = stacked() ? Pieces.most(list) : Infinity;
  if (parts.length > most) {
    const rest = parts.slice(most - 1);
    const skip = (here?.skip ?? 0) + most - 1;
    parts = [...parts.slice(0, most - 1), { key: `more ${skip}`, skip, name: count(rest.length, "smaller thing"), size: sumOf(rest, "size"), files: sumOf(rest, "files"), open: true }];
  }
  const top = Math.max(1, ...parts.map((k) => k.size));
  const rows = parts.map((k) => piece(k, { top, all }));
  const was = pop.stack;
  list.replaceChildren(...rows);
  if (!rows.length) list.append(el("p.soft.end", null, "There is nothing in here."));
  if (told.more && !here) list.append(el("p.soft.end", null, `And ${count(told.more, "smaller one")}.`));
  if (stacked() && rows.length) {
    // Slabs of the same colour are told apart by being lighter or darker.
    const TONES = [1, 0.86, 1.12, 0.93, 1.05];
    const layers = parts.map((k, n) => ({
      ...k, row: rows[n],
      colour: () => (k.file ? colourOf(typeOf(k.name)) : shadeHex(colourFor(k.small || k.skip ? "unknown" : item.verdict), TONES[n % TONES.length])),
    }));
    if (how.still) was?.close();
    pop.stack = new Pieces(list, layers, {
      ...how, was: how.still ? null : was, still: how.still,
      onPick: (l) => (l.open ? popInto(l) : l.row.querySelector(".go").focus({ focusVisible: true })),
      about: (l) => l.path && { name: l.name, paths: [l.path], what: { node: l.node } },
    });
  } else {
    was?.close();
    pop.stack = null;
  }

  const steps = [{ name: item.name }, ...trail];
  crumbs.replaceChildren(...(here ? steps.flatMap((step, n) => {
    const last = n === steps.length - 1;
    return [n > 0 && el("i"), el("button", { "aria-current": last ? "location" : null, disabled: last, onclick: () => popTo(n) }, step.name)].filter(Boolean);
  }) : [el("span", null, "What's in it")]));
  crumbs.scrollLeft = crumbs.scrollWidth;
  // Parts that are explained by themselves aren't counted in the item.
  const whole = sumOf(told.parts, "size");
  sum.textContent = count(here ? here.files : sumOf(told.parts, "files"), "file");
  figure.textContent = size(here ? here.size : item.size);
  where.textContent = where.title = folder ? folder.path : placeOf(item);
  aside.replaceChildren(...(folder ? aboutFolder(folder) : about(item, i, whole - item.size > whole * 0.01 ? whole - item.size : 0)));
}

function piece(k, { top, all }) {
  const { about, picture } = k;
  const share = all ? (k.size / all) * 100 : 0;
  const bar = el("i");
  bar.style.width = `${(k.size / top) * 100}%`;
  if (k.file) bar.style.background = colourOf(typeOf(k.name));
  const inside = [
    icon(picture ?? (k.file ? "doc" : k.small || k.skip ? "layers" : "folder")),
    el("span.name", null, el("span.titled", null, el("b", { title: k.name }, k.name), k.path && tagsFor(k.path)), about && el("span", { title: about }, about)),
    el("span.portion", null, `${share.toFixed(share < 10 ? 1 : 0)}%`), el("span.figure", null, size(k.size)), el("span.track", null, bar)];
  const node = el(k.small ? "div.piece.soft" : "div.piece", { "data-key": k.key },
    k.open ? el("button.go", { "aria-label": `${k.name}, ${size(k.size)}. See what's in it`, onclick: () => popInto(k) }, inside) : el("div.go", { tabindex: k.small ? null : -1 }, inside),
    !k.small && !k.skip && el("span.does", null,
      el("button.toss.show", { title: "Show in File Explorer", "aria-label": `Show ${k.name} in File Explorer`, onclick: () => ask("open_node", { node: k.node }) }, icon("folder")),
      toss(k.path, () => ask("delete_node", { node: k.node }))));
  if (k.small || k.skip) return node;
  return taggable(node, () => ({ name: k.name, paths: [k.path], what: { node: k.node } }));
}

function aboutFolder({ name, path, node, files }) {
  return [
    el("dl", null, el("div", null, el("dt", null, "This folder"), el("dd", null, el("b", null, name), el("span.soft.targets", null, path))),
      el("div", null, el("dt", null, "Files"), el("dd", null, files.toLocaleString("en-GB")))),
    el("div.row-of-buttons", null,
      el("button.button", { onclick: () => ask("open_node", { node }) }, icon("folder"), "Show in File Explorer"),
      el("button.button", { onclick: () => aim("compress_node", { node }) }, icon("squeeze"), "Shrink in place"),
      el("button.button", { onclick: () => shift("move_node", { node }) }, icon("move"), "Move to another drive"),
      el("button.button.risk", { onclick: () => ask("delete_node", { node }) }, icon("bin"), "Delete"))];
}

// The bars fill one after the other, the largest first.
function growBars(wait = 0) {
  [...pop.list.querySelectorAll(".track i")].slice(0, 14).forEach((bar, n) => {
    move(bar, [{ transform: "scaleX(0)" }, { transform: "none" }], LONG + 60, { delay: wait + n * 22, fill: "backwards" });
  });
}

// The text beside the slabs comes in once those are nearly there.
function showRows(wait) {
  [...pop.list.querySelectorAll(".piece")].forEach((row, n) => {
    move(row, [{ opacity: 0, transform: "translateX(-10px)" }, { opacity: 1, transform: "none" }], SOON, { delay: wait + n * 18, fill: "backwards" });
  });
}

// After something was deleted: shows what is left, if it still is in the list.
function popAgain(cuts) {
  if (!pop || pop.going) return;
  const { item, trail } = pop;
  const i = state.found.items.findIndex((it) => it.name === item.name && it.paths.some((path) => item.paths.includes(path)));
  if (i < 0) return pop.box.close();
  const gone = cuts.filter((c) => c.how !== "less").map((c) => c.node);
  const left = trail.findIndex((step) => gone.some((node) => node.every((n, at) => step.node?.[at] === n)));
  Object.assign(pop, { item: state.found.items[i], i, wait: null, fresh: { trail: left < 0 ? trail : trail.slice(0, left), cuts } });
  state.open = i;
  state.stack?.pick(i);
  rowOf(i)?.classList.add("away");
  ask("inside", { item: i });
}

// The new figures of the folders on the way in, then what is in the last one.
function popFresh(told) {
  const { fresh, list } = pop;
  for (const step of fresh.trail.filter((step) => !step.skip)) {
    for (const { node, trail } of fresh.cuts) {
      const at = trail[step.node.length];
      if (at && step.node.every((n, k) => node[k] === n)) [step.size, step.files] = at;
    }
  }
  const show = (kids) => {
    Object.assign(pop, { told, trail: fresh.trail, kids, fresh: null });
    // Not the slab of smaller things when there are none left.
    while (pop.trail.at(-1)?.skip && !partsOf(pop).length) pop.trail = pop.trail.slice(0, -1);
    const fill = () => fillPop({ way: 0 });
    glide(list, list, (row) => row.dataset.key ?? "end", fill);
  };
  const folder = folderIn(fresh.trail);
  if (!folder) return show();
  fresh.show = show;
  ask("kids", { node: folder.node });
}

const kidsOfTree = hear.kids;
Object.assign(hear, {
  inside(told) {
    if (pop?.fresh) return popFresh(told);
    if (!pop && state.page === "storage" && state.found && state.open === told.item) popOut(told);
  },
  kids(m) {
    const same = (trail) => folderIn(trail ?? [])?.node.join() === m.node.join();
    if (pop?.fresh?.show && same(pop.fresh.trail)) return pop.fresh.show(m.kids);
    if (pop?.wait && same(pop.wait.trail)) return turnPop(m.kids);
    kidsOfTree(m);
  },
});
