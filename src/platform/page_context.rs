//! The page context an add-on draws with (settings, the latest sample, the
//! queue of shared actions, sensors, the secondary text colour) and the
//! owner of a path: the row of another add-on that holds it, found through
//! the owners lookup.

use super::Action;
use crate::addons::leases::{Lease, Sensors};
use crate::sampler::Snapshot;
use crate::settings::Settings;

/// The row of another add-on that owns a path (e.g. the installed app
/// whose folder holds a file), for a link to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// The add-on's id (for [`Action::ShowIn`]).
    pub addon: &'static str,
    /// The add-on's shown name (for the link's words).
    pub page: &'static str,
    /// The row's name ("Steam").
    pub label: String,
}

/// Asks the add-ons that are on who owns a path.
pub type Owners<'a> = &'a std::cell::RefCell<dyn FnMut(&std::path::Path) -> Option<Owner> + 'a>;

/// The other add-ons' report sections: the ones that are on gave theirs,
/// the ones that are off and offer one are not available.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportParts {
    pub sections: Vec<crate::addons::report::Section>,
    pub unavailable: Vec<crate::addons::report::Unavailable>,
}

/// Asks the other add-ons for their report sections.
pub type Reports<'a> = &'a std::cell::RefCell<dyn FnMut() -> ReportParts + 'a>;

/// What an add-on gets while it draws (its page, Summary tile or settings
/// section): the latest performance sample, the global settings (theme,
/// units, speed) and the queue of shared [`Action`]s.
pub struct PageContext<'a> {
    pub settings: &'a Settings,
    pub sample: &'a Snapshot,
    /// Run by the app after the frame is drawn.
    pub actions: Vec<Action>,
    /// The other add-ons that are on, asked by [`PageContext::owner_of`]
    /// (set by the host while it draws an add-on's page).
    pub owners: Option<Owners<'a>>,
    /// The other add-ons, asked by [`PageContext::report_parts`] (set by
    /// the host while it draws an add-on's page).
    pub reports: Option<Reports<'a>>,
    /// Where the host keeps the sensor interest of the surface being drawn
    /// (set by the host; see [`PageContext::sensors`]).
    pub lease: Option<Lease>,
    /// What the add-on that records sensors can do now, asked of the host
    /// before an add-on's page is drawn (Off when none is on).
    pub recording: crate::addons::Recording,
}

impl<'a> PageContext<'a> {
    /// A context with these settings and sample and no action queued.
    pub fn new(settings: &'a Settings, sample: &'a Snapshot) -> Self {
        PageContext { settings, sample, actions: Vec::new(), owners: None, reports: None, lease: None, recording: Default::default() }
    }

    /// The row of another add-on that is on which owns `path` (None when
    /// no add-on that is on claims it).
    pub fn owner_of(&self, path: &std::path::Path) -> Option<Owner> {
        self.owners.and_then(|ask| (ask.borrow_mut())(path))
    }

    /// The other add-ons' report sections (none outside a host).
    pub fn report_parts(&self) -> ReportParts {
        self.reports.map(|ask| (ask.borrow_mut())()).unwrap_or_default()
    }

    /// The shared sensor service, for what is drawn now: the latest frame,
    /// history, statistics and "read now". Asking is what keeps the service
    /// running: the host keeps the interest while this is asked in every
    /// frame and drops it at the end of the first frame it is not. Store
    /// nothing: ask again at every draw. None outside a host.
    pub fn sensors(&self) -> Option<Sensors> {
        self.lease.as_ref().map(Lease::ask)
    }

    /// The colour of secondary text in the current theme.
    pub fn sub_text(&self) -> egui::Color32 {
        crate::widgets::sub_text(&crate::theme::Theme::of(crate::theme::Mode::from_dark(self.settings.dark)))
    }
}
