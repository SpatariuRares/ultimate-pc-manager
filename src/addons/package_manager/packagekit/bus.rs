//! The seam between the PackageKit source and the PackageKit daemon: one
//! transaction at a time over the system D-Bus (PackageKit 1.2's
//! `org.freedesktop.PackageKit` and `.Transaction` interfaces). The app runs
//! the real bus ([`SystemBus`], through zbus's blocking API, off the UI
//! thread); its tests run a recorded one that turns each transaction into a
//! run of the recording runner, its reply the signals as lines.

use std::sync::atomic::AtomicBool;

use crate::platform::AddonContext;

/// The hints every transaction is given: PackageKit may ask polkit for the
/// user's permission (never a silent refusal), and its messages are in
/// English (the C locale).
pub const HINTS: [&str; 2] = ["interactive=true", "locale=C"];

/// The PackageKit filter bits the source uses (`PkFilterEnum`, each a bit
/// of the 64-bit filter).
pub mod filter {
    pub const NONE: u64 = 1 << 1;
    pub const INSTALLED: u64 = 1 << 2;
    pub const NOT_INSTALLED: u64 = 1 << 3;
    pub const NEWEST: u64 = 1 << 16;
    pub const ARCH: u64 = 1 << 18;
    pub const APPLICATION: u64 = 1 << 24;

    /// The filter's words, for the record of a call.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn words(bits: u64) -> String {
        let named = [(NONE, "none"), (INSTALLED, "installed"), (NOT_INSTALLED, "not-installed"), (NEWEST, "newest"), (ARCH, "arch"), (APPLICATION, "application")];
        named.iter().filter(|(bit, _)| bits & bit != 0).map(|(_, word)| *word).collect::<Vec<_>>().join(",")
    }
}

/// The transaction flags the source uses (`PkTransactionFlagEnum` bits).
pub mod flag {
    /// Only packages signed by a key the system already trusts.
    pub const ONLY_TRUSTED: u64 = 1 << 1;
    /// Works out what would happen, changes nothing.
    pub const SIMULATE: u64 = 1 << 2;

    /// The flags' words, for the record of a call.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn words(bits: u64) -> String {
        [(ONLY_TRUSTED, "only-trusted"), (SIMULATE, "simulate")].iter().filter(|(bit, _)| bits & bit != 0).map(|(_, word)| *word).collect::<Vec<_>>().join(",")
    }
}

/// One transaction's method and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    SearchNames { filter: u64, query: String },
    GetPackages { filter: u64 },
    GetUpdates { filter: u64 },
    Resolve { filter: u64, names: Vec<String> },
    InstallPackages { flags: u64, ids: Vec<String> },
    UpdatePackages { flags: u64, ids: Vec<String> },
    RemovePackages { flags: u64, ids: Vec<String>, allow_deps: bool, autoremove: bool },
}

// The words are what the tests' recorded bus records.
#[cfg_attr(not(test), allow(dead_code))]
impl Call {
    /// The D-Bus method's name.
    pub fn method(&self) -> &'static str {
        match self {
            Call::SearchNames { .. } => "SearchNames",
            Call::GetPackages { .. } => "GetPackages",
            Call::GetUpdates { .. } => "GetUpdates",
            Call::Resolve { .. } => "Resolve",
            Call::InstallPackages { .. } => "InstallPackages",
            Call::UpdatePackages { .. } => "UpdatePackages",
            Call::RemovePackages { .. } => "RemovePackages",
        }
    }

    /// The call in words: the method, the hints, its filter or flags, then
    /// "--" and the values (as the recorded bus records it).
    pub fn words(&self) -> Vec<String> {
        let mut words = vec![self.method().to_string(), format!("hints={}", HINTS.join(","))];
        let values: &[String] = match self {
            Call::SearchNames { filter: f, query } => {
                words.push(format!("filter={}", filter::words(*f)));
                std::slice::from_ref(query)
            }
            Call::GetPackages { filter: f } | Call::GetUpdates { filter: f } => {
                words.push(format!("filter={}", filter::words(*f)));
                &[]
            }
            Call::Resolve { filter: f, names } => {
                words.push(format!("filter={}", filter::words(*f)));
                names
            }
            Call::InstallPackages { flags, ids } | Call::UpdatePackages { flags, ids } => {
                words.push(format!("flags={}", flag::words(*flags)));
                ids
            }
            Call::RemovePackages { flags, ids, allow_deps, autoremove } => {
                words.push(format!("flags={}", flag::words(*flags)));
                words.push(format!("allow_deps={allow_deps}"));
                words.push(format!("autoremove={autoremove}"));
                ids
            }
        };
        words.push("--".into());
        words.extend(values.iter().cloned());
        words
    }
}

/// A signal of a transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // no PackageKit elsewhere
pub enum Event {
    /// A package (`PkInfoEnum`, the package id `name;version;arch;data`).
    Package { info: u32, id: String, summary: String },
    /// An error (`PkErrorEnum`) and PackageKit's words for it.
    Error { code: u32, details: String },
    /// A repository's signing key must be accepted first.
    RepoSignatureRequired { id: String, repo: String },
    /// A licence must be accepted first.
    EulaRequired { id: String },
}

/// How a transaction ended.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // no PackageKit elsewhere
pub enum Reply {
    /// It finished with this `PkExitEnum`.
    Finished(u32),
    /// PackageKit is not on this PC.
    Absent,
    /// The system refused the call (no permission); nothing was changed.
    Refused(String),
    /// The call failed; why.
    Failed(String),
    /// `stop` was set.
    Stopped,
}

/// The PackageKit daemon, as the source sees it.
pub trait Bus: Send + Sync {
    /// PackageKit's version; `Some(None)` when it is not on this PC, `None`
    /// when stopped.
    fn version(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Option<String>>;
    /// Runs `call` as one transaction, giving each signal to `on_event`.
    fn transaction(&self, ctx: &AddonContext, call: &Call, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> Reply;
}

/// The bus the source uses: the system's (Linux, the app), none (other
/// systems), or the recorded one (the app's tests).
#[cfg(test)]
pub fn system() -> &'static dyn Bus {
    &recorded::RecordedBus
}

/// The bus the source uses: the system's.
#[cfg(all(not(test), target_os = "linux"))]
pub fn system() -> &'static dyn Bus {
    &SystemBus
}

/// The bus the source uses: none, PackageKit being a Linux service.
#[cfg(all(not(test), not(target_os = "linux")))]
pub fn system() -> &'static dyn Bus {
    &NoBus
}

/// No PackageKit (systems other than Linux).
#[cfg(all(not(test), not(target_os = "linux")))]
struct NoBus;

#[cfg(all(not(test), not(target_os = "linux")))]
impl Bus for NoBus {
    fn version(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Option<String>> {
        Some(None)
    }
    fn transaction(&self, _ctx: &AddonContext, _call: &Call, _stop: &AtomicBool, _on_event: &mut dyn FnMut(Event)) -> Reply {
        Reply::Absent
    }
}

/// The system's D-Bus, through zbus's blocking API (the source's methods run
/// on background threads).
#[cfg(target_os = "linux")]
#[cfg_attr(test, allow(dead_code))]
pub struct SystemBus;

#[cfg(target_os = "linux")]
#[cfg_attr(test, allow(dead_code))]
mod system_bus {
    use std::sync::atomic::{AtomicBool, Ordering};

    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedObjectPath;

    use super::{Bus, Call, Event, Reply, SystemBus, HINTS};
    use crate::platform::AddonContext;

    const SERVICE: &str = "org.freedesktop.PackageKit";
    const PATH: &str = "/org/freedesktop/PackageKit";
    const INTERFACE: &str = "org.freedesktop.PackageKit";
    const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";

    /// PackageKit's proxy on the system bus.
    fn daemon(conn: &Connection) -> zbus::Result<Proxy<'static>> {
        Proxy::new(conn, SERVICE, PATH, INTERFACE)
    }

    /// What a D-Bus error means for the source.
    fn reply_of(error: zbus::Error) -> Reply {
        let name = match &error {
            zbus::Error::MethodError(name, _, _) => name.as_str().to_string(),
            zbus::Error::FDO(fdo) => match **fdo {
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_) => return Reply::Absent,
                zbus::fdo::Error::AccessDenied(_) | zbus::fdo::Error::AuthFailed(_) => return Reply::Refused(error.to_string()),
                _ => String::new(),
            },
            zbus::Error::Address(_) | zbus::Error::InputOutput(_) => return Reply::Absent,
            _ => String::new(),
        };
        if name.ends_with("ServiceUnknown") || name.ends_with("NameHasNoOwner") {
            Reply::Absent
        } else if name.contains("Refused") || name.contains("NotAuthorized") || name.contains("AccessDenied") || name.contains("PermissionDenied") {
            Reply::Refused(error.to_string())
        } else {
            Reply::Failed(error.to_string())
        }
    }

    impl Bus for SystemBus {
        fn version(&self, _ctx: &AddonContext, _stop: &AtomicBool) -> Option<Option<String>> {
            let read = || -> zbus::Result<String> {
                let conn = Connection::system()?;
                let pk = daemon(&conn)?;
                let part = |name: &str| pk.get_property::<u32>(name);
                Ok(format!("{}.{}.{}", part("VersionMajor")?, part("VersionMinor")?, part("VersionMicro")?))
            };
            Some(read().ok())
        }

        fn transaction(&self, _ctx: &AddonContext, call: &Call, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> Reply {
            run(call, stop, on_event).unwrap_or_else(reply_of)
        }
    }

    /// CreateTransaction, SetHints, then the call, reading its signals
    /// (subscribed first, so none is missed) until Finished.
    fn run(call: &Call, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> zbus::Result<Reply> {
        let conn = Connection::system()?;
        let path: OwnedObjectPath = daemon(&conn)?.call("CreateTransaction", &())?;
        let tx = Proxy::new(&conn, SERVICE, path.into_inner(), TRANSACTION)?;
        tx.call_method("SetHints", &(HINTS.to_vec(),))?;
        let signals = tx.receive_all_signals()?;
        match call {
            Call::SearchNames { filter, query } => tx.call_method("SearchNames", &(*filter, vec![query.as_str()]))?,
            Call::GetPackages { filter } => tx.call_method("GetPackages", &(*filter,))?,
            Call::GetUpdates { filter } => tx.call_method("GetUpdates", &(*filter,))?,
            Call::Resolve { filter, names } => tx.call_method("Resolve", &(*filter, names))?,
            Call::InstallPackages { flags, ids } => tx.call_method("InstallPackages", &(*flags, ids))?,
            Call::UpdatePackages { flags, ids } => tx.call_method("UpdatePackages", &(*flags, ids))?,
            Call::RemovePackages { flags, ids, allow_deps, autoremove } => tx.call_method("RemovePackages", &(*flags, ids, *allow_deps, *autoremove))?,
        };
        for message in signals {
            if stop.load(Ordering::Relaxed) {
                // Best effort: a transaction past its point of no return finishes.
                let _ = tx.call_method("Cancel", &());
                return Ok(Reply::Stopped);
            }
            let header = message.header();
            let Some(member) = header.member() else { continue };
            let body = message.body();
            match member.as_str() {
                "Package" => {
                    let (info, id, summary): (u32, String, String) = body.deserialize()?;
                    // PackageKit 1.2 may carry the update's severity in the high bits.
                    on_event(Event::Package { info: info & 0xFFFF, id, summary });
                }
                "ErrorCode" => {
                    let (code, details): (u32, String) = body.deserialize()?;
                    on_event(Event::Error { code, details });
                }
                "RepoSignatureRequired" => {
                    let (id, repo, _, _, _, _, _, _): (String, String, String, String, String, String, String, u32) = body.deserialize()?;
                    on_event(Event::RepoSignatureRequired { id, repo });
                }
                "EulaRequired" => {
                    let (_, id, _, _): (String, String, String, String) = body.deserialize()?;
                    on_event(Event::EulaRequired { id });
                }
                "Finished" => {
                    let (exit, _runtime): (u32, u32) = body.deserialize()?;
                    return Ok(Reply::Finished(exit));
                }
                "Destroy" => return Ok(Reply::Failed("PackageKit ended the transaction before it finished.".into())),
                _ => {}
            }
        }
        Ok(Reply::Failed("PackageKit stopped answering.".into()))
    }
}

/// The tests' bus: each transaction is a run of [`recorded::PROGRAM`] with
/// the call's words, through the recording runner, and its prepared output
/// gives the signals, one per line, fields split by tabs:
/// `Package <info> <id> <summary>`, `ErrorCode <code> <details>`,
/// `RepoSignatureRequired <id> <repo>`, `EulaRequired <id>`,
/// `Finished <exit>` (success when left out). A run that does not start is
/// a PC without PackageKit; a non-zero exit code is a refused call when the
/// output starts with "refused", else a failed one.
#[cfg(test)]
pub mod recorded {
    use std::sync::atomic::AtomicBool;

    use super::{Bus, Call, Event, Reply};
    use crate::addons::package_manager::readiness::{run_reading, Locale};
    use crate::platform::{AddonContext, Ran};

    /// The program name the recorded transactions run under.
    pub const PROGRAM: &str = "org.freedesktop.PackageKit";

    pub struct RecordedBus;

    impl Bus for RecordedBus {
        fn version(&self, ctx: &AddonContext, stop: &AtomicBool) -> Option<Option<String>> {
            match run_reading(ctx, PROGRAM, &["Version"], stop, Locale::Fixed) {
                (Ran::Stopped, _) => None,
                (Ran::Exited(0), text) => Some(Some(text.trim().to_string()).filter(|v| !v.is_empty())),
                _ => Some(None),
            }
        }

        fn transaction(&self, ctx: &AddonContext, call: &Call, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> Reply {
            let words = call.words();
            let args: Vec<&str> = words.iter().map(String::as_str).collect();
            match run_reading(ctx, PROGRAM, &args, stop, Locale::Fixed) {
                (Ran::Stopped, _) => Reply::Stopped,
                (Ran::NotStarted(_), _) => Reply::Absent,
                (Ran::Exited(0), text) => {
                    for line in text.lines() {
                        let f: Vec<&str> = line.split('\t').collect();
                        let field = |i: usize| f.get(i).copied().unwrap_or_default().to_string();
                        match f[0] {
                            "Package" => on_event(Event::Package { info: field(1).parse().unwrap_or(0), id: field(2), summary: field(3) }),
                            "ErrorCode" => on_event(Event::Error { code: field(1).parse().unwrap_or(0), details: field(2) }),
                            "RepoSignatureRequired" => on_event(Event::RepoSignatureRequired { id: field(1), repo: field(2) }),
                            "EulaRequired" => on_event(Event::EulaRequired { id: field(1) }),
                            "Finished" => return Reply::Finished(field(1).parse().unwrap_or(0)),
                            _ => {}
                        }
                    }
                    Reply::Finished(super::super::exit::SUCCESS)
                }
                (Ran::Exited(_), text) if text.starts_with("refused") => Reply::Refused(text.trim().to_string()),
                (Ran::Exited(_), text) => Reply::Failed(text.trim().to_string()),
            }
        }
    }
}
