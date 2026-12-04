//! macOS: winget is not available; no program named winget is started.

use crate::availability::{unavailable_error, SystemFacility};
use crate::platform::AddonContext;

/// winget is not available on this system: says so at once, without
/// starting anything (a program named winget on the search path is never
/// run).
pub fn run(_: &AddonContext, _: &[&str]) -> Result<(i32, String), String> {
    Err(unavailable_error(SystemFacility::Winget))
}

#[cfg(test)]
mod tests {
    use crate::platform::{AddonContext, When};

    #[test]
    fn winget_is_not_available_and_nothing_is_started() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, "Name Id\n");
        assert_eq!(super::run(&ctx, &["list"]), Err("Not available on this system.".into()));
        assert!(runner.launches().is_empty(), "no winget is started");
    }
}
