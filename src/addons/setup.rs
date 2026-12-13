//! Building the host and its saved section: the add-ons' on/off state and
//! their own settings.

use super::*;

impl AddonHost {
    /// The standard registry with every add-on on.
    #[cfg(test)]
    pub fn standard() -> Self {
        Self::from_section(&serde_json::Value::Null, crate::availability::Availability::this_system())
    }

    /// The standard registry with each add-on's state read from the
    /// settings' `addons` section (`{ id: { "enabled": bool, "settings":
    /// <opaque>, ... } }`). Add-ons not in the section are on. The add-ons
    /// that are on are started.
    pub fn from_section(section: &serde_json::Value, availability: crate::availability::Availability) -> Self {
        Self::with_context(registry(), section, AddonContext::system(availability))
    }

    /// Like [`AddonHost::from_section`], for tests: the add-ons get a context
    /// whose executor records the requests (returned too) and launches nothing.
    #[cfg(test)]
    pub fn for_tests(section: &serde_json::Value) -> (Self, std::sync::Arc<crate::platform::RecordingRunner>) {
        Self::for_tests_with(registry(), section)
    }

    /// Like [`AddonHost::from_section`] with every add-on on, for tests:
    /// the registry is `entries` (the standard one with stand-ins), over the
    /// real context on a system having `availability`.
    #[cfg(test)]
    pub fn system_with(entries: Vec<Entry>, availability: crate::availability::Availability) -> Self {
        Self::with_context(entries, &serde_json::json!({}), AddonContext::system(availability))
    }

    /// The standard registry with every add-on on, over a context whose
    /// sensor service is `sensors` (made of fake providers).
    #[cfg(test)]
    pub fn over_sensors(sensors: crate::sensors::SensorService) -> Self {
        let (context, _) = AddonContext::recording_over(sensors);
        Self::with_context(registry(), &serde_json::json!({}), context)
    }

    /// Like [`AddonHost::for_tests`], with a registry of the test's own.
    #[cfg(test)]
    pub fn for_tests_with(entries: Vec<Entry>, section: &serde_json::Value) -> (Self, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (context, runner) = AddonContext::recording();
        (Self::with_context(entries, section, context), runner)
    }

    /// Like [`AddonHost::for_tests_with`], on a system having `availability`.
    #[cfg(test)]
    pub fn for_tests_having(entries: Vec<Entry>, section: &serde_json::Value, availability: crate::availability::Availability) -> (Self, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (context, runner) = AddonContext::recording();
        (Self::with_context(entries, section, context.on(availability)), runner)
    }

    /// Like [`AddonHost::for_tests_with`], as if the app ran on `system`.
    #[cfg(test)]
    pub fn for_tests_on(entries: Vec<Entry>, system: System) -> (Self, std::sync::Arc<crate::platform::RecordingRunner>) {
        Self::for_tests_on_with(entries, system, &serde_json::Value::Null)
    }

    /// [`AddonHost::for_tests_on`] with saved settings.
    #[cfg(test)]
    pub fn for_tests_on_with(entries: Vec<Entry>, system: System, section: &serde_json::Value) -> (Self, std::sync::Arc<crate::platform::RecordingRunner>) {
        let (context, runner) = AddonContext::recording();
        (Self::with_context_on(entries, section, context, system), runner)
    }

    /// The context the add-ons get (Summary's tiles and the tests use its
    /// sensor service).
    pub fn context(&self) -> &AddonContext {
        &self.context
    }

    /// The host for `entries`: each add-on gets its saved settings (on or
    /// off), then the add-ons that are on are started with `context`.
    pub(super) fn with_context(entries: Vec<Entry>, section: &serde_json::Value, context: AddonContext) -> Self {
        Self::with_context_on(entries, section, context, System::current())
    }

    /// Like [`AddonHost::with_context`] on `system`: an add-on not designed
    /// for it is left out (never listed, never started). Its saved state
    /// stays in the settings file, which `write_section` keeps.
    pub(super) fn with_context_on(entries: Vec<Entry>, section: &serde_json::Value, context: AddonContext, system: System) -> Self {
        let slots = entries
            .into_iter()
            .filter(|entry| match entry {
                Entry::Addon(addon) => addon.requirements().systems.contains(&system),
                Entry::Core(_) => true,
            })
            .map(|entry| {
                let saved = section.get(entry.id()).filter(|_| matches!(entry, Entry::Addon(_)));
                let enabled = saved.and_then(|e| e.get("enabled")).and_then(|v| v.as_bool()).unwrap_or(true);
                Slot { entry, enabled, stopping: false, settings: serde_json::Value::Null }
            })
            .collect();
        let mut host = AddonHost { slots, context, asking: None, closing: false, shown: FrameSet::default(), tiles: FrameSet::default(), columns: FrameSet::default() };
        for i in 0..host.slots.len() {
            let id = host.slots[i].entry.id();
            let saved = section.get(id).and_then(|e| e.get("settings")).cloned().unwrap_or_default();
            host.set_settings(id, saved);
            let slot = &mut host.slots[i];
            if let (Entry::Addon(addon), true) = (&mut slot.entry, slot.enabled) {
                addon.start(&host.context);
            }
        }
        host
    }

    /// Writes each add-on's on/off state and settings into the `addons`
    /// section, keeping every other field and every id it does not know.
    pub fn write_section(&self, section: &mut serde_json::Value) {
        if !section.is_object() {
            *section = serde_json::Value::Object(Default::default());
        }
        let map = section.as_object_mut().expect("object");
        for slot in &self.slots {
            let Entry::Addon(addon) = &slot.entry else { continue };
            let entry = map.entry(addon.id()).or_insert_with(|| serde_json::json!({}));
            if !entry.is_object() {
                *entry = serde_json::json!({});
            }
            entry["enabled"] = serde_json::Value::Bool(slot.enabled);
            match self.settings(addon.id()).unwrap_or_default() {
                serde_json::Value::Null => {
                    if let Some(m) = entry.as_object_mut() {
                        m.remove("settings");
                    }
                }
                settings => entry["settings"] = settings,
            }
        }
    }

    /// An add-on's own settings: what it reports ([`Addon::settings`]),
    /// else what was saved for it (`Null` if none). `None` for core pages
    /// and unknown ids.
    pub fn settings(&self, id: &str) -> Option<serde_json::Value> {
        let slot = self.slot(id)?;
        let Entry::Addon(addon) = &slot.entry else { return None };
        Some(match addon.settings() {
            serde_json::Value::Null => slot.settings.clone(),
            own => own,
        })
    }

    /// Replaces an add-on's own settings and hands them to it
    /// ([`Addon::load_settings`]). Returns false for core pages and unknown
    /// ids. Saved by the next `write_section`.
    pub fn set_settings(&mut self, id: &str, settings: serde_json::Value) -> bool {
        match self.slots.iter_mut().find(|s| s.entry.id() == id) {
            Some(Slot { entry: Entry::Addon(addon), settings: kept, .. }) => {
                addon.load_settings(&settings);
                *kept = settings;
                true
            }
            _ => false,
        }
    }

    /// Takes in the settings the add-ons changed themselves (a choice on
    /// their page). Returns true if any changed, so the caller saves the
    /// section; the app calls it every frame.
    pub fn sync_settings(&mut self) -> bool {
        let mut changed = false;
        for slot in &mut self.slots {
            let Entry::Addon(addon) = &slot.entry else { continue };
            let own = addon.settings();
            if !own.is_null() && own != slot.settings {
                slot.settings = own;
                changed = true;
            }
        }
        changed
    }
}
