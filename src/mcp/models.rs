mod identity;
mod preferences;
mod roles;

use super::inline::{INLINE_MAX_BYTES, serialized_len};
use crate::adapters::{
    catalog::{self, Route},
    validate_seat_config,
};
use anyhow::{Result, bail, ensure};
use chrono::Utc;
use identity::{Name, normalize};
pub(super) use preferences::PreferencesArgs;
use rmcp::schemars;
pub(super) use roles::{Role, RolesArgs};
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

pub(super) fn update_roles(args: RolesArgs) -> Result<Value> {
    let full = args.full_output;
    let items = roles::apply(&roles::path()?, args)?;
    bounded(json!({"roles":items}), "roles", full)
}

pub(super) fn load_roles() -> Result<Vec<Role>> {
    roles::load(&roles::path()?)
}

pub(super) async fn resolve_role_model(
    role_name: &str,
    model: &str,
    reasoning_effort: Option<String>,
) -> Result<(Option<String>, Option<String>, Option<String>)> {
    let outcome = resolve(ResolveModelArgs {
        model: model.to_owned(),
        agent: None,
        reasoning_effort,
        include_quota: Some(false),
        full_output: Some(true),
    })
    .await?;
    let selected = &outcome["selected"];
    if selected.is_null() {
        let reason = outcome["reason"].as_str().unwrap_or("unavailable");
        bail!("role '{role_name}' could not resolve model '{model}' ({reason})");
    }
    Ok((
        selected["agent"].as_str().map(str::to_owned),
        selected["model"].as_str().map(str::to_owned),
        selected["reasoning_effort"].as_str().map(str::to_owned),
    ))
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
    if let Some(route) = agent {
        catalog.rows.retain(|r| matches_route(r, route));
    }
    identity::filter(&mut catalog.rows, query, resolve);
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
            let rule = preferences::matching(&rules, &name, None);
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
    effort: Option<&str>,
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
        let mut versions = newest(&candidates);
        if versions
            .iter()
            .any(|&i| candidates[i].effort.as_deref() == effort)
        {
            versions.retain(|&i| candidates[i].effort.as_deref() == effort);
        } else if effort.is_some() {
            versions.retain(|&i| candidates[i].effort.is_none());
        }
        let chosen = match versions.as_slice() {
            [i] => candidates[*i],
            [] => return (None, "unsupported_effort"),
            _ => return (None, "ambiguous_route"),
        };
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
    effort: Option<&str>,
) -> (Option<&'a Route>, &'static str) {
    if let Some(agent) = agent {
        return select(
            rows,
            std::slice::from_ref(agent),
            "explicit",
            unavailable,
            effort,
        );
    }
    if let Some(rule) = preference {
        let source = if rule.until.is_some() {
            "temporary_preference"
        } else {
            "preference"
        };
        return select(rows, &rule.prefer, source, unavailable, effort);
    }
    let natives: BTreeSet<_> = rows
        .iter()
        .filter(|r| r.native)
        .map(|r| r.agent.id())
        .collect();
    if let Some(id) = natives.first().filter(|_| natives.len() == 1) {
        return select(rows, &[id.to_string()], "native", unavailable, effort);
    }
    (None, "confirm_route")
}

fn seat(row: &Route, effort: Option<&str>) -> Result<Value> {
    let mut separate = effort;
    let mut model = row.model.clone();
    if !row.efforts.is_empty() {
        if let Some(level) = effort {
            ensure!(
                row.efforts.iter().any(|e| e == level),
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
    mut data: catalog::Catalog,
    rules: &[preferences::Preference],
    args: ResolveModelArgs,
) -> Result<Value> {
    let requested = Name::new(args.model.trim());
    let suffix = requested
        .id
        .rsplit_once('-')
        .filter(|(_, level)| data.rows.iter().all(|r| r.effort.as_deref() == Some(level)));
    if !args.model.contains('/') {
        identity::retain_named_lines(
            &mut data.rows,
            suffix.map_or(&requested.id, |(base, _)| base),
        );
    }
    let rows = &data.rows;
    let effort = args.reasoning_effort.as_deref();
    let mut preference = None;
    let mut selected = Value::Null;
    let mut route = None;
    let mut chosen_index = None;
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
        let key = rows
            .iter()
            .map(|r| Name::new(&r.label))
            .max_by(|a, b| a.version.cmp(&b.version))
            .unwrap();
        let variant = suffix.map(|(_, level)| Name::new(&format!("{}-{level}", key.id)));
        preference = preferences::matching(rules, &key, variant.as_ref());
        let pinned = preference.is_some_and(|rule| !Name::new(&rule.model).version.is_empty());
        if pinned && requested.version.is_empty() {
            for row in data.rows.iter_mut().filter(|r| r.alias) {
                identity::pin_alias(row, &key.version);
            }
        }
        let candidates: Vec<_> = data
            .rows
            .iter()
            .filter(|r| !pinned || Name::new(&r.label).version == key.version)
            .collect();
        let (choice, mut reason) = choose(
            &candidates,
            args.agent.as_ref(),
            preference,
            &data.unavailable,
            effort,
        );
        if let Some(row) = choice {
            chosen_index = data.rows.iter().position(|r| std::ptr::eq(r, row));
            match seat(row, effort) {
                Ok(spec) => {
                    selected = spec;
                    route = Some(row.route.clone());
                }
                Err(_) if effort.is_some() => reason = "unsupported_effort",
                Err(_) => reason = "unsupported_model",
            }
        }
        reason
    };
    if let Some(index) = chosen_index {
        data.rows[..=index].rotate_right(1);
    }
    bounded(
        json!({"selected":selected,"route":route,"reason":reason,"preference":preference,"alternatives":data.rows,"unavailable_catalogs":data.unavailable}),
        "alternatives",
        args.full_output,
    )
}
