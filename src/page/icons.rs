//! Line icons on a 20 by 20 grid.

pub const AGAIN: &str = "M16 10a6 6 0 1 1-1.8-4.3M16.2 2.8v3.4h-3.4";
pub const BIN: &str = "M3 5h14M8 5V3h4v2M5 5l1 12h8l1-12M8.5 8.5v5M11.5 8.5v5";
pub const CLOSE: &str = "M5 5l10 10M15 5 5 15";
pub const COPIES: &str = "M7 7h10v10H7zM13 7V3H3v10h4";
pub const DOC: &str = "M5 2.5h7l3 3v12H5zM12 2.5v3h3M7.5 10h5M7.5 13h5";
pub const DOWN: &str = "M10 3v9M6.5 8.5 10 12l3.5-3.5M3 16.5h14";
pub const DRIVE: &str = "M3 11h14v5H3zM3 11l2-7h10l2 7M14 13.5h.01";
pub const EXPAND: &str = "M11.5 3.5h5v5M16.5 3.5 11.5 8.5M8.5 16.5h-5v-5M3.5 16.5l5-5";
pub const FOLDER: &str = "M2.5 4.5h5l2 2h8v9.5h-15z";
pub const GROW: &str = "M3 16.5h14M4.5 13.5l4-4 3 2.5 5-6M12.5 5.5h4.2v4.2";
pub const LAYERS: &str = "M10 3l7 3.5-7 3.5-7-3.5zM3 10l7 3.5 7-3.5M3 13.5 10 17l7-3.5";
pub const MOVE: &str = "M2.5 6h7l0 9h-7zM12.5 10.5h5M15 8l2.5 2.5L15 13";
pub const SEARCH: &str = "M8.5 3a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM12.5 12.5 17 17";
pub const SETTINGS: &str = "M3 6h8M15 6h2M3 14h2M9 14h8M13 4v4M7 12v4";
pub const REDUCE: &str = "M16.5 8.5h-5v-5M11.5 8.5l5-5M3.5 11.5h5v5M8.5 11.5l-5 5";
pub const SHIELD: &str = "M10 2.5l6 2.2v4.8c0 4-2.6 6.6-6 8-3.4-1.4-6-4-6-8V4.7z";
pub const SQUEEZE: &str = "M10 2v5M7.5 4.8 10 7.3l2.5-2.5M10 18v-5M7.5 15.2 10 12.7l2.5 2.5M3 10h14";
/// Small ones: a tick, and arrows for what opens or is in order.
pub const TICK: &str = "M4.5 10.5 8.5 14.5 15.5 6.5";

/// Those that explanations and tags ask for by name.
const NAMED: [(&str, &str); 28] = [
    ("app", "M3 4h14v12H3zM3 7.5h14M5.5 5.8h.01"),
    ("bin", BIN),
    ("case", "M3 6.5h14v10H3zM7.5 6.5V4h5v2.5M3 11h14"),
    ("chat", "M3 4h14v10H9l-4 3.5V14H3zM7 9h.01M10 9h.01M13 9h.01"),
    ("clock", "M10 2.5a7.5 7.5 0 1 0 0 15 7.5 7.5 0 0 0 0-15ZM10 6v4.3l2.8 1.7"),
    ("cloud", "M6 15.5a3.7 3.7 0 0 1-.5-7.3 4.6 4.6 0 0 1 9-.5 3.9 3.9 0 0 1-.5 7.8z"),
    ("code", "M7 6l-4 4 4 4M13 6l4 4-4 4"),
    ("copies", COPIES),
    ("doc", DOC),
    ("down", DOWN),
    ("drive", DRIVE),
    ("film", "M3 4h14v12H3zM7 4v12M13 4v12M3 8h4M3 12h4M13 8h4M13 12h4"),
    ("folder", FOLDER),
    (
        "game",
        "M6 6.5h8c2.5 0 4 2.3 4 5 0 3-2.4 3.8-4 1.7L12.9 12H7.1L6 13.2C4.4 15.3 2 14.5 2 11.5c0-2.7 1.5-5 4-5ZM6.5 8.3v2.4M5.3 9.5h2.4M13.3 8.8h.01M14.7 10.2h.01",
    ),
    ("layers", LAYERS),
    ("mail", "M2.5 4.5h15v11h-15zM2.5 5l7.5 6 7.5-6"),
    ("memory", "M5 5h10v10H5zM8 8h4v4H8zM8 2.5V5M12 2.5V5M8 15v2.5M12 15v2.5M2.5 8H5M2.5 12H5M15 8h2.5M15 12h2.5"),
    ("music", "M7 15V5l9-2v10M7 15a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM16 13a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z"),
    ("phone", "M6 2.5h8v15H6zM9 15h2"),
    ("photo", "M3 4h14v12H3zM3 13.5l4-4 4 4 2.5-2.5 3.5 3.5M13 7.5h.01"),
    ("pin", "M7 3h6l-1 5 2.5 3h-9L8 8zM10 11v6"),
    ("school", "M10 4 2.5 7.8 10 11.6l7.5-3.8zM5.5 9.5V14c2.5 1.9 6.5 1.9 9 0V9.5M17.5 7.8v4.7"),
    ("search", SEARCH),
    ("shield", SHIELD),
    ("squeeze", SQUEEZE),
    ("system", "M3 3h6v6H3zM11 3h6v6h-6zM3 11h6v6H3zM11 11h6v6h-6z"),
    ("temp", "M5 3h10M5 17h10M6 3v3l4 4 4-4V3M6 17v-3l4-4 4 4v3"),
    ("web", "M10 2.5a7.5 7.5 0 1 0 0 15 7.5 7.5 0 0 0 0-15ZM2.5 10h15M10 2.5c4.5 5 4.5 10 0 15M10 2.5c-4.5 5-4.5 10 0 15"),
];

/// A folder for a name that isn't known.
pub fn named(name: &str) -> &'static str {
    NAMED.iter().find(|(n, _)| *n == name).map_or(FOLDER, |(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_explanation_has_its_icon() {
        for explanation in crate::explain::load() {
            assert!(NAMED.iter().any(|(name, _)| *name == explanation.icon), "{}", explanation.icon);
        }
    }
}
