//! Understands what is typed in the search box and finds it.
//!
//! The words are those of Everything by voidtools, so habits carry over:
//! spaces mean "and", | means "or", ! means "not", * and ? stand for letters.

use crate::index::Index;
use crate::scan::SEP;
use crate::tags::Tags;
use memchr::memmem::Finder;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: u64 = 86_400;

#[derive(Debug, PartialEq)]
enum Test {
    /// Part of the name, already in lower case.
    Name(String),
    /// The whole name, with * and ?.
    Pattern(Vec<char>),
    /// Part of the full path: the number of it in `paths`.
    Path(usize),
    Endings(Vec<String>),
    Size(u64, u64),
    Time(u32, u32),
    Folder(bool),
    /// Has a tag with this in it: the number of it in `tags`.
    Tag(usize),
}

#[derive(Debug, PartialEq)]
struct Term {
    not: bool,
    test: Test,
}

/// Each group has to match, through any one of its terms.
#[derive(Debug, Default)]
pub struct Query {
    groups: Vec<Vec<Term>>,
    paths: Vec<String>,
    /// What was asked for, and the paths that have such a tag.
    tags: Vec<(String, HashSet<String>)>,
    /// Folders are left out unless the search is for a name or for folders.
    folders: bool,
}

const TYPES: [(&str, &str); 6] = [
    ("video", "mp4 mkv avi mov wmv webm m4v mpg mpeg ts m2ts flv 3gp"),
    ("audio", "mp3 flac wav m4a aac ogg opus wma aif aiff caf mid"),
    ("pic", "jpg jpeg png gif webp bmp tif tiff heic raw cr2 cr3 nef arw dng psd svg ico avif"),
    ("doc", "pdf doc docx xls xlsx ppt pptx txt rtf odt ods odp csv md epub"),
    ("zip", "zip rar 7z tar tgz gz xz bz2 zst iso cab img vhd vhdx dmg xip sparseimage"),
    ("exe", "exe msi msix msixbundle appx bat cmd ps1 com scr pkg mpkg command"),
];

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Splits at spaces and |, except inside quotes.
fn words(text: &str) -> Vec<String> {
    let (mut all, mut word, mut quoted) = (vec![], String::new(), false);
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        if !quoted && (c.is_whitespace() || c == '|') {
            all.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            if c == '|' {
                all.push("|".into());
            }
        } else {
            word.push(c);
        }
    }
    all.extend((!word.is_empty()).then_some(word));
    all
}

impl Query {
    /// The error is a hint for the person typing.
    pub fn read(text: &str, now: u64) -> Result<Query, String> {
        let mut query = Query::default();
        let mut or = false;
        let mut named = false;
        let mut only = None;
        for word in words(text) {
            if word == "|" {
                or = true;
                continue;
            }
            let (not, word) = match word.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, word.as_str()),
            };
            // Nothing to go on yet, as in "size:" before the number.
            let Some(test) = query.test(word, now)? else { continue };
            match test {
                Test::Folder(yes) if yes != not => only = Some(true),
                Test::Folder(_) => only = Some(false),
                Test::Name(_) | Test::Pattern(_) | Test::Path(_) | Test::Tag(_) => named = true,
                _ => {}
            }
            let term = Term { not, test };
            match query.groups.last_mut() {
                Some(group) if or => group.push(term),
                _ => query.groups.push(vec![term]),
            }
            or = false;
        }
        query.folders = only.unwrap_or(named);
        Ok(query)
    }

    fn test(&mut self, word: &str, now: u64) -> Result<Option<Test>, String> {
        let clean = |s: &str| s.replace('"', "").to_lowercase();
        if !word.starts_with('"')
            && let Some((key, value)) = word.split_once(':')
        {
            let key = key.to_lowercase();
            let value = clean(value);
            if let Some((_, endings)) = TYPES.iter().find(|(name, _)| *name == key) {
                return Ok(Some(Test::Endings(endings.split(' ').map(String::from).collect())));
            }
            let empty = value.is_empty();
            match key.as_str() {
                "file" | "files" => return Ok(Some(Test::Folder(false))),
                "folder" | "folders" => return Ok(Some(Test::Folder(true))),
                "ext" | "size" | "dm" | "old" | "path" if empty => return Ok(None),
                "ext" => {
                    let endings = value.split([';', ',']).map(|e| e.trim_start_matches('.').to_string());
                    return Ok(Some(Test::Endings(endings.collect())));
                }
                "path" => return Ok(Some(self.path(value))),
                // On its own it means anything with a tag.
                "tag" | "tags" => {
                    self.tags.push((value, HashSet::new()));
                    return Ok(Some(Test::Tag(self.tags.len() - 1)));
                }
                "size" => {
                    return range(&value, size)
                        .map(|r| r.map(|(a, b)| Test::Size(a, b)))
                        .ok_or("Write sizes like size:>1gb or size:10mb..50mb.".into());
                }
                "dm" => {
                    let days = match value.as_str() {
                        "today" => Some(1),
                        "week" => Some(7),
                        "month" => Some(30),
                        "year" => Some(365),
                        _ => None,
                    };
                    if let Some(days) = days {
                        return Ok(Some(Test::Time(now.saturating_sub(days * DAY) as u32, u32::MAX)));
                    }
                    return range(&value, date)
                        .map(|r| r.map(|(a, b)| Test::Time(a.min(u32::MAX as u64) as u32, b.min(u32::MAX as u64) as u32)))
                        .ok_or("Write dates like dm:week, dm:2024 or dm:<2023-06.".into());
                }
                "old" => {
                    let unit = match value.chars().last() {
                        Some('d') => 1,
                        Some('w') => 7,
                        Some('m') => 30,
                        Some('y') => 365,
                        Some(c) if c.is_ascii_digit() => return Ok(None),
                        _ => 0,
                    };
                    let number: Option<u64> = value[..value.len() - value.chars().last().map_or(0, char::len_utf8)].parse().ok();
                    return match number {
                        Some(n) if unit > 0 => {
                            let before = now.saturating_sub(n.saturating_mul(unit * DAY));
                            // 0 means the drive doesn't say.
                            Ok(Some(Test::Time(1, before as u32)))
                        }
                        _ => Err("Write ages like old:6m or old:2y.".into()),
                    };
                }
                _ => {}
            }
        }
        let text = clean(word);
        Ok(if text.is_empty() {
            None
        } else if text.contains(SEP) {
            Some(self.path(text))
        } else if text.contains(['*', '?']) {
            Some(Test::Pattern(text.chars().collect()))
        } else {
            Some(Test::Name(text))
        })
    }

    /// Looks up which paths have the tags that were asked for.
    pub fn tagged(mut self, all: &Tags) -> Query {
        for (part, paths) in &mut self.tags {
            paths.extend(all.paths(part).cloned());
        }
        self
    }

    fn path(&mut self, part: String) -> Test {
        self.paths.push(part);
        Test::Path(self.paths.len() - 1)
    }

    fn matches(&self, index: &Index, around: &[Vec<u8>], tagged: &[HashSet<usize>], i: usize) -> bool {
        if index.gone(i) || (index.folder(i) && !self.folders) {
            return false;
        }
        self.groups.iter().all(|group| {
            group.iter().any(|term| {
                term.not
                    != match &term.test {
                        Test::Name(part) => index.lower(i).contains(part.as_str()),
                        Test::Pattern(pattern) => like(pattern, index.lower(i)),
                        Test::Path(n) => in_path(index, &self.paths[*n], &around[*n], i),
                        Test::Endings(endings) => index
                            .lower(i)
                            .rsplit_once('.')
                            .is_some_and(|(_, e)| !index.folder(i) && endings.iter().any(|x| x == e)),
                        Test::Size(from, to) => (*from..=*to).contains(&index.size(i)),
                        Test::Time(from, to) => (*from..=*to).contains(&index.time(i)),
                        Test::Folder(yes) => index.folder(i) == *yes,
                        Test::Tag(n) => tagged[*n].contains(&i),
                    }
            })
        })
    }

    /// The numbers of everything that matches, in order.
    pub fn find(&self, index: &Index) -> Vec<u32> {
        const STEP: usize = 16 << 10;
        let around: Vec<Vec<u8>> = self.paths.iter().map(|part| folders_with(index, part)).collect();
        let tagged: Vec<HashSet<usize>> = self
            .tags
            .iter()
            .map(|(_, paths)| {
                let numbers = if paths.is_empty() { Default::default() } else { index.numbers(paths) };
                // It gives the folders on the way there, too.
                numbers.into_iter().filter(|(path, _)| paths.contains(path)).map(|(_, i)| i).collect()
            })
            .collect();
        // A word that has to be in the name leaves little else to look at.
        let word = self
            .groups
            .iter()
            .filter_map(|group| match &group[..] {
                [Term { not: false, test: Test::Name(part) }] => Some(part),
                _ => None,
            })
            .max_by_key(|part| part.len())
            .map(|part| Finder::new(part.as_str()));
        let found: Vec<Vec<u32>> = (0..index.len().div_ceil(STEP))
            .into_par_iter()
            .map(|n| {
                let range = (n * STEP).max(1)..((n + 1) * STEP).min(index.len());
                let mut found = vec![];
                let mut look = |i: usize| {
                    if self.matches(index, &around, &tagged, i) {
                        found.push(i as u32);
                    }
                };
                match &word {
                    Some(word) => index.containing(word, range, look),
                    None => range.for_each(&mut look),
                }
                found
            })
            .collect();
        found.concat()
    }
}

/// The full path of the folder has the text in it.
const HOLDS: u8 = 1;
/// It ends in what comes before the last \ of the text.
const LEADS: u8 = 2;

/// Looks at the paths of folders only. What is in them follows from that.
fn folders_with(index: &Index, part: &str) -> Vec<u8> {
    let before = part.rsplit_once(SEP).map(|(before, _)| before);
    (0..index.len())
        .into_par_iter()
        .map(|i| {
            if !index.folder(i) || index.gone(i) {
                return 0;
            }
            let path = index.lower_path(i);
            let holds = if path.contains(part) { HOLDS } else { 0 };
            holds | if before.is_some_and(|b| path.ends_with(b)) { LEADS } else { 0 }
        })
        .collect()
}

fn in_path(index: &Index, part: &str, folders: &[u8], i: usize) -> bool {
    if index.folder(i) {
        return folders[i] & HOLDS != 0;
    }
    let around = folders[index.parent(i)];
    around & HOLDS != 0
        || match part.rsplit_once(SEP) {
            Some((_, start)) => around & LEADS != 0 && index.lower(i).starts_with(start),
            None => index.lower(i).contains(part),
        }
}

/// `>5`, `>=5`, `<5`, `5..9` or just `5`. `read` gives the first and last
/// value a piece of text stands for. The outer `None` means it made no sense,
/// the inner one that it isn't finished.
fn range(text: &str, read: impl Fn(&str) -> Option<(u64, u64)>) -> Option<Option<(u64, u64)>> {
    if let Some((from, to)) = text.split_once("..") {
        let from = if from.is_empty() { 0 } else { read(from)?.0 };
        let to = if to.is_empty() { u64::MAX } else { read(to)?.1 };
        return Some(Some((from, to)));
    }
    let number = text.trim_start_matches(['<', '>', '=']);
    if number.is_empty() {
        return Some(None);
    }
    let (first, last) = read(number)?;
    Some(Some(match &text[..text.len() - number.len()] {
        ">" => (last.saturating_add(1), u64::MAX),
        ">=" => (first, u64::MAX),
        "<" => (0, first.saturating_sub(1)),
        "<=" => (0, last),
        "" | "=" => (first, last),
        _ => return None,
    }))
}

fn size(text: &str) -> Option<(u64, u64)> {
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let number: f64 = text[..split].parse().ok()?;
    let unit = match &text[split..] {
        "" | "b" => 1u64,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    let bytes = (number * unit as f64) as u64;
    // "size:5mb" means about that, as nothing is ever exactly 5 MB.
    let last = if unit == 1 { bytes } else { bytes.saturating_add(unit - 1) };
    Some((bytes, last))
}

/// `2024`, `2024-06` or `2024-06-15`, as the first and last second of it.
fn date(text: &str) -> Option<(u64, u64)> {
    let parts: Vec<u64> = text.split(['-', '/']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (year, month, day) = match parts[..] {
        [y] => (y, None, None),
        [y, m] => (y, Some(m), None),
        [y, m, d] => (y, Some(m), Some(d)),
        _ => return None,
    };
    if !(1970..=2105).contains(&year) || month.is_some_and(|m| !(1..=12).contains(&m)) || day.is_some_and(|d| !(1..=31).contains(&d)) {
        return None;
    }
    let first = since_1970(year, month.unwrap_or(1), day.unwrap_or(1));
    let next = match (month, day) {
        (Some(_), Some(_)) => first + 1,
        (Some(m), None) if m < 12 => since_1970(year, m + 1, 1),
        _ => since_1970(year + 1, 1, 1),
    };
    Some((first * DAY, next * DAY - 1))
}

/// Days from 1 January 1970.
fn since_1970(year: u64, month: u64, day: u64) -> u64 {
    // Counting years from March puts the leap day at the end.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468
}

/// A moment as `2024-06-15 09:30`.
pub fn written(time: u32) -> String {
    if time == 0 {
        return String::new();
    }
    let (days, rest) = (time as u64 / DAY, time as u64 % DAY);
    let year = (1970..).find(|y| since_1970(y + 1, 1, 1) > days).unwrap_or(1970);
    let month = (1..=12).rev().find(|m| since_1970(year, *m, 1) <= days).unwrap_or(1);
    let day = days - since_1970(year, month, 1) + 1;
    format!("{year}-{month:02}-{day:02} {:02}:{:02}", rest / 3600, rest / 60 % 60)
}

/// `*` stands for any letters and `?` for one.
fn like(pattern: &[char], name: &str) -> bool {
    if name.is_ascii() {
        return fits(pattern, name.len(), |i| name.as_bytes()[i] as char);
    }
    let name: Vec<char> = name.chars().collect();
    fits(pattern, name.len(), |i| name[i])
}

fn fits(pattern: &[char], length: usize, name: impl Fn(usize) -> char) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < length {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name(n)) {
            p += 1;
            n += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            n = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Name,
    Size,
    Date,
}

/// Puts the first `most` in order at the front and drops the rest.
/// Each hit is the number of its index and its number in there.
pub fn first(indexes: &[&Index], hits: &mut Vec<(u8, u32)>, order: Order, back: bool, most: usize) {
    let at = |h: &(u8, u32)| (indexes[h.0 as usize], h.1 as usize);
    let by = |a: &(u8, u32), b: &(u8, u32)| {
        let ((x, i), (y, j)) = (at(a), at(b));
        let way = match order {
            Order::Name => x.lower(i).cmp(y.lower(j)),
            Order::Size => x.size(i).cmp(&y.size(j)),
            Order::Date => x.time(i).cmp(&y.time(j)),
        };
        // The same size or day goes by name, whichever way round.
        let names = || if order == Order::Name { Ordering::Equal } else { x.lower(i).cmp(y.lower(j)) };
        if back { way.reverse() } else { way }.then_with(names).then_with(|| a.cmp(b))
    };
    // What is among the first of all is among the first of its part, too.
    const PART: usize = 32 << 10;
    if most > 0 && most < PART && hits.len() > PART {
        *hits = hits
            .par_chunks_mut(PART)
            .flat_map_iter(|part| {
                if part.len() > most {
                    part.select_nth_unstable_by(most - 1, by);
                }
                part[..most.min(part.len())].iter().copied()
            })
            .collect();
    }
    hits.par_sort_unstable_by(by);
    if most > 0 {
        hits.truncate(most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::MAIN_SEPARATOR_STR;
    use crate::index::made_up;

    const NOW: u64 = 1_800_000_000;

    fn index() -> Index {
        let when = |days: u64| (NOW - days * DAY) as u32;
        made_up("C:", &[
            (0, "Holiday Videos", 0, when(3), true),
            (0, "notes.txt", 10, when(400), false),
            (1, "Beach.MP4", 3 << 30, when(2), false),
            (1, "Beach 2.mkv", 5 << 20, when(800), false),
            (1, "été.jpg", 2 << 20, when(10), false),
            (1, "More", 0, when(3), true),
        ])
    }

    fn find(text: &str) -> String {
        let index = index();
        let query = Query::read(text, NOW).unwrap();
        let mut hits: Vec<_> = query.find(&index).into_iter().map(|i| (0, i)).collect();
        first(&[&index], &mut hits, Order::Name, false, 100);
        hits.iter().map(|h| index.name(h.1 as usize)).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn finds_what_was_meant() {
        for (text, expected) in [
            ("beach", "Beach 2.mkv, Beach.MP4"),
            ("BEACH !2", "Beach.MP4"),
            ("video:", "Beach 2.mkv, Beach.MP4"),
            ("videos", "Holiday Videos"),
            ("\"beach 2\"", "Beach 2.mkv"),
            ("notes|été", "notes.txt, été.jpg"),
            ("notes | ÉTÉ", "notes.txt, été.jpg"),
            ("*.mp4", "Beach.MP4"),
            ("b*?.mkv", "Beach 2.mkv"),
            ("ext:mkv;.jpg", "Beach 2.mkv, été.jpg"),
            ("size:>1gb", "Beach.MP4"),
            ("size:5mb", "Beach 2.mkv"),
            ("size:1mb..6mb", "Beach 2.mkv, été.jpg"),
            ("dm:week", "Beach.MP4"),
            ("old:1y", "Beach 2.mkv, notes.txt"),
            ("folder:", "Holiday Videos, More"),
            ("!file:", "Holiday Videos, More"),
            ("path:videos folder:", "Holiday Videos, More"),
            ("videos\\m", "More"),
            ("videos\\", "Beach 2.mkv, Beach.MP4, More, été.jpg"),
            ("c:\\holiday videos\\beach", "Beach 2.mkv, Beach.MP4"),
            ("path:c:\\n", "notes.txt"),
            ("path:o", "Beach 2.mkv, Beach.MP4, Holiday Videos, More, notes.txt, été.jpg"),
            ("path:holiday beach", "Beach 2.mkv, Beach.MP4"),
            ("videos\\été", "été.jpg"),
            ("size:", "Beach 2.mkv, Beach.MP4, notes.txt, été.jpg"),
            ("nothing", ""),
            ("dm:2025..2026-12", "Beach 2.mkv, Beach.MP4, notes.txt, été.jpg"),
        ] {
            // The last one depends on NOW being in January 2027.
            let expected = if text.starts_with("dm:2025") { "notes.txt" } else { expected };
            let text = text.replace('\\', MAIN_SEPARATOR_STR);
            assert_eq!(find(&text), expected, "{text}");
        }
        assert!(Query::read("size:>lots", NOW).is_err());
        assert!(Query::read("dm:<2023-15", NOW).is_err());
        assert!(Query::read("old:x", NOW).is_err());
        assert!(Query::read("old:é", NOW).is_err());
        for odd in ["|", "!", "\"", "!!", "* *", "size:..", "size:>", "ext:", "::", "old:5", "size:99999999999tb", "dm:>=2024-01-31", "|||a"] {
            let _ = Query::read(odd, NOW).map(|q| q.find(&index()));
        }
    }

    #[test]
    fn tags_are_found() {
        let index = index();
        let mut tags = Tags::default();
        let mut put = |path: &str, word: &str| tags.put(&path.replace('\\', MAIN_SEPARATOR_STR), word);
        put(r"C:\Holiday Videos\BEACH.mp4", "Keep");
        put(r"C:\Holiday Videos\More", "Check later");
        put(r"C:\notes.txt", "keep");
        put(r"C:\Not here", "Keep");
        for (text, expected) in [
            ("tag:keep", "Beach.MP4, notes.txt"),
            ("tag:keep size:>1gb", "Beach.MP4"),
            ("tag:", "Beach.MP4, More, notes.txt"),
            ("tag:\"check later\"", "More"),
            ("tag:nothing", ""),
            ("!tag: ext:mkv", "Beach 2.mkv"),
        ] {
            let query = Query::read(text, NOW).unwrap().tagged(&tags);
            let mut hits: Vec<_> = query.find(&index).into_iter().map(|i| (0, i)).collect();
            first(&[&index], &mut hits, Order::Name, false, 100);
            let names: Vec<_> = hits.iter().map(|h| index.name(h.1 as usize)).collect();
            assert_eq!(names.join(", "), expected, "{text}");
        }
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(since_1970(1970, 1, 1), 0);
        assert_eq!(since_1970(2000, 3, 1), 11_017);
        assert_eq!(date("2024-02"), Some((1_706_745_600, 1_709_251_199)));
        assert_eq!(written(1_709_251_199), "2024-02-29 23:59");
        assert_eq!(written(1_767_225_600), "2026-01-01 00:00");
        assert_eq!(date("2026"), Some((1_767_225_600, 1_798_761_599)));
    }

    #[test]
    fn order_and_limit() {
        let index = index();
        let mut hits: Vec<_> = Query::read("", NOW).unwrap().find(&index).into_iter().map(|i| (0, i)).collect();
        assert_eq!(hits.len(), 4);
        first(&[&index], &mut hits, Order::Size, true, 2);
        let names: Vec<_> = hits.iter().map(|h| index.name(h.1 as usize)).collect();
        assert_eq!(names, ["Beach.MP4", "Beach 2.mkv"]);
    }
}
