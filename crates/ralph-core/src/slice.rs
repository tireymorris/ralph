use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slice {
    pub name: String,
    pub outcome: String,
    pub tests: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SliceList {
    #[serde(default, rename = "slice")]
    slices: Vec<Slice>,
}

pub fn parse(text: &str) -> Result<Vec<Slice>, String> {
    let body: Vec<&str> = text.lines().filter(|line| !line.trim_start().starts_with("```")).collect();
    let list: SliceList = toml::from_str(&body.join("\n")).map_err(|error| error.message().to_owned())?;
    if list.slices.is_empty() {
        return Err("there are no [[slice]] entries".into());
    }
    let mut names = BTreeSet::new();
    for slice in &list.slices {
        let name = slice.name.trim();
        if name.is_empty() {
            return Err("a slice has no name".into());
        }
        if !names.insert(name.to_lowercase()) {
            return Err(format!("two slices are named {name:?}"));
        }
        if slice.outcome.trim().is_empty() {
            return Err(format!("{name:?} has no outcome"));
        }
        if slice.tests.iter().all(|test| test.trim().is_empty()) {
            return Err(format!("{name:?} has no tests"));
        }
    }
    Ok(list.slices)
}

pub fn describe(slices: &[Slice]) -> String {
    let listed: Vec<String> = slices
        .iter()
        .enumerate()
        .map(|(index, slice)| {
            let tests: Vec<String> = slice.tests.iter().map(|test| format!("   - {test}")).collect();
            format!("{}. {}  \n   {}\n{}", index + 1, slice.name, slice.outcome, tests.join("\n"))
        })
        .collect();
    listed.join("\n")
}
