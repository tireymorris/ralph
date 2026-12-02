use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};
use similar::TextDiff;

use crate::error::{Error, Result};
use crate::flow::Snapshot;

const BUILT_IN: [(&str, &str); 5] = [
    (
        r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b",
        "<uuid>",
    ),
    (
        r"\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?( ?(Z|UTC|[+-]\d{2}:?\d{2}))?",
        "<timestamp>",
    ),
    (r"\b\d{4}-\d{2}-\d{2}\b", "<date>"),
    (r"\b\d{1,2}:\d{2}(:\d{2})?( ?[AaPp][Mm]\b)?", "<time>"),
    (r"\b[0-9a-f]{16,}\b", "<token>"),
];
const CONTEXT_LINES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub pattern: String,
    pub replace: String,
}

pub struct Normaliser {
    rules: Vec<(Regex, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Changed,
    OnlyOnBase,
    OnlyOnChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    pub id: String,
    pub flow: String,
    pub snapshot: String,
    pub kind: Kind,
    pub diff: String,
}

#[derive(Debug, Default)]
pub struct Accepted {
    ids: BTreeSet<String>,
}

impl Normaliser {
    pub fn new(custom: &[Rule]) -> std::result::Result<Self, String> {
        let custom = custom.iter().map(|rule| (rule.pattern.as_str(), rule.replace.as_str()));
        let rules = custom
            .chain(BUILT_IN)
            .map(|(pattern, replace)| match Regex::new(pattern) {
                Ok(regex) => Ok((regex, replace.to_owned())),
                Err(error) => Err(format!("normalise pattern {pattern:?} is not a valid pattern: {error}")),
            })
            .collect::<std::result::Result<_, _>>()?;
        Ok(Self { rules })
    }

    pub fn apply(&self, text: &str, literals: &[(&str, &str)]) -> String {
        let mut text = literals
            .iter()
            .filter(|(from, _)| !from.is_empty())
            .fold(text.to_owned(), |text, (from, to)| text.replace(from, to));
        for (regex, replace) in &self.rules {
            text = regex.replace_all(&text, replace.as_str()).into_owned();
        }
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        lines.join("\n").trim().to_owned()
    }
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Changed => "changed",
            Kind::OnlyOnBase => "only before the change",
            Kind::OnlyOnChange => "only after the change",
        }
    }
}

impl Difference {
    pub fn name(&self) -> String {
        format!("{}/{}", self.flow, self.snapshot)
    }
}

pub fn compare(flow: &str, base: &[Snapshot], change: &[Snapshot]) -> Vec<Difference> {
    let find = |side: &[Snapshot], name: &str| {
        side.iter()
            .find(|snapshot| snapshot.name == name)
            .map(|snapshot| snapshot.text.clone())
    };
    let only_on_change = change.iter().filter(|snapshot| find(base, &snapshot.name).is_none());
    let names = base.iter().chain(only_on_change).map(|snapshot| snapshot.name.as_str());
    names
        .filter_map(|name| {
            let (before, after) = (find(base, name), find(change, name));
            let kind = match (&before, &after) {
                (Some(before), Some(after)) if before == after => return None,
                (Some(_), Some(_)) => Kind::Changed,
                (Some(_), None) => Kind::OnlyOnBase,
                _ => Kind::OnlyOnChange,
            };
            let diff = unified(&before.unwrap_or_default(), &after.unwrap_or_default());
            Some(Difference {
                id: fingerprint(&[flow, name, &diff]),
                flow: flow.to_owned(),
                snapshot: name.to_owned(),
                kind,
                diff,
            })
        })
        .collect()
}

fn unified(before: &str, after: &str) -> String {
    let (before, after) = (format!("{before}\n"), format!("{after}\n"));
    let diff = TextDiff::from_lines(&before, &after);
    diff.unified_diff()
        .context_radius(CONTEXT_LINES)
        .header("before", "after")
        .to_string()
}

fn fingerprint(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in parts.iter().flat_map(|part| part.bytes().chain([0])) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

impl Accepted {
    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(Error::io(path)(error)),
        };
        let ids = serde_json::from_str(&text).map_err(|error| Error::Config {
            path: path.to_owned(),
            message: error.to_string(),
        })?;
        Ok(Self { ids })
    }

    pub fn contains(&self, difference: &Difference) -> bool {
        self.ids.contains(&difference.id)
    }

    pub fn accept(&mut self, differences: &[Difference]) {
        self.ids.extend(differences.iter().map(|difference| difference.id.clone()));
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(Error::io(parent))?;
        }
        let text = serde_json::to_string_pretty(&self.ids).unwrap_or_default();
        fs::write(path, text).map_err(Error::io(path))
    }
}
