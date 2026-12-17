use crate::adapters::catalog::Route;

pub(super) fn normalize(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || "-._".contains(c))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Name {
    pub id: String,
    pub line: String,
    pub version: Vec<u64>,
}

impl Name {
    pub fn new(label: &str) -> Self {
        let id = normalize(label);
        let mut version = Vec::new();
        let mut words = Vec::new();
        for part in id.split('-') {
            if let Ok(number) = part.parse::<u64>() {
                version.push(number)
            } else {
                words.push(part)
            }
        }
        let line = words.join("-");
        Self { id, line, version }
    }

    pub fn family(&self) -> &str {
        self.line.split('-').next().unwrap_or_default()
    }

    fn contains(&self, term: &str) -> bool {
        format!("-{}-", self.line).contains(&format!("-{term}-"))
    }

    pub fn matches(&self, query: &Name) -> bool {
        (query.version.is_empty() || self.version == query.version)
            && !query.line.is_empty()
            && self.contains(&query.line)
    }

    pub fn variant_of(&self, query: &Name) -> bool {
        self.line.split('-').any(|term| {
            (matches!(
                term,
                "orchestrator"
                    | "blend"
                    | "fusion"
                    | "sidekick"
                    | "priority"
                    | "fast"
                    | "thinking"
                    | "preview"
                    | "exp"
            ) || term
                .strip_suffix('m')
                .is_some_and(|n| n.parse::<u64>().is_ok()))
                && !query.contains(term)
        }) || self
            .version
            .iter()
            .any(|v| (19000101..=29991231).contains(v) && !query.version.contains(v))
            || self.version.windows(3).any(|parts| {
                matches!(parts, [1900..=2999, 1..=12, 1..=31])
                    && !query.version.windows(3).any(|wanted| wanted == parts)
            })
    }

    pub fn specificity(&self, scope: &str) -> Option<(bool, bool, bool)> {
        self.rank(&Name::new(scope))
    }

    fn rank(&self, wanted: &Name) -> Option<(bool, bool, bool)> {
        let pinned = !wanted.version.is_empty();
        if pinned && wanted.version != self.version {
            return None;
        }
        let full = wanted.line == self.line;
        let short = self
            .line
            .split_once('-')
            .is_some_and(|(_, name)| name == wanted.line);
        (full || short || wanted.line == self.family()).then_some((full || short, pinned, full))
    }
}

pub(super) fn pin_alias(row: &mut Route, version: &[u64]) {
    let suffix = version
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join("-");
    row.model = format!("{}-{suffix}", row.label);
    row.label.clone_from(&row.model);
}

fn match_effort(rows: &mut Vec<Route>, query: &str) -> bool {
    let Some((base, level)) = query.rsplit_once('-') else {
        return false;
    };
    let base = Name::new(base);
    let matches = |label: &str| {
        let key = Name::new(label);
        key.rank(&base).is_some_and(|rank| rank.0) && !key.variant_of(&base)
    };
    let encoded = |r: &Route| {
        (r.effort.as_deref() == Some(level) || r.efforts.iter().any(|e| e == level))
            && matches(&r.label)
    };
    if !rows.iter().any(encoded) {
        return false;
    }
    rows.retain_mut(|row| {
        if encoded(row) {
            if row.effort.is_none() {
                row.model = format!("{}-{level}", row.model);
                row.efforts.clear();
            }
        } else if row.effort.is_none()
            && row.efforts.is_empty()
            && let normalized = normalize(&row.label)
            && let Some((label, suffix)) = normalized.rsplit_once('-')
            && suffix == level
            && matches(label)
        {
            row.label = label.to_owned();
        } else {
            return false;
        }
        row.effort = Some(level.to_owned());
        true
    });
    true
}

pub(super) fn retain_named_lines(rows: &mut Vec<Route>, query: &str) {
    let name = Name::new(query);
    let exact = |r: &Route| Name::new(&r.label).line == name.line;
    if !rows.iter().any(exact) {
        return;
    }
    let short = |line: &str| {
        line.split_once('-')
            .is_some_and(|(_, tail)| tail == name.line)
    };
    let native = rows
        .iter()
        .filter(|r| r.native)
        .map(|r| Name::new(&r.label).line)
        .find(|line| short(line));
    let Some(native) = native.filter(|_| !rows.iter().any(|r| r.native && exact(r))) else {
        rows.retain(exact);
        return;
    };
    rows.retain(|r| {
        let line = Name::new(&r.label).line;
        line == name.line || short(&line)
    });
    let family = native.split_once('-').unwrap().0;
    for row in rows
        .iter_mut()
        .filter(|r| !r.native && Name::new(&r.label).line == name.line)
    {
        row.label = format!("{family}-{}", row.label);
    }
}

pub(super) fn filter(rows: &mut Vec<Route>, query: &str, resolve: bool) {
    if query.contains('/') {
        rows.retain(|r| r.model == query);
        return;
    }
    let name = Name::new(query);
    if resolve && match_effort(rows, &name.id) {
        return;
    }
    if resolve && !name.version.is_empty() {
        for row in rows.iter_mut().filter(|r| r.alias) {
            if name.line == row.label || name.line == row.model {
                pin_alias(row, &name.version);
            }
        }
    }
    rows.retain(|r| {
        let key = Name::new(&r.label);
        let exact = r.model == query
            || r.efforts
                .iter()
                .any(|e| format!("{}-{e}", r.model) == query);
        let version_only = !resolve && name.line.is_empty() && key.version == name.version;
        exact
            || name.id.is_empty()
            || version_only
            || (key.matches(&name) && (!resolve || !key.variant_of(&name)))
    });
}
