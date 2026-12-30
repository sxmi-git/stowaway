//! A made-up PC to try the pages with. It answers what the page asks for, a
//! little later, the way the program does. The clock belongs to the test, and
//! no window is opened.

use super::*;
use crate::app::Thing;
use crate::explain::Item;
use crate::query::Order;
use crate::ui::gfx::Gfx;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub const GB: f64 = (1u64 << 30) as f64;
const MB: f64 = (1u64 << 20) as f64;
/// In every GB, so that all counts add up.
const FILES: f64 = 1076.0;

/// Name, verdict, GB, icon, tool, path, what it is, what happens, how.
type Row = (&'static str, &'static str, f64, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
const ITEMS: &[Row] = &[
    ("Baldur's Gate 3", "yours", 146.0, "game", "", r"C:\Program Files (x86)\Steam\steamapps\common\Baldurs Gate 3",
     "A game installed through Steam.",
     "You download it again to play. Many games keep saves online or in Documents, but some keep them in this folder.", "In Steam, right-click the game, then Manage > Uninstall."),
    ("Xbox games", "yours", 212.0, "game", "", r"C:\XboxGames\Forza Horizon 5",
     "Installed through the Xbox app.",
     "The game breaks and Windows still thinks it is installed.", "Uninstall games in the Xbox app."),
    ("Videos", "yours", 61.2, "film", "", r"C:\Users\sam\Videos",
     "Your videos. Screen and game recordings usually land here.",
     "This may be the only copy.", "Old recordings are often the largest. Moving them to another drive frees the same space."),
    ("iPhone and iPad backups", "yours", 38.4, "phone", "", r"C:\Users\sam\Apple\MobileSync\Backup",
     "Full backups of an iPhone or iPad made on this PC.",
     "You can't restore a device from them. This may be the only copy of older photos and messages.", ""),
    ("Windows", "keep", 24.1, "system", "", r"C:\Windows",
     "Windows itself. Parts with their own explanation, such as downloaded updates, are listed separately.",
     "The PC stops working.", ""),
    ("Capture", "unknown", 17.8, "folder", "", r"C:\Users\sam\Capture",
     "",
     "", ""),
    ("Page file", "keep", 14.0, "memory", "page-file", r"C:\pagefile.sys",
     "Disk space Windows uses when memory runs short. It can't be compressed, but it can be given a smaller limit.",
     "Windows won't let you while it is running. Without it, demanding programs can crash.", ""),
    ("Hibernation file", "yours", 12.7, "memory", "hibernation", r"C:\hiberfil.sys",
     "Holds what is in memory while the PC hibernates. Fast start-up uses it too.",
     "You lose hibernation and fast start-up.", ""),
    ("NVIDIA shader cache", "safe", 11.3, "game", "", r"C:\Users\sam\AppData\Local\NVIDIA\DXCache",
     "Graphics code the NVIDIA driver prepares once for each game.",
     "It is made again. Games may stutter the first time you play.", ""),
    ("Downloads", "yours", 9.6, "down", "", r"C:\Users\sam\Downloads",
     "Everything you have downloaded from the web.",
     "Whatever you delete is gone unless you can download it again.", "Sort the folder by size and start with old installers and ZIP files."),
    ("Temporary files", "safe", 8.2, "temp", "", r"C:\Users\sam\AppData\Local\Temp",
     "Scratch files programs leave behind. They are meant to be thrown away.",
     "Nothing, as long as your programs are closed. Windows refuses to delete the ones in use.", ""),
    ("Windows Installer files", "keep", 7.4, "system", "", r"C:\Windows\Installer",
     "Setup files Windows keeps so that installed programs can be updated, repaired and removed.",
     "Some programs can no longer be updated or uninstalled.", ""),
    ("Old laptop", "unknown", 6.6, "folder", "", r"C:\Users\sam\Old laptop",
     "",
     "", ""),
    ("Downloaded Windows updates", "safe", 4.9, "system", "", r"C:\Windows\SoftwareDistribution\Download",
     "Update files that Windows has downloaded. Most have already been installed.",
     "Windows downloads again anything it still needs.", ""),
    ("Recycle Bin", "yours", 3.1, "bin", "recycle-bin", r"C:\$Recycle.Bin",
     "Files you have deleted but can still get back.",
     "They are gone for good.", ""),
    ("Discord's saved pictures", "safe", 0.9, "chat", "", r"C:\Users\sam\AppData\Roaming\discord\Cache",
     "Pictures and videos you have scrolled past in Discord.",
     "Discord loads them again when you see them.", ""),
];

const XBOX: [&str; 5] = ["Forza Horizon 5", "Halo Infinite", "Sea of Thieves", "Grounded", "Minecraft for Windows"];

fn items() -> Vec<Item> {
    let item = |&(name, verdict, gb, icon, tool, path, what, gone, how): &Row| {
        let paths = if name == "Xbox games" { XBOX.map(|game| format!(r"C:\XboxGames\{game}")).to_vec() } else { vec![path.to_string()] };
        let can = matches!(verdict, "safe" | "unknown") || name == "iPhone and iPad backups";
        serde_json::from_value(json!({
            "name": name, "verdict": verdict, "size": (gb * GB) as u64, "files": (gb * FILES).round() as u64, "paths": paths,
            "what": what, "if_deleted": gone, "how": how, "icon": icon, "tool": if tool.is_empty() { None } else { Some(tool) },
            "pattern": if name == "Capture" { "{home}/Capture" } else { "" },
            "compress": (verdict == "yours" && tool != "hibernation" && tool != "recycle-bin") || name == "Capture", "delete": can,
        }))
        .unwrap()
    };
    ITEMS.iter().map(item).collect()
}

#[derive(Clone, Default)]
struct Folder {
    name: String,
    size: f64,
    files: u64,
    file: bool,
    gone: bool,
    kids: Vec<Folder>,
}

fn file(name: &str, gb: f64) -> Folder {
    Folder { name: name.into(), size: gb * GB, files: 1, file: true, ..Default::default() }
}

fn dir<const N: usize>(name: &str, kids: [Vec<Folder>; N]) -> Vec<Folder> {
    let mut kids = kids.concat();
    kids.sort_by(|a, b| b.size.total_cmp(&a.size));
    let size = kids.iter().map(|k| k.size).sum::<f64>() + 40.0 * MB;
    vec![Folder { name: name.into(), size, files: (size / GB * FILES).round() as u64, kids, ..Default::default() }]
}

/// So many files that take up so much together, each smaller than the last.
fn many(n: usize, start: &str, kind: &str, gb: f64) -> Vec<Folder> {
    let part = |i: usize| 1.0 / (i as f64 + 1.5);
    let all: f64 = (0..n).map(part).sum();
    (0..n).map(|i| file(&format!("{start} {}.{kind}", i + 1), gb * part(i) / all)).collect()
}

#[rustfmt::skip]
fn everything() -> Folder {
    let one = |name, gb| vec![file(name, gb)];
    dir("", [
        dir("Program Files (x86)", [dir("Steam", [dir("steamapps", [dir("common", [dir("Baldurs Gate 3", [
            dir("Data", [many(24, "Textures", "pak", 145.0)]), dir("bin", [one("bg3.exe", 0.5), one("engine.dll", 0.3)]),
        ])])])])]),
        dir("Program Files", [many(6, "library", "dll", 7.6)]),
        dir("XboxGames", [
            dir("Forza Horizon 5", [dir("Content", [dir("media", [many(16, "Tracks", "zip", 96.0)]), dir("audio", [many(9, "Radio", "bank", 14.5)]), one("ForzaHorizon5.exe", 0.4)])]),
            dir("Halo Infinite", [dir("Content", [dir("deploy", [many(18, "module", "bin", 46.0)]), one("HaloInfinite.exe", 0.2)])]),
            dir("Sea of Thieves", [dir("Content", [many(12, "Athena", "pak", 38.4)])]),
            dir("Grounded", [dir("Content", [many(7, "Maine", "pak", 11.6)])]),
            dir("Minecraft for Windows", [dir("Content", [many(6, "data", "bin", 1.7)])]),
        ]),
        dir("Users", [dir("sam", [
            dir("Videos", [many(14, "Recording", "mp4", 61.16)]),
            dir("Apple", [dir("MobileSync", [dir("Backup", [many(8, "Backup", "zip", 38.32)])])]),
            dir("Capture", [many(6, "Take", "wav", 17.76)]),
            dir("Downloads", [many(8, "setup", "exe", 9.56)]),
            dir("Old laptop", [dir("Desktop", [many(40, "Scan", "pdf", 3.2)]), dir("Documents", [many(40, "Notes", "docx", 3.28)])]),
            dir("Pictures", [many(9, "Panorama", "tif", 5.6)]),
            dir("AppData", [
                dir("Local", [dir("NVIDIA", [dir("DXCache", [many(12, "shaders", "bin", 11.2)])]), dir("Temp", [many(7, "part", "tmp", 8.1)])]),
                dir("Roaming", [dir("discord", [dir("Cache", [many(3, "data", "bin", 0.8)])])]),
            ]),
        ])]),
        dir("Windows", [
            dir("System32", [many(9, "driver", "dll", 14.0)]), dir("WinSxS", [many(5, "part", "cab", 9.8)]),
            dir("Installer", [many(6, "setup", "msi", 7.3)]), dir("SoftwareDistribution", [dir("Download", [many(4, "update", "cab", 4.8)])]),
        ]),
        dir("$Recycle.Bin", [many(3, "old", "zip", 3.0)]),
        one("pagefile.sys", 14.0), one("hiberfil.sys", 12.7),
    ])
    .remove(0)
}

struct Hit {
    at: (u32, u32),
    name: String,
    place: String,
    size: u64,
    time: u64,
    folder: bool,
}

/// What is being asked about, and what happens when it goes.
struct Doomed {
    bytes: f64,
    files: u64,
    gone: Gone,
}

enum Gone {
    Item(usize),
    Node(Vec<usize>),
    Hits(Vec<(u32, u32)>),
    Same(usize, usize),
}

pub struct Pc {
    /// What is about to be said, and when.
    due: Vec<(f64, Value)>,
    now: f64,
    /// When the made-up PC looks at the clock.
    pub today: u64,
    items: Vec<Item>,
    root: Folder,
    hits: Vec<Hit>,
    groups: Vec<(u64, Vec<String>)>,
    tags: BTreeMap<String, Vec<String>>,
    free: f64,
    admin: bool,
    startup: (Value, bool),
    moving: usize,
    doomed: Option<Doomed>,
    /// A newer version, if there is one.
    pub newer: Option<&'static str>,
    /// Everything that was asked for.
    pub asked: Vec<String>,
}

impl Pc {
    fn new(today: u64) -> Pc {
        fn list(all: &mut Vec<Hit>, folder: &Folder, place: &str, today: u64) {
            for (i, kid) in folder.kids.iter().enumerate() {
                let days = ((i * 37 + (all.len() + 1) * 11) % 900) as u64;
                all.push(Hit { at: (1, all.len() as u32), name: kid.name.clone(), place: place.into(), size: kid.size as u64, time: today - days * 86400, folder: !kid.file });
                list(all, kid, &format!(r"{place}\{}", kid.name), today);
            }
        }
        let root = everything();
        let mut hits = vec![];
        list(&mut hits, &root, "C:", today);
        let mut items = items();
        let games: f64 = root.kids.iter().find(|k| k.name == "XboxGames").unwrap().kids.iter().map(|k| k.size).sum();
        items.iter_mut().find(|i| i.name == "Xbox games").unwrap().size = games as u64;
        items.sort_by_key(|i| std::cmp::Reverse(i.size));
        let size = |name: &str| hits.iter().find(|h| h.name == name).unwrap().size;
        let group = |name: &str, places: &[&str]| (size(name), places.iter().map(|p| format!(r"C:\Users\sam\{p}\{name}")).collect::<Vec<_>>());
        let mut groups = vec![
            group("Panorama 4.tif", &["Pictures", r"Downloads\phone"]),
            group("Recording 6.mp4", &["Videos", r"Desktop\to edit"]),
            group("setup 3.exe", &["Downloads", r"Downloads\old", "Desktop"]),
        ];
        groups.sort_by_key(|g| std::cmp::Reverse(g.0 * g.1.len() as u64));
        let tags = [
            (r"c:\users\sam\capture", vec!["Music", "Band practice"]),
            (r"c:\users\sam\videos", vec!["Check later"]),
            (r"c:\users\sam\downloads", vec!["Can go"]),
            (r"c:\users\sam\pictures", vec!["Photos", "Keep"]),
            (r"c:\xboxgames\grounded", vec!["Can go"]),
            (r"c:\users\sam\apple\mobilesync\backup", vec!["Backups"]),
        ];
        let tags = tags.into_iter().map(|(path, tags)| (path.to_string(), tags.into_iter().map(String::from).collect())).collect();
        Pc {
            due: vec![],
            now: 0.0,
            today,
            items,
            root,
            hits,
            groups,
            tags,
            free: 331.0 * GB,
            admin: false,
            startup: (json!("nothing"), false),
            moving: 0,
            doomed: None,
            newer: None,
            asked: vec![],
        }
    }

    fn tell(&mut self, what: &str, data: Value) {
        self.tell_in(30.0, what, data);
    }

    fn tell_in(&mut self, wait: f64, what: &str, mut data: Value) {
        data["tell"] = what.into();
        self.due.push((self.now + wait, data));
    }

    fn at(&self, node: &[usize]) -> &Folder {
        node.iter().fold(&self.root, |folder, i| &folder.kids[*i])
    }

    fn path(&self, node: &[usize]) -> String {
        (1..=node.len()).fold("C:".into(), |path, n| format!(r"{path}\{}", self.at(&node[..n]).name))
    }

    fn node_of(&self, path: &str) -> Vec<usize> {
        let mut folder = &self.root;
        let find = |name| {
            let i = folder.kids.iter().position(|k| k.name == name && !k.gone).unwrap();
            folder = &folder.kids[i];
            i
        };
        path.split('\\').skip(1).map(find).collect()
    }

    fn kids(&self, node: &[usize]) -> Value {
        let folder = self.at(node);
        let there = || folder.kids.iter().enumerate().filter(|(_, k)| !k.gone);
        let shown: Vec<_> = there()
            .map(|(i, k)| json!({ "at": i, "name": k.name, "size": k.size as u64, "files": k.files, "file": k.file, "open": !k.kids.is_empty() }))
            .collect();
        let rest = folder.size - there().map(|(_, k)| k.size).sum::<f64>();
        json!({ "shown": shown, "rest": rest.max(0.0) as u64, "rest_files": 310 })
    }

    fn drives(&self) -> Value {
        json!([
            { "letter": "C:", "label": "Windows", "total": (931.0 * GB) as u64, "free": self.free as u64, "fixed": true },
            { "letter": "D:", "label": "Archive", "total": (1863.0 * GB) as u64, "free": (1204.0 * GB) as u64, "fixed": true },
        ])
    }

    fn found(&self) -> Value {
        const TYPES: [(&str, f64, u64); 11] = [
            ("pak", 195.0, 1012), ("zip", 137.3, 230), ("mp4", 61.1, 96), ("bin", 59.7, 8062), ("sys", 27.2, 940), ("dll", 21.9, 30211),
            ("wav", 17.7, 58), ("cab", 14.6, 1630), ("bank", 14.5, 9), ("exe", 10.6, 2212), ("", 3.0, 40122),
        ];
        let types: Vec<_> = TYPES.iter().map(|(name, gb, files)| json!({ "name": name, "size": (gb * GB) as u64, "files": files })).collect();
        let small = (14.0 * GB) as u64;
        let counted = self.items.iter().map(|i| i.size).sum::<u64>() + small;
        json!({ "base": "C:", "drive": self.drives()[0], "whole": true, "items": self.items, "small": small, "counted": counted, "files": 402118, "types": types })
    }

    fn changes() -> Value {
        const ALL: [(&str, f64, f64); 6] = [
            (r"Program Files (x86)\Steam\steamapps\common\Baldurs Gate 3", 118.0, 146.0), (r"Users\sam\Videos", 43.7, 61.2),
            (r"Users\sam\AppData\Local\Temp", 1.1, 8.2), ("Windows.old", 21.4, 0.0), (r"Users\sam\Capture", 0.0, 17.8), (r"Users\sam\Downloads", 12.9, 9.6),
        ];
        let mut all = ALL.to_vec();
        all.sort_by(|a, b| (b.2 - b.1).abs().total_cmp(&(a.2 - a.1).abs()));
        all.iter().map(|(path, was, now)| json!({ "path": format!(r"C:\{path}"), "was": (was * GB) as u64, "now": (now * GB) as u64 })).collect()
    }

    fn doom(&mut self, paths: Vec<String>, bytes: f64, gone: Gone, more: Value) {
        const OFF: [&str; 5] = [r"C:\pagefile.sys", r"C:\hiberfil.sys", r"C:\Users", r"C:\Users\sam", r"C:\Program Files (x86)"];
        let mut all = json!({ "paths": paths.iter().take(5).collect::<Vec<_>>(), "many": paths.len(), "copy": false });
        if paths[0].starts_with(r"C:\Windows") || OFF.contains(&paths[0].as_str()) {
            all["problem"] = "This belongs to Windows, so it is off limits. Deleting it can stop the PC starting.".into();
            return self.tell("doomed", all);
        }
        let files = ((bytes / GB * FILES).round() as u64).max(1);
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        self.tell("doomed", all.clone());
        (all["files"], all["bytes"], all["bin"]) = (files.into(), (bytes as u64).into(), (bytes < 40.0 * GB).into());
        self.tell_in(90.0, "doomed", all);
        self.doomed = Some(Doomed { bytes, files, gone });
    }

    fn cut(&mut self, node: &[usize]) -> Value {
        let (size, files) = (self.at(node).size, self.at(node).files);
        let mut trail = vec![];
        let mut folder = &mut self.root;
        for i in node {
            (folder.size, folder.files) = (folder.size - size, folder.files - files);
            trail.push(json!([folder.size as u64, folder.files]));
            folder = &mut folder.kids[*i];
        }
        *folder = Folder { name: folder.name.clone(), file: folder.file, gone: true, ..Default::default() };
        trail.push(json!([0, 0]));
        json!({ "node": node, "how": "gone", "trail": trail })
    }

    fn delete(&mut self, bin: bool) {
        let Some(Doomed { bytes, files, gone }) = self.doomed.take() else { return };
        for i in 1..6 {
            let part = i as f64 / 6.0;
            self.tell_in(part * 780.0, "progress", json!({ "bytes": (bytes * part) as u64, "files": if bin { 0 } else { (files as f64 * part) as u64 } }));
        }
        let mut all = json!({ "bin": bin, "bytes": bytes as u64, "files": files, "done": true });
        if !bin {
            self.free += bytes;
        }
        match gone {
            Gone::Item(i) => {
                self.items.remove(i);
                (all["found"], all["cuts"]) = (self.found(), json!([]));
            }
            Gone::Node(node) => {
                let path = self.path(&node);
                all["cuts"] = json!([self.cut(&node)]);
                if let Some(i) = self.items.iter().position(|i| i.paths.iter().any(|p| format!(r"{path}\").starts_with(&format!(r"{p}\")))) {
                    let item = &mut self.items[i];
                    item.size -= bytes as u64;
                    item.paths.retain(|p| *p != path);
                    if item.paths.is_empty() {
                        self.items.remove(i);
                    }
                    self.items.sort_by_key(|i| std::cmp::Reverse(i.size));
                }
                all["found"] = self.found();
            }
            Gone::Hits(list) => self.hits.retain(|h| !list.contains(&h.at)),
            Gone::Same(group, path) => all["copies"] = json!([[group, path]]),
        }
        self.tell_in(800.0, "deleted", all);
    }

    fn paths(&self, what: &Thing) -> Vec<String> {
        match what {
            Thing::Item(i, None) => self.items[*i].paths.clone(),
            Thing::Item(i, Some(n)) => vec![self.items[*i].paths[*n].clone()],
            Thing::Node(node) => vec![self.path(node)],
            Thing::Hits(list) => self.hits.iter().filter(|h| list.contains(&h.at)).map(|h| format!(r"{}\{}", h.place, h.name)).collect(),
            Thing::Same(group, path) => vec![self.groups[*group].1[*path].clone()],
        }
    }

    /// Only plain words, `video:` and `tag:` work here; the real thing is in
    /// `query.rs`.
    fn search(&mut self, id: u64, text: &str, order: Order, back: bool) {
        let text = text.to_lowercase();
        let tag = text.split_once("tag:").map(|(_, rest)| rest.strip_prefix('"').map_or_else(|| rest.split(' ').next().unwrap(), |rest| rest.split('"').next().unwrap()));
        let plain = tag.map_or(text.clone(), |tag| text.replace(&format!("tag:\"{tag}\""), "").replace(&format!("tag:{tag}"), ""));
        let words: Vec<&str> = plain.split_whitespace().filter(|w| !w.contains(':')).collect();
        let fits = |h: &&Hit| {
            let tags = self.tags.get(&format!(r"{}\{}", h.place, h.name).to_lowercase());
            words.iter().all(|w| h.name.to_lowercase().contains(w))
                && (!words.is_empty() || tag.is_some() || !h.folder)
                && (!text.contains("video:") || h.name.ends_with("mp4"))
                && tag.is_none_or(|tag| tags.is_some_and(|all| all.iter().any(|t| t.to_lowercase().contains(tag))))
        };
        let mut hits: Vec<&Hit> = self.hits.iter().filter(fits).collect();
        match order {
            Order::Name => hits.sort_by_key(|h| h.name.to_lowercase()),
            Order::Size => hits.sort_by_key(|h| h.size),
            Order::Date => hits.sort_by_key(|h| h.time),
        }
        if back {
            hits.reverse();
        }
        let bytes: u64 = hits.iter().filter(|h| !h.folder).map(|h| h.size).sum();
        let list: Vec<_> = hits.iter().map(|h| json!({ "at": h.at, "name": h.name, "place": h.place, "size": h.size, "time": h.time, "folder": h.folder })).collect();
        let all = json!({ "id": id, "total": list.len(), "hits": list, "bytes": bytes, "bases": ["C:"], "missed": false });
        self.tell_in(5.0, "hits", all);
    }

    pub fn answer(&mut self, ask: Ask) {
        self.asked.push(format!("{ask:?}"));
        match ask {
            Ask::Drives => self.tell("drives", json!({ "drives": self.drives() })),
            Ask::Scan { .. } | Ask::Again => {
                self.tell("scanning", json!({ "base": "C:", "drive": self.drives()[0], "whole": true }));
                for i in 1..6u64 {
                    self.tell_in(i as f64 * 120.0, "progress", json!({ "bytes": i * 70 * GB as u64, "files": i * 61234 }));
                }
                let mut found = self.found();
                (found["all"], found["since"], found["changes"]) = (self.admin.into(), (self.today - 6 * 86400).into(), Pc::changes());
                self.tell_in(800.0, "found", found);
                self.tell_in(850.0, "ready", json!({}));
            }
            // Only a scan can be stopped here.
            Ask::Stop if self.due.iter().any(|(_, told)| told["tell"] == "ready") => {
                self.due.retain(|(_, told)| !["progress", "found", "ready"].iter().any(|what| told["tell"] == *what));
                self.tell("stopped", json!({}));
            }
            Ask::Kids { node } => self.tell("kids", json!({ "node": node, "kids": self.kids(&node) })),
            Ask::Inside { item } => {
                let nodes: Vec<_> = self.items[item].paths.iter().map(|p| (p.clone(), self.node_of(p))).collect();
                let part = |(path, node): &(String, Vec<usize>)| {
                    let k = self.at(node);
                    json!({ "node": node, "path": path, "name": k.name, "size": k.size as u64, "files": k.files, "file": k.file, "open": !k.kids.is_empty() })
                };
                let mut parts: Vec<_> = nodes.iter().map(part).collect();
                parts.sort_by_key(|p| std::cmp::Reverse(p["size"].as_u64()));
                let only = nodes.len() == 1 && !self.at(&nodes[0].1).file;
                let kids = if only { self.kids(&nodes[0].1) } else { Value::Null };
                self.tell_in(5.0, "inside", json!({ "item": item, "parts": parts, "more": 0, "kids": kids }));
            }
            Ask::Map { node } => {
                fn block(i: usize, folder: &Folder) -> Value {
                    let kids: Vec<_> = folder.kids.iter().enumerate().filter(|(_, k)| !k.gone).map(|(i, k)| block(i, k)).collect();
                    json!([i, folder.name, folder.size as u64, folder.file, kids])
                }
                self.tell("map", json!({ "node": node, "map": block(0, self.at(&node)) }));
            }
            Ask::Tools => {
                let gb = |gb: f64| (gb * GB) as u64;
                let status = json!({ "drive": "C:", "bin_size": gb(3.1), "bin_items": 214, "hibernation": "full", "hibernation_size": gb(12.7), "page": "automatic", "page_size": gb(14.0), "page_limit": 6, "memory": gb(32.0) });
                self.tell("tools", json!({ "status": status, "problem": null }));
            }
            Ask::CompressItem { item } => {
                let (before, paths) = (self.items[item].size, self.items[item].paths.clone());
                self.tell("target", json!({ "paths": paths }));
                self.tell_in(700.0, "estimate", json!({ "outcome": outcome(before, (before as f64 * 0.63) as u64, 0) }));
            }
            Ask::Shrink => {
                self.tell_in(200.0, "progress", json!({ "bytes": 40 * GB as u64, "files": 321 }));
                self.tell_in(900.0, "shrunk", json!({ "stopped": false, "outcome": outcome(146 * GB as u64, 92 * GB as u64, 2) }));
            }
            Ask::Undo => self.tell_in(500.0, "undone", json!({ "stopped": false, "outcome": outcome(92 * GB as u64, 146 * GB as u64, 0) })),
            Ask::MoveItem { item } => {
                self.moving = item;
                let (from, files, bytes) = (self.items[item].paths[0].clone(), self.items[item].files, self.items[item].size);
                self.tell("move_from", json!({ "from": from }));
                self.tell_in(500.0, "move_from", json!({ "from": from, "files": files, "bytes": bytes }));
            }
            Ask::MoveTo => {
                self.tell("move_to", json!({ "to": self.moved_to(), "link": true }));
                self.tell_in(40.0, "idle", json!({}));
            }
            Ask::Move { link } => {
                let (files, bytes) = (self.items[self.moving].files, self.items[self.moving].size);
                self.tell_in(200.0, "progress", json!({ "files": 4120, "bytes": 61 * GB as u64 }));
                self.tell_in(1200.0, "moved", json!({ "moved": { "files": files, "bytes": bytes, "to": self.moved_to(), "link": link, "leftover": null } }));
            }
            Ask::IndexAll => {
                self.tell("indexing", json!({ "base": "C:" }));
                self.tell_in(400.0, "indexed", json!({}));
            }
            Ask::Search { id, text, order, back, .. } => self.search(id, &text, order, back),
            Ask::DeleteItem { item, .. } => {
                let it = self.items[item].clone();
                let list = |text: String| if text.is_empty() { vec![] } else { vec![text] };
                let more = json!({ "contents": it.delete && ITEMS.iter().any(|i| i.0 == it.name && i.1 == "safe"), "notes": list(it.if_deleted), "how": list(it.how) });
                self.doom(it.paths, it.size as f64, Gone::Item(item), more);
            }
            Ask::DeleteNode { node } => self.doom(vec![self.path(&node)], self.at(&node).size, Gone::Node(node), json!({})),
            Ask::DeleteHits { at } => {
                let bytes: u64 = self.hits.iter().filter(|h| at.contains(&h.at)).map(|h| h.size).sum();
                self.doom(self.paths(&Thing::Hits(at.clone())), bytes as f64, Gone::Hits(at), json!({}));
            }
            Ask::DeleteSame { group, path } => self.doom(vec![self.groups[group].1[path].clone()], self.groups[group].0 as f64, Gone::Same(group, path), json!({ "copy": true })),
            Ask::Delete { bin } => self.delete(bin),
            Ask::Forget => self.doomed = None,
            Ask::Dupes => {
                let extra: u64 = self.groups.iter().map(|g| g.0 * (g.1.len() as u64 - 1)).sum();
                let groups: Vec<_> = self.groups.iter().map(|g| json!({ "size": g.0, "paths": g.1 })).collect();
                self.tell("comparing", json!({}));
                self.tell_in(200.0, "progress", json!({ "files": 3, "bytes": 4 * GB as u64 }));
                self.tell_in(900.0, "dupes", json!({ "total": groups.len(), "groups": groups, "extra": extra }));
            }
            Ask::Tags => self.tell("tags", json!({ "tags": self.tags })),
            Ask::Tag { what, tag, on } => {
                for path in self.paths(&what) {
                    let all = self.tags.entry(path.to_lowercase()).or_default();
                    all.retain(|t| t.to_lowercase() != tag.to_lowercase());
                    if on {
                        all.push(tag.clone());
                    }
                }
                self.tags.retain(|_, all| !all.is_empty());
                self.tell_in(5.0, "tags", json!({ "tags": self.tags }));
            }
            Ask::Admin => {
                self.admin = true;
                self.tell_in(400.0, "admin", json!({ "on": true }));
            }
            Ask::Save(settings) => {
                if !settings.remember {
                    self.tell("room", json!({ "bytes": 0 }));
                }
            }
            Ask::Startup { start, menu } => {
                if let Some(start) = start {
                    self.startup.0 = json!(start);
                }
                self.startup.1 = menu.unwrap_or(self.startup.1);
                self.tell("startup", json!({ "start": self.startup.0, "menu": self.startup.1 }));
            }
            Ask::Room => self.tell("room", json!({ "bytes": 41 * MB as u64 })),
            Ask::Check { now } => {
                if now || self.newer.is_some() {
                    self.tell_in(if now { 500.0 } else { 50.0 }, "update", json!({ "version": self.newer, "notes": "## New\n- Scans network drives\n- Fixes the map on two screens", "asked": now }));
                }
            }
            Ask::Update => {
                let size = 3 * MB as u64;
                self.tell_in(300.0, "updating", json!({ "size": size }));
                for i in 1..8 {
                    self.tell_in(300.0 + i as f64 * 120.0, "progress", json!({ "bytes": i * size / 8, "files": 0 }));
                }
                self.tell_in(1300.0, "updating", json!({ "ready": true }));
                self.tell_in(3000.0, "updated", json!({ "problem": "The update wasn't installed. Stowaway carries on as it was." }));
            }
            _ => {}
        }
    }

    fn moved_to(&self) -> String {
        format!(r"D:\{}", self.items[self.moving].paths[0].rsplit('\\').next().unwrap())
    }
}

fn outcome(before: u64, after: u64, refused: u64) -> Value {
    json!({ "before": before, "after": after, "changed": 900, "skipped": 40, "refused": refused, "already": 0 })
}

/// A page with the made-up PC behind it.
pub struct Stage {
    pub page: Page,
    pub pc: Rc<RefCell<Pc>>,
    asks: Rc<RefCell<Vec<Ask>>>,
}

impl Stage {
    /// `drawn` is whether pictures are made, at so many pixels to a point.
    pub fn new(settings: Settings, size: (f32, f32), drawn: Option<f32>, today: u64) -> Stage {
        let gfx = drawn.map(|s| Gfx::for_picture(((size.0 * s) as u32, (size.1 * s) as u32), s).unwrap());
        Stage::on(settings, Ui::new(gfx, drawn.unwrap_or(1.0), size).unwrap(), today)
    }

    pub fn on(settings: Settings, ui: Ui, today: u64) -> Stage {
        let asks: Rc<RefCell<Vec<Ask>>> = Rc::default();
        let ears = asks.clone();
        let page = Page::new(ui, settings, Windows::default(), false, move |ask| ears.borrow_mut().push(ask));
        Stage { page, pc: Rc::new(RefCell::new(Pc::new(today))), asks }
    }

    pub fn now(&self) -> f64 {
        self.pc.borrow().now
    }

    /// One picture, so much later.
    pub fn step(&mut self, ms: f64) {
        let mut told = vec![];
        {
            let mut pc = self.pc.borrow_mut();
            pc.now += ms;
            let now = pc.now;
            for ask in self.asks.borrow_mut().drain(..) {
                pc.answer(ask);
            }
            pc.due.sort_by(|a, b| a.0.total_cmp(&b.0));
            while pc.due.first().is_some_and(|d| d.0 <= now) {
                told.push(pc.due.remove(0).1);
            }
        }
        for told in told {
            let text = told.to_string();
            self.page.hear(serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}")));
        }
        let now = self.now();
        self.page.frame(now).unwrap();
    }

    pub fn run(&mut self, ms: f64) {
        let end = self.now() + ms;
        while self.now() < end {
            self.step((end - self.now()).min(40.0));
        }
    }

    /// Presses what has this written on it, in the middle.
    pub fn press(&mut self, words: &str) {
        let at = self.page.ui.find_text(words).unwrap_or_else(|| panic!("there is no {words:?}")).middle();
        self.press_at(at, 1);
    }

    pub fn press_at(&mut self, at: Point, clicks: u32) {
        self.page.pointer_down(at, Mods::default(), clicks);
        self.step(16.0);
        self.page.pointer_up(at);
        self.step(16.0);
    }

    /// Presses it with the other button.
    pub fn menu(&mut self, words: &str) {
        let at = self.page.ui.find_text(words).unwrap_or_else(|| panic!("there is no {words:?}")).middle();
        self.page.pointer_menu(at);
        self.step(16.0);
    }

    pub fn key(&mut self, key: Key) -> bool {
        let did = self.page.key(key, Mods::default());
        self.step(16.0);
        did
    }

    pub fn says(&self, words: &str) -> bool {
        self.page.ui.find_text(words).is_some()
    }

    /// Keeps the picture as a file.
    pub fn keep(&mut self, file: &std::path::Path) {
        self.page.ui.stale();
        self.step(0.0);
        keep(self.page.ui.gfx.as_ref().unwrap(), file);
    }
}

pub fn keep(g: &Gfx, file: &std::path::Path) {
    let (w, h, pixels) = g.pixels().unwrap();
    std::fs::write(file, png(w, h, &pixels)).unwrap();
}

/// The plainest PNG there is: nothing in it is made smaller.
fn png(w: u32, h: u32, pixels: &[u8]) -> Vec<u8> {
    let mut lines = vec![];
    for row in pixels.chunks_exact(w as usize * 4) {
        lines.push(0);
        lines.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
    }
    let mut packed = vec![0x78, 1];
    let mut blocks = lines.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        packed.push(blocks.peek().is_none() as u8);
        packed.extend((block.len() as u16).to_le_bytes());
        packed.extend((!(block.len() as u16)).to_le_bytes());
        packed.extend(block);
    }
    let (a, b) = lines.iter().fold((1u32, 0u32), |(a, b), x| ((a + *x as u32) % 65521, (b + a + *x as u32) % 65521));
    packed.extend((b << 16 | a).to_be_bytes());
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })).collect();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |kind: &[u8], data: &[u8]| {
        let body = [kind, data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        let sum = body.iter().fold(!0u32, |c, x| table[((c ^ *x as u32) & 255) as usize] ^ (c >> 8));
        out.extend(&body);
        out.extend((!sum).to_be_bytes());
    };
    part(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat());
    part(b"IDAT", &packed);
    part(b"IEND", &[]);
    out
}
