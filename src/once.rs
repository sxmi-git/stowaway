//! Keeps Stowaway from being open twice. Two of them would overwrite each
//! other's settings, and nobody wants a second window.
//!
//! Whoever is first has a pipe with a known name, which Windows gives to one
//! program at a time. A second one leaves a word there and ends.

use crate::guard;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::channel;
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Whoever opened it, and an administrator, who may be uninstalling it.
const WHO: &str = "D:P(A;;GA;;;OW)(A;;GA;;;BA)";
/// Answering takes no time at all, so after this long nobody will.
const PATIENCE: Duration = Duration::from_secs(3);
/// Longer than any path.
const LONGEST: u64 = 128 << 10;
const TAKEN: u8 = b'+';
/// Left with the window when it has to close.
pub const CLOSE: &str = "close";

/// Which of the two that can be open: the window, or the icon beside the clock.
#[derive(Clone, Copy)]
pub enum Which {
    Window,
    Clock,
}

/// Everybody who is signed in has their own.
fn name(which: Which) -> String {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let which = match which {
        Which::Window => "window",
        Which::Clock => "clock",
    };
    format!(r"\\.\pipe\Stowaway-{which}-{session}")
}

/// Says that this one is open now. Nothing if there is one already.
pub fn door(which: Which) -> Option<File> {
    guard::make_pipe(&name(which), WHO).ok()
}

/// Leaves a word with the one that is open. Says whether it was taken, or
/// nothing if whoever is there doesn't answer.
pub fn knock(which: Which, word: &str) -> Option<bool> {
    knock_in(name(which), word.to_string(), PATIENCE)
}

fn knock_in(name: String, word: String, patience: Duration) -> Option<bool> {
    let (tell, told) = channel();
    std::thread::spawn(move || tell.send(knock_at(&name, &word).unwrap_or(false)));
    told.recv_timeout(patience).ok()
}

fn knock_at(name: &str, word: &str) -> io::Result<bool> {
    let mut there = File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(name)?;
    // Somebody else on this PC could have taken the name first. The uninstaller
    // may be somebody else, but all it says is that it is time to close.
    if !guard::raised() && !guard::is_mine(&there)? {
        return Err(io::Error::other("That is somebody else's."));
    }
    // Windows only lets a program come to the front if the one in front agrees.
    let mut id = 0;
    unsafe {
        if GetNamedPipeServerProcessId(there.as_raw_handle() as _, &mut id) != 0 {
            AllowSetForegroundWindow(id);
        }
    }
    there.write_all(format!("{word}\n").as_bytes())?;
    let mut answer = [0];
    there.read_exact(&mut answer)?;
    Ok(answer[0] == TAKEN)
}

/// Hears every word that is left from now on. `take` says whether it was any
/// use; one that is about to close says no, so that a new one opens.
pub fn listen(door: File, take: impl Fn(&str) -> bool) {
    loop {
        if guard::wait_for_somebody(&door).is_err() {
            // Not again and again, if something is really wrong.
            std::thread::sleep(Duration::from_millis(500));
        } else {
            let mut word = String::new();
            let heard = BufReader::new((&door).take(LONGEST)).read_line(&mut word);
            let taken = heard.is_ok() && word.ends_with('\n') && take(word.trim_end_matches('\n'));
            let _ = (&door).write_all(&[if taken { TAKEN } else { b'-' }]);
        }
        guard::say_goodbye(&door);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_for_one_that_never_answers() {
        let name = format!(r"\\.\pipe\Stowaway-silent-{}", std::process::id());
        let _door = guard::make_pipe(&name, WHO).unwrap();
        assert_eq!(knock_in(name.clone(), String::new(), Duration::from_millis(200)), None);
        assert_eq!(knock_in(format!("{name}-nobody"), String::new(), PATIENCE), Some(false));
    }

    #[test]
    fn a_second_one_leaves_its_word_with_the_first() {
        let name = format!(r"\\.\pipe\Stowaway-test-{}", std::process::id());
        assert!(knock_at(&name, "nobody").is_err());
        let door = guard::make_pipe(&name, WHO).unwrap();
        assert!(guard::make_pipe(&name, WHO).is_err(), "two of them are open");
        let (tell, told) = channel();
        std::thread::spawn(move || {
            listen(door, |word| {
                tell.send(word.to_string()).unwrap();
                word != "too late"
            })
        });
        for (word, taken) in [("", true), (r"C:\Users\Zoë\a b", true), ("too late", false), ("again", true)] {
            // The one before may still be saying goodbye.
            let answer = (0..100).find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                knock_at(&name, word).ok()
            });
            assert_eq!((answer, told.recv().unwrap().as_str()), (Some(taken), word));
        }
    }
}
