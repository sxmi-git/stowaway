//! What somebody chose in Settings, in one small file on this PC.

use crate::guard;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    /// How something shows what is in it.
    pub inside: Inside,
    pub colour: Colour,
    pub finish: Finish,
    /// The colours of the stack, and those that somebody has made for it: for
    /// what is safe, their call, to be left alone and not explained.
    pub paint: Paint,
    pub own: Option<[u32; 4]>,
    pub motion: Motion,
    /// Always ask Windows for administrator rights to scan with.
    pub admin: bool,
    /// Keep what was on each drive, so that the next scan is quicker.
    pub remember: bool,
    /// Look for a new version once a day.
    pub updates: bool,
    /// Say so with a notification when there is one.
    pub notify: bool,
    /// The drive to scan as soon as the window opens.
    pub first: Option<char>,
    /// Say when a drive is almost full, while waiting beside the clock.
    pub full: bool,
    /// How much of the page the folder tree gets, the map having the rest: from
    /// 0 to 1. And how wide the list of file types is.
    pub split: f32,
    pub types: f32,
}

/// Unless somebody has made them larger or smaller.
pub const SPLIT: f32 = 0.48;
pub const TYPES: f32 = 250.0;

impl Settings {
    pub fn load(data: &Path) -> Settings {
        guard::read(&data.join("settings.json"), 64 << 10).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, data: &Path) {
        let text = serde_json::to_string(self).unwrap_or_default();
        let _ = guard::as_user(|| guard::write(&data.join("settings.json"), text.as_bytes()));
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            look: Look::default(),
            inside: Inside::default(),
            colour: Colour::default(),
            finish: Finish::default(),
            paint: Paint::default(),
            own: None,
            motion: Motion::default(),
            admin: false,
            remember: true,
            updates: true,
            notify: true,
            first: None,
            full: true,
            split: SPLIT,
            types: TYPES,
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Explained,
    Tree,
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Inside {
    /// As another stack.
    #[default]
    Stack,
    List,
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    #[default]
    Windows,
    Light,
    Dark,
}

/// What the window looks to be made of.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Finish {
    #[default]
    Slate,
    /// Glass, with what is behind the window shining through.
    Frosted,
}

/// The colours of the stack.
#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Paint {
    #[default]
    Slate,
    Vivid,
    Pastel,
    Minerals,
    /// Easy to tell apart.
    Apart,
    /// Made by whoever uses it.
    Own,
}

/// Whether things on the page move.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Windows,
    On,
    Off,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_before_still_count() {
        let data = std::env::temp_dir().join(format!("stowaway-settings-{}", std::process::id()));
        // From before there was a choice of how things open.
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("settings.json"), r#"{"look":"tree","motion":"off","admin":true,"remember":false,"updates":true}"#).unwrap();
        let settings = Settings::load(&data);
        assert!(settings.admin && matches!(settings.inside, Inside::Stack) && matches!(settings.finish, Finish::Slate));
        assert!(settings.paint == Paint::Slate && settings.own.is_none());
        Settings { inside: Inside::List, paint: Paint::Own, own: Some([1, 2, 0xff_ffff, 4]), ..settings }.save(&data);
        let settings = Settings::load(&data);
        assert!(settings.admin && !settings.remember && matches!(settings.look, Look::Tree) && matches!(settings.motion, Motion::Off));
        assert!(matches!(settings.inside, Inside::List) && settings.split == SPLIT);
        assert!(settings.paint == Paint::Own && settings.own == Some([1, 2, 0xff_ffff, 4]));
        std::fs::remove_dir_all(&data).unwrap();
    }
}
