//! Who is logged in, and in which session, as the login manager records it.
//!
//! On Linux the login manager (systemd-logind) keeps one small `KEY=value`
//! file per session under `/run/systemd/sessions`. This reader takes those
//! files through an [`FsRoot`] instead of running `loginctl`: it needs no
//! program, no permission and no parsing of a table meant for people, and
//! tests read checked-in fixture trees. A system without that folder has no
//! login manager (or none we know), so the reader gives no sessions and the
//! Users page keeps its process-owner grouping alone.

use crate::fs_root::FsRoot;

/// Where the login manager keeps its session files, under the root.
const SESSIONS_DIR: &str = "run/systemd/sessions";

/// One login session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The session's id (`2`, `c1`), the name of its file.
    pub id: String,
    /// The account that owns it.
    pub user: String,
    /// `true` while it is the session in front on its seat.
    pub active: bool,
    /// The login manager's state: `active`, `online` or `closing`.
    pub state: String,
    /// The terminal (`tty2`, `pts/0`); empty when it has none.
    pub tty: String,
    /// The seat it sits at (`seat0`); empty for a session with no seat.
    pub seat: String,
    /// The host it came from for a remote login; empty for a local one.
    pub remote_host: String,
    /// When it began, in local seconds since 1970; `None` when unknown.
    pub since: Option<i64>,
}

impl Session {
    /// One line telling where and how the session runs, for the Users page.
    pub fn describe(&self) -> String {
        let place = if !self.remote_host.is_empty() {
            format!("from {}", self.remote_host)
        } else if !self.seat.is_empty() {
            format!("on {}", self.seat)
        } else {
            "local".to_string()
        };
        let mut parts = vec![format!("Session {}", self.id), place];
        if !self.tty.is_empty() {
            parts.push(self.tty.clone());
        }
        parts.push(if self.state.is_empty() { "unknown".to_string() } else { self.state.clone() });
        if let Some(since) = self.since {
            // "2026-11-17T07:37:00" → "since 2026-11-17 07:37".
            parts.push(format!("since {}", crate::platform::iso_text(since)[..16].replacen('T', " ", 1)));
        }
        parts.join(" \u{b7} ")
    }
}

/// The user sessions under `root`, by id; none when there is no login
/// manager. Greeter and lock-screen sessions are not users, so only the
/// `user` class is kept.
pub fn read(root: &FsRoot) -> Vec<Session> {
    let Ok(dir) = std::fs::read_dir(root.path(SESSIONS_DIR)) else {
        return Vec::new();
    };
    let mut all: Vec<Session> = dir
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            // A `<id>.ref` file lists a session's holders, not the session.
            if id.contains('.') {
                return None;
            }
            parse(&id, &root.read(&format!("{SESSIONS_DIR}/{id}"))?)
        })
        .collect();
    all.sort_by(|a, b| (a.user.as_str(), id_order(&a.id)).cmp(&(b.user.as_str(), id_order(&b.id))));
    all
}

/// Ids sort by number first (`2` before `10`), then by text.
fn id_order(id: &str) -> (u64, String) {
    (id.parse().unwrap_or(u64::MAX), id.to_string())
}

fn parse(id: &str, text: &str) -> Option<Session> {
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap_or("").to_string();
    let class = get("CLASS");
    if !class.is_empty() && class != "user" {
        return None;
    }
    let user = get("USER");
    (!user.is_empty()).then(|| Session {
        id: id.to_string(),
        user,
        active: get("ACTIVE") == "1",
        state: get("STATE"),
        tty: get("TTY"),
        seat: get("SEAT"),
        remote_host: get("REMOTE_HOST"),
        since: None,
    })
}

/// One login record of macOS's utmpx database, as `getutxent` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtmpxRecord {
    /// `ut_type`: [`USER_PROCESS`] for a logged-in user.
    pub kind: i16,
    pub user: String,
    /// The terminal: "console" for the graphical login, "ttys003" for a terminal.
    pub line: String,
    /// The host of a remote login; empty for a local one.
    pub host: String,
    /// When it began, in Unix seconds.
    pub since: i64,
}

/// The utmpx type of a logged-in user's record.
pub const USER_PROCESS: i16 = 7;

/// The sessions of macOS's login records: the console login and the remote
/// logins (a terminal window opened on the Mac is not a login). `offset` is
/// the local time's offset from UTC in seconds.
pub fn from_utmpx(records: &[UtmpxRecord], offset: i64) -> Vec<Session> {
    let mut all: Vec<Session> = records
        .iter()
        .filter(|r| r.kind == USER_PROCESS && !r.user.is_empty() && (r.line == "console" || !r.host.is_empty()))
        .map(|r| {
            let console = r.line == "console";
            Session {
                id: r.line.clone(),
                user: r.user.clone(),
                active: console,
                state: if console { "active" } else { "online" }.to_string(),
                tty: String::new(),
                seat: String::new(),
                remote_host: r.host.clone(),
                since: Some(r.since + offset),
            }
        })
        .collect();
    all.sort_by(|a, b| (a.user.as_str(), a.since).cmp(&(b.user.as_str(), b.since)));
    all
}

/// The login records of the running Mac.
#[cfg(target_os = "macos")]
fn utmpx_records() -> Vec<UtmpxRecord> {
    let text = |chars: &[libc::c_char]| {
        let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let mut out = Vec::new();
    // SAFETY: the utmpx database is walked from its start to its end on this
    // thread; each record is copied out before the next call reuses it.
    unsafe {
        libc::setutxent();
        loop {
            let r = libc::getutxent();
            if r.is_null() {
                break;
            }
            let r = &*r;
            out.push(UtmpxRecord { kind: r.ut_type, user: text(&r.ut_user), line: text(&r.ut_line), host: text(&r.ut_host), since: r.ut_tv.tv_sec });
        }
        libc::endutxent();
    }
    out
}

/// The running system's sessions: the login manager's on Linux, the
/// login records' on macOS, none on Windows.
pub fn current() -> Vec<Session> {
    #[cfg(target_os = "linux")]
    {
        read(&FsRoot::system())
    }
    #[cfg(target_os = "macos")]
    {
        let offset = crate::platform::local_secs() - std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        from_utmpx(&utmpx_records(), offset)
    }
    #[cfg(windows)]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    #[test]
    fn it_reads_the_user_sessions_of_the_login_manager() {
        let sessions = read(&fixture("desktop"));
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["2", "7"], "the greeter and the .ref file are not sessions");
        assert_eq!(sessions[0].user, "spata");
        assert!(sessions[0].active);
        assert_eq!(sessions[0].tty, "tty2");
        assert_eq!(sessions[1].remote_host, "192.0.2.7");
        assert!(!sessions[1].active);
    }

    #[test]
    fn a_system_without_a_login_manager_has_no_sessions() {
        assert!(read(&fixture("arm-board")).is_empty());
    }

    #[test]
    fn a_session_is_described_by_place_terminal_and_state() {
        let sessions = read(&fixture("desktop"));
        assert_eq!(sessions[0].describe(), "Session 2 \u{b7} on seat0 \u{b7} tty2 \u{b7} active");
        assert_eq!(sessions[1].describe(), "Session 7 \u{b7} from 192.0.2.7 \u{b7} pts/0 \u{b7} online");
    }

    /// Login records captured on a Mac: the console login, two terminal
    /// windows, an SSH login, a dead process and the boot record.
    pub(crate) fn mac_records() -> Vec<UtmpxRecord> {
        let r = |kind, user: &str, line: &str, host: &str, since| UtmpxRecord { kind, user: user.into(), line: line.into(), host: host.into(), since };
        vec![
            r(2, "", "~", "", 1_794_872_639),
            r(USER_PROCESS, "spata", "console", "", 1_794_901_020),
            r(USER_PROCESS, "spata", "ttys001", "", 1_795_537_200),
            r(USER_PROCESS, "admin", "ttys004", "192.0.2.7", 1_795_600_800),
            r(8, "spata", "ttys002", "", 1_795_540_000),
            r(USER_PROCESS, "spata", "ttys003", "", 1_795_600_000),
        ]
    }

    #[test]
    fn mac_login_records_give_the_console_and_remote_sessions_and_since_when() {
        let sessions = from_utmpx(&mac_records(), 0);
        let shown: Vec<(&str, &str, &str, bool)> = sessions.iter().map(|s| (s.user.as_str(), s.id.as_str(), s.remote_host.as_str(), s.active)).collect();
        assert_eq!(shown, [("admin", "ttys004", "192.0.2.7", false), ("spata", "console", "", true)], "terminal windows, dead and boot records are not logins");
        assert_eq!(sessions[1].since, Some(1_794_901_020));
        assert_eq!(sessions[1].describe(), "Session console \u{b7} local \u{b7} active \u{b7} since 2026-11-17 07:37");
        assert_eq!(sessions[0].describe(), "Session ttys004 \u{b7} from 192.0.2.7 \u{b7} online \u{b7} since 2026-11-25 10:00");
    }

    #[test]
    fn the_login_time_is_shown_in_local_time() {
        let sessions = from_utmpx(&mac_records(), 3600);
        assert_eq!(sessions[1].since, Some(1_794_901_020 + 3600));
        assert!(sessions[1].describe().ends_with("since 2026-11-17 08:37"), "{}", sessions[1].describe());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn real_mac_the_console_login_is_a_session() {
        assert!(current().iter().any(|s| s.id == "console"), "{:?}", current());
    }
}
