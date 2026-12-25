//! Walks a drive or folder and adds up what each part really takes up. Read only.

use crate::index::{Index, New, seconds};
use rayon::prelude::*;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::Storage::FileSystem::*;

/// Files smaller than this are added to their folder and not kept by name.
pub const KEEP_FILE: u64 = 1 << 20;

/// Nothing real is nested this deep. The limit stops a folder made to be
/// endless from using up the stack.
pub const DEEPEST: usize = 400;

/// OneDrive and similar: the file is listed here but its contents are online.
pub const ONLINE_ONLY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

#[derive(Default, Debug)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub is_file: bool,
    pub kids: Vec<Node>,
}

#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub files: AtomicU64,
    /// Folders Windows would not let us open.
    pub denied: AtomicU64,
    pub stop: AtomicBool,
    /// Size and number of files for each file type.
    pub types: Mutex<HashMap<String, (u64, u64)>>,
    /// Every name that was seen, for searching.
    pub index: Mutex<Index>,
}

/// The \\?\ prefix lets Windows accept paths longer than 260 characters.
pub fn long(path: &str) -> PathBuf {
    let path = path.trim_end_matches('\\');
    PathBuf::from(if path.ends_with(':') {
        format!(r"\\?\{path}\")
    } else {
        format!(r"\\?\{path}")
    })
}

/// `root` is a drive such as `C:` or the full path of a folder.
pub fn scan(root: &str, progress: &Progress) -> Node {
    *progress.index.lock().unwrap() = Index::new(root);
    let node = walk(&long(root), String::new(), 0, false, 0, progress);
    progress.index.lock().unwrap().add_up(1);
    node
}

/// Adds what is in a folder to an index that already has the folder itself.
pub fn walk_into(path: &Path, number: u32, p: &Progress) {
    walk(path, String::new(), number, false, 0, p);
}

/// `number` is the folder in the index.
fn walk(path: &Path, name: String, number: u32, shared_store: bool, depth: usize, p: &Progress) -> Node {
    let mut node = Node { name, ..Default::default() };
    if p.stop.load(Relaxed) {
        return node;
    }
    let entries = match fs::read_dir(path) {
        Ok(entries) if depth < DEEPEST => entries,
        _ => {
            p.denied.fetch_add(1, Relaxed);
            return node;
        }
    };

    let mut folders: Vec<(OsString, u32)> = Vec::new();
    let mut files: Vec<(OsString, u64, u32)> = Vec::new();
    let mut types: HashMap<String, (u64, u64)> = HashMap::new();
    for entry in entries.flatten() {
        // On Windows this comes with the listing, so it costs nothing extra.
        let Ok(meta) = entry.metadata() else { continue };
        // Links and junctions point at something counted elsewhere.
        if meta.file_type().is_symlink() {
            continue;
        }
        let attributes = meta.file_attributes();
        if meta.is_dir() {
            // Listing an online-only folder would make OneDrive download it.
            if attributes & FILE_ATTRIBUTE_RECALL_ON_OPEN == 0 {
                folders.push((entry.file_name(), seconds(meta.last_write_time())));
            }
            continue;
        }
        let path = entry.path();
        let size = if shared_store && has_other_names(&path) {
            // Most of WinSxS is the same files as System32 under a second name.
            0
        } else {
            on_disk(&path, meta.file_size(), attributes)
        };
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        let total = types.entry(extension.unwrap_or_default()).or_default();
        total.0 += size;
        total.1 += 1;
        node.size += size;
        node.files += 1;
        files.push((entry.file_name(), size, seconds(meta.last_write_time())));
        if size >= KEEP_FILE {
            let name = entry.file_name().to_string_lossy().into_owned();
            node.kids.push(Node { name, size, files: 1, is_file: true, kids: vec![] });
        }
    }
    p.bytes.fetch_add(node.size, Relaxed);
    p.files.fetch_add(node.files, Relaxed);
    if !types.is_empty() {
        let mut all = p.types.lock().unwrap();
        for (extension, (size, files)) in types {
            let total = all.entry(extension).or_default();
            total.0 += size;
            total.1 += files;
        }
    }

    let names: Vec<_> = folders.iter().map(|f| &f.0).chain(files.iter().map(|f| &f.0)).map(|n| n.to_string_lossy()).collect();
    let news: Vec<New> = names
        .iter()
        .zip(folders.iter().map(|f| (0, f.1, true)).chain(files.iter().map(|f| (f.1, f.2, false))))
        .map(|(name, (size, time, folder))| New { name, size, time, folder })
        .collect();
    let first = p.index.lock().unwrap().add(number, &news);
    drop(news);
    drop(names);
    drop(files);

    let folders: Vec<Node> = folders
        .into_par_iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let shared = shared_store || name.eq_ignore_ascii_case("WinSxS");
            walk(&path.join(&name), name.to_string_lossy().into_owned(), first + i as u32, shared, depth + 1, p)
        })
        .collect();
    for folder in folders {
        node.size += folder.size;
        node.files += folder.files;
        node.kids.push(folder);
    }
    node.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
    node
}

/// What a file takes up, which is less than its length when it is compressed.
pub fn on_disk(path: &Path, size: u64, attributes: u32) -> u64 {
    if attributes & ONLINE_ONLY != 0 {
        return 0;
    }
    // Files shrunk in place carry no mark, so the larger ones are looked up.
    let marked = attributes & (FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE) != 0;
    if marked || size >= KEEP_FILE {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut high = 0u32;
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
        let found = ((high as u64) << 32) | low as u64;
        if low != u32::MAX && (marked || found < size) {
            return found;
        }
    }
    size
}

fn has_other_names(path: &Path) -> bool {
    // Access 0 asks for the file's details only, not its contents.
    let Ok(file) = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return false;
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    ok != 0 && info.nNumberOfLinks > 1
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct Drive {
    pub letter: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| drive(&format!("{}:", (b'A' + i) as char)))
        .collect()
}

pub fn drive(letter: &str) -> Option<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let root = wide(&format!("{letter}\\"));
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, REMOVABLE | FIXED) {
        return None;
    }
    let (mut total, mut free) = (0u64, 0u64);
    let ok = unsafe {
        GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free)
    };
    if ok == 0 || total == 0 {
        return None;
    }
    Some(Drive { letter: letter.to_string(), label: volume(letter).0, total, free })
}

/// The name of a drive and its file system, such as NTFS.
pub fn volume(letter: &str) -> (String, String) {
    let root = wide(&format!("{letter}\\"));
    let (mut label, mut system) = ([0u16; 261], [0u16; 261]);
    unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    let text = |b: &[u16]| {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
    };
    (text(&label), text(&system))
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_a_real_folder() {
        let dir = std::env::temp_dir().join("stowaway-scan-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("inner")).unwrap();
        fs::write(dir.join("a.BIN"), vec![1u8; 3000]).unwrap();
        fs::write(dir.join("inner/b.bin"), vec![1u8; 2 << 20]).unwrap();
        // A link back to the top must not be followed round and round.
        let _ = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(dir.join("loop"))
            .arg(&dir)
            .output();

        let p = Progress::default();
        let node = scan(dir.to_str().unwrap(), &p);
        assert_eq!(node.size, 3000 + (2 << 20));
        assert_eq!(node.files, 2);
        assert_eq!(p.types.lock().unwrap()["bin"].1, 2);
        assert_eq!(node.kids.len(), 1);
        fs::remove_dir(dir.join("loop")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn drives_keep_their_slash() {
        assert_eq!(long("C:"), PathBuf::from(r"\\?\C:\"));
        assert_eq!(long(r"C:\"), PathBuf::from(r"\\?\C:\"));
        assert_eq!(long(r"C:\a\"), PathBuf::from(r"\\?\C:\a"));
    }
}
