//! Background work visibility (5c), terminal-close notice (5b), handoff to `eva-d` Work (5a),
//! and `eva stop [ID]`.
//!
//! One rule: leaving never loses work, and nothing works on unseen.

use super::resume_list::now_secs;
use crate::Style;
use eva_agent::chats::{self, meta_of, short_id};
use eva_tui::{clip, Line, Role, Signs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// One-line notice shown at the top of `eva`, `eva resume`, and `eva sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Banner {
    /// `? N waits for your answer · <name> · eva resume <short>`
    Waiting { count: usize, name: String, short: String },
    /// `● N works on · <name> · <elapsed> · eva resume <short>`
    Working { count: usize, name: String, elapsed: String, short: String },
    /// `✓ finished while you were away · <name> · eva resume <short>`
    Finished { count: usize, name: String, short: String },
    /// `Stopped in the middle when the terminal closed · eva resume <short> goes on`
    CutOff { short: String },
}

impl Banner {
    /// Render as an `eva_tui::Line` (respects `Signs`, `NO_COLOR`, and `columns` width).
    pub(crate) fn line(&self, signs: Signs, columns: usize) -> Line {
        let sep = signs.write(" · ");
        let room = columns.saturating_sub(1);
        match self {
            Self::Waiting { count, name, short } => {
                let verb = if *count == 1 { "waits" } else { "wait" };
                let head = format!("{} {count} {verb} for your answer{sep}", signs.write(eva_tui::ASKS));
                Line::new()
                    .with(Role::Warn, &head)
                    .with(Role::Text, &clip(name, 28))
                    .with(Role::Dim, &sep)
                    .with(Role::Accent, &format!("eva resume {short}"))
                    .clip(room)
            }
            Self::Working { count, name, elapsed, short } => {
                let verb = if *count == 1 { "works" } else { "work" };
                let head = format!("{} {count} {verb} on{sep}", signs.write(eva_tui::DOT));
                let mut line = Line::new()
                    .with(Role::Accent, &head)
                    .with(Role::Text, &clip(name, 28));
                if !elapsed.is_empty() {
                    line = line.with(Role::Dim, &format!("{sep}{elapsed}"));
                }
                line.with(Role::Dim, &sep)
                    .with(Role::Accent, &format!("eva resume {short}"))
                    .clip(room)
            }
            Self::Finished { count, name, short } => {
                let head = if *count == 1 {
                    format!("{} finished while you were away{sep}", signs.write(eva_tui::DONE))
                } else {
                    format!("{} {count} finished while you were away{sep}", signs.write(eva_tui::DONE))
                };
                Line::new()
                    .with(Role::Ok, &head)
                    .with(Role::Text, &clip(name, 28))
                    .with(Role::Dim, &sep)
                    .with(Role::Accent, &format!("eva resume {short}"))
                    .clip(room)
            }
            Self::CutOff { short } => Line::new()
                .with(Role::Dim, &format!("Stopped in the middle when the terminal closed{sep}"))
                .with(Role::Accent, &format!("eva resume {short}"))
                .with(Role::Dim, " goes on")
                .clip(room),
        }
    }

    /// Render as a plain/ANSI string for CLI commands (`eva sessions`, `eva resume`).
    pub(crate) fn text(&self, style: &Style, signs: Signs) -> String {
        let sep = signs.write(" · ");
        match self {
            Self::Waiting { count, name, short } => {
                let verb = if *count == 1 { "waits" } else { "wait" };
                format!(
                    "{} {}{sep}{}",
                    style.yellow(&format!("{} {count} {verb} for your answer{sep}", signs.write(eva_tui::ASKS))),
                    clip(name, 28),
                    style.accent(&format!("eva resume {short}")),
                )
            }
            Self::Working { count, name, elapsed, short } => {
                let verb = if *count == 1 { "works" } else { "work" };
                let mid = if elapsed.is_empty() {
                    clip(name, 28)
                } else {
                    format!("{}{sep}{elapsed}", clip(name, 28))
                };
                format!(
                    "{} {mid}{sep}{}",
                    style.accent(&format!("{} {count} {verb} on{sep}", signs.write(eva_tui::DOT))),
                    style.accent(&format!("eva resume {short}")),
                )
            }
            Self::Finished { count, name, short } => {
                let head = if *count == 1 {
                    format!("{} finished while you were away{sep}", signs.write(eva_tui::DONE))
                } else {
                    format!("{} {count} finished while you were away{sep}", signs.write(eva_tui::DONE))
                };
                format!(
                    "{}{}{sep}{}",
                    style.green(&head),
                    clip(name, 28),
                    style.accent(&format!("eva resume {short}")),
                )
            }
            Self::CutOff { short } => format!(
                "{}{}{}",
                style.dim(&format!("Stopped in the middle when the terminal closed{sep}")),
                style.accent(&format!("eva resume {short}")),
                style.dim(" goes on"),
            ),
        }
    }
}

// ------------------------------------------------------------------------------------------------
// Tracking which finished background work the user has looked at
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SeenBackground {
    /// Map of session_id -> last updated_ms seen by the user (0 means unseen/tracked).
    seen: BTreeMap<String, u64>,
    /// Sessions explicitly sent to background by this terminal, with their handoff time (ms).
    backgrounded: BTreeMap<String, u64>,
}

fn seen_file(data: &Path) -> PathBuf {
    data.join("terminal").join("seen-background.json")
}

fn load_seen(data: &Path) -> SeenBackground {
    std::fs::read_to_string(seen_file(data))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_seen(data: &Path, state: &SeenBackground) {
    let _ = std::fs::create_dir_all(data.join("terminal"));
    if let Ok(json) = serde_json::to_string(state) {
        let _ = crate::lanes_cmd::write_file_atomic(&seen_file(data), &json);
    }
}

/// Record that a session was sent to run in the background (so finishing shows "✓ finished while you were away").
#[allow(dead_code)]
pub(crate) fn note_backgrounded(data: &Path, id: &str) {
    let mut state = load_seen(data);
    let now_ms = now_secs().saturating_mul(1000);
    state.backgrounded.insert(id.to_string(), now_ms);
    save_seen(data, &state);
}

/// Record that the user looked at/opened a session (clears "✓ finished while you were away").
pub(crate) fn mark_looked_at(data: &Path, id: &str) {
    let mut state = load_seen(data);
    let now_ms = now_secs().saturating_mul(1000).max(1);
    state.seen.insert(id.to_string(), now_ms);
    state.backgrounded.remove(id);
    save_seen(data, &state);
    if let Some(file) = chats::file_of(data, id) {
        let _ = chats::mark_seen(&file, now_secs());
        let _ = chats::set_cut_off_on_close(&file, false);
    }
}

/// IDs of backgrounded sessions that finished and have not yet been looked at.
pub(crate) fn unseen_finished_ids(data: &Path) -> HashSet<String> {
    chats::unseen_finished_ids(data)
}

// ------------------------------------------------------------------------------------------------
// Computing banners from daemon overview + local cut-off state
// ------------------------------------------------------------------------------------------------

/// Check whether the newest chat in `folder` was cut off when the terminal closed.
pub(crate) fn cut_off_banner(data: &Path, folder: &Path) -> Option<Banner> {
    let all = chats::all(data);
    let ids: Vec<&str> = all.iter().map(|g| g.id.as_str()).collect();
    let in_here = chats::of_folder(folder);
    let newest = all.iter().filter(|g| g.title.is_some()).find(|g| in_here(g))?;
    if !meta_of(&newest.file).cut_off_on_close {
        return None;
    }
    let short = short_id(&newest.id, ids.iter().copied());
    Some(Banner::CutOff { short })
}



pub(crate) fn load_banners(data: &Path, folder: &Path) -> Vec<Banner> {
    cut_off_banner(data, folder).into_iter().collect()
}


#[allow(dead_code)]
pub(crate) fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3_600 {
        format!("{} min", secs / 60)
    } else {
        let h = secs / 3_600;
        let m = (secs % 3_600) / 60;
        if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
    }
}

// ------------------------------------------------------------------------------------------------
// 5a. Handing off a terminal conversation or `eva run --background` to `eva-d` Work
// ------------------------------------------------------------------------------------------------














// ------------------------------------------------------------------------------------------------
// 5c. `eva stop [ID]`
// ------------------------------------------------------------------------------------------------


pub(crate) fn run_stop(_id: Option<&str>, json: bool, _style: &Style) -> std::io::Result<std::process::ExitCode> {
    crate::emit_error("Background work needs the full Eva daemon.", json, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banners_render_in_plain_and_ascii_and_fit_80_columns() {
        let cases = [
            Banner::Working { count: 1, name: "Refactor parser".into(), elapsed: "12 min".into(), short: "b1eb".into() },
            Banner::Waiting { count: 1, name: "Deploy check".into(), short: "a3be".into() },
            Banner::Finished { count: 1, name: "Build report".into(), short: "c9d0".into() },
            Banner::CutOff { short: "b1eb".into() },
        ];
        for banner in &cases {
            let full = banner.line(Signs::Full, 80);
            assert!(full.width() <= 80, "overflowed 80 cols: {}", full.plain());
            let ascii = banner.line(Signs::Ascii, 80);
            assert!(ascii.width() <= 80);
            assert!(!ascii.plain().contains('●') && !ascii.plain().contains('✓'));
        }
        assert_eq!(
            cases[0].line(Signs::Full, 80).plain(),
            "● 1 works on · Refactor parser · 12 min · eva resume b1eb"
        );
        assert_eq!(
            cases[1].line(Signs::Full, 80).plain(),
            "? 1 waits for your answer · Deploy check · eva resume a3be"
        );
        assert_eq!(
            cases[2].line(Signs::Full, 80).plain(),
            "✓ finished while you were away · Build report · eva resume c9d0"
        );
        assert_eq!(
            cases[3].line(Signs::Full, 80).plain(),
            "Stopped in the middle when the terminal closed · eva resume b1eb goes on"
        );
    }

    #[test]
    fn cut_off_banner_shows_until_marked_looked_at() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let folder = Path::new("/srv/demo-repo");
        let dir = data.join("work-native");
        let mut s = eva_harness::Session::create_in(&dir, "ws_b1eb123456", "/srv/demo-repo").unwrap();
        s.use_model("local:demo", Default::default()).unwrap();
        s.append_message(eva_harness::Message::user("hello")).unwrap();
        let file = dir.join("ws_b1eb123456.jsonl");
        assert!(cut_off_banner(data, folder).is_none());

        chats::set_cut_off_on_close(&file, true).unwrap();
        assert_eq!(cut_off_banner(data, folder), Some(Banner::CutOff { short: "b1eb".into() }));

        mark_looked_at(data, "ws_b1eb123456");
        assert!(cut_off_banner(data, folder).is_none());
    }

}
