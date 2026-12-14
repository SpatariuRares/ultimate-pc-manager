//! A device's figures: [`Stats`], filled by [`Frame::stats`] from the
//! sample and the machine's facts.

use super::*;

/// A "Pressure:" line, only where the kernel reports it (Linux pressure
/// stall information: the share of the last 10 seconds some task waited).
fn pressure_row(st: &mut Stats, pressure: Option<f32>) {
    if let Some(p) = pressure {
        st.row(tr("performance.stats.pressure"), pct1(p));
    }
}

/// A memory pressure level as the page names it.
fn pressure_level(level: perfdata::PressureLevel) -> &'static str {
    match level {
        perfdata::PressureLevel::Normal => tr("performance.pressure.normal"),
        perfdata::PressureLevel::Warning => tr("performance.pressure.warning"),
        perfdata::PressureLevel::Critical => tr("performance.pressure.critical"),
    }
}

/// A device's figures: the main ones (`top`), then the others (`table`,
/// labels ending in a colon), each also put in the group of the details
/// column it belongs to (see [`Stats::section`]).
#[derive(Default)]
pub(crate) struct Stats {
    pub(crate) top: Vec<(String, String)>,
    pub(crate) table: Vec<(String, String)>,
    /// The details column: groups in the order drawn, each with its figures
    /// (labels without the colon). Empty groups are not drawn.
    pub(crate) groups: Vec<(&'static str, Vec<(String, String)>)>,
    /// The group the next figures go to ("Now" until [`Stats::section`]).
    pub(super) section: &'static str,
    /// Why the machine's fixed facts are not known; set, the facts are left
    /// out ([`Stats::fact_top`], [`Stats::fact_row`]) and said once.
    pub(super) facts_unavailable: Option<String>,
}

impl Stats {
    /// Sets the groups of the details column in the order drawn.
    fn sections(&mut self, names: &[&'static str]) {
        self.groups = names.iter().map(|n| (*n, Vec::new())).collect();
    }
    /// The next figures go to the group `name`.
    fn section(&mut self, name: &'static str) {
        self.section = name;
    }
    fn group(&mut self, k: &str, v: &str) {
        let name = if self.section.is_empty() { tr("performance.groups.now") } else { self.section };
        let entry = (k.trim_end_matches(':').to_string(), v.to_string());
        match self.groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, rows)) => rows.push(entry),
            None => self.groups.push((name, vec![entry])),
        }
    }
    fn top(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        self.group(k, &v);
        self.top.push((k.into(), v));
    }
    fn row(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        self.group(k, &v);
        self.table.push((k.into(), v));
    }
    /// A figure from the machine's fixed facts: blank facts would read as a
    /// machine with nothing in it, so none is shown when they are unknown.
    fn fact_top(&mut self, k: &str, v: impl Into<String>) {
        if self.facts_unavailable.is_none() {
            self.top(k, v);
        }
    }
    /// A line of the table from the machine's fixed facts (see [`Stats::fact_top`]).
    fn fact_row(&mut self, k: &str, v: impl Into<String>) {
        if self.facts_unavailable.is_none() {
            self.row(k, v);
        }
    }
}

impl<'a> Frame<'a> {
    pub(crate) fn stats(&self, item: PerfItem) -> Stats {
        let s = &self.snap;
        let info = self.machine();
        let pf = &s.perf;
        let mut st = Stats { facts_unavailable: self.availability.unavailable_text(SystemFacility::MachineInformation), ..Default::default() };
        let dash = "\u{2014}";
        match item {
            PerfItem::Cpu => {
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.chip"), tr("performance.groups.power"), tr("performance.groups.system")]);
                let c = &info.cpu;
                // The shared rule; blank when either input is unknown.
                let speed = crate::metrics::cpu_speed_mhz(self.base_mhz(), Some(pf.cpu_perf_pct as f64));
                // Without the clocks (macOS needs root for them) the speed
                // figures are left out, not shown as a dash.
                let clocks = self.availability.is_available(SystemFacility::CpuClocks);
                st.top(tr("performance.stats.utilization"), pct1(s.cpu_total));
                if clocks {
                    st.top(tr("performance.stats.speed"), speed.map_or_else(|| dash.into(), |mhz| crate::metrics::fmt_ghz(mhz as f32)));
                }
                st.top(tr("performance.stats.processes"), s.procs.len().to_string());
                st.top(tr("performance.stats.threads"), pf.threads.to_string());
                st.top(tr("performance.stats.upTime"), fmt_uptime(s.uptime));
                let yes_no = |b: bool| if b { tr("performance.values.yes") } else { tr("performance.values.no") };
                // Without the firmware details (a Mac) their rows are left out, not dashed.
                let firmware = self.availability.is_available(SystemFacility::FirmwareDetails);
                if firmware {
                    st.section(tr("performance.groups.system"));
                    st.fact_row(tr("performance.stats.fastStartup"), c.fast_startup.map(yes_no).unwrap_or(dash));
                }
                st.section(tr("performance.groups.chip"));
                if clocks {
                    st.fact_row(if c.base_is_top { tr("performance.stats.maxSpeed") } else { tr("performance.stats.baseSpeed") }, if c.base_mhz > 0 { crate::metrics::fmt_ghz(c.base_mhz as f32) } else { dash.into() });
                }
                st.fact_row(tr("performance.stats.sockets"), c.sockets.max(1).to_string());
                st.fact_row(tr("performance.stats.physicalCores"), c.cores.to_string());
                if c.efficiency_cores > 0 {
                    st.fact_row(tr("performance.stats.performanceCores"), c.performance_cores.to_string());
                    st.fact_row(tr("performance.stats.efficiencyCores"), c.efficiency_cores.to_string());
                }
                st.row(tr("performance.stats.logicalProcessors"), s.cpu_per_core.len().to_string());
                st.fact_row(tr("performance.stats.virtualization"), c.virtualization.map(|v| if v { tr("performance.values.enabled") } else { tr("performance.values.disabled") }).unwrap_or(dash));
                st.section(tr("performance.groups.system"));
                st.fact_row(tr("performance.stats.virtualMachine"), yes_no(c.vm));
                st.section(tr("performance.groups.chip"));
                st.fact_row(tr("performance.stats.l1"), fmt_size(c.l1));
                st.fact_row(tr("performance.stats.l2"), fmt_size(c.l2));
                st.fact_row(tr("performance.stats.l3"), fmt_size(c.l3));
                if clocks {
                    st.section(tr("performance.groups.power"));
                    st.row(tr("performance.stats.frequencyDriver"), crate::sensors::power_plan::FREQUENCY_DRIVER);
                    st.fact_row(tr("performance.stats.frequencyGovernor"), if c.plan.is_empty() { dash.to_string() } else { c.plan.clone() });
                    st.fact_row(tr("performance.stats.powerPreference"), if c.overlay.is_empty() { dash.to_string() } else { c.overlay.clone() });
                }
                st.section(tr("performance.groups.system"));
                if self.availability.is_available(SystemFacility::ProcessHandleCounts) {
                    st.row(tr(words::HANDLES), pf.handles.to_string());
                }
                pressure_row(&mut st, pf.cpu_pressure);
            }
            PerfItem::Memory => {
                let m = &info.mem;
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.swap"), tr("performance.groups.modules")]);
                st.top(tr("performance.stats.inUse"), fmt_size(s.mem_used));
                st.top(tr("performance.stats.available"), fmt_size(s.mem_avail));
                if self.availability.is_available(SystemFacility::CommitCharge) {
                    st.top(tr("performance.stats.committed"), fmt_size(pf.commit));
                }
                st.top(tr("performance.stats.cached"), fmt_size(pf.cached));
                st.section(tr("performance.groups.swap"));
                st.top(tr("performance.stats.swapUsed"), fmt_size(s.swap_used));
                st.top(tr("performance.stats.swapAvailable"), fmt_size(s.swap_total.saturating_sub(s.swap_used)));
                st.section(tr("performance.groups.modules"));
                if self.availability.is_available(SystemFacility::FirmwareDetails) {
                    st.fact_top(tr("performance.stats.speed"), m.speed_mts.map(|v| format!("{v} MT/s")).unwrap_or_else(|| dash.into()));
                    st.fact_top(tr("performance.stats.slotsUsed"), if m.slots > 0 { tf("performance.values.slotsOf", &[("used", &m.used_slots), ("total", &m.slots)]) } else { dash.into() });
                    st.fact_top(tr("performance.stats.formFactor"), m.form.unwrap_or(dash));
                    st.fact_top(tr("performance.stats.type"), m.kind.unwrap_or(dash));
                } else if let Some(kind) = m.kind {
                    // A Mac's hardware profile names the memory type only.
                    st.fact_top(tr("performance.stats.type"), kind);
                }
                st.section(tr("performance.groups.now"));
                st.top(tr("performance.stats.compressed"), fmt_size(s.compressed));
                st.section(tr("performance.groups.swap"));
                st.top(tr("performance.stats.pageIns"), pf.page_ins.to_string());
                st.top(tr("performance.stats.hardFaults"), tf("performance.values.pagesPerSecond", &[("count", &format!("{:.0}", pf.hard_faults))]));
                st.section(tr("performance.groups.now"));
                pressure_row(&mut st, pf.memory_pressure);
                if let Some(level) = pf.memory_pressure_level {
                    st.row(tr("performance.stats.pressure"), pressure_level(level));
                }
                if let Some(wired) = pf.wired {
                    st.row(tr("performance.stats.wired"), fmt_size(wired));
                }
            }
            PerfItem::Disk(n) => {
                let live = pf.disks.iter().find(|d| d.number == n).cloned().unwrap_or_default();
                let fixed = info.disks.iter().find(|d| d.number == n);
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.sinceStart"), tr("performance.groups.drive")]);
                st.top(tr("performance.stats.readSpeed"), fmt_bytes_rate(live.read_bps));
                st.top(tr("performance.stats.writeSpeed"), fmt_bytes_rate(live.write_bps));
                st.section(tr("performance.groups.sinceStart"));
                st.top(tr("performance.stats.totalRead"), fmt_size(live.total_read));
                st.top(tr("performance.stats.totalWritten"), fmt_size(live.total_written));
                st.section(tr("performance.groups.now"));
                st.top(tr("performance.stats.activeTime"), pct1(live.active));
                st.top(tr("performance.stats.responseTime"), tf("performance.values.milliseconds", &[("value", &Format::active().number(live.resp_ms as f64, 2))]));
                st.section(tr("performance.groups.drive"));
                st.fact_top(tr("performance.stats.capacity"), fixed.map(|d| fmt_size(d.capacity)).unwrap_or_else(|| dash.into()));
                st.fact_top(tr("performance.stats.formatted"), fixed.filter(|d| d.formatted > 0).map(|d| fmt_size(d.formatted)).unwrap_or_else(|| tr("performance.values.unavailable").into()));
                st.fact_top(tr("performance.stats.systemDisk"), if fixed.map(|d| d.system).unwrap_or(false) { tr("performance.values.yes") } else { tr("performance.values.no") });
                st.fact_top(tr("performance.stats.type"), fixed.map(|d| d.bus).unwrap_or(dash));
                st.section(tr("performance.groups.now"));
                pressure_row(&mut st, pf.io_pressure);
            }
            PerfItem::Network => {
                let crate::metrics::Adapters { rx_bps: rx, tx_bps: tx, .. } = crate::metrics::combine_adapters(&s.net);
                let multiple = self.net_interfaces() > 1;
                st.sections(&[tr("performance.groups.now"), tr("performance.groups.sinceStart"), tr("performance.groups.interfaces")]);
                st.top(tr("performance.stats.receive"), self.rate(rx));
                st.top(tr("performance.stats.send"), self.rate(tx));
                st.section(tr("performance.groups.sinceStart"));
                st.top(tr("performance.stats.totalReceived"), fmt_size(s.net.iter().map(|n| n.total_rx).sum()));
                st.top(tr("performance.stats.totalSent"), fmt_size(s.net.iter().map(|n| n.total_tx).sum()));
                st.section(tr("performance.groups.interfaces"));
                st.top(tr("performance.stats.interfaceName"), tr("performance.values.allInterfaces"));
                st.top(tr("performance.stats.connectionType"), tr("performance.values.combined"));
                st.top(tr("performance.stats.hardwareAddress"), tr("performance.values.notAvailable"));
                st.top(tr("performance.stats.ipv4"), if multiple { tr("performance.values.multiple").to_string() } else { local_ip() });
                st.top(tr("performance.stats.ipv6"), if multiple { tr("performance.values.multiple") } else { dash });
                st.section(tr("performance.groups.now"));
                st.row(tr("performance.stats.receiveBits"), fmt_bit_rate(rx));
                st.row(tr("performance.stats.sendBits"), fmt_bit_rate(tx));
            }
            PerfItem::Gpu(l) => {
                let live = pf.gpus.iter().find(|g| g.luid == l).cloned().unwrap_or_default();
                let fixed = info.gpus.iter().find(|g| g.luid == l);
                let engine = |prefix: &str| {
                    live.engines
                        .iter()
                        .filter(|(n, _)| n.to_lowercase().starts_with(prefix))
                        .map(|(_, v)| *v)
                        .reduce(f32::max)
                        .map(pct1)
                        .unwrap_or_else(|| dash.into())
                };
                st.top(tr("performance.stats.utilization"), pct1(live.util));
                st.top(tr("performance.stats.clockSpeed"), dash);
                st.top(tr("performance.stats.powerDraw"), dash);
                st.top(
                    tr("performance.graphs.dedicated"),
                    format!("{} / {}", fmt_size(live.dedicated), fixed.map(|g| fmt_size(g.dedicated)).unwrap_or_else(|| dash.into())),
                );
                st.row(tr("performance.stats.sharedMemory"), fmt_size(live.shared));
                st.row(tr("performance.stats.videoEncode"), engine("video encode"));
                st.row(tr("performance.stats.videoDecode"), engine("video decode"));
                st.row(tr("performance.stats.temperature"), dash);
                st.section(tr("performance.groups.card"));
                st.row(tr("performance.stats.graphicsApi"), "Direct3D 12");
                st.row(tr("performance.stats.pciExpress"), tr("performance.values.unavailable"));
                st.fact_row(tr("performance.stats.driverVersion"), fixed.map(|g| g.driver.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| dash.into()));
                st.fact_row(tr("performance.stats.physicalLocation"), fixed.map(|g| g.location.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| dash.into()));
            }
            PerfItem::Power => {
                let h = self.hist("power");
                let avg = if h.is_empty() { 0.0 } else { h.iter().sum::<f32>() / h.len() as f32 };
                let peak = h.iter().copied().fold(0.0f32, f32::max);
                st.top(tr("performance.stats.powerDraw"), watts(pf.cpu_power_w.unwrap_or(0.0)));
                st.top(tr("performance.stats.average"), watts(avg));
                st.top(tr("performance.stats.peak"), watts(peak));
                st.top(tr("performance.stats.source"), tr("performance.values.energyMeter"));
            }
        }
        if let Some(why) = st.facts_unavailable.take() {
            st.section(tr("performance.groups.system"));
            st.row(tr("performance.stats.machineFacts"), why);
        }
        st
    }
}
