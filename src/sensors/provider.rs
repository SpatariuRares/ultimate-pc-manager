//! The interface every sensor provider implements, and the list of the
//! providers the app uses. A new provider (Energy Meter, battery, disks,
//! NVML, ...) is a module under `sensors/` plus one line in [`standard`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::model::{CounterSet, Reading};
use super::service::ProviderGroup;
use crate::availability::{is_available, SystemFacility};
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
/// each with the group that wakes it (see [`ProviderGroup`]). Each system
/// lists the providers it has: the hardware makers' Windows libraries
/// (Energy Meter, Ryzen Master, ADLX, IGCL, DXCore, Intel DTT) are built
/// only on Windows. A provider whose facility this system lacks at run time
/// is left out too, so its section is hidden.
pub fn standard() -> Vec<(ProviderGroup, Factory)> {
    built().into_iter().filter(|(needs, _)| needs.is_none_or(is_available)).map(|(_, p)| p).collect()
}

/// Every provider built on this system, each with the system facility it
/// needs, when it needs one, before the missing facilities are left out.
fn built() -> Vec<(Option<SystemFacility>, (ProviderGroup, Factory))> {
    use ProviderGroup::{Counters, Hardware};
    let mut all: Vec<(Option<SystemFacility>, (ProviderGroup, Factory))> = Vec::new();
    let mut add = |needs: Option<SystemFacility>, group: ProviderGroup, factory: Factory| all.push((needs, (group, factory)));
    add(None, Counters, Arc::new(|| Box::new(super::cpu::CpuCounters::new())));
    #[cfg(windows)]
    add(Some(SystemFacility::CpuPower), Counters, Arc::new(|| Box::new(super::energy::EnergyMeter::new())));
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Arc::new(|| Box::new(super::ryzen::RyzenMaster::new())));
    add(None, Hardware, Arc::new(|| Box::new(super::power_plan::PowerPlan::new())));
    add(Some(SystemFacility::DiskCounters), Counters, Arc::new(|| Box::new(super::disk::DiskCounters::new())));
    add(None, Counters, Arc::new(|| Box::new(super::gpu_counters::GpuCounters::new())));
    add(None, Counters, Arc::new(|| Box::new(super::system_counters::SystemCounters::new())));
    add(None, Counters, Arc::new(|| Box::new(super::machine::MachineFacts::new())));
    add(None, Hardware, Arc::new(|| Box::new(super::power::PowerStatusProvider::new())));
    // Vendor GPU providers before DXCore: their values and reasons win
    // over DXCore's grey rows for the same card.
    add(Some(SystemFacility::VendorLibraries), Hardware, Arc::new(|| Box::new(super::nvml::Nvml::new())));
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Arc::new(|| Box::new(super::adlx::provider())));
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Arc::new(|| Box::new(super::igcl::provider())));
    #[cfg(windows)]
    add(Some(SystemFacility::GraphicsAdapters), Hardware, Arc::new(|| Box::new(super::dxcore::DxCore::new())));
    add(None, Hardware, Arc::new(|| Box::new(super::board::FirmwareTables::new())));
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Arc::new(|| Box::new(super::intel_dtt::IntelDtt::new())));
    // A new provider: one line here (its module under `sensors/`), in the
    // group that should wake it, behind `#[cfg(windows)]` when only one
    // system has it.
    all
}

#[cfg(test)]
mod tests {
    use crate::availability::{system_has, unavailable_in_test, SystemFacility};
    use crate::sensors::{cpu, disk, nvml};
    #[cfg(windows)]
    use crate::sensors::{adlx, dxcore, energy, igcl, intel_dtt, ryzen};

    fn names() -> Vec<&'static str> {
        super::standard().iter().map(|(_, factory)| factory().name()).collect()
    }

    /// The hardware makers' libraries this system has providers for.
    fn vendors() -> Vec<&'static str> {
        #[cfg(windows)]
        return vec![ryzen::SOURCE, nvml::SOURCE, adlx::SOURCE, igcl::SOURCE, intel_dtt::SOURCE];
        #[cfg(not(windows))]
        vec![nvml::SOURCE]
    }

    #[test]
    fn without_the_hardware_makers_libraries_their_providers_are_not_registered() {
        let vendors = vendors();
        let all = names();
        assert!(vendors.iter().all(|v| all.contains(v)), "registered where the libraries exist: {all:?}");
        let _hidden = unavailable_in_test(&[SystemFacility::VendorLibraries]);
        let left = names();
        for vendor in &vendors {
            assert!(!left.contains(vendor), "{vendor} is hidden: {left:?}");
        }
        assert_eq!(left.len(), all.len() - vendors.len(), "the others stay: {left:?}");
    }

    #[test]
    fn a_provider_whose_facility_is_missing_is_not_registered() {
        let all = names();
        #[cfg_attr(not(windows), allow(unused_mut))] // Windows adds its own
        let mut gated = vec![(SystemFacility::DiskCounters, disk::SOURCE)];
        #[cfg(windows)]
        gated.extend([(SystemFacility::CpuPower, energy::SOURCE), (SystemFacility::GraphicsAdapters, dxcore::SOURCE)]);
        assert!(gated.iter().all(|(_, p)| all.contains(p)), "{all:?}");
        for (feature, provider) in gated {
            let _hidden = unavailable_in_test(&[feature]);
            let left = names();
            assert!(!left.contains(&provider), "{provider} is hidden without {feature:?}: {left:?}");
            assert_eq!(left.len(), all.len() - 1, "{feature:?}");
        }
        assert!(all.contains(&cpu::SOURCE), "the CPU counters need nothing more");
    }

    /// Every system facility a sensor provider needs, on any system.
    const PROVIDER_FACILITIES: [SystemFacility; 4] = [SystemFacility::CpuPower, SystemFacility::VendorLibraries, SystemFacility::DiskCounters, SystemFacility::GraphicsAdapters];

    /// The provider names as on this system: the facilities it lacks hidden.
    fn names_on_this_system() -> Vec<&'static str> {
        let lacking: Vec<SystemFacility> = SystemFacility::ALL.iter().copied().filter(|f| !system_has(*f)).collect();
        let _as_here = unavailable_in_test(&lacking);
        names()
    }

    #[test]
    fn every_facility_this_system_declares_for_a_provider_has_a_provider_built_here() {
        let needed: Vec<SystemFacility> = super::built().into_iter().filter_map(|(needs, _)| needs).collect();
        for facility in PROVIDER_FACILITIES.into_iter().filter(|f| system_has(*f)) {
            assert!(needed.contains(&facility), "{facility:?} is declared on this system but no provider built here needs it");
        }
    }

    #[test]
    fn the_disk_counters_are_listed_only_where_this_system_reads_them() {
        assert_eq!(names_on_this_system().contains(&disk::SOURCE), cfg!(windows), "only the Windows reader reads disk counters");
    }

    #[test]
    fn only_windows_lists_the_hardware_makers_windows_libraries() {
        let all = names();
        let windows_only = ["Energy Meter", "AMD Ryzen Master SDK", "ADLX", "IGCL", "DXCore", "Intel DTT"];
        let listed: Vec<_> = windows_only.iter().filter(|n| all.contains(n)).collect();
        if cfg!(windows) {
            assert_eq!(listed.len(), windows_only.len(), "{all:?}");
        } else {
            assert!(listed.is_empty(), "{listed:?} in {all:?}");
        }
    }
}
