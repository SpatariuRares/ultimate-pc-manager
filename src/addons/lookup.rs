//! The capability lookup: which add-ons count when a capability is asked for,
//! and the work they still hold.

use super::*;

/// THE place that decides whether a capability counts: it counts only while
/// its add-on is on and not stopping. Every use of a capability goes through
/// this lookup (or [`providers_until_off`], below). The add-ons among `slots`
/// that offer what is `asked`, in registry order; a disabled or stopping
/// add-on offers nothing.
pub(super) fn providers<'s>(slots: impl IntoIterator<Item = &'s mut Slot>, asked: Asked) -> impl Iterator<Item = Provider<'s>> {
    offering(slots, asked, false)
}

/// The first of [`providers`]: the add-on that answers for `asked`.
pub(super) fn provider<'s>(slots: impl IntoIterator<Item = &'s mut Slot>, asked: Asked) -> Option<Provider<'s>> {
    providers(slots, asked).next()
}

/// The documented exception to "not stopping", for the capabilities that
/// speak for work still held: [`UnsavedWork`] (the question before turning
/// off or closing, its answers) and [`CloseWait`] (the reason to wait before
/// closing). An add-on turned off during an uninterruptible operation is
/// stopping but still on, holds that work and the app still has to ask about
/// it before closing (pinned by the close tests), so these count until it is
/// off for good.
pub(super) fn providers_until_off<'s>(slots: impl IntoIterator<Item = &'s mut Slot>, asked: Asked) -> impl Iterator<Item = Provider<'s>> {
    offering(slots, asked, true)
}

/// The one implementation of the rule behind [`providers`] and
/// [`providers_until_off`].
pub(super) fn offering<'s>(slots: impl IntoIterator<Item = &'s mut Slot>, asked: Asked, until_off: bool) -> impl Iterator<Item = Provider<'s>> {
    slots.into_iter().filter(move |s| s.enabled && (until_off || !s.stopping)).filter_map(move |s| match &mut s.entry {
        Entry::Addon(a) => {
            let (id, name) = (a.id(), a.name());
            a.offers(asked).map(|capability| Provider { id, name, capability })
        }
        Entry::Core(_) => None,
    })
}

/// The report sections of the add-ons among `slots`: asked of the ones
/// that are on (through [`providers`]), listed as not available for the
/// ones that are off and declare a section.
pub(super) fn report_parts<'s>(slots: impl Iterator<Item = &'s mut Slot>) -> crate::platform::ReportParts {
    let slots: Vec<&mut Slot> = slots.collect();
    let unavailable = slots
        .iter()
        .filter(|s| !s.enabled || s.stopping)
        .filter_map(|s| match &s.entry {
            Entry::Addon(a) => a.report_section_title().map(|title| report::Unavailable { addon: a.id(), title: title.into(), reason: format!("The {} add-on is off.", english_name(a.as_ref())) }),
            Entry::Core(_) => None,
        })
        .collect();
    let sections = providers(slots, Asked::ReportSection)
        .filter_map(|p| match p.capability {
            Capability::ReportSection(r) => Some(r.report_section()),
            _ => None,
        })
        .collect();
    crate::platform::ReportParts { sections, unavailable }
}

/// The one other exception: asks an add-on that is off whatever its state,
/// for the notice that tells a column it is no longer drawn (the add-on may
/// have been turned off in this very frame, so no lookup would reach it).
pub(super) fn ask_directly(addon: &mut dyn Addon, asked: Asked) -> Option<Capability<'_>> {
    addon.offers(asked)
}

/// The question about the unsaved work of the add-on in `slot`, which is
/// being turned off or closed with (see [`providers_until_off`]).
pub(super) fn unsaved_work_of(slot: &mut Slot) -> Option<&'static str> {
    providers_until_off(std::iter::once(slot), Asked::UnsavedWork).find_map(|p| match p.capability {
        Capability::UnsavedWork(work) => work.unsaved_work(),
        _ => None,
    })
}

/// Saves the unsaved work of the add-on in `slot` (true when there is none to
/// save or it was saved).
pub(super) fn save_work_of(slot: &mut Slot) -> bool {
    providers_until_off(std::iter::once(slot), Asked::UnsavedWork)
        .find_map(|p| match p.capability {
            Capability::UnsavedWork(work) => Some(work.save_work()),
            _ => None,
        })
        .unwrap_or(true)
}
