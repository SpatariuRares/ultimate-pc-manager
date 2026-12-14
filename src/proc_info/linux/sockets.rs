//! Linux: the open files and sockets of a process as the Inspector lists
//! them, with each socket named from the kernel's socket tables.

use super::*;

/// How one descriptor's link target shows in the Inspector: a path is a
/// file, a socket or pipe is a socket; anonymous kernel objects (events,
/// timers) are left out.
pub(super) fn resource_of(target: &str, sockets: &SocketNames) -> Option<Resource> {
    if let Some(inode) = target.strip_prefix("socket:[").and_then(|t| t.strip_suffix(']')) {
        let name = sockets.0.get(inode).cloned().unwrap_or_else(|| target.to_string());
        return Some(Resource { kind: ResourceKind::Socket, name });
    }
    if target.starts_with("pipe:[") {
        return Some(Resource { kind: ResourceKind::Socket, name: target.to_string() });
    }
    target.starts_with('/').then(|| Resource { kind: ResourceKind::File, name: target.to_string() })
}

/// The names of a process's sockets by inode, from the socket tables of the
/// network namespace it lives in (`/proc/<pid>/net/...`; a container's
/// sockets are not in the host's tables), else the system's `/proc/net`.
pub(super) struct SocketNames(HashMap<String, String>);

impl SocketNames {
    pub(super) fn read(root: &FsRoot, pid: u32) -> Self {
        let mut names = HashMap::new();
        let table = |file: &str| root.read(&format!("proc/{pid}/net/{file}")).or_else(|| root.read(&format!("proc/net/{file}")));
        for (file, protocol) in [("tcp", "TCP"), ("tcp6", "TCP"), ("udp", "UDP"), ("udp6", "UDP")] {
            if let Some(text) = table(file) {
                parse_inet_sockets(&text, protocol, &mut names);
            }
        }
        if let Some(text) = table("unix") {
            parse_unix_sockets(&text, &mut names);
        }
        SocketNames(names)
    }
}

/// `address:port` from the kernel's hex form (little-endian words).
fn inet_address(hex: &str) -> Option<String> {
    let (addr, port) = hex.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |i: usize| u32::from_str_radix(addr.get(i * 8..i * 8 + 8)?, 16).ok().map(u32::swap_bytes);
    match addr.len() {
        8 => Some(format!("{}:{port}", std::net::Ipv4Addr::from(word(0)?))),
        32 => {
            let ip = std::net::Ipv6Addr::from(u128::from(word(0)?) << 96 | u128::from(word(1)?) << 64 | u128::from(word(2)?) << 32 | u128::from(word(3)?));
            Some(format!("[{ip}]:{port}"))
        }
        _ => None,
    }
}

fn tcp_state(code: &str) -> &'static str {
    match code {
        "01" => "established",
        "02" => "syn sent",
        "03" => "syn received",
        "04" => "fin wait 1",
        "05" => "fin wait 2",
        "06" => "time wait",
        "07" => "closed",
        "08" => "close wait",
        "09" => "last ack",
        "0A" => "listening",
        "0B" => "closing",
        _ => "",
    }
}

/// Reads one of `/proc/net/tcp`, `tcp6`, `udp`, `udp6` into inode -> name.
pub fn parse_inet_sockets(text: &str, protocol: &str, names: &mut HashMap<String, String>) {
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(local), Some(remote), Some(state), Some(inode)) = (f.get(1), f.get(2), f.get(3), f.get(9)) else { continue };
        let (Some(local), Some(remote)) = (inet_address(local), inet_address(remote)) else { continue };
        let state = if protocol == "TCP" { tcp_state(state) } else { "" };
        let name = match (state, protocol) {
            ("listening", _) => format!("{protocol} {local} listening"),
            (_, "UDP") => format!("{protocol} {local}"),
            ("", _) => format!("{protocol} {local} -> {remote}"),
            (state, _) => format!("{protocol} {local} -> {remote} ({state})"),
        };
        names.insert((*inode).to_string(), name);
    }
}

/// Reads `/proc/net/unix` into inode -> name.
pub fn parse_unix_sockets(text: &str, names: &mut HashMap<String, String>) {
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(inode) = f.get(6) else { continue };
        let name = match f.get(7) {
            Some(path) => format!("Unix socket {path}"),
            None => "Unix socket".to_string(),
        };
        names.insert((*inode).to_string(), name);
    }
}
