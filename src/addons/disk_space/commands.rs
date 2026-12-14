//! What the user asks of the add-on: History, navigation, item
//! actions and their questions, the target, and the toolbar's menu and
//! commands.

use super::*;

impl DiskSpace {
    /// Lists the saved scans of `store`, the history folder from now on.
    pub fn use_history(&mut self, store: history::Store) {
        *lock_state(&self.shelf) = store.list();
        self.store = Some(Arc::new(store));
        self.shown_for = None;
    }

    /// Lists History from the "History folder" setting, or from the
    /// app's folder when it is not set.
    pub(super) fn list_history(&mut self) {
        match self.history_folder.clone().map(|d| Ok(history::Store::new(d))).or_else(app_history) {
            Some(Ok(store)) => self.use_history(store),
            Some(Err(e)) => {
                self.store = None;
                *lock_state(&self.shelf) = history::Shelf { error: Some(e), ..history::Shelf::default() };
            }
            None => {
                self.store = None;
                *lock_state(&self.shelf) = history::Shelf::default();
            }
        }
        self.shown_for = None;
    }

    /// The "History folder" setting: `dir`, or the app's folder for None
    /// (Reset to default). History is listed again from there.
    pub fn set_history_folder(&mut self, dir: Option<String>) {
        self.history_folder = dir;
        self.list_history();
    }

    /// How many items the largest lists show.
    pub fn list_length(&self) -> usize {
        self.list_len.unwrap_or(LARGEST)
    }

    /// The "Ask before stopping a scan" setting (turns "Don't ask again"
    /// back off).
    pub fn ask_before_stopping(&mut self, ask: bool) {
        self.suppress_stop_confirm = !ask;
    }

    /// The Summary tile is on.
    pub fn shows_summary_tile(&self) -> bool {
        self.summary_tile
    }

    /// Its page is being drawn: a scan finished now is seen there.
    pub fn page_seen(&mut self) {
        self.page_shown = true;
        self.notice();
    }

    /// Once per finished scan that took long and ended while the page was
    /// hidden: a short line for the status bar.
    pub fn notice(&mut self) -> Option<String> {
        let s = lock_state(&self.state);
        let done = s.done.as_ref().filter(|_| s.phase == Phase::Finished && s.serial.is_some() && s.serial != self.noticed)?;
        self.noticed = s.serial;
        if self.page_shown || done.secs < self.long_after.unwrap_or(LONG_SCAN_SECS) {
            return None;
        }
        let t = s.tree.as_ref()?;
        let root = path_text(&t.path(SpaceTree::ROOT));
        let (size, files) = (text::size(t.bytes(SpaceTree::ROOT)), text::files(t.files(SpaceTree::ROOT)));
        Some(tf("diskSpace.notice", &[("root", &target::shown_root(&root)), ("size", &size), ("files", &files)]))
    }

    /// How many scan threads are still running.
    #[cfg(test)]
    pub fn scan_threads(&self) -> usize {
        self.threads.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The saved scans as listed.
    pub fn history(&self) -> history::Shelf {
        lock_state(&self.shelf).clone()
    }

    /// Shows saved scan `id` as the result on screen (not during a scan);
    /// one that cannot be read is counted and left out of History. It is
    /// read in the background; the page keeps what it shows until then.
    pub fn open_saved(&self, id: &str) {
        let Some(store) = self.store.clone() else { return };
        // Opening takes a new serial, as a Start does: a Start or another
        // opening made meanwhile wins, and this one then shows nothing.
        let job = {
            let s = lock_state(&self.state);
            if s.running.is_some() {
                return;
            }
            self.generation.bump();
            Job::new(&self.state, &self.generation)
        };
        let (shelf, keep, id) = (self.shelf.clone(), self.list_length(), id.to_string());
        let alive = Alive::new(&self.threads);
        #[cfg(test)]
        let loading = lock_state(&self.loading).take();
        std::thread::spawn(move || {
            let _alive = alive;
            #[cfg(test)]
            if let Some(loading) = loading {
                loading();
            }
            match store.load(&id) {
                Ok(saved) => {
                    let secs = (saved.finished - saved.started).max(0) as u64;
                    let loaded = ScanState { tree: Some(Arc::new(saved.tree(keep))), done: Some(Done::at(saved.finished, secs)), phase: Phase::Finished, unreadable_unknown: saved.unreadable_count.is_none(), saved: true, ..ScanState::default() };
                    job.publish(|s| {
                        if s.running.is_none() {
                            *s = loaded;
                        }
                    });
                }
                Err(_) => {
                    let mut shelf = lock_state(&shelf);
                    shelf.entries.retain(|e| e.id != id);
                    shelf.left_out += 1;
                }
            }
        });
    }

    /// A scan or a saved scan being opened still works in the background
    /// (the page is drawn again until it is done).
    pub fn working(&self) -> bool {
        self.threads.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// When the page opens or the target changes: shows the target's last
    /// saved scan, unless a scan runs or the target's results are shown.
    pub fn show_last_of_target(&mut self) {
        let Some(name) = self.target.as_ref().map(|t| t.name().to_string()) else { return };
        if self.shown_for.as_deref() == Some(name.as_str()) {
            return;
        }
        self.shown_for = Some(name.clone());
        let v = self.view();
        if v.running.is_some() || v.root.as_deref() == Some(name.as_str()) {
            return;
        }
        let last = lock_state(&self.shelf).entries.iter().find(|e| e.root_path == name).map(|e| e.id.clone());
        if let Some(id) = last {
            self.open_saved(&id);
        }
    }

    /// Clear History…: asks first (nothing to ask while History is empty).
    pub fn ask_clear(&mut self) {
        self.clear_asked = !lock_state(&self.shelf).entries.is_empty();
    }

    /// The open Clear History confirmation (title, text).
    pub fn clear_question(&self) -> Option<(&'static str, String)> {
        self.clear_asked.then(|| (tr(history::CLEAR_TITLE), history::clear_text(lock_state(&self.shelf).entries.len())))
    }

    /// The answer to Clear History: removes every saved scan when `clear`.
    pub fn answer_clear(&mut self, clear: bool) {
        if !std::mem::take(&mut self.clear_asked) || !clear {
            return;
        }
        let Some(store) = &self.store else { return };
        let result = store.clear();
        let mut shelf = store.list();
        if let Err(e) = result {
            shelf.error = Some(e);
        }
        *lock_state(&self.shelf) = shelf;
    }

    /// Moves through the measured tree (canvas, breadcrumbs, keyboard,
    /// "Open the folder"); nothing happens before a scan.
    pub fn navigate(&mut self, m: nav::Move) {
        let mut s = lock_state(&self.state);
        let s = &mut *s;
        if let Some(t) = &s.tree {
            s.nav.go(t, m);
        }
    }

    /// The piece selected on the canvas or in a list.
    pub(super) fn selected(&self) -> Option<nav::Key> {
        lock_state(&self.state).nav.selected().cloned()
    }

    /// The item a piece stands for ("this folder" = the level's folder);
    /// None for "N other items" or before a scan.
    pub(super) fn item(&self, key: &nav::Key) -> Option<PathBuf> {
        item_of(&self.state, key)
    }

    /// Carries out an item action (panel or context menu): Explorer and
    /// the clipboard go to the app as shared actions, "Open the folder"
    /// moves inside Disk Space, a failure is said in the status bar.
    pub fn act(&mut self, verb: actions::Verb, key: &nav::Key, page: &mut PageContext) {
        match actions::outcome(verb, self.item(key).as_deref(), actions::on_disk) {
            actions::Outcome::Open(path) => self.navigate(nav::Move::Open(path)),
            actions::Outcome::Reveal(path) => page.actions.push(Action::ShowInExplorer(path)),
            actions::Outcome::Copy(text) => page.actions.push(Action::Copy(text)),
            actions::Outcome::Trash(path) => self.ask_trash(key, path, page),
            actions::Outcome::Say(why) => page.actions.push(Action::Say(why.into())),
        }
    }

    /// Move to trash: asks first, naming the item and its size; says why
    /// not for the scanned folder, a drive's root, or a system without a trash.
    fn ask_trash(&mut self, key: &nav::Key, path: PathBuf, page: &mut PageContext) {
        use crate::availability::SystemFacility;
        let view = self.view();
        let mut protected = self.protected.clone();
        protected.extend(view.root.map(PathBuf::from));
        if let Some(why) = self.availability().unavailable_text(SystemFacility::MoveToTrash) {
            // Worded for what is missing: program launch, else the trash tool.
            page.actions.push(Action::Say(why));
        } else if !actions::trashable(&path, &protected) {
            page.actions.push(Action::Say(tr(actions::NOT_TRASHABLE).into()));
        } else {
            // The piece the page shows, else the item among the level's largest files and folders.
            let listed = |rows: &[(String, u64)]| rows.iter().find(|(p, _)| Path::new(p) == path).map(|(_, b)| *b);
            let bytes = nav::find(&view.pieces, key).map(|p| p.bytes).or_else(|| listed(&view.largest)).or_else(|| listed(&view.level));
            self.trash_asked = Some(TrashQuestion { path, bytes });
        }
    }

    /// The open Move to trash confirmation (title, text).
    pub fn trash_question(&self) -> Option<(&'static str, String)> {
        let q = self.trash_asked.as_ref()?;
        let size = q.bytes.map(|b| format!(" ({})", text::size(b))).unwrap_or_default();
        let (name, path) = (short_name(&q.path), q.path.display());
        Some((tr("diskSpace.trash.title"), tf("diskSpace.trash.text", &[("name", &name), ("size", &size), ("path", &path)])))
    }

    /// The answer to Move to trash: moves the item when `yes`, and says how it went.
    pub fn answer_trash(&mut self, yes: bool, page: &mut PageContext) {
        let Some(q) = self.trash_asked.take() else { return };
        if !yes {
            return;
        }
        let done = match &self.context {
            Some(context) => actions::move_to_trash(context, &q.path),
            None => Err(tr(actions::TRASH_FAILED).to_string()),
        };
        page.actions.push(Action::Say(done.unwrap_or_else(|e| e)));
    }

    /// The row of another add-on that is on (Installed Apps) that owns the
    /// item, for a link to it.
    pub fn owner(&self, key: &nav::Key, page: &PageContext) -> Option<crate::platform::Owner> {
        self.item(key).and_then(|p| page.owner_of(&p))
    }

    /// Follows that link: the app opens the owner's page on its row.
    pub fn show_owner(&self, key: &nav::Key, page: &mut PageContext) {
        if let (Some(o), Some(path)) = (self.owner(key, page), self.item(key)) {
            page.actions.push(Action::ShowIn { addon: o.addon, path });
        }
    }

    /// Runs a pending `--scan` once `disks` can tell what it means: at
    /// once for a folder, at the first sample listing drives otherwise.
    pub(super) fn run_pending(&mut self, disks: &[DiskRow]) {
        let Some(request) = &self.pending else { return };
        let target = match request {
            ScanRequest::Target(t) => Some(t.clone()),
            ScanRequest::Saved => self.target.clone(),
        };
        let target = match target {
            Some(t) => t,
            None if disks.is_empty() => return,
            None => Target::Drive(disks[0].mount.clone()),
        };
        if disks.is_empty() && !matches!(target, Target::Folder(_)) {
            return;
        }
        self.pending = None;
        if let Ok(plan) = target.plan(disks) {
            self.measure(&target, plan);
        }
        self.target = Some(target);
    }

    /// Stop Scanning: asks first (unless "Don't ask again" was ticked).
    /// `then_target` is the target chosen while the scan ran, taken once
    /// it is stopped.
    pub fn ask_stop(&mut self, then_target: Option<Target>) {
        if self.suppress_stop_confirm {
            self.stop_scan();
            if let Some(t) = then_target {
                self.target = Some(t);
            }
            return;
        }
        let v = self.view();
        self.confirm = Some(StopQuestion {
            title: phase::stop_title(target::shown_root(v.running.as_deref().unwrap_or_default())),
            text: phase::stop_text(v.progress),
            then_target,
            dont_ask: false,
        });
    }

    /// The answer to the Stop confirmation: Stop Scanning (`stop`) or
    /// Keep Scanning; "Don't ask again" counts only when stopping.
    pub fn answer_stop(&mut self, stop: bool, dont_ask: bool) {
        let Some(q) = self.confirm.take() else { return };
        if stop {
            self.suppress_stop_confirm |= dont_ask;
            self.stop_scan();
            if let Some(t) = q.then_target {
                self.target = Some(t);
            }
        }
    }

    /// A target picked in the drop-down: during a scan, asks to stop it first.
    pub fn choose_target(&mut self, target: Option<Target>) {
        if target == self.target {
            return;
        }
        if self.view().running.is_some() {
            self.ask_stop(target);
        } else {
            self.target = target;
        }
    }

    /// Hides the skipped-items note until the next scan.
    pub fn dismiss_skipped(&self) {
        lock_state(&self.state).dismissed = true;
    }

    /// What the toolbar and the Disk Space menu offer now, with `disks`
    /// connected.
    pub fn menu(&self, disks: &[DiskRow]) -> Menu {
        let v = self.view();
        let running = v.running.is_some();
        let start = self.target.as_ref().map_or_else(|| tr("diskSpace.menu.start").to_string(), |t| start_label(t, v.root.as_deref()));
        let can_start = !running && self.target.as_ref().is_some_and(|t| t.plan(disks).is_ok());
        let pause = if matches!(v.phase, Phase::Paused | Phase::PausePending) { tr("diskSpace.menu.resume") } else { tr("diskSpace.menu.pause") };
        Menu { start, can_start, running, pause, can_clear: !running && !self.history().entries.is_empty() }
    }

    /// Carries out a toolbar or menu command.
    pub fn command(&mut self, c: Command, disks: &[DiskRow]) {
        match c {
            Command::Start => {
                let Some(t) = self.target.clone() else { return };
                if self.view().running.is_some() {
                    return;
                }
                if let Ok(plan) = t.plan(disks) {
                    self.measure(&t, plan);
                }
            }
            Command::Pause => self.pause_scan(),
            Command::Resume => self.resume_scan(),
            Command::Stop => {
                if self.view().running.is_some() {
                    self.ask_stop(None);
                }
            }
            Command::Target(t) => self.choose_target(Some(t)),
            Command::Group(g) => self.group = g,
            Command::View(d) => self.drawing = d,
            Command::ClearHistory => self.ask_clear(),
        }
    }

    /// Choose Folder…: the folder picker (None when cancelled; when it
    /// could not be shown, the reason is said once the page is drawn).
    pub(super) fn pick_folder(&mut self) -> Option<Target> {
        let picked = self.context.as_ref()?.pick_folder(tr("diskSpace.menu.pickTitle"), tr("diskSpace.menu.pickButton"));
        crate::platform::chosen(picked, &mut self.said).map(Target::Folder)
    }
}

/// The main button's words: "Start: measure C:\" or "… again" when the
/// results shown are that target's.
pub fn start_label(t: &Target, root: Option<&str>) -> String {
    let again = root == Some(t.name());
    let key = if again { "diskSpace.menu.measureAgain" } else { "diskSpace.menu.measure" };
    tf(key, &[("name", &t.shown_name())])
}

/// What the toolbar and the Disk Space menu offer now.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// "Start: measure C:\" / "… again".
    pub start: String,
    /// No scan runs and the target can be measured.
    pub can_start: bool,
    /// A scan runs (Pause/Resume and Stop are on).
    pub running: bool,
    /// "Pause" or "Resume".
    pub pause: &'static str,
    /// Some scan is saved and none runs.
    pub can_clear: bool,
}

/// A command of the toolbar or of the Disk Space menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Start,
    Pause,
    Resume,
    Stop,
    Target(Target),
    Group(Group),
    View(Drawing),
    ClearHistory,
}
