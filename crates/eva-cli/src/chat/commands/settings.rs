//! /settings: one list of what a person changes, with the value that counts now. A row opens the
//! command that changes it, so every choice has one place.

use super::shared::{asks_now, Modes, Spot, Then};
use super::{look, person, Surface};
use crate::front::models;
use crate::settings_cmd::{self, ValueSource};
use crate::terminal::Wishes;
use crate::{eva_data_dir, web_search_cmd};
use eva_tui::{Choice, Command, Item, Keys, Paint, Picker, Screen};
use std::io::{self, Write};
use std::path::Path;

/// A row: what it is, its value and where that holds, and the command behind it.
struct Row {
    name: &'static str,
    value: String,
    then: (&'static str, &'static str),
}

const SEARCHES: &str = "here, and new chats";

/// Where a choice of the model holds, in the words of a person.
fn holds(surface: Surface) -> &'static str {
    match surface {
        Surface::Local => "this chat, and new ones in this folder",
        Surface::Chat => "this chat, and new ones in this window",
        Surface::Work => "this session",
        Surface::Home => "new chats from here",
    }
}

/// Where what Eva asks holds: this chat/session, or the folder / every folder for standing full access.
fn asks_holds(spot: &Spot, asks: &str, data: &Path) -> &'static str {
    if spot.surface == Surface::Work {
        return "this session";
    }
    if asks == eva_approvals::Mode::Full.label() {
        let standing = crate::full_access::Standing::at(&data.join(settings_cmd::SETTINGS_FILE_NAME));
        if standing.understood && standing.always {
            return "every folder";
        }
        if standing.understood && spot.folder.as_deref().is_some_and(|folder| standing.begins(folder) || folder.canonicalize().is_ok_and(|real| standing.begins(&real))) {
            return "this folder";
        }
    }
    "this chat"
}

fn rows(spot: &Spot, commands: &[Command], data: &Path) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut add = |name, value: &str, holds: &str, then: (&'static str, &'static str)| {
        // A Work session of another program has not all of them.
        if commands.iter().any(|command| command.name == then.0) {
            let value = [value, holds].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" · ");
            rows.push(Row { name, value, then });
        }
    };
    let known = |value: &Option<String>, none: &str| value.clone().filter(|value| !value.is_empty()).unwrap_or_else(|| none.into());
    let order = spot.surface == Surface::Home;
    let model = match &spot.gauges.model {
        Some(model) if !model.is_empty() && model != models::NONE => model.clone(),
        _ if order => "Eva's order".into(),
        _ if spot.surface == Surface::Work => "the program's own".into(),
        _ => "none yet".into(),
    };
    add("Model", &model, holds(spot.surface), ("model", ""));
    add("Thinking", &known(&spot.gauges.effort, "the model's own"), holds(spot.surface), ("effort", ""));
    if !matches!(spot.modes, Modes::None(_)) {
        let asks = asks_now(spot, data);
        add("What Eva asks", &asks, asks_holds(spot, &asks, data), ("mode", ""));
    }
    add("How much Eva may do", eva_worklevel::current_level(data).title(), "this whole computer", ("level", ""));
    let search = web_search_cmd::shown(data).map(|(search, _)| search.value).unwrap_or_else(|_| "not readable".into());
    add("Web search", &search, SEARCHES, ("settings", "web"));
    add("Accounts and keys", "", "every chat", ("login", ""));
    add("Plugins", "", match spot.surface {
        Surface::Local => "what is here, and what is missing",
        Surface::Chat => "which apps this chat may use",
        _ => "the apps of this session",
    }, ("plugins", ""));
    let theme = Wishes::here().get("theme").to_string();
    add("How Eva looks", &format!("theme {theme}"), "every terminal here", ("settings", "look"));
    add("All others", "", "what eva settings knows", ("settings", "all"));
    rows
}

/// The list, with this row chosen. `Then::Back` when the person left it.
pub(crate) fn list<K: Keys, W: Write>(screen: &mut Screen<K, W>, spot: &Spot, commands: &[Command], at: usize) -> io::Result<Then> {
    let rows = rows(spot, commands, &eva_data_dir());
    let items = rows.iter().map(|row| Item::new(row.name, row.value.clone())).collect();
    let Some(chosen) = screen.pick("What should be different?", Picker::new(items, at.min(rows.len() - 1)), false)?.made() else { return Ok(Then::Back) };
    let (name, rest) = rows[chosen[0]].then;
    Ok(Then::Row(chosen[0], name.into(), rest.into()))
}

/// `Then::Back` when the person left a list without doing anything.
pub(super) fn run<K: Keys, W: Write>(screen: &mut Screen<K, W>, spot: &Spot, commands: &[Command], wanted: &str) -> io::Result<Then> {
    let done = match wanted {
        "" => return list(screen, spot, commands, 0),
        "look" => look::settings(screen)?,
        "web" => return web(screen, spot.surface, &eva_data_dir()),
        "accounts" => return Ok(Then::Run("login".into(), String::new())),
        "all" => all(screen)?,
        _ => {
            screen.say("Type /settings, or a part of it behind it: web, accounts, look or all.", Paint::dim)?;
            true
        }
    };
    Ok(if done { Then::Stay } else { Then::Back })
}





fn web<K: Keys, W: Write>(screen: &mut Screen<K, W>, surface: Surface, data: &Path) -> io::Result<Then> {
    const USES: [(&str, &str); 3] = [
        ("auto", "your own service first, then the free ones"),
        ("own", "only a service that you set up"),
        ("off", "Eva does not search the web"),
    ];
    if !person::only(screen, person::changes_eva)? {
        return Ok(Then::Stay);
    }
    let now = web_search_cmd::shown(data).map(|(search, _)| search.value).unwrap_or_default();
    // One source that was put first with `eva settings` stays a row, so that it is not lost here.
    let mut uses = USES.map(|(name, about)| (name.to_string(), about)).to_vec();
    if !now.is_empty() && !uses.iter().any(|(name, _)| *name == now) {
        uses.push((now.clone(), "this source first, then the others"));
    }
    let at = uses.iter().position(|(name, _)| *name == now).unwrap_or(0);
    let items = uses.iter().map(|(name, about)| Item::new(name, *about)).collect();
    let Some(chosen) = screen.pick("Where may Eva search the web?", Picker::new(items, at), false)?.made() else { return Ok(Then::Back) };
    match web_search_cmd::change(data, web_search_cmd::SEARCH, Some(&uses[chosen[0]].0)) {
        Ok(now) => screen.say(&format!("Web search is {now} · {SEARCHES}."), Paint::dim)?,
        Err(why) => return screen.say(&why, Paint::bad).map(|()| Then::Stay),
    }
    // A chat in a folder made its tools at the start.
    Ok(if surface == Surface::Local { Then::Run("reload".into(), String::new()) } else { Then::Stay })
}

/// The names of `eva settings` that no other row has.
fn all<K: Keys, W: Write>(screen: &mut Screen<K, W>) -> io::Result<bool> {
    if !person::only(screen, person::changes_eva)? {
        return Ok(true);
    }
    let rows = match settings_cmd::shown() {
        Ok(rows) => others(rows),
        Err(why) => return screen.say(&why, Paint::bad).map(|()| true),
    };
    let items = rows.iter().map(|(name, value, _)| Item::new(name, format!("{value} · {}", settings_cmd::about(name).0))).collect();
    let Some(chosen) = screen.pick("Which setting?", Picker::new(items, 0), false)?.made() else { return Ok(false) };
    let (name, value, _) = &rows[chosen[0]];
    let (about, values) = settings_cmd::about(name);
    let new = if values.is_empty() {
        let Choice::Made(new) = screen.ask_line(&format!("{name}: {about}. Now {value}. A new value, or default:"), false)? else { return Ok(false) };
        new
    } else {
        // Every one of them can go back to what Eva would take.
        let mut values = values;
        values.retain(|value| *value != "default");
        values.push("default");
        let at = values.iter().position(|one| one == value).unwrap_or(values.len() - 1);
        let items = values.iter().map(|value| Item::new(*value, if *value == "default" { "what Eva takes without a choice" } else { "" })).collect();
        let Some(chosen) = screen.pick(&format!("{name}: {about}"), Picker::new(items, at), false)?.made() else { return Ok(false) };
        values[chosen[0]].to_string()
    };
    let new = new.trim();
    if new.is_empty() {
        return Ok(false);
    }
    match settings_cmd::change(name, Some(new).filter(|new| *new != "default")) {
        Ok(now) => screen.say(&format!("{name} is {now} from the next start of Eva."), Paint::dim)?,
        Err(why) => screen.say(&why, Paint::bad)?,
    }
    Ok(true)
}

fn others(rows: Vec<(String, String, ValueSource)>) -> Vec<(String, String, ValueSource)> {
    let has_a_row = |name: &str| name == web_search_cmd::SEARCH || name.starts_with("terminal.") || name.starts_with("full_access.");
    rows.into_iter().filter(|(name, ..)| !has_a_row(name)).collect()
}

