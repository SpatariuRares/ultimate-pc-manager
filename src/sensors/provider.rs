//! The interface every sensor provider implements, and the list of the
//! providers the app uses. A new provider (Energy Meter, battery, disks,
//! NVML, ...) is a module under `sensors/` plus one line in [`standard`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::model::{CounterSet, Reading};
use super::service::ProviderGroup;
use crate::availability::{Availability, SystemFacility};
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
/// only on Windows. A provider whose facility `availability` lacks is left
/// out too, so its section is hidden; the providers that ask it on their
/// worker threads (the processor clocks, the machine's facts) are given it.
pub fn standard(availability: Availability) -> Vec<(ProviderGroup, Factory)> {
    built(availability)
        .into_iter()
        .filter(|(needs, _, _)| needs.is_none_or(|f| availability.is_available(f)))
        .filter_map(|(_, group, factory)| Some((group, factory?)))
        .collect()
}

/// One provider of the list: the system facility it needs, when it needs
/// one, its group, and how to build it (`None` where this system does not
/// build it).
type Listed = (Option<SystemFacility>, ProviderGroup, Option<Factory>);

/// Every provider of the list, before the missing facilities are left out.
/// A provider whose module says this system does not build it (or reads
/// nothing with it) is listed without a factory, so what it needs is still
/// known here.
fn built(availability: Availability) -> Vec<Listed> {
    use ProviderGroup::{Counters, Hardware};
    let mut all: Vec<Listed> = Vec::new();
    let mut add = |needs: Option<SystemFacility>, group: ProviderGroup, factory: Option<Factory>| all.push((needs, group, factory));
    add(None, Counters, Some(Arc::new(move || Box::new(super::cpu::CpuCounters::new(availability)))));
    add(Some(SystemFacility::CpuPower), Counters, super::energy::factory());
    // Linux: the CPU package power from the kernel's powercap counters
    // (a grey "needs permission" row where only root reads them).
    add(Some(SystemFacility::CpuPower), Counters, super::rapl::factory());
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Some(Arc::new(|| Box::new(super::ryzen::RyzenMaster::new()))));
    add(None, Hardware, super::power_plan::READ_HERE.then(|| -> Factory { Arc::new(|| Box::new(super::power_plan::PowerPlan::new())) }));
    add(Some(SystemFacility::DiskCounters), Counters, Some(Arc::new(|| Box::new(super::disk::DiskCounters::new()))));
    add(None, Counters, Some(Arc::new(|| Box::new(super::gpu_counters::GpuCounters::new()))));
    add(None, Counters, Some(Arc::new(|| Box::new(super::system_counters::SystemCounters::new()))));
    add(None, Counters, Some(Arc::new(move || Box::new(super::machine::MachineFacts::new(availability)))));
    add(None, Hardware, super::power::READ_HERE.then(|| -> Factory { Arc::new(|| Box::new(super::power::PowerStatusProvider::new())) }));
    // Vendor GPU providers before DXCore: their values and reasons win
    // over DXCore's grey rows for the same card.
    add(Some(SystemFacility::VendorLibraries), Hardware, Some(Arc::new(|| Box::new(super::nvml::Nvml::new()))));
    // Linux: AMD and Intel cards' clocks, power and temperature from their
    // kernel drivers (NVIDIA's stay with NVML).
    add(None, Hardware, super::drm_gpu::factory());
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Some(Arc::new(|| Box::new(super::adlx::provider()))));
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Some(Arc::new(|| Box::new(super::igcl::provider()))));
    add(Some(SystemFacility::GraphicsAdapters), Hardware, super::dxcore::factory());
    add(None, Hardware, Some(Arc::new(|| Box::new(super::board::FirmwareTables::new()))));
    // Linux: the kernel's hardware-monitoring chips (temperatures, fans, voltages).
    add(None, Hardware, super::hwmon::factory());
    #[cfg(windows)]
    add(Some(SystemFacility::VendorLibraries), Hardware, Some(Arc::new(|| Box::new(super::intel_dtt::IntelDtt::new()))));
    // A new provider: one line here (its module under `sensors/`), in the
    // group that should wake it. One that only some systems build gives
    // its factory from its module (`None` elsewhere), so the facility it
    // needs is known on every system; the hardware makers' Windows
    // libraries stay behind `#[cfg(windows)]`, since NVML needs their
    // facility on every system.
    all
}

#[cfg(test)]
mod tests {
    use crate::availability::{Availability, SystemFacility};
    use crate::sensors::model::Group;
    use crate::sensors::{cpu, disk, machine, nvml};
    #[cfg(windows)]
    use crate::sensors::{adlx, dxcore, energy, igcl, intel_dtt, ryzen};

    fn names(availability: Availability) -> Vec<&'static str> {
        super::standard(availability).iter().map(|(_, factory)| factory().name()).collect()
    }

    /// The provider of that name from the list built for `availability`,
    /// built on a worker thread as the sensor service does, and `then` asked there.
    fn on_a_worker<T: Send + 'static>(availability: Availability, name: &'static str, then: impl FnOnce(&mut dyn super::Provider) -> T + Send + 'static) -> T {
        let factory = super::standard(availability).into_iter().map(|(_, f)| f).find(|f| f().name() == name).expect(name);
        std::thread::spawn(move || then(factory().as_mut())).join().unwrap()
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
        let all = names(Availability::everything());
        assert!(vendors.iter().all(|v| all.contains(v)), "registered where the libraries exist: {all:?}");
        let left = names(Availability::everything_without(&[SystemFacility::VendorLibraries]));
        for vendor in &vendors {
            assert!(!left.contains(vendor), "{vendor} is hidden: {left:?}");
        }
        assert_eq!(left.len(), all.len() - vendors.len(), "the others stay: {left:?}");
    }

    #[test]
    fn a_provider_whose_facility_is_missing_is_not_registered() {
        let all = names(Availability::everything());
        #[cfg_attr(not(windows), allow(unused_mut))] // Windows adds its own
        let mut gated = vec![(SystemFacility::DiskCounters, disk::SOURCE)];
        #[cfg(windows)]
        gated.extend([(SystemFacility::CpuPower, energy::SOURCE), (SystemFacility::GraphicsAdapters, dxcore::SOURCE)]);
        #[cfg(target_os = "linux")]
        gated.push((SystemFacility::CpuPower, crate::sensors::rapl::SOURCE));
        assert!(gated.iter().all(|(_, p)| all.contains(p)), "{all:?}");
        for (facility, provider) in gated {
            let left = names(Availability::everything_without(&[facility]));
            assert!(!left.contains(&provider), "{provider} is hidden without {facility:?}: {left:?}");
            assert_eq!(left.len(), all.len() - 1, "{facility:?}");
        }
        assert!(all.contains(&cpu::SOURCE), "the CPU counters need nothing more");
    }

    #[test]
    fn the_cpu_provider_on_its_worker_leaves_out_the_clocks_the_value_lacks() {
        let groups = |availability| on_a_worker(availability, cpu::SOURCE, |p| p.read(std::time::Instant::now()).into_iter().map(|r| r.group).collect::<Vec<_>>());
        assert!(groups(Availability::everything()).iter().any(|g| *g != Group::Utilization), "with the clocks, their rows are listed");
        let without = groups(Availability::everything_without(&[SystemFacility::CpuClocks]));
        assert!(without.iter().all(|g| *g == Group::Utilization), "without the clocks, only the utilisation: {without:?}");
    }

    #[test]
    fn the_machine_facts_provider_on_its_worker_reports_none_without_the_machine_information() {
        let without = Availability::everything_without(&[SystemFacility::MachineInformation]);
        assert!(on_a_worker(without, machine::SOURCE, |p| p.machine().is_none()), "no blank facts from the worker");
    }

    #[test]
    fn every_facility_this_system_declares_for_a_provider_has_a_provider_built_here() {
        let this_system = Availability::this_system();
        let listed = super::built(this_system);
        let gating: Vec<SystemFacility> = listed.iter().filter_map(|(needs, _, _)| *needs).collect();
        assert!(gating.contains(&SystemFacility::CpuPower), "the list names what a provider needs on every system: {gating:?}");
        for facility in gating.into_iter().filter(|f| this_system.is_available(*f)) {
            let built_here = listed.iter().any(|(needs, _, factory)| *needs == Some(facility) && factory.is_some());
            assert!(built_here, "{facility:?} is declared on this system but no provider built here needs it");
        }
    }

    #[test]
    fn no_provider_listed_on_this_system_is_a_stand_in_that_reads_nothing() {
        let stand_in = crate::availability::not_read_on_this_system();
        for (_, factory) in super::standard(Availability::this_system()) {
            let (name, answer) = std::thread::spawn(move || {
                let mut provider = factory();
                (provider.name(), provider.availability())
            })
            .join()
            .unwrap();
            assert_ne!(answer.err().as_deref(), Some(stand_in.as_str()), "{name} is listed but is a stand-in on this system");
        }
    }

    #[test]
    fn the_disk_counters_are_listed_only_where_this_system_reads_them() {
        assert_eq!(names(Availability::this_system()).contains(&disk::SOURCE), cfg!(any(windows, target_os = "linux")), "the Windows and Linux readers read disk counters");
    }

    #[test]
    fn the_hardware_monitoring_chips_are_listed_only_on_linux() {
        assert_eq!(names(Availability::everything()).contains(&crate::sensors::hwmon::SOURCE), cfg!(target_os = "linux"));
    }

    #[test]
    fn the_amd_and_intel_graphics_drivers_are_listed_only_on_linux() {
        assert_eq!(names(Availability::everything()).contains(&crate::sensors::drm_gpu::SOURCE), cfg!(target_os = "linux"));
    }

    #[test]
    fn the_powercap_energy_counters_are_listed_only_on_linux() {
        assert_eq!(names(Availability::everything()).contains(&crate::sensors::rapl::SOURCE), cfg!(target_os = "linux"));
    }

    #[test]
    fn only_windows_lists_the_hardware_makers_windows_libraries() {
        let all = names(Availability::everything());
        let windows_only = ["Energy Meter", "AMD Ryzen Master SDK", "ADLX", "IGCL", "DXCore", "Intel DTT"];
        let listed: Vec<_> = windows_only.iter().filter(|n| all.contains(n)).collect();
        if cfg!(windows) {
            assert_eq!(listed.len(), windows_only.len(), "{all:?}");
        } else {
            assert!(listed.is_empty(), "{listed:?} in {all:?}");
        }
    }
}
