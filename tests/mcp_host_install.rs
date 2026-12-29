use std::{path::Path, process::Command};

use serde_json::{Value, json};

fn run(home: &Path, args: &[&str]) -> std::process::Output {
    run_with_env(home, args, &[])
}

fn run_with_env(home: &Path, args: &[&str], variables: &[(&str, &str)]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_confer"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home.join("AppData/Roaming"))
        .env("XDG_CONFIG_HOME", home.join("xdg"))
        .env("PATH", home.join("bin"))
        .envs(variables.iter().copied())
        .current_dir(home)
        .output()
        .unwrap()
}

fn success(output: std::process::Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[cfg(unix)]
fn write_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn opencode_copilot_devin_cursor_kimi_and_agy_file_contracts() {
    let dir = tempfile::tempdir().unwrap();
    let opencode_path = dir.path().join("xdg/opencode/opencode.json");
    std::fs::create_dir_all(opencode_path.parent().unwrap()).unwrap();
    let original = json!({
        "model": "opencode/big-pickle",
        "permission": {"bash": "ask"},
        "mcp": {
            "other": {"type": "remote", "url": "https://example.com/mcp"},
            "confer": {"type": "local", "command": ["old"], "enabled": false, "environment": {"A": "B"}}
        }
    });
    std::fs::write(&opencode_path, original.to_string()).unwrap();
    for bin in ["confer", "custom-confer"] {
        success(run(
            dir.path(),
            &["mcp", "install", "--agent", "opencode", "--bin", bin],
        ));
        let config = read(&opencode_path);
        assert_eq!(config["model"], original["model"]);
        assert_eq!(config["permission"], original["permission"]);
        assert_eq!(config["mcp"]["other"], original["mcp"]["other"]);
        assert_eq!(config["mcp"]["confer"]["type"], "local");
        assert_eq!(config["mcp"]["confer"]["command"], json!([bin, "mcp"]));
        assert_eq!(config["mcp"]["confer"]["enabled"], true);
        assert_eq!(
            config["mcp"]["confer"]["environment"],
            original["mcp"]["confer"]["environment"]
        );
        assert!(config.get("mcpServers").is_none());
    }
    success(run(
        dir.path(),
        &["mcp", "uninstall", "--agent", "opencode"],
    ));
    let after = read(&opencode_path);
    assert!(after["mcp"].get("confer").is_none());
    assert_eq!(after["mcp"]["other"], original["mcp"]["other"]);

    for body in [
        r#"{"mcp":{"confer":{"type":"remote","url":"https://example.com/mcp"}}}"#,
        r#"{"mcp":[]}"#,
        r#"{"mcp":{"confer":false}}"#,
        "invalid",
    ] {
        std::fs::write(&opencode_path, body).unwrap();
        assert!(
            !run(dir.path(), &["mcp", "install", "--agent", "opencode"])
                .status
                .success()
        );
        assert_eq!(std::fs::read_to_string(&opencode_path).unwrap(), body);
    }

    std::fs::write(&opencode_path, "{}").unwrap();
    let jsonc = dir.path().join("xdg/opencode/opencode.jsonc");
    std::fs::write(&jsonc, "{}").unwrap();
    assert!(
        !run(dir.path(), &["mcp", "install", "--agent", "opencode"])
            .status
            .success()
    );
    std::fs::remove_file(&jsonc).unwrap();
    assert!(
        !run_with_env(
            dir.path(),
            &["mcp", "install", "--agent", "opencode"],
            &[("OPENCODE_CONFIG", "/tmp/layered.json")],
        )
        .status
        .success()
    );

    let cursor_path = dir.path().join(".cursor/mcp.json");
    std::fs::create_dir_all(cursor_path.parent().unwrap()).unwrap();
    std::fs::write(&cursor_path, " \n").unwrap();
    success(run(dir.path(), &["mcp", "install", "--agent", "cursor"]));
    assert_eq!(
        read(&cursor_path)["mcpServers"]["confer"]["command"],
        "confer"
    );
    success(run(dir.path(), &["mcp", "uninstall", "--agent", "cursor"]));
    assert!(read(&cursor_path)["mcpServers"].get("confer").is_none());

    let copilot_home = dir.path().join("custom-copilot");
    success(run_with_env(
        dir.path(),
        &["mcp", "install", "--agent", "copilot"],
        &[("COPILOT_HOME", copilot_home.to_str().unwrap())],
    ));
    let copilot = read(&copilot_home.join("mcp-config.json"));
    assert_eq!(copilot["mcpServers"]["confer"]["type"], "local");
    assert_eq!(copilot["mcpServers"]["confer"]["tools"], json!(["*"]));

    success(run(dir.path(), &["mcp", "install", "--agent", "devin"]));
    let devin = read(&dir.path().join("xdg/devin/mcp_config.json"));
    assert_eq!(devin["mcpServers"]["confer"]["transport"], "stdio");

    success(run(dir.path(), &["mcp", "install", "--agent", "agy"]));
    let agy = read(&dir.path().join(".gemini/config/mcp_config.json"));
    assert_eq!(agy["mcpServers"]["confer"]["type"], "stdio");

    assert!(
        !run_with_env(
            dir.path(),
            &["mcp", "install", "--agent", "qwen"],
            &[("QWEN_HOME", "relative-qwen")],
        )
        .status
        .success()
    );
    assert!(!dir.path().join("relative-qwen").exists());
}

#[cfg(unix)]
#[test]
fn auto_discovery_uses_path_only_for_supported_hosts_and_reports_accurate_skips() {
    let dir = tempfile::tempdir().unwrap();
    for leftover in [
        ".claude",
        ".codex",
        ".grok",
        ".hermes",
        "xdg/amp",
        ".junie",
        ".cursor",
        ".gemini/antigravity",
    ] {
        std::fs::create_dir_all(dir.path().join(leftover)).unwrap();
    }
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let hermes_marker = dir.path().join("hermes-ran");
    write_executable(
        &bin.join("hermes"),
        &format!("#!/bin/sh\necho ran > '{}'\n", hermes_marker.display()),
    );
    for name in ["rx", "agent", "kimi"] {
        write_executable(&bin.join(name), "#!/bin/sh\nexit 0\n");
    }

    let dry = run(dir.path(), &["mcp", "install", "--dry-run"]);
    assert!(dry.status.success(), "{dry:?}");
    let dry_out = String::from_utf8_lossy(&dry.stdout);
    let dry_err = String::from_utf8_lossy(&dry.stderr);
    assert!(dry_out.contains("would install cursor-agent"), "{dry_out}");
    assert!(dry_out.contains("would install kimi"), "{dry_out}");
    assert!(!dry_err.contains("skipped cursor:"), "{dry_err}");
    assert!(!dry_err.contains("skipped kimi:"), "{dry_err}");
    assert!(
        !dry_err.contains("hermes") && !dry_err.contains("amp"),
        "{dry_err}"
    );
    assert!(dry_err.contains("skipped claude:"), "{dry_err}");
    assert!(!hermes_marker.exists());

    success(run(dir.path(), &["mcp", "install"]));
    assert!(!hermes_marker.exists());
    assert_eq!(
        read(&dir.path().join(".cursor/mcp.json"))["mcpServers"]["confer"]["command"],
        "confer"
    );
    assert_eq!(
        read(&dir.path().join(".kimi-code/mcp.json"))["mcpServers"]["confer"]["command"],
        "confer"
    );
    for untouched in [
        ".rx/mcp.json",
        "xdg/amp/settings.json",
        ".junie/mcp/mcp.json",
        ".gemini/config/mcp_config.json",
    ] {
        assert!(!dir.path().join(untouched).exists(), "{untouched}");
    }

    let uninstalled = run(dir.path(), &["mcp", "uninstall"]);
    assert!(uninstalled.status.success(), "{uninstalled:?}");
    let un_err = String::from_utf8_lossy(&uninstalled.stderr);
    assert!(!un_err.contains("skipped cursor:"), "{un_err}");
    assert!(!un_err.contains("skipped kimi:"), "{un_err}");
    assert!(
        read(&dir.path().join(".cursor/mcp.json"))["mcpServers"]
            .get("confer")
            .is_none()
    );
    assert!(
        read(&dir.path().join(".kimi-code/mcp.json"))["mcpServers"]
            .get("confer")
            .is_none()
    );

    for action in ["install", "uninstall"] {
        let out = run(
            dir.path(),
            &["mcp", action, "--agent", "*", "--agent", "typo"],
        );
        assert!(!out.status.success());
    }

    for invalid in ["hermes", "amp", "junie"] {
        let out = run(dir.path(), &["mcp", "install", "--agent", invalid]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("unknown MCP host"));
    }
}

#[cfg(unix)]
#[test]
fn native_cli_hosts_execute_expected_commands_and_avoid_duplicate_error_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.path().join("cli.log");
    let claude_state = dir.path().join("claude-exists");
    write_executable(
        &bin.join("claude"),
        &format!(
            "#!/bin/sh\necho \"claude $*\" >> '{}'\nif [ \"$MOCK_FAIL\" = \"1\" ]; then exit 1; fi\nif [ \"$2\" = \"add\" ]; then\n  if [ -f '{}' ]; then echo 'already exists' >&2; exit 1; fi\n  : > '{}'\nelif [ \"$2\" = \"remove\" ]; then\n  /bin/rm -f '{}'\nfi\n",
            log.display(),
            claude_state.display(),
            claude_state.display(),
            claude_state.display(),
        ),
    );
    for name in ["codex", "grok", "agy"] {
        write_executable(
            &bin.join(name),
            &format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", log.display()),
        );
    }

    success(run(dir.path(), &["mcp", "install"]));
    success(run(dir.path(), &["mcp", "install", "--agent", "claude"]));
    success(run(dir.path(), &["mcp", "uninstall"]));

    let recorded = std::fs::read_to_string(&log).unwrap();
    for expected in [
        "claude mcp add --scope user confer -- confer mcp",
        "claude mcp remove confer --scope user",
        "codex mcp add confer -- confer mcp",
        "grok mcp add --scope user confer -- confer mcp",
        "agy mcp add confer -- confer mcp",
    ] {
        assert!(recorded.contains(expected), "{recorded}");
    }

    let failed = run_with_env(
        dir.path(),
        &["mcp", "install", "--agent", "claude"],
        &[("MOCK_FAIL", "1")],
    );
    assert!(!failed.status.success());
    let err = String::from_utf8_lossy(&failed.stderr);
    assert!(err.contains("claude: add failed"), "{err}");
    assert!(!err.contains("claude: claude:"), "{err}");
}
