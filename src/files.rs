//! Reads and writes the program's own small files.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// Reads one of the program's own files, unless it is larger than it could
/// ever have been made.
pub fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(length.min(most) as usize);
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 <= most { Ok(bytes) } else { Err(io::ErrorKind::FileTooLarge.into()) }
}

/// Writes a file all or not at all: the old one stays until the new one is
/// whole.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    let new = path.with_extension("new");
    let written = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}
