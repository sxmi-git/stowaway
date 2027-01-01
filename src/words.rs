//! What is said differently on Windows and on a Mac.

/// The first on Windows, the second on a Mac.
#[cfg(windows)]
macro_rules! here {
    ($windows:literal, $mac:literal) => {
        $windows
    };
}
#[cfg(target_os = "macos")]
macro_rules! here {
    ($windows:literal, $mac:literal) => {
        $mac
    };
}
