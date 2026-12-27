"use strict";
// Tags: right-click anything with a path to give it a word of your own. They
// are kept by the program on this PC; nothing is written to the files.

const READY = ["Keep", "Can go", "Check later"];
let tags = new Map(); // the tags of each path, which is in lower case
let tagger = null; // the box that is open: { box, name, paths, what }

const tagsOf = (path) => tags.get(path.toLowerCase()) ?? [];
// The same word always has the same colour.
const hueOf = (tag) => {
  const known = READY.findIndex((t) => t.toLowerCase() === tag.toLowerCase());
  if (known >= 0) return known;
  let sum = 7;
  for (const c of tag.toLowerCase()) sum = (sum * 31 + c.codePointAt(0)) >>> 0;
  return sum % 6;
};

// The tags beside a name. It keeps itself up to date.
function tagsFor(path) {
  const holder = el("span.tags");
  holder.path = path;
  fillTags(holder);
  return holder;
}
function fillTags(holder, fresh) {
  const words = tagsOf(holder.path);
  if (words.join("\n") === holder.words) return;
  const had = new Set((holder.words ?? "").split("\n"));
  holder.words = words.join("\n");
  holder.replaceChildren(...words.map((tag) => {
    const node = el(`span.tag.hue-${hueOf(tag)}`, null, tag);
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
    type: "text", maxlength: 32, placeholder: "New tag", "aria-label": "New tag", spellcheck: "false", autocomplete: "off",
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
    const way = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!way) return;
    e.preventDefault();
    const stops = [...box.querySelectorAll(".choices button, input")];
    stops[(stops.indexOf(document.activeElement) + way + stops.length) % stops.length].focus();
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
  document.body.append(box);
  box.showPopover();
  // Beside the pointer, and never past the edge of the window.
  const [w, h] = [box.offsetWidth, box.offsetHeight];
  box.style.left = `${Math.max(8, Math.min(x + 2, innerWidth - w - 8))}px`;
  box.style.top = `${Math.max(8, y + h + 10 > innerHeight ? Math.min(y - h, innerHeight - h - 8) : y + 2)}px`;
  input.focus({ preventScroll: true });
}

// Its own tags come first, then the ones used most, then a few to start with.
function fillTagger() {
  if (!tagger) return;
  const { list, input, paths, what } = tagger;
  const same = (a) => (b) => a.toLowerCase() === b.toLowerCase();
  const held = paths.map(tagsOf);
  const uses = new Map();
  for (const words of tags.values()) for (const tag of words) uses.set(tag, (uses.get(tag) ?? 0) + 1);
  const all = [...new Set(held.flat())];
  for (const tag of [...[...uses].sort((a, b) => b[1] - a[1]).map((u) => u[0]), ...READY]) if (!all.some(same(tag))) all.push(tag);
  const typed = input.value.trim().toLowerCase();
  const had = document.activeElement?.dataset?.tag;
  list.replaceChildren(...all.filter((tag) => tag.toLowerCase().includes(typed)).slice(0, 8).map((tag) => {
    const on = held.length > 0 && held.every((words) => words.some(same(tag)));
    return el(`button.hue-${hueOf(tag)}`, {
      type: "button", role: "checkbox", "aria-checked": String(on), "data-tag": tag,
      onclick: () => ask("tag", { what, tag, on: !on }),
    }, el("i.dot"), el("span", null, tag));
  }));
  if (had) [...list.children].find((b) => b.dataset.tag === had)?.focus();
}

Object.assign(hear, {
  tags(told) {
    tags = new Map(Object.entries(told.tags));
    for (const holder of document.querySelectorAll(".tags")) fillTags(holder, true);
    state.tree?.map.draw();
    fillTagger();
  },
});
