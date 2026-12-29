use super::{Route, command};
use crate::adapters::{codex, find_executable};
use crate::types::AgentKind;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Quota {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_fraction: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<DateTime<Utc>>,
}

const UNKNOWN: Quota = Quota {
    status: "unknown",
    remaining_fraction: None,
    reset_at: None,
};

fn windows(windows: impl Iterator<Item = (Option<f64>, Option<DateTime<Utc>>)>) -> Quota {
    let mut result = UNKNOWN;
    let mut missing = false;
    for (fraction, reset) in windows {
        let Some(left) =
            fraction.filter(|v| (0.0..=1.0).contains(v) && reset.is_none_or(|t| t > Utc::now()))
        else {
            missing = true;
            continue;
        };
        if result
            .remaining_fraction
            .is_none_or(|previous| left < previous)
        {
            result = Quota {
                status: if left == 0.0 {
                    "exhausted"
                } else {
                    "available"
                },
                remaining_fraction: Some(left),
                reset_at: reset,
            };
        } else if left == 0.0 {
            result.reset_at = result.reset_at.zip(reset).map(|(a, b)| a.max(b));
        }
    }
    if missing {
        if result.status != "exhausted" {
            return UNKNOWN;
        }
        result.reset_at = None;
    }
    result
}

fn words(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn group_quota(groups: &[Value], label: &str) -> Quota {
    let id = words(label);
    let mut matches = groups.iter().filter(|group| {
        group["description"].as_str().is_some_and(|s| {
            s.split(',').any(|item| {
                let model = item.split_once(':').map_or(item, |(_, value)| value);
                words(model) == id
            })
        })
    });
    let Some(group) = matches.next() else {
        return UNKNOWN;
    };
    if matches.next().is_some() {
        return UNKNOWN;
    }
    let Some(buckets) = group["buckets"].as_array() else {
        return UNKNOWN;
    };
    windows(buckets.iter().filter(|w| w["disabled"] != true).map(|w| {
        (
            w["remaining_fraction"].as_f64(),
            w["reset_time"].as_str().and_then(|s| s.parse().ok()),
        )
    }))
}

fn account_quota(data: &Value) -> Quota {
    let limits = &data["rateLimits"];
    windows(
        ["primary", "secondary"]
            .into_iter()
            .map(|k| &limits[k])
            .filter(|w| !w.is_null())
            .map(|w| {
                (
                    w["usedPercent"]
                        .as_f64()
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .map(|v| (1.0 - v / 100.0).max(0.0)),
                    w["resetsAt"]
                        .as_i64()
                        .and_then(|n| DateTime::from_timestamp(n, 0)),
                )
            }),
    )
}

enum Observation {
    Account(Quota),
    Groups(Vec<Value>),
}

async fn read(agent: AgentKind) -> Option<Observation> {
    let path = find_executable(agent)?;
    let home = dirs::home_dir()?;
    match agent {
        AgentKind::Agy => {
            let body = command(&path, &home, &["usage", "--json"]).await.ok()?;
            let data: Value = serde_json::from_str(&body).ok()?;
            Some(Observation::Groups(
                data["command"]["data"]["groups"].as_array()?.clone(),
            ))
        }
        AgentKind::Codex => {
            let data = codex::rate_limits(&path, &home).await.ok()?;
            Some(Observation::Account(account_quota(&data)))
        }
        _ => None,
    }
}

pub(crate) async fn observe(rows: &mut [Route]) {
    let mut probes = tokio::task::JoinSet::new();
    for agent in AgentKind::ALL {
        if rows.iter().any(|r| r.agent == agent) {
            probes.spawn(async move { (agent, read(agent).await) });
        }
    }
    for row in rows.iter_mut() {
        row.quota = Some(UNKNOWN);
    }
    while let Some(result) = probes.join_next().await {
        if let Ok((agent, Some(quota))) = result {
            for row in rows.iter_mut().filter(|r| r.agent == agent) {
                row.quota = Some(match &quota {
                    Observation::Account(value) => value.clone(),
                    Observation::Groups(_) if row.quota_label_conflict => UNKNOWN,
                    Observation::Groups(groups) => {
                        group_quota(groups, row.quota_label.as_deref().unwrap_or(&row.label))
                    }
                });
            }
        }
    }
}
