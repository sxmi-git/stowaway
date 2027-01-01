//! What is on the made-up Mac. Everything here has the same name and use as on
//! the made-up PC in `pc.rs`.

use super::{Folder, Row, dir, file, many, small};

pub const BASE: &str = "";
pub const LABEL: &str = "Macintosh HD";
pub const DRIVE: &str = "Macintosh HD";
pub const OTHER: &str = "/Volumes/Archive";
pub const OTHER_DRIVE: &str = "Archive";
pub const HOME: &str = "/Users/sam";

pub const GAMES: &str = "Epic games";
pub const GAMES_AT: &str = "/Users/Shared/Epic Games";
pub const GAME: [&str; 5] = ["Borderlands 3", "Civilization VI", "Total War Warhammer", "Disco Elysium", "Hades"];
pub const SAFE: &str = "App caches";
pub const SYSTEM: &str = "macOS";
pub const FILMS: &str = "Movies";
pub const TOP: &str = "Users";

pub const OFF: [&str; 6] = ["/System", "/Library", "/Applications", "/Users", HOME, "/opt/homebrew"];

pub const TYPES: [(&str, f64, u64); 11] = [
    ("pak", 195.0, 1012), ("bin", 137.3, 8230), ("mp4", 61.1, 96), ("zip", 59.7, 262), ("dylib", 27.2, 940), ("framework", 21.9, 30211),
    ("wav", 17.7, 58), ("raw", 14.6, 1), ("bank", 14.5, 9), ("dmg", 10.6, 12), ("", 3.0, 40122),
];

pub const CHANGES: [(&str, f64, f64); 6] = [
    ("Users/sam/Library/Application Support/Steam/steamapps/common/Baldurs Gate 3", 118.0, 146.0), ("Users/sam/Movies", 43.7, 61.2),
    ("Users/sam/Library/Developer/Xcode/DerivedData", 1.1, 8.2), ("Applications/Install macOS Tahoe.app", 17.4, 0.0),
    ("Users/sam/Capture", 0.0, 17.8), ("Users/sam/Downloads", 12.9, 9.6),
];

#[rustfmt::skip]
pub const ITEMS: &[Row] = &[
    ("Baldur's Gate 3", "yours", 146.0, "game", "", "/Users/sam/Library/Application Support/Steam/steamapps/common/Baldurs Gate 3",
     "A game installed through Steam.",
     "You download it again to play. Many games keep saves online or in Documents, but some keep them in this folder.", "In Steam, right-click the game, then Manage > Uninstall."),
    ("Epic games", "yours", 212.0, "game", "", "/Users/Shared/Epic Games/Borderlands 3",
     "Games and tools installed through the Epic Games Launcher.",
     "You download them again to use them. Check that your saves are online first.", "In the Epic Games Launcher's library, open the menu on the game, then Uninstall."),
    ("Movies", "yours", 61.2, "film", "", "/Users/sam/Movies",
     "Your videos, and the projects of iMovie and Final Cut Pro.",
     "This may be the only copy.", "In Final Cut Pro, File > Delete Generated Library Files makes a library much smaller and keeps your work."),
    ("iPhone and iPad backups", "yours", 38.4, "phone", "", "/Users/sam/Library/Application Support/MobileSync/Backup",
     "Full backups of an iPhone or iPad made on this Mac.",
     "You can't restore a device from them. This may be the only copy of older photos and messages.", ""),
    ("macOS", "keep", 24.1, "system", "", "/System",
     "macOS itself. Parts with their own explanation, such as things it downloads, are listed separately.",
     "The Mac stops working.", ""),
    ("Capture", "unknown", 17.8, "folder", "", "/Users/sam/Capture",
     "",
     "", ""),
    ("Docker", "yours", 14.0, "code", "", "/Users/sam/Library/Containers/com.docker.docker",
     "Your Docker images, containers and volumes, all in one disk file.",
     "All of them are lost, including any databases kept in volumes.", "In Terminal, \"docker system prune\" removes only what isn't in use."),
    ("Xcode", "yours", 12.7, "code", "", "/Applications/Xcode.app",
     "Apple's app for making apps.",
     "You download it again to use it, which takes a while.", ""),
    ("App caches", "safe", 11.3, "temp", "", "/Users/sam/Library/Caches",
     "Things your apps have downloaded or worked out before, kept so that they start faster.",
     "Apps make them again as they need them, and may be slower for a while.", ""),
    ("Downloads", "yours", 9.6, "down", "", "/Users/sam/Downloads",
     "Everything you have downloaded from the web.",
     "Whatever you delete is gone unless you can download it again.", "Sort the folder by size and start with old .dmg, .pkg and ZIP files."),
    ("Xcode's build files", "safe", 8.2, "code", "", "/Users/sam/Library/Developer/Xcode/DerivedData",
     "Parts of your apps that were built before, and lists that make Xcode quick.",
     "Xcode makes them again. The next build takes longer.", ""),
    ("Files all apps share", "keep", 7.4, "app", "", "/Library",
     "Settings, helpers and other parts that apps have installed for everybody who uses this Mac.",
     "Some apps stop working.", ""),
    ("Old laptop", "unknown", 6.6, "folder", "", "/Users/sam/Old laptop",
     "",
     "", ""),
    ("Xcode's files for devices", "safe", 4.9, "phone", "", "/Users/sam/Library/Developer/Xcode/iOS DeviceSupport",
     "Files copied from each iPhone or Watch you have connected, one set for every version it had.",
     "Xcode copies them again when you next connect a device, which takes a few minutes.", ""),
    ("Trash", "yours", 3.1, "bin", "recycle-bin", "/Users/sam/.Trash",
     "Files you have deleted but can still get back.",
     "They are gone for good.", ""),
    ("Discord's saved pictures", "safe", 0.9, "chat", "", "/Users/sam/Library/Application Support/discord/Cache",
     "Pictures and videos you have scrolled past in Discord.",
     "Discord loads them again when you see them.", ""),
];

#[rustfmt::skip]
pub fn everything() -> Folder {
    let one = |name, gb| vec![file(name, gb)];
    dir("", [
        dir("Users", [
            dir("sam", [
                dir("Movies", [many(14, "Recording", "mp4", 61.16)]),
                dir("Capture", [many(6, "Take", "wav", 17.76)]),
                dir("Downloads", [many(8, "setup", "dmg", 9.56)]),
                dir("Old laptop", [dir("Desktop", [many(12, "Scan", "pdf", 1.9), small(1.3, &[("pdf", 0.6), ("jpg", 0.3)])]), dir("Documents", [many(12, "Notes", "docx", 1.8), small(1.48, &[("docx", 0.7), ("jpg", 0.2)])])]),
                dir("Pictures", [many(9, "Panorama", "tif", 5.6)]),
                dir("Library", [
                    dir("Application Support", [
                        dir("Steam", [dir("steamapps", [dir("common", [dir("Baldurs Gate 3", [
                            dir("Data", [many(24, "Textures", "pak", 145.0)]), dir("bin", [one("bg3", 0.5), one("engine.dylib", 0.3)]),
                        ])])])]),
                        dir("MobileSync", [dir("Backup", [many(8, "Backup", "bin", 31.32), small(7.0, &[("jpg", 0.8), ("mp4", 0.1)])])]),
                        dir("discord", [dir("Cache", [many(3, "data", "bin", 0.8)])]),
                    ]),
                    dir("Containers", [dir("com.docker.docker", [dir("Data", [one("Docker.raw", 13.9)])])]),
                    dir("Caches", [many(7, "Pages", "bin", 6.6), small(4.6, &[("jpg", 0.4), ("bin", 0.3)])]),
                    dir("Developer", [dir("Xcode", [
                        dir("DerivedData", [many(6, "Index", "db", 5.6), small(2.5, &[("o", 0.7), ("swiftmodule", 0.2)])]),
                        dir("iOS DeviceSupport", [many(3, "Symbols", "cache", 4.8)]),
                    ])]),
                ]),
                dir(".Trash", [many(3, "old", "zip", 3.0)]),
            ]),
            dir("Shared", [dir("Epic Games", [
                dir("Borderlands 3", [dir("Content", [dir("Paks", [many(16, "pakchunk", "bin", 96.0)]), dir("Audio", [many(9, "Radio", "bank", 14.5)]), one("Borderlands3", 0.4)])]),
                dir("Civilization VI", [dir("Assets", [dir("Base", [many(18, "module", "bin", 46.0)]), one("Civ6", 0.2)])]),
                dir("Total War Warhammer", [dir("data", [many(12, "units", "pak", 38.4)])]),
                dir("Disco Elysium", [dir("Contents", [many(7, "sharedassets", "pak", 11.6)])]),
                dir("Hades", [dir("Content", [many(6, "Packages", "bin", 1.7)])]),
            ])]),
        ]),
        dir("Applications", [
            dir("Xcode.app", [dir("Contents", [dir("Developer", [many(6, "Platform", "dylib", 7.9), small(4.6, &[("dylib", 0.5), ("tbd", 0.2)])])])]),
            dir("Logic Pro.app", [many(3, "Sounds", "bin", 1.2)]), dir("Blender.app", [many(3, "library", "dylib", 0.9)]),
            dir("Slack.app", [many(2, "library", "dylib", 0.4)]), small(1.2, &[("dylib", 0.5), ("png", 0.2)]),
        ]),
        dir("System", [dir("Library", [
            dir("Frameworks", [many(9, "Framework", "dylib", 5.6), small(4.4, &[("dylib", 0.62), ("strings", 0.12), ("png", 0.06)])]),
            dir("PrivateFrameworks", [many(5, "Framework", "dylib", 3.6), small(4.2, &[("dylib", 0.55), ("car", 0.2), ("plist", 0.1)])]),
            dir("Fonts", [many(6, "Font", "ttc", 1.3)]), dir("Speech", [many(4, "Voice", "bin", 4.8)]),
        ])]),
        dir("Library", [dir("Audio", [many(6, "Loops", "caf", 3.6)]), dir("Developer", [many(4, "Tools", "pkg", 3.6)])]),
        dir("opt", [dir("homebrew", [many(5, "library", "dylib", 1.6), small(1.2, &[("dylib", 0.4), ("h", 0.2)])])]),
    ])
    .remove(0)
}
