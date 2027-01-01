//! Tags: words that somebody gave to files and folders by right-clicking them.
//!
//! They are kept in one small file on this PC. Nothing is written to the files
//! themselves, and a tag never changes what Stowaway allows to be deleted.

use crate::scan::within;
use crate::guard;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const FILE: &str = "tags.json";
/// Limits, so that a damaged file or a slip can't slow everything down.
const LARGEST: u64 = 8 << 20;
const MOST: usize = 20_000;
const EACH: usize = 12;
const LETTERS: usize = 32;

/// The tags of each path, which is in lower case.
#[derive(Serialize, Default, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct Tags(BTreeMap<String, Vec<String>>);

/// What was typed, as a tag. Nothing if there is nothing left of it.
pub fn clean(text: &str) -> Option<String> {
    let text: String = text.chars().map(|c| if c.is_control() || c == '"' { ' ' } else { c }).collect();
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LETTERS).collect();
    Some(text.trim_end().to_string()).filter(|t| !t.is_empty())
}

impl Tags {
    #[cfg(test)]
    fn load(folder: &Path) -> Tags {
        Tags::read(folder).unwrap_or_default()
    }

    /// Only a file that isn't there stands for no tags. If it can't be read,
    /// saving would take away what is in it.
    fn read(folder: &Path) -> io::Result<Tags> {
        let file = folder.join(FILE);
        let read: BTreeMap<String, Vec<String>> = match guard::read(&file, LARGEST) {
            Ok(text) => serde_json::from_slice(&text)
                .map_err(|_| io::Error::other(format!("The file with your tags is damaged. To start again, rename {}.", file.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        let mut tags = Tags::default();
        for (path, words) in read.into_iter().take(MOST) {
            for word in words {
                tags.put(&path, &word);
            }
        }
        Ok(tags)
    }

    /// Loads them, changes them and keeps the result.
    pub fn change(folder: &Path, how: impl FnOnce(&mut Tags)) -> io::Result<Tags> {
        guard::as_user(|| {
            let was = Tags::read(folder)?;
            let mut tags = was.clone();
            how(&mut tags);
            if tags != was {
                guard::write(&folder.join(FILE), &serde_json::to_vec(&tags)?)?;
            }
            Ok(tags)
        })?
    }

    /// Says whether there was room for it.
    pub fn put(&mut self, path: &str, word: &str) -> bool {
        let (path, Some(word)) = (path.to_lowercase(), clean(word)) else { return false };
        if path.is_empty() || (!self.0.contains_key(&path) && self.0.len() >= MOST) {
            return false;
        }
        let words = self.0.entry(path).or_default();
        if words.iter().any(|w| w.to_lowercase() == word.to_lowercase()) {
            return true;
        }
        let room = words.len() < EACH;
        if room {
            words.push(word);
        }
        room
    }

    pub fn take(&mut self, path: &str, word: &str) {
        let (path, word) = (path.to_lowercase(), word.to_lowercase());
        if let Some(words) = self.0.get_mut(&path) {
            words.retain(|w| w.to_lowercase() != word);
            if words.is_empty() {
                self.0.remove(&path);
            }
        }
    }

    /// For something that is gone for good, with everything in it.
    pub fn forget(&mut self, path: &str) {
        let path = path.to_lowercase();
        self.0.retain(|p, _| !within(p, &path));
    }

    /// For a folder that has been moved: they go with it.
    pub fn follow(&mut self, from: &str, to: &str) {
        let from = from.to_lowercase();
        let moved: Vec<_> = self.0.keys().filter(|p| within(p, &from)).cloned().collect();
        for path in moved {
            if let Some(words) = self.0.remove(&path) {
                self.0.insert(format!("{to}{}", &path[from.len()..]).to_lowercase(), words);
            }
        }
    }

    /// The paths, in lower case, with a tag that has this in it.
    pub fn paths<'a>(&'a self, part: &'a str) -> impl Iterator<Item = &'a String> {
        self.0.iter().filter(move |(_, words)| words.iter().any(|w| w.to_lowercase().contains(part))).map(|(path, _)| path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Keeps a file from being opened until it is let go of.
    #[cfg(windows)]
    fn hold(file: &Path) -> impl Drop + use<> {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(file).unwrap();
        struct Held(#[allow(dead_code)] fs::File);
        impl Drop for Held {
            fn drop(&mut self) {}
        }
        Held(held)
    }

    #[cfg(target_os = "macos")]
    fn hold(file: &Path) -> impl Drop + use<> {
        use std::os::unix::fs::PermissionsExt;
        struct Held(std::path::PathBuf);
        impl Drop for Held {
            fn drop(&mut self) {
                fs::set_permissions(&self.0, fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        fs::set_permissions(file, fs::Permissions::from_mode(0)).unwrap();
        Held(file.to_path_buf())
    }

    #[test]
    fn tags_that_cannot_be_read_are_not_written_over() {
        let dir = std::env::temp_dir().join("stowaway-tags-kept-test");
        let _ = fs::remove_dir_all(&dir);
        let add = |word: &'static str| Tags::change(&dir, move |t| _ = t.put(r"C:\a", word));
        assert!(add("Games").is_ok());
        let whole = fs::read(dir.join(FILE)).unwrap();
        let held = hold(&dir.join(FILE));
        assert!(add("Music").is_err());
        drop(held);
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), whole);
        for bad in [whole[..whole.len() - 3].to_vec(), vec![], vec![b' '; LARGEST as usize + 1]] {
            fs::write(dir.join(FILE), &bad).unwrap();
            assert!(add("Music").is_err());
            assert!(fs::read(dir.join(FILE)).unwrap() == bad);
            assert_eq!(Tags::load(&dir), Tags::default());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tags_are_kept_and_go_along() {
        let dir = std::env::temp_dir().join("stowaway-tags-test");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(Tags::load(&dir), Tags::default());
        Tags::change(&dir, |t| {
            assert!(t.put(here!(r"C:\Users\sam\Capture", "/Users/sam/Capture"), "  Keep\tthis \" "));
            assert!(t.put(here!(r"c:\users\SAM\capture", "/users/SAM/capture"), "KEEP THIS"));
            assert!(t.put(here!(r"C:\Users\sam\Capture\Take 1.wav", "/Users/sam/Capture/Take 1.wav"), "Music"));
            assert!(t.put(here!(r"C:\Users\sam\Captured", "/Users/sam/Captured"), "Other"));
            assert!(!t.put(here!(r"C:\a", "/a"), " \" \n"));
            assert!(!t.put("", "x"));
        })
        .unwrap();
        let tags = Tags::load(&dir);
        assert_eq!(tags.0[here!(r"c:\users\sam\capture", "/users/sam/capture")], ["Keep this"]);
        assert_eq!(tags.paths("keep").count(), 1);
        assert_eq!(tags.paths("").count(), 3);

        // Only what is in the folder goes along, not what merely begins the same.
        let tags = Tags::change(&dir, |t| t.follow(here!(r"C:\Users\sam\Capture", "/Users/sam/Capture"), here!(r"D:\Capture", "/Volumes/D/Capture"))).unwrap();
        let paths: Vec<_> = tags.0.keys().map(String::as_str).collect();
        assert_eq!(paths, [here!(r"c:\users\sam\captured", "/users/sam/captured"), here!(r"d:\capture", "/volumes/d/capture"), here!(r"d:\capture\take 1.wav", "/volumes/d/capture/take 1.wav")]);
        let tags = Tags::change(&dir, |t| {
            t.take(here!(r"D:\CAPTURE", "/Volumes/D/CAPTURE"), "keep THIS");
            t.forget(here!(r"C:\Users\sam\Captured", "/Users/sam/Captured"));
        })
        .unwrap();
        assert_eq!(tags.0.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_does_no_harm() {
        let dir = std::env::temp_dir().join("stowaway-tags-damaged");
        fs::create_dir_all(&dir).unwrap();
        for text in ["", "{", "[]", "{\"c:\\\\a\": 5}", "\u{0}\u{0}"] {
            fs::write(dir.join(FILE), text).unwrap();
            assert_eq!(Tags::load(&dir), Tags::default(), "{text}");
        }
        let long = "é".repeat(500);
        let many: Vec<String> = (0..50).map(|i| format!("{i} {long}")).collect();
        fs::write(dir.join(FILE), serde_json::json!({ "C:\\A": many }).to_string()).unwrap();
        let tags = Tags::load(&dir);
        assert_eq!(tags.0[r"c:\a"].len(), EACH);
        assert!(tags.0[r"c:\a"].iter().all(|w| w.chars().count() <= LETTERS));
        fs::remove_dir_all(&dir).unwrap();
    }
}
