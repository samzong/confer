use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use mcpup::{
    Catalog, Context, DetectOptions, HostSelector, HostState, InstallOptions, Outcome,
    PromptPolicy, Server, detect_hosts, install_server, uninstall_server,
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
    let catalog = Catalog::load().context("failed to load the mcpup host catalog")?;
    let ctx = Context::from_process().context("failed to read the process environment")?;
    let hosts = resolve_hosts(&catalog, agents)?;
    let server = match &action {
        HostAction::Install { bin } => {
            Server::new(SERVER_NAME, bin.clone()).with_args(vec![SERVER_ARG.into()])
        }
        HostAction::Uninstall => Server::new(SERVER_NAME, DEFAULT_BIN),
    };
    let options = match &action {
        HostAction::Install { .. } => InstallOptions::new(server, hosts).with_dry_run(dry_run),
        HostAction::Uninstall => InstallOptions::new(server, hosts)
            .with_dry_run(dry_run)
            .with_prompt(PromptPolicy::Never),
    };
    let report = match &action {
        HostAction::Install { .. } => install_server(&catalog, &ctx, &options),
        HostAction::Uninstall => uninstall_server(&catalog, &ctx, &options),
    }?;
    let discover = agents.is_empty() || agents.iter().any(|agent| agent.trim() == "*");
    if discover {
        let detections = detect_hosts(
            &catalog,
            &ctx,
            &DetectOptions {
                server_name: SERVER_NAME.into(),
                hosts: HostSelector::Auto,
            },
        )?;
        let detected: std::collections::BTreeSet<_> = detections
            .into_iter()
            .filter(|detection| detection.state != HostState::Missing)
            .map(|detection| detection.host)
            .collect();
        for host in &catalog.hosts {
            if !detected.contains(&host.id) {
                eprintln!("skipped {}: executable is not on PATH", host.id);
            }
        }
    }
    let mut changed = 0usize;
    let mut errors = Vec::new();
    for outcome in &report.results {
        match outcome.outcome {
            Outcome::Error => errors.push(format!(
                "{}: {}",
                outcome.host,
                outcome.message.as_deref().unwrap_or("failed")
            )),
            Outcome::Canceled => {}
            _ => changed += 1,
        }
    }
    for message in &report.messages {
        if message.starts_with("error ") {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
    }
    if changed == 0 && errors.is_empty() && report.results.is_empty() {
        bail!(
            "no supported MCP hosts found on PATH ({})",
            crate::install_host::supported_host_ids()
        );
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

fn resolve_hosts(catalog: &Catalog, agents: &[String]) -> Result<HostSelector> {
    if agents.is_empty() || agents.iter().any(|agent| agent.trim() == "*") {
        return Ok(HostSelector::Auto);
    }
    let mut names = Vec::new();
    for agent in agents {
        let name = normalize_host(agent)?;
        if !names.contains(&name) {
            names.push(name);
        }
    }
    catalog.resolve_selection(&names)?;
    Ok(HostSelector::Explicit(names))
}

fn normalize_host(agent: &str) -> Result<String> {
    let trimmed = agent.trim().to_ascii_lowercase();
    let candidate = crate::install_host::InstallHost::parse(agent)
        .map(|host| host.id().to_string())
        .unwrap_or_else(|| trimmed.clone());
    let catalog = Catalog::load().context("failed to load the mcpup host catalog")?;
    if let Some(host) = catalog.host_by_name(&candidate) {
        return Ok(host.id.clone());
    }
    bail!(
        "unknown MCP host '{}'; supported hosts: {}",
        trimmed,
        crate::install_host::supported_host_ids()
    );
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
        crate::install_host::supported_host_ids()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_resolve_to_mcpup_host_ids() {
        for (input, expected) in [
            ("claude-code", "claude"),
            ("antigravity", "agy"),
            ("gemini", "agy"),
            ("kimi-code", "kimi"),
            ("copilot-cli", "copilot"),
            ("devin-cli", "devin"),
            ("cursor-agent", "cursor-agent"),
            ("cursor", "cursor-agent"),
            ("qwen-code", "qwen"),
            ("factory-droid", "droid"),
            ("kiro-cli", "kiro"),
            ("rx", "rx"),
            ("rxa", "rx"),
            ("opencode", "opencode"),
            ("pi", "pi"),
        ] {
            assert_eq!(
                normalize_host(input).unwrap().as_str(),
                expected,
                "alias {input}"
            );
        }
    }

    #[test]
    fn unknown_host_fails_with_supported_list() {
        let error = normalize_host("not-a-host").unwrap_err().to_string();
        assert!(error.contains("unknown MCP host 'not-a-host'"), "{error}");
        assert!(error.contains("claude"), "{error}");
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

    #[test]
    fn cli_host_registration_uses_native_command_shape() {
        let catalog = Catalog::load().unwrap();
        let claude = catalog.host_by_name("claude").unwrap();
        assert!(claude.cli.is_some());
        let add = &claude.cli.as_ref().unwrap().add;
        assert!(
            add.contains(&"{name}".to_string())
                && add.contains(&"--".to_string())
                && add.first().is_some_and(|part| part == "mcp"),
            "claude add template: {add:?}"
        );
    }

    #[test]
    fn config_host_without_cli_registers_directly() {
        let catalog = Catalog::load().unwrap();
        let cursor = catalog.host_by_name("cursor-agent").unwrap();
        assert!(cursor.cli.is_none());
        assert!(cursor.writable_source().is_some());
        assert_eq!(normalize_host("cursor").unwrap(), "cursor-agent");
    }
}
