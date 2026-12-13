//! The page's state: building it, its cached views, the status line and the
//! hashing of kernel modules.

use super::*;

impl DriversPage {
    pub fn new(drv: Hub, context: AddonContext) -> Self {
        DriversPage {
            drv,
            drv_ui: DriversUi::default(),
            context,
            said: Vec::new(),
            check_on_open: false,
            restore_point: true,
            old_years: DEFAULT_OLD_YEARS,
            virustotal: false,
            virustotal_consent: false,
            derived: None,
            derived_builds: 0,
            store_list: None,
            store_builds: 0,
        }
    }

    /// How many times the Driver store's rows were worked out so far.
    #[cfg(test)]
    pub fn store_builds(&self) -> usize {
        self.store_builds
    }

    /// The Driver store's rows and figures for this read and the current
    /// filter text: built only when either changed since the last call.
    pub(super) fn store_view(&mut self, packages: &Arc<[StorePackage]>) -> Arc<StoreList> {
        if let Some(list) = &self.store_list {
            if list.is_for(packages, &self.drv_ui.search) {
                return list.clone();
            }
        }
        let list = Arc::new(StoreList::build(packages, &self.drv_ui.search));
        self.store_builds += 1;
        self.store_list = Some(list.clone());
        list
    }

    /// How many times the counts and groups were worked out so far.
    #[cfg(test)]
    pub fn derived_builds(&self) -> usize {
        self.derived_builds
    }

    /// The counts, groups and rows for these lists and the current filter:
    /// built when the lists or a filter changed since the last call, else
    /// the same data again.
    pub(super) fn derived(&mut self, devices: &Arc<[DeviceDriver]>, kernel: &Arc<[KernelDriver]>, updates: &Option<Arc<[DriverUpdate]>>, signatures: &Arc<SignatureBook>) -> Arc<Derived> {
        let inputs = Inputs {
            search: self.drv_ui.search.clone(),
            show_disconnected: self.drv_ui.show_disconnected,
            scope: self.drv_ui.scope,
            kernel_filter: self.drv_ui.kernel_filter,
            old_years: self.old_years,
            today: today(),
        };
        if let Some(d) = &self.derived {
            if d.is_for(devices, kernel, updates, signatures, &inputs) {
                return d.clone();
            }
        }
        let d = Arc::new(Derived::build(devices, kernel, updates, signatures, inputs));
        self.derived_builds += 1;
        self.derived = Some(d.clone());
        d
    }

    /// The page is shown: the first time, the list is read (and the
    /// updates searched, if the update check on open is on).
    pub fn opened(&mut self) {
        if !self.drv_ui.started {
            self.drv_ui.started = true;
            self.drv.refresh();
            if self.check_on_open && self.drv.offers().search_updates {
                self.drv.check_updates_on_open();
            }
        }
    }

    pub(super) fn say(&mut self, msg: impl Into<String>) {
        self.said.push(msg.into());
    }

    /// The path a file dialog chose; when it could not be shown, says why.
    pub(super) fn chosen(&mut self, picked: crate::platform::Picked) -> Option<String> {
        picked.unwrap_or_else(|why| {
            self.say(crate::platform::not_shown(&why));
            None
        })
    }

    /// Opens Device Manager through the add-on's context; a failure is
    /// told in the status bar.
    pub fn open_device_manager(&mut self) {
        if let Err(e) = self.context.open("devmgmt.msc") {
            self.say(e);
        }
    }

    /// Starts hashing the file of a kernel module; a missing path or file is
    /// told at once.
    pub(super) fn hash_module(&mut self, path: &str, purpose: HashFor, actions: &mut Vec<Action>) {
        match reveal(path, |p| p.exists()) {
            Action::Say(why) => actions.push(Action::Say(why)),
            _ => self.drv.hash_file(path.to_string(), purpose),
        }
    }

    /// Acts on a finished hash: copies it, or goes on to the VirusTotal lookup.
    pub fn settle_hash(&mut self, actions: &mut Vec<Action>) {
        let Some(hashed) = self.drv.take_hashed() else { return };
        match (hashed.result, hashed.purpose) {
            (Err(why), _) => actions.push(Action::Say(why)),
            (Ok(sha), HashFor::Copy) => {
                actions.push(Action::Copy(sha));
                actions.push(Action::Say(tr("drivers.say.shaCopied").into()));
            }
            (Ok(sha), HashFor::VirusTotal) => self.look_up_on_virustotal(sha),
        }
    }

    /// Opens the VirusTotal page of this SHA-256 in the browser: nothing
    /// when the option is off, and the first time only once the user agreed
    /// to send the hash.
    pub fn look_up_on_virustotal(&mut self, sha: String) {
        if !self.virustotal {
            return;
        }
        if !self.virustotal_consent {
            self.drv_ui.confirm_virustotal = Some(sha);
            return;
        }
        let Some(url) = virustotal_url(&sha) else { return };
        if let Err(e) = self.context.open(&url) {
            self.say(e);
        }
    }
}
