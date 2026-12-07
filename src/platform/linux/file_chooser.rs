//! The file dialogs on Linux: the desktop's own file chooser, asked for
//! through xdg-desktop-portal over D-Bus (GNOME, KDE and the other desktops
//! each show theirs). The wording of a dialog ([`Ask`]) and the reading of
//! its answer are plain code; [`Portal`] is the one seam that talks to D-Bus.

use crate::platform::FileType;

/// A type of file the chooser offers: its name and its glob patterns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub label: String,
    pub globs: Vec<String>,
}

/// What the chooser is asked to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Choose an existing file (or, with `directory`, a folder): titled
    /// `title`, its button saying `accept` (the desktop's word when empty),
    /// opened in `folder` (the desktop's choice when empty).
    Open { title: String, accept: String, folder: String, filters: Vec<Filter>, directory: bool },
    /// Choose where to save: suggesting the name `name`, opened in
    /// `folder` (the desktop's choice when empty).
    Save { name: String, folder: String, filters: Vec<Filter> },
}

/// What the chooser answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The URI of the file or folder chosen.
    Chosen(String),
    /// The person closed it without choosing.
    Cancelled,
}

/// The desktop's file chooser: Err when it could not be shown (no portal,
/// no session bus, or the portal failed).
pub trait Portal {
    fn ask(&self, ask: &Ask) -> Result<Answer, ()>;
}

/// The desktop's file chooser through xdg-desktop-portal's FileChooser
/// interface on the session bus. Each ask waits on the calling thread for
/// the answer, as the Windows and macOS dialogs wait while they are open.
pub struct DesktopPortal;

impl Portal for DesktopPortal {
    fn ask(&self, ask: &Ask) -> Result<Answer, ()> {
        futures_lite::future::block_on(ask_portal(ask))
    }
}

/// `ask` sent to the portal and its answer.
async fn ask_portal(ask: &Ask) -> Result<Answer, ()> {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
    let to_portal = |filters: &[Filter]| -> Vec<FileFilter> { filters.iter().map(|f| f.globs.iter().fold(FileFilter::new(&f.label), |p, g| p.glob(g))).collect() };
    let non_empty = |s: &str| Some(s).filter(|s| !s.is_empty()).map(str::to_owned);
    let request = match ask {
        Ask::Open { title, accept, folder, filters, directory } => {
            SelectedFiles::open_file()
                .title(title.as_str())
                .accept_label(non_empty(accept).as_deref())
                .modal(true)
                .multiple(false)
                .directory(*directory)
                .filters(to_portal(filters))
                .current_folder::<String>(non_empty(folder))
                .map_err(drop)?
                .send()
                .await
        }
        Ask::Save { name, folder, filters } => {
            SelectedFiles::save_file()
                .modal(true)
                .current_name(name.as_str())
                .filters(to_portal(filters))
                .current_folder::<String>(non_empty(folder))
                .map_err(drop)?
                .send()
                .await
        }
    };
    match request.and_then(|r| r.response()) {
        Ok(files) => files.uris().first().map(|u| Answer::Chosen(u.as_str().to_owned())).ok_or(()),
        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => Ok(Answer::Cancelled),
        Err(_) => Err(()),
    }
}

/// An Open dialog: Ok(None) when cancelled, Err when it could not be shown.
pub fn open(portal: &dyn Portal, title: &str, kinds: &[FileType], folder: &str) -> Result<Option<String>, ()> {
    let ask = Ask::Open { title: title.into(), accept: String::new(), folder: folder.into(), filters: filters(kinds), directory: false };
    chosen_path(portal.ask(&ask)?)
}

/// A Save dialog listing the types `kinds`, suggesting `default_name`
/// (a whole path opens in its folder; a bare name in `folder`, the
/// desktop's choice when empty): the chosen path, `extension` added when
/// its name has none; None when cancelled or not shown.
pub fn save(portal: &dyn Portal, kinds: &[FileType], extension: &str, default_name: &str, folder: &str) -> Option<String> {
    let path = std::path::Path::new(default_name);
    let (folder, name) = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => (parent.display().to_string(), name.to_string_lossy().into_owned()),
        _ => (folder.to_string(), default_name.to_string()),
    };
    let mut ask = Ask::Save { name, folder, filters: filters(kinds) };
    loop {
        let chosen = chosen_path(portal.ask(&ask).ok()?).ok()??;
        let full = with_extension(chosen.clone(), extension);
        let full_path = std::path::Path::new(&full);
        // The chooser checked for overwriting the name as typed, not the one
        // with the extension added: if that one exists, ask again with it so
        // the chooser's own overwrite check runs.
        if full == chosen || !full_path.exists() {
            return Some(full);
        }
        let (Some(parent), Some(name)) = (full_path.parent(), full_path.file_name()) else { return Some(full) };
        let Ask::Save { filters, .. } = ask else { unreachable!() };
        ask = Ask::Save { name: name.to_string_lossy().into_owned(), folder: parent.display().to_string(), filters };
    }
}

/// A folder dialog titled `title`, its button saying `ok`: the chosen
/// folder, or None when cancelled or not shown.
pub fn folder(portal: &dyn Portal, title: &str, ok: &str) -> Option<String> {
    let ask = Ask::Open { title: title.into(), accept: ok.into(), folder: String::new(), filters: Vec::new(), directory: true };
    chosen_path(portal.ask(&ask).ok()?).ok()?
}

/// `path` with `.ext` added when its name has no extension (`*` or empty:
/// nothing to add).
fn with_extension(path: String, ext: &str) -> String {
    if ext.is_empty() || ext == "*" || std::path::Path::new(&path).extension().is_some() {
        return path;
    }
    format!("{path}.{ext}")
}

/// The chooser's filters for the types `kinds`, in their order.
fn filters(kinds: &[FileType]) -> Vec<Filter> {
    kinds.iter().map(|k| Filter { label: k.name.into(), globs: vec![glob(k.extension)] }).collect()
}

/// The glob pattern of the files with the extension `ext` ("*" or empty:
/// any file).
fn glob(ext: &str) -> String {
    if ext.is_empty() || ext == "*" {
        "*".into()
    } else {
        format!("*.{ext}")
    }
}

/// The path of the chosen file: Ok(None) when cancelled, Err when the
/// answer is not a local file (`file://`) URI.
fn chosen_path(answer: Answer) -> Result<Option<String>, ()> {
    match answer {
        Answer::Cancelled => Ok(None),
        Answer::Chosen(uri) => file_uri_path(&uri).map(Some).ok_or(()),
    }
}

/// The local path of a `file://` URI, its percent escapes decoded; None
/// for any other URI or a path that is not UTF-8.
fn file_uri_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // An empty authority or "localhost": this machine.
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{ANY_FILE, CSV_FILE, JSON_FILE};
    use std::cell::RefCell;

    /// A chooser that notes what it was asked and gives a set answer.
    struct FakePortal {
        answers: RefCell<Vec<Result<Answer, ()>>>,
        asked: RefCell<Vec<Ask>>,
    }

    impl FakePortal {
        fn answering(answer: Result<Answer, ()>) -> Self {
            Self::answering_in_turn(vec![answer])
        }
        /// A chooser giving `answers` in turn, the last one again after that.
        fn answering_in_turn(answers: Vec<Result<Answer, ()>>) -> Self {
            FakePortal { answers: RefCell::new(answers), asked: RefCell::new(Vec::new()) }
        }
        fn asked(&self) -> Vec<Ask> {
            self.asked.borrow().clone()
        }
    }

    impl Portal for FakePortal {
        fn ask(&self, ask: &Ask) -> Result<Answer, ()> {
            self.asked.borrow_mut().push(ask.clone());
            let mut answers = self.answers.borrow_mut();
            if answers.len() > 1 { answers.remove(0) } else { answers[0].clone() }
        }
    }

    fn filter(label: &str, glob: &str) -> Filter {
        Filter { label: label.into(), globs: vec![glob.into()] }
    }

    #[test]
    fn an_open_dialog_asks_for_one_file_of_the_types_in_the_folder_and_gives_its_path() {
        let portal = FakePortal::answering(Ok(Answer::Chosen("file:///home/u/My%20Traces/r%C3%A9sum%C3%A9.json".into())));
        let chosen = open(&portal, "Open a trace", &[JSON_FILE, ANY_FILE], "/home/u/My Traces");
        assert_eq!(chosen, Ok(Some("/home/u/My Traces/résumé.json".into())), "the URI's path, decoded");
        let filters = vec![filter("JSON", "*.json"), filter("All files", "*")];
        assert_eq!(portal.asked(), [Ask::Open { title: "Open a trace".into(), accept: String::new(), folder: "/home/u/My Traces".into(), filters, directory: false }]);
    }

    #[test]
    fn an_open_dialog_cancelled_gives_nothing_and_one_that_cannot_be_shown_says_so() {
        assert_eq!(open(&FakePortal::answering(Ok(Answer::Cancelled)), "Open", &[], ""), Ok(None));
        assert_eq!(open(&FakePortal::answering(Err(())), "Open", &[], ""), Err(()), "no portal: the caller shows why");
        let remote = FakePortal::answering(Ok(Answer::Chosen("sftp://host/a.json".into())));
        assert_eq!(open(&remote, "Open", &[], ""), Err(()), "not a local file: nothing it can open");
    }

    #[test]
    fn a_save_dialog_suggests_the_name_in_its_folder_and_adds_the_extension_a_typed_name_lacks() {
        let portal = FakePortal::answering(Ok(Answer::Chosen("file:///home/u/Documents/report".into())));
        let chosen = save(&portal, &[CSV_FILE], "csv", "/home/u/Documents/disk 2026.csv", "");
        assert_eq!(chosen, Some("/home/u/Documents/report.csv".into()));
        let asked = Ask::Save { name: "disk 2026.csv".into(), folder: "/home/u/Documents".into(), filters: vec![filter("CSV", "*.csv")] };
        assert_eq!(portal.asked(), [asked]);
        let named = FakePortal::answering(Ok(Answer::Chosen("file:///tmp/r.txt".into())));
        assert_eq!(save(&named, &[CSV_FILE], "csv", "a.csv", "/srv"), Some("/tmp/r.txt".into()), "a name with an extension stays");
        assert_eq!(named.asked(), [Ask::Save { name: "a.csv".into(), folder: "/srv".into(), filters: vec![filter("CSV", "*.csv")] }], "a bare name opens in the folder given");
    }

    #[test]
    fn a_save_dialog_cancelled_or_not_shown_gives_nothing() {
        assert_eq!(save(&FakePortal::answering(Ok(Answer::Cancelled)), &[CSV_FILE], "csv", "a.csv", ""), None);
        assert_eq!(save(&FakePortal::answering(Err(())), &[CSV_FILE], "csv", "a.csv", ""), None);
    }

    #[test]
    fn a_folder_dialog_asks_for_a_folder_with_its_title_and_button_and_gives_its_path() {
        let portal = FakePortal::answering(Ok(Answer::Chosen("file:///home/u/Traces".into())));
        assert_eq!(folder(&portal, "Choose the trace folder", "Choose"), Some("/home/u/Traces".into()));
        let asked = Ask::Open { title: "Choose the trace folder".into(), accept: "Choose".into(), folder: String::new(), filters: vec![], directory: true };
        assert_eq!(portal.asked(), [asked]);
        assert_eq!(folder(&FakePortal::answering(Ok(Answer::Cancelled)), "Choose", "Choose"), None);
        assert_eq!(folder(&FakePortal::answering(Err(())), "Choose", "Choose"), None);
    }

    #[test]
    fn a_save_dialog_asks_again_when_the_added_extension_names_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("file-chooser-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report.csv"), "kept").unwrap();
        let folder = dir.display().to_string();
        let bare = Ok(Answer::Chosen(format!("file://{folder}/report")));
        let confirmed = Ok(Answer::Chosen(format!("file://{folder}/report.csv")));
        let portal = FakePortal::answering_in_turn(vec![bare, confirmed]);
        let chosen = save(&portal, &[CSV_FILE], "csv", "disk.csv", &folder);
        assert_eq!(chosen, Some(format!("{folder}/report.csv")), "the file the user confirmed");
        let again = Ask::Save { name: "report.csv".into(), folder: folder.clone(), filters: vec![filter("CSV", "*.csv")] };
        assert_eq!(portal.asked().last(), Some(&again), "asked again with the full name, so the chooser's own overwrite check runs");
        assert_eq!(portal.asked().len(), 2);
        let cancelled = FakePortal::answering_in_turn(vec![Ok(Answer::Chosen(format!("file://{folder}/report"))), Ok(Answer::Cancelled)]);
        assert_eq!(save(&cancelled, &[CSV_FILE], "csv", "disk.csv", &folder), None, "cancelled the second time: nothing is overwritten");
        assert_eq!(std::fs::read_to_string(dir.join("report.csv")).unwrap(), "kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
