//! macOS adds the facts read from sysctl, the hardware profile and the
//! security status tools (see [`crate::mac_facts`]).

pub fn fields() -> Vec<(&'static str, String)> {
    crate::mac_facts::system_fields()
}
