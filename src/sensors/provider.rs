//! The interface every sensor provider implements, and the list of the
//! providers the app uses. A new provider (Energy Meter, battery, disks,
//! NVML, ...) is a module under `sensors/` plus one line in [`standard`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::model::{CounterSet, Reading};
use super::service::ProviderGroup;
use crate::perfdata::StaticInfo;

/// How long a read may take before the provider counts as not responding.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);

/// A source of readings. It is built on, read on and dropped on its own
/// worker thread (so it need not be `Send`: PDH handles, vendor DLLs), and
/// dropped when nobody asks for sensors any more (DLLs unloaded then).
pub trait Provider {
    /// Its name in "Sources on this PC" and "Read from" ("Windows counters").
    fn name(&self) -> &'static str;
    /// Whether it can work on this PC; `Err` says why not ("needs
    /// administrator", "no NVIDIA GPU"). Checked once, before any read.
    fn availability(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Whether this PC has the hardware it is for (an AMD processor for the
    /// Ryzen SDK, an NVIDIA card for NVML). When it is unavailable and not for
    /// this PC, it is left out of "Sources on this PC" and shows no rows, so
    /// an Intel PC never sees AMD's sources. Asked only when
    /// [`Provider::availability`] fails. Default: yes.
    fn for_this_pc(&mut self) -> bool {
        true
    }
    /// The rows it would fill, unavailable for `why`, listed when
    /// [`Provider::availability`] fails (e.g. "needs AMD's add-on" on every
    /// Ryzen power row). Default: none.
    fn unavailable_readings(&mut self, _why: &str, _at: Instant) -> Vec<Reading> {
        Vec::new()
    }
    /// Reads what it can now. Partial results are fine: a reading it cannot
    /// get is returned unavailable with its reason, or left out.
    fn read(&mut self, at: Instant) -> Vec<Reading>;
    /// Told before each read whether something looks at the hardware sensors
    /// (a page, tile, recording or alert: an interest in
    /// [`ProviderGroup::Hardware`]). A counter provider that also reads
    /// hardware (the health of a disk) reads it only then. Default: ignored.
    fn hardware_wanted(&mut self, _wanted: bool) {}
    /// What the last [`Provider::read`] counted, for what is more than one
    /// plain number (see [`CounterSet`]); called once after each read, on the
    /// same thread. Default: nothing.
    fn counted(&mut self) -> Vec<CounterSet> {
        Vec::new()
    }
    /// The machine's fixed facts, when this provider reports them (see
    /// [`crate::sensors::machine::MachineFacts`]). Asked after a read is
    /// published, on the same thread, until it reports them: reading them
    /// may be slow and never holds up the first figures. Default: none.
    fn machine(&mut self) -> Option<Arc<StaticInfo>> {
        None
    }
    /// Whether "Sources on this PC" lists it. A provider that reports no
    /// readings (only the machine's facts) is not a source of any figure.
    /// Default: yes.
    fn listed(&self) -> bool {
        true
    }
    /// The longest one read may take before its readings are reported as
    /// "not responding" (the other providers go on meanwhile).
    fn timeout(&self) -> Duration {
        DEFAULT_TIMEOUT
    }
}

/// Builds a provider on its worker thread.
pub type Factory = Arc<dyn Fn() -> Box<dyn Provider> + Send + Sync>;

/// The providers of the real app, in the order their sources are listed,
/// each with the group that wakes it (see [`ProviderGroup`]). The hardware
/// makers' libraries (AMD, NVIDIA, Intel) do not exist on macOS: their
/// providers are left out there, so their sections are hidden.
pub fn standard() -> Vec<(ProviderGroup, Factory)> {
    use ProviderGroup::{Counters, Hardware};
    fn of(group: ProviderGroup, factory: Factory) -> (ProviderGroup, Factory) {
        (group, factory)
    }
    // Each provider with whether this system has it. On macOS the energy
    // meter and the disks' own counters need root, and DXCore is a Windows
    // interface: they are left out there too.
    let vendor = !cfg!(target_os = "macos");
    let not_mac = !cfg!(target_os = "macos");
    let all = vec![
        (true, of(Counters, Arc::new(|| Box::new(super::cpu::CpuCounters::new())))),
        (not_mac, of(Counters, Arc::new(|| Box::new(super::energy::EnergyMeter::new())))),
        (vendor, of(Hardware, Arc::new(|| Box::new(super::ryzen::RyzenMaster::new())))),
        (true, of(Hardware, Arc::new(|| Box::new(super::power_plan::PowerPlan::new())))),
        (not_mac, of(Counters, Arc::new(|| Box::new(super::disk::DiskCounters::new())))),
        (true, of(Counters, Arc::new(|| Box::new(super::gpu_counters::GpuCounters::new())))),
        (true, of(Counters, Arc::new(|| Box::new(super::system_counters::SystemCounters::new())))),
        (true, of(Counters, Arc::new(|| Box::new(super::machine::MachineFacts::new())))),
        (true, of(Hardware, Arc::new(|| Box::new(super::power::PowerStatusProvider::new())))),
        // Vendor GPU providers before DXCore: their values and reasons win
        // over DXCore's grey rows for the same card.
        (vendor, of(Hardware, Arc::new(|| Box::new(super::nvml::Nvml::new())))),
        (vendor, of(Hardware, Arc::new(|| Box::new(super::adlx::provider())))),
        (vendor, of(Hardware, Arc::new(|| Box::new(super::igcl::provider())))),
        (not_mac, of(Hardware, Arc::new(|| Box::new(super::dxcore::DxCore::new())))),
        (true, of(Hardware, Arc::new(|| Box::new(super::board::FirmwareTables::new())))),
        (vendor, of(Hardware, Arc::new(|| Box::new(super::intel_dtt::IntelDtt::new())))),
        // A new provider: one line here (its module under `sensors/`), in
        // the group that should wake it.
    ];
    all.into_iter().filter_map(|(here, p)| here.then_some(p)).collect()
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_hardware_makers_libraries_are_not_registered() {
        use crate::sensors::{adlx, igcl, intel_dtt, nvml, ryzen};
        let names: Vec<&str> = super::standard().iter().map(|(_, factory)| factory().name()).collect();
        for vendor in [ryzen::SOURCE, nvml::SOURCE, adlx::SOURCE, igcl::SOURCE, intel_dtt::SOURCE] {
            assert!(!names.contains(&vendor), "{vendor} is hidden on a Mac: {names:?}");
        }
        assert!(names.contains(&"macOS power sources") && names.contains(&"macOS power settings (pmset)"), "{names:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_providers_without_data_there_are_not_registered() {
        use crate::sensors::{cpu, disk, dxcore, energy};
        let names: Vec<&str> = super::standard().iter().map(|(_, factory)| factory().name()).collect();
        for gone in [energy::SOURCE, disk::SOURCE, dxcore::SOURCE] {
            assert!(!names.contains(&gone), "{gone} is hidden on a Mac: {names:?}");
        }
        assert!(names.contains(&"macOS counters") && !names.iter().any(|n| n.contains("Windows")), "{names:?}");
        assert_eq!(cpu::SOURCE, "macOS counters");
    }
}
