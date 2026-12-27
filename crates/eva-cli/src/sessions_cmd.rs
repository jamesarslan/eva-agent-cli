//! `eva sessions` lists chats, Work sessions and chats of this command. `eva resume` opens one.

use crate::base::joined;
use crate::chat::{self, at_terminal, open_terminal, since, ChatArgs};
use crate::front::resume_list::{self, Conversations};
use crate::harness_cmd::{decode_session_model, sessions_dir};
use crate::{emit_error, eva_data_dir, out_line, print_json, Style};
use clap::Subcommand;
use eva_agent::chats;
use eva_harness::{Session, SessionInfo};
#[cfg(test)]
use eva_tui::{clip, pad, width};
use eva_tui::{Item, Keys, Paint, Picker, TerminalKeys};
use serde::Serialize;
use std::io;
use std::path::Path;
use std::process::ExitCode;

/// Rows on a terminal. A pipe gets all of them.
#[allow(dead_code)]
const SHOWN: usize = 25;

#[derive(Subcommand)]
pub(crate) enum SessionsAction {
    /// List your sessions, the newest first.
    List,
}

#[derive(Serialize)]
struct Output {
    sessions_dir: String,
    /// Chats in a folder, which `eva chat --local` and `eva run` keep in files.
    sessions: Vec<SessionListItem>,
}



#[derive(Serialize)]
struct SessionListItem {
    id: String,
    workspace: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    messages: usize,
    started_ms: Option<u64>,
    last_used_ms: u64,
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    carried_from: Option<String>,
}

impl SessionListItem {
    fn from_info(info: SessionInfo, carried_from: Option<String>) -> Self {
        let (provider, model) = match info.model.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != chats::NO_MODEL) {
            Some(raw) => {
                let (p, m) = decode_session_model(raw);
                (Some(p.as_str().to_string()), Some(m.to_string()))
            }
            None => (None, None),
        };
        Self {
            id: info.id,
            workspace: info.workspace,
            provider,
            model,
            messages: info.message_count,
            started_ms: info.started_ms,
            last_used_ms: info.last_used_ms,
            title: info.title,
            carried_from,
        }
    }
}

fn detect_carried_from(dir: &Path, id: &str) -> Option<String> {
    if !id.starts_with("carry-") {
        return None;
    }
    let session = Session::load(dir, id).ok()?;
    for msg in session.messages() {
        if let eva_harness::Message::System { content } = msg {
            if let Some(rest) = content.strip_prefix("Carried over from ") {
                let tool = rest.split(" (id: ").next()?.trim();
                if !tool.is_empty() {
                    return Some(tool.to_string());
                }
            }
        }
    }
    None
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Kept in a file of this command, not by the running Eva.
    Local,
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    kind: Kind,
    id: String,
    title: String,
    detail: String,
    /// Seconds since 1970, to put the newest first.
    used: i64,
}


impl Entry {


    fn local(s: &SessionListItem) -> Self {
        let used = s.last_used_ms / 1000;
        let from = s.carried_from.as_deref().map(|tool| format!("[from {tool}]")).unwrap_or_default();
        let folder = s.workspace.as_deref().map(|w| chat::short_folder(Path::new(w))).unwrap_or_default();
        let model = s.model.as_deref().unwrap_or_default();
        Self {
            kind: Kind::Local,
            id: s.id.clone(),
            title: s.title.clone().unwrap_or_else(|| "Chat without a message".into()),
            detail: joined(&["terminal chat", model, &folder, &since(used), &from]),
            used: i64::try_from(used).unwrap_or(0),
        }
    }
}




/// Earlier chats kept in files on this computer.
fn load_local() -> Result<Vec<SessionListItem>, String> {
    let dir = sessions_dir();
    let mut kept = chats::full_list(&eva_data_dir())?;
    kept.retain(|info| info.model.as_deref() != Some(chats::NO_MODEL));
    let kept = kept.into_iter().map(|info| {
        let from = detect_carried_from(&dir, &info.id);
        SessionListItem::from_info(info, from)
    });
    Ok(kept.collect())
}




fn entries_local(kept: &[SessionListItem]) -> Vec<Entry> {
    let mut list: Vec<Entry> = kept.iter().map(Entry::local).collect();
    list.sort_by_key(|e| std::cmp::Reverse(e.used));
    list
}



pub(crate) fn run_sessions(clean: bool, older_than: Option<&str>, show_all: bool, json: bool, style: &Style) -> io::Result<ExitCode> {
    let data = eva_data_dir();
    if clean {
        if json {
            return emit_error(
                "eva sessions --clean asks for confirmation on a terminal and does not support --json.",
                true,
                2,
            );
        }
        let interactive = at_terminal();
        let now = crate::front::resume_list::now_secs();
        let mut stdin = io::stdin().lock();
        let mut stdout = io::stdout().lock();
        let result = crate::front::resume_list::run_clean_with(
            &data,
            older_than,
            now,
            || Ok(std::collections::HashSet::new()),
            interactive,
            &mut stdin,
            &mut stdout,
        );
        return match result {
            Ok(_) => Ok(ExitCode::SUCCESS),
            Err(why) => emit_error(&why, false, 2),
        };
    }

    let kept = match load_local() {
        Ok(found) => found,
        Err(why) => return emit_error(&why, json, 1),
    };
    if json {
        return print_json(&Output {
            sessions_dir: sessions_dir().to_string_lossy().into_owned(),
            sessions: kept,
        });
    }
    let folder = std::env::current_dir().unwrap_or_default();
    let signs = eva_tui::Signs::known(|k| std::env::var(k).ok());
    if at_terminal() {
        for banner in crate::front::going_on::load_banners(&data, &folder) {
            out_line(&banner.text(style, signs))?;
        }
        let unified = crate::front::chats::merge(chats::all(&data));
        if unified.is_empty() {
            out_line("No saved sessions.")?;
        } else {
            let columns = TerminalKeys.size().0;
            let lanes = crate::front::models::lanes(&data);
            let put_away_after = crate::settings_cmd::put_away_after_in(&data);
            let unseen = crate::front::going_on::unseen_finished_ids(&data);
            let now = crate::front::resume_list::now_secs();
            for row in crate::front::resume_list::format_sessions_table(
                &unified,
                &folder,
                &lanes,
                put_away_after,
                now,
                &unseen,
                show_all,
                columns,
                style,
                signs,
            ) {
                out_line(&row)?;
            }
        }
    } else {
        let list = entries_local(&kept);
        if list.is_empty() {
            out_line("No saved sessions.")?;
        } else {
            for e in &list {
                out_line(&format!("{}  {}  {}", e.id, eva_tui::clean(&e.title).replace('\n', " "), e.detail))?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// One line for each entry where it fits, else two. The first eight signs name a chat.
#[cfg(test)]
fn table(list: &[Entry], columns: usize, style: &Style) -> Vec<String> {
    let id = |e: &Entry| e.id.clone();
    let widest = |of: &dyn Fn(&Entry) -> usize| list.iter().map(of).max().unwrap_or(0);
    let ids = widest(&|e| width(&id(e)));
    let titles = widest(&|e| width(&e.title)).min(columns * 2 / 5);
    let details = columns.saturating_sub(ids + titles + 5);
    if details < 30 {
        return list
            .iter()
            .flat_map(|e| [clip(&e.title, columns - 1), style.dim(&clip(&format!("  {} · {}", id(e), e.detail), columns - 1))])
            .collect();
    }
    list.iter()
        .map(|e| format!("{}  {}  {}", pad(&id(e), ids), pad(&e.title, titles), style.dim(&clip(&e.detail, details))))
        .collect()
}

/// `eva resume`: choose from the list, or name an ID, short ID, or words of its name.
pub(crate) fn run_resume(query: Option<&str>, json: bool, style: &Style) -> io::Result<ExitCode> {
    if json || !at_terminal() {
        let msg = "eva resume opens a chat on a terminal. eva sessions --json lists what there is.";
        return emit_error(msg, json, 2);
    }
    let data = eva_data_dir();
    let here = std::env::current_dir().unwrap_or_default();
    let signs = eva_tui::Signs::known(|k| std::env::var(k).ok());
    for banner in crate::front::going_on::load_banners(&data, &here) {
        out_line(&banner.text(style, signs))?;
    }

    let all = crate::front::chats::merge(chats::all(&data));

    let chosen = match query.map(str::trim).filter(|s| !s.is_empty()) {
        Some(q) => match chats::resolve(&all, crate::front::chats::Entry::id, crate::front::chats::Entry::title, q) {
            chats::Match::One(i) => Some(all[i].clone()),
            chats::Match::Many(hits) => {
                let narrowed: Vec<_> = hits.into_iter().map(|i| all[i].clone()).collect();
                let (_raw, mut screen, _) = open_terminal(false)?;
                let picked = resume_list::choose(&mut screen, &data, &here, "", Conversations::Matches(narrowed))?.entry;
                screen.close()?;
                picked
            }
            chats::Match::None => {
                let (_raw, mut screen, _) = open_terminal(false)?;
                screen.say(&format!("No conversation matches \"{q}\"."), Paint::dim)?;
                let picked = resume_list::choose(&mut screen, &data, &here, "", Conversations::All(all))?.entry;
                screen.close()?;
                picked
            }
        },
        None => {
            let (_raw, mut screen, _) = open_terminal(false)?;
            let picked = resume_list::choose(&mut screen, &data, &here, "", Conversations::All(all))?.entry;
            screen.close()?;
            picked
        }
    };

    let Some(entry) = chosen else {
        return Ok(ExitCode::SUCCESS);
    };
    crate::front::going_on::mark_looked_at(&data, entry.id());
    open_entry(&entry, &here, style)
}

fn open_entry(entry: &crate::front::chats::Entry, here: &Path, style: &Style) -> io::Result<ExitCode> {
    match entry {
        crate::front::chats::Entry::Local(chat) => {
            let mut args = ChatArgs::of(&["--local", "--session", &chat.id]);
            if let Some(folder) = entry.folder_path() {
                if !chats::same_folder(&folder, here) && folder.is_dir() {
                    out_line(&style.dim(&format!(
                        "Opening in {}.",
                        crate::front::resume_list::clean_short_folder(&folder.to_string_lossy())
                    )))?;
                    args.common.workspace = Some(folder);
                }
            }
            chat::run(&args, false, style)
        }
    }
}



/// The entry with this ID, or the only one whose ID starts with it (>= 4 chars).
#[allow(dead_code)]
fn find<'a>(list: &'a [Entry], id: &str) -> Result<(Kind, &'a str), String> {
    let found = |e: &'a Entry| (e.kind, e.id.as_str());
    match chats::resolve(list, |e| e.id.as_str(), |e| e.title.clone(), id) {
        chats::Match::One(i) => Ok(found(&list[i])),
        chats::Match::Many(_) => Err(format!("More than one ID starts with {id}. Write more of it.")),
        chats::Match::None => {
            { Err(format!("There is no chat with the ID {id}. eva sessions lists them.")) }
        }
    }
}

/// `why` says why Eva's own chats are missing.
#[allow(dead_code)]
fn choose<'a>(list: &'a [Entry], why: Option<&str>) -> io::Result<Option<&'a Entry>> {
    let (_raw, mut screen, _) = open_terminal(false)?;
    if let Some(why) = why {
        screen.say(&format!("{why} Only the chats of this command are listed."), Paint::dim)?;
    }
    if list.is_empty() {
        screen.say("There is nothing to go on with yet. eva chat starts a chat.", Paint::dim)?;
        screen.close()?;
        return Ok(None);
    }
    let items = list.iter().map(|e| Item::new(&e.title, &e.detail)).collect();
    let chosen = screen.pick("Go on with what? Type to find one.", Picker::new(items, 0), false)?.made();
    screen.close()?;
    Ok(chosen.map(|i| &list[i[0]]))
}

#[cfg(test)]
mod tests {
    use super::*;










    #[test]
    fn local_sessions_are_listed_and_found_by_id_prefix() {
        let kept = vec![
            SessionListItem {
                id: "session-1797887510940-54909".into(),
                workspace: Some("/srv/demo-repo".into()),
                provider: None,
                model: Some("demo-model".into()),
                messages: 2,
                started_ms: None,
                last_used_ms: 1_797_000_000_000,
                title: Some("Count the files".into()),
                carried_from: Some("Pi".into()),
            },
            SessionListItem {
                id: "session-1797887510940-99999".into(),
                workspace: Some("/srv/demo-repo".into()),
                provider: None,
                model: Some("demo-model".into()),
                messages: 4,
                started_ms: None,
                last_used_ms: 1_798_000_000_000,
                title: Some("Newer chat".into()),
                carried_from: None,
            },
        ];
        let list = entries_local(&kept);
        assert_eq!(list[0].id, "session-1797887510940-99999");
        assert_eq!(find(&list, "session-1797887510940-549"), Ok((Kind::Local, "session-1797887510940-54909")));
        assert!(find(&list, "session-1797").unwrap_err().contains("More than one"));
        assert!(find(&list, "missing-id").unwrap_err().contains("There is no chat"));
        for columns in [40, 80, 120] {
            let rows = table(&list, columns, &Style::plain());
            assert!(rows.iter().all(|r| width(r) < columns), "{columns}: {rows:#?}");
        }
    }
}
