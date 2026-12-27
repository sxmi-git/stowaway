"use strict";
// Searching every name on the drives, finding copies, and what has grown.

const find = {
  text: "", order: "size", back: true,
  id: 0, asked: "", shown: "", result: null, picked: 0,
  chosen: new Set(), // which results are selected, by what they are called in `at`
  from: 0, // where a selection made with Shift starts
  waiting: 0, // when a search was sent that has no answer yet
  reading: "", // the drive whose names are being read
  tried: false,
};
let page = null; // the parts of the search page that change

const CHIPS = [
  ["Largest", ""], ["Over 1 GB", "size:>1gb"], ["Not changed for a year", "old:1y size:>100mb"],
  ["Changed this week", "dm:week"], ["Videos", "video:"], ["Pictures", "pic:"], ["Music", "audio:"],
  ["Documents", "doc:"], ["ZIP and disc files", "zip:"], ["Programs", "exe:"],
];
const HELP = [
  ["beach 2024", "both words, in any order"], ["\"beach 2024\"", "exactly that"], ["cat|dog", "either one"],
  ["!draft", "without that word"], ["*.psd", "* is any letters, ? is one"], ["ext:mp4;mkv", "these file types"],
  ["size:>1gb", "or size:10mb..50mb"], ["dm:week", "or dm:2024, dm:<2023-06"], ["old:6m", "not changed for 6 months"],
  ["path:downloads", "anywhere in the full path"], ["folder:", "only folders, or file: for only files"],
  ["tag:games", "tagged by you, with a right-click"],
];

const day = (time) => time ? new Date(time * 1000).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" }) : "";

function drawSearch() {
  const box = el("input", {
    type: "text", id: "find", value: find.text, spellcheck: "false", autocomplete: "off", maxlength: 300,
    placeholder: "Search every file by name", "aria-label": "Search every file by name",
    oninput: () => { find.text = box.value; seek(); },
    onkeydown: (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); page.rows.firstChild?.focus?.(); }
      else if (e.key === "Enter") openHit(0, e.ctrlKey);
      else if (e.key === "Escape" && box.value) { box.value = find.text = ""; seek(); }
    },
  });
  const use = (text) => { if (!help.hidden) helper.click(); box.value = find.text = text; seek(); box.focus(); };
  const help = el("div.help.panel", { hidden: true }, HELP.map(([code, means]) =>
    el("button", { onclick: () => use(code) }, el("b", null, code), el("span.soft", null, means))));
  const helper = el("button.quiet", { "aria-expanded": "false", onclick: () => {
    help.hidden = !help.hidden;
    helper.setAttribute("aria-expanded", String(!help.hidden));
  } }, "How to search");
  const chips = el("div.chips", null, CHIPS.map(([name, text]) =>
    el("button.chip", { "data-text": text, onclick: () => use(text) }, name)));
  const mine = el("div.chips.mine", { role: "group", "aria-label": "Your tags" });
  const heads = el("div.hit.head");
  const rows = el("div", { role: "listbox", "aria-label": "Found", "aria-multiselectable": "true", onkeydown: hitKeys });
  const status = el("span.soft", { role: "status" });
  const buttons = el("div.row-of-buttons");
  main.className = "fixed";
  main.replaceChildren(
    el("div.finder.panel", null, icon("search"), box, helper), chips, mine, help,
    el("div.hits.panel", null, heads, rows),
    el("div.under", null, status, buttons));
  page = { box, chips, mine, use, heads, rows, status, buttons };
  drawTagChips();
  find.shown = page.asked = "";
  drawHeads();
  if (find.result) gotHits(find.result, true);
  box.focus();
  if (!find.tried && !state.scan && !state.working) {
    find.tried = true;
    ask("index_all");
  }
  seek();
}

function drawHeads() {
  const head = (name, order, back) => el("button", {
    "aria-pressed": String(find.order === order),
    onclick: () => {
      find.back = find.order === order ? !find.back : back;
      find.order = order;
      drawHeads();
      seek();
    },
  }, name, find.order === order && el(find.back ? "i.falling" : "i.rising"));
  page.heads.replaceChildren(head("Name", "name", false), el("span", null, "Folder"), head("Size", "size", true), head("Changed", "date", true));
}

function seek(again = false) {
  find.id += 1;
  find.waiting = Date.now();
  find.asked = JSON.stringify([find.text, find.order, find.back]);
  ask("search", { id: find.id, text: find.text, order: find.order, back: find.back, again });
  pressChips();
}

function pressChips() {
  for (const chip of page?.box.isConnected ? main.querySelectorAll(".chip") : []) {
    chip.setAttribute("aria-pressed", String(chip.dataset.text === find.text.trim()));
  }
}

// One for each tag that something has, with how many things that is.
function drawTagChips() {
  const uses = new Map();
  for (const words of tags.values()) for (const tag of words) uses.set(tag, (uses.get(tag) ?? 0) + 1);
  const order = Object.keys(READY);
  const place = (tag) => (order.indexOf(readyOf(tag)) + order.length + 1) % (order.length + 1);
  const all = [...uses].sort((a, b) => place(a[0]) - place(b[0]) || b[1] - a[1]).slice(0, 14);
  page.mine.replaceChildren(...all.map(([tag, n]) => {
    const text = /\s/.test(tag) ? `tag:"${tag.toLowerCase()}"` : `tag:${tag.toLowerCase()}`;
    const ready = readyOf(tag);
    return el(`button.chip.hue-${hueOf(tag)}`, { "data-text": text, onclick: () => page.use(text) },
      ready ? icon(READY[ready][0]) : el("i.dot"), tag, el("span.soft", null, String(n)));
  }));
  pressChips();
}

// Files come and go, so the same search is repeated while it is on screen.
// Not while one is still running, or a slow one would never get to answer.
setInterval(() => {
  const busy = find.waiting && Date.now() - find.waiting < 60000;
  if (state.page === "search" && page && !document.hidden && !busy) seek(true);
}, 2000);

// The words of a search that stand for part of a name.
const plain = () => (find.text.match(/(?:\w+:)?"[^"]*"|[^\s|]+/g) || [])
  .filter((w) => !/^!|[*?\\]/.test(w) && (w[0] === '"' || !w.includes(":")))
  .map((w) => w.replaceAll('"', "").toLowerCase()).filter(Boolean);

function marked(name) {
  const lower = name.toLowerCase();
  // Some letters change length in lower case, so places wouldn't line up.
  if (lower.length !== name.length) return [name];
  const on = new Array(name.length).fill(false);
  for (const word of plain()) {
    for (let i = lower.indexOf(word); i >= 0; i = lower.indexOf(word, i + 1)) on.fill(true, i, i + word.length);
  }
  const parts = [];
  for (let i = 0; i < name.length;) {
    let end = i;
    while (end < name.length && on[end] === on[i]) end++;
    parts.push(on[i] ? el("mark", null, name.slice(i, end)) : name.slice(i, end));
    i = end;
  }
  return parts;
}

function gotHits(result, again) {
  if (!again) {
    if (result.id !== find.id) return;
    find.waiting = 0;
    if (result.same) return;
  }
  if (result.hint) {
    if (state.page === "search" && page) page.status.textContent = result.hint;
    return;
  }
  find.result = result;
  if (state.page !== "search" || !page) return;
  const { hits, total, bytes, bases, missed } = result;
  const known = JSON.stringify([hits, find.asked]);
  if (known !== find.shown) {
    const same = page.asked === find.asked;
    const held = page.rows.contains(document.activeElement);
    const pane = page.rows.parentNode;
    const top = pane.scrollTop;
    find.shown = known;
    page.asked = find.asked;
    if (!same) { find.picked = find.from = 0; find.chosen.clear(); }
    // Rows that stay the same are kept, which is quicker than new ones.
    const words = plain().join("\n");
    const old = new Map([...page.rows.children].map((row) => [row.key, row]));
    const change = () => {
      page.rows.replaceChildren(...hits.map((hit, i) => {
        const key = JSON.stringify([hit, words]);
        const row = old.get(key) ?? hitRow(hit);
        Object.assign(row, { key, index: i, name: String(hit.at) });
        return row;
      }));
      pane.scrollTop = same ? top : 0;
    };
    if (same) {
      // Something on the drive changed just now, so show what.
      for (const row of glide(page.rows, pane, (row) => row.name, change)) {
        move(row, [{ background: "color-mix(in srgb, var(--press) 22%, transparent)" }, { background: "transparent" }], 1200, { easing: "ease-out" });
      }
    } else change();
    // Of what was selected, whatever is still there stays selected.
    const names = new Set(hits.map((hit) => String(hit.at)));
    for (const at of find.chosen) if (!names.has(at)) find.chosen.delete(at);
    pickHit(Math.max(0, Math.min(find.picked, hits.length - 1)), held, find.chosen.size ? "keep" : "");
  }
  if (find.reading && !bases.length) return;
  page.status.textContent = !bases.length ? "No drive has been read yet."
    : `${total === 1 ? "1 thing" : `${total.toLocaleString("en-GB")} things`}${bytes ? `, ${size(bytes)},` : ""} on ${bases.join(" and ")}.`
      + (total > hits.length ? ` Showing the first ${hits.length}.` : "")
      + (find.reading ? ` Still reading ${find.reading}.` : "")
      + (missed ? " A lot has changed since, so scan again to be sure." : "");
}

function hitRow(hit) {
  const row = el("div.hit", {
    role: "option", tabindex: -1, "aria-selected": "false",
    onclick: (e) => pickHit(row.index, true, e.shiftKey ? "to" : e.ctrlKey ? "also" : ""),
    ondblclick: () => openHit(row.index),
  },
    el("span.name", { title: hit.name }, icon(hit.folder ? "folder" : "doc"), el("span", null, marked(hit.name)), tagsFor(`${hit.place}\\${hit.name}`)),
    el("span.soft", { title: hit.place }, hit.place),
    el("span", null, size(hit.size)),
    el("span.soft", null, day(hit.time)));
  // One that isn't selected becomes the only one, as in File Explorer.
  taggable(row, () => {
    if (!find.chosen.has(row.name)) pickHit(row.index, true);
    const hits = chosenHits();
    return {
      name: hits.length > 1 ? `${hits.length} things` : hit.name,
      paths: hits.map((h) => `${h.place}\\${h.name}`), what: { hits: hits.map((h) => h.at) },
    };
  });
  return row;
}

// Selects a result: only that one, "also" that one, or everything from the last
// one "to" here. "keep" changes nothing.
function pickHit(i, focus, how = "") {
  const { rows, buttons } = page;
  const hits = find.result?.hits ?? [];
  const hit = hits[i];
  buttons.replaceChildren();
  if (!hit) return;
  const { chosen } = find;
  const name = String(hit.at);
  if (how !== "to" && how !== "keep") find.from = i;
  if (how === "also") chosen.has(name) && chosen.size > 1 ? chosen.delete(name) : chosen.add(name);
  else if (how !== "keep") {
    chosen.clear();
    const [a, b] = how === "to" ? [Math.min(find.from, i), Math.max(find.from, i)] : [i, i];
    for (const h of hits.slice(a, b + 1)) chosen.add(String(h.at));
  }
  find.picked = i;
  for (const row of rows.children) {
    const on = String(chosen.has(row.name));
    if (row.getAttribute("aria-selected") !== on) row.setAttribute("aria-selected", on);
  }
  if (focus) rows.children[i].focus();
  const save = el("button.button", { title: "Everything found, as a table for Excel", onclick: () =>
    ask("export", { text: find.text, order: find.order, back: find.back }) }, "Save this list");
  const several = chosen.size > 1;
  buttons.append(...[
    el("button.button", { title: "Or press Delete", onclick: deleteHits }, icon("bin"), several ? `Delete ${chosen.size} things` : "Delete"),
    !several && el("button.button", { onclick: () => openHit(i) }, "Open"),
    !several && el("button.button", { onclick: () => openHit(i, true) }, "Show in File Explorer"),
    el("button.button.copier", { onclick: (e) => copy(chosenHits().map((h) => `${h.place}\\${h.name}`).join("\r\n"), e.target) }, several ? "Copy paths" : "Copy path"),
    save].filter(Boolean));
}

const chosenHits = () => (find.result?.hits ?? []).filter((hit) => find.chosen.has(String(hit.at)));

function deleteHits() {
  const at = chosenHits().map((hit) => hit.at);
  if (at.length) ask("delete_hits", { at });
}

function openHit(i, show = false) {
  const hit = find.result?.hits?.[i];
  if (hit) ask("open_hit", { at: hit.at, show });
}

function hitKeys(e) {
  const to = { ArrowDown: 1, ArrowUp: -1, PageDown: 12, PageUp: -12 }[e.key];
  const last = page.rows.children.length - 1;
  if (to === -1 && find.picked === 0) page.box.focus();
  else if (to) pickHit(Math.max(0, Math.min(last, find.picked + to)), true, e.shiftKey ? "to" : "");
  else if (e.key === "Home") pickHit(0, true, e.shiftKey ? "to" : "");
  else if (e.key === "End") pickHit(last, true, e.shiftKey ? "to" : "");
  else if (e.key === "Delete") deleteHits();
  else if (e.key === " " && e.ctrlKey) pickHit(find.picked, true, "also");
  else if (e.key === "a" && e.ctrlKey) { find.from = 0; pickHit(last, true, "to"); }
  else if (e.key === "Enter") openHit(find.picked, e.ctrlKey);
  else if (e.key === "c" && e.ctrlKey) page.buttons.querySelector(".copier")?.click();
  else return;
  e.preventDefault();
}

function searchFor(text) {
  find.text = text;
  Object.assign(find, { order: "size", back: true });
  go("search");
}

addEventListener("keydown", (e) => {
  if (e.ctrlKey && !e.altKey && e.key.toLowerCase() === "f") {
    e.preventDefault();
    if (state.page === "search" && page) { page.box.focus(); page.box.select(); } else go("search");
  }
});

// ---- Copies ---------------------------------------------------------------

function drawCopies() {
  const same = state.same;
  const body = [el("h1", null, "Duplicates"), el("p.soft", null,
    "Finds files of 1 MB and up with exactly the same contents, whatever they are called. Windows' own files are left out.")];
  if (state.working === "copies") {
    state.line = el("p", { role: "status" }, "Reading the names on your drives.");
    body.push(el("div.wide.panel.gap", null, state.line, el("button.button", { onclick: () => ask("stop") }, "Stop")));
  } else {
    body.push(el("div.wide.panel.gap", null,
      el("div", null,
        el("h2", null, !same ? "Every drive is searched" : !same.total ? "No duplicates were found" : `${size(same.extra)} is in extra copies`),
        el("p.soft", null, same?.total
          ? "Programs and games often need their own copy. Photos, videos and downloads are the ones to look at."
          : "This reads the files that could be the same, so it can take a few minutes.")),
      el("button.button" + (same ? "" : ".main"), {
        onclick: () => { state.working = "copies"; ask("dupes"); draw(); },
      }, same ? "Look again" : "Look for duplicates")));
    if (same?.total) {
      const open = new Set([...main.querySelectorAll(".copies details[open]")].map((d) => d.dataset.group));
      body.push(el("div.panel.copies", null, same.groups.map((g, i) => {
        // Those that were deleted here have no path any more.
        const left = g.paths.filter(Boolean);
        if (!left.length) return null;
        return el("details", { "data-group": i, open: open.has(String(i)) },
          el("summary", null, el("span.name", null, el("b", null, left[0].split("\\").pop()),
            el("span", null, left.length > 1 ? `${left.length} copies of ${size(g.size)}` : "Only this copy is left")),
            el("span.figure", null, left.length > 1 && size(g.size * (left.length - 1)))),
          el("ul.paths", null, g.paths.map((path, n) => path && taggable(el("li", null,
            el("button", { title: "Show in File Explorer", onclick: () => ask("open_same", { group: i, path: n }) }, path), tagsFor(path),
            left.length > 1 && toss(path, () => ask("delete_same", { group: i, path: n }))),
          () => ({ name: path.split("\\").pop(), paths: [path], what: { same: [i, n] } })))));
      })));
      if (same.total > same.groups.length) body.push(el("p.soft.end", null, `Showing the largest ${same.groups.length} of ${same.total.toLocaleString("en-GB")}.`));
    }
  }
  main.replaceChildren(el("div.page", null, body));
}

// ---- What has grown -------------------------------------------------------

function ago(time) {
  const hours = (Date.now() / 1000 - time) / 3600;
  if (hours < 1) return "less than an hour ago";
  if (hours < 36) return `${count(Math.round(hours), "hour")} ago`;
  return `${count(Math.round(hours / 24), "day")} ago`;
}

function drawChanges() {
  const f = state.found;
  const body = [el("h1", null, "What has changed")];
  const button = el("button.button.main", { onclick: () => { state.found = null; ask("drives"); go("storage"); } }, icon("drive"), "Choose a drive");
  if (!f || !f.whole) {
    body.push(el("p.soft", null, "See which folders grew or shrank since the last time you scanned a drive."),
      el("div.wide.panel.gap", null, el("div", null, el("h2", null, "Scan a whole drive first"),
        el("p.soft", null, "Folder sizes are remembered once a day, on this PC only.")), button));
  } else if (f.all) {
    body.push(el("p.soft", null, "What a scan as administrator finds isn't remembered, because other programs could read it. So there is nothing to compare it with."));
  } else if (!f.since) {
    body.push(el("p.soft", null, `This is the first scan of ${f.base} that Stowaway remembers. Scan it again another day to see what has grown.`));
  } else {
    const grown = f.changes.reduce((s, c) => s + c.now - c.was, 0);
    body.push(el("p.soft", null, `On ${f.base}, compared with ${ago(f.since)}. ` + (f.changes.length
      ? grown >= 0 ? `Together these take up ${size(grown)} more.` : `Together these take up ${size(-grown)} less.`
      : "Nothing changed by more than 50 MB.")));
    const most = Math.max(...f.changes.map((c) => Math.abs(c.now - c.was)), 1);
    if (f.changes.length) body.push(el("div.panel.changes", null, f.changes.map((c, i) => {
      const more = c.now - c.was;
      const bar = el("i");
      bar.style.width = `${Math.max(1, (Math.abs(more) / most) * 100)}%`;
      if (i < 24) move(bar, [{ transform: "scaleX(0)" }, { transform: "none" }], LONG * 1.5);
      const row = el(`button.change.${more > 0 ? "yours" : "safe"}`, {
        title: c.now ? "Show in File Explorer" : null, disabled: !c.now,
        onclick: () => ask("open_change", { change: i }),
      },
        el("span.figure", null, `${more > 0 ? "+" : "−"}${size(Math.abs(more))}`),
        el("span.name", null, el("b", null, c.path.split("\\").pop()), el("span", { title: c.path }, c.path)),
        el("span.soft", null, !c.was ? "New" : !c.now ? "Gone" : `${size(c.was)} before, ${size(c.now)} now`),
        el("span.grew", null, bar));
      return row;
    })));
  }
  main.replaceChildren(el("div.page", null, body));
}

Object.assign(hear, {
  hits: (r) => gotHits(r),
  indexing({ base }) {
    find.reading = base;
    if (state.page === "search" && page) { page.status.textContent = `Reading the names on ${base}.`; seek(); }
  },
  // Stopped to let something else go first, so it still has to be done.
  indexed({ stopped }) { find.reading = ""; find.tried = !stopped; if (state.page === "search" && page) seek(); },
  comparing() { if (state.working === "copies") state.comparing = true; },
  dupes(r) {
    if (!r.stopped) state.same = r;
    state.working = "";
    state.comparing = false;
    if (state.page === "copies") drawCopies();
  },
});
