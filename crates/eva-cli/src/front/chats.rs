//! The one list of earlier conversations: folder chats, chats with the running Eva, and Work
//! sessions, newest first, plus search across all three.

use crate::chat::since;
use crate::ConfiguredLane;
use eva_agent::chats;
use eva_harness::Glance;
use eva_harness::{Message as Said, SessionRecord};
#[cfg(test)]
use eva_tui::{Row, Table};
use eva_tui::{Item, Keys, Screen};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

const SEARCH_LIMIT: usize = 40;
const LINE_CHARS: usize = 160;

/// One earlier conversation across folder chats, chats with the running Eva, and Work sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// Kept in a file on this computer (`work-native/*.jsonl` or `sessions/*.jsonl`).
    Local(Glance),
}

impl Entry {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Local(chat) => &chat.id,
        }
    }

    pub(crate) fn title(&self) -> String {
        match self {
            Self::Local(chat) => title(chat),
        }
    }

    pub(crate) fn used_ms(&self) -> u64 {
        match self {
            Self::Local(chat) => chat.used_ms,
        }
    }

    /// Folder path of this conversation, when known.
    pub(crate) fn folder_path(&self) -> Option<std::path::PathBuf> {
        match self {
            Self::Local(chat) => chat.workspace.as_deref().map(|p| std::path::PathBuf::from(chats::clean_folder_str(p))),
        }
    }

    /// Short display label of the folder.
    pub(crate) fn folder_label(&self) -> Option<String> {
        match self {
            Self::Local(chat) => chat.workspace.as_deref().map(super::resume_list::clean_short_folder),
        }
    }

    pub(crate) fn when_label(&self) -> String {
        match self {
            Self::Local(chat) => since(chat.used_ms / 1000),
        }
    }

    pub(crate) fn model_label(&self, lanes: &[ConfiguredLane]) -> String {
        match self {
            Self::Local(chat) => super::resume_list::local_model_label(chat, lanes),
        }
    }

    pub(crate) fn is_run(&self) -> bool {
        match self {
            Self::Local(chat) => chats::meta_of(&chat.file).is_run(),
        }
    }

    pub(crate) fn put_away_input(&self) -> chats::PutAwayInput {
        match self {
            Self::Local(chat) => {
                let meta = chats::meta_of(&chat.file);
                let held_open = chat
                    .file
                    .parent()
                    .is_some_and(|dir| eva_harness::holder(dir, &chat.id).is_some());
                chats::PutAwayInput {
                    used_secs: chat.used_ms / 1000,
                    restored_secs: meta.restored_at,
                    is_run: meta.is_run(),
                    pinned: meta.pinned,
                    active: held_open,
                    waiting: false,
                    explicitly_archived: meta.archived_at.is_some(),
                    finished_unseen: false,
                }
            }
        }
    }

    pub(crate) fn mark_archived_in_memory(&mut self, archived: bool, _now: u64) {
        let _ = archived;
    }

    /// Whether this conversation belongs to `folder`.
    pub(crate) fn in_folder(&self, folder: &Path) -> bool {
        let fits = |path: &Path| chats::same_folder(path, folder);
        match self {
            Self::Local(chat) => chat.workspace.as_deref().is_some_and(|at| fits(Path::new(at))),
        }
    }


    #[cfg(test)]
    fn row(&self, everywhere: bool, lanes: &[ConfiguredLane]) -> Row {
        let title_room = if everywhere { 36 } else { 48 };
        match self {
            Self::Local(chat) => {
                let model = self.model_label(lanes);
                let place = if everywhere {
                    chat.workspace.as_deref().map(|path| eva_tui::clip_start(&crate::chat::short_folder(Path::new(path)), 24)).unwrap_or_default()
                } else {
                    String::new()
                };
                Row::new(&[&eva_tui::clip(&title(chat), title_room), &since(chat.used_ms / 1000), &eva_tui::clip(&model, 20), &place])
            }
        }
    }
}




pub(crate) fn title(chat: &Glance) -> String {
    chat.title.clone().unwrap_or_else(|| "Chat without a title".into())
}

/// The chats of this folder in which something was said, the newest first.
pub(crate) fn of_folder(data: &Path, folder: &Path) -> Vec<Glance> {
    chats::all(data).into_iter().filter(|chat| chat.title.is_some()).filter(chats::of_folder(folder)).collect()
}


pub(crate) fn merge(local: Vec<Glance>) -> Vec<Entry> {
    local.into_iter().filter(|chat| chat.title.is_some()).map(Entry::Local).collect()
}



/// Let the person choose a chat to go on with. `find` narrows the list from the start.
#[allow(dead_code)]
pub(crate) fn choose<K: Keys, W: Write>(screen: &mut Screen<K, W>, data: &Path, folder: &Path, find: &str) -> io::Result<Option<Entry>> {
    use super::resume_list::Conversations;
    super::resume_list::choose(screen, data, folder, find, Conversations::Load).map(|c| c.entry)
}








/// A match in an earlier chat of this folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderHit {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) line: String,
    pub(crate) used_ms: u64,
}

impl FolderHit {
    pub(crate) fn item(&self) -> Item {
        let ago = since(self.used_ms);
        let detail = if ago.is_empty() { self.line.clone() } else { format!("{ago} · {}", self.line) };
        Item::new(&self.title, detail)
    }
}

/// Search earlier chats of this folder for every word in `words`.
pub(crate) fn find_in_folder(data: &Path, folder: &Path, words: &str) -> Vec<FolderHit> {
    let terms: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for chat in of_folder(data, folder) {
        let Some((line, ts_ms)) = match_local_file(&chat, &terms) else { continue };
        let used_ms = if ts_ms > 0 { ts_ms } else { chat.used_ms };
        hits.push(FolderHit { id: chat.id.clone(), title: title(&chat), line, used_ms });
        if hits.len() == SEARCH_LIMIT {
            break;
        }
    }
    hits.sort_by(|a, b| b.used_ms.cmp(&a.used_ms).then_with(|| b.id.cmp(&a.id)));
    hits
}

fn match_local_file(chat: &Glance, terms: &[String]) -> Option<(String, u64)> {
    let mut best: Option<(String, u64)> = None;
    if let Ok(file) = std::fs::File::open(&chat.file) {
        for raw in BufReader::new(file).lines().map_while(Result::ok) {
            let lower = raw.to_lowercase();
            if !terms.iter().all(|w| lower.contains(w.as_str())) {
                continue;
            }
            if let Ok(SessionRecord::Message { timestamp_ms, message, .. }) = SessionRecord::read(raw.trim()) {
                let text = match message {
                    Said::User { content, .. } if message.begins_job() => content.to_string(),
                    Said::Assistant { content, .. } => content.to_string(),
                    _ => continue,
                };
                let text_lower = text.to_lowercase();
                if terms.iter().all(|w| text_lower.contains(w.as_str())) {
                    best = Some((snippet(&text, terms), timestamp_ms));
                }
            }
        }
    }
    if best.is_some() {
        return best;
    }
    let name = title(chat);
    let lower = name.to_lowercase();
    terms.iter().all(|w| lower.contains(w.as_str())).then_some((name, chat.used_ms))
}

fn snippet(content: &str, words: &[String]) -> String {
    let hits = |line: &str| {
        let lower = line.to_lowercase();
        words.iter().filter(|w| lower.contains(w.as_str())).count()
    };
    let mut best = ("", 0);
    for line in content.lines() {
        let count = hits(line);
        if count > best.1 {
            best = (line.trim(), count);
        }
    }
    let line = best.0;
    if line.chars().count() <= LINE_CHARS {
        return line.to_string();
    }
    let lower = line.to_lowercase();
    let first = words.iter().filter_map(|w| lower.find(w.as_str())).min().unwrap_or(0);
    let start = lower[..first].chars().count().saturating_sub(LINE_CHARS / 4);
    let cut: String = line.chars().skip(start).take(LINE_CHARS).collect();
    let more = start + LINE_CHARS < line.chars().count();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, cut.trim(), if more { "…" } else { "" })
}


#[cfg(test)]
mod row_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn all_folders_keeps_folder_and_model_when_the_path_is_long() {
        let chat = Glance {
            file: PathBuf::from("/home/user/data/chats/c1.jsonl"),
            id: "c1".into(),
            workspace: Some("/home/user/very/deep/nested/workspace/path/with/many/parts/demo-shop".into()),
            model: Some("demo:gemini-4-neon".into()),
            lane: None,
            title: Some("Do you remember the word TWO from before? Answer with just ONE word.".into()),
            used_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
        };
        let table = Table {
            title: "Chats in all folders".into(),
            rows: vec![Entry::Local(chat).row(true, &[])],
            gives_way: vec![2, 3],
            ..Table::default()
        };
        let wide: Vec<String> = table.view(110, 12).iter().map(eva_tui::Line::plain).collect();
        assert!(wide[1].contains("gemini-4-neon") && wide[1].contains("demo-shop") && wide[1].contains('…'), "{wide:?}");
        let narrow: Vec<String> = table.view(80, 12).iter().map(eva_tui::Line::plain).collect();
        assert!(narrow[1].contains("demo-shop"), "{narrow:?}");
    }

    #[test]
    fn find_in_folder_searches_only_chats_of_that_folder() {
        let data = tempfile::tempdir().unwrap();
        let here = data.path().join("demo-repo");
        let other = data.path().join("other-repo");
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let (mut s1, _h1) = chats::create(data.path(), &here.to_string_lossy(), "terminal").unwrap();
        s1.use_model("local/demo", Default::default()).unwrap();
        s1.append_message(Said::user("Fix the copper kettle pricing")).unwrap();
        s1.append_message(Said::assistant("Updated the kettle rounding.", None, Vec::new())).unwrap();
        let id1 = s1.id().to_string();

        let (mut s2, _h2) = chats::create(data.path(), &other.to_string_lossy(), "terminal").unwrap();
        s2.use_model("local/demo", Default::default()).unwrap();
        s2.append_message(Said::user("Fix the copper kettle elsewhere")).unwrap();

        let hits = find_in_folder(data.path(), &here, "copper kettle");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, id1);
        assert!(hits[0].line.contains("copper kettle"));
        assert!(find_in_folder(data.path(), &here, "missing word").is_empty());
    }
}
