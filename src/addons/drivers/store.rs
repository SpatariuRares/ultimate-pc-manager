//! The driver store: the driver packages the system keeps, as the Drivers
//! adapter reads them (only on a system whose adapter offers the store).
//!
//! This module holds what every system shares and is pure (rows in, rows
//! out): which packages are old, in use or shipped with the system, the
//! store's figures, the filtered list, the selection, and the plans and
//! outcomes of removing and backing up packages. Reading the store, and
//! parsing what the system's tool prints, is the adapter's job.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use super::engine::parse_version;
use crate::i18n::{t as tr, tf, tn};

/// A device that uses a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreDevice {
    pub instance_id: String,
    pub name: String,
}

/// One driver package of the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorePackage {
    /// The name Windows gave it in the store: "oem42.inf".
    pub published: String,
    /// The INF's own name: "nv_dispi.inf".
    pub original: String,
    pub provider: String,
    pub class: String,
    pub version: String,
    /// yyyy-mm-dd; empty when the tool's date could not be read.
    pub date: String,
    pub signer: String,
    /// The devices using the package.
    pub devices: Vec<StoreDevice>,
    /// Bytes the package's folder holds; `None` when it could not be found.
    pub size: Option<u64>,
    /// Not shipped with the running system, as the Drivers adapter says
    /// (not Microsoft's on Windows).
    pub third_party: bool,
}

impl StorePackage {
    /// Shipped with the system, so never offered for removal or counted
    /// as third party: the adapter's answer, like the other tabs'.
    pub fn inbox(&self) -> bool {
        !self.third_party
    }

    /// A device uses it.
    pub fn in_use(&self) -> bool {
        !self.devices.is_empty()
    }

    /// Does the lowercase text filter `q` (empty: all) match the package's
    /// name, INF, provider, class or one of its devices?
    pub fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || [&self.published, &self.original, &self.provider, &self.class].iter().any(|s| s.to_lowercase().contains(q))
            || self.devices.iter().any(|d| d.name.to_lowercase().contains(q) || d.instance_id.to_lowercase().contains(q))
    }
}

// ------------------------------------------------------- classification

/// What the page says about a package besides its columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// A newer package with the same original INF and provider exists.
    pub old: bool,
    /// At least one device uses it.
    pub in_use: bool,
    /// Shipped by Microsoft.
    pub inbox: bool,
}

impl Flags {
    /// The packages "Remove old packages" would remove: old, not in use,
    /// not inbox.
    pub fn removable_old(self) -> bool {
        self.old && !self.in_use && !self.inbox
    }

    /// The words shown for the flags, in a fixed order.
    /// The flags' catalog keys, translated where drawn.
    pub fn words(self) -> Vec<&'static str> {
        let mut w = Vec::new();
        if self.old {
            w.push(OLD_FLAG);
        }
        if self.in_use {
            w.push(IN_USE_FLAG);
        }
        if self.inbox {
            w.push(INBOX_FLAG);
        }
        w
    }
}

/// The flags' catalog keys.
pub const OLD_FLAG: &str = "drivers.store.flagOld";
pub const IN_USE_FLAG: &str = "drivers.store.flagInUse";
pub const INBOX_FLAG: &str = "drivers.store.flagInbox";

/// Which package is newer: the higher version, then the later date.
fn newer(a: &StorePackage, b: &StorePackage) -> Ordering {
    let by_version = match (parse_version(&a.version), parse_version(&b.version)) {
        (Some(mut x), Some(mut y)) => {
            let n = x.len().max(y.len());
            x.resize(n, 0);
            y.resize(n, 0);
            x.cmp(&y)
        }
        _ => Ordering::Equal,
    };
    by_version.then_with(|| a.date.cmp(&b.date))
}

/// The flags of each package, in the same order.
pub fn classify(packages: &[StorePackage]) -> Vec<Flags> {
    // The newest package of each (original INF, provider), compared without case.
    let mut newest: HashMap<(String, String), usize> = HashMap::new();
    for (i, p) in packages.iter().enumerate() {
        let key = (p.original.to_lowercase(), p.provider.to_lowercase());
        match newest.get(&key) {
            Some(&best) if newer(&packages[best], p) != Ordering::Less => {}
            _ => {
                newest.insert(key, i);
            }
        }
    }
    packages
        .iter()
        .map(|p| {
            let best = &packages[newest[&(p.original.to_lowercase(), p.provider.to_lowercase())]];
            Flags { old: newer(best, p) == Ordering::Greater, in_use: p.in_use(), inbox: p.inbox() }
        })
        .collect()
}

/// The four figures above the list, over the whole store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreFigures {
    pub packages: usize,
    /// Not inbox.
    pub third_party: usize,
    /// Packages "Remove old packages" would remove (see [`Flags::removable_old`]).
    pub old: usize,
    /// Bytes the packages hold; `None` when no package's folder was found.
    pub bytes: Option<u64>,
    /// Bytes the old packages hold; `None` when none of them has a size.
    pub freeable: Option<u64>,
}

impl StoreFigures {
    pub fn of(packages: &[StorePackage], flags: &[Flags]) -> Self {
        let sum = |it: &mut dyn Iterator<Item = u64>| -> Option<u64> {
            let sizes: Vec<u64> = it.collect();
            (!sizes.is_empty()).then(|| sizes.iter().sum())
        };
        StoreFigures {
            packages: packages.len(),
            third_party: flags.iter().filter(|f| !f.inbox).count(),
            old: flags.iter().filter(|f| f.removable_old()).count(),
            bytes: sum(&mut packages.iter().filter_map(|p| p.size)),
            freeable: sum(&mut packages.iter().zip(flags).filter(|(_, f)| f.removable_old()).filter_map(|(p, _)| p.size)),
        }
    }
}

/// What the Driver store tab shows for one read and one text filter:
/// worked out once and reused until either changes.
pub struct StoreList {
    /// The read it was built from (the page compares by pointer).
    pub packages: Arc<[StorePackage]>,
    /// The lowercase, trimmed filter it was built for.
    pub query: String,
    /// One per package, in the package order.
    pub flags: Vec<Flags>,
    /// Indexes of the packages shown: by original INF, newest first.
    pub rows: Vec<usize>,
    pub figures: StoreFigures,
}

impl StoreList {
    pub fn build(packages: &Arc<[StorePackage]>, query: &str) -> StoreList {
        let query = query.trim().to_lowercase();
        let flags = classify(packages);
        let mut rows: Vec<usize> = (0..packages.len()).filter(|&i| packages[i].matches(&query)).collect();
        rows.sort_by(|&a, &b| {
            let (x, y) = (&packages[a], &packages[b]);
            x.original.to_lowercase().cmp(&y.original.to_lowercase()).then_with(|| x.provider.to_lowercase().cmp(&y.provider.to_lowercase())).then_with(|| newer(y, x))
        });
        let figures = StoreFigures::of(packages, &flags);
        StoreList { packages: packages.clone(), query, flags, rows, figures }
    }

    /// Still right for this read and this filter text.
    pub fn is_for(&self, packages: &Arc<[StorePackage]>, query: &str) -> bool {
        Arc::ptr_eq(&self.packages, packages) && self.query == query.trim().to_lowercase()
    }
}

// ------------------------------------------------- selection and removal

/// The packages ticked on the Driver store tab, by published name. One model
/// for every action that works on "the selected packages". Inbox packages
/// cannot be ticked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection(std::collections::BTreeSet<String>);

impl Selection {
    /// Ticks or unticks `p`; an inbox package is never ticked.
    pub fn toggle(&mut self, p: &StorePackage) {
        if self.0.remove(&p.published) || p.inbox() {
            return;
        }
        self.0.insert(p.published.clone());
    }

    pub fn contains(&self, published: &str) -> bool {
        self.0.contains(published)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The ticked names, in name order.
    pub fn names(&self) -> Vec<String> {
        self.0.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Forgets what a new read of the store no longer holds.
    pub fn keep_only(&mut self, packages: &[StorePackage]) {
        self.0.retain(|name| packages.iter().any(|p| &p.published == name));
    }
}

/// The names "Remove old packages" removes: old, not in use, not inbox, in
/// the packages' order.
pub fn old_removable(packages: &[StorePackage]) -> Vec<String> {
    let flags = classify(packages);
    packages.iter().zip(flags).filter(|(_, f)| f.removable_old()).map(|(p, _)| p.published.clone()).collect()
}

/// The names "Back up drivers…" exports: every third-party package.
pub fn third_party(packages: &[StorePackage]) -> Vec<String> {
    packages.iter().filter(|p| !p.inbox()).map(|p| p.published.clone()).collect()
}

/// Why a plain removal is refused, in the words of the outcome.
pub const IN_USE_REASON: &str = "drivers.store.inUseReason";
/// Said where a package in use is shown: what a plain removal answers.
pub const NOT_REMOVED_IN_USE: &str = "drivers.store.notRemovedInUse";

/// What a removal will run and what it refuses before running anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemovalPlan {
    /// The packages to hand to `pnputil /delete-driver`, in the asked order.
    pub run: Vec<String>,
    /// The packages never sent to the tool, with the reason.
    pub refused: Vec<(String, String)>,
}

/// Which of `names` may be removed. Inbox packages are never removed, a
/// package in use is refused unless `force` is asked; `force` counts for a
/// single package only.
pub fn plan_removal(packages: &[StorePackage], names: &[String], force: bool) -> RemovalPlan {
    let force = force && names.len() == 1;
    let mut plan = RemovalPlan::default();
    let mut seen = std::collections::HashSet::new();
    for name in names.iter().filter(|n| seen.insert(n.as_str())) {
        match packages.iter().find(|p| &p.published == name) {
            None => plan.refused.push((name.clone(), tr("drivers.store.notInStore").into())),
            Some(p) if p.inbox() => plan.refused.push((name.clone(), tr(super::engine::words().ships_with_system).into())),
            Some(p) if p.in_use() && !force => plan.refused.push((name.clone(), tr(IN_USE_REASON).into())),
            Some(_) => plan.run.push(name.clone()),
        }
    }
    plan
}

/// What the system did with one package: done, or why not, in the system
/// tool's own words (the adapter reads them from its tool).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageRun {
    pub name: String,
    pub result: Result<(), String>,
}

/// What a removal reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovalOutcome {
    /// The page's message; the flag marks an error.
    pub message: (String, bool),
    pub removed: usize,
}

/// "Removed N packages, freed X." and one "Not removed: <name> (<reason>)"
/// per package left. `size_of` gives a package's measured size.
pub fn removal_outcome(refused: &[(String, String)], runs: &[PackageRun], size_of: impl Fn(&str) -> Option<u64>) -> RemovalOutcome {
    let removed: Vec<&PackageRun> = runs.iter().filter(|r| r.result.is_ok()).collect();
    let mut lines = Vec::new();
    if !removed.is_empty() {
        let sizes: Vec<u64> = removed.iter().filter_map(|r| size_of(&r.name)).collect();
        let count = removed.len() as u64;
        lines.push(if sizes.is_empty() {
            tn("drivers.store.removed", count, &[])
        } else {
            tn("drivers.store.removedFreed", count, &[("size", &crate::widgets::fmt_bytes(sizes.iter().sum()))])
        });
    }
    let failures = refused.iter().cloned().chain(runs.iter().filter_map(|r| r.result.clone().err().map(|why| (r.name.clone(), why))));
    let mut any_left = false;
    for (name, why) in failures {
        any_left = true;
        lines.push(tf("drivers.store.notRemoved", &[("name", &name), ("why", &why)]));
    }
    RemovalOutcome { message: (lines.join("\n"), removed.is_empty() && any_left), removed: removed.len() }
}

/// The dated subfolder of the folder the user picked: "<folder>/Drivers
/// 2026-11-23", with this system's path separator.
pub fn backup_folder(picked: &str, (year, month, day): (i64, u32, u32)) -> String {
    format!("{}{}Drivers {year:04}-{month:02}-{day:02}", picked.trim_end_matches(['\\', '/']), std::path::MAIN_SEPARATOR)
}

/// The note on how a backup is used again.
pub const BACKUP_RESTORE_NOTE: &str = "drivers.store.restoreNote";

/// "Backed up N driver packages to <folder>." and one "Not backed up:
/// <name> (<reason>)" per failure.
pub fn backup_outcome(folder: &str, runs: &[PackageRun]) -> (String, bool) {
    let done = runs.iter().filter(|r| r.result.is_ok()).count();
    let mut lines = Vec::new();
    if done > 0 {
        lines.push(tn("drivers.store.backedUp", done as u64, &[("folder", &folder)]));
    }
    lines.extend(runs.iter().filter_map(|r| r.result.as_ref().err().map(|why| tf("drivers.store.notBackedUp", &[("name", &r.name), ("why", why)]))));
    (lines.join("\n"), done == 0)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod removal_tests {
    use super::*;

    fn pkg(published: &str, original: &str, provider: &str, version: &str, devices: usize) -> StorePackage {
        StorePackage {
            published: published.into(),
            original: original.into(),
            provider: provider.into(),
            // As the Windows adapter reads it.
            third_party: !crate::addons::drivers::windows_listing::shipped_with_windows(provider),
            version: version.into(),
            devices: (0..devices).map(|i| StoreDevice { instance_id: format!("D{i}"), name: format!("Device {i}") }).collect(),
            size: Some(1_048_576),
            ..Default::default()
        }
    }

    /// oem1 old, oem2 its newer one, oem3 old but in use, oem4 inbox old, oem5 newest and in use.
    fn store() -> Vec<StorePackage> {
        vec![
            pkg("oem1.inf", "a.inf", "Acme", "1.0.0.0", 0),
            pkg("oem2.inf", "a.inf", "Acme", "3.0.0.0", 0),
            pkg("oem3.inf", "b.inf", "Beta", "1.0.0.0", 1),
            pkg("oem4.inf", "c.inf", "Microsoft", "1.0.0.0", 0),
            pkg("oem5.inf", "b.inf", "Beta", "2.0.0.0", 2),
            pkg("oem6.inf", "c.inf", "Microsoft", "2.0.0.0", 0),
        ]
    }

    fn names(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn remove_old_picks_only_old_packages_that_no_device_uses_and_are_not_inbox() {
        assert_eq!(old_removable(&store()), ["oem1.inf"], "oem3 is in use, oem4 is inbox, the rest are newest");
        assert!(old_removable(&[]).is_empty());
    }

    #[test]
    fn back_up_everything_means_every_third_party_package() {
        assert_eq!(third_party(&store()), ["oem1.inf", "oem2.inf", "oem3.inf", "oem5.inf"]);
    }

    #[test]
    fn ticking_toggles_a_package_and_never_ticks_an_inbox_one() {
        let s = store();
        let mut sel = Selection::default();
        sel.toggle(&s[0]);
        sel.toggle(&s[3]);
        assert_eq!(sel.names(), ["oem1.inf"], "the inbox package gets no tick");
        sel.toggle(&s[1]);
        assert_eq!((sel.len(), sel.contains("oem2.inf")), (2, true));
        sel.toggle(&s[0]);
        assert_eq!(sel.names(), ["oem2.inf"]);
        sel.keep_only(&s[..1]);
        assert!(sel.is_empty(), "a package a new read no longer holds is forgotten");
    }

    #[test]
    fn a_plain_removal_refuses_in_use_inbox_and_unknown_packages_and_runs_the_rest() {
        let plan = plan_removal(&store(), &names(&["oem1.inf", "oem3.inf", "oem4.inf", "oem9.inf", "oem1.inf"]), false);
        assert_eq!(plan.run, ["oem1.inf"], "listed twice, run once");
        assert_eq!(
            plan.refused,
            [
                ("oem3.inf".to_string(), "a device uses it".to_string()),
                ("oem4.inf".to_string(), crate::i18n::t(super::super::engine::words().ships_with_system).to_string()),
                ("oem9.inf".to_string(), "it is not in the driver store".to_string())
            ]
        );
    }

    #[test]
    fn force_counts_for_one_package_only_and_never_for_an_inbox_one() {
        assert_eq!(plan_removal(&store(), &names(&["oem3.inf"]), true).run, ["oem3.inf"]);
        let many = plan_removal(&store(), &names(&["oem3.inf", "oem1.inf"]), true);
        assert_eq!((many.run, many.refused.len()), (names(&["oem1.inf"]), 1), "two packages: no force");
        assert!(plan_removal(&store(), &names(&["oem4.inf"]), true).run.is_empty());
    }

    fn done(name: &str) -> PackageRun {
        PackageRun { name: name.into(), result: Ok(()) }
    }

    fn failed(name: &str, why: &str) -> PackageRun {
        PackageRun { name: name.into(), result: Err(why.into()) }
    }

    #[test]
    fn the_outcome_says_how_many_were_removed_how_much_was_freed_and_what_stayed() {
        let size = |n: &str| (n != "oem2.inf").then_some(3 * 1_048_576);
        let out = removal_outcome(&[("oem3.inf".into(), crate::i18n::t(IN_USE_REASON).into())], &[done("oem1.inf"), done("oem2.inf")], size);
        assert_eq!(out.message, ("Removed 2 packages, freed 3.0 MB.\nNot removed: oem3.inf (a device uses it)".to_string(), false));
        assert_eq!(out.removed, 2);
    }

    #[test]
    fn nothing_removed_is_an_error_and_an_unknown_size_is_not_told() {
        let out = removal_outcome(&[], &[failed("oem1.inf", "The package is in use")], |_| None);
        assert_eq!(out.message, ("Not removed: oem1.inf (The package is in use)".to_string(), true));
        assert_eq!(out.removed, 0);
        let out = removal_outcome(&[], &[done("oem1.inf")], |_| None);
        assert_eq!(out.message.0, "Removed 1 package.", "no size known: nothing is said about it");
    }

    #[test]
    fn the_backup_goes_into_a_dated_subfolder_of_the_picked_folder() {
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(backup_folder(r"D:\Backups", (2026, 11, 3)), format!(r"D:\Backups{sep}Drivers 2026-11-03"));
        assert_eq!(backup_folder(r"D:\Backups\", (2026, 11, 23)), format!(r"D:\Backups{sep}Drivers 2026-11-23"));
        assert_eq!(backup_folder("/Users/me/Backups/", (2026, 11, 23)), format!("/Users/me/Backups{sep}Drivers 2026-11-23"));
    }

    #[test]
    fn the_backup_outcome_counts_what_was_exported_and_lists_the_failures() {
        let folder = r"D:\B\Drivers 2026-11-23";
        assert_eq!(backup_outcome(folder, &[done("oem1.inf"), done("oem2.inf")]), (format!("Backed up 2 driver packages to {folder}."), false));
        assert_eq!(backup_outcome(folder, &[done("oem1.inf")]).0, format!("Backed up 1 driver package to {folder}."));
        let (text, error) = backup_outcome(folder, &[done("oem1.inf"), failed("oem2.inf", "The system cannot find the file specified")]);
        assert_eq!(text, format!("Backed up 1 driver package to {folder}.\nNot backed up: oem2.inf (The system cannot find the file specified)"));
        assert!(!error);
        assert!(backup_outcome(folder, &[failed("oem2.inf", "x")]).1, "all failed: an error");
    }
}
