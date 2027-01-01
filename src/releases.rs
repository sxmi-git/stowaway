//! Which version this is, and whether GitHub has a newer one. Asking it is up
//! to `update`, which each system has its own of.

use crate::guard;
use crate::update::Release;
use serde::{Deserialize, Serialize};
use std::path::Path;

const DAY: u64 = 86400;
const HOUR: u64 = 3600;
const ASKED: &str = "updates.json";

pub type Version = [u32; 3];

/// Reads `1.2.3` or `v1.2.3`.
pub fn version(text: &str) -> Option<Version> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

pub fn written(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

pub fn mine() -> Version {
    version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

/// When GitHub was last asked, and what it said.
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
#[serde(default)]
pub struct Asked {
    time: u64,
    /// When it last didn't work out.
    failed: u64,
    version: Version,
    /// The version that the person has heard about.
    told: Version,
}

impl Asked {
    pub fn load(data: &Path) -> Asked {
        guard::read(&data.join(ASKED), 4096).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    fn save(&self, data: &Path) {
        let _ = guard::as_user(|| guard::write(&data.join(ASKED), &serde_json::to_vec(self).unwrap_or_default()));
    }

    /// Without an answer, not again and again.
    fn long_ago(&self) -> bool {
        let now = crate::query::now();
        now.abs_diff(self.time) >= DAY && now.abs_diff(self.failed) >= HOUR
    }

    /// Without a version, GitHub couldn't be asked.
    fn after(self, version: Option<Version>, now: bool) -> Asked {
        let time = crate::query::now();
        match version {
            // Whoever asks sees the answer.
            Some(version) => Asked { time, failed: 0, version, told: if now { version } else { self.told } },
            None => Asked { failed: time, ..self },
        }
    }

    pub fn newer(&self) -> Option<Version> {
        Some(self.version).filter(|v| *v > mine())
    }
}

/// Looks for a newer version and remembers the answer: at once if somebody is
/// waiting for it, and otherwise once a day. Nothing if it wasn't time yet.
pub fn look(data: &Path, now: bool) -> Option<Result<Release, String>> {
    let asked = Asked::load(data);
    if !now && !asked.long_ago() {
        return None;
    }
    let release = crate::update::newest(now);
    // Again, because that can take a while.
    Asked::load(data).after(release.as_ref().ok().map(|r| r.version), now).save(data);
    Some(release)
}

/// A newer version that nobody has been told about, only once for each.
#[cfg(any(windows, test))]
pub fn to_mention(data: &Path) -> Option<Version> {
    let asked = Asked::load(data);
    let version = asked.newer().filter(|version| *version != asked.told)?;
    Asked { told: version, ..asked }.save(data);
    Some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(version("v1.2.3"), Some([1, 2, 3]));
        assert!(version("1.10.0") > version("1.9.9"));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "-1.2.3", "1.2.99999999999"] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert!(mine() >= [0, 3, 0]);
        assert_eq!(written(mine()), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn each_newer_version_is_mentioned_once() {
        let folder = std::env::temp_dir().join("stowaway-mention-test");
        std::fs::create_dir_all(&folder).unwrap();
        let hears = |version: Version| {
            Asked { version, ..Asked::load(&folder) }.save(&folder);
            to_mention(&folder)
        };
        let [a, b, c] = mine();
        assert_eq!(hears([a, b, c]), None);
        let (next, after) = ([a, b, c + 1], [a, b + 1, 0]);
        assert_eq!((hears(next), hears(next), to_mention(&folder)), (Some(next), None, None));
        assert_eq!((hears(after), hears(after)), (Some(after), None));
        // Once it is installed there is nothing to say.
        assert_eq!(hears(mine()), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failed_question_waits_an_hour() {
        let never = Asked::default();
        assert!(never.long_ago());
        let failed = Asked { version: [9, 0, 0], ..never }.after(None, false);
        assert!(!failed.long_ago() && failed.version == [9, 0, 0]);
        assert!(Asked { failed: failed.failed - HOUR, ..failed }.long_ago());
        let answered = failed.after(Some([9, 1, 0]), false);
        assert!(!answered.long_ago() && answered.version == [9, 1, 0] && answered.told == [0; 3]);
        assert!(!Asked { time: answered.time - HOUR, ..answered }.long_ago());
        assert!(Asked { time: answered.time - DAY, ..answered }.long_ago());
        // From a version that didn't write that down.
        assert!(serde_json::from_str::<Asked>(r#"{"time":5,"version":[1,2,3],"told":[0,0,0]}"#).is_ok_and(|a| a.time == 5));
    }
}
