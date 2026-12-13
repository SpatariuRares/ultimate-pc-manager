//! The review of an AUR package: what the user must have read before it is
//! built, the reviews asked for, and the one confirmed on this thread.

use super::*;

/// What the user must have read before a package is built: its PKGBUILD as
/// the AUR has it now, told apart by version and "Last Modified" (a script
/// changed without a new version needs a new confirmation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub name: String,
    pub version: String,
    pub last_modified: String,
    /// Its package base, whose PKGBUILD it is (split packages share one).
    pub base: String,
}

impl Review {
    /// Its PKGBUILD on the AUR.
    pub fn pkgbuild_link(&self) -> String {
        format!("{PKGBUILD_PAGE}{}", self.base)
    }

    /// Its page on the AUR.
    pub fn page_link(&self) -> String {
        format!("{PACKAGE_PAGE}{}", self.name)
    }

    /// The only action that confirms it.
    pub fn confirm_label(&self) -> String {
        tf("packageManager.aur.confirm", &[("name", &self.name), ("version", &self.version)])
    }

    /// Why it was not built, and how to build it.
    pub fn text(&self) -> String {
        tf("packageManager.aur.needsReview", &[("pkgbuild", &self.pkgbuild_link()), ("page", &self.page_link()), ("confirm", &self.confirm_label())])
    }
}

/// The reviews last asked for, one per package: what the page offers to
/// confirm. Holding one here never confirms it.
pub(super) static PENDING: Mutex<Vec<Review>> = Mutex::new(Vec::new());

/// The review last asked for `name`, if any.
pub fn pending_review(name: &str) -> Option<Review> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.name == name).cloned()
}

/// Records `review` as the one asked for its package.
pub(crate) fn ask_review(review: &Review) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|r| r.name != review.name);
    pending.push(review.clone());
}

std::thread_local! {
    /// The review the user confirmed for the action running on this thread.
    static CONFIRMED: std::cell::RefCell<Option<Review>> = const { std::cell::RefCell::new(None) };
}

/// Runs `work` (one explicit, per-package action) with `review` confirmed
/// on this thread: an install or update of exactly that package, at that
/// version and "Last Modified", builds it. Nothing else ever confirms.
pub fn confirmed<R>(review: &Review, work: impl FnOnce() -> R) -> R {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            CONFIRMED.with(|c| c.borrow_mut().take());
        }
    }
    CONFIRMED.with(|c| *c.borrow_mut() = Some(review.clone()));
    let _clear = Clear;
    work()
}

/// Whether `review` is the one confirmed on this thread.
pub(super) fn is_confirmed(review: &Review) -> bool {
    CONFIRMED.with(|c| c.borrow().as_ref() == Some(review))
}
