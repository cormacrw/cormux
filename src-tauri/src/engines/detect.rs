use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::process::Command;
use tokio::time::timeout;

use super::events::EngineKind;
use crate::error::Result;
use crate::shell_env::ShellEnv;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub kind: EngineKind,
    pub installed: bool,
    pub binary: Option<String>,
    pub version: Option<String>,
    pub signed_in: Option<bool>,
}

/// Each engine's status, the CLIs asked side by side so the slowest sets the wait.
pub async fn detect_engines(env: &ShellEnv) -> Result<Vec<EngineStatus>> {
    let [claude, codex, antigravity] = EngineKind::ALL;
    let statuses = tokio::join!(
        detect(env, claude),
        detect(env, codex),
        detect(env, antigravity)
    );
    Ok(vec![statuses.0, statuses.1, statuses.2])
}

/// The engines whose CLI is on the PATH. Nothing is run, so it's instant: the new-thread
/// picker shows its engines at once and leaves versions and sign-in to Settings.
pub fn installed_engines(env: &ShellEnv) -> Vec<EngineKind> {
    EngineKind::ALL
        .into_iter()
        .filter(|kind| resolve_binary(env, kind.binary()).is_some())
        .collect()
}

async fn detect(env: &ShellEnv, kind: EngineKind) -> EngineStatus {
    let Some(binary) = resolve_binary(env, kind.binary()) else {
        return EngineStatus {
            kind,
            installed: false,
            binary: None,
            version: None,
            signed_in: None,
        };
    };
    let signed_in = async {
        match kind {
            EngineKind::Claude => claude_signed_in(env, &binary).await,
            EngineKind::Codex => codex_signed_in(env, &binary).await,
            // Antigravity has no command that only says whether it's signed in; a session that
            // isn't says so when it starts.
            EngineKind::Antigravity => None,
        }
    };
    let (version, signed_in) = tokio::join!(version_line(env, &binary), signed_in);
    EngineStatus {
        kind,
        installed: true,
        binary: Some(binary.display().to_string()),
        version: version.map(|line| version_number(&line)),
        signed_in,
    }
}

/// A `--version` line without the CLI's own name in front (`codex-cli 0.177.4`).
fn version_number(line: &str) -> String {
    match line.split_once(' ') {
        Some((name, rest)) if !name.starts_with(|c: char| c.is_ascii_digit()) => rest.to_string(),
        _ => line.to_string(),
    }
}

/// The first `name` on the shell's PATH.
pub fn resolve_binary(env: &ShellEnv, name: &str) -> Option<PathBuf> {
    let path = env
        .get("PATH")
        .map(ToString::to_string)
        .or_else(|| std::env::var("PATH").ok())?;
    path.split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
}

async fn version_line(env: &ShellEnv, binary: &Path) -> Option<String> {
    let mut command = Command::new(binary);
    env.apply(&mut command);
    command.arg("--version").stdin(Stdio::null());
    let output = timeout(Duration::from_secs(3), command.output())
        .await
        .ok()?
        .ok()?;
    let text = if output.status.success() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        String::from_utf8_lossy(&output.stderr)
    };
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

/// Reads `claude auth status`, which prints JSON such as `{"loggedIn": true, ...}`. Unknown when
/// it can't be run or says something else.
async fn claude_signed_in(env: &ShellEnv, binary: &Path) -> Option<bool> {
    let mut command = Command::new(binary);
    env.apply(&mut command);
    command.args(["auth", "status"]).stdin(Stdio::null());
    let output = timeout(Duration::from_secs(3), command.output())
        .await
        .ok()?
        .ok()?;
    signed_in_from(&output.stdout)
}

/// Reads `codex login status`, which prints `Logged in using ChatGPT` or `Not logged in`
/// (on stderr in some versions). Unknown when it can't be run or says something else.
async fn codex_signed_in(env: &ShellEnv, binary: &Path) -> Option<bool> {
    let mut command = Command::new(binary);
    env.apply(&mut command);
    command.args(["login", "status"]).stdin(Stdio::null());
    let output = timeout(Duration::from_secs(5), command.output())
        .await
        .ok()?
        .ok()?;
    let said = [output.stdout, output.stderr].concat();
    codex_signed_in_from(&String::from_utf8_lossy(&said))
}

fn codex_signed_in_from(said: &str) -> Option<bool> {
    let said = said.to_lowercase();
    if said.contains("not logged in") {
        Some(false)
    } else if said.contains("logged in") {
        Some(true)
    } else {
        None
    }
}

fn signed_in_from(stdout: &[u8]) -> Option<bool> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct AuthStatus {
        logged_in: bool,
    }
    match serde_json::from_slice::<AuthStatus>(stdout) {
        Ok(status) => Some(status.logged_in),
        Err(error) => {
            log::warn!("reading `claude auth status`: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn missing_engine_is_not_installed() {
        let dir = tempfile::tempdir().unwrap();
        let env = ShellEnv::from_vars([("PATH".into(), dir.path().display().to_string())]);
        let status = detect(&env, EngineKind::Claude).await;
        assert!(!status.installed);
        assert!(status.binary.is_none());
    }

    #[tokio::test]
    async fn finds_stub_binary_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("claude");
        std::fs::write(&stub, "#!/bin/sh\necho claude 9.9.9\n").unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = ShellEnv::from_vars([("PATH".into(), dir.path().display().to_string())]);
        let status = detect(&env, EngineKind::Claude).await;
        assert!(status.installed);
        assert_eq!(status.version.as_deref(), Some("9.9.9"));
    }

    #[tokio::test]
    async fn every_engine_is_looked_for_by_its_own_cli() {
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("codex");
        std::fs::write(
            &stub,
            "#!/bin/sh\nif [ \"$1\" = login ]; then echo 'Logged in using ChatGPT'; else echo codex-cli 0.1.2; fi\n",
        )
        .unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = ShellEnv::from_vars([("PATH".into(), dir.path().display().to_string())]);
        let statuses = detect_engines(&env).await.unwrap();
        let found: Vec<(EngineKind, bool)> = statuses
            .iter()
            .map(|status| (status.kind, status.installed))
            .collect();
        assert_eq!(
            found,
            [
                (EngineKind::Claude, false),
                (EngineKind::Codex, true),
                (EngineKind::Antigravity, false),
            ]
        );
        assert_eq!(statuses[1].version.as_deref(), Some("0.1.2"));
        assert_eq!(statuses[1].signed_in, Some(true));
    }

    #[test]
    fn codex_says_in_words_whether_it_is_signed_in() {
        assert_eq!(
            codex_signed_in_from("Logged in using ChatGPT\n"),
            Some(true)
        );
        assert_eq!(codex_signed_in_from("Not logged in\n"), Some(false));
        assert_eq!(codex_signed_in_from(""), None);
    }

    #[test]
    fn installed_engines_are_the_ones_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("agy");
        std::fs::write(&stub, "#!/bin/sh\nexit 1\n").unwrap();
        let env = ShellEnv::from_vars([("PATH".into(), dir.path().display().to_string())]);
        assert_eq!(installed_engines(&env), [EngineKind::Antigravity]);
    }

    #[test]
    fn a_version_is_shown_without_the_clis_name() {
        assert_eq!(version_number("codex-cli 0.177.4"), "0.177.4");
        assert_eq!(
            version_number("2.1.90 (Claude Code)"),
            "2.1.90 (Claude Code)"
        );
        assert_eq!(version_number("1.5.30"), "1.5.30");
    }

    #[tokio::test]
    async fn sign_in_is_read_from_the_cli_json() {
        for (logged_in, expected) in [("true", Some(true)), ("false", Some(false))] {
            let dir = tempfile::tempdir().unwrap();
            let stub = dir.path().join("claude");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = auth ]; then\n  printf '{{\\n  \"loggedIn\": {logged_in},\\n  \"authMethod\": \"claude.ai\"\\n}}\\n'\nelse\n  echo claude 9.9.9\nfi\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
            let env = ShellEnv::from_vars([("PATH".into(), dir.path().display().to_string())]);
            assert_eq!(detect(&env, EngineKind::Claude).await.signed_in, expected);
        }
    }

    #[test]
    fn sign_in_is_unknown_when_the_cli_says_something_else() {
        assert_eq!(signed_in_from(b"Not logged in"), None);
        assert_eq!(signed_in_from(b"{}"), None);
    }
}
