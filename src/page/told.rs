//! What the program tells the window, as the pages keep it.

use crate::explain::Item;
use crate::history::Change;
use crate::scan::Drive;
use crate::startup::Start;
use crate::system::Status;
use serde::Deserialize;
use std::collections::HashMap;

/// A place in the tree that was scanned: which of its folders, which one in
/// there, and so on.
pub type Node = Vec<usize>;

/// Part of a map: a file, or a folder with what is in it.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Block {
    /// Its number in its folder.
    pub at: usize,
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub file: bool,
    /// It was deleted, and is only still shown.
    #[serde(default)]
    pub gone: bool,
    /// How much of what was in it is gone and still shown.
    #[serde(default)]
    pub lost: u64,
    /// The largest first.
    pub kids: Vec<Block>,
    /// The types that take up the most of what is too small to be a block.
    pub rest: Vec<(String, u64)>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Found {
    /// What was scanned: `C:` or a folder.
    pub base: String,
    pub drive: Option<Drive>,
    pub whole: bool,
    pub items: Vec<Item>,
    /// What is too small to be an item.
    pub small: u64,
    pub counted: u64,
    pub files: u64,
    pub types: Vec<Type>,
    /// Those from here on are only there after a scan, not after a deletion.
    #[serde(default)]
    pub since: Option<u64>,
    /// Read with administrator rights.
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Type {
    pub name: String,
    pub size: u64,
    pub files: u64,
}

/// Something in a folder.
#[derive(Deserialize, Clone, Debug)]
pub struct Kid {
    pub at: usize,
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub file: bool,
    /// Whether there is anything in it.
    pub open: bool,
    #[serde(default)]
    pub gone: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Kids {
    pub shown: Vec<Kid>,
    /// What is too small, or too much, to be shown.
    pub rest: u64,
    pub rest_files: u64,
}

/// One of the places that an item is about.
#[derive(Deserialize, Clone, Debug)]
pub struct Part {
    pub node: Node,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub file: bool,
    pub open: bool,
    #[serde(default)]
    pub gone: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Inside {
    pub item: usize,
    pub parts: Vec<Part>,
    pub more: usize,
    /// When it is about a single folder.
    pub kids: Option<Kids>,
}

/// What somebody is about to delete.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Doomed {
    pub paths: Vec<String>,
    pub many: usize,
    /// It is one of several copies.
    pub copy: bool,
    pub problem: Option<String>,
    /// Not known yet at first.
    pub files: Option<u64>,
    pub bytes: u64,
    /// Only what is in it goes.
    pub contents: bool,
    pub notes: Vec<String>,
    pub how: Vec<String>,
    pub bin: bool,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Gone,
    /// Read again, because some of it is still there.
    New,
    /// It was too small to have a place of its own.
    Less,
}

/// Where something was that was deleted, and the new size and number of files
/// of every folder on the way there.
#[derive(Deserialize, Clone, Debug)]
pub struct Away {
    pub node: Node,
    pub how: How,
    pub trail: Vec<(u64, u64)>,
    /// Whether there is still something in it to show.
    #[serde(default)]
    pub open: bool,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct Deleted {
    pub bin: bool,
    pub bytes: u64,
    pub files: u64,
    pub in_use: usize,
    pub denied: usize,
    pub other: usize,
    pub no_bin: usize,
    pub stopped: bool,
    pub done: bool,
    /// Which duplicates are gone: the group, and the number in there.
    pub copies: Vec<(usize, usize)>,
    /// Every path that is gone, in lower case.
    pub gone: Vec<String>,
    pub found: Option<Box<Found>>,
    pub cuts: Vec<Away>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Hit {
    pub at: (u32, u32),
    pub name: String,
    pub place: String,
    pub size: u64,
    pub time: u64,
    pub folder: bool,
    /// It was deleted, and is only still shown.
    #[serde(skip)]
    pub gone: bool,
}

impl Hit {
    pub fn path(&self) -> String {
        format!("{}{}{}", self.place, crate::scan::SEP, self.name)
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Hits {
    pub id: u64,
    /// What is wrong with the search.
    pub hint: Option<String>,
    /// Nothing has changed since the last time.
    pub same: bool,
    pub hits: Vec<Hit>,
    pub total: usize,
    pub bytes: u64,
    pub bases: Vec<String>,
    pub missed: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Same {
    pub size: u64,
    pub paths: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Dupes {
    pub stopped: bool,
    /// It is still looking, and these are what it has found so far.
    pub more: bool,
    pub groups: Vec<Same>,
    pub total: usize,
    pub extra: u64,
}

pub type Tags = HashMap<String, Vec<String>>;

#[derive(Deserialize, Debug)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Told {
    Drives { drives: Vec<Drive> },
    Scanning {
        base: String,
        drive: Option<Drive>,
        whole: bool,
        /// It would take less time with administrator rights.
        #[serde(default)]
        quicker: bool,
    },
    Progress { bytes: u64, files: u64 },
    Stopped {},
    Found(Box<Found>),
    Ready {},
    Kids { node: Node, kids: Kids },
    Map { node: Node, map: Block },
    /// When a file was last changed, and how large it is when nothing makes it
    /// smaller on the drive.
    Peek { node: Node, time: u64, full: u64 },
    Inside(Inside),
    Tools { status: Status, problem: Option<String> },
    Target { paths: Vec<String>, problem: Option<String> },
    Estimate { outcome: Outcome },
    Shrunk { outcome: Outcome, stopped: bool },
    Undone { outcome: Outcome, stopped: bool },
    MoveFrom { from: String, files: Option<u64>, bytes: Option<u64>, problem: Option<String> },
    MoveTo { to: Option<String>, link: Option<bool>, open: Option<bool>, problem: Option<String> },
    Moved { moved: Moved },
    Room { bytes: u64 },
    Message {
        text: String,
        /// Something else has to end first.
        #[serde(default)]
        busy: bool,
    },
    Admin { on: bool, text: Option<String> },
    Startup { start: Start, menu: bool, problem: Option<String> },
    Failed {},
    Idle {},
    Doomed(Doomed),
    Spared {},
    Deleted(Deleted),
    Hits(Hits),
    Indexing { base: String },
    Indexed { stopped: Option<bool> },
    Comparing {
        /// How much there is to read, once that is known.
        #[serde(default)]
        bytes: u64,
    },
    Dupes(Dupes),
    Tags { tags: Tags },
    Update { version: Option<String>, notes: Option<String>, problem: Option<String>, asked: Option<bool> },
    Updating { size: Option<u64>, ready: Option<bool> },
    Updated { version: Option<String>, problem: Option<String> },
}

/// What shrinking files in place did, or would do.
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

/// A folder that is on another drive now.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Moved {
    pub files: u64,
    pub bytes: u64,
    pub to: String,
    pub link: bool,
    /// Where the original still is, if some of it could not be deleted.
    pub leftover: Option<String>,
}
