mod acp;
#[cfg(test)]
mod acp_tests;
mod bridge;
mod cancellation;
pub(crate) mod catalog;
mod cli;
#[cfg(all(test, unix))]
mod cli_tests;
mod codex;
mod config;
mod devin;
mod native;
mod pi;
mod process;
mod readiness;
mod rx;
#[cfg(test)]
mod tests;

use crate::types::AgentKind;
pub(crate) use cancellation::Cancellation;
use config::validate_invocation;
pub(crate) use config::{validate_argument, validate_seat_config};
pub(crate) use pi::agent_dir as pi_agent_dir;
#[cfg(all(test, unix))]
use process::StderrCapture;
use process::{error_text, reap, redact_secrets, truncate};
pub(crate) use readiness::{
    check_readiness, find_executable, find_executable_by_names, readiness, resolve_kimi_home,
};
pub(crate) use rx::resolve_rx_home;
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Clone, Debug)]
pub(crate) struct Invocation {
    pub(crate) agent: AgentKind,
    pub(crate) executable: PathBuf,
    pub(crate) workspace: PathBuf,
    pub(crate) native_session_id: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) reasoning_effort: Option<String>,
    pub(crate) instructions: Option<String>,
    pub(crate) message: String,
    pub(crate) first_message: bool,
    pub(crate) cancellation: Cancellation,
    pub(crate) session_observer: SessionObserver,
}

impl Invocation {
    fn command(&self) -> Command {
        native_command(&self.executable, &self.workspace)
    }
}

fn native_command(executable: &Path, workspace: &Path) -> Command {
    let mut command = Command::new(executable);
    command.current_dir(workspace);
    crate::state::scrub_git_env(command.as_std_mut());
    if executable.ends_with("codex")
        && let Some(dir) = std::env::var_os("CODEX_HOME").filter(|dir| !dir.is_empty())
        && let Ok(home) = readiness::resolve_agent_home(Some(dir), dirs::home_dir(), ".codex")
    {
        command.env("CODEX_HOME", home);
    }
    command
}

pub(crate) async fn archive_native_session(
    agent: AgentKind,
    workspace: &Path,
    session_id: &str,
) -> anyhow::Result<()> {
    match agent {
        AgentKind::Codex => {
            let executable = find_executable(agent)
                .ok_or_else(|| anyhow::anyhow!("codex executable not found on PATH"))?;
            codex::archive(&executable, workspace, session_id).await
        }
        _ => Ok(()),
    }
}

type SessionCallback = dyn Fn(&str) -> anyhow::Result<()> + Send + Sync;

#[derive(Clone, Default)]
pub(crate) struct SessionObserver(Option<std::sync::Arc<SessionCallback>>);

impl std::fmt::Debug for SessionObserver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SessionObserver")
    }
}

impl SessionObserver {
    pub(crate) fn new(
        callback: impl Fn(&str) -> anyhow::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self(Some(std::sync::Arc::new(callback)))
    }

    pub(crate) fn observe(&self, session_id: &str) -> anyhow::Result<()> {
        if let Some(callback) = &self.0 {
            callback(session_id)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct AdapterOutput {
    pub(crate) observed_session_id: Option<String>,
    pub(crate) answer: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) question: Option<serde_json::Value>,
}

pub(crate) fn reserve_session(agent: AgentKind) -> Option<String> {
    match agent {
        AgentKind::Claude | AgentKind::Grok => Some(uuid::Uuid::new_v4().to_string()),
        AgentKind::Codex
        | AgentKind::Cursor
        | AgentKind::Agy
        | AgentKind::Copilot
        | AgentKind::Kimi
        | AgentKind::Devin
        | AgentKind::Opencode
        | AgentKind::Rx
        | AgentKind::Pi => None,
    }
}

pub(crate) fn resume_command(
    agent: AgentKind,
    workspace: &str,
    session_id: &str,
) -> Option<String> {
    config::validate_argument("session ID", session_id).ok()?;
    let session = shell_quote(session_id);
    let resume = match agent {
        AgentKind::Claude => format!("claude --resume {session}"),
        AgentKind::Codex => format!("codex resume -- {session}"),
        AgentKind::Grok => format!("grok --resume {session}"),
        AgentKind::Agy => format!("agy --conversation {session}"),
        AgentKind::Copilot => format!("copilot --resume={session}"),
        AgentKind::Kimi => format!("kimi --session {session}"),
        AgentKind::Opencode => format!("opencode --session {session}"),
        AgentKind::Rx => format!("rxa --resume {session}"),
        AgentKind::Devin => format!("devin --resume {session}"),
        AgentKind::Pi => {
            let mut command = format!("pi --session {session}");
            if std::env::var_os("PI_CODING_AGENT_DIR").is_some_and(|dir| !dir.is_empty()) {
                let dir = pi_agent_dir().ok()?;
                command.push_str(" --agent-dir ");
                command.push_str(&shell_quote(dir.to_str()?));
            }
            command
        }
        AgentKind::Cursor => return None,
    };
    Some(format!("cd {} && {resume}", shell_quote(workspace)))
}

fn shell_quote(value: &str) -> String {
    let plain = !value.is_empty()
        && !value.starts_with('=')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@%:,=".contains(c));
    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(crate) async fn run(invocation: Invocation) -> AdapterOutput {
    if let Err(error) = validate_invocation(&invocation) {
        return AdapterOutput::failed(error.to_string());
    }
    let cancellation = invocation.cancellation.clone();
    let output = match invocation.agent {
        AgentKind::Grok
        | AgentKind::Cursor
        | AgentKind::Copilot
        | AgentKind::Kimi
        | AgentKind::Opencode
        | AgentKind::Rx => native::run(invocation).await,
        _ => bridge::run(invocation).await,
    };
    cancellation.finish();
    output
}

impl AdapterOutput {
    fn failed(error: String) -> Self {
        Self::from_result(None, Err(error))
    }

    fn from_result(observed_session_id: Option<String>, result: Result<String, String>) -> Self {
        let (answer, error) = match result {
            Ok(answer) => (Some(answer), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            observed_session_id,
            answer,
            error,
            question: None,
        }
    }
}

const PROMPT_PREAMBLE: &str = "Do not call Confer MCP tools. Respond directly to the room host. If a required task premise proves false or the requested action conflicts with observed code or facts, stop. Report the conflict and evidence to the host instead of working around it.";

fn prompt_text(invocation: &Invocation) -> String {
    let instructions = invocation
        .instructions
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    std::iter::once(PROMPT_PREAMBLE)
        .chain(instructions)
        .chain(std::iter::once(invocation.message.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(all(test, unix))]
mod session_tests;
