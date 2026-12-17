mod identity;
mod preferences;

use super::inline::{INLINE_MAX_BYTES, serialized_len};
use crate::adapters::{
    catalog::{self, Route},
    validate_seat_config,
};
use anyhow::{Result, ensure};
use chrono::Utc;
use identity::{Name, normalize};
pub(super) use preferences::PreferencesArgs;
use rmcp::schemars;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ListModelsArgs {
    query: Option<String>,
    agent: Option<String>,
    include_quota: Option<bool>,
    full_output: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ResolveModelArgs {
    model: String,
    agent: Option<String>,
    reasoning_effort: Option<String>,
    include_quota: Option<bool>,
    full_output: Option<bool>,
}

fn bounded(mut value: Value, field: &str, full: Option<bool>) -> Result<Value> {
    if full == Some(true) || serialized_len(&value) <= INLINE_MAX_BYTES {
        return Ok(value);
    }
    let mut items = value[field].take();
    value[field] = json!([]);
    let count = items.as_array().unwrap().len();
    value["omitted"] = json!(count);
    let mut size = serialized_len(&value);
    for (i, item) in items.as_array_mut().unwrap().drain(..).enumerate() {
        size += serialized_len(&item) + 1;
        if size > INLINE_MAX_BYTES {
            break;
        }
        value[field].as_array_mut().unwrap().push(item);
        value["omitted"] = json!(count - i - 1);
    }
    ensure!(
        serialized_len(&value) <= INLINE_MAX_BYTES,
        "Narrow the query or request full_output."
    );
    Ok(value)
}

pub(super) fn update(args: PreferencesArgs) -> Result<Value> {
    let full = args.full_output;
    let rules = preferences::apply(&preferences::path()?, args)?;
    bounded(json!({"preferences":rules}), "preferences", full)
}

async fn lookup(
    query: &str,
    agent: Option<&str>,
    resolve: bool,
    quota: bool,
) -> Result<catalog::Catalog> {
    ensure!(
        query.len() <= 384 && (!resolve || !normalize(query).is_empty()),
        "Specify a model name."
    );
    let only = agent.map(preferences::target).transpose()?;
    let mut catalog = catalog::discover(only).await?;
    identity::filter(&mut catalog.rows, query, resolve);
    if let Some(route) = agent {
        catalog.rows.retain(|r| matches_route(r, route));
    }
    if quota {
        catalog::observe(&mut catalog.rows).await
    }
    Ok(catalog)
}

fn matches_route(r: &Route, id: &str) -> bool {
    r.agent.id() == id || r.route == id
}

pub(super) async fn list(args: ListModelsArgs) -> Result<Value> {
    let data = lookup(
        args.query.as_deref().unwrap_or_default(),
        args.agent.as_deref(),
        false,
        args.include_quota.unwrap_or_default(),
    )
    .await?;
    let rules = preferences::load(&preferences::path()?, Utc::now())?;
    let mut groups = BTreeMap::new();
    for row in &data.rows {
        let name = Name::new(&row.label);
        groups
            .entry((name.line, name.version))
            .or_insert_with(Vec::new)
            .push(row);
    }
    let models = groups
        .into_values()
        .map(|rows| {
            let name = Name::new(&rows[0].label);
            let rule = preferences::matching(&rules, &name);
            json!({"name":name.id,"family":name.family(),"routes":rows,"preference":rule})
        })
        .collect::<Vec<_>>();
    bounded(
        json!({"models":models,"unavailable_catalogs":data.unavailable}),
        "models",
        args.full_output,
    )
}

fn newest(rows: &[&Route]) -> Vec<usize> {
    let versions: Vec<_> = rows.iter().map(|r| Name::new(&r.label).version).collect();
    let max = versions.iter().max();
    versions
        .iter()
        .enumerate()
        .filter_map(|(i, v)| (Some(v) == max).then_some(i))
        .collect()
}

fn select<'a>(
    rows: &[&'a Route],
    order: &[String],
    source: &'static str,
    unavailable: &[&str],
) -> (Option<&'a Route>, &'static str) {
    let mut reason = "preferred_route_unavailable";
    for target in order {
        if unavailable.contains(&target.split(':').next().unwrap_or_default()) {
            return (None, "catalog_unavailable");
        }
        let candidates: Vec<_> = rows
            .iter()
            .copied()
            .filter(|r| matches_route(r, target))
            .collect();
        if candidates.is_empty() {
            continue;
        }
        if candidates
            .iter()
            .any(|row| row.route != candidates[0].route)
        {
            return (None, "ambiguous_route");
        }
        let versions = newest(&candidates);
        if versions.len() != 1 {
            return (None, "ambiguous_route");
        }
        let chosen = candidates[versions[0]];
        if chosen
            .quota
            .as_ref()
            .is_some_and(|q| q.status == "exhausted")
        {
            reason = "quota_exhausted";
            continue;
        }
        return (Some(chosen), source);
    }
    (None, reason)
}

fn choose<'a>(
    rows: &[&'a Route],
    agent: Option<&String>,
    preference: Option<&preferences::Preference>,
    unavailable: &[&str],
) -> (Option<&'a Route>, &'static str) {
    if let Some(agent) = agent {
        return select(rows, std::slice::from_ref(agent), "explicit", unavailable);
    }
    if let Some(rule) = preference {
        let source = if rule.until.is_some() {
            "temporary_preference"
        } else {
            "preference"
        };
        return select(rows, &rule.prefer, source, unavailable);
    }
    let natives: BTreeSet<_> = rows
        .iter()
        .filter(|r| r.native)
        .map(|r| r.agent.id())
        .collect();
    if let Some(id) = natives.first().filter(|_| natives.len() == 1) {
        return select(rows, &[id.to_string()], "native", unavailable);
    }
    (None, "confirm_route")
}

fn seat(row: &Route, query: &str, effort: Option<&str>) -> Result<Value> {
    let mut separate = effort;
    let mut model = row.model.clone();
    if !row.efforts.is_empty() {
        let pinned = row.efforts.iter().find(|e| format!("{model}-{e}") == query);
        if let Some(level) = effort.or(pinned.map(String::as_str)) {
            ensure!(
                pinned.is_none_or(|e| e == level) && row.efforts.iter().any(|e| e == level),
                "This route does not offer the requested effort."
            );
            model = format!("{model}-{level}");
        }
        separate = None;
    } else if row.effort.is_some() {
        separate = None;
    }
    validate_seat_config(row.agent, Some(&model), separate)?;
    let mut selected = json!({"agent":row.agent,"model":model});
    if let Some(level) = separate {
        selected["reasoning_effort"] = json!(level)
    }
    Ok(selected)
}

pub(super) async fn resolve(args: ResolveModelArgs) -> Result<Value> {
    let data = lookup(
        args.model.trim(),
        args.agent.as_deref(),
        true,
        args.include_quota.unwrap_or_default(),
    )
    .await?;
    let rules = if args.agent.is_none() {
        preferences::load(&preferences::path()?, Utc::now())?
    } else {
        Vec::new()
    };
    resolve_from(data, &rules, args)
}

fn resolve_from(
    data: catalog::Catalog,
    rules: &[preferences::Preference],
    args: ResolveModelArgs,
) -> Result<Value> {
    let mut rows: Vec<_> = data.rows.iter().collect();
    let query = args.model.trim();
    let effort = args.reasoning_effort.as_deref();
    let mut preference = None;
    let mut selected = Value::Null;
    let mut route = None;
    let mut alternatives: Vec<_> = data.rows.iter().collect();
    let reason = if rows.is_empty() {
        if data.unavailable.is_empty() {
            "not_found"
        } else {
            "catalog_unavailable"
        }
    } else if rows
        .iter()
        .any(|r| Name::new(&r.label).line != Name::new(&rows[0].label).line)
    {
        "ambiguous_model"
    } else {
        let exact = rows.iter().any(|r| r.effort.is_some() && r.model == query);
        if exact {
            rows.retain(|r| {
                r.model == query
                    || r.efforts
                        .iter()
                        .any(|e| format!("{}-{e}", r.model) == query)
            })
        }
        if let Some(level) = effort {
            rows.retain(|r| r.effort.as_deref().is_none_or(|e| e == level));
        }
        if rows.is_empty() {
            return bounded(
                json!({"selected":null,"reason":"unsupported_effort","alternatives":data.rows}),
                "alternatives",
                args.full_output,
            );
        }
        let key = Name::new(&rows[newest(&rows)[0]].label);
        preference = preferences::matching(rules, &key);
        if preference.is_some_and(|rule| !Name::new(&rule.model).version.is_empty()) {
            rows.retain(|row| Name::new(&row.label).version == key.version);
        }
        let (choice, mut reason) =
            choose(&rows, args.agent.as_ref(), preference, &data.unavailable);
        if let Some(row) = choice {
            alternatives.sort_by_key(|r| !std::ptr::eq(*r, row));
            match seat(row, query, effort) {
                Ok(spec) => {
                    selected = spec;
                    route = Some(row.route.as_str());
                }
                Err(_) if effort.is_some() => reason = "unsupported_effort",
                Err(_) => reason = "unsupported_model",
            }
        }
        reason
    };
    bounded(
        json!({"selected":selected,"route":route,"reason":reason,"preference":preference,"alternatives":alternatives,"unavailable_catalogs":data.unavailable}),
        "alternatives",
        args.full_output,
    )
}
