//! What the message line of a chat knows about files, the clipboard and what "@" can name.

use super::files::Files;
use crate::clipboard::{Board, Copied};
use crate::eva_data_dir;
use eva_files::{check, check_together, clean_name, is_document, Kind, Place, EMPTY, WRONG_KIND};
use eva_tui::{dropped_paths, Attached, Clipboard, Helper, Mention, Mentions, Taken};
use eva_video::Machine;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Rows behind "@": files, and what the running Eva has.
const MOST_FILES: usize = 7;
/// A copied picture that nobody sent goes away after a day, and with the chat when that ends well.
const UNSENT: Duration = Duration::from_secs(24 * 60 * 60);

/// Who gets the files of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    /// A model that this command talks to by itself.
    Model,
}

/// The file as it goes along with a message, or why it cannot, in the words of the web page. As
/// there, a picture that is too large or of a kind such as HEIC goes as a copy that models take.
pub(crate) fn attached(path: &Path, to: To, pasted: &mut Pasted) -> Result<Attached, String> {
    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let failed = |e: std::io::Error| format!("Could not read {name}: {e}");
    let about = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("There is no file at {}.", path.display()),
        _ => failed(e),
    })?;
    if about.is_dir() {
        return Err(format!("{name} is a folder. Attach the files in it, or name it with @ when it belongs to the project."));
    }
    if !about.is_file() {
        return Err(WRONG_KIND.into());
    }
    let kind = Kind::of_file(path).map_err(failed)?;
    if let Some(copy) = pasted.fitting(path) {
        let ending = copy.extension().unwrap_or_default().to_string_lossy();
        let name = Path::new(&name).with_extension(ending.as_ref()).to_string_lossy().into_owned();
        return Ok(Attached { word: "Picture", name, path: copy });
    }
    let other = std::fs::File::open(path).ok().and_then(|file| {
        let mut head = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, 64), &mut head).ok()?;
        eva_files::other_picture(&head)
    });
    let allow_other_picture = kind == Kind::Other;
    if let Some(other) = other.filter(|_| allow_other_picture) {
        return Err(format!("This is a {other} picture, and no program here can turn it into another kind. Save it as PNG or JPEG and add it again."));
    }
    match (to, kind) {
        _ if about.len() == 0 => return Err(EMPTY.into()),
        (To::Model, Kind::Sound(_)) => return Err(WRONG_KIND.into()),
        (To::Model, Kind::Other) if !is_document(&name) => return Err(WRONG_KIND.into()),
        (To::Model, _) => check(kind, about.len(), Place::Work)?,
    }
    let word = if is_document(&name) && kind == Kind::Other { "Document" } else { kind.word() };
    Ok(Attached { word, name, path: std::path::absolute(path).map_err(|e| e.to_string())? })
}

/// The programs of this computer. A test has none.
fn machine() -> Box<dyn Machine> {
    #[cfg(test)]
    return Box::new(tests::NoPrograms);
    #[cfg(not(test))]
    Box::new(eva_video::ThisComputer { limit: Duration::from_secs(30) })
}

/// Refuse more than one message can carry.
pub(crate) fn together(files: &[Attached]) -> Result<(), String> {
    let size = |file: &Attached| std::fs::metadata(&file.path).map_or(0, |m| m.len() as i64);
    check_together(files.iter().map(size))
}

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// Copied pictures, and copies of files, that wait to be sent. They go away with it.
pub(crate) struct Pasted {
    folder: PathBuf,
    count: usize,
    /// The programs that make a picture smaller.
    machine: Box<dyn Machine>,
}

impl Pasted {
    pub(crate) fn new() -> Self {
        let own = if cfg!(test) { std::env::temp_dir().join("eva-test") } else { eva_data_dir() };
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        // The clock of a Mac counts whole microseconds, and two chats of one program can begin in the same one.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self { folder: own.join("terminal").join("pasted").join(format!("{}-{now}-{next}", std::process::id())), count: 0, machine: machine() }
    }

    /// A copy of a picture that does not go as it is.
    fn fitting(&mut self, path: &Path) -> Option<PathBuf> {
        let start = std::sync::atomic::AtomicBool::new(false);
        if !eva_files::is_unfit(path) {
            return None;
        }
        let place = self.next().ok()?;
        eva_files::fitting(path, &place, self.machine.as_ref(), &start)
    }

    /// A file among the temporary ones can be gone before the message is sent: macOS takes the
    /// picture of a screenshot away as soon as its small preview goes. So a copy waits instead.
    fn keep(&mut self, mut file: Attached) -> Attached {
        let temporary = std::env::temp_dir();
        let below = |folder: &Path| file.path.starts_with(folder) && !file.path.starts_with(&self.folder);
        if !below(&temporary) && !std::fs::canonicalize(&temporary).is_ok_and(|folder| below(&folder)) {
            return file;
        }
        if let Ok(place) = self.next() {
            let copy = place.with_extension(file.path.extension().unwrap_or_default());
            if std::fs::copy(&file.path, &copy).is_ok() {
                file.path = copy;
            }
        }
        file
    }

    /// Chats that ended in the middle left their pictures behind.
    fn sweep(&self) {
        for old in self.folder.parent().and_then(|all| std::fs::read_dir(all).ok()).into_iter().flatten().flatten() {
            let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok());
            if age.is_some_and(|age| age > UNSENT) {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
    }

    /// A place for the next one, without the ending of its kind.
    pub(crate) fn next(&mut self) -> std::io::Result<PathBuf> {
        if self.count == 0 {
            self.sweep();
        }
        let mut private = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
        private.recursive(true).create(&self.folder)?;
        self.count += 1;
        Ok(self.folder.join(format!("picture-{}", self.count)))
    }

    /// Save a pasted text as a private `.txt` file that goes along with the next message.
    pub(crate) fn next_text(&mut self, text: &str) -> std::io::Result<PathBuf> {
        use std::io::Write;
        if self.count == 0 {
            self.sweep();
        }
        let mut private = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
        private.recursive(true).create(&self.folder)?;
        self.count += 1;
        let path = self.folder.join(format!("pasted-{}.txt", self.count));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path)?.write_all(text.as_bytes())?;
        Ok(path)
    }
}

impl Drop for Pasted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Where the chat is. It changes while the chat goes on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Here {
    /// The folder that "@" finds files in.
    pub(crate) folder: Option<PathBuf>,
}

pub(crate) struct ChatHelper {
    to: To,
    board: Board,
    pasted: Pasted,
    here: Arc<Mutex<Here>>,
    files: Option<Files>,
    /// What was found for the last word, so that nothing is looked through twice.
    last: Option<(Here, String, Mentions)>,
}

impl ChatHelper {

    pub(crate) fn new(to: To, here: Arc<Mutex<Here>>) -> Self {
        Self { to, board: Board::here(), pasted: Pasted::new(), here, files: None, last: None }
    }

    /// As many of these files as can go along, like on the web page.
    fn all(&mut self, paths: &[PathBuf], there: &[Attached]) -> Taken {
        let mut all = there.to_vec();
        let mut whys: Vec<String> = Vec::new();
        for path in paths {
            let new = attached(path, self.to, &mut self.pasted).and_then(|file| {
                all.push(file);
                together(&all).inspect_err(|_| drop(all.pop()))
            });
            match new {
                Ok(()) => {
                    let file = all.pop().map(|file| self.pasted.keep(file));
                    all.extend(file);
                }
                Err(why) if paths.len() == 1 => whys.push(why),
                Err(why) => {
                    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
                    whys.push(format!("{name}: {why}"));
                }
            }
        }
        Taken { files: all.split_off(there.len()), why: whys.join("\n") }
    }
}

impl Helper for ChatHelper {
    fn dropped(&mut self, text: &str, there: &[Attached]) -> Option<Taken> {
        dropped_paths(text, home().as_deref()).map(|paths| self.all(&paths, there))
    }

    fn named(&mut self, paths: &[PathBuf], there: &[Attached]) -> Taken {
        self.all(paths, there)
    }

    fn clipboard(&mut self, there: &[Attached]) -> Clipboard {
        let place = match self.pasted.next() {
            Ok(place) => place,
            Err(e) => return Clipboard::Nothing(format!("Could not save the picture: {e}")),
        };
        match self.board.read(&place) {
            Copied::Files(paths) => Clipboard::Files(self.all(&paths, there)),
            Copied::Picture(path) => {
                let mut taken = self.all(&[path], there);
                // It has no name that would tell anything.
                taken.files.iter_mut().for_each(|file| file.name.clear());
                Clipboard::Files(taken)
            }
            Copied::Text(text) => Clipboard::Text(text),
            Copied::Nothing(why) => Clipboard::Nothing(why.into()),
        }
    }

    fn mentions(&mut self, typed: &str) -> Mentions {
        let here = self.here.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((_, _, found)) = self.last.as_ref().filter(|(at, word, found)| *at == here && word == typed && !found.more) {
            return found.clone();
        }
        if self.files.as_ref().map(Files::root) != here.folder.as_deref() {
            self.files = here.folder.clone().map(Files::below);
        }
        let mut found = Mentions::default();
        if let Some(files) = &mut self.files {
            let files = files.find(typed, MOST_FILES);
            found.more = files.more;
            found.rows = files.paths.into_iter().map(|path| match path.strip_suffix('/') {
                Some(folder) => Mention { name: folder.into(), folder: true, ..Mention::default() },
                None => Mention { name: path, ..Mention::default() },
            }).collect();
        }
        self.last = Some((here, typed.into(), found.clone()));
        found
    }


    fn can_attach_text(&self) -> bool {
        true
    }

    fn attach_text(&mut self, text: &str, there: &[Attached]) -> Taken {
        let path = match self.pasted.next_text(text) {
            Ok(path) => path,
            Err(e) => return Taken { why: format!("Could not save the pasted text: {e}"), ..Taken::default() },
        };
        let mut taken = self.all(&[path.clone()], there);
        if taken.files.is_empty() {
            let _ = std::fs::remove_file(&path);
        } else {
            let size = eva_tui::paste_size(text);
            for file in &mut taken.files {
                file.word = "Pasted file";
                file.name = size.clone();
            }
        }
        taken
    }
}








/// The name a file goes along with. A copied picture has none of its own.
pub(crate) fn sent_name(file: &Attached) -> String {
    if file.word == "Pasted file" {
        if let Some(name) = file.path.file_name().map(|n| n.to_string_lossy().into_owned()) {
            return name;
        }
    }
    let ending = file.path.extension().map_or("png".into(), |ending| ending.to_string_lossy());
    if file.name.is_empty() { format!("picture.{ending}") } else { file.name.clone() }
}


#[cfg(test)]
mod tests {
    use super::*;
    use eva_video::Failed;
    use std::ffi::OsString;
    use std::sync::atomic::AtomicBool;



    pub(super) struct NoPrograms;
    impl Machine for NoPrograms {
        fn program(&self, _: &str) -> Option<PathBuf> {
            None
        }
        fn run(&self, _: &Path, _: &[OsString], _: &AtomicBool) -> Result<Vec<u8>, Failed> {
            Err(Failed::NotDone("no".into()))
        }
    }

    /// Has sips, which writes a small picture.
    struct Sips;
    impl Machine for Sips {
        fn program(&self, name: &str) -> Option<PathBuf> {
            (name == "sips").then(|| name.into())
        }
        fn run(&self, _: &Path, args: &[OsString], _: &AtomicBool) -> Result<Vec<u8>, Failed> {
            std::fs::write(args.last().unwrap(), b"\xff\xd8\xffsmall").unwrap();
            Ok(Vec::new())
        }
    }

    fn helper(to: To, machine: Box<dyn Machine>) -> ChatHelper {
        let mut helper = ChatHelper::new(to, Arc::default());
        helper.pasted.machine = machine;
        helper
    }

    #[test]
    fn of_several_files_those_go_that_can_and_the_others_say_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mut chat = helper(To::Model, Box::new(NoPrograms));
        let (notes, song) = (file("notes.txt", b"hello"), file("song.mp3", b"ID3\x03\0\0"));
        let taken = chat.named(&[notes.clone(), song.clone(), dir.path().join("gone.txt")], &[]);
        assert_eq!(taken.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["notes.txt"]);
        assert!(taken.why.starts_with(&format!("song.mp3: {WRONG_KIND}\ngone.txt: There is no file at ")), "{}", taken.why);
        assert_eq!(chat.named(&[song.clone()], &[]).why, WRONG_KIND);
        // The ninth is refused, and the first eight go.
        let taken = chat.named(&vec![notes; 9], &[]);
        assert_eq!((taken.files.len(), taken.why.contains("8 files")), (8, true));
    }

    #[test]
    fn a_photo_of_another_kind_goes_as_a_copy_or_says_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("Door.HEIC");
        std::fs::write(&photo, b"\0\0\0\x18ftypheic\0\0\0\0rest").unwrap();
        let target = To::Model;
        let taken = helper(target, Box::new(Sips)).named(&[photo.clone()], &[]);
        assert_eq!((taken.files[0].word, taken.files[0].name.as_str(), taken.why.as_str()), ("Picture", "Door.jpg", ""));
        assert!(taken.files[0].path.ends_with("picture-1.jpg"));
        let why = helper(target, Box::new(NoPrograms)).named(&[photo.clone()], &[]).why;
        assert!(why.contains("HEIC picture") && why.contains("PNG or JPEG"), "{why}");
    }

    #[test]
    fn a_temporary_file_can_go_away_before_the_message_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let shot = dir.path().join("Screenshot 1.png");
        std::fs::write(&shot, b"\x89PNG\r\n\x1a\nblue").unwrap();
        let mut chat = helper(To::Model, Box::new(NoPrograms));
        let taken = chat.named(&[shot.clone()], &[]);
        std::fs::remove_file(&shot).unwrap();
        assert_eq!(taken.files[0].name, "Screenshot 1.png");
        assert_eq!(std::fs::read(&taken.files[0].path).unwrap(), b"\x89PNG\r\n\x1a\nblue");
        let copy = taken.files[0].path.clone();
        drop(chat);
        assert!(!copy.exists(), "the copy goes with the chat");
    }

    #[test]
    fn pasted_text_can_be_attached_as_a_text_file_and_goes_away_with_the_chat() {
        let mut chat = helper(To::Model, Box::new(NoPrograms));
        assert!(chat.can_attach_text());
        let body = "row\n".repeat(200);
        let taken = chat.attach_text(&body, &[]);
        assert!(taken.why.is_empty(), "{}", taken.why);
        assert_eq!(taken.files.len(), 1);
        assert_eq!(taken.files[0].word, "Pasted file");
        assert_eq!(eva_tui::labels(&taken.files), ["[Pasted file · 200 lines]"]);
        assert_eq!(sent_name(&taken.files[0]), "pasted-1.txt");
        assert_eq!(std::fs::read_to_string(&taken.files[0].path).unwrap(), body);
        let path = taken.files[0].path.clone();
        drop(chat);
        assert!(!path.exists(), "the saved paste goes with the chat");
    }
}
