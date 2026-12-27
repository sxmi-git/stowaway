"use strict";
// Stands in for the program so the page can be worked on in a browser, with a
// made-up PC. Not part of the app. See README.md.
(() => {
  window.known = { settings: {}, version: "0.4.0" };
  const GB = 2 ** 30, MB = 2 ** 20;
  const FILES = 1076; // in every GB, so that all counts add up
  let moving;
  const item = (name, verdict, gb, path, what, if_deleted, how = "", more = {}) =>
    ({ name, verdict, size: gb * GB, files: Math.round(gb * FILES), paths: [path], what, if_deleted, how, pattern: "", tool: null, compress: verdict === "yours", delete: verdict === "safe" || verdict === "unknown", ...more });
  const items = [
    item("Baldur's Gate 3", "yours", 146, "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Baldurs Gate 3", "A game installed through Steam.", "You download it again to play. Many games keep saves online or in Documents, but some keep them in this folder.", "In Steam, right-click the game, then Manage > Uninstall."),
    item("Xbox games", "yours", 212, "C:\\XboxGames\\Forza Horizon 5", "Installed through the Xbox app.", "The game breaks and Windows still thinks it is installed.", "Uninstall games in the Xbox app.", { paths: ["Forza Horizon 5", "Halo Infinite", "Sea of Thieves", "Grounded", "Minecraft for Windows"].map((n) => `C:\\XboxGames\\${n}`) }),
    item("Videos", "yours", 61.2, "C:\\Users\\sam\\Videos", "Your videos. Screen and game recordings usually land here.", "This may be the only copy.", "Old recordings are often the largest. Moving them to another drive frees the same space."),
    item("iPhone and iPad backups", "yours", 38.4, "C:\\Users\\sam\\Apple\\MobileSync\\Backup", "Full backups of an iPhone or iPad made on this PC.", "You can't restore a device from them. This may be the only copy of older photos and messages."),
    item("Windows", "keep", 24.1, "C:\\Windows", "Windows itself. Parts with their own explanation, such as downloaded updates, are listed separately.", "The PC stops working."),
    item("Capture", "unknown", 17.8, "C:\\Users\\sam\\Capture", "", "", "", { pattern: "{home}/Capture", compress: true }),
    item("Page file", "keep", 14, "C:\\pagefile.sys", "Disk space Windows uses when memory runs short. It can't be compressed, but it can be given a smaller limit.", "Windows won't let you while it is running. Without it, demanding programs can crash.", "", { tool: "page-file" }),
    item("Hibernation file", "yours", 12.7, "C:\\hiberfil.sys", "Holds what is in memory while the PC hibernates. Fast start-up uses it too.", "You lose hibernation and fast start-up.", "", { tool: "hibernation", compress: false }),
    item("NVIDIA shader cache", "safe", 11.3, "C:\\Users\\sam\\AppData\\Local\\NVIDIA\\DXCache", "Graphics code the NVIDIA driver prepares once for each game.", "It is made again. Games may stutter the first time you play."),
    item("Downloads", "yours", 9.6, "C:\\Users\\sam\\Downloads", "Everything you have downloaded from the web.", "Whatever you delete is gone unless you can download it again.", "Sort the folder by size and start with old installers and ZIP files."),
    item("Temporary files", "safe", 8.2, "C:\\Users\\sam\\AppData\\Local\\Temp", "Scratch files programs leave behind. They are meant to be thrown away.", "Nothing, as long as your programs are closed. Windows refuses to delete the ones in use."),
    item("Windows Installer files", "keep", 7.4, "C:\\Windows\\Installer", "Setup files Windows keeps so that installed programs can be updated, repaired and removed.", "Some programs can no longer be updated or uninstalled."),
    item("Downloaded Windows updates", "safe", 4.9, "C:\\Windows\\SoftwareDistribution\\Download", "Update files that Windows has downloaded. Most have already been installed.", "Windows downloads again anything it still needs."),
    item("Recycle Bin", "yours", 3.1, "C:\\$Recycle.Bin", "Files you have deleted but can still get back.", "They are gone for good.", "", { tool: "recycle-bin", compress: false }),
    item("Discord's saved pictures", "safe", 0.9, "C:\\Users\\sam\\AppData\\Roaming\\discord\\Cache", "Pictures and videos you have scrolled past in Discord.", "Discord loads them again when you see them."),
  ];
  const icons = { "Baldur's Gate 3": "game", "Xbox games": "game", "Capture": "folder", "Discord's saved pictures": "chat", "Downloaded Windows updates": "system", "Downloads": "down", "Hibernation file": "memory", "NVIDIA shader cache": "game", "Page file": "memory", "Recycle Bin": "bin", "Temporary files": "temp", "Videos": "film", "Windows": "system", "Windows Installer files": "system", "iPhone and iPad backups": "phone" };
  for (const i of items) i.icon = icons[i.name];
  items.find((i) => i.name === "iPhone and iPad backups").delete = true;
  const file = (name, gb) => ({ name, size: gb * GB, files: 1, file: true, kids: [] });
  const dir = (name, ...kids) => {
    kids.sort((a, b) => b.size - a.size);
    const size = kids.reduce((s, k) => s + k.size, 0) + 40 * MB;
    return { name, size, files: Math.round(size / GB * FILES), file: false, kids };
  };
  // So many files that take up so much together, each smaller than the last.
  const many = (n, start, type, gb) => {
    const parts = Array.from({ length: n }, (_, i) => 1 / (i + 1.5));
    const all = parts.reduce((s, p) => s + p, 0);
    return parts.map((p, i) => file(`${start} ${i + 1}.${type}`, gb * p / all));
  };
  const root = dir("",
    dir("Program Files (x86)", dir("Steam", dir("steamapps", dir("common", dir("Baldurs Gate 3", dir("Data", ...many(24, "Textures", "pak", 145)), dir("bin", file("bg3.exe", 0.5), file("engine.dll", 0.3))))))),
    dir("Program Files", ...many(6, "library", "dll", 7.6)),
    dir("XboxGames",
      dir("Forza Horizon 5", dir("Content", dir("media", ...many(16, "Tracks", "zip", 96)), dir("audio", ...many(9, "Radio", "bank", 14.5)), file("ForzaHorizon5.exe", 0.4))),
      dir("Halo Infinite", dir("Content", dir("deploy", ...many(18, "module", "bin", 46)), file("HaloInfinite.exe", 0.2))),
      dir("Sea of Thieves", dir("Content", ...many(12, "Athena", "pak", 38.4))),
      dir("Grounded", dir("Content", ...many(7, "Maine", "pak", 11.6))),
      dir("Minecraft for Windows", dir("Content", ...many(6, "data", "bin", 1.7)))),
    dir("Users", dir("sam",
      dir("Videos", ...many(14, "Recording", "mp4", 61.16)),
      dir("Apple", dir("MobileSync", dir("Backup", ...many(8, "Backup", "zip", 38.32)))),
      dir("Capture", ...many(6, "Take", "wav", 17.76)),
      dir("Downloads", ...many(8, "setup", "exe", 9.56)),
      dir("Pictures", ...many(9, "Panorama", "tif", 5.6)),
      dir("AppData",
        dir("Local", dir("NVIDIA", dir("DXCache", ...many(12, "shaders", "bin", 11.2))), dir("Temp", ...many(7, "part", "tmp", 8.1))),
        dir("Roaming", dir("discord", dir("Cache", ...many(3, "data", "bin", 0.8))))))),
    dir("Windows",
      dir("System32", ...many(9, "driver", "dll", 14)), dir("WinSxS", ...many(5, "part", "cab", 9.8)),
      dir("Installer", ...many(6, "setup", "msi", 7.3)), dir("SoftwareDistribution", dir("Download", ...many(4, "update", "cab", 4.8)))),
    dir("$Recycle.Bin", ...many(3, "old", "zip", 3)),
    file("pagefile.sys", 14), file("hiberfil.sys", 12.7));
  const at = (node) => node.reduce((n, i) => n.kids[i], root);
  const xbox = items.find((i) => i.name === "Xbox games");
  Object.assign(xbox, { size: root.kids.find((k) => k.name === "XboxGames").kids.reduce((all, k) => all + k.size, 0) });
  items.sort((a, b) => b.size - a.size);
  const nodeOf = (path) => {
    let n = root;
    return path.split("\\").slice(1).map((name) => { const i = n.kids.findIndex((k) => k.name === name && !k.gone); n = n.kids[i]; return i; });
  };
  const kidsOf = (n) => ({ shown: n.kids.map((k, i) => ({ ...k, at: i, kids: undefined, open: k.kids.length > 0 })).filter((k) => !k.gone), rest: n.size - n.kids.reduce((s, k) => s + k.size, 0), rest_files: 310 });
  const map = (n, i) => [i, n.name, n.size, n.file, n.kids.map(map)];
  const drives = [
    { letter: "C:", label: "Windows", total: 931 * GB, free: 331 * GB, fixed: true },
    { letter: "D:", label: "Archive", total: 1863 * GB, free: 1204 * GB, fixed: true },
  ];
  const status = { drive: "C:", bin_size: 3.1 * GB, bin_items: 214, hibernation: "full", hibernation_size: 12.7 * GB, page: "automatic", page_size: 14 * GB, page_limit: 6, memory: 32 * GB };
  const tell = (what, data = {}, wait = 30) => setTimeout(() => window.receive(JSON.parse(JSON.stringify({ tell: what, ...data }))), wait);
  const changes = [["Program Files (x86)\\Steam\\steamapps\\common\\Baldurs Gate 3", 118, 146], ["Users\\sam\\Videos", 43.7, 61.2], ["Users\\sam\\AppData\\Local\\Temp", 1.1, 8.2], ["Windows.old", 21.4, 0], ["Users\\sam\\Capture", 0, 17.8], ["Users\\sam\\Downloads", 12.9, 9.6]]
    .map(([path, was, now]) => ({ path: "C:\\" + path, was: was * GB, now: now * GB }))
    .sort((a, b) => Math.abs(b.now - b.was) - Math.abs(a.now - a.was));
  const today = Date.now() / 1000;
  const everything = [];
  const list = (n, place) => n.kids.forEach((k, i) => {
    everything.push({ at: [1, everything.length], name: k.name, place, size: k.size, time: today - ((i * 37 + everything.length * 11) % 900) * 86400, folder: !k.file });
    list(k, `${place}\\${k.name}`);
  });
  list(root, "C:");
  const sizeOf = (name) => everything.find((h) => h.name === name).size;
  const groups = [["Panorama 4.tif", ["Pictures", "Downloads\\phone"]], ["Recording 6.mp4", ["Videos", "Desktop\\to edit"]], ["setup 3.exe", ["Downloads", "Downloads\\old", "Desktop"]]]
    .map(([name, places]) => ({ size: sizeOf(name), paths: places.map((p) => `C:\\Users\\sam\\${p}\\${name}`) }))
    .sort((a, b) => b.size * b.paths.length - a.size * a.paths.length);
  const types = [["pak", 195, 1012], ["zip", 137.3, 230], ["mp4", 61.1, 96], ["bin", 59.7, 8062], ["sys", 27.2, 940], ["dll", 21.9, 30211], ["wav", 17.7, 58], ["cab", 14.6, 1630], ["bank", 14.5, 9], ["exe", 10.6, 2212], ["", 3, 40122]]
    .map(([name, gb, files]) => ({ name, size: gb * GB, files }));
  const found = () => ({ base: "C:", drive: drives[0], whole: true, items, small: 14 * GB, counted: items.reduce((s, i) => s + i.size, 0) + 14 * GB, files: 402118, types });
  const tags = {
    "c:\\users\\sam\\capture": ["Music", "Band practice"], "c:\\users\\sam\\videos": ["Check later"],
    "c:\\users\\sam\\downloads": ["Can go"], "c:\\users\\sam\\pictures": ["Photos", "Keep"],
    "c:\\xboxgames\\grounded": ["Can go"], "c:\\users\\sam\\apple\\mobilesync\\backup": ["Backups"],
  };
  // What is being asked about: its paths, its size, and what to do when it goes.
  let doomed = null;
  const doom = (paths, bytes, gone, more = {}) => {
    const what = { paths: paths.slice(0, 5), many: paths.length, copy: false };
    if (/^C:\\(Windows|pagefile|hiberfil|Users\\sam$|Users$|Program Files \(x86\)$)/.test(paths[0])) {
      return tell("doomed", { ...what, problem: "This belongs to Windows, so it is off limits. Deleting it can stop the PC starting." });
    }
    doomed = { bytes, gone, files: Math.max(1, Math.round(bytes / GB * FILES)) };
    tell("doomed", { ...what, ...more });
    tell("doomed", { ...what, files: doomed.files, bytes, contents: false, notes: [], how: [], bin: bytes < 40 * GB, ...more }, 90);
  };
  const cut = (node) => {
    const trail = node.map((_, i) => at(node.slice(0, i)));
    const lost = at(node);
    const { size, files } = lost;
    for (const n of trail) { n.size -= size; n.files -= files; }
    Object.assign(lost, { gone: true, size: 0, files: 0, kids: [] });
    return { node, how: "gone", trail: [...trail, lost].map((n) => [n.size, n.files]) };
  };
  let admin = false;
  let startup = { start: "nothing", menu: false };
  const answers = {
    delete_item({ item: i }) {
      const it = items[i];
      doom(it.paths, it.size, () => { items.splice(i, 1); return { found: found(), cuts: [] }; },
        { contents: it.verdict === "safe", notes: [it.if_deleted || ""].filter(Boolean), how: [it.how].filter(Boolean) });
    },
    delete_node({ node }) {
      const path = ["C:", ...node.map((_, i) => at(node.slice(0, i + 1)).name)].join("\\");
      doom([path], at(node).size, () => {
        const { size } = at(node);
        const i = items.findIndex((it) => it.paths.some((p) => `${path}\\`.startsWith(`${p}\\`)));
        const cuts = [cut(node)];
        if (i >= 0) {
          items[i].size -= size;
          items[i].paths = items[i].paths.filter((p) => p !== path);
          if (!items[i].paths.length) items.splice(i, 1);
          items.sort((a, b) => b.size - a.size);
        }
        return { cuts, found: found() };
      });
    },
    delete_hits({ at: list }) {
      const hits = everything.filter((h) => list.some((a) => String(a) === String(h.at)));
      doom(hits.map((h) => `${h.place}\\${h.name}`), hits.reduce((s, h) => s + h.size, 0), () => { for (const h of hits) everything.splice(everything.indexOf(h), 1); return {}; });
    },
    delete_same({ group: g, path: n }) {
      doom([groups[g].paths[n]], groups[g].size, () => ({ copies: [[g, n]] }), { copy: true });
    },
    delete({ bin }) {
      const { bytes, files, gone } = doomed;
      for (let i = 1; i < 6; i++) tell("progress", { bytes: bytes * i / 6, files: bin ? 0 : Math.round(files * i / 6) }, i * 130);
      setTimeout(() => {
        drives[0].free += bin ? 0 : bytes;
        tell("deleted", { bin, bytes, files, in_use: 0, denied: 0, other: 0, no_bin: 0, stopped: false, done: true, copies: [], ...gone() });
      }, 800);
    },
    forget() { doomed = null; },
    // Add ?new to the address to see what a newer version looks like.
    check({ now }) {
      const out = location.search === "?new";
      if (out || now) tell("update", { version: out ? "0.4.0" : null, notes: out ? "## New\n- Scans network drives\n- Fixes the map on two screens" : "", size: 3 * 1048576, asked: now }, now ? 500 : 50);
    },
    update() {
      tell("updating", { size: 3 * 1048576 }, 300);
      for (let i = 1; i < 8; i++) tell("progress", { bytes: i * 3 * 1048576 / 8, files: 0 }, 300 + i * 120);
      tell("updating", { ready: true }, 1300);
      tell("updated", { problem: "The update wasn't installed. Stowaway carries on as it was." }, 3000);
    },
    tags() { tell("tags", { tags }); },
    tag({ what, tag, on }) {
      const [kind, value] = Object.entries(what)[0];
      const paths = {
        item: ([i, n]) => (n == null ? items[i].paths : [items[i].paths[n]]),
        node: (node) => [["C:", ...node.map((_, i) => at(node.slice(0, i + 1)).name)].join("\\")],
        hits: (list) => everything.filter((h) => list.some((a) => String(a) === String(h.at))).map((h) => `${h.place}\\${h.name}`),
        same: ([g, n]) => [groups[g].paths[n]],
      }[kind](value);
      for (const path of paths.map((p) => p.toLowerCase())) {
        const rest = (tags[path] ?? []).filter((t) => t.toLowerCase() !== tag.toLowerCase());
        tags[path] = on ? [...rest, tag] : rest;
        if (!tags[path].length) delete tags[path];
      }
      tell("tags", { tags }, 5);
    },
    room() { tell("room", { bytes: 41 * 1048576 }); },
    save({ remember }) { if (!remember) tell("room", { bytes: 0 }); },
    index_all() { tell("indexing", { base: "C:" }); tell("indexed", {}, 400); },
    // Only plain words and video: work here; the real thing is in src/query.rs.
    search({ id, text, order, back }) {
      const [, quoted, bare] = text.toLowerCase().match(/tag:(?:"([^"]*)"|(\S*))/) ?? [];
      const wanted = quoted ?? bare ?? "";
      text = text.replace(/tag:"[^"]*"/i, "tag:");
      const words = text.toLowerCase().split(/\s+/).filter((w) => w && !w.includes(":"));
      const hits = everything.filter((h) => words.every((w) => h.name.toLowerCase().includes(w)) && (words.length || text.includes("tag:") || !h.folder) && (!text.includes("video:") || h.name.endsWith("mp4"))
        && (!text.includes("tag:") || tags[`${h.place}\\${h.name}`.toLowerCase()]?.some((t) => t.toLowerCase().includes(wanted))));
      const key = { name: (h) => h.name.toLowerCase(), size: (h) => h.size, date: (h) => h.time }[order];
      hits.sort((a, b) => (key(a) < key(b) ? -1 : 1) * (back ? -1 : 1));
      tell("hits", { id, hits, total: hits.length, bytes: hits.reduce((s, h) => s + (h.folder ? 0 : h.size), 0), bases: ["C:"], missed: false }, 5);
    },
    dupes() { tell("comparing"); tell("progress", { files: 3, bytes: 4 * GB }, 200); tell("dupes", { groups, total: groups.length, extra: groups.reduce((s, g) => s + g.size * (g.paths.length - 1), 0) }, 900); },
    drives: () => tell("drives", { drives }),
    scan() {
      tell("scanning", { base: "C:", drive: drives[0], whole: true });
      for (let i = 1; i < 6; i++) tell("progress", { bytes: i * 70 * GB, files: i * 61234 }, i * 120);
      tell("found", { ...found(), all: admin, denied: 3, since: Date.now() / 1000 - 6 * 86400, changes }, 800);
      tell("ready", {}, 850);
    },
    startup({ start, menu }) { startup = { start: start ?? startup.start, menu: menu ?? startup.menu }; tell("startup", startup); },
    admin() { admin = true; tell("admin", { on: true }, 400); },
    kids: ({ node }) => {
      tell("kids", { node, kids: kidsOf(at(node)) });
    },
    inside({ item: i }) {
      const parts = items[i].paths.map((path) => { const node = nodeOf(path); const n = at(node); return { ...n, kids: undefined, node, path, open: n.kids.length > 0 }; });
      const only = parts.length === 1 && !parts[0].file && at(parts[0].node);
      tell("inside", { item: i, parts, more: 0, kids: only ? kidsOf(only) : null }, 5);
    },
    map: ({ node }) => tell("map", { node, map: map(at(node), 0) }),
    tools: () => tell("tools", { status, problem: null }),
    compress_item({ item: i }) {
      tell("target", { paths: items[i].paths });
      tell("estimate", { outcome: { before: items[i].size, after: items[i].size * 0.63, changed: 900, skipped: 40, refused: 0, already: 0 } }, 700);
    },
    move_item({ item: i }) {
      moving = items[i];
      tell("move_from", { from: items[i].paths[0] });
      tell("move_from", { from: items[i].paths[0], files: items[i].files, bytes: items[i].size }, 500);
    },
    move_to() { tell("move_to", { to: "D:\\" + (moving ?? items[0]).paths[0].split("\\").pop(), link: true }); tell("idle", {}, 40); },
    move({ link }) {
      tell("progress", { files: 4120, bytes: 61 * GB }, 200);
      tell("moved", { moved: { files: (moving ?? items[0]).files, bytes: (moving ?? items[0]).size, to: "D:\\" + (moving ?? items[0]).paths[0].split("\\").pop(), link, leftover: null } }, 1200);
    },
    shrink() {
      tell("progress", { files: 321, bytes: 40 * GB }, 200);
      tell("shrunk", { stopped: false, outcome: { before: 146 * GB, after: 92 * GB, changed: 901, skipped: 40, refused: 2, already: 0 } }, 900);
    },
    undo: () => tell("undone", { stopped: false, outcome: { before: 92 * GB, after: 146 * GB, changed: 901, skipped: 40, refused: 0, already: 0 } }, 500),
  };
  window.ipc = { postMessage: (text) => { const m = JSON.parse(text); answers[m.ask]?.(m); } };
})();
