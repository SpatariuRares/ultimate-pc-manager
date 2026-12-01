//! macOS: the login records of the utmpx database.

use super::{from_utmpx, Session, UtmpxRecord};

/// The login records of the running Mac.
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

/// The console and remote logins, since when in local time.
pub fn current() -> Vec<Session> {
    let offset = crate::platform::local_secs() - std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    from_utmpx(&utmpx_records(), offset)
}
