//! The rows, groups and counts the page works out once per change of data or
//! filter ([`Derived`]).

use super::*;

impl Item {
    pub(super) fn height(&self) -> f32 {
        match self {
            Item::Kind { .. } => 32.0,
            Item::Device(r) if r.sub.is_some() => 40.0,
            Item::Device(_) => 30.0,
        }
    }
}

/// A kernel module matches the lowercase text filter `q` (empty: all).
pub(super) fn kernel_text_matches(d: &KernelDriver, q: &str) -> bool {
    q.is_empty() || [&d.display, &d.service, &d.vendor].iter().any(|s| s.to_lowercase().contains(q))
}

/// Kernel memory as a tile shows it.
pub(super) fn kernel_memory_text(memory: Option<u64>) -> String {
    memory.map(fmt_size).unwrap_or_else(|| tr("drivers.kernel.unknownAmount").into())
}

/// Said under the tiles when kernel memory could not be worked out.
pub(super) const KERNEL_MEMORY_NOTE: &str = "drivers.kernel.memoryNote";

impl Derived {
    pub(super) fn build(devices: &Arc<[DeviceDriver]>, kernel: &Arc<[KernelDriver]>, updates: &Option<Arc<[DriverUpdate]>>, signatures: &Arc<SignatureBook>, inputs: Inputs) -> Derived {
        let scoped = |hardware: bool| -> Vec<usize> {
            devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.third_party() == hardware && (inputs.show_disconnected || d.present))
                .map(|(i, _)| i)
                .collect()
        };
        let hardware_count = fold(devices, scoped(true)).len();
        let builtin_count = fold(devices, scoped(false)).len();
        let problem_rows: Vec<usize> = devices.iter().enumerate().filter(|(_, d)| problems::is_problem(d)).map(|(i, _)| i).collect();
        let problem_count = fold(devices, problem_rows.clone()).len();
        let q = inputs.search.trim().to_lowercase();

        let mut items = Vec::new();
        let mut matching = 0;
        if matches!(inputs.scope, Scope::Hardware | Scope::Builtin | Scope::Problems) {
            let in_scope = if inputs.scope == Scope::Problems { problem_rows } else { scoped(inputs.scope == Scope::Hardware) };
            let matches: Vec<usize> = in_scope
                .into_iter()
                .filter(|&i| {
                    let d = &devices[i];
                    q.is_empty() || [&d.name, &d.provider, &d.manufacturer, &d.class].iter().any(|s| s.to_lowercase().contains(&q))
                })
                .collect();
            matching = matches.len();
            // The first offer for a device wins.
            let mut offered: HashMap<&str, usize> = HashMap::new();
            for (i, u) in updates.iter().flat_map(|u| u.iter()).enumerate() {
                if let Some(id) = u.device.as_deref() {
                    offered.entry(id).or_insert(i);
                }
            }
            // Group by kind, keep a stable order inside each group.
            let mut groups: Vec<(&'static str, Vec<usize>)> = Vec::new();
            for i in matches {
                let k = kind_of(&devices[i].class);
                match groups.iter_mut().find(|g| g.0 == k) {
                    Some(g) => g.1.push(i),
                    None => groups.push((k, vec![i])),
                }
            }
            groups.sort_by_key(|g| kind_rank(g.0));
            for (kind, mut idx) in groups {
                idx.sort_by_cached_key(|&i| devices[i].name.to_lowercase());
                let rows = fold(devices, idx);
                items.push(Item::Kind { name: kind, count: rows.len() });
                for (dev, count) in rows {
                    let d = &devices[dev];
                    let update = offered.get(d.instance_id.as_str()).copied();
                    let older = update.and_then(|i| updates.as_ref().map(|u| &u[i])).is_some_and(|u| !u.worth_installing());
                    let check = check_the_maker(d, inputs.today, inputs.old_years);
                    let sub = if inputs.scope == Scope::Problems {
                        Some(Sub::Problem)
                    } else if older {
                        Some(Sub::OlderOffer)
                    } else if check.is_some() {
                        Some(Sub::CheckMaker)
                    } else if count > 1 {
                        Some(Sub::Folded)
                    } else if !d.present {
                        Some(Sub::NotConnected)
                    } else if d.problem != 0 {
                        Some(Sub::Problem)
                    } else {
                        None
                    };
                    items.push(Item::Device(DeviceRow { dev, count, update, check, sub }));
                }
            }
        }
        let mut tops = Vec::with_capacity(items.len());
        let mut y = 0.0;
        for it in &items {
            tops.push(y);
            y += it.height();
        }

        let kernel_rows = if inputs.scope == Scope::Kernel {
            kernel
                .iter()
                .enumerate()
                .filter(|(_, d)| inputs.kernel_filter.matches(d, signatures.of(&d.path)))
                .filter(|(_, d)| kernel_text_matches(d, &q))
                .map(|(i, _)| i)
                .collect()
        } else {
            Vec::new()
        };
        let kernel_counts = KernelScope::SHOWN.iter().map(|&s| (s, s.count(kernel, signatures))).collect();
        Derived {
            devices: devices.clone(),
            kernel: kernel.clone(),
            updates: updates.clone(),
            signatures: signatures.clone(),
            hardware_count,
            builtin_count,
            problem_count,
            matching,
            items,
            tops,
            kernel_rows,
            kernel_counts,
            // The text filter decides the figures, never the scope.
            figures: KernelFigures::of(kernel.iter().filter(|d| kernel_text_matches(d, &q))),
            inputs,
        }
    }

    /// Still right for these lists and this filter.
    pub(super) fn is_for(&self, devices: &Arc<[DeviceDriver]>, kernel: &Arc<[KernelDriver]>, updates: &Option<Arc<[DriverUpdate]>>, signatures: &Arc<SignatureBook>, inputs: &Inputs) -> bool {
        let same_updates = match (&self.updates, updates) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        Arc::ptr_eq(&self.devices, devices) && Arc::ptr_eq(&self.kernel, kernel) && same_updates && Arc::ptr_eq(&self.signatures, signatures) && self.inputs == *inputs
    }

    pub(super) fn update_of(&self, row: &DeviceRow) -> Option<&DriverUpdate> {
        row.update.and_then(|i| self.updates.as_ref().map(|u| &u[i]))
    }
}
