//! Reads drives with administrator rights, on behalf of the window.
//!
//! The window never has those rights, because other programs of the same person
//! can press its buttons. So a second copy of this program gets them, once Windows has asked. All it
//! can do is read a drive's own table of files and hand over the names, sizes
//! and dates. It writes, deletes and starts nothing, and ends when the window
//! does.
//!
//! The two talk through a pipe, one at a time. The window sends a drive's
//! letter, then `?` to hear how far it is or `!` to stop. Each answer is a
//! kind and three numbers, and once it is done also the names.

use crate::index::{Ids, Index};
use crate::scan::Progress;
use crate::system::{self, Started};
use crate::{guard, mft, scan};
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Tells a copy of this program that it is the one that reads.
pub const FLAG: &str = "--read-drives";
const PIPES: &str = r"\\.\pipe\Stowaway-";
/// Only a program with administrator rights gets to be at the other end.
const ADMINISTRATORS: &str = "D:P(A;;GA;;;BA)";
/// More than this isn't believed.
const LARGEST: u64 = 2 << 30;

const BUSY: u8 = 0;
const DONE: u8 = 1;
const UNREADABLE: u8 = 2;
const STOPPED: u8 = 3;
const ANSWER: usize = 1 + 3 * 8;

// ---- In the window -----------------------------------------------------------

/// The copy that has the rights. It ends when this is dropped.
pub struct Reader {
    pipe: File,
    program: Option<Started>,
}

impl Reader {
    /// Whether it has a way of reading this.
    pub fn can(base: &str) -> bool {
        crate::scan::whole(base) && crate::scan::volume(base).1 == "NTFS"
    }

    /// Windows asks the person first.
    pub fn start() -> Result<Reader, String> {
        // The place that is checked has to be the one that is started, and not
        // a link to it that could lead somewhere else a moment later.
        let me = std::env::current_exe().and_then(std::fs::canonicalize).map_err(|e| e.to_string())?;
        if guard::unsafe_to_elevate(&me) {
            return Err("Any program could change the folder that Stowaway is in, so it isn't safe to give it \
                        administrator rights from here. Install it with the setup, which puts it in Program Files."
                .into());
        }
        let failed = |e: io::Error| system::why("Stowaway scans without administrator rights", &e);
        let name = new_name();
        let pipe = guard::make_pipe(&format!("{PIPES}{name}"), ADMINISTRATORS).map_err(failed)?;
        let program = system::launch(me.to_string_lossy().trim_start_matches(r"\\?\"), &format!("{FLAG} {name}"), "runas", SW_HIDE).map_err(failed)?;
        meet(&pipe, || program.ended(0).is_some()).map_err(failed)?;
        Ok(Reader { pipe, program: Some(program) })
    }

    /// Fills `p.index` with everything on a drive such as `C:`, unless it was
    /// stopped. Says no if this drive has to be scanned the usual way. After
    /// an error there is nobody at the other end any more.
    pub fn scan(&mut self, drive: &str, p: &Progress) -> io::Result<bool> {
        let letter = drive.bytes().next().filter(u8::is_ascii_alphabetic).ok_or(ErrorKind::InvalidInput)?;
        self.pipe.write_all(&[letter.to_ascii_uppercase()])?;
        loop {
            let mut answer = [0u8; ANSWER];
            self.pipe.read_exact(&mut answer)?;
            let number = |i: usize| u64::from_le_bytes(answer[1 + i * 8..][..8].try_into().unwrap());
            match answer[0] {
                BUSY => {
                    p.files.store(number(0), Relaxed);
                    p.bytes.store(number(1), Relaxed);
                    self.pipe.write_all(if p.stop.load(Relaxed) { b"!" } else { b"?" })?;
                }
                DONE if number(0) <= LARGEST => {
                    let mut bytes = vec![0; number(0) as usize];
                    self.pipe.read_exact(&mut bytes)?;
                    let (mut index, _) = Index::unpack(drive, &bytes).ok_or(ErrorKind::InvalidData)?;
                    index.settle(1, &p.stop);
                    p.bytes.store(index.size(0), Relaxed);
                    p.files.store(index.files() as u64, Relaxed);
                    *p.index.lock().unwrap() = index;
                    return Ok(true);
                }
                STOPPED => return Ok(true),
                UNREADABLE => return Ok(false),
                _ => return Err(ErrorKind::InvalidData.into()),
            }
        }
    }

    /// Ends the other copy and waits until it is gone, so that nothing keeps
    /// the program's file busy.
    pub fn end(self) {
        let Reader { pipe, program } = self;
        drop(pipe);
        if let Some(program) = program {
            program.ended(3000);
        }
    }
}

/// One that nobody else has. It doesn't have to be a secret.
fn new_name() -> String {
    let any = std::hash::RandomState::new().build_hasher().finish();
    format!("{}-{any:016x}", std::process::id())
}

/// Waits for the other copy to open the pipe.
fn meet(pipe: &File, gone: impl Fn() -> bool) -> io::Result<()> {
    let from = Instant::now();
    while !guard::somebody_there(pipe)? {
        if gone() || from.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::new(ErrorKind::TimedOut, "It didn't answer."));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

// ---- In the copy with the rights ---------------------------------------------

/// Whether a name was made by `new_name`: nothing else may be opened.
fn is_ours(name: &str) -> bool {
    name.split_once('-').is_some_and(|(id, any)| {
        let digits = |text: &str, most| (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
        digits(id, 10) && digits(any, 16)
    })
}

/// Lets a setup close this copy before it puts a new version in its place.
/// It can only ask programs that have a window, so there is one that is never
/// shown. Programs without administrator rights can't send it anything.
fn close_when_asked() {
    unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION if w == 0 => 0,
            // Nothing is ever left half done here.
            WM_ENDSESSION | WM_CLOSE => std::process::exit(0),
            _ => unsafe { DefWindowProcW(window, message, w, l) },
        }
    }
    std::thread::spawn(|| unsafe {
        let name = scan::wide("Stowaway reader");
        let me = GetModuleHandleW(std::ptr::null());
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(hear);
        (class.hInstance, class.lpszClassName) = (me, name.as_ptr());
        RegisterClassW(&class);
        let nobody = std::ptr::null_mut();
        CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, nobody, nobody, me, std::ptr::null());
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, nobody, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    });
}

/// Reads drives until the window is gone.
pub fn serve(name: &str) {
    if !is_ours(name) {
        return;
    }
    close_when_asked();
    // Whoever is at the other end may know who this is, but not act as them.
    let pipe = File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(format!("{PIPES}{name}"));
    if let Ok(pipe) = pipe {
        let _ = answer(pipe, |drive, p| scan::volume(drive).1 == "NTFS" && mft::scan(drive, p).is_ok());
    }
}

/// `read` fills `p.index` and says whether it could.
fn answer(mut pipe: File, read: impl Fn(&str, &Progress) -> bool + Copy + Send + 'static) -> io::Result<()> {
    let hear = |pipe: &mut File| -> io::Result<u8> {
        let mut byte = [0];
        pipe.read_exact(&mut byte)?;
        Ok(byte[0])
    };
    let say = |pipe: &mut File, kind: u8, a: u64, b: u64| {
        let mut answer = [0u8; ANSWER];
        answer[0] = kind;
        answer[1..9].copy_from_slice(&a.to_le_bytes());
        answer[9..17].copy_from_slice(&b.to_le_bytes());
        pipe.write_all(&answer)
    };
    loop {
        let letter = hear(&mut pipe)?;
        if !letter.is_ascii_uppercase() {
            return Err(ErrorKind::InvalidData.into());
        }
        let drive = format!("{}:", letter as char);
        let p = Arc::new(Progress::default());
        let (tell, told) = channel();
        let theirs = p.clone();
        std::thread::spawn(move || {
            let packed = read(&drive, &theirs).then(|| {
                let mut bytes = vec![];
                if !theirs.stop.load(Relaxed) {
                    theirs.index.lock().unwrap().pack(&Ids::default(), &mut bytes);
                }
                bytes
            });
            let _ = tell.send(packed);
        });
        let packed = loop {
            match told.recv_timeout(Duration::from_millis(50)) {
                Ok(packed) => break packed,
                Err(RecvTimeoutError::Disconnected) => break None,
                Err(RecvTimeoutError::Timeout) => {
                    say(&mut pipe, BUSY, p.files.load(Relaxed), p.bytes.load(Relaxed))?;
                    match hear(&mut pipe)? {
                        b'?' => {}
                        b'!' => p.stop.store(true, Relaxed),
                        _ => return Err(ErrorKind::InvalidData.into()),
                    }
                }
            }
        };
        match packed {
            _ if p.stop.load(Relaxed) => say(&mut pipe, STOPPED, 0, 0)?,
            Some(bytes) => {
                say(&mut pipe, DONE, bytes.len() as u64, 0)?;
                pipe.write_all(&bytes)?;
            }
            None => say(&mut pipe, UNREADABLE, 0, 0)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Entry, List};
    use std::sync::atomic::AtomicUsize;

    /// What reading a drive gives: the folder each thing is in, its name, size,
    /// time, whether it is a folder, and a number if it has several names.
    fn drive(base: &str, things: &[(u32, &str, u64, u32, bool, u64)]) -> Index {
        let mut index = Index::new(base, true);
        for (parent, name, size, time, folder, id) in things {
            let mut list = List::default();
            list.push(name.chars(), Entry { size: *size, time: *time, folder: *folder, id: *id, unsure: false });
            index.add(*parent, &list);
        }
        index.settle(1, &Default::default());
        index
    }

    /// The two ends in one program, without the rights.
    fn pair(read: impl Fn(&str, &Progress) -> bool + Copy + Send + 'static) -> (Reader, std::thread::JoinHandle<io::Result<()>>) {
        let name = new_name();
        assert!(is_ours(&name));
        let pipe = guard::make_pipe(&format!("{PIPES}{name}"), "D:P(A;;GA;;;OW)(A;;GA;;;WD)").unwrap();
        // Nobody can put themselves in between.
        assert!(guard::make_pipe(&format!("{PIPES}{name}"), ADMINISTRATORS).is_err());
        let there = File::options().read(true).write(true).open(format!("{PIPES}{name}")).unwrap();
        meet(&pipe, || false).unwrap();
        (Reader { pipe, program: None }, std::thread::spawn(move || answer(there, read)))
    }

    #[test]
    fn what_is_read_arrives_whole() {
        static ROUND: AtomicUsize = AtomicUsize::new(0);
        let (mut reader, there) = pair(|base, p| {
            if ROUND.fetch_add(1, Relaxed) == 1 {
                return false;
            }
            std::thread::sleep(Duration::from_millis(130));
            let things = [
                (0, "Users", 0, 5, true, 0),
                (1, "Zoë", 0, 6, true, 0),
                (2, "ferry.jpg", 700, 7, false, 0),
                (0, "one.dll", 40, 8, false, 9),
                (2, "the same.dll", 40, 8, false, 9),
            ];
            *p.index.lock().unwrap() = drive(base, &things);
            true
        });
        for round in 0..3 {
            let p = Progress::default();
            assert_eq!(reader.scan("C:", &p).unwrap(), round != 1);
            let index = p.index.lock().unwrap();
            if round == 1 {
                assert_eq!(index.len(), 0);
                continue;
            }
            assert_eq!((index.len(), index.size(0), index.size(1)), (6, 740, 700));
            assert!(index.counts(4) && !index.counts(5), "one file counted twice");
            assert_eq!((index.path(3), index.time(3)), (r"C:\Users\Zoë\ferry.jpg".to_string(), 7));
            assert_eq!((p.bytes.load(Relaxed), p.files.load(Relaxed)), (740, index.files() as u64));
        }
        // Closing the window ends the other one.
        reader.end();
        assert!(there.join().unwrap().is_err());
    }

    #[test]
    fn it_can_be_stopped_and_used_again() {
        let (mut reader, there) = pair(|base, p| {
            for n in 0..100 {
                p.files.store(n + 1, Relaxed);
                if p.stop.load(Relaxed) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(if base == "C:" { 20 } else { 0 }));
            }
            *p.index.lock().unwrap() = drive(base, &[(0, "a", 3, 1, false, 0)]);
            true
        });
        let (from, p) = (Instant::now(), Progress::default());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                assert!(p.files.load(Relaxed) > 0, "nobody hears how far it is");
                p.stop.store(true, Relaxed);
            });
            assert!(reader.scan("C:", &p).unwrap());
        });
        assert!(from.elapsed() < Duration::from_millis(1200) && p.index.lock().unwrap().len() == 0);
        let p = Progress::default();
        assert!(reader.scan("D:", &p).unwrap());
        assert_eq!(p.index.lock().unwrap().size(0), 3);
        drop(reader);
        assert!(there.join().unwrap().is_err());
    }

    #[test]
    fn nonsense_is_not_believed() {
        // From the window.
        let (mut reader, there) = pair(|_, _| true);
        reader.pipe.write_all(b"\\").unwrap();
        assert_eq!(there.join().unwrap().unwrap_err().kind(), ErrorKind::InvalidData);
        assert!(reader.scan("C:", &Progress::default()).is_err(), "it is gone");

        // From the other side: more than there could be, a kind that doesn't
        // exist, and names that make no sense.
        let huge = [&[DONE][..], &u64::MAX.to_le_bytes(), &[0; 16]].concat();
        let wrong = [&[DONE][..], &64u64.to_le_bytes(), &[0; 16], &[0xFF; 64]].concat();
        for bytes in [huge, vec![9; ANSWER], wrong] {
            let name = new_name();
            let pipe = guard::make_pipe(&format!("{PIPES}{name}"), "D:P(A;;GA;;;WD)").unwrap();
            let mut there = File::options().read(true).write(true).open(format!("{PIPES}{name}")).unwrap();
            meet(&pipe, || false).unwrap();
            there.write_all(&bytes).unwrap();
            assert!(Reader { pipe, program: None }.scan("C:", &Progress::default()).is_err());
        }

        // A name that leads somewhere else.
        for name in ["", "1", "12-", r"1-..\..\x", r"1-a\b", "1-a/b", "1-0123456789abcdef0", "x y-1"] {
            assert!(!is_ours(name), "{name}");
        }
    }

    /// The finished program reads every drive for the window, in an
    /// administrator's terminal: STOWAWAY_PROGRAM=stowaway.exe
    /// cargo test --release the_finished_program -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_finished_program_reads_every_drive() {
        let program = std::env::var("STOWAWAY_PROGRAM").expect("which program?");
        let name = new_name();
        let pipe = guard::make_pipe(&format!("{PIPES}{name}"), ADMINISTRATORS).unwrap();
        let mut there = std::process::Command::new(program).args([FLAG, &name]).spawn().unwrap();
        let gone = std::cell::RefCell::new(&mut there);
        meet(&pipe, || !matches!(gone.borrow_mut().try_wait(), Ok(None))).unwrap();
        let mut reader = Reader { pipe, program: None };
        for drive in scan::drives().iter().filter(|drive| Reader::can(&drive.letter)) {
            let (p, start) = (Progress::default(), Instant::now());
            assert!(reader.scan(&drive.letter, &p).unwrap(), "{} can't be read", drive.letter);
            let (time, index) = (start.elapsed(), p.index.lock().unwrap());
            let (size, used) = (index.size(0), drive.total - drive.free);
            println!("{} {} files, {} MB of {} in use, in {time:?}", drive.letter, index.files(), size >> 20, used >> 20);
            let direct = Progress::default();
            mft::scan(&drive.letter, &direct).unwrap();
            let same = direct.index.lock().unwrap().len();
            assert!(index.len().abs_diff(same) <= same / 200, "{} and {same}", index.len());
            // Stopped half way, and then asked again.
            let p = Progress { stop: true.into(), ..Default::default() };
            assert!(reader.scan(&drive.letter, &p).unwrap() && p.index.lock().unwrap().len() == 0);
        }
        reader.end();
        assert!(there.wait().unwrap().success());
    }

    #[test]
    fn only_an_administrator_gets_in() {
        if guard::elevated() {
            return;
        }
        let name = new_name();
        let pipe = guard::make_pipe(&format!("{PIPES}{name}"), ADMINISTRATORS).unwrap();
        let tried = File::options().read(true).write(true).open(format!("{PIPES}{name}"));
        assert_eq!(tried.unwrap_err().kind(), ErrorKind::PermissionDenied);
        // Nobody comes, and the one that was started is gone.
        assert!(meet(&pipe, || true).is_err());
    }
}
