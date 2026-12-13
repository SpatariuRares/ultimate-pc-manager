//! The AMD Ryzen Master Monitoring SDK provider: package, cores and SoC
//! power, the PPT limit, package temperature, core and SoC voltages and the
//! Fabric Clock (FCLK) of AMD processors.
//!
//! The SDK is AMD's free add-on: found through its registry key, it needs
//! administrator rights and AMD's driver, and does not work in a virtual
//! machine. Each of those is the reason shown on every Ryzen row (and in
//! "Sources on this PC") until it is solved, and Power & Freq's band offers
//! "Get AMD's add-on" and "Restart as administrator" from those reasons.
//! The SDK's `Platform.dll` is loaded only when its registry key exists and
//! everything above is met, and unloaded when the last provider using it is
//! dropped (the add-on stops). The SDK is one object per process
//! (`GetPlatform` returns the same `IPlatform` to every caller), so every
//! provider shares one [`Session`]: started once, closed once. On other
//! processors the provider lists no row.
//!
//! # The SDK's interface
//!
//! The SDK is C++ classes with pure virtual methods (no COM, no IUnknown),
//! shipped as headers in its `include` folder (`IPlatform.h`,
//! `IDeviceManager.h`, `IDevice.h`, `ICPUEx.h`; AMD's readme in the SDK and
//! <https://www.amd.com/en/developer/ryzen-master-monitoring-sdk.html>).
//! The binding below follows the 2024-2025 headers of SDK 3.1 (as
//! redistributed, e.g. github.com/AhmadZaqiq/FusionHUD
//! `FusionHUD.Performance/Dependencies/AMD/include`), cross-checked with two
//! independent bindings that call the SDK without C++
//! (github.com/ExplodingCB/tempmanager `src/sensors/ryzen_sdk.rs`, layout
//! test against the installed x64 headers; github.com/Data-Corruption/NanoMonitor
//! `src/cpu.zig`) and C++ shims built against SDK 3.1.1.5478
//! (github.com/rgroenewoudt/HwMonitor `lib/ryzenmaster`,
//! github.com/eddygk/cpu-temp-widget `native/RmTemp.cpp`):
//!
//! ```cpp
//! extern "C" IPlatform& GetPlatform(void);          // Platform.dll export
//! class IPlatform {                                  // no virtual destructor
//!   virtual bool Init(const char* pszBoardVendor = NULL, bool bUseCPUOnly = false); // 0
//!   virtual bool UnInit(void);                                                       // 1
//!   virtual IDeviceManager& GetIDeviceManager(void);                                 // 2
//! };
//! class IDeviceManager {                             // no virtual destructor
//!   virtual bool Init(const char*, bool);            // 0
//!   virtual bool UnInit(void);                       // 1
//!   virtual IDevice* GetDevice(AOD_DEVICE_TYPE, unsigned long);   // 2 or 3 (overloads:
//!   virtual IDevice* GetDevice(unsigned long);                    // MSVC may swap them)
//!   ...
//! };
//! class IDevice { Init 0, UnInit 1, GetName 2, GetDescription 3, GetVendor 4,
//!   GetRole 5, GetClassName 6, GetType 7, GetIndex 8, virtual ~IDevice() 9 };
//! class ICPUEx : public IDevice { /* overrides reuse 2..8 */ GetL1DataCache 10,
//!   GetL1InstructionCache 11, GetL2Cache 12, GetL3Cache 13, GetCoreCount 14,
//!   GetCorePark 15, GetPackage 16, GetCPUParameters 17, GetChipsetName 18,
//!   GetFamily 19, GetStepping 20, GetModel 21 };
//! enum AOD_DEVICE_TYPE { dtInvalid = -1, dtCPU = 0, dtBIOS = 1 };
//! enum AOD_STATUS_CODE { bFailure = -1, bSuccess = 0, bInvalidInput = 1,
//!   bBiosFuncNotImpemented = 2, bCoreParkingDisabled = 3, bUnsupportedFunction = 4 };
//! ```
//!
//! Only the slots whose place does not depend on overload order are relied
//! on; `GetDevice` is called as `(dtCPU, 0)`, which both overloads answer
//! with the first CPU. Before any read, the device must say it is a CPU
//! (`GetType`) and give a plausible core count (`GetCoreCount`), so a wrong
//! slot map is reported as a reason instead of read as values. Older SDKs
//! (2023 headers: shorter `EffectiveFreqData` and `CPUParameters`, mangled
//! `GetPlatform`) are refused by their `Platform.dll` file version
//! ([`MIN_SDK`]). AMD asks for at most one `GetCPUParameters` a second.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::model::{Device, Group, Reading, Unit};
use super::provider::Provider;

pub use super::amd_addon::{AMD_URL, NEEDS_ADMIN, NEEDS_SDK, SDK_TOO_OLD, SOURCE};

/// Not an AMD processor: no Ryzen rows at all.
pub const NOT_AMD: &str = "AMD processors only";
/// The SDK's driver is not running.
pub const DRIVER_STOPPED: &str = "AMD's driver is not running";
/// The SDK refuses to work in a virtual machine.
pub const VIRTUAL_MACHINE: &str = "not available in a virtual machine";
/// The SDK answered, but with zero for this value.
pub const ZEROS: &str = "AMD's SDK reports zero";
/// `Platform.dll` could not be loaded, or its `Init` refused.
pub const SDK_DID_NOT_START: &str = "AMD's SDK did not start";
/// The SDK started but gave no usable CPU device.
pub const SDK_NO_CPU: &str = "AMD's SDK found no processor";
/// `GetCPUParameters` answered `bUnsupportedFunction`.
pub const SDK_UNSUPPORTED: &str = "AMD's SDK does not support this processor";
/// `GetCPUParameters` answered another failure.
pub const SDK_READ_FAILED: &str = "AMD's SDK could not read the processor";

/// The oldest SDK whose interface matches the binding (major, minor).
pub const MIN_SDK: (u16, u16) = (3, 1);
/// AMD: `GetCPUParameters` at most once a second (it loads the SMU).
pub const MIN_CALL_INTERVAL: Duration = Duration::from_secs(1);

/// What decides whether the SDK can work on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// The processor is an AMD one.
    pub amd: bool,
    /// The SDK's folder, when its registry key and DLL are there.
    pub sdk: Option<PathBuf>,
    /// `Platform.dll`'s file version (a.b.c.d), when it has one.
    pub version: Option<[u16; 4]>,
    pub virtual_machine: bool,
    pub admin: bool,
    pub driver_running: bool,
}

/// Whether the SDK can be read here: its folder, or the first reason it
/// cannot (in the order the user has to solve them).
pub fn diagnose(p: &Probe) -> Result<PathBuf, &'static str> {
    if !p.amd {
        return Err(NOT_AMD);
    }
    let Some(sdk) = &p.sdk else { return Err(NEEDS_SDK) };
    if !p.version.is_some_and(|v| (v[0], v[1]) >= MIN_SDK) {
        Err(SDK_TOO_OLD)
    } else if p.virtual_machine {
        Err(VIRTUAL_MACHINE)
    } else if !p.admin {
        Err(NEEDS_ADMIN)
    } else if !p.driver_running {
        Err(DRIVER_STOPPED)
    } else {
        Ok(sdk.clone())
    }
}

/// How starting or calling the SDK went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `Platform.dll` (or a DLL it needs) did not load.
    NotLoaded,
    /// No `extern "C"` `GetPlatform` export (an SDK older than 3.x).
    NoEntryPoint,
    /// `IPlatform::Init` returned false.
    InitRefused,
    /// No device, not a CPU, or no plausible core count.
    NoCpu,
    /// `GetCPUParameters` returned this `AOD_STATUS_CODE` (not `bSuccess`).
    Status(i32),
}

/// The reason a [`Failure`] gives on the rows and in "Sources on this PC".
pub fn failure_reason(f: Failure) -> &'static str {
    match f {
        Failure::NotLoaded => SDK_DID_NOT_START,
        Failure::InitRefused => SDK_DID_NOT_START,
        Failure::NoEntryPoint => SDK_TOO_OLD,
        Failure::NoCpu => SDK_NO_CPU,
        Failure::Status(4) => SDK_UNSUPPORTED,
        Failure::Status(_) => SDK_READ_FAILED,
    }
}

/// What the SDK's `GetCPUParameters` gives, in plain units (0 = not reported).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuParameters {
    /// fPPTValue: the package power.
    pub package_power_w: f64,
    /// fVDDCR_VDD_Power: all cores.
    pub cores_power_w: f64,
    /// fVDDCR_SOC_Power.
    pub soc_power_w: f64,
    /// fPPTLimit.
    pub ppt_limit_w: f64,
    /// dTemperature.
    pub temperature_c: f64,
    /// dAvgCoreVoltage.
    pub core_voltage_v: f64,
    /// dSocVoltage.
    pub soc_voltage_v: f64,
    /// fFCLKP0Freq (MHz).
    pub fclk_mhz: f64,
}

/// `EffectiveFreqData` of `IDevice.h` (SDK 3.1). The arrays are optional:
/// with `uLength` 0 and null pointers the SDK fills only the scalars.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RawFreqData {
    pub length: u32,
    pub freq: *mut f64,
    pub state: *mut f64,
    pub current_freq: *mut f64,
    pub current_temp: *mut f64,
}

/// `CPUParameters` of `IDevice.h` (SDK 3.1), field for field. `repr(C)`
/// pads like MSVC: 4 bytes after `eMode` (the next field is 8-aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RawCpuParameters {
    pub oc_mode: u32,
    pub freq_data: RawFreqData,
    pub peak_core_voltage: f64,
    pub peak_core_voltage_1: f64,
    pub soc_voltage: f64,
    pub temperature: f64,
    pub avg_core_voltage: f64,
    pub avg_core_voltage_1: f64,
    pub peak_speed: f64,
    pub ppt_limit: f32,
    pub ppt_value: f32,
    pub tdc_limit_vdd: f32,
    pub tdc_value_vdd: f32,
    pub tdc_value_vdd_1: f32,
    pub edc_limit_vdd: f32,
    pub edc_value_vdd: f32,
    pub edc_value_vdd_1: f32,
    pub chtc_limit: f32,
    pub fclk_p0_freq: f32,
    pub cclk_fmax: f32,
    pub tdc_limit_soc: f32,
    pub tdc_value_soc: f32,
    pub edc_limit_soc: f32,
    pub edc_value_soc: f32,
    pub vddcr_vdd_power: f32,
    pub vddcr_soc_power: f32,
    pub tdc_limit_ccd: f32,
    pub tdc_value_ccd: f32,
    pub edc_limit_ccd: f32,
    pub edc_value_ccd: f32,
}

impl Default for RawCpuParameters {
    fn default() -> Self {
        // SAFETY: plain numbers and raw pointers; all zero bits is valid
        // (null pointers, length 0).
        unsafe { std::mem::zeroed() }
    }
}

/// The SDK's answer in plain units. A value that is not a finite positive
/// number stays 0 (shown as [`ZEROS`]).
pub fn parameters(raw: &RawCpuParameters) -> CpuParameters {
    let f = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
    CpuParameters {
        package_power_w: f(raw.ppt_value as f64),
        cores_power_w: f(raw.vddcr_vdd_power as f64),
        soc_power_w: f(raw.vddcr_soc_power as f64),
        ppt_limit_w: f(raw.ppt_limit as f64),
        temperature_c: f(raw.temperature),
        core_voltage_v: f(raw.avg_core_voltage),
        soc_voltage_v: f(raw.soc_voltage),
        fclk_mhz: f(raw.fclk_p0_freq as f64),
    }
}

/// What one `GetCPUParameters` call answered: the status code and the
/// filled struct.
pub fn answer(status: i32, raw: &RawCpuParameters) -> Result<CpuParameters, &'static str> {
    if status == 0 {
        Ok(parameters(raw))
    } else {
        Err(failure_reason(Failure::Status(status)))
    }
}

/// The Ryzen rows: with the SDK's values, or every one unavailable for
/// `Err(why)`. A zero from the SDK is unavailable ([`ZEROS`]), never 0.
/// `cpu_name` is the CPU device's name (shared with the other providers).
pub fn readings(params: Result<&CpuParameters, &str>, cpu_name: &str, at: Instant) -> Vec<Reading> {
    let cpu = Device::cpu(cpu_name);
    let p = params.ok().copied().unwrap_or_default();
    let why = params.err().unwrap_or(ZEROS);
    let rows: [(&str, Group, &str, Unit, f64); 8] = [
        (super::cpu::PACKAGE_TEMPERATURE, Group::Temperatures, "CPU Package", Unit::Celsius, p.temperature_c),
        ("cpu.fabric.frequency_hz", Group::Clocks, "Fabric Clock", Unit::Hz, p.fclk_mhz * 1e6),
        (super::energy::PACKAGE, Group::Powers, "CPU Package", Unit::Watt, p.package_power_w),
        ("cpu.package.cores_power_w", Group::Powers, "Cores", Unit::Watt, p.cores_power_w),
        ("cpu.soc.power_w", Group::Powers, "SoC", Unit::Watt, p.soc_power_w),
        ("cpu.power.ppt_limit_w", Group::Powers, "PPT Limit", Unit::Watt, p.ppt_limit_w),
        ("cpu.voltage.core_v", Group::Voltages, "Core", Unit::Volt, p.core_voltage_v),
        ("cpu.voltage.soc_v", Group::Voltages, "SoC", Unit::Volt, p.soc_voltage_v),
    ];
    let mut out: Vec<Reading> = rows
        .into_iter()
        .map(|(id, group, name, unit, v)| Reading::measure(id, cpu.clone(), group, name, unit, SOURCE, at).with((v > 0.0).then_some(v), why))
        .collect();
    // This PC › Powers › SoC (Energy Meter lists the row; a value fills it).
    if p.soc_power_w > 0.0 {
        out.push(Reading::measure("pc.power.soc_w", Device::this_pc(), Group::Powers, "SoC", Unit::Watt, SOURCE, at).with(Some(p.soc_power_w), ""));
    }
    out
}

/// The SDK once loaded: one call per read. Dropping it uninitialises the
/// SDK and unloads its DLL.
pub trait Sdk {
    fn cpu_parameters(&mut self) -> Result<CpuParameters, String>;
}

/// The SDK, started, as every user shares it.
type Started = Arc<Mutex<Box<dyn Sdk + Send>>>;

/// The SDK's one session in this process. `GetPlatform` returns the same
/// `IPlatform` to every caller, so the SDK cannot be started per provider:
/// a new run of the sensor service starts while the old worker may still
/// read, and the old provider's `UnInit` + `FreeLibrary` would pull the SDK
/// from under the new one. Every provider holds a [`Lease`] instead: the
/// first one starts the SDK, the last one dropped closes it (so no SDK DLL
/// stays loaded once nobody reads it).
pub struct Session {
    users: Mutex<Users>,
}

struct Users {
    count: usize,
    sdk: Option<Started>,
}

impl Session {
    pub const fn new() -> Self {
        Session { users: Mutex::new(Users { count: 0, sdk: None }) }
    }

    fn lock(&self) -> MutexGuard<'_, Users> {
        self.users.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A lease on the session; `open` starts the SDK when nobody holds one
    /// (its failure is returned, with nothing held).
    pub fn acquire(&'static self, open: impl FnOnce() -> Result<Box<dyn Sdk + Send>, String>) -> Result<Lease, String> {
        let mut users = self.lock();
        let sdk = match &users.sdk {
            Some(sdk) => sdk.clone(),
            None => {
                let sdk: Started = Arc::new(Mutex::new(open()?));
                users.sdk = Some(sdk.clone());
                sdk
            }
        };
        users.count += 1;
        Ok(Lease { session: self, sdk: Some(sdk) })
    }
}

/// One provider's use of the [`Session`]; reads go one at a time.
pub struct Lease {
    session: &'static Session,
    sdk: Option<Started>,
}

impl Sdk for Lease {
    fn cpu_parameters(&mut self) -> Result<CpuParameters, String> {
        let sdk = self.sdk.as_ref().expect("held until dropped");
        sdk.lock().unwrap_or_else(|e| e.into_inner()).cpu_parameters()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut users = self.session.lock();
        drop(self.sdk.take());
        users.count -= 1;
        if users.count == 0 {
            // The last user: the SDK closes here, under the lock, so a new
            // lease never meets a half-closed SDK.
            drop(users.sdk.take());
        }
    }
}

/// `AOD_DEVICE_TYPE::dtCPU`.
const DT_CPU: i32 = 0;
/// `AOD_STATUS_CODE::bSuccess`.
const B_SUCCESS: i32 = 0;
/// The two `IDeviceManager::GetDevice` overloads' vtable slots, in either order.
const MANAGER_GET_DEVICE: [usize; 2] = [2, 3];
/// The most cores a plausible `GetCoreCount` answers.
const MAX_CORES: u32 = 256;

/// The SDK's device calls once it started (a seam: `load` calls the C++
/// vtable slots, tests fake them).
pub trait Devices {
    type Device: Copy;
    /// `IPlatform::GetIDeviceManager` gave a manager (not null).
    fn manager(&mut self) -> bool;
    /// `IDeviceManager::GetDevice(dtCPU, 0)` through vtable `slot`; `None` when null.
    fn device(&mut self, slot: usize) -> Option<Self::Device>;
    /// `IDevice::GetType`.
    fn device_type(&mut self, device: Self::Device) -> i32;
    /// `ICPUEx::GetCoreCount`: its status and the count.
    fn core_count(&mut self, device: Self::Device) -> (i32, u32);
    /// `IPlatform::UnInit`.
    fn uninit(&mut self);
    /// `FreeLibrary` of `Platform.dll`.
    fn unload(&mut self);
}

/// The SDK's CPU device: the first `GetDevice` slot giving a device that
/// says it is a CPU, with a plausible core count. Without one the SDK is
/// closed (`UnInit`, then `FreeLibrary`, once each): [`Failure::NoCpu`].
pub fn find_cpu<D: Devices>(sdk: &mut D) -> Result<D::Device, Failure> {
    let mut cpu = None;
    if sdk.manager() {
        for slot in MANAGER_GET_DEVICE {
            if let Some(device) = sdk.device(slot) {
                if sdk.device_type(device) == DT_CPU {
                    cpu = Some(device);
                    break;
                }
            }
        }
    }
    if let Some(device) = cpu {
        let (status, cores) = sdk.core_count(device);
        if status == B_SUCCESS && (1..=MAX_CORES).contains(&cores) {
            return Ok(device);
        }
    }
    sdk.uninit();
    sdk.unload();
    Err(Failure::NoCpu)
}

type Loader = fn(&std::path::Path) -> Result<Box<dyn Sdk>, String>;

/// The provider. Built on its worker thread; the SDK (if any) is loaded in
/// `availability` and dropped with the provider.
pub struct RyzenMaster {
    probe: Probe,
    name: String,
    loader: Loader,
    sdk: Option<Box<dyn Sdk>>,
    /// The last SDK answer and when it came ([`MIN_CALL_INTERVAL`]).
    last: Option<(Instant, Result<CpuParameters, String>)>,
}

impl RyzenMaster {
    pub fn new() -> Self {
        let name = super::cpu::cpu_name();
        RyzenMaster { probe: probe(&name), name, loader: imp::load, sdk: None, last: None }
    }
}

impl Provider for RyzenMaster {
    fn name(&self) -> &'static str {
        SOURCE
    }

    fn availability(&mut self) -> Result<(), String> {
        let folder = diagnose(&self.probe)?;
        self.sdk = Some((self.loader)(&folder)?);
        Ok(())
    }

    /// Only a PC with an AMD processor lists AMD's SDK.
    fn for_this_pc(&mut self) -> bool {
        self.probe.amd
    }

    fn unavailable_readings(&mut self, why: &str, at: Instant) -> Vec<Reading> {
        if self.probe.amd {
            readings(Err(why), &self.name, at)
        } else {
            Vec::new()
        }
    }

    fn read(&mut self, at: Instant) -> Vec<Reading> {
        let Some(sdk) = self.sdk.as_mut() else {
            return readings(Err(SDK_DID_NOT_START), &self.name, at);
        };
        let fresh = self.last.as_ref().is_some_and(|(when, _)| at.saturating_duration_since(*when) < MIN_CALL_INTERVAL);
        if !fresh {
            self.last = Some((at, sdk.cpu_parameters()));
        }
        match &self.last {
            Some((_, Ok(p))) => readings(Ok(p), &self.name, at),
            Some((_, Err(why))) => readings(Err(why), &self.name, at),
            None => unreachable!("just read"),
        }
    }
}

/// Whether the BIOS names a virtual machine ("VMware, Inc.", "QEMU",
/// "VirtualBox", Hyper-V's "Virtual Machine").
pub fn looks_virtual(bios: &str) -> bool {
    let b = bios.to_ascii_lowercase();
    ["vmware", "virtualbox", "qemu", "kvm", "virtual machine", "xen", "parallels"].iter().any(|v| b.contains(v))
}

/// Where `Platform.dll` is in the SDK's folder.
fn platform_dll(folder: &std::path::Path) -> PathBuf {
    folder.join("bin").join("Platform.dll")
}

/// What this PC says about the SDK.
fn probe(cpu_name: &str) -> Probe {
    imp::probe(cpu_name.to_ascii_uppercase().contains("AMD"))
}

mod windows;
use windows as imp;

#[cfg(test)]
mod tests;
