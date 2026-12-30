use super::identity::{Name, normalize};
use crate::{state::write_json_atomic, types::AgentKind};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(in crate::mcp) enum Action {
    List,
    Set,
    Clear,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::mcp) struct PreferencesArgs {
    action: Action,
    model: Option<String>,
    #[serde(default, deserialize_with = "parse_order")]
    prefer: Vec<String>,
    until: Option<String>,
    temporary_only: Option<bool>,
    pub full_output: Option<bool>,
}

fn parse_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let Some(value) = Option::<serde_json::Value>::deserialize(d)? else {
        return Ok(Vec::new());
    };
    crate::mcp::input::parse_string_list(
        value,
        "model_preferences",
        "prefer",
        None,
        "Pass agent IDs or route IDs in an array or a JSON array string.",
    )
    .map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preference {
    pub model: String,
    pub prefer: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<DateTime<Utc>>,
}

pub(super) fn target(route: &str) -> Result<AgentKind> {
    let (agent, rest) = route
        .split_once(':')
        .map_or((route, None), |(a, b)| (a, Some(b)));
    ensure!(
        rest.is_none_or(|id| !id.is_empty()
            && id.len() <= 384
            && id
                .chars()
                .all(|c| c.is_alphanumeric() || "-._/:@+".contains(c))),
        "Use a route ID from list_models."
    );
    let kind =
        AgentKind::parse(agent).context("Unknown agent. Use an agent ID from list_models.")?;
    ensure!(
        kind.id() == agent,
        "Use the canonical agent ID from list_models."
    );
    Ok(kind)
}

fn validate(rule: &Preference) -> Result<()> {
    ensure!(
        !rule.model.is_empty()
            && rule.model.len() <= 256
            && rule
                .model
                .chars()
                .all(|c| c.is_alphanumeric() || "-+".contains(c))
            && !Name::new(&rule.model).line.is_empty(),
        "Use a model name or family without a provider path."
    );
    ensure!(
        !rule.prefer.is_empty(),
        "Set prefer to an ordered list of routes."
    );
    for (index, route) in rule.prefer.iter().enumerate() {
        target(route)?;
        ensure!(
            !rule.prefer[..index].contains(route),
            "Each route must appear only once."
        );
    }
    Ok(())
}

pub(super) fn config_dir() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|p| p.join(".config")))
        .context("cannot determine the user configuration directory")?;
    Ok(dir.join("confer"))
}

pub(super) fn path() -> Result<PathBuf> {
    Ok(config_dir()?.join("model-preferences.json"))
}

pub(super) fn load(path: &Path, now: DateTime<Utc>) -> Result<Vec<Preference>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e).context("Cannot read model preferences."),
    };
    let mut rules: Vec<Preference> = serde_json::from_reader(file)
        .map_err(|_| anyhow::anyhow!("Cannot parse model preferences. The file is unchanged."))?;
    rules.retain(|rule| rule.until.is_none_or(|time| time > now));
    for rule in &rules {
        validate(rule)?
    }
    Ok(rules)
}

pub(super) fn matching<'a>(
    rules: &'a [Preference],
    key: &Name,
    variant: Option<&Name>,
) -> Option<&'a Preference> {
    rules
        .iter()
        .filter_map(|rule| {
            let specific = variant
                .and_then(|name| name.specificity(&rule.model))
                .filter(|rank| rank.0);
            let rank = specific.or_else(|| key.specificity(&rule.model))?;
            Some(((rule.until.is_some(), specific.is_some(), rank), rule))
        })
        .max_by_key(|(priority, _)| *priority)
        .map(|(_, rule)| rule)
}

pub(super) fn apply(path: &Path, args: PreferencesArgs) -> Result<Vec<Preference>> {
    let model = args.model.as_deref().map(normalize);
    let temporary = args.temporary_only.unwrap_or_default();
    if !matches!(args.action, Action::Set) {
        ensure!(
            args.prefer.is_empty() && args.until.is_none(),
            "Only set accepts prefer or until."
        );
    }
    if matches!(args.action, Action::List) {
        let mut rules = load(path, Utc::now())?;
        rules.retain(|r| {
            model.as_ref().is_none_or(|m| m == &r.model) && (!temporary || r.until.is_some())
        });
        return Ok(rules);
    }
    let model = model
        .filter(|m| !m.is_empty())
        .context("Specify which model or family to change.")?;
    ensure!(
        model != "*" || args.model.as_deref() == Some("*"),
        "Use the literal * to clear every scope."
    );
    let dir = path.parent().context("no preference directory")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let now = Utc::now();
    let mut rules = load(path, now)?;
    match args.action {
        Action::Set => {
            ensure!(!temporary, "For a temporary preference, use until.");
            let until = args
                .until
                .map(|s| s.parse::<DateTime<Utc>>())
                .transpose()
                .context("Use an RFC 3339 timestamp with a time zone.")?;
            ensure!(
                until.is_none_or(|t| t > now),
                "The expiration must be in the future."
            );
            let rule = Preference {
                model: model.clone(),
                prefer: args.prefer,
                until,
            };
            validate(&rule)?;
            rules.retain(|r| r.model != model || r.until.is_some() != until.is_some());
            rules.push(rule)
        }
        Action::Clear => {
            rules.retain(|r| (model != "*" && r.model != model) || (temporary && r.until.is_none()))
        }
        Action::List => unreachable!(),
    }
    write_json_atomic(path, &rules)?;
    rules.retain(|r| model == "*" || r.model == model);
    Ok(rules)
}
