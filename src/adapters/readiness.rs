use crate::types::{AgentKind, Readiness};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub(crate) fn readiness() -> Vec<Readiness> {
    AgentKind::ALL.into_iter().map(check_readiness).collect()
}

pub(crate) fn check_readiness(agent: AgentKind) -> Readiness {
    let executable = super::find_executable(agent);
    let reason = match &executable {
        None => Some("executable not found on PATH"),
        Some(path)
            if agent == AgentKind::Rx
                && !super::rx::rx_agent_installed(path, dirs::home_dir().as_deref()) =>
        {
            Some("rx-agent is not installed; run rxa once in a terminal")
        }
        Some(_) if !has_local_auth_marker(agent) => {
            Some("local authentication state was not found")
        }
        _ => None,
    };
    Readiness {
        agent,
        locally_ready: reason.is_none(),
        executable: executable.map(|path| path.to_string_lossy().into_owned()),
        reason: reason.map(str::to_owned),
    }
}

pub(crate) fn find_executable(agent: AgentKind) -> Option<PathBuf> {
    find_executable_by_names(agent.binary_names())
}

pub(crate) fn find_executable_by_names(names: &[&str]) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    find_executable_in_paths(names, &paths)
}

pub(super) fn find_executable_in_paths(names: &[&str], paths: &std::ffi::OsStr) -> Option<PathBuf> {
    for directory in std::env::split_paths(paths) {
        for name in names {
            let candidate = directory.join(name);
            if executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
pub(super) fn executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .ok()
        .is_some_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
pub(super) fn executable_file(path: &Path) -> bool {
    path.is_file() || path.with_extension("exe").is_file()
}

#[cfg(not(any(unix, windows)))]
pub(super) fn executable_file(path: &Path) -> bool {
    path.is_file()
}

fn has_local_auth_marker(agent: AgentKind) -> bool {
    let env_ready = match agent {
        AgentKind::Claude => std::env::var_os("ANTHROPIC_API_KEY").is_some(),
        AgentKind::Codex => std::env::var_os("OPENAI_API_KEY").is_some(),
        AgentKind::Cursor => std::env::var_os("CURSOR_API_KEY").is_some(),
        AgentKind::Grok => std::env::var_os("XAI_API_KEY").is_some(),
        AgentKind::Agy | AgentKind::Kimi | AgentKind::Devin | AgentKind::Rx => false,
        AgentKind::Pi => return super::pi::locally_configured(),
        AgentKind::Opencode => true,
        AgentKind::Copilot => [
            "COPILOT_GITHUB_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "COPILOT_PROVIDER_BASE_URL",
        ]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty())),
    };
    if env_ready {
        return true;
    }
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    let markers: &[&str] = match agent {
        AgentKind::Claude => &[
            ".claude.json",
            ".claude/.credentials.json",
            ".claude/config.json",
        ],
        AgentKind::Codex => {
            return resolve_agent_home(std::env::var_os("CODEX_HOME"), Some(home), ".codex")
                .is_ok_and(|dir| dir.join("auth.json").is_file());
        }
        AgentKind::Cursor => &[".cursor/cli-config.json"],
        AgentKind::Grok => &[".grok/auth.json"],
        AgentKind::Agy => &[
            ".gemini/antigravity-cli/jetski_state.pbtxt",
            ".gemini/antigravity-cli/settings.json",
            ".gemini/antigravity-cli/installation_id",
        ],
        AgentKind::Copilot => return copilot_home(&home).join("config.json").is_file(),
        AgentKind::Kimi => {
            return resolve_kimi_home(std::env::var_os("KIMI_CODE_HOME"), Some(home))
                .is_ok_and(|home| kimi_home_has_auth(&home));
        }
        AgentKind::Devin => return devin_has_credentials(&home),
        AgentKind::Opencode | AgentKind::Pi => return true,
        AgentKind::Rx => return super::rx::rx_has_credentials(&home),
    };
    markers.iter().any(|marker| home.join(marker).is_file())
}

#[derive(serde::Deserialize)]
struct KimiConfig {
    #[serde(default)]
    providers: std::collections::BTreeMap<String, KimiProvider>,
}

#[derive(serde::Deserialize)]
struct KimiProvider {
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, toml::Value>,
}

impl KimiProvider {
    fn has_credential(&self) -> bool {
        if self.api_key.as_deref().is_some_and(|key| !key.is_empty()) {
            return true;
        }
        self.env.iter().any(|(name, value)| {
            name.ends_with("API_KEY") && value.as_str().is_some_and(|value| !value.is_empty())
        })
    }
}

pub(super) fn kimi_home_has_auth(kimi_home: &Path) -> bool {
    let credentials = kimi_home.join("credentials");
    if let Ok(entries) = std::fs::read_dir(&credentials) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|ext| ext == "json") {
                return true;
            }
        }
    }
    let Ok(config) = std::fs::read_to_string(kimi_home.join("config.toml")) else {
        return false;
    };
    let Ok(config) = toml::from_str::<KimiConfig>(&config) else {
        return false;
    };
    config.providers.values().any(KimiProvider::has_credential)
}

fn devin_has_credentials(home: &Path) -> bool {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    data.join("devin").join("credentials.toml").is_file()
}

fn copilot_home(home: &Path) -> PathBuf {
    std::env::var_os("COPILOT_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".copilot"))
}

pub(crate) fn resolve_kimi_home(
    kimi_code_home: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf> {
    resolve_agent_home(kimi_code_home, home, ".kimi-code")
}

pub(super) fn resolve_agent_home(
    override_dir: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
    default: &str,
) -> Result<PathBuf> {
    let home = home.context("cannot determine home directory");
    let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) else {
        return Ok(home?.join(default));
    };
    let path = PathBuf::from(dir);
    match path.strip_prefix("~") {
        Ok(relative) if relative.as_os_str().is_empty() => home,
        Ok(relative) => Ok(home?.join(relative)),
        Err(_) => Ok(std::path::absolute(path)?),
    }
}
