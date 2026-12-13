//! Tests for `crate::addons::drivers::store`.

use super::*;

/// `pnputil /enum-drivers /devices /format xml` on a real PC, cut down to
/// 16 packages and with the devices' serial numbers replaced.
const REAL: &str = include_str!("../fixtures/pnputil-enum-drivers.xml");

/// The recording read by the Windows adapter's parser: a real store
/// to classify, count and list.
fn real() -> Vec<StorePackage> {
    crate::addons::drivers::windows_listing::parse_store(REAL).expect("the recorded output parses")
}

fn package<'a>(list: &'a [StorePackage], published: &str) -> &'a StorePackage {
    list.iter().find(|p| p.published == published).unwrap_or_else(|| panic!("{published} is in the recording"))
}

fn flags_of(list: &[StorePackage], published: &str) -> Flags {
    let at = list.iter().position(|p| p.published == published).expect("in the recording");
    classify(list)[at]
}

#[test]
fn an_old_package_has_a_newer_one_of_the_same_inf_and_provider() {
    let list = real();
    assert!(flags_of(&list, "oem81.inf").old, "amdgpio2 2019 has 2024");
    assert!(!flags_of(&list, "oem130.inf").old, "the newest is not old");
    assert!(!flags_of(&list, "oem146.inf").old, "a package alone is not old");
    // The older version is the one in use here: still flagged old.
    let f = flags_of(&list, "oem50.inf");
    assert!(f.old && f.in_use);
    assert!(!flags_of(&list, "oem185.inf").old);
}

#[test]
fn the_same_version_is_told_apart_by_date() {
    let list = real();
    // Three nvhda.inf packages share 1.4.5.7 and a newer version exists: all old.
    for p in ["oem111.inf", "oem63.inf", "oem179.inf"] {
        assert!(flags_of(&list, p).old, "{p}");
    }
    assert!(!flags_of(&list, "oem195.inf").old);

    let pkg = |name: &str, version: &str, date: &str| StorePackage { published: name.into(), original: "x.inf".into(), provider: "P".into(), version: version.into(), date: date.into(), ..Default::default() };
    let tied = [pkg("oem1.inf", "1.0.0.0", "2024-01-01"), pkg("oem2.inf", "1.0.0.0", "2025-01-01")];
    assert_eq!(classify(&tied).iter().map(|f| f.old).collect::<Vec<_>>(), [true, false], "the later date wins a tie");
    let twins = [pkg("oem1.inf", "1.0.0.0", "2024-01-01"), pkg("oem2.inf", "1.0.0.0", "2024-01-01")];
    assert!(classify(&twins).iter().all(|f| !f.old), "identical packages are not old");
}

#[test]
fn versions_compare_by_number_not_by_text() {
    let pkg = |name: &str, version: &str| StorePackage { published: name.into(), original: "x.inf".into(), provider: "P".into(), version: version.into(), date: "2024-01-01".into(), ..Default::default() };
    let list = [pkg("oem1.inf", "10.0.0.0"), pkg("oem2.inf", "9.0.0.0"), pkg("oem3.inf", "10.0")];
    let f = classify(&list);
    assert_eq!((f[0].old, f[1].old, f[2].old), (false, true, false), "10.0 equals 10.0.0.0");
}

#[test]
fn another_provider_or_inf_is_another_family() {
    let pkg = |name: &str, inf: &str, prov: &str, version: &str| StorePackage { published: name.into(), original: inf.into(), provider: prov.into(), version: version.into(), ..Default::default() };
    let list = [pkg("oem1.inf", "a.inf", "Acme", "1.0.0.0"), pkg("oem2.inf", "a.inf", "Other", "2.0.0.0"), pkg("oem3.inf", "b.inf", "Acme", "2.0.0.0"), pkg("oem4.inf", "A.INF", "ACME", "3.0.0.0")];
    let old: Vec<bool> = classify(&list).iter().map(|f| f.old).collect();
    assert_eq!(old, [true, false, false, false], "case does not matter; only a.inf from Acme has a newer one");
}

#[test]
fn in_use_means_at_least_one_device() {
    let list = real();
    assert!(flags_of(&list, "oem146.inf").in_use);
    assert!(!flags_of(&list, "oem185.inf").in_use);
    assert!(flags_of(&list, "oem176.inf").in_use);
}

#[test]
fn microsoft_packages_are_flagged_inbox() {
    let list = real();
    for (name, inbox) in [("oem10.inf", true), ("oem172.inf", true), ("oem191.inf", true), ("oem101.inf", true), ("oem130.inf", false), ("oem178.inf", false)] {
        assert_eq!(flags_of(&list, name).inbox, inbox, "{name}");
    }
    assert_eq!(Flags { old: true, in_use: true, inbox: true }.words().into_iter().map(crate::i18n::t).collect::<Vec<_>>(), ["Old", "In use", "Inbox"]);
    assert!(Flags::default().words().is_empty());
}

#[test]
fn the_figures_count_the_store_as_a_whole() {
    let mut list = real();
    for (i, p) in list.iter_mut().enumerate() {
        p.size = Some(1000 * (i as u64 + 1));
    }
    let flags = classify(&list);
    let f = StoreFigures::of(&list, &flags);
    assert_eq!(f.packages, 16);
    assert_eq!(f.third_party, 12, "four Microsoft packages are inbox");
    // Old, not in use, not inbox: oem81, oem111, oem63, oem179, oem29.
    assert_eq!(f.old, 5);
    assert_eq!(f.bytes, Some(1000 * (16 * 17 / 2)));
    let freeable: u64 = ["oem81.inf", "oem111.inf", "oem63.inf", "oem179.inf", "oem29.inf"].iter().map(|n| package(&list, n).size.unwrap()).sum();
    assert_eq!(f.freeable, Some(freeable));
}

#[test]
fn unknown_sizes_are_not_zero() {
    let list = real();
    let f = StoreFigures::of(&list, &classify(&list));
    assert_eq!((f.bytes, f.freeable), (None, None), "no folder was measured");
}

#[test]
fn the_list_is_by_inf_newest_first_and_follows_the_filter() {
    let packages: Arc<[StorePackage]> = real().into();
    let all = StoreList::build(&packages, "");
    assert_eq!(all.rows.len(), 16);
    let names = |l: &StoreList| l.rows.iter().map(|&i| packages[i].published.clone()).collect::<Vec<_>>();
    let nv = names(&StoreList::build(&packages, "nvhda"));
    assert_eq!(nv, ["oem195.inf", "oem111.inf", "oem63.inf", "oem179.inf"], "newest first, ties by date");
    // A device name, a provider, a class and a published name all match.
    assert_eq!(names(&StoreList::build(&packages, " GIGABIT ")), ["oem50.inf"]);
    assert_eq!(names(&StoreList::build(&packages, "oem10.inf")), ["oem10.inf"]);
    assert!(!names(&StoreList::build(&packages, "steelseries")).is_empty());
    assert!(names(&StoreList::build(&packages, "no such package")).is_empty());
    // Figures describe the store, not the filter.
    assert_eq!(StoreList::build(&packages, "nvhda").figures.packages, 16);
}

#[test]
fn a_list_is_reused_for_the_same_read_and_filter_only() {
    let packages: Arc<[StorePackage]> = real().into();
    let list = StoreList::build(&packages, "nv");
    assert!(list.is_for(&packages, " NV "));
    assert!(!list.is_for(&packages, "amd"));
    let again: Arc<[StorePackage]> = real().into();
    assert!(!list.is_for(&again, "nv"), "a new read");
}

