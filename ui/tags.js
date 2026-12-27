"use strict";
// Tags: right-click anything with a path and pick one that is ready, or make
// one up. The program keeps them on this PC; nothing is written to the files.

// What to do with something, and then what it is: [picture, colour].
const READY = {
  "Check later": ["clock", 2], Keep: ["pin", 0], "Can go": ["bin", 1],
  Games: ["game", 3], Apps: ["app", 0], Photos: ["photo", 5],
  Videos: ["film", 4], Music: ["music", 3], Documents: ["doc", 2],
  School: ["school", 1], Work: ["case", 5], Backups: ["copies", 4],
};
const readyOf = (tag) => Object.keys(READY).find((t) => t.toLowerCase() === tag.toLowerCase());
let tags = new Map(); // the tags of each path, which is in lower case
let tagger = null; // the box that is open: { box, name, paths, what }

const tagsOf = (path) => tags.get(path.toLowerCase()) ?? [];
// The same word always has the same colour.
const hueOf = (tag) => {
  const known = readyOf(tag);
  if (known) return READY[known][1];
  let sum = 7;
  for (const c of tag.toLowerCase()) sum = (sum * 31 + c.codePointAt(0)) >>> 0;
  return sum % 6;
};

// The tags beside a name: of one path, or those that all of several have. It
// keeps itself up to date.
function tagsFor(...paths) {
  const holder = el("span.tags");
  holder.paths = paths;
  fillTags(holder);
  return holder;
}
function fillTags(holder, fresh) {
  const [first = [], ...others] = holder.paths.map(tagsOf);
  const words = first.filter((tag) => others.every((words) => words.includes(tag)));
  if (words.join("\n") === holder.words) return;
  const had = new Set((holder.words ?? "").split("\n"));
  holder.words = words.join("\n");
  holder.replaceChildren(...words.map((tag) => {
    const ready = readyOf(tag);
    const node = el(`span.tag.hue-${hueOf(tag)}`, null, ready && icon(READY[ready][0]), tag);
    if (fresh && !had.has(tag)) move(node, [{ opacity: 0, transform: "translateX(-5px)" }, { opacity: 1, transform: "none" }]);
    return node;
  }));
}

// Makes a node answer to the right mouse button, and to the menu key.
// `about` gives { name, paths, what }, or nothing where there is nothing.
function taggable(node, about) {
  node.addEventListener("contextmenu", (e) => {
    const it = about(e);
    if (!it) return;
    e.preventDefault();
    e.stopPropagation();
    // From the keyboard there is no place of the pointer.
    const at = e.target.getBoundingClientRect();
    const byKey = e.pointerType === "" || (!e.clientX && !e.clientY);
    openTagger(it, byKey ? at.left + 24 : e.clientX, byKey ? at.top + at.height : e.clientY);
  });
  return node;
}

function openTagger({ name, paths, what }, x, y) {
  tagger?.box.hidePopover();
  const input = el("input", {
    type: "text", maxlength: 32, placeholder: "Or type your own", "aria-label": "Your own tag", spellcheck: "false", autocomplete: "off",
    oninput: fillTagger,
  });
  const list = el("div.choices", { role: "group" });
  const box = el("form.tagger.panel", { popover: "auto", role: "dialog", "aria-label": `Tags for ${name}` },
    el("b", { title: name }, name), list,
    el("div.new", null, input, el("button.button", { type: "submit" }, "Add")));
  box.onsubmit = (e) => {
    e.preventDefault();
    const word = input.value.trim();
    if (!word) return input.focus();
    ask("tag", { what, tag: word, on: true });
    input.value = "";
    fillTagger();
  };
  // Keys for the page behind it are not meant.
  box.onkeydown = (e) => {
    if (e.key !== "Escape") e.stopPropagation();
    // Three beside each other, so up and down skip two.
    const typing = document.activeElement === input;
    const way = { ArrowDown: 3, ArrowUp: typing ? -1 : -3, ArrowRight: !typing && 1, ArrowLeft: !typing && -1 }[e.key];
    if (!way) return;
    e.preventDefault();
    const stops = [...box.querySelectorAll(".choices button"), input];
    const to = typing && way > 0 ? 0 : stops.indexOf(document.activeElement) + way;
    stops[Math.max(0, Math.min(stops.length - 1, to))].focus();
  };
  const back = document.activeElement;
  box.ontoggle = (e) => {
    if (e.newState !== "closed") return;
    if (tagger?.box === box) tagger = null;
    if (box.contains(document.activeElement) || document.activeElement === document.body) back?.focus?.({ preventScroll: true });
    setTimeout(() => box.remove(), calm() ? 0 : SOON);
  };
  tagger = { box, list, input, paths, what };
  fillTagger();
  // Behind something that has popped out nothing can be pressed.
  (pop?.box ?? document.body).append(box);
  box.showPopover();
  // Beside the pointer, and never past the edge of the window.
  const [w, h] = [box.offsetWidth, box.offsetHeight];
  box.style.left = `${Math.max(8, Math.min(x + 2, innerWidth - w - 8))}px`;
  box.style.top = `${Math.max(8, y + h + 10 > innerHeight ? Math.min(y - h, innerHeight - h - 8) : y + 2)}px`;
  input.focus({ preventScroll: true });
}

// Those that are ready are always in the same place. Made-up ones come after
// them, the ones used most first.
function fillTagger() {
  if (!tagger) return;
  const { list, input, paths, what } = tagger;
  const same = (a) => (b) => a.toLowerCase() === b.toLowerCase();
  const held = paths.map(tagsOf);
  const uses = new Map();
  for (const words of tags.values()) for (const tag of words) uses.set(tag, (uses.get(tag) ?? 0) + 1);
  const all = Object.keys(READY);
  const own = [...held.flat(), ...[...uses].sort((a, b) => b[1] - a[1]).map((u) => u[0])];
  for (const tag of own) if (!all.some(same(tag))) all.push(tag);
  const typed = input.value.trim().toLowerCase();
  const had = document.activeElement?.dataset?.tag;
  list.replaceChildren(...all.filter((tag) => tag.toLowerCase().includes(typed)).slice(0, 20).map((tag) => {
    const on = held.length > 0 && held.every((words) => words.some(same(tag)));
    return el(`button.hue-${hueOf(tag)}`, {
      type: "button", role: "checkbox", "aria-checked": String(on), "data-tag": tag,
      onclick: () => ask("tag", { what, tag, on: !on }),
    }, readyOf(tag) ? icon(READY[readyOf(tag)][0]) : el("i.dot"), el("span", null, tag));
  }));
  if (had) [...list.children].find((b) => b.dataset.tag === had)?.focus();
}

Object.assign(hear, {
  tags(told) {
    tags = new Map(Object.entries(told.tags));
    // A copy that is fading away has no paths of its own.
    for (const holder of document.querySelectorAll(".tags")) if (holder.paths) fillTags(holder, true);
    state.tree?.map.draw();
    fillTagger();
    if (state.page === "search" && page) drawTagChips();
  },
});
