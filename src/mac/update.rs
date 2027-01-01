//! Looks for a newer version of this project on GitHub, the only part of
//! Stowaway that uses the internet.
//!
//! The `curl` that comes with macOS does the talking, and nothing about the
//! Mac is sent. Getting the new version is left to the person: Stowaway opens
//! its page.

pub use crate::releases::*;
use serde::Deserialize;
use std::process::Command;

const NEWEST: &str = "https://api.github.com/repos/sxmi-git/stowaway/releases/latest";
/// Where people can get it.
pub const PAGE: &str = "https://github.com/sxmi-git/stowaway/releases/latest";

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// What its page says is new. Plain text as far as we are concerned.
    pub notes: String,
    pub size: u64,
}

/// Asks what the newest version is.
pub fn newest(_: bool) -> Result<Release, String> {
    let lost = "GitHub can't be reached. Check your connection and try again.";
    // The first word keeps it from reading settings that somebody made for it.
    let how = ["-q", "--silent", "--proto", "=https", "--max-time", "30", "--max-filesize", "2000000", "--user-agent", "Stowaway"];
    let asked = Command::new("/usr/bin/curl").args(how).args(["--write-out", "\n%{http_code}", NEWEST]).output();
    let answer = asked.ok().filter(|answer| answer.status.success()).ok_or(lost)?.stdout;
    let end = answer.iter().rposition(|b| *b == b'\n').ok_or(lost)?;
    match &answer[end + 1..] {
        b"200" => read(&answer[..end]).ok_or_else(|| "The newest version isn't there for Macs yet. Try again later.".into()),
        b"403" | b"429" => Err("GitHub has had too many questions from your connection. Try again in an hour.".into()),
        status => Err(format!("GitHub can't answer right now ({}). Try again later.", String::from_utf8_lossy(status))),
    }
}

/// Picks the one for Macs out of what GitHub says about a release.
fn read(answer: &[u8]) -> Option<Release> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
    }
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        body: Option<String>,
        assets: Vec<Asset>,
    }
    let answer: Answer = serde_json::from_slice(answer).ok()?;
    let ours = answer.assets.into_iter().find(|a| a.name.to_lowercase().ends_with(".dmg"))?;
    Some(Release {
        version: version(&answer.tag_name)?,
        notes: answer.body.unwrap_or_default().chars().take(2000).collect(),
        size: ours.size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_one_for_macs() {
        let answer = |tag: &str, name: &str| {
            let assets = [("Stowaway-Setup-9.0.0.exe", 5), (name, 7)].map(|(name, size)| serde_json::json!({ "name": name, "size": size }));
            read(serde_json::json!({ "tag_name": tag, "body": "New things", "assets": assets }).to_string().as_bytes())
        };
        assert_eq!(answer("v9.0.0", "Stowaway-9.0.0.dmg"), Some(Release { version: [9, 0, 0], notes: "New things".into(), size: 7 }));
        assert_eq!(answer("v9.0.0", "Stowaway.zip"), None);
        assert_eq!(answer("soon", "Stowaway-9.0.0.dmg"), None);
        assert_eq!(read(b"{}"), None);
    }
}
