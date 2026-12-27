//! Shrinks files in place with the compression built into Windows ("CompactOS").
//!
//! The files keep their names, dates and contents, and every program still
//! opens them as before. A file that a program later writes to goes back to
//! its full size by itself.

use crate::guard;
use crate::scan::{Progress, long, on_disk, volume};
use crate::delete::within;
use rayon::prelude::*;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows_sys::Win32::Storage::Compression::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::*;

const FSCTL_SET_EXTERNAL_BACKING: u32 = 0x0009_030C;
const FSCTL_DELETE_EXTERNAL_BACKING: u32 = 0x0009_0314;
const ERROR_NOT_EXTERNALLY_BACKED: i32 = 342;
const ERROR_NOT_BENEFICIAL: i32 = 344;

/// WOF_EXTERNAL_INFO followed by FILE_PROVIDER_EXTERNAL_INFO_V1:
/// version 1, provider "file", version 1, algorithm XPRESS8K, no flags.
const XPRESS8K: [u32; 5] = [1, 2, 1, 2, 0];
const CHUNK: usize = 8192;

/// Files this small already fit in one block of the disk.
const TOO_SMALL: u64 = 4096;

/// Already compressed, or changed so often that shrinking them is wasted.
const POINTLESS: &[&str] = &[
    "7z", "aac", "avi", "avif", "br", "bz2", "cab", "docx", "flac", "gif", "gz", "heic", "jpeg",
    "jpg", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "msix", "ogg", "opus", "png", "pptx", "rar",
    "vhd", "vhdx", "vmdk", "webm", "webp", "wma", "wmv", "xlsx", "xz", "zip", "zst",
];

#[derive(serde::Serialize, serde::Deserialize, Default, Debug, Clone, PartialEq)]
pub struct Outcome {
    pub before: u64,
    pub after: u64,
    /// Files that are smaller (or, when undoing, back to full size).
    pub changed: u64,
    /// Files that would not have got smaller.
    pub skipped: u64,
    /// Files in use, or that need administrator rights.
    pub refused: u64,
    /// Files that were already shrunk, so undo has something to do.
    pub already: u64,
}

struct File {
    path: PathBuf,
    length: u64,
    disk: u64,
    pointless: bool,
}

/// Says no to places that Windows or many programs depend on.
/// Returns the real path, with any links in it followed.
pub fn allowed(folder: &str) -> Result<PathBuf, String> {
    let real = fs::canonicalize(folder).map_err(|_| "That folder can't be opened.".to_string())?;
    let text = real.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    let text = text.trim_end_matches('\\');
    if !real.is_dir() || text.as_bytes().get(1) != Some(&b':') {
        return Err("Choose a folder on a drive in this PC.".into());
    }
    let parts: Vec<&str> = text.split('\\').skip(1).collect();
    let at = |folder| guard::known(&folder).unwrap_or_default().to_lowercase();
    let (users, home) = (at(FOLDERID_UserProfiles), at(FOLDERID_Profile));
    let Some(top) = parts.first() else {
        return Err("Choose a folder, not a whole drive.".into());
    };
    let windows = crate::system::windows_folder().to_lowercase();
    if text == windows || text.starts_with(&format!("{windows}\\")) {
        return Err("Windows' own files are off limits. Changing them can stop the PC starting.".into());
    }
    if ["$recycle.bin", "system volume information", "boot", "efi", "recovery", "windows.old"]
        .contains(top)
        || top.starts_with("$windows")
        || parts.contains(&"windowsapps")
    {
        return Err("That folder belongs to Windows, so it is off limits.".into());
    }
    if (parts.len() == 1
        && ["users", "program files", "program files (x86)", "programdata"].contains(top))
        || [FOLDERID_Profile, FOLDERID_LocalAppData, FOLDERID_RoamingAppData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_ProgramData]
            .into_iter()
            .any(|folder| at(folder) == text)
        || (parts.last() == Some(&"appdata"))
        // Everything somebody else on this PC has.
        || (parts.len() == 2 && parts[0] == "users")
    {
        return Err("That is too much at once. Choose a folder inside it.".into());
    }
    let public = at(FOLDERID_Public);
    if within(text, &users) && !within(text, &home) && !within(text, &public) {
        return Err("This belongs to somebody else who uses this PC.".into());
    }
    Ok(real)
}

/// Whether the files in a folder may be shrunk.
pub fn check(folder: &str) -> Result<PathBuf, String> {
    let real = allowed(folder)?;
    let text = real.to_string_lossy();
    if volume(&text.trim_start_matches(r"\\?\")[..2]).1 != "NTFS" {
        return Err("This drive's format can't hold compressed files. It needs to be NTFS.".into());
    }
    Ok(real)
}

fn list(folders: &[PathBuf], p: &Progress) -> Vec<File> {
    let mut files = Vec::new();
    let mut waiting: Vec<PathBuf> =
        folders.iter().map(|f| long(f.to_string_lossy().trim_start_matches(r"\\?\"))).collect();
    while let Some(folder) = waiting.pop() {
        if p.stop.load(Relaxed) {
            break;
        }
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let attributes = meta.file_attributes();
            // Links lead elsewhere, and OneDrive looks after its own files.
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            let path = entry.path();
            if meta.is_dir() {
                waiting.push(path);
                continue;
            }
            const LEAVE: u32 = FILE_ATTRIBUTE_COMPRESSED
                | FILE_ATTRIBUTE_ENCRYPTED
                | FILE_ATTRIBUTE_SPARSE_FILE
                | FILE_ATTRIBUTE_SYSTEM;
            if attributes & LEAVE != 0 {
                continue;
            }
            let length = meta.file_size();
            let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
            let pointless = length <= TOO_SMALL
                || extension.is_some_and(|e| POINTLESS.contains(&e.as_str()));
            files.push(File { disk: length, path, length, pointless });
        }
    }
    // Windows has to open each file for this, so not one after another.
    files.par_iter_mut().filter(|_| !p.stop.load(Relaxed)).for_each(|f| f.disk = disk(&f.path, f.length));
    files
}

/// The size on disk of any file, however small.
fn disk(path: &Path, length: u64) -> u64 {
    on_disk(path, length, FILE_ATTRIBUTE_SPARSE_FILE)
}

/// Tries the compression on samples from across the folder, in memory.
pub fn estimate(folders: &[PathBuf], p: &Progress) -> Outcome {
    let files = list(folders, p);
    let before: u64 = files.iter().map(|f| f.disk).sum();
    let open: Vec<&File> =
        files.iter().filter(|f| !f.pointless && f.disk >= f.length).collect();
    let total: u64 = open.iter().map(|f| f.length).sum();

    // Points spread evenly over all the bytes, so large files count for more.
    const SAMPLES: u64 = 400;
    let mut points = Vec::new();
    let (mut start, mut next) = (0u64, 0u64);
    for file in &open {
        while next < SAMPLES && total * next / SAMPLES < start + file.length {
            points.push((file, total * next / SAMPLES - start));
            next += 1;
        }
        start += file.length;
    }
    let (read, packed) = points
        .par_iter()
        .filter(|_| !p.stop.load(Relaxed))
        .filter_map(|(file, at)| sample(&file.path, at / CHUNK as u64 * CHUNK as u64))
        .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let ratio = if read == 0 { 1.0 } else { packed as f64 / read as f64 };
    let saved = (total as f64 * (1.0 - ratio)) as u64;
    Outcome {
        before,
        after: before.saturating_sub(saved),
        changed: open.len() as u64,
        skipped: (files.len() - open.len()) as u64,
        refused: 0,
        already: files.iter().filter(|f| f.length > TOO_SMALL && f.disk < f.length).count() as u64,
    }
}

/// Bytes read and what they pack into.
fn sample(path: &Path, at: u64) -> Option<(u64, u64)> {
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut data = Vec::with_capacity(CHUNK);
    file.take(CHUNK as u64).read_to_end(&mut data).ok()?;
    if data.is_empty() {
        return None;
    }
    let mut out = vec![0u8; CHUNK * 2];
    let mut size = 0usize;
    unsafe {
        let mut handle = std::mem::zeroed();
        let raw = COMPRESS_ALGORITHM_XPRESS_HUFF | COMPRESS_RAW;
        if CreateCompressor(raw, std::ptr::null(), &mut handle) == 0 {
            return None;
        }
        let ok = Compress(
            handle,
            data.as_ptr() as _,
            data.len(),
            out.as_mut_ptr() as _,
            out.len(),
            &mut size,
        );
        CloseCompressor(handle);
        if ok == 0 {
            size = data.len();
        }
    }
    Some((data.len() as u64, size.min(data.len()) as u64))
}

pub fn shrink(folders: &[PathBuf], p: &Progress) -> Outcome {
    let files = list(folders, p);
    change(files, p, |f| !f.pointless && f.disk >= f.length, true)
}

/// Puts files back to full size. Fails first if they would not fit.
pub fn undo(folders: &[PathBuf], p: &Progress) -> Result<Outcome, String> {
    let files = list(folders, p);
    let extra: u64 = files.iter().map(|f| f.length.saturating_sub(f.disk)).sum();
    let letter = folders[0].to_string_lossy().trim_start_matches(r"\\?\")[..2].to_string();
    let free = crate::scan::drive(&letter).map_or(0, |d| d.free);
    // Windows itself needs some room left over.
    if extra + (1 << 30) > free {
        return Err("There isn't enough free space to put these files back to full size.".into());
    }
    Ok(change(files, p, |f| f.disk < f.length, false))
}

fn change(files: Vec<File>, p: &Progress, wanted: fn(&File) -> bool, shrink: bool) -> Outcome {
    let before = files.iter().map(|f| f.disk).sum();
    let (changed, skipped, refused) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let after = files
        .par_iter()
        .map(|file| {
            if p.stop.load(Relaxed) {
                return file.disk;
            }
            let mut now = file.disk;
            if wanted(file) {
                match convert(&file.path, shrink) {
                    Ok(true) => {
                        changed.fetch_add(1, Relaxed);
                        now = disk(&file.path, file.length);
                    }
                    Ok(false) => _ = skipped.fetch_add(1, Relaxed),
                    Err(_) => _ = refused.fetch_add(1, Relaxed),
                }
            } else {
                skipped.fetch_add(1, Relaxed);
            }
            p.files.fetch_add(1, Relaxed);
            p.bytes.fetch_add(file.disk, Relaxed);
            now
        })
        .sum();
    Outcome {
        before,
        after,
        changed: changed.into_inner(),
        skipped: skipped.into_inner(),
        refused: refused.into_inner(),
        already: 0,
    }
}

/// Ok(false) means there was nothing to gain. `path` starts with `\\?\` and has
/// no links in it.
pub fn convert(path: &Path, shrink: bool) -> std::io::Result<bool> {
    // Something may have been swapped for a link since it was listed.
    let access = FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES;
    let file = guard::open_shared(path, access, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
    let (code, input, length) = if shrink {
        (FSCTL_SET_EXTERNAL_BACKING, XPRESS8K.as_ptr() as *const _, size_of_val(&XPRESS8K) as u32)
    } else {
        (FSCTL_DELETE_EXTERNAL_BACKING, std::ptr::null(), 0)
    };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as _,
            code,
            input,
            length,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(ERROR_NOT_BENEFICIAL | ERROR_NOT_EXTERNALLY_BACKED) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn shrinks_and_puts_back_without_changing_a_byte() {
        let dir = std::env::temp_dir().join("stowaway-compress-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let text = "The quick brown fox jumps over the lazy dog.\n".repeat(60_000);
        // A simple generator, for bytes that can't be made smaller.
        let mut seed = 1u64;
        let noise: Vec<u8> = (0..500_000)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 56) as u8
            })
            .collect();
        fs::write(dir.join("words.txt"), &text).unwrap();
        fs::write(dir.join("sub/noise.bin"), &noise).unwrap();
        fs::write(dir.join("film.mp4"), &text).unwrap();
        let busy = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(dir.join("busy.dat"));
        busy.as_ref().unwrap().set_len(1 << 20).unwrap();

        let folders = [check(dir.to_str().unwrap()).unwrap()];
        let guess = estimate(&folders, &Progress::default());
        assert!(guess.after < guess.before, "{guess:?}");

        let small = shrink(&folders, &Progress::default());
        assert_eq!((small.changed, small.refused), (1, 1), "{small:?}");
        assert!(small.after < small.before - text.len() as u64 / 2, "{small:?}");
        assert_eq!(fs::read_to_string(dir.join("words.txt")).unwrap(), text);
        assert_eq!(fs::read(dir.join("sub/noise.bin")).unwrap(), noise);

        // The scanner sees the smaller size as well.
        let words = dir.join("words.txt");
        assert!(on_disk(&words, text.len() as u64, 0) < text.len() as u64);

        drop(busy);
        let back = undo(&folders, &Progress::default()).unwrap();
        assert_eq!(back.changed, 1, "{back:?}");
        assert!(back.after > small.after);
        assert_eq!(fs::read_to_string(&words).unwrap(), text);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stays_out_of_windows() {
        let home = std::env::var("USERPROFILE").unwrap();
        for place in [r"C:\", r"C:\Windows", r"C:\Windows\System32", r"C:\Users", r"C:\Program Files", &home, r"C:\Users\..\Windows", "nowhere"] {
            assert!(check(place).is_err(), "{place} was allowed");
        }
    }
}
