//! What the page shows: the [`View`] of the scan and its rows, chips
//! and groups, and how the add-on computes it from the shared state.

use super::*;

/// What the page shows about the scan, read from the shared state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// The folder being measured, while a scan runs.
    pub running: Option<String>,
    /// The folder the results below belong to.
    pub root: Option<String>,
    /// Files counted under the root.
    pub files: u64,
    /// Bytes counted under the root.
    pub bytes: u64,
    /// Folders that could not be read (the total is a floor).
    pub unreadable: u64,
    /// While a drive is measured: the share of its used space counted so far.
    pub progress: Option<f32>,
    /// The level's largest sub-folders (path, bytes).
    pub folders: Vec<(String, u64)>,
    /// The level's largest files, largest first (path, bytes).
    pub largest: Vec<(String, u64)>,
    /// The largest file of the whole scan (the status band).
    pub largest_file: Option<(String, u64)>,
    /// Where the space goes (path, bytes): the deepest folder holding at
    /// least half of its parent, else the largest sub-folder.
    pub largest_folder: Option<(String, u64)>,
    /// "Finished today at 21:12 after 2 min 22 s: …", once finished.
    pub finished: Option<String>,
    /// The status band's sentence, once finished.
    pub where_it_goes: Option<String>,
    /// Once a drive scan finished: the space in use it did not count (see [`text::unmeasured`]).
    pub unmeasured: Option<String>,
    /// Every sub-folder of the level shown, largest first.
    pub level: Vec<(String, u64)>,
    /// The breadcrumbs from the root to the level shown.
    pub crumbs: Vec<nav::Crumb>,
    /// What the canvas draws for the level (Balls or Block).
    pub pieces: Vec<nav::Piece>,
    /// Only the files directly in the level are shown.
    pub this_folder_only: bool,
    /// The File Type legend for the level: the seven categories in their order.
    pub types: Vec<TypeRow>,
    /// Where the scan is (Idle before any).
    pub phase: Phase,
    /// The note about unreadable folders, unless dismissed.
    pub skipped: Option<text::Skipped>,
    /// Up to eight unreadable folders, shown under the note.
    pub skipped_examples: Vec<String>,
    /// Under the note: "For example C:\X." and, when access was denied,
    /// that only the system can read it.
    pub skipped_why: Option<String>,
    /// While a drive or All Disks scan runs: "about 2 min left".
    pub left: Option<String>,
    /// When the results shown finished ("today at 14:03").
    pub last_scan: Option<String>,
    /// "Hard-link tracking limit reached. …" once the scan stopped
    /// tracking hard links (some may then be counted more than once).
    pub hard_link_limit: Option<String>,
    /// The selection chip on the canvas, while a piece of the level is
    /// selected (#223).
    pub chip: Option<Chip>,
    /// The results shown are in History (see [`View::history_note`]).
    pub saved: bool,
}

/// The selection chip on the canvas:
/// the piece clicked (or chosen with the keyboard) and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// The piece it stands for (its actions use it).
    pub key: nav::Key,
    /// "v", "this folder", "movie.mkv", "12 other items".
    pub name: String,
    /// The second line: "2 files" for a folder, a file's type ("Media").
    pub detail: String,
    /// Its size.
    pub bytes: u64,
    /// Its full path (None for "N other items").
    pub path: Option<String>,
    /// Where it was clicked, in canvas coordinates (None when chosen
    /// with the keyboard: it is drawn on its piece).
    pub at: Option<[f32; 2]>,
}

/// One category of the File Type legend.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeRow {
    /// The category.
    pub category: Category,
    /// Its files in the level.
    pub files: u64,
    /// Their bytes.
    pub bytes: u64,
}

/// What the lists (and later the canvas) are grouped by: the "Group:" menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// The largest files.
    #[default]
    FileSize,
    /// The file type categories.
    FileType,
    /// The folders of the level.
    FolderSize,
}

impl Group {
    /// Every choice, in the menu's order.
    pub const ALL: [Group; 3] = [Group::FileSize, Group::FileType, Group::FolderSize];

    /// Its words in the menu.
    pub fn label(self) -> &'static str {
        match self {
            Group::FileSize => tr("diskSpace.group.fileSize"),
            Group::FileType => tr("diskSpace.group.fileType"),
            Group::FolderSize => tr("diskSpace.group.folderSize"),
        }
    }
}

/// How the canvas draws the level: the "View:" menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Drawing {
    /// Packed circles.
    #[default]
    Balls,
    /// Rectangles (a treemap).
    Block,
}

impl Drawing {
    /// Every choice, in the menu's order.
    pub const ALL: [Drawing; 2] = [Drawing::Balls, Drawing::Block];

    /// Its words in the menu.
    pub fn label(self) -> &'static str {
        match self {
            Drawing::Balls => tr("diskSpace.drawing.balls"),
            Drawing::Block => tr("diskSpace.drawing.block"),
        }
    }
}

/// One entry of the grouped list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The path of a file or folder, or a category's name.
    pub label: String,
    /// Its size.
    pub bytes: u64,
    /// A second line ("2 files" for a category).
    pub detail: Option<String>,
    /// Where it is, for the item actions (None for a category).
    pub path: Option<String>,
    /// Its colour (a file's or a category's type; None for a folder).
    pub category: Option<Category>,
}

impl View {
    /// The status strip's right-hand words: when the results shown
    /// finished ("Done today at 14:03") or were stopped ("Partial …"),
    /// "Not scanned" before any scan, nothing while a scan runs.
    pub fn strip_last(&self) -> String {
        if self.running.is_some() {
            return String::new();
        }
        let key = if matches!(self.phase, Phase::Stopping | Phase::Stopped) { "diskSpace.strip.partial" } else { "diskSpace.strip.done" };
        self.last_scan.as_ref().map_or_else(|| tr("diskSpace.strip.notScanned").into(), |at| tf(key, &[("when", at)]))
    }

    /// The History note under the strip: what will happen before any
    /// scan, "Saved to History" once the results shown are there, nothing
    /// otherwise (measuring, being saved, stopped).
    pub fn history_note(&self) -> Option<&'static str> {
        match (self.running.is_some(), self.saved, self.phase) {
            (true, _, _) => None,
            (false, true, _) => Some(tr(history::SAVED)),
            (false, false, Phase::Idle) => Some(tr(history::SAVED_NOTE)),
            _ => None,
        }
    }

    /// How much of the status strip's LED bar is lit (0 to 1): the share
    /// of the used space counted so far, for a drive or All disks only;
    /// full once such a scan finished. A folder has no known total, so its
    /// strip stays empty (the words under it count the files instead).
    pub fn strip_fill(&self) -> f32 {
        let whole = self.root.as_deref().and_then(Target::parse).is_some_and(|t| !matches!(t, Target::Folder(_)));
        match (whole, &self.running) {
            (false, _) => 0.0,
            (true, Some(_)) => self.progress.unwrap_or(0.0),
            (true, None) if self.phase == Phase::Finished => 1.0,
            (true, None) => 0.0,
        }
    }

    /// The list for the group chosen: the largest files, the file types
    /// present (largest first) or the folders of the level.
    pub fn rows(&self, group: Group) -> Vec<Row> {
        let place = |(p, b): &(String, u64), category| Row { label: p.clone(), bytes: *b, detail: None, path: Some(p.clone()), category };
        match group {
            Group::FileSize => self.largest.iter().map(|f| place(f, Some(Category::of(Path::new(&f.0))))).collect(),
            Group::FolderSize => self.level.iter().map(|f| place(f, None)).collect(),
            Group::FileType => {
                let mut present: Vec<&TypeRow> = self.types.iter().filter(|t| t.files > 0).collect();
                present.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.category.index().cmp(&b.category.index())));
                present
                    .into_iter()
                    .map(|t| Row { label: t.category.label().into(), bytes: t.bytes, detail: Some(text::files(t.files)), path: None, category: Some(t.category) })
                    .collect()
            }
        }
    }
}

impl DiskSpace {
    /// What the page shows about the scan now. The tree's part is
    /// computed once per delivery (and per level, group and list length),
    /// however often the page and the menu ask.
    pub fn view(&self) -> View {
        let s = lock_state(&self.state);
        let Some(t) = &s.tree else { return View::default() };
        let root = SpaceTree::ROOT;
        let key = ViewKey { revision: t.revision(), level: s.nav.level(t), this_folder_only: s.nav.this_folder_only(), group: self.group, list_length: self.list_length(), language: crate::i18n::language() };
        let mut cache = lock_state(&self.view_cache);
        if cache.key != Some(key) {
            let (view, big) = self.tree_view(t, &s.nav, key);
            *cache = ViewCache { key: Some(key), view, big, computed: cache.computed + 1 };
        }
        let mut v = cache.view.clone();
        let bytes = v.bytes;
        v.finished = s.done.as_ref().map(|d| {
            let today = crate::platform::local_secs().div_euclid(86_400);
            text::finished(&text::day_word(d.day, today), &d.at, d.secs, bytes, v.files)
        });
        let root_text = target::shown_root(v.root.as_deref().unwrap_or_default());
        v.where_it_goes = s.done.as_ref().and(cache.big.as_ref()).map(|(name, b)| text::where_it_goes(name, *b, bytes, root_text));
        v.unmeasured = s.done.as_ref().and(s.expected).and_then(|in_use| text::unmeasured(in_use, bytes, root_text));
        v.skipped = match (s.dismissed, s.unreadable_unknown) {
            (true, _) => None,
            (false, true) => Some(text::Skipped { heading: None, count: None, sentence: text::unreadable_unknown() }),
            (false, false) => text::skipped(t.unreadable(root), s.done.is_some()),
        };
        v.skipped_examples = if v.skipped.is_some() { t.unreadable_examples().iter().map(|p| path_text(p)).collect() } else { Vec::new() };
        // The example is one only the system can read, when there is one.
        let (denied, first_denied) = t.denied();
        let example = first_denied.map(path_text).or_else(|| v.skipped_examples.first().cloned());
        v.skipped_why = example.filter(|_| v.skipped.is_some() && !s.unreadable_unknown).map(|e| text::skipped_why(&e, denied));
        v.left = self.time_left(&s, bytes);
        v.running = s.running.clone();
        v.progress = s.running.as_ref().and(s.expected).filter(|e| *e > 0).map(|e| (bytes as f32 / e as f32).min(0.99));
        v.phase = s.phase;
        v.last_scan = s.done.as_ref().or(s.stopped.as_ref()).map(|d| tf("diskSpace.when.dayAt", &[("day", &text::day_word(d.day, crate::platform::local_secs().div_euclid(86_400))), ("time", &d.at)]));
        v.chip = Self::chip(t, &s.nav, &v.pieces);
        v.saved = s.saved;
        v
    }

    /// The chip of the piece selected in `nav`, when it is a piece of the level.
    pub(super) fn chip(t: &SpaceTree, nav: &nav::Nav, pieces: &[nav::Piece]) -> Option<Chip> {
        let key = nav.selected()?;
        let piece = nav::find(pieces, key)?;
        let level = nav.level(t);
        let detail = match key {
            nav::Key::Folder(p) => text::files(t.find(p).map_or(0, |n| t.files(n))),
            nav::Key::ThisFolder => text::files(t.loose(level).1),
            nav::Key::File(_) => piece.category.label().to_string(),
            nav::Key::Rest => tf("diskSpace.mostly", &[("category", &piece.category.label())]),
        };
        let path = actions::item(key, &t.path(level)).map(|p| path_text(&p));
        Some(Chip { key: key.clone(), name: piece.label.clone(), detail, bytes: piece.bytes, path, at: nav.point() })
    }

    /// The part of the view read from the tree alone, for `key` (the
    /// level of `nav`); and where the space goes (short name, bytes).
    fn tree_view(&self, t: &SpaceTree, nav: &nav::Nav, key: ViewKey) -> (View, Option<(String, u64)>) {
        let root = SpaceTree::ROOT;
        let (level, only, length) = (key.level, key.this_folder_only, key.list_length);
        let list = |v: Vec<(PathBuf, u64)>| v.into_iter().map(|(p, b)| (path_text(&p), b)).collect::<Vec<_>>();
        let big = t.dominant_folder().or_else(|| t.largest_folder());
        // The level's sub-folders, sorted once for both lists.
        let all: Vec<(String, u64)> = if only { Vec::new() } else { list(t.largest_folders(level, usize::MAX)) };
        let view = View {
            root: Some(path_text(&t.path(root))),
            files: t.files(root),
            bytes: t.bytes(root),
            unreadable: t.unreadable(root),
            folders: all.iter().take(length).cloned().collect(),
            largest: list(if only { t.loose_files(level).into_iter().take(length).collect() } else { t.largest_files(level, length) }),
            largest_file: t.largest_files(root, 1).first().map(|(p, b)| (path_text(p), *b)),
            largest_folder: big.map(|n| (path_text(&t.path(n)), t.bytes(n))),
            level: all,
            crumbs: nav.crumbs(t),
            pieces: nav.pieces(t),
            this_folder_only: only,
            hard_link_limit: t.hard_link_limit().then(|| tr(text::HARD_LINK_LIMIT).to_string()),
            types: Category::ALL
                .iter()
                .map(|&category| {
                    let (bytes, files) = if only { t.loose_category(level, category) } else { t.category(level, category) };
                    TypeRow { category, files, bytes }
                })
                .collect(),
            ..View::default()
        };
        (view, big.map(|n| (short_name(&t.path(n)), t.bytes(n))))
    }

    /// How many times [`DiskSpace::view`] computed the tree's part.
    #[cfg(test)]
    pub fn view_computations(&self) -> usize {
        lock_state(&self.view_cache).computed
    }
}
