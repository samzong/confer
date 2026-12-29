use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use mcpup::{
    Catalog, Context, HostSelector, InstallOptions, Outcome, PromptPolicy, Server, install_server,
    uninstall_server,
};

use crate::{
    install_host::{InstallHost, supported_host_ids},
    types::AgentKind,
};

const SERVER_NAME: &str = "confer";
const DEFAULT_BIN: &str = "confer";
const SERVER_ARG: &str = "mcp";

pub(crate) fn install(agents: &[String], dry_run: bool, bin: Option<PathBuf>) -> Result<()> {
    let bin = resolve_bin(bin)?;
    run_hosts(agents, dry_run, HostAction::Install { bin })
}

pub(crate) fn uninstall(agents: &[String], dry_run: bool) -> Result<()> {
    run_hosts(agents, dry_run, HostAction::Uninstall)
}

enum HostAction {
    Install { bin: String },
    Uninstall,
}

fn run_hosts(agents: &[String], dry_run: bool, action: HostAction) -> Result<()> {
    let (selected, skipped) = resolve_hosts(agents)?;
    for host in skipped {
        eprintln!("skipped {}: executable is not on PATH", host.id());
    }
    if selected.is_empty() {
        bail!(
            "no supported MCP hosts found on PATH ({})",
            supported_host_ids()
        );
    }
    let catalog = load_catalog()?;
    let ctx = Context::from_process().context("failed to read the process environment")?;
    let names = selected
        .iter()
        .map(|&host| mcpup_host_id(host).to_string())
        .collect();
    let server = match &action {
        HostAction::Install { bin } => {
            Server::new(SERVER_NAME, bin.clone()).with_args(vec![SERVER_ARG.into()])
        }
        HostAction::Uninstall => Server::new(SERVER_NAME, DEFAULT_BIN),
    };
    let options = InstallOptions::new(server, HostSelector::Explicit(names))
        .with_dry_run(dry_run)
        .with_prompt(PromptPolicy::Never);
    let report = match &action {
        HostAction::Install { .. } => install_server(&catalog, &ctx, &options),
        HostAction::Uninstall => uninstall_server(&catalog, &ctx, &options),
    }?;
    let mut changed = 0usize;
    let mut errors = Vec::new();
    for outcome in &report.results {
        match outcome.outcome {
            Outcome::Error => errors.push(format_outcome_error(
                &outcome.host,
                outcome.message.as_deref(),
            )),
            _ if outcome.changed && !dry_run => changed += 1,
            _ => {}
        }
    }
    for message in &report.messages {
        if message.starts_with("error ") {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        let detail = errors.join("; ");
        if changed == 0 {
            bail!("failed to update Confer MCP: {detail}");
        }
        bail!("updated some hosts, but failed: {detail}")
    }
}

fn load_catalog() -> Result<Catalog> {
    let mut catalog = Catalog::load().context("failed to load the mcpup host catalog")?;
    let supported: Vec<&'static str> = InstallHost::all().into_iter().map(mcpup_host_id).collect();
    catalog
        .hosts
        .retain(|host| supported.contains(&host.id.as_str()));
    Ok(catalog)
}

fn mcpup_host_id(host: InstallHost) -> &'static str {
    match host {
        InstallHost::Agent(AgentKind::Cursor) => "cursor-agent",
        _ => host.id(),
    }
}

fn resolve_hosts(agents: &[String]) -> Result<(Vec<InstallHost>, Vec<InstallHost>)> {
    if agents.is_empty() || agents.iter().any(|agent| agent.trim() == "*") {
        if agents.len() > 1 {
            bail!("Use --agent '*' alone.");
        }
        let mut selected = Vec::new();
        let mut skipped = Vec::new();
        for host in InstallHost::all() {
            if host.program().is_some() {
                selected.push(host);
            } else {
                skipped.push(host);
            }
        }
        return Ok((selected, skipped));
    }
    let mut selected = Vec::new();
    for agent in agents {
        let host = InstallHost::parse(agent).with_context(|| {
            format!(
                "unknown MCP host '{}'; supported hosts: {}",
                agent.trim(),
                supported_host_ids()
            )
        })?;
        if !selected.contains(&host) {
            selected.push(host);
        }
    }
    Ok((selected, Vec::new()))
}

fn format_outcome_error(host: &str, message: Option<&str>) -> String {
    let detail = message.unwrap_or("failed");
    if detail
        .strip_prefix(host)
        .is_some_and(|rest| rest.starts_with(": "))
    {
        detail.to_string()
    } else {
        format!("{host}: {detail}")
    }
}

fn resolve_bin(bin: Option<PathBuf>) -> Result<String> {
    let Some(path) = bin else {
        return Ok(DEFAULT_BIN.into());
    };
    if path.as_os_str().is_empty() {
        bail!("--bin must not be empty");
    }
    if !path.is_absolute() && path.components().count() == 1 {
        return Ok(path.to_string_lossy().into_owned());
    }
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .context("failed to resolve current directory for --bin")?
            .join(path)
    };
    if !path.is_file() {
        bail!("--bin {} is not a file", path.display());
    }
    Ok(path.to_string_lossy().into_owned())
}

pub(crate) fn host_help() -> String {
    format!(
        "Target host: {}. Repeat for multiple hosts. Use '*' for all installed CLIs.",
        supported_host_ids()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_resolve_to_supported_mcpup_host_ids() {
        let catalog = load_catalog().unwrap();
        assert_eq!(catalog.hosts.len(), InstallHost::all().len());
        for (input, expected) in [
            ("claude-code", "claude"),
            ("antigravity", "agy"),
            ("antigravity-cli", "agy"),
            ("gemini", "agy"),
            ("gemini-cli", "gemini-cli"),
            ("kimi-code", "kimi"),
            ("copilot-cli", "copilot"),
            ("github-copilot", "copilot"),
            ("devin-cli", "devin"),
            ("cursor-agent", "cursor-agent"),
            ("cursor", "cursor-agent"),
            ("agent", "cursor-agent"),
            ("qwen-code", "qwen"),
            ("factory-droid", "droid"),
            ("qoder-cli", "qoder"),
            ("kiro-cli", "kiro"),
            ("rx", "rx"),
            ("rxa", "rx"),
            ("opencode", "opencode"),
            ("pi", "pi"),
        ] {
            let (hosts, skipped) = resolve_hosts(&[input.into()]).unwrap();
            assert!(skipped.is_empty());
            assert_eq!(hosts.len(), 1);
            let id = mcpup_host_id(hosts[0]);
            assert_eq!(id, expected, "alias {input}");
            assert!(
                catalog.host_by_name(id).is_some(),
                "missing catalog host {id}"
            );
        }
    }

    #[test]
    fn unknown_and_out_of_contract_hosts_fail_with_supported_list() {
        for invalid in ["not-a-host", "hermes", "amp", "codebuddy", "crush", "junie"] {
            let error = resolve_hosts(&[invalid.into()]).unwrap_err().to_string();
            assert!(
                error.contains(&format!("unknown MCP host '{invalid}'")),
                "{error}"
            );
            assert!(error.contains("claude"), "{error}");
        }
    }

    #[test]
    fn bin_resolution_rejects_missing_files_and_empty_values() {
        assert_eq!(resolve_bin(None).unwrap(), "confer");
        assert!(resolve_bin(Some(PathBuf::new())).is_err());
        assert!(resolve_bin(Some("./missing-confer".into())).is_err());
        assert_eq!(
            resolve_bin(Some("confer-bin".into())).unwrap(),
            "confer-bin"
        );
        assert_eq!(resolve_bin(Some("/bin/sh".into())).unwrap(), "/bin/sh");
    }
}
