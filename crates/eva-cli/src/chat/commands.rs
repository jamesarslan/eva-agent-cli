//! The "/" commands and the keys of every surface, in one list. The menu, the help, the card of
//! keys and docs/commands.md read it.

pub(crate) mod changes;
pub(crate) mod eva;
pub(crate) mod look;
pub(crate) mod own;
pub(crate) mod person;
pub(crate) mod settings;
pub(crate) mod shared;
pub(crate) mod shell;

use eva_tui::{Command, Press};
use std::borrow::Cow;

/// Where a command is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    /// The overview.
    Home,
    /// A chat with the running Eva.
    Chat,
    /// A chat that talks to a model by itself.
    Local,
    /// A Work session.
    Work,
}

/// The groups of the help, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Talk,
    Busy,
    Model,
    Safety,
    Files,
    Has,
    Look,
}

impl Group {
    pub(crate) const ALL: [Self; 7] = [Self::Talk, Self::Busy, Self::Model, Self::Safety, Self::Files, Self::Has, Self::Look];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Talk => "Conversation",
            Self::Busy => "While Eva works",
            Self::Model => "Model and numbers",
            Self::Safety => "Safety",
            Self::Files => "Files",
            Self::Has => "What Eva knows and has",
            Self::Look => "Look and help",
        }
    }

}

/// Which program works in a Work session, when a command is not for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Works {
    Native,
    Omp,
    NativeAndOmp,
}

/// One row of the list: where it is there, and what it does there.
struct Known {
    on: &'static [Surface],
    name: &'static str,
    also: &'static [&'static str],
    help: &'static str,
    group: Group,
    /// Something can follow the name.
    takes: bool,
    /// Something has to follow it.
    needs: bool,
    /// It also runs while Eva works. Any other waits for the end of the answer.
    busy: bool,
    /// Higher stands earlier when only "/" is typed, after recently used commands.
    often: u8,
}

const fn on(on: &'static [Surface], name: &'static str, group: Group, help: &'static str) -> Known {
    Known { on, name, also: &[], help, group, takes: false, needs: false, busy: false, often: 0,
    }
}

impl Known {
    const fn also(self, also: &'static [&'static str]) -> Self {
        Self { also, ..self }
    }
    const fn takes(self) -> Self {
        Self { takes: true, ..self }
    }
    const fn needs(self) -> Self {
        Self { takes: true, needs: true, ..self }
    }
    const fn busy(self) -> Self {
        Self { busy: true, ..self }
    }
    const fn often(self, often: u8) -> Self {
        Self { often, ..self }
    }
    const fn only(self, _: Works) -> Self {
        self
    }
}

use Surface::{Chat, Home, Local, Work};
const CHATS: &[Surface] = &[Chat, Local];
const TALKS: &[Surface] = &[Chat, Local, Work];
const ALL_FOUR: &[Surface] = &[Home, Chat, Local, Work];
const WITH_EVA: &[Surface] = &[Home, Chat, Work];

/// In the order of the menu. Rows without help are names from before, for scripts.
const ALL: &[Known] = &[
    on(ALL_FOUR, "help", Group::Look, "The commands").also(&["commands"]).busy().often(1),
    on(ALL_FOUR, "new", Group::Talk, "A new conversation. The old one stays").also(&["clear", "reset"]).often(6),
    on(ALL_FOUR, "resume", Group::Talk, "Go on with an earlier conversation").also(&["continue", "sessions", "history"]).often(7),
    on(&[Local], "scrollback", Group::Talk, "Print this chat’s messages in the terminal"),
    on(TALKS, "rename", Group::Talk, "Give this conversation another name").also(&["title", "name"]).takes().busy(),
    on(TALKS, "fork", Group::Talk, "Go on in a copy. This one stays as it is").also(&["branch"]).only(Works::Omp),
    on(CHATS, "rewind", Group::Talk, "Go back to an earlier message of yours").also(&["back"]),
    on(TALKS, "undo", Group::Talk, "Put back the files Eva changed last").also(&["restore", "revert"]).only(Works::Native).often(9),
    on(TALKS, "redo", Group::Talk, "Take the last /undo back").only(Works::Native),
    on(CHATS, "retry", Group::Talk, "Ask your last message once more").also(&["again"]),
    on(TALKS, "compact", Group::Talk, "Make the conversation shorter now").also(&["shorten", "compress", "summary"]).takes().only(Works::NativeAndOmp).often(8),
    on(TALKS, "context", Group::Talk, "What fills the conversation").also(&["room", "window", "tokens"]),
    on(TALKS, "btw", Group::Talk, "A question beside the work. It is not kept").also(&["aside", "side question", "by the way"]).needs().busy().only(Works::Native),
    on(TALKS, "export", Group::Talk, "Write the conversation into a file here").also(&["save", "share", "markdown"]).takes(),
    on(TALKS, "copy", Group::Talk, "Copy the last answer. Also /copy code and /copy diff").also(&["clipboard"]).takes(),
    on(&[Home, Chat, Local], "find", Group::Talk, "Find words in earlier chats").also(&["search"]).needs(),
    on(&[Chat], "delete", Group::Talk, "Put this chat away").also(&["remove", "archive"]).takes(),
    on(TALKS, "stop", Group::Busy, "Stop what Eva does now").also(&["cancel"]).busy(),
    on(TALKS, "steer", Group::Busy, "Guide the next step with a message").also(&["now", "correct"]).takes().busy(),
    on(TALKS, "queue", Group::Busy, "The messages that wait").also(&["waiting", "pending"]).takes().busy(),
    on(&[Chat, Work], "background", Group::Busy, "Leave. The work goes on").also(&["detach"]).busy(),
    on(WITH_EVA, "tasks", Group::Busy, "Everything that is at work now").also(&["jobs", "runs", "waiting questions"]).busy(),
    on(&[Local], "helpers", Group::Busy, "The helpers of this conversation").also(&["agents", "subagents", "tasks"]).takes().busy(),
    on(&[Chat, Work], "helpers", Group::Busy, "The helpers of this conversation").also(&["subagents"]).takes().busy(),
    on(ALL_FOUR, "model", Group::Model, "Choose the model").also(&["models"]).takes().only(Works::NativeAndOmp).often(12),
    on(ALL_FOUR, "login", Group::Model, "Sign in to a plan or a service, or see what is ready").also(&["connect", "sign in", "account", "key"]).takes().often(8),
    on(ALL_FOUR, "logout", Group::Model, "Sign out, or take a key away").also(&["sign out", "disconnect"]).takes(),
    on(TALKS, "effort", Group::Model, "Choose how long the model thinks").also(&["thinking", "reasoning"]).takes().only(Works::NativeAndOmp).often(10),
    on(TALKS, "usage", Group::Model, "Plans, tokens and worth, here and in the last days").also(&["cost", "stats"]).takes().busy().often(4),
    on(TALKS, "status", Group::Model, "What this conversation uses").also(&["info"]),
    on(TALKS, "mode", Group::Safety, "What Eva asks before she does it").also(&["permissions", "approvals"]).takes().busy().often(11),
    on(ALL_FOUR, "level", Group::Safety, "How much Eva may do on this computer").also(&["safety", "turbo"]).takes().busy(),
    on(&[Local], "yolo", Group::Safety, "Full access: Eva asks nothing").also(&["full access", "bypass"]).takes().busy(),
    on(&[Local], "plan", Group::Safety, "Eva only writes a plan. You say when she does it").also(&["plan first"]).needs(),
    on(&[Local], "add-dir", Group::Safety, "Open another folder for this conversation").also(&["folder", "directory"]).takes().busy(),
    on(&[Local], "cd", Group::Safety, "Go to another folder. A new chat begins there").also(&["move"]).needs(),
    on(TALKS, "ask", Group::Safety, "End full access and what you allowed").also(&["ask again"]).busy(),
    on(TALKS, "allowed", Group::Safety, "What ran without a question").also(&["without asking"]).busy(),
    on(TALKS, "diff", Group::Files, "What changed in the project").also(&["changes", "git"]).takes().busy().often(3),
    on(&[Local, Work], "review", Group::Files, "A careful look at the changes").also(&["check changes"]).takes().only(Works::Native),
    on(&[Local, Work], "init", Group::Files, "Write or improve the project guide").also(&["rules"]).only(Works::Native),
    on(TALKS, "file", Group::Files, "Send a file along: /file and its path").also(&["attach"]).takes().busy(),
    on(&[Local], "show", Group::Files, "Show a project PNG in this terminal").needs().busy(),
    on(TALKS, "skills", Group::Has, "The skills. Enter puts one into the line").also(&["abilities"]).takes().busy().only(Works::NativeAndOmp).often(2),
    on(&[Chat, Work], "plugins", Group::Has, "The apps this conversation may use").also(&["batteries", "apps", "mcp", "tools"]).only(Works::Native),
    on(&[Local], "plugins", Group::Has, "What Eva can use here, and what is missing").also(&["batteries", "apps", "mcp", "tools"]),
    on(&[Local], "reload", Group::Has, "Read the folder's rules and skills again").also(&["refresh"]),
    on(ALL_FOUR, "hooks", Group::Has, "Programs of yours that Eva runs while she works").also(&["programs", "statusline"]).busy(),
    on(&[Home, Chat], "agents", Group::Has, "Talk to another agent").also(&["agent", "talk to"]).takes(),
    on(&[Local], "goal", Group::Has, "Work on until a goal is reached").also(&["persistent", "until done"]).takes(),
    on(&[Work], "goal", Group::Has, "Work on until a goal is reached").also(&["persistent", "until done"]).takes().busy().only(Works::Native),
    on(ALL_FOUR, "theme", Group::Look, "Choose the colours").also(&["colours", "colors", "dark", "light"]).takes().busy(),
    on(ALL_FOUR, "settings", Group::Look, "Everything you can change, with its value now").also(&["config", "motion", "art", "notify"]).takes().busy().often(5),
    on(ALL_FOUR, "keys", Group::Look, "All keys").also(&["shortcuts", "?"]).busy(),
    on(ALL_FOUR, "doctor", Group::Look, "What is wrong, and what helps").also(&["health", "check", "terminal", "debug"]).busy(),
    on(&[Local], "about", Group::Look, "Eva's version, the model and the folder").also(&["version"]),
    on(WITH_EVA, "web", Group::Look, "Open this place in the browser").also(&["browser", "open"]).busy(),
    on(CHATS, "quit", Group::Look, "Leave").also(&["exit", "leave"]).busy(),
    on(&[Work], "quit", Group::Look, "Leave. The work goes on").also(&["exit", "leave"]).busy(),
    on(&[Home], "quit", Group::Look, "Leave").also(&["exit", "leave"]),
    on(&[Work], "send", Group::Busy, "").takes().busy(),
    on(&[Work], "interrupt", Group::Busy, "").busy(),
    on(&[Work], "allow", Group::Busy, "").takes().busy(),
    on(&[Work], "deny", Group::Busy, "").takes().busy(),
    on(&[Work], "answer", Group::Busy, "").takes().busy(),
];

fn commands_of(here: impl Fn(&Known) -> bool) -> Vec<Command> {
    let row = |known: &Known| Command {
        also: Cow::Borrowed(known.also),
        often: known.often,
        takes: known.takes,
        needs: known.needs,
        ..Command::new(known.name, known.help)
    };
    ALL.iter().filter(|known| here(known)).map(row).collect()
}

/// The commands of a surface, whoever works there.
pub(crate) fn commands_for(surface: Surface) -> Vec<Command> {
    commands_of(|known| known.on.contains(&surface))
}


fn known(surface: Surface, name: &str) -> Option<&'static Known> {
    ALL.iter().find(|known| known.name == name && known.on.contains(&surface))
}

/// Whether a command also runs while Eva works.
pub(crate) fn works_while_busy(surface: Surface, name: &str) -> bool {
    known(surface, name).is_some_and(|known| known.busy)
}


/// The agent alone has no other place than a folder.
fn shown() -> impl Iterator<Item = &'static Known> {
    ALL.iter().filter(|known| !known.help.is_empty() && known.on.contains(&Local))
}

fn named(word: &str) -> Option<&'static Known> {
    shown()
        .find(|known| known.name.eq_ignore_ascii_case(word))
        .or_else(|| shown().find(|known| known.also.iter().any(|name| name.eq_ignore_ascii_case(word))))
}

/// Whether a command of this name is on any surface, or has a one-line redirect.
pub(crate) fn is_somewhere(word: &str) -> bool {
    named(word).is_some() || super::menu_state::instead(word).is_some()
}

/// Where a command works that is not on the surface at hand.
pub(crate) fn where_else(word: &str) -> Option<String> {
    let name = named(word)?.name;
    let same = || shown().filter(|known| known.name == name);
    let with = "";
    let places: Vec<String> = [Home, Chat, Local, Work]
        .into_iter()
        .filter(|surface| same().any(|known| known.on.contains(surface)))
        .map(|surface| match surface {
            Home => "the overview (eva home)".into(),
            Chat => "a chat with the running Eva (eva chat --agent eva)".into(),
            Local => "a folder (eva)".into(),
            Work => format!("a Work session{with} (eva work start PROJECT --attach)"),
        })
        .collect();
    let (last, rest) = places.split_last()?;
    let rest = if rest.is_empty() { String::new() } else { format!("{} or ", rest.join(", ")) };
    Some(format!("/{word} works in {rest}{last}."))
}

pub(crate) fn group(name: &str) -> Option<Group> {
    ALL.iter().find(|known| known.name == name).map(|known| known.group)
}

/// The command behind a key.
pub(crate) fn of_press(press: Press) -> (&'static str, &'static str) {
    match press {
        Press::Mode => ("mode", "next"),
        Press::Models => ("model", ""),
        Press::Background => ("background", ""),
        Press::Rewind => ("rewind", ""),
        Press::Keys => ("keys", "card"),
        Press::Now => ("queue", "now"),
        Press::TakeBack => ("queue", "back"),
        Press::Helpers => ("helpers", ""),
    }
}

/// The keys that do something where these commands are, from the single table in `eva_tui::keymap`.
/// In tmux Ctrl+B has to be pressed twice.
pub(crate) fn keys_with(commands: &[Command], surface: Surface, tmux: bool) -> Vec<(eva_tui::keymap::KeyGroup, &'static str, &'static str)> {
    eva_tui::keymap::keys_for(commands, tmux, surface == Work)
}



#[cfg(test)]
mod tests {
    use super::*;
    use eva_tui::{parse_command, Typed};


    #[test]
    fn the_card_has_only_keys_that_do_something() {
        let keys = |commands: Vec<Command>, surface, tmux| keys_with(&commands, surface, tmux).iter().map(|(_, keys, _)| *keys).collect::<Vec<_>>();
        let local = keys(commands_for(Local), Local, false);
        assert!(!local.contains(&"Ctrl+B") && local.contains(&"Esc Esc"), "{local:?}");
    }




    #[test]
    fn the_readme_of_the_agent_names_every_command_and_no_other() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        // In the Eva workspace that file has another name.
        let own = std::fs::read_to_string(format!("{root}/dist-notes/agent/README.md"));
        let readme = own.or_else(|_| std::fs::read_to_string(format!("{root}/README.md"))).unwrap();
        let list = readme.split("<!-- commands -->").nth(1).unwrap();
        let mut named: Vec<&str> = list.split('`').filter_map(|word| word.strip_prefix('/')).collect();
        let mut there: Vec<_> = ALL.iter().filter(|known| known.on.contains(&Local) && !known.help.is_empty()).map(|known| known.name).collect();
        named.sort_unstable();
        there.sort_unstable();
        assert_eq!(named, there);
    }


    #[test]
    fn btw_multi_word_aliases_work_when_typed() {
        let list = commands_for(Local);
        assert_eq!(parse_command("/by the way what is 2+2?", &list), Typed::Command { name: "btw".into(), rest: "what is 2+2?".into() });
        assert_eq!(parse_command("/side question what is 2+2?", &list), Typed::Command { name: "btw".into(), rest: "what is 2+2?".into() });
    }
}
