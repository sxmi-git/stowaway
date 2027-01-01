//! What is on the made-up PC.

use super::{Folder, Row, dir, file, many, small};

/// The drives, by their letters and as the page writes them.
pub const BASE: &str = "C:";
pub const LABEL: &str = "Windows";
pub const DRIVE: &str = "Windows (C:)";
pub const OTHER: &str = "D:";
pub const OTHER_DRIVE: &str = "Archive (D:)";
pub const HOME: &str = r"C:\Users\sam";

/// The item that opens to show several things, and where those are.
pub const GAMES: &str = "Xbox games";
pub const GAMES_AT: &str = r"C:\XboxGames";
pub const GAME: [&str; 5] = ["Forza Horizon 5", "Halo Infinite", "Sea of Thieves", "Grounded", "Minecraft for Windows"];
/// One that is safe, one that isn't, and where the films are.
pub const SAFE: &str = "NVIDIA shader cache";
pub const SYSTEM: &str = "Windows";
pub const FILMS: &str = "Videos";
/// A folder at the top of the drive.
pub const TOP: &str = "XboxGames";

/// What can't be deleted: everything in the first, and the others as a whole.
pub const OFF: [&str; 6] = [r"C:\Windows", r"C:\pagefile.sys", r"C:\hiberfil.sys", r"C:\Users", HOME, r"C:\Program Files (x86)"];

pub const TYPES: [(&str, f64, u64); 11] = [
    ("pak", 195.0, 1012), ("zip", 137.3, 230), ("mp4", 61.1, 96), ("bin", 59.7, 8062), ("sys", 27.2, 940), ("dll", 21.9, 30211),
    ("wav", 17.7, 58), ("cab", 14.6, 1630), ("bank", 14.5, 9), ("exe", 10.6, 2212), ("", 3.0, 40122),
];

/// What was so large the last time, and is now.
pub const CHANGES: [(&str, f64, f64); 6] = [
    (r"Program Files (x86)\Steam\steamapps\common\Baldurs Gate 3", 118.0, 146.0), (r"Users\sam\Videos", 43.7, 61.2),
    (r"Users\sam\AppData\Local\Temp", 1.1, 8.2), ("Windows.old", 21.4, 0.0), (r"Users\sam\Capture", 0.0, 17.8), (r"Users\sam\Downloads", 12.9, 9.6),
];

#[rustfmt::skip]
pub const ITEMS: &[Row] = &[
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

#[rustfmt::skip]
pub fn everything() -> Folder {
    let one = |name, gb| vec![file(name, gb)];
    dir("", [
        dir("Program Files (x86)", [dir("Steam", [dir("steamapps", [dir("common", [dir("Baldurs Gate 3", [
            dir("Data", [many(24, "Textures", "pak", 145.0)]), dir("bin", [one("bg3.exe", 0.5), one("engine.dll", 0.3)]),
        ])])])])]),
        dir("Program Files", [many(6, "library", "dll", 5.4), small(2.2, &[("dll", 0.5), ("png", 0.2)])]),
        dir("XboxGames", [
            dir("Forza Horizon 5", [dir("Content", [dir("media", [many(16, "Tracks", "zip", 96.0)]), dir("audio", [many(9, "Radio", "bank", 14.5)]), one("ForzaHorizon5.exe", 0.4)])]),
            dir("Halo Infinite", [dir("Content", [dir("deploy", [many(18, "module", "bin", 46.0)]), one("HaloInfinite.exe", 0.2)])]),
            dir("Sea of Thieves", [dir("Content", [many(12, "Athena", "pak", 38.4)])]),
            dir("Grounded", [dir("Content", [many(7, "Maine", "pak", 11.6)])]),
            dir("Minecraft for Windows", [dir("Content", [many(6, "data", "bin", 1.7)])]),
        ]),
        dir("Users", [dir("sam", [
            dir("Videos", [many(14, "Recording", "mp4", 61.16)]),
            dir("Apple", [dir("MobileSync", [dir("Backup", [many(8, "Backup", "zip", 31.32), small(7.0, &[("jpg", 0.8), ("mp4", 0.1)])])])]),
            dir("Capture", [many(6, "Take", "wav", 17.76)]),
            dir("Downloads", [many(8, "setup", "exe", 9.56)]),
            dir("Old laptop", [dir("Desktop", [many(12, "Scan", "pdf", 1.9), small(1.3, &[("pdf", 0.6), ("jpg", 0.3)])]), dir("Documents", [many(12, "Notes", "docx", 1.8), small(1.48, &[("docx", 0.7), ("jpg", 0.2)])])]),
            dir("Pictures", [many(9, "Panorama", "tif", 5.6)]),
            dir("AppData", [
                dir("Local", [dir("NVIDIA", [dir("DXCache", [many(12, "shaders", "bin", 11.2)])]), dir("Temp", [many(7, "part", "tmp", 5.6), small(2.5, &[("log", 0.6), ("zip", 0.2)])])]),
                dir("Roaming", [dir("discord", [dir("Cache", [many(3, "data", "bin", 0.8)])])]),
            ]),
        ])]),
        dir("Windows", [
            dir("System32", [many(9, "driver", "dll", 7.6), small(6.4, &[("dll", 0.62), ("mui", 0.12), ("png", 0.06)])]), dir("WinSxS", [many(5, "part", "cab", 3.6), small(6.2, &[("dll", 0.55), ("cab", 0.2), ("xml", 0.1)])]),
            dir("Installer", [many(6, "setup", "msi", 7.3)]), dir("SoftwareDistribution", [dir("Download", [many(4, "update", "cab", 4.8)])]),
        ]),
        dir("$Recycle.Bin", [many(3, "old", "zip", 3.0)]),
        one("pagefile.sys", 14.0), one("hiberfil.sys", 12.7),
    ])
    .remove(0)
}
