//! Running a watch's shell check: once, in the thread's worktree, with the login shell's
//! environment, stopped with everything it started if it runs too long.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::shell_env::ShellEnv;

/// Longest one check may run before it's stopped and counted as not passing.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of a check's output is kept, from its end, which is where the news usually is.
pub const OUTPUT_LIMIT: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    /// `None` when it didn't start, was killed by a signal, or timed out.
    pub exit: Option<i64>,
    /// What it printed, stdout and stderr together, trimmed and cut to its last
    /// [`OUTPUT_LIMIT`] characters; or why it didn't run.
    pub output: String,
}

pub async fn run(env: &ShellEnv, cwd: &Path, command: &str, limit: Duration) -> CheckResult {
    let mut cmd = env.command("/bin/sh");
    cmd.arg("-c")
        // stderr joins stdout, so the output reads in the order it was printed.
        .arg(format!("exec 2>&1\n{command}"))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .process_group(0);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CheckResult {
                exit: None,
                output: format!("The check couldn't start: {error}"),
            };
        }
    };
    let pgid = child.id().map(|pid| pid as i32);
    let mut stdout = child.stdout.take();
    let finished = tokio::time::timeout(limit, async {
        let mut bytes = Vec::new();
        if let Some(stdout) = stdout.as_mut() {
            let _ = stdout.read_to_end(&mut bytes).await;
        }
        let status = child.wait().await;
        (bytes, status)
    })
    .await;
    match finished {
        Ok((bytes, status)) => CheckResult {
            exit: status.ok().and_then(|status| status.code()).map(i64::from),
            output: tail(&String::from_utf8_lossy(&bytes)),
        },
        Err(_) => {
            if let Some(pgid) = pgid {
                // SAFETY: killpg takes plain integers and has no memory-safety preconditions.
                let _ = unsafe { libc::killpg(pgid, libc::SIGKILL) };
            }
            CheckResult {
                exit: None,
                output: format!("The check was stopped after {}s.", limit.as_secs()),
            }
        }
    }
}

fn tail(text: &str) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= OUTPUT_LIMIT {
        return text.to_string();
    }
    let start = text
        .char_indices()
        .nth(count - OUTPUT_LIMIT)
        .map_or(0, |(at, _)| at);
    format!("[…]{}", &text[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> ShellEnv {
        ShellEnv::from_vars(std::env::vars())
    }

    #[tokio::test]
    async fn a_check_reports_its_exit_and_both_streams_in_order() {
        let result = run(
            &env(),
            &std::env::temp_dir(),
            "echo one; echo two >&2; exit 3",
            CHECK_TIMEOUT,
        )
        .await;
        assert_eq!(result.exit, Some(3));
        assert_eq!(result.output, "one\ntwo");
    }

    #[tokio::test]
    async fn a_check_that_runs_too_long_is_stopped() {
        let started = std::time::Instant::now();
        let result = run(
            &env(),
            &std::env::temp_dir(),
            "sleep 30",
            Duration::from_millis(300),
        )
        .await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(result.exit, None);
        assert!(result.output.contains("stopped"), "{}", result.output);
    }

    #[test]
    fn long_output_keeps_its_end() {
        let long = format!("{}END", "x".repeat(OUTPUT_LIMIT * 2));
        let kept = tail(&long);
        assert!(kept.ends_with("END"));
        assert_eq!(kept.chars().count(), OUTPUT_LIMIT + 3);
    }
}
