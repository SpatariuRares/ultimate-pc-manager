//! Process actions on macOS: End task and End process tree (SIGTERM, or
//! SIGKILL when forced), Suspend and Resume (SIGSTOP and SIGCONT) and Set
//! priority (nice values through `setpriority`).
//!
//! The app signals and renices its own processes itself. Another user's or
//! a system process, raising a priority, or anything the system refuses
//! with a permission error goes through the administrator prompt: `kill` or
//! `renice` run by the shared
//! [`ProcessRunner::run_elevated_and_wait`](crate::platform::ProcessRunner::run_elevated_and_wait).
//! The facts and the direct calls sit behind [`Kernel`], so the tests see
//! every elevated command line and signal no real process.

use super::{Affinity, dump_failed, PRIORITIES, uac_failed};
use crate::i18n::{t as tr, tf};
use crate::availability::{unavailable_error, SystemFacility};
use crate::platform::ProcessRunner;

/// The system facilities the process actions implement on macOS: signals and
/// nice values. Affinity, efficiency mode, UAC virtualisation and memory dumps
/// are Windows facilities.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProcessControl];

/// The nice value each entry of [`PRIORITIES`] sets, in the same order.
const NICE_OF: [i32; 6] = [-20, -10, -5, 0, 5, 19];

/// What the actions read from and do to the system directly. Errors are
/// `errno` values.
trait Kernel {
    /// The effective user id of the app.
    fn own_uid(&self) -> u32;
    /// The user who owns `pid`, when it can be read.
    fn owner(&self, pid: u32) -> Option<u32>;
    /// The nice value of `pid`, when it can be read.
    fn nice(&self, pid: u32) -> Option<i32>;
    /// Every process with its parent: (pid, parent).
    fn parents(&self) -> Vec<(u32, u32)>;
    /// Sends signal `sig` to `pid`.
    fn signal(&self, pid: u32, sig: i32) -> Result<(), i32>;
    /// Sets the nice value of `pid`.
    fn set_nice(&self, pid: u32, nice: i32) -> Result<(), i32>;
}

/// The kernel and the runner the actions use.
struct Host<'a> {
    kernel: &'a dyn Kernel,
    runner: &'a dyn ProcessRunner,
}

/// The running Mac, through libproc and the BSD calls.
struct SystemKernel;

/// The `errno` of the last failed call.
fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// The short BSD facts of `pid` (parent and owner); `None` when refused.
fn short_info(pid: u32) -> Option<libc::proc_bsdshortinfo> {
    let mut out = std::mem::MaybeUninit::<libc::proc_bsdshortinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as i32;
    // SAFETY: the buffer is a zeroed struct of `size` bytes; the kernel
    // writes at most that many.
    let got = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDT_SHORTBSDINFO, 0, out.as_mut_ptr().cast(), size) };
    // SAFETY: zeroed or filled, the struct is plain data.
    (got == size).then(|| unsafe { out.assume_init() })
}

impl Kernel for SystemKernel {
    fn own_uid(&self) -> u32 {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() }
    }
    fn owner(&self, pid: u32) -> Option<u32> {
        short_info(pid).map(|i| i.pbsi_uid)
    }
    fn nice(&self, pid: u32) -> Option<i32> {
        // getpriority may answer -1 as a value: a cleared errno tells a failure.
        // SAFETY: `__error` is this thread's errno; getpriority passes no memory.
        let nice = unsafe {
            *libc::__error() = 0;
            libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t)
        };
        (nice != -1 || errno() == 0).then_some(nice)
    }
    fn parents(&self) -> Vec<(u32, u32)> {
        // SAFETY: a null buffer asks for the count only.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Vec::new();
        }
        let mut buf = vec![0i32; count as usize + 64];
        // SAFETY: the buffer holds `buf.len()` pids and its size in bytes is given.
        let got = unsafe { libc::proc_listallpids(buf.as_mut_ptr().cast(), (buf.len() * 4) as i32) };
        buf.truncate(got.max(0) as usize);
        buf.into_iter().filter(|&p| p > 0).filter_map(|p| Some((p as u32, short_info(p as u32)?.pbsi_ppid))).collect()
    }
    fn signal(&self, pid: u32, sig: i32) -> Result<(), i32> {
        // Only a positive pid names one process (0 and -1 name groups).
        let target = i32::try_from(pid).ok().filter(|p| *p > 0).ok_or(libc::ESRCH)?;
        // SAFETY: no memory is passed.
        if unsafe { libc::kill(target, sig) } == 0 { Ok(()) } else { Err(errno()) }
    }
    fn set_nice(&self, pid: u32, nice: i32) -> Result<(), i32> {
        // SAFETY: no memory is passed.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) } == 0 { Ok(()) } else { Err(errno()) }
    }
}

/// Runs `f` on the running Mac.
fn on_system<T>(f: impl FnOnce(&Host) -> T) -> T {
    f(&Host { kernel: &SystemKernel, runner: &crate::platform::SystemRunner })
}

/// Dumps cannot be written: an error.
pub fn write_dump_file(_: u32, _: &std::path::Path) -> Result<(), String> {
    Err(dump_failed().into())
}

/// UAC virtualization does not exist here: an error.
pub fn toggle_uac_virtualization(_: u32) -> Result<(), String> {
    Err(uac_failed().into())
}

/// End a process: politely (SIGTERM) or forced (SIGKILL); with `tree`, the
/// processes it started go first, the deepest ones before their parents.
/// Every process is tried; the first failure is the answer. A tree asks
/// for administrator permission at most once.
pub fn end_process(pid: u32, force: bool, tree: bool) -> Result<(), String> {
    on_system(|h| end(h, pid, force, tree))
}

/// No shell process is known.
pub fn shell_pid() -> Option<u32> {
    None
}

/// Sets the priority class named `class` (one of [`PRIORITIES`]) as a nice value.
pub fn set_priority(pid: u32, class: &str) -> Result<(), String> {
    on_system(|h| renice(h, pid, class))
}

/// The priority class closest to the nice value of `pid`.
pub fn get_priority(pid: u32) -> Option<&'static str> {
    on_system(|h| priority_of(h, pid))
}

/// Affinity is not a macOS facility.
pub fn get_affinity(_: u32) -> Option<Affinity> {
    None
}

/// Affinity is not a macOS facility: an error.
pub fn set_affinity(_: u32, _: u64) -> Result<(), String> {
    Err(unavailable_error(SystemFacility::ProcessAffinity))
}

/// Suspends a process (SIGSTOP).
pub fn suspend_process(pid: u32) -> Result<(), String> {
    on_system(|h| signal(h, pid, libc::SIGSTOP))
}

/// Resumes a suspended process (SIGCONT).
pub fn resume_process(pid: u32) -> Result<(), String> {
    on_system(|h| signal(h, pid, libc::SIGCONT))
}

/// Efficiency mode is a Windows facility: an error.
pub fn set_efficiency(_: u32) -> Result<(), String> {
    Err(unavailable_error(SystemFacility::ProcessEfficiency))
}

// ---- The rules ----

/// Whether `pid` is another user's and the app is not root. An unknown
/// owner counts as the app's own: the direct call then says.
fn is_foreign(h: &Host, pid: u32) -> bool {
    let own = h.kernel.own_uid();
    own != 0 && h.kernel.owner(pid).is_some_and(|owner| owner != own)
}

/// Whether a direct call failed for lack of permission.
fn refused(errno: i32) -> bool {
    errno == libc::EPERM || errno == libc::EACCES
}

/// The words of a direct call that failed for another reason.
fn direct_error(errno: i32) -> String {
    if errno == libc::ESRCH {
        tr("processes.errors.alreadyEnded").into()
    } else {
        std::io::Error::from_raw_os_error(errno).to_string()
    }
}

/// Runs `program` with `args` through the administrator prompt; a dismissed
/// prompt keeps the shared wording, a failed command says its error output.
fn elevated(h: &Host, program: &str, args: &[&str]) -> Result<(), String> {
    let exit = h.runner.run_elevated_and_wait(program, args)?;
    match (exit.code, exit.stderr.trim()) {
        (0, _) => Ok(()),
        (code, "") => Err(tf("processes.errors.toolFailed", &[("program", &program), ("code", &code)])),
        (_, stderr) => Err(stderr.to_string()),
    }
}

/// The name `kill -<NAME>` takes for each signal the actions send.
fn signal_name(sig: i32) -> &'static str {
    match sig {
        libc::SIGKILL => "KILL",
        libc::SIGSTOP => "STOP",
        libc::SIGCONT => "CONT",
        _ => "TERM",
    }
}

/// Sends `sig` to `pid`: the one place a signal reaches a process. The
/// app's own process is signalled directly; another user's, or one the
/// system refuses, through the administrator prompt.
fn signal(h: &Host, pid: u32, sig: i32) -> Result<(), String> {
    if !is_foreign(h, pid) {
        match h.kernel.signal(pid, sig) {
            Ok(()) => return Ok(()),
            Err(e) if !refused(e) => return Err(direct_error(e)),
            Err(_) => {}
        }
    }
    elevated(h, "kill", &[&format!("-{}", signal_name(sig)), &pid.to_string()])
}

/// The processes `pid` started, directly or not, deepest first.
fn descendants(h: &Host, pid: u32) -> Vec<u32> {
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for (child, parent) in h.kernel.parents() {
        if child != parent {
            children.entry(parent).or_default().push(child);
        }
    }
    let mut found = vec![pid];
    let mut next = 0;
    while next < found.len() {
        let mut kids = children.get(&found[next]).cloned().unwrap_or_default();
        kids.sort_unstable();
        for kid in kids {
            if !found.contains(&kid) {
                found.push(kid);
            }
        }
        next += 1;
    }
    found.remove(0);
    found.reverse();
    found
}

/// Ends `pid`, and with `tree` its descendants first. A tree asks for
/// permission at most once: when another user's process is in it, the whole
/// tree is ended through one administrator prompt; otherwise each process is
/// signalled directly and those the system refuses share one prompt. A
/// dismissed prompt ends nothing more.
fn end(h: &Host, pid: u32, force: bool, tree: bool) -> Result<(), String> {
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    if !tree {
        return signal(h, pid, sig);
    }
    let mut targets = descendants(h, pid);
    targets.push(pid);
    let kill_all = |pids: &[u32]| {
        let mut args = vec![format!("-{}", signal_name(sig))];
        args.extend(pids.iter().map(u32::to_string));
        elevated(h, "kill", &args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    if targets.iter().any(|&t| is_foreign(h, t)) {
        return kill_all(&targets);
    }
    let mut first = Ok(());
    let mut refused_pids = Vec::new();
    for target in targets {
        match h.kernel.signal(target, sig) {
            Ok(()) => {}
            Err(e) if refused(e) => refused_pids.push(target),
            Err(e) => {
                if first.is_ok() {
                    first = Err(direct_error(e));
                }
            }
        }
    }
    if !refused_pids.is_empty() {
        kill_all(&refused_pids)?;
    }
    first
}

/// Sets the nice value of `class`: directly when it does not raise the
/// priority of the app's own process; through the administrator prompt when
/// it raises it, the process is another user's, or the system refuses.
fn renice(h: &Host, pid: u32, class: &str) -> Result<(), String> {
    let Some(index) = PRIORITIES.iter().position(|p| *p == class) else {
        return Err(tf("processes.errors.notAPriority", &[("class", &class)]));
    };
    let nice = NICE_OF[index];
    let raises = h.kernel.own_uid() != 0 && h.kernel.nice(pid).is_some_and(|now| nice < now);
    if !raises && !is_foreign(h, pid) {
        match h.kernel.set_nice(pid, nice) {
            Ok(()) => return Ok(()),
            Err(e) if !refused(e) => return Err(direct_error(e)),
            Err(_) => {}
        }
    }
    elevated(h, "renice", &[&nice.to_string(), "-p", &pid.to_string()])
}

/// The priority class a nice value falls in.
fn class_of_nice(nice: i32) -> &'static str {
    match nice {
        i32::MIN..=-15 => PRIORITIES[0],
        -14..=-8 => PRIORITIES[1],
        -7..=-1 => PRIORITIES[2],
        0 => PRIORITIES[3],
        1..=9 => PRIORITIES[4],
        _ => PRIORITIES[5],
    }
}

fn priority_of(h: &Host, pid: u32) -> Option<&'static str> {
    h.kernel.nice(pid).map(class_of_nice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_elevation::{Spawned, PERMISSION_DISMISSED};
    use crate::platform::{AddonContext, Launch, RecordingRunner};
    use crate::system::System;
    use std::cell::RefCell;

    /// A made-up system: the app is user 501. Process 100 (nice 0) started
    /// 101, which started 102; 300 is the app's at nice 10; 200 belongs to
    /// root. 400 is the app's and started 401 and 402, which are root's.
    /// Every direct call is recorded and answered with `refuse` when
    /// set.
    struct FakeKernel {
        calls: RefCell<Vec<String>>,
        refuse: Option<i32>,
    }

    fn fake() -> FakeKernel {
        FakeKernel { calls: RefCell::new(Vec::new()), refuse: None }
    }

    impl Kernel for FakeKernel {
        fn own_uid(&self) -> u32 {
            501
        }
        fn owner(&self, pid: u32) -> Option<u32> {
            match pid {
                100..=102 | 300 | 400 => Some(501),
                200 | 401 | 402 => Some(0),
                _ => None,
            }
        }
        fn nice(&self, pid: u32) -> Option<i32> {
            match pid {
                100..=102 | 200 => Some(0),
                300 => Some(10),
                _ => None,
            }
        }
        fn parents(&self) -> Vec<(u32, u32)> {
            vec![(1, 0), (100, 1), (101, 100), (102, 101), (200, 1), (300, 1), (400, 1), (401, 400), (402, 400)]
        }
        fn signal(&self, pid: u32, sig: i32) -> Result<(), i32> {
            self.calls.borrow_mut().push(format!("signal {sig} {pid}"));
            self.refuse.map_or(Ok(()), Err)
        }
        fn set_nice(&self, pid: u32, nice: i32) -> Result<(), i32> {
            self.calls.borrow_mut().push(format!("nice {nice} {pid}"));
            self.refuse.map_or(Ok(()), Err)
        }
    }

    /// A recording runner whose administrator prompt answers `answer`.
    fn runner(answer: Spawned) -> std::sync::Arc<RecordingRunner> {
        let (_, runner) = AddonContext::recording();
        runner.elevate_as(System::MacOs, answer);
        runner
    }

    fn granted() -> Spawned {
        Spawned::Exited { code: 0, stderr: String::new() }
    }

    /// The command each administrator prompt ran (the last osascript argument).
    fn elevated(runner: &RecordingRunner) -> Vec<String> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::ElevatedProgram(argv) => argv.last().cloned().unwrap_or_default(),
                other => panic!("not an elevated launch: {other:?}"),
            })
            .collect()
    }

    fn calls(k: &FakeKernel) -> Vec<String> {
        k.calls.borrow().clone()
    }

    #[test]
    fn end_task_sends_sigterm_and_a_forced_end_sigkill_to_the_apps_own_process() {
        let (k, r) = (fake(), runner(granted()));
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, false, false), Ok(()));
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, true, false), Ok(()));
        assert_eq!(calls(&k), ["signal 15 100", "signal 9 100"]);
        assert!(r.launches().is_empty(), "no prompt for the app's own process");
    }

    #[test]
    fn end_process_tree_ends_every_descendant_deepest_first() {
        let (k, r) = (fake(), runner(granted()));
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, false, true), Ok(()));
        assert_eq!(calls(&k), ["signal 15 102", "signal 15 101", "signal 15 100"]);
    }

    #[test]
    fn suspend_and_resume_send_sigstop_and_sigcont() {
        let (k, r) = (fake(), runner(granted()));
        let h = Host { kernel: &k, runner: &*r };
        assert_eq!((signal(&h, 100, libc::SIGSTOP), signal(&h, 100, libc::SIGCONT)), (Ok(()), Ok(())));
        assert_eq!(calls(&k), [format!("signal {} 100", libc::SIGSTOP), format!("signal {} 100", libc::SIGCONT)]);
    }

    #[test]
    fn another_users_process_is_signalled_through_the_administrator_prompt() {
        let (k, r) = (fake(), runner(granted()));
        let h = Host { kernel: &k, runner: &*r };
        assert_eq!(end(&h, 200, false, false), Ok(()));
        assert_eq!(end(&h, 200, true, false), Ok(()));
        assert_eq!(signal(&h, 200, libc::SIGSTOP), Ok(()));
        assert_eq!(signal(&h, 200, libc::SIGCONT), Ok(()));
        assert_eq!(elevated(&r), ["'kill' '-TERM' '200'", "'kill' '-KILL' '200'", "'kill' '-STOP' '200'", "'kill' '-CONT' '200'"]);
        assert!(calls(&k).is_empty(), "no direct signal is tried first");
    }

    #[test]
    fn a_process_the_system_refuses_is_retried_through_the_prompt() {
        let (mut k, r) = (fake(), runner(granted()));
        k.refuse = Some(libc::EPERM);
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 999, false, false), Ok(()));
        assert_eq!(calls(&k), ["signal 15 999"]);
        assert_eq!(elevated(&r), ["'kill' '-TERM' '999'"]);
    }

    #[test]
    fn a_process_that_has_gone_is_said_without_a_prompt() {
        let (mut k, r) = (fake(), runner(granted()));
        k.refuse = Some(libc::ESRCH);
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, false, false), Err("The process has already ended.".to_string()));
        assert!(r.launches().is_empty());
    }

    #[test]
    fn a_cancelled_prompt_and_a_failed_elevated_command_are_worded() {
        let r = runner(Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        let k = fake();
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 200, false, false), Err(PERMISSION_DISMISSED.to_string()));
        let r = runner(Spawned::Exited { code: 1, stderr: "0:62: execution error: kill: 200: No such process (1)\n".into() });
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 200, false, false), Err("kill: 200: No such process".to_string()));
        let r = runner(Spawned::Exited { code: 1, stderr: "0:62: execution error: The command exited with a non-zero status. (2)\n".into() });
        assert_eq!(signal(&Host { kernel: &k, runner: &*r }, 200, libc::SIGSTOP), Err("The command exited with a non-zero status.".to_string()));
    }

    #[test]
    fn a_tree_end_tries_every_process_and_says_the_first_failure() {
        let (mut k, r) = (fake(), runner(granted()));
        k.refuse = Some(libc::ESRCH);
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, false, true), Err("The process has already ended.".to_string()));
        assert_eq!(calls(&k).len(), 3);
    }

    #[test]
    fn a_tree_with_another_users_processes_is_ended_through_one_prompt() {
        let (k, r) = (fake(), runner(granted()));
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 400, false, true), Ok(()));
        assert_eq!(elevated(&r), ["'kill' '-TERM' '402' '401' '400'"]);
        assert!(calls(&k).is_empty(), "the whole tree goes through the one prompt");
    }

    #[test]
    fn a_cancelled_prompt_for_a_tree_ends_nothing_and_asks_once() {
        let k = fake();
        let r = runner(Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() });
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 400, true, true), Err(PERMISSION_DISMISSED.to_string()));
        assert_eq!(r.launches().len(), 1);
        assert!(calls(&k).is_empty());
    }

    #[test]
    fn the_processes_of_a_tree_the_system_refuses_share_one_prompt() {
        let (mut k, r) = (fake(), runner(granted()));
        k.refuse = Some(libc::EPERM);
        assert_eq!(end(&Host { kernel: &k, runner: &*r }, 100, false, true), Ok(()));
        assert_eq!(calls(&k), ["signal 15 102", "signal 15 101", "signal 15 100"]);
        assert_eq!(elevated(&r), ["'kill' '-TERM' '102' '101' '100'"]);
    }

    #[test]
    fn set_priority_lowers_directly_and_raises_through_the_prompt() {
        let (k, r) = (fake(), runner(granted()));
        let h = Host { kernel: &k, runner: &*r };
        assert_eq!(renice(&h, 100, "Below normal"), Ok(()));
        assert_eq!(renice(&h, 100, "Low"), Ok(()));
        assert_eq!(renice(&h, 300, "Normal"), Ok(()), "from nice 10 to 0 raises");
        assert_eq!(renice(&h, 100, "High"), Ok(()));
        assert_eq!(renice(&h, 200, "Low"), Ok(()), "another user's process");
        assert_eq!(calls(&k), ["nice 5 100", "nice 19 100"]);
        assert_eq!(elevated(&r), ["'renice' '0' '-p' '300'", "'renice' '-10' '-p' '100'", "'renice' '19' '-p' '200'"]);
    }

    #[test]
    fn an_unknown_priority_does_nothing() {
        let (k, r) = (fake(), runner(granted()));
        assert_eq!(renice(&Host { kernel: &k, runner: &*r }, 100, "Turbo"), Err("\"Turbo\" is not a priority.".to_string()));
        assert!(calls(&k).is_empty() && r.launches().is_empty());
    }

    #[test]
    fn a_priority_the_system_refuses_is_retried_through_the_prompt_and_a_cancel_is_worded() {
        let (mut k, r) = (fake(), runner(Spawned::Exited { code: 1, stderr: "0:62: execution error: User canceled. (-128)\n".into() }));
        k.refuse = Some(libc::EACCES);
        assert_eq!(renice(&Host { kernel: &k, runner: &*r }, 999, "Low"), Err(PERMISSION_DISMISSED.to_string()));
        assert_eq!(elevated(&r), ["'renice' '19' '-p' '999'"]);
    }

    #[test]
    fn the_priority_is_the_class_of_the_nice_value() {
        let (k, r) = (fake(), runner(granted()));
        let h = Host { kernel: &k, runner: &*r };
        assert_eq!((priority_of(&h, 100), priority_of(&h, 300), priority_of(&h, 999)), (Some("Normal"), Some("Low"), None));
    }

    #[test]
    fn the_windows_only_actions_still_say_so() {
        assert_eq!(write_dump_file(1, std::path::Path::new("x")), Err(dump_failed().into()));
        assert_eq!(toggle_uac_virtualization(1), Err(uac_failed().into()));
        assert_eq!(set_efficiency(1), Err("Not available on this system.".into()));
        assert_eq!(get_affinity(1), None);
        assert_eq!(shell_pid(), None);
    }

    /// A child process of the test that sleeps until it is ended.
    fn sleeper() -> std::process::Child {
        std::process::Command::new("sleep").arg("60").spawn().expect("sleep starts")
    }

    /// The `ps` state letters of `pid` (`T` when stopped).
    fn state(pid: u32) -> String {
        let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().expect("ps runs");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn real_mac_suspend_resume_priority_and_end_act_on_a_child_process() {
        let mut child = sleeper();
        let pid = child.id();
        assert_eq!(suspend_process(pid), Ok(()));
        assert!(state(pid).starts_with('T'), "stopped: {}", state(pid));
        assert_eq!(resume_process(pid), Ok(()));
        assert!(!state(pid).starts_with('T'), "running again: {}", state(pid));
        assert_eq!(set_priority(pid, "Low"), Ok(()));
        assert_eq!(get_priority(pid), Some("Low"));
        assert_eq!(end_process(pid, false, false), Ok(()));
        let status = child.wait().expect("the child ends");
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn real_mac_end_process_tree_ends_the_grandchildren_too() {
        // A shell that starts a sleeping grandchild and waits for it.
        let mut shell = std::process::Command::new("sh").args(["-c", "sleep 60 & echo $!; wait"]).stdout(std::process::Stdio::piped()).spawn().expect("sh starts");
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(shell.stdout.take().expect("stdout")), &mut line).expect("the grandchild's pid");
        let grandchild: u32 = line.trim().parse().expect("a pid");
        assert_eq!(end_process(shell.id(), true, true), Ok(()));
        shell.wait().expect("the shell ends");
        // SAFETY: signal 0 only checks whether the process is there.
        let gone = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            (unsafe { libc::kill(grandchild as i32, 0) }) != 0
        });
        assert!(gone, "the grandchild {grandchild} was ended");
    }
}
