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
    }

    pub fn specificity(&self, scope: &str) -> Option<(bool, bool, bool)> {
        let wanted = Name::new(scope);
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

pub(super) fn filter(rows: &mut Vec<Route>, query: &str, resolve: bool) {
    let name = Name::new(query);
    let exact_path = query.contains('/');

    if resolve && !name.version.is_empty() && !exact_path {
        for row in rows.iter_mut().filter(|r| r.alias) {
            if name.line == row.label || name.line == row.model {
                let suffix = name
                    .version
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join("-");
                row.model = format!("{}-{suffix}", row.label);
                row.label.clone_from(&row.model);
            }
        }
    }
    rows.retain(|r| {
        if exact_path {
            return r.model == query;
        }
        let key = Name::new(&r.label);
        let exact = r.model == query
            || r.efforts
                .iter()
                .any(|e| format!("{}-{e}", r.model) == query);
        let version_only = !resolve && name.line.is_empty() && key.version == name.version;
        exact
            || name.id.is_empty()
            || ((version_only || key.matches(&name)) && !key.variant_of(&name))
    });
    if resolve && !exact_path && rows.iter().any(|r| Name::new(&r.label).line == name.line) {
        rows.retain(|r| Name::new(&r.label).line == name.line)
    }
}
