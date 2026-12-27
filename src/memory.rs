//! Remembers what was on a drive, so that scanning it again only has to look
//! at what changed since.
//!
//! NTFS keeps a log of changes. Anyone may read it, but without the names
//! someone else could have wanted to keep to themselves: it says which file or
//! folder changed and which folder that is in, by number. Those folders are
//! listed again and everything else is as it was. Read only, except for the
//! one file per drive in Stowaway's own folder.

use crate::index::{Ids, Index};
use crate::scan::{self, Progress, wide};
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

const MARK: u64 = u64::from_le_bytes(*b"Stowaway");
/// Goes up when the file is laid out differently.
const LAYOUT: u32 = 1;
/// Everything is read from the start again after this long. Another system
/// may have written to the drive, and that isn't in the log.
const OLDEST: u64 = 7 * 86400;
/// When this much was logged since, what is remembered is written anew.
const WORTH_WRITING: u64 = 4 << 20;
/// The sizes of all files and what Windows says is in use differ, but by the
/// same amount from one scan to the next. If not, something was missed.
const DRIFT: u64 = 2 << 30;

/// Ten times what a drive with a million files needs.
const LARGEST: u64 = 2 << 30;

/// The folder that is the drive itself always has this number.
const ROOT: u64 = 5 << 48 | 5;

/// The log of changes of one drive.
struct Log {
    root: File,
    id: u64,
    first: u64,
    next: u64,
}

impl Log {
    fn open(letter: &str) -> Option<Log> {
        const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
        let root = fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY | SYNCHRONIZE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(scan::long(letter))
            .ok()?;
        let mut about = [0u64; 10];
        let got = control(&root, FSCTL_QUERY_USN_JOURNAL, &[], &mut about)?;
        let [id, first, next, ..] = about;
        (got >= 24).then_some(Log { root, id, first, next })
    }

    /// Everything that changed from this place in the log on. `open` are the
    /// files somebody had open then, and after this those still open: a file
    /// that keeps growing is only logged once until it is closed.
    fn since(&self, from: u64, open: &mut Ids) -> Option<Ids> {
        const FSCTL_READ_UNPRIVILEGED_USN_JOURNAL: u32 = 0x0009_03AB;
        const CLOSED: u32 = 0x8000_0000;
        let mut changed = Ids::default();
        let mut buffer = vec![0u64; 128 << 10];
        let mut from = from;
        while from < self.next {
            // Where from, all reasons, no waiting, and which log.
            let ask = [from, u32::MAX as u64, 0, 0, self.id];
            let got = control(&self.root, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, &ask, &mut buffer)?;
            // Numbers seen as the bytes they are made of, which always works.
            let (_, bytes, _) = unsafe { buffer.align_to::<u8>() };
            for r in records(bytes.get(8..got)?) {
                changed.insert(r.file);
                changed.insert(r.folder);
                if r.reason & CLOSED != 0 {
                    open.remove(&r.file);
                } else {
                    open.insert(r.file);
                }
            }
            if buffer[0] <= from {
                break;
            }
            from = buffer[0];
        }
        Some(changed)
    }
}

fn control(on: &File, code: u32, ask: &[u64], answer: &mut [u64]) -> Option<usize> {
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            on.as_raw_handle() as _,
            code,
            ask.as_ptr() as _,
            size_of_val(ask) as u32,
            answer.as_mut_ptr() as _,
            size_of_val(answer) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(got as usize)
}

struct Record {
    file: u64,
    folder: u64,
    reason: u32,
}

/// Reads USN_RECORD_V2, one after another.
fn records(mut bytes: &[u8]) -> impl Iterator<Item = Record> {
    std::iter::from_fn(move || {
        let number = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
        let length = number(0)? as u32 as usize;
        let record = Record { file: number(8)?, folder: number(16)?, reason: number(40)? as u32 };
        if length < 48 {
            return None;
        }
        bytes = bytes.get(length..).unwrap_or_default();
        Some(record)
    })
}

/// What is remembered of one drive.
pub struct Memory {
    file: PathBuf,
    log: Log,
    volume: u32,
    letter: String,
    /// What was recalled goes up to here in the log.
    from: Option<u64>,
    open: Ids,
}

/// One writes at a time. The number goes up when everything is forgotten, so
/// that nothing from before then is written afterwards.
static WRITING: Mutex<u64> = Mutex::new(0);

impl Memory {
    /// `None` if this drive has no log. `folder` is Stowaway's own.
    pub fn of(folder: &Path, letter: &str) -> Option<Memory> {
        const FIXED: u32 = 3;
        let (_, system, volume) = scan::volume(letter);
        let kind = unsafe { GetDriveTypeW(wide(&format!("{letter}\\")).as_ptr()) };
        if system != "NTFS" || kind != FIXED {
            return None;
        }
        let file = folder.join(format!("{}.drive", letter.get(..1)?));
        let log = Log::open(letter)?;
        Some(Memory { file, log, volume, letter: letter.to_string(), from: None, open: Ids::default() })
    }

    /// Fills `p.index` with what was there, brought up to date. `None` if
    /// everything has to be read from the start.
    pub fn recall(&mut self, p: &Progress) -> Option<()> {
        let bytes = crate::guard::read(&self.file, LARGEST).ok()?;
        let (kept, rest) = Kept::read(&bytes)?;
        let age = crate::query::now().checked_sub(kept.time as u64)?;
        let same = kept.volume == self.volume && kept.log == self.log.id;
        let reaches = (self.log.first..=self.log.next).contains(&kept.next);
        if !same || !reaches || age > OLDEST {
            return None;
        }
        let (mut index, open) = Index::unpack(&self.letter, rest)?;
        drop(bytes);
        self.open = open;
        let mut changed = self.open.clone();
        changed.extend(self.log.since(kept.next, &mut self.open)?);
        p.denied.store(kept.denied, Relaxed);
        index.renew(ROOT, &changed, p)?;
        index.settle(1, &p.stop);
        if self.apart(&index).abs_diff(kept.apart) > DRIFT || p.stop.load(Relaxed) {
            return None;
        }
        p.bytes.store(index.size(0), Relaxed);
        p.files.store(index.files() as u64, Relaxed);
        *p.index.lock().unwrap() = index;
        self.from = Some(kept.next);
        Some(())
    }

    /// How much more is in use than all files take up.
    fn apart(&self, index: &Index) -> i64 {
        let used = scan::drive(&self.letter).map_or(0, |d| d.total - d.free);
        used as i64 - index.size(0) as i64
    }

    /// Writes down what was read, unless most of it is there already.
    pub fn keep(mut self, index: &Index, p: &Progress) {
        if self.from.is_some_and(|from| self.log.next - from < WORTH_WRITING) {
            return;
        }
        if self.from.is_none() {
            self.open.clear();
            let Some(_) = self.log.since(self.log.first, &mut self.open) else { return };
        }
        let kept = Kept {
            volume: self.volume,
            log: self.log.id,
            next: self.log.next,
            time: crate::query::now() as u32,
            denied: p.denied.load(Relaxed),
            apart: self.apart(index),
        };
        let mut bytes = kept.write();
        index.pack(&self.open, &mut bytes);
        let sum = sum(&bytes);
        bytes.extend(sum.to_le_bytes());
        let forgotten = *WRITING.lock().unwrap();
        // Nobody has to wait for the disk.
        std::thread::spawn(move || {
            let now = WRITING.lock().unwrap();
            if *now == forgotten {
                let _ = write(&self.file, &bytes);
            }
        });
    }
}

/// All or nothing: a file that is half written never gets the real name.
fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension("new");
    let written = File::create(&new).and_then(|mut f| f.write_all(bytes)).and_then(|()| {
        // To about a quarter. If Windows can't, it just stays as large as it is.
        if let Ok(new) = fs::canonicalize(&new) {
            let _ = crate::compress::convert(&new, true);
        }
        fs::rename(&new, file)
    });
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// How much room the files take.
pub fn room(folder: &Path) -> u64 {
    files(folder).filter_map(|f| scan::shrunk_size(&f.path())).sum()
}

/// Forgets every drive.
pub fn forget(folder: &Path) {
    let mut forgotten = WRITING.lock().unwrap();
    *forgotten += 1;
    for file in files(folder) {
        let _ = fs::remove_file(file.path());
    }
}

/// Only those this program makes, whatever else is there.
fn files(folder: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(folder).into_iter().flatten().flatten().filter(|f| {
        let name = f.file_name().to_string_lossy().to_lowercase();
        matches!(name.as_bytes(), [b'a'..=b'z', b'.', rest @ ..] if rest == b"drive" || rest == b"new")
    })
}

/// The start of the file.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Kept {
    volume: u32,
    log: u64,
    next: u64,
    time: u32,
    denied: u64,
    apart: i64,
}

impl Kept {
    const WORDS: usize = 8;

    fn write(&self) -> Vec<u8> {
        let words: [u64; Self::WORDS] = [
            MARK,
            LAYOUT as u64,
            self.volume as u64,
            self.log,
            self.next,
            self.time as u64,
            self.denied,
            self.apart as u64,
        ];
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// `None` if this isn't such a file, or not one that is whole.
    fn read(bytes: &[u8]) -> Option<(Kept, &[u8])> {
        let (bytes, last) = bytes.split_last_chunk::<8>()?;
        let (head, rest) = bytes.split_at_checked(Self::WORDS * 8)?;
        let mut words = head.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w));
        let mut next = || words.next().unwrap_or_default();
        if next() != MARK || next() != LAYOUT as u64 || sum(bytes) != u64::from_le_bytes(*last) {
            return None;
        }
        let kept = Kept {
            volume: next() as u32,
            log: next(),
            next: next(),
            time: next() as u32,
            denied: next(),
            apart: next() as i64,
        };
        Some((kept, rest))
    }
}

/// Tells whether a file is as it was written. Not a protection against
/// anyone, only against accidents.
fn sum(bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.as_chunks::<8>();
    let mix = |h: u64, w: u64| (h ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    let h = words.iter().fold(bytes.len() as u64, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| mix(h, *b as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything in an index that is still there.
    fn all(index: &Index) -> Vec<(String, u64, bool, bool)> {
        let mut all: Vec<_> = (0..index.len())
            .filter(|i| !index.gone(*i))
            .map(|i| (index.path(i), index.size(i), index.folder(i), index.counts(i)))
            .collect();
        all.sort();
        all
    }

    fn number(file: &File) -> u64 {
        let mut about = unsafe { std::mem::zeroed() };
        assert!(unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut about) } != 0);
        (about.nFileIndexHigh as u64) << 32 | about.nFileIndexLow as u64
    }

    fn read(base: &str) -> Index {
        let p = Progress::default();
        scan::scan(base, &p);
        p.index.into_inner().unwrap()
    }

    #[test]
    fn what_changed_is_found_through_the_log() {
        use std::os::windows::fs::MetadataExt;
        let dir = std::env::temp_dir().join("stowaway-log-test");
        let _ = fs::remove_dir_all(&dir);
        for folder in ["stays/deep/deeper", "moves/in", "goes/in", "Renamed", "twice"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for (file, size) in [("stays/deep/a.txt", 10), ("moves/in/b.txt", 20), ("goes/in/c.txt", 30), ("Renamed/É.txt", 40), ("twice/one.bin", 50), ("top.txt", 60)] {
            fs::write(dir.join(file), vec![1; size]).unwrap();
        }
        fs::hard_link(dir.join("twice/one.bin"), dir.join("stays/other name.bin")).unwrap();
        // Kept open, so the log says nothing more about it later on.
        let mut grows = File::create(dir.join("stays/deep/deeper/grows.log")).unwrap();
        grows.write_all(&[1; 5]).unwrap();
        let base = dir.to_str().unwrap().replace('/', "\\");
        let letter = base[..2].to_string();
        if scan::volume(&letter).1 != "NTFS" {
            return;
        }

        let log = Log::open(&letter).unwrap();
        let mut open = Ids::default();
        log.since(log.first, &mut open).unwrap();
        let growing = number(&grows);
        assert!(open.contains(&growing));
        let before = read(&base);
        // What is in the open file only shows once it is closed.
        assert_eq!(before.size(0), 210);
        let mut bytes = vec![];
        before.pack(&open, &mut bytes);

        let at = |p: &str| dir.join(p);
        fs::write(at("stays/deep/a.txt"), [1; 11]).unwrap();
        fs::rename(at("moves"), at("stays/moved")).unwrap();
        fs::write(at("stays/moved/in/new.txt"), [1; 7]).unwrap();
        fs::remove_dir_all(at("goes")).unwrap();
        fs::create_dir_all(at("goes/in/again")).unwrap();
        fs::write(at("goes/in/again/d.txt"), [1; 3]).unwrap();
        fs::rename(at("Renamed"), at("renamed é")).unwrap();
        // The one that counted goes, so now the other has to.
        fs::remove_file(at("stays/other name.bin")).unwrap();
        fs::write(at("twice/one.bin"), [1; 51]).unwrap();
        fs::hard_link(at("twice/one.bin"), at("twice/two.bin")).unwrap();
        fs::remove_file(at("top.txt")).unwrap();
        grows.write_all(&[1; 90]).unwrap();
        drop(grows);

        let start = log.next;
        let log = Log::open(&letter).unwrap();
        let (mut index, mut open) = Index::unpack(&base, &bytes).unwrap();
        let mut changed = open.clone();
        changed.extend(log.since(start, &mut open).unwrap());
        assert!(!open.contains(&growing));
        // On a whole drive the top folder has a number that is known.
        let top = number(&fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(&dir).unwrap());
        let p = Progress::default();
        index.renew(top, &changed, &p).unwrap();
        index.settle(1, &p.stop);
        let now = read(&base);
        assert_eq!(all(&index), all(&now));
        assert_eq!(index.size(0), 11 + 20 + 7 + 3 + 40 + 51 + 95);
        assert_eq!(index.files(), 8);
        assert_eq!(fs::metadata(at("twice/two.bin")).unwrap().file_size(), 51);
        for i in 0..index.len() {
            assert_eq!(index.lower(i), index.name(i).to_lowercase());
        }

        // Whatever is in the file, it is either refused or makes sense.
        for end in (0..bytes.len()).step_by(3) {
            assert!(Index::unpack(&base, &bytes[..end]).is_none());
        }
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 0x81;
            if let Some((mut index, _)) = Index::unpack(&base, &bad) {
                index.settle(1, &std::sync::atomic::AtomicBool::new(true));
                all(&index);
                index.tree();
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Compares what is remembered of the real drives with a new scan, and
    /// says how long both take: cargo test --release remembered -- --ignored --nocapture
    #[test]
    #[ignore]
    fn remembered_is_the_same() {
        let _ = rayon::ThreadPoolBuilder::new().stack_size(64 << 20).build_global();
        let folder = std::env::temp_dir().join("stowaway-remembered-test");
        for drive in scan::drives() {
            let Some(memory) = Memory::of(&folder, &drive.letter) else { continue };
            let time = |what: &str, job: &mut dyn FnMut()| {
                let start = std::time::Instant::now();
                job();
                println!("{} {what}: {:?}", drive.letter, start.elapsed());
            };
            if room(&folder) == 0 || !memory.file.exists() {
                let p = Progress::default();
                time("from the start", &mut || scan::scan(&drive.letter, &p));
                memory.keep(&p.index.lock().unwrap(), &p);
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let recall = |times: usize| {
                let mut last = Index::default();
                for _ in 0..times {
                    let p = Progress::default();
                    time("remembered", &mut || assert!(Memory::of(&folder, &drive.letter).unwrap().recall(&p).is_some()));
                    last = p.index.into_inner().unwrap();
                }
                last
            };
            // Something is always being written, so what differs from both the
            // one before and the one after is what matters.
            let before = recall(3);
            let start = std::time::Instant::now();
            let now = read(&drive.letter);
            println!("{} from the start: {:?}", drive.letter, start.elapsed());
            let after = recall(1);
            let [before, now, after] = [&before, &now, &after].map(|i| all(i).into_iter().collect::<std::collections::HashSet<_>>());
            let files = |e: &&(String, u64, bool, bool)| !e.2;
            let missed: Vec<_> = now.iter().filter(files).filter(|e| !before.contains(e) && !after.contains(e)).collect();
            let extra: Vec<_> = before.intersection(&after).filter(files).filter(|e| !now.contains(e)).collect();
            println!(
                "   {} entries, changed meanwhile: {}, missed: {}, wrong: {}; {} MB kept",
                now.len(), before.symmetric_difference(&after).filter(files).count(), missed.len(), extra.len(), room(&folder) >> 20
            );
            for e in missed.iter().take(8).chain(extra.iter().take(8)) {
                println!("   ! {e:?}");
            }
        }
    }

    #[test]
    fn broken_logs_are_survived() {
        let record = |length: u32, file: u64, folder: u64, reason: u32| {
            let mut b = vec![0u8; 64];
            b[..4].copy_from_slice(&length.to_le_bytes());
            b[8..16].copy_from_slice(&file.to_le_bytes());
            b[16..24].copy_from_slice(&folder.to_le_bytes());
            b[40..44].copy_from_slice(&reason.to_le_bytes());
            b
        };
        let two = [record(64, 7, 5, 1), record(64, 8, 5, 2)].concat();
        let read = |b: &[u8]| records(b).map(|r| (r.file, r.folder, r.reason)).collect::<Vec<_>>();
        assert_eq!(read(&two), [(7, 5, 1), (8, 5, 2)]);
        for end in 0..two.len() {
            assert!(read(&two[..end]).len() <= 2);
        }
        assert!(read(&record(0, 7, 5, 1)).is_empty());
        assert_eq!(read(&record(u32::MAX, 7, 5, 1)).len(), 1);
    }

    #[test]
    fn a_damaged_file_is_not_used() {
        let kept = Kept { volume: 1, log: 2, next: 3, time: 4, denied: 5, apart: -6 };
        let mut bytes = kept.write();
        bytes.extend(b"and more");
        let end = sum(&bytes);
        bytes.extend(end.to_le_bytes());
        assert_eq!(Kept::read(&bytes), Some((kept, &b"and more"[..])));
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 4;
            assert_eq!(Kept::read(&bad), None);
            assert_eq!(Kept::read(&bytes[..i]), None);
        }
    }

    #[test]
    fn only_its_own_files_are_forgotten() {
        let dir = std::env::temp_dir().join("stowaway-memory-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in ["C.drive", "D.new", "C.txt", "notes.drive", "drive"] {
            fs::write(dir.join(name), "12345").unwrap();
        }
        assert_eq!(room(&dir), 10);
        forget(&dir);
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["C.txt", "drive", "notes.drive"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
