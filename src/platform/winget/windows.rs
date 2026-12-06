//! Windows: winget runs through the neutral run request, its output in the
//! app's jobs folder.

use crate::platform::{AddonContext, Ran, STOPPED};

/// Said on Windows when winget cannot be started.
pub const WINGET_MISSING: &str = "winget is not installed. Install \u{201c}App Installer\u{201d} from the Microsoft Store to check for newer versions.";

/// Runs winget with `args` through the context's run request, its output in
/// a file in the app's jobs folder, or the system's temporary folder when
/// that folder cannot be made (deleted afterwards): (exit code, output). A
/// winget that cannot be started is [`WINGET_MISSING`].
pub fn run(ctx: &AddonContext, args: &[&str]) -> Result<(i32, String), String> {
    run_in(ctx, args, crate::platform::windows::jobs_dir())
}

/// [`run`] with its output in `folder`, or in the system's temporary folder
/// when `folder` could not be found or made.
fn run_in(ctx: &AddonContext, args: &[&str], folder: Result<std::path::PathBuf, String>) -> Result<(i32, String), String> {
    let folder = folder.unwrap_or_else(|_| std::env::temp_dir());
    let output = folder.join(format!("winget-{}.txt", crate::platform::unique_stamp()));
    let ran = ctx.run("winget", args, &output, &std::sync::atomic::AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&output).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&output);
    match ran {
        Ran::Exited(code) => Ok((code, text)),
        Ran::NotStarted(_) => Err(WINGET_MISSING.into()),
        Ran::Stopped => Err(STOPPED.into()),
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::{AddonContext, Launch, When};

    #[test]
    fn winget_runs_with_its_arguments_and_its_output_in_the_jobs_folder() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, "Name Id\n");
        assert_eq!(super::run(&ctx, &["list", "--disable-interactivity"]), Ok((0, "Name Id\n".into())));
        let launches = runner.launches();
        let [Launch::Run { program, args, output, .. }] = &launches[..] else { panic!("one run expected, got {launches:?}") };
        assert_eq!((program.as_str(), args.as_slice()), ("winget", &["list".to_string(), "--disable-interactivity".to_string()][..]));
        assert!(output.starts_with(crate::platform::windows::jobs_dir().unwrap()), "{}", output.display());
        assert!(!output.exists(), "the output file is deleted");
    }

    #[test]
    fn winget_that_cannot_start_says_it_is_not_installed() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(super::run(&ctx, &["list"]), Err(super::WINGET_MISSING.into()));
    }

    #[test]
    fn without_a_jobs_folder_winget_still_starts_with_its_output_in_the_temporary_folder() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg("list".into()), 0, "Name Id\n");
        assert_eq!(super::run_in(&ctx, &["list"], Err("no folder".into())), Ok((0, "Name Id\n".into())));
        let launches = runner.launches();
        let [Launch::Run { program, output, .. }] = &launches[..] else { panic!("one run expected, got {launches:?}") };
        assert_eq!(program, "winget");
        assert!(output.starts_with(std::env::temp_dir()), "{}", output.display());
        assert!(!output.exists(), "the output file is deleted");
    }

    #[test]
    fn without_a_jobs_folder_a_missing_winget_still_says_it_is_not_installed() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(super::run_in(&ctx, &["list"], Err("no folder".into())), Err(super::WINGET_MISSING.into()));
    }
}
