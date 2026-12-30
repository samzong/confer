use super::{
    identity::normalize,
    preferences::{Action, config_dir},
};
use crate::{
    adapters::{validate_argument, validate_seat_config},
    state::write_json_atomic,
    types::AgentKind,
};
use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::mcp) struct RolesArgs {
    action: Action,
    name: Option<String>,
    agent: Option<String>,
    model: Option<String>,
    reasoning_effort: Option<String>,
    instructions: Option<String>,
    pub full_output: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::mcp) struct Role {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

pub(super) fn path() -> Result<PathBuf> {
    Ok(config_dir()?.join("roles.json"))
}

pub(super) fn normalize_name(raw: &str) -> Result<String> {
    let name = raw.trim().to_ascii_lowercase();
    let mut chars = name.chars();
    let valid = name.len() <= 64
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    ensure!(
        valid,
        "Role name is not valid. Use 1 to 64 ASCII letters, digits, hyphens, or underscores, starting with a letter or digit."
    );
    Ok(name)
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn validate(role: &Role) -> Result<()> {
    ensure!(
        normalize_name(&role.name)? == role.name,
        "Role name must be canonical lowercase."
    );
    ensure!(
        role.agent.is_some() || role.model.is_some() || role.instructions.is_some(),
        "Set agent, model, or instructions for the role."
    );
    if let Some(instructions) = &role.instructions {
        ensure!(
            !instructions.trim().is_empty()
                && instructions.len() <= 16_384
                && !instructions.contains('\0'),
            "Role instructions must contain 1 to 16384 UTF-8 bytes without NUL characters."
        );
    }
    if let Some(model) = &role.model {
        validate_argument("model", model)?;
        ensure!(model.len() <= 384, "Specify a valid model name.");
    }
    if let Some(effort) = &role.reasoning_effort {
        validate_argument("reasoning_effort", effort)?;
        ensure!(
            effort.len() <= 64,
            "Specify a valid reasoning_effort value."
        );
    }
    if let Some(agent) = &role.agent {
        let kind = AgentKind::parse(agent).context("Unknown agent. Use a supported agent ID.")?;
        ensure!(kind.id() == agent, "Use the canonical agent ID.");
        validate_seat_config(
            kind,
            role.model.as_deref(),
            role.reasoning_effort.as_deref(),
        )?;
    } else if let Some(model) = &role.model {
        ensure!(!normalize(model).is_empty(), "Specify a valid model name.");
    } else {
        ensure!(
            role.reasoning_effort.is_none(),
            "Set agent or model when reasoning_effort is specified."
        );
    }
    Ok(())
}

const MAX_ROLES_BYTES: usize = 1_048_576;

pub(super) fn load(path: &Path) -> Result<Vec<Role>> {
    use std::io::Read;
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("Cannot read roles."),
    };
    let mut roles: Vec<Role> = serde_json::from_reader(file.take(MAX_ROLES_BYTES as u64))
        .map_err(|_| anyhow::anyhow!("Cannot parse roles. The file is unchanged."))?;
    for (index, role) in roles.iter().enumerate() {
        validate(role)?;
        ensure!(
            !roles[..index].iter().any(|prior| prior.name == role.name),
            "Duplicate role name in roles.json."
        );
    }
    roles.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(roles)
}

enum Mutation {
    Set(Role),
    ClearAll,
    ClearOne(String),
}

pub(super) fn apply(path: &Path, args: RolesArgs) -> Result<Vec<Role>> {
    if !matches!(args.action, Action::Set) {
        ensure!(
            args.agent.is_none()
                && args.model.is_none()
                && args.reasoning_effort.is_none()
                && args.instructions.is_none(),
            "Only set accepts agent, model, reasoning_effort, or instructions."
        );
    }
    if matches!(args.action, Action::List) {
        let filter = args
            .name
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(normalize_name)
            .transpose()?;
        let mut roles = load(path)?;
        if let Some(name) = filter {
            roles.retain(|role| role.name == name);
        }
        return Ok(roles);
    }
    let raw_name = args
        .name
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .context("Specify a role name.")?;
    let mutation = match args.action {
        Action::Set => {
            if raw_name.trim() == "*" {
                bail!("'*' is reserved. Choose a role name starting with a letter or digit.");
            }
            let name = normalize_name(raw_name)?;
            let agent = trimmed(args.agent)
                .map(|value| {
                    AgentKind::parse(&value)
                        .map(|kind| kind.id().to_owned())
                        .context("Unknown agent. Use a supported agent ID.")
                })
                .transpose()?;
            let role = Role {
                name,
                agent,
                model: trimmed(args.model),
                reasoning_effort: trimmed(args.reasoning_effort),
                instructions: trimmed(args.instructions),
            };
            validate(&role)?;
            Mutation::Set(role)
        }
        Action::Clear if raw_name == "*" => Mutation::ClearAll,
        Action::Clear if raw_name.trim() == "*" => {
            bail!("Use the literal * to clear every role.");
        }
        Action::Clear => Mutation::ClearOne(normalize_name(raw_name)?),
        Action::List => unreachable!(),
    };
    let dir = path.parent().context("no role configuration directory")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut roles = load(path)?;
    match mutation {
        Mutation::Set(role) => {
            let name = role.name.clone();
            roles.retain(|item| item.name != name);
            roles.push(role);
            roles.sort_by(|left, right| left.name.cmp(&right.name));
            ensure!(
                serde_json::to_vec_pretty(&roles)?.len() < MAX_ROLES_BYTES,
                "Roles configuration exceeds the 1 MiB limit. Clear unused roles first."
            );
            write_json_atomic(path, &roles)?;
            let _ = lock.unlock();
            roles.retain(|item| item.name == name);
            Ok(roles)
        }
        Mutation::ClearAll => {
            roles.clear();
            write_json_atomic(path, &roles)?;
            let _ = lock.unlock();
            Ok(Vec::new())
        }
        Mutation::ClearOne(name) => {
            roles.retain(|item| item.name != name);
            write_json_atomic(path, &roles)?;
            let _ = lock.unlock();
            Ok(Vec::new())
        }
    }
}
