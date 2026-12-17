use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

struct Host(Child, BufReader<ChildStdout>);

impl Host {
    fn new(home: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_confer"))
            .arg("mcp")
            .env_clear()
            .env("HOME", home)
            .env("PATH", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        let mut host = Self(child, BufReader::new(output));
        host.rpc("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
        writeln!(
            host.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        host
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        writeln!(
            self.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
        )
        .unwrap();
        for line in (&mut self.1).lines() {
            let response: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if response["id"] == 1 {
                assert!(response["error"].is_null(), "{response}");
                return response["result"].clone();
            }
        }
        panic!("MCP closed its output")
    }
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))["structuredContent"].take()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        self.0.wait().unwrap();
    }
}

fn command(home: &Path, name: &str, script: &str) {
    let path = home.join(name);
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn new_models_inherit_user_choices_across_hosts_without_silent_substitution() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut one = Host::new(home);
    let mut two = Host::new(home);
    one.call(
        "model_preferences",
        json!({"action":"set","model":"Aurora","prefer":["opencode:pool"]}),
    );
    command(
        home,
        "opencode",
        "echo pool/aurora-9-zinc; echo pool/aurora-10-zinc; echo other/aurora-10-zinc",
    );
    let pick = json!({"model":"Zinc"});
    assert_eq!(
        two.call("resolve_model", pick.clone())["selected"]["model"],
        "pool/aurora-10-zinc"
    );
    assert_eq!(
        two.call("resolve_model", json!({"model":"Zinc 9"}))["selected"]["model"],
        "pool/aurora-9-zinc"
    );
    one.call(
        "model_preferences",
        json!({"action":"set","model":"zinc","prefer":["opencode:other"]}),
    );
    one.call("model_preferences",json!({"action":"set","model":"aurora","prefer":["opencode:pool"],"until":"2099-01-01T00:00:00Z"}));
    assert_eq!(
        two.call("resolve_model", pick.clone())["route"],
        "opencode:pool"
    );
    assert_eq!(
        two.call(
            "resolve_model",
            json!({"model":"zinc","agent":"opencode:other"})
        )["route"],
        "opencode:other"
    );
    one.call(
        "model_preferences",
        json!({"action":"clear","model":"aurora","temporary_only":true}),
    );
    assert_eq!(
        two.call("resolve_model", pick.clone())["route"],
        "opencode:other"
    );
    one.call(
        "model_preferences",
        json!({"action":"set","model":"zinc 10","prefer":["opencode:other"]}),
    );
    command(
        home,
        "opencode",
        "echo pool/aurora-10-zinc; echo other/aurora-9-zinc",
    );
    one.call(
        "model_preferences",
        json!({"action":"set","model":"aurora 10","prefer":["opencode:pool"]}),
    );
    assert_eq!(
        two.call("resolve_model", json!({"model":"zinc","agent":"opencode"}))["reason"],
        "ambiguous_route"
    );
    let result = two.call("resolve_model", pick);
    assert_eq!(result["reason"], "preferred_route_unavailable");
    assert!(result["selected"].is_null());

    command(
        home,
        "opencode",
        "echo pool/nebula-10-aurora-zinc; echo other/nebula-10-aurora-zinc",
    );
    one.call(
        "model_preferences",
        json!({"action":"set","model":"nebula","prefer":["opencode:other"]}),
    );
    let full = json!({"model":"nebula-10-aurora-zinc"});
    assert_eq!(
        two.call("resolve_model", full.clone())["route"],
        "opencode:other"
    );
    one.call(
        "model_preferences",
        json!({"action":"set","model":"aurora-zinc","prefer":["opencode:pool"]}),
    );
    assert_eq!(two.call("resolve_model", full)["route"], "opencode:pool");
}

#[test]
fn quota_is_opt_in_and_only_enabled_windows_can_block_selection() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
    fs::write(home.join(".gemini/antigravity-cli/settings.json"), "{}").unwrap();
    command(
        home,
        "agy",
        r#"
case "$1" in
models) printf 'aurora-3-zinc-high\tAurora 3 Zinc (High)\n';;
usage) : > probed
echo '{"command":{"data":{"groups":[{"description":"Aurora 3 Zinc","buckets":[{"remaining_fraction":0,"reset_time":"2099-01-01T00:00:00Z"},{"remaining_fraction":0,"reset_time":"2099-02-01T00:00:00Z","disabled":true}]}]}}}';;
*) exit 1;;
esac"#,
    );
    let mut host = Host::new(home);
    let mut args = json!({"model":"zinc","agent":"agy","reasoning_effort":"high"});
    assert_eq!(
        host.call("resolve_model", args.clone())["selected"],
        json!({"agent":"agy","model":"aurora-3-zinc-high"})
    );
    assert!(!home.join("probed").exists());
    args["include_quota"] = json!(true);
    let result = host.call("resolve_model", args);
    assert!(home.join("probed").exists());
    assert_eq!(result["reason"], "quota_exhausted");
    assert_eq!(
        result["alternatives"][0]["quota"]["reset_at"],
        "2099-01-01T00:00:00Z"
    );
    assert!(result["selected"].is_null());
}
