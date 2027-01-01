//! What Stowaway does on Windows and not on a Mac.

/// macOS has no way for other programs to shrink files in place.
pub mod compress {
    use crate::page::Outcome;
    use crate::scan::Progress;
    use std::path::PathBuf;

    const NO: &str = "Files can't be shrunk in place on a Mac.";

    pub fn check(_: &str) -> Result<PathBuf, String> {
        Err(NO.into())
    }

    pub fn estimate(_: &[PathBuf], _: &Progress) -> Outcome {
        Outcome::default()
    }

    pub fn shrink(_: &[PathBuf], _: &Progress) -> Outcome {
        Outcome::default()
    }

    pub fn undo(_: &[PathBuf], _: &Progress) -> Result<Outcome, String> {
        Err(NO.into())
    }
}

/// On Windows a copy of Stowaway with administrator rights reads drives. Here
/// that takes no copy, only a switch in System Settings.
pub mod reader {
    use crate::scan::Progress;
    use crate::{guard, system};

    pub struct Reader;

    impl Reader {
        pub fn can(_: &str) -> bool {
            false
        }

        /// Shows where the switch is, if it isn't on yet.
        pub fn start() -> Result<Reader, String> {
            if guard::sees_all() {
                return Ok(Reader);
            }
            system::open_page("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
            Err("Switch on Stowaway in the list that opens, then open Stowaway again. If it isn't in the list, press + and choose it.".into())
        }

        pub fn scan(&mut self, _: &str, _: &Progress) -> std::io::Result<bool> {
            Ok(false)
        }
    }
}

/// Reading a drive again is quick enough here, so nothing is remembered of it.
pub mod memory {
    use crate::index::Index;
    use crate::scan::Progress;
    use std::path::Path;

    pub struct Memory;

    impl Memory {
        pub fn of(_: &Path, _: &str) -> Option<Memory> {
            None
        }

        pub fn recall(&mut self, _: &Progress) -> Option<()> {
            None
        }

        pub fn keep(self, _: &Index, _: &Progress) {}
    }

    pub fn room(_: &Path) -> u64 {
        0
    }

    pub fn forget(_: &Path) {}
}
