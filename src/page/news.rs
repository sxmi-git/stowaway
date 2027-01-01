//! Newer versions: a panel on the start page and in Settings, and a dot in the
//! menu. The program does the asking, downloading and installing.

use super::bits::*;
use super::told::Told;
use super::{Page, icons};
use crate::app::Ask;
use crate::ui::el::{El, col, text};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Doing {
    #[default]
    Nothing,
    Asking,
    Getting,
    /// The setup takes over.
    Ready,
}

#[derive(Default)]
pub struct News {
    /// The newer version, if there is one, and what is new in it.
    version: String,
    notes: String,
    problem: String,
    asked: bool,
    pub at: Doing,
    pub got: u64,
    pub size: u64,
}

impl News {
    pub fn is_out(&self) -> bool {
        !self.version.is_empty()
    }
}

/// What a release says about itself is written for its page on GitHub.
fn plainly(notes: &str) -> String {
    let mut out = String::new();
    for line in notes.lines() {
        let line = line.trim();
        let line = line.strip_prefix("- ").or(line.strip_prefix("* ")).or(line.strip_prefix("+ ")).unwrap_or(line);
        let line: String = line.chars().filter(|c| !"*_`>\r".contains(*c)).collect();
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out += line;
        if !line.ends_with(['.', '!', '?', ':']) {
            out.push('.');
        }
    }
    if out.chars().count() > 220 {
        let short: String = out.chars().take(220).collect();
        return format!("{}…", short.rsplit_once(' ').map_or(short.as_str(), |cut| cut.0));
    }
    out
}

impl Page {
    pub(super) fn got_news(&mut self, told: Told) {
        let news = &mut self.news;
        match told {
            Told::Update { version, notes, problem, asked } => {
                if matches!(news.at, Doing::Getting | Doing::Ready) {
                    return;
                }
                let asked = asked == Some(true);
                if asked {
                    news.at = Doing::Nothing;
                }
                news.asked |= asked && problem.is_none();
                match problem {
                    Some(problem) => news.problem = problem,
                    None => {
                        let version = version.unwrap_or_default();
                        // The notes don't come along every time.
                        if notes.is_some() || version != news.version {
                            news.notes = plainly(&notes.unwrap_or_default());
                        }
                        news.version = version;
                        if asked {
                            news.problem.clear();
                        }
                    }
                }
            }
            Told::Updating { ready: Some(true), .. } => news.at = Doing::Ready,
            Told::Updating { size, .. } => (news.at, news.size, news.got) = (Doing::Getting, size.unwrap_or(0), 0),
            Told::Updated { version, problem } => {
                news.at = Doing::Nothing;
                news.problem = problem.unwrap_or_default();
                // Only seen if this copy isn't the one that was replaced.
                if let Some(version) = version {
                    news.version.clear();
                    news.problem = format!("Stowaway {version} is installed. Open that one from the Start menu.");
                }
            }
            _ => {}
        }
    }

    /// Gets the newer version and installs it. Windows asks before anything is
    /// replaced. On a Mac this opens the page where it is.
    pub fn install_update(&mut self) {
        if cfg!(target_os = "macos") {
            return self.ask(Ask::Update);
        }
        if self.news.at == Doing::Nothing {
            (self.news.at, self.news.problem) = (Doing::Asking, String::new());
            self.ask(Ask::Update);
            self.ui.stale();
        }
    }

    /// Nothing if there is no news and it doesn't have to be there.
    pub(super) fn news_panel(&mut self, always: bool) -> Option<El> {
        let news = &self.news;
        if !always && !news.is_out() {
            return None;
        }
        let mine = env!("CARGO_PKG_VERSION");
        let title = if news.is_out() { format!("Stowaway {} is out", news.version) } else { format!("This is Stowaway {mine}") };
        let mut line = news.problem.clone();
        let (at, out, failed) = (news.at, news.is_out(), !news.problem.is_empty());
        let button = match at {
            Doing::Getting => {
                line = format!("Downloading, {} of {}.", size(news.got), size(news.size));
                Some(self.button("stop update", Look::Plain, None, "Stop").press(|page| page.ask(Ask::Stop)))
            }
            Doing::Ready => {
                line = "Windows asks for permission next. Then Stowaway closes and the new one opens.".into();
                None
            }
            Doing::Asking => {
                line = "Asking GitHub.".into();
                None
            }
            Doing::Nothing if out => {
                if line.is_empty() {
                    line = if news.notes.is_empty() { format!("You have {mine}.") } else { news.notes.clone() };
                }
                Some(self.button("update", Look::Main, Some(icons::DOWN), if failed { "Try again" } else { here!("Update", "Download") }).press(Page::install_update))
            }
            Doing::Nothing => {
                if line.is_empty() && news.asked {
                    line = "There is no newer version.".into();
                }
                Some(self.button("check", Look::Plain, None, "Check now").press(|page| {
                    (page.news.at, page.news.problem) = (Doing::Asking, String::new());
                    page.ask(Ask::Check { now: true });
                    page.ui.stale();
                }))
            }
        };
        let c = self.ui.c;
        let line = (!line.is_empty()).then(|| p(line, c.soft));
        let ticks = always.then(|| {
            let looks = self.settings.updates;
            let look = self.tick("updates", looks, "Look for a new version on GitHub once a day", |page, on| page.keep(|s| s.updates = on));
            let notify = self.settings.notify;
            let looks = looks && cfg!(windows);
            let tell = looks.then(|| {
                self.tick("notify", notify, "Show a notification when there is one. Press it to install", |page, on| page.keep(|s| s.notify = on))
            });
            let note = (looks && notify).then(|| text("It can come while Stowaway is open, or waiting beside the clock.", SMALL, c.soft).margins(3.0, 0.0, 0.0, 25.0));
            col((look, tell, note))
        });
        let el = wide(col((text(title, H2, c.ink), line, ticks)), button, &c);
        Some(if always { el } else { el.left_strip(4.0, c.press) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_read_as_sentences() {
        assert_eq!(plainly("## New\r\n\n- **Faster** scans\n* `Tags` for files.\nDone!"), "Faster scans. Tags for files. Done!");
        assert_eq!(plainly(""), "");
        let long = plainly(&"word ".repeat(80));
        assert!(long.ends_with("word…") && long.chars().count() <= 221, "{long}");
    }
}
