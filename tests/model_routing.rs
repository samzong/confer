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
        json!({"action":"clear","model":"aurora","temporary_only":true,"prefer":[]}),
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
fn preference_defaults_depend_on_the_action() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::new(dir.path());
    for prefer in [json!([]), Value::Null] {
        for action in ["list", "clear", "set"] {
            let args = json!({"action":action,"prefer":prefer,"model":"aurora"});
            let result = host.rpc(
                "tools/call",
                json!({"name":"model_preferences","arguments":args}),
            );
            assert_eq!(result["isError"] == true, action == "set", "{result}");
        }
    }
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
models) printf 'aurora-3-zinc-high\tZinc (High)\naurora-3-zinc-low\tZinc (Low)\n';;
usage) : > probed
echo '{"command":{"data":{"groups":[{"description":"Zinc","buckets":[{"remaining_fraction":0,"reset_time":"2099-01-01T00:00:00Z"},{"remaining_fraction":0,"reset_time":"2099-02-01T00:00:00Z","disabled":true}]}]}}}';;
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

#[test]
fn discovery_includes_variants_that_need_an_explicit_request() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    command(
        home,
        "opencode",
        "echo pool/aurora-5.4; echo pool/aurora-5.4-fast; echo pool/aurora-5-2025-08-07",
    );
    let mut host = Host::new(home);
    for (query, count) in [("aurora", 3), ("5.4", 2)] {
        let data = host.call("list_models", json!({"query":query}));
        assert_eq!(data["models"].as_array().unwrap().len(), count);
    }
    for (name, id) in [
        ("aurora", "pool/aurora-5.4"),
        ("aurora-5-2025-08-07", "pool/aurora-5-2025-08-07"),
    ] {
        let data = host.call("resolve_model", json!({"model":name,"agent":"opencode"}));
        assert_eq!(data["selected"]["model"], id);
    }
}

#[test]
fn explicit_effort_keeps_route_priority_across_catalog_formats() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
    fs::write(home.join(".gemini/antigravity-cli/settings.json"), "{}").unwrap();
    command(home, "agy", r#"printf 'aurora-3-zinc-high\tZinc (High)\n'"#);
    command(home, "opencode", "echo pool/aurora-zinc-3-high");
    let mut host = Host::new(home);
    for order in [["agy", "opencode"], ["opencode", "agy"]] {
        host.call(
            "model_preferences",
            json!({"action":"set","model":"aurora","prefer":order}),
        );
        for model in ["aurora-3-zinc-high", "zinc-3-high", "aurora-zinc-3-high"] {
            let data = host.call("resolve_model", json!({"model":model}));
            assert_eq!(data["selected"]["agent"], order[0]);
            assert_eq!(data["alternatives"].as_array().unwrap().len(), 2);
        }
    }
}

#[test]
fn effort_disambiguates_ids_within_one_route() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join(".cursor")).unwrap();
    fs::write(home.join(".cursor/cli-config.json"), "{}").unwrap();
    command(
        home,
        "cursor-agent",
        "echo 'aurora-3 - base'; echo 'aurora-3-high - high'",
    );
    let mut host = Host::new(home);
    let mut args = json!({"model":"aurora-3","agent":"cursor"});
    assert_eq!(
        host.call("resolve_model", args.clone())["selected"]["model"],
        "aurora-3"
    );
    args["reasoning_effort"] = json!("high");
    assert_eq!(
        host.call("resolve_model", args.clone())["selected"],
        json!({"agent":"cursor","model":"aurora-3-high"})
    );
    args["model"] = json!("aurora-3-high");
    args["reasoning_effort"] = json!("low");
    assert!(host.call("resolve_model", args)["selected"].is_null());
}

#[test]
fn native_alias_survives_short_ids_and_version_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join(".claude.json"), "{}").unwrap();
    command(home, "claude", "echo \"--model <model> ('zinc')\"");
    command(home, "opencode", "echo pool/zinc-4.6");
    let mut host = Host::new(home);
    let query = json!({"model":"zinc"});
    assert_eq!(
        host.call("resolve_model", query.clone())["selected"]["model"],
        "zinc"
    );
    command(home, "opencode", "echo pool/claude-zinc-4.6");
    host.call(
        "model_preferences",
        json!({"action":"set","model":"zinc 4.6","prefer":["claude","opencode"]}),
    );
    assert_eq!(
        host.call("resolve_model", query)["selected"],
        json!({"agent":"claude","model":"claude-zinc-4-6"})
    );
}

#[test]
fn role_presets_share_across_hosts_and_expand_into_seats() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let workspace = home.join("repo");
    fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
    fs::write(home.join(".gemini/antigravity-cli/settings.json"), "{}").unwrap();
    fs::create_dir_all(&workspace).unwrap();
    command(
        home,
        "agy",
        r#"printf 'aurora-3-zinc-high\tAurora Zinc (High)\naurora-3-zinc-low\tAurora Zinc (Low)\n'"#,
    );
    command(home, "opencode", "echo pool/aurora-3-zinc");
    let mut one = Host::new(home);
    let mut two = Host::new(home);

    for bad in [
        json!({"action":"set","name":"*","instructions":"No"}),
        json!({"action":"set","name":"empty"}),
        json!({"action":"set","name":"effort-only","reasoning_effort":"high","instructions":"No"}),
        json!({"action":"set","name":"bad-effort","agent":"opencode","reasoning_effort":"-flag"}),
        json!({"action":"set","name":"big-model","agent":"opencode","model":"a".repeat(385)}),
        json!({"action":"list","agent":"agy"}),
        json!({"action":"clear","name":" * "}),
    ] {
        let res = one.rpc("tools/call", json!({"name":"roles","arguments":bad}));
        assert_eq!(res["isError"], true, "{res}");
    }
    assert!(!home.join(".config/confer").exists());

    one.call(
        "model_preferences",
        json!({"action":"set","model":"aurora","prefer":["agy"]}),
    );
    one.call(
        "roles",
        json!({
            "action":"set",
            "name":"Reviewer",
            "model":"zinc",
            "reasoning_effort":"high",
            "instructions":"Keep the workspace read-only."
        }),
    );
    one.call(
        "roles",
        json!({"action":"set","name":"architect","instructions":"Challenge assumptions."}),
    );
    assert_eq!(
        two.call("roles", json!({"action":"list"}))["roles"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let low = two.call(
        "resolve_model",
        json!({"model":"zinc","agent":"agy","reasoning_effort":"low"}),
    )["selected"]
        .clone();
    let created = two.call(
        "create_room",
        json!({
            "workspace": workspace,
            "host_agent": "agy",
            "seats": [
                {"role":" Reviewer ","instructions":"Focus on src/mcp."},
                {"role":"reviewer","agent":"opencode"},
                {"role":"reviewer","agent":low["agent"],"model":low["model"]}
            ]
        }),
    );
    assert!(created["error"].is_null(), "{created}");
    let room_id = created["room"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["room"]["seats"][0]["name"], "reviewer");
    assert_eq!(created["room"]["seats"][0]["agent"], "agy");
    assert_eq!(created["room"]["seats"][0]["model"], "aurora-3-zinc-high");
    assert_eq!(created["room"]["seats"][1]["name"], "reviewer-2");
    assert_eq!(created["room"]["seats"][1]["agent"], "opencode");
    assert!(created["room"]["seats"][1]["model"].is_null());
    assert!(created["room"]["seats"][1]["reasoning_effort"].is_null());
    assert_eq!(created["room"]["seats"][2]["name"], "reviewer-3");
    assert_eq!(created["room"]["seats"][2]["agent"], "agy");
    assert_eq!(created["room"]["seats"][2]["model"], "aurora-3-zinc-low");
    assert!(created["room"]["seats"][2]["reasoning_effort"].is_null());

    let missing = two.rpc(
        "tools/call",
        json!({
            "name":"add_seat",
            "arguments":{"workspace":workspace,"room_id":room_id,"seat":{"role":"missing"}}
        }),
    );
    assert_eq!(missing["isError"], true, "{missing}");

    let added = two.call(
        "add_seat",
        json!({"workspace":workspace,"room_id":room_id,"seat":{"role":"architect"}}),
    );
    assert_eq!(added["room"]["seats"][3]["name"], "architect");
    assert_eq!(added["room"]["seats"][3]["agent"], "opencode");

    let stored: Value =
        serde_json::from_slice(&fs::read(home.join(".local/state/confer/rooms.json")).unwrap())
            .unwrap();
    assert_eq!(
        stored["rooms"][0]["seats"][0]["instructions"],
        "Keep the workspace read-only.\n\nFocus on src/mcp."
    );
    assert_eq!(
        stored["rooms"][0]["seats"][3]["instructions"],
        "Challenge assumptions."
    );

    one.call("roles", json!({"action":"clear","name":"*"}));
    assert_eq!(
        two.call("roles", json!({"action":"list"}))["roles"],
        json!([])
    );
}
