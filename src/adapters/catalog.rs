mod quota;

use crate::types::AgentKind;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::{io::AsyncReadExt, task::JoinSet, time::timeout};

use quota::Quota;
pub(crate) use quota::observe;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Route {
    pub agent: AgentKind,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub route: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<Quota>,
    #[serde(skip)]
    pub label: String,
    pub native: bool,
    #[serde(skip)]
    pub alias: bool,
    #[serde(skip)]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
}

impl Route {
    fn new(agent: AgentKind, id: &str) -> Self {
        let (route, label) = match id.rsplit_once('/') {
            Some((path, name)) => (format!("{}:{path}", agent.id()), name),
            None => (agent.id().to_owned(), id),
        };
        Self {
            agent,
            model: id.into(),
            provider: id.split_once('/').map(|p| p.0.to_owned()),
            route,
            quota: None,
            label: label.into(),
            native: false,
            alias: false,
            effort: None,
            efforts: vec![],
        }
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub rows: Vec<Route>,
    pub unavailable: Vec<&'static str>,
}

pub(crate) async fn discover(only: Option<AgentKind>) -> Result<Catalog> {
    let home = dirs::home_dir().context("cannot determine home directory")?;
    let mut tasks = JoinSet::new();
    for agent in AgentKind::ALL {
        if only.is_some_and(|a| a != agent) {
            continue;
        }
        let state = super::check_readiness(agent);
        if !state.locally_ready {
            continue;
        }
        let path = PathBuf::from(state.executable.context("missing agent executable")?);
        let root = home.clone();
        tasks.spawn(async move { (agent, read(agent, &path, &root).await) });
    }
    let mut catalog = Catalog::default();
    while let Some(task) = tasks.join_next().await {
        let (agent, rows) = task?;
        match rows {
            Ok(mut rows) if !rows.is_empty() => catalog.rows.append(&mut rows),
            _ => catalog.unavailable.push(agent.id()),
        }
    }
    catalog.unavailable.sort();
    catalog
        .rows
        .sort_by(|a, b| (&a.route, &a.model).cmp(&(&b.route, &b.model)));
    catalog
        .rows
        .dedup_by(|a, b| a.agent == b.agent && a.model == b.model);
    Ok(catalog)
}

async fn command(path: &Path, home: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = super::native_command(path, home);
    cmd.args(args)
        .env("NO_COLOR", "1")
        .env("RX_NO_INSTALL", "1")
        .env("RX_NO_UPDATE", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    let output = timeout(Duration::from_secs(12), async {
        let mut text = String::new();
        let limit = 8 * 1024 * 1024;
        child
            .stdout
            .take()
            .context("no catalog output")?
            .take(limit)
            .read_to_string(&mut text)
            .await?;
        ensure!((text.len() as u64) < limit, "catalog exceeds limit");
        ensure!(child.wait().await?.success(), "catalog command failed");
        Ok(text)
    })
    .await;
    if !matches!(output, Ok(Ok(_))) {
        let _ = super::process::terminate(&mut child).await;
        let _ = super::process::wait_after_kill(&mut child).await;
    }
    output.context("catalog timed out")?
}

fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 384
        && !id.starts_with('-')
        && !id.ends_with('/')
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || "-._/:@+".contains(c))
}

fn with_effort(mut row: Route) -> Route {
    if let Some((base, level)) = row.label.rsplit_once('-')
        && matches!(
            level,
            "none" | "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
        )
    {
        row.effort = Some(level.into());
        row.label = base.into();
    }
    row
}

async fn read(agent: AgentKind, path: &Path, home: &Path) -> Result<Vec<Route>> {
    use AgentKind::*;
    let args: &[&str] = match agent {
        Pi => &["--list-models"],
        Agy | Cursor | Grok | Rx | Opencode => &["models"],
        Claude => &["--help"],
        Copilot => &["help", "config"],
        Devin => &[
            "models",
            "list",
            "--format",
            "json",
            "--process-model",
            "in-process",
        ],
        Kimi => return Ok(vec![]),
        Codex => {
            let dir = std::env::var_os("CODEX_HOME")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex"));
            let data: Value =
                serde_json::from_reader(std::fs::File::open(dir.join("models_cache.json"))?)?;
            return Ok(data["models"]
                .as_array()
                .context("no models")?
                .iter()
                .filter(|m| m["visibility"] != "hide")
                .filter_map(|m| m["slug"].as_str())
                .filter(|s| valid(s))
                .map(|id| {
                    let mut row = Route::new(agent, id);
                    row.native = true;
                    row
                })
                .collect());
        }
    };
    let text = command(path, home, args).await?;
    let mut rows = Vec::new();
    match agent {
        Claude => {
            let help = text
                .split_once("--model <model>")
                .context("missing model help")?
                .1;
            let section = help.split("\n  -").next().unwrap_or_default();
            for alias in section.split('\'').skip(1).step_by(2).filter(|v| valid(v)) {
                let mut row = Route::new(agent, alias);
                row.label = format!("{}-{alias}", agent.id());
                row.alias = true;
                row.native = true;
                rows.push(row);
            }
        }
        Copilot => {
            let help = text
                .lines()
                .skip_while(|line| !line.trim_start().starts_with("`model`:"))
                .skip(1);
            for line in help.take_while(|line| line.trim().starts_with("- \"")) {
                if let Ok(id) = serde_json::from_str::<String>(line.trim()[2..].trim())
                    && valid(&id)
                {
                    rows.push(Route::new(agent, &id));
                }
            }
        }
        Devin => {
            let data: Value = serde_json::from_str(&text)?;
            for family in data["families"].as_array().context("no families")? {
                for variant in family["variants"].as_array().into_iter().flatten() {
                    if let Some(id) = variant["model_uid"].as_str().filter(|id| valid(id)) {
                        rows.push(with_effort(Route::new(agent, id)));
                    }
                }
            }
        }
        _ => {
            for line in text.lines().map(str::trim) {
                let mut row = match agent {
                    Pi => {
                        let mut cols = line.split_whitespace();
                        let (Some(provider), Some(model), Some(context)) =
                            (cols.next(), cols.next(), cols.next())
                        else {
                            continue;
                        };
                        if context == "context"
                            || !valid(provider)
                            || !valid(model)
                            || !cols.any(|s| matches!(s, "yes" | "no"))
                        {
                            continue;
                        }
                        let mut r = Route::new(agent, &format!("{provider}/{model}"));
                        r.provider = Some(provider.into());
                        r
                    }
                    Agy => {
                        let Some((id, _)) = line.split_once('\t') else {
                            continue;
                        };
                        let mut r = with_effort(Route::new(agent, id));
                        if let Some(level) = r.effort.take() {
                            r.model = r.label.clone();
                            if let Some(existing) = rows.iter_mut().find(|row| row.model == r.model)
                            {
                                existing.efforts.push(level);
                                continue;
                            }
                            r.efforts.push(level);
                        }
                        r.native =
                            r.label.split('-').next().and_then(AgentKind::parse) == Some(agent);
                        r
                    }
                    Cursor => {
                        let Some((id, _)) = line.split_once(" - ") else {
                            continue;
                        };
                        with_effort(Route::new(agent, id))
                    }
                    Grok => {
                        let Some(id) = line
                            .strip_prefix("* ")
                            .or_else(|| line.strip_prefix("- "))
                            .and_then(|s| s.split_whitespace().next())
                        else {
                            continue;
                        };
                        Route::new(agent, id)
                    }
                    Rx | Opencode => {
                        let id = line.split_whitespace().next().unwrap_or_default();
                        if !id.contains('/') {
                            continue;
                        }
                        Route::new(agent, id)
                    }
                    _ => continue,
                };
                if valid(&row.model) {
                    row.native |= row.label.split('-').next() == Some(agent.id());
                    rows.push(row)
                }
            }
        }
    }
    Ok(rows)
}
