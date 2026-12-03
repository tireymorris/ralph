use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

const FILES: &str = "{files}";
const PATH: &str = "{path}";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TestRunner {
    pub name: String,
    pub files: Vec<String>,
    pub run: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pairs: Vec<Pair>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<Related>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub source: String,
    pub test: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Related {
    pub sources: Vec<String>,
    pub run: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub runner: String,
    pub command: String,
    pub written: Vec<String>,
    pub paired: Vec<String>,
    pub sources: Vec<String>,
}

impl Selected {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.written.is_empty() {
            parts.push(format!(
                "{} the change wrote or edited ({})",
                counted(self.written.len()),
                self.written.join(", ")
            ));
        }
        if !self.paired.is_empty() {
            parts.push(format!(
                "{} for code it touched ({})",
                counted(self.paired.len()),
                self.paired.join(", ")
            ));
        }
        if !self.sources.is_empty() {
            parts.push(format!("whatever {} finds related to {}", self.runner, self.sources.join(", ")));
        }
        format!("{}: {}", self.runner, parts.join("; "))
    }
}

fn counted(files: usize) -> String {
    if files == 1 {
        "1 test file".to_owned()
    } else {
        format!("{files} test files")
    }
}

impl TestRunner {
    pub fn problem(&self) -> Option<String> {
        let named = |problem: String| Some(format!("the test runner {}: {problem}", self.name));
        if self.files.is_empty() {
            return named("`files` must say which files are its tests".to_owned());
        }
        if !self.run.contains(FILES) {
            return named(format!("`run` must contain {FILES}"));
        }
        if let Some(pair) = self
            .pairs
            .iter()
            .find(|pair| !pair.source.contains(PATH) || !pair.test.contains(PATH))
        {
            return named(format!("the pair {} needs {PATH} on both sides", pair.source));
        }
        match &self.related {
            Some(related) if !related.run.contains(FILES) => named(format!("`related.run` must contain {FILES}")),
            _ => None,
        }
    }

    pub fn is_test(&self, file: &Path) -> bool {
        matches_any(&self.files, file)
    }

    pub fn command(&self, files: &[String]) -> String {
        self.run.replace(FILES, &quoted(files))
    }
}

pub fn written(runners: &[TestRunner], changed: &[PathBuf], exists: &dyn Fn(&Path) -> bool) -> Vec<Selected> {
    select(runners, changed, exists, None)
}

pub fn affected(runners: &[TestRunner], changed: &[PathBuf], exists: &dyn Fn(&Path) -> bool, root: &Path) -> Vec<Selected> {
    select(runners, changed, exists, Some(root))
}

fn select(runners: &[TestRunner], changed: &[PathBuf], exists: &dyn Fn(&Path) -> bool, around: Option<&Path>) -> Vec<Selected> {
    let present: Vec<&PathBuf> = changed.iter().filter(|file| exists(file)).collect();
    let mut selected = Vec::new();
    for runner in runners {
        let written = named(present.iter().filter(|file| runner.is_test(file)));
        let mut paired = Vec::new();
        let mut sources = Vec::new();
        if around.is_some() {
            for file in present.iter().filter(|file| !runner.is_test(file)) {
                let tests = runner
                    .pairs
                    .iter()
                    .filter_map(|pair| pair.test_for(file))
                    .filter(|test| exists(test));
                for test in named(tests.collect::<Vec<_>>().iter()) {
                    if !written.contains(&test) && !paired.contains(&test) {
                        paired.push(test);
                    }
                }
            }
            if let Some(related) = &runner.related {
                sources = named(
                    present
                        .iter()
                        .filter(|file| !runner.is_test(file) && matches_any(&related.sources, file)),
                );
            }
        }
        if !written.is_empty() || !paired.is_empty() {
            let files: Vec<String> = written.iter().chain(&paired).cloned().collect();
            selected.push(Selected {
                runner: runner.name.clone(),
                command: runner.command(&files),
                written,
                paired,
                sources: Vec::new(),
            });
        }
        if let (Some(related), Some(root), false) = (&runner.related, around, sources.is_empty()) {
            let placed = named(sources.iter().map(|source| root.join(source)));
            selected.push(Selected {
                runner: runner.name.clone(),
                command: related.run.replace(FILES, &quoted(&placed)),
                written: Vec::new(),
                paired: Vec::new(),
                sources,
            });
        }
    }
    selected
}

impl Pair {
    fn test_for(&self, file: &Path) -> Option<PathBuf> {
        let (before, after) = self.source.split_once(PATH)?;
        let pattern = format!("^{}(?P<path>.+){}$", regex::escape(before), regex::escape(after));
        let found = Regex::new(&pattern)
            .ok()?
            .captures(&file.to_string_lossy())?
            .name("path")?
            .as_str()
            .to_owned();
        Some(PathBuf::from(self.test.replace(PATH, &found)))
    }
}

fn named<P: AsRef<Path>>(files: impl Iterator<Item = P>) -> Vec<String> {
    files.map(|file| file.as_ref().to_string_lossy().into_owned()).collect()
}

fn quoted(files: &[String]) -> String {
    let quote = |file: &String| format!("'{}'", file.replace('\'', "'\\''"));
    files.iter().map(quote).collect::<Vec<_>>().join(" ")
}

fn matches_any(globs: &[String], file: &Path) -> bool {
    let file = file.to_string_lossy();
    globs
        .iter()
        .any(|glob| pattern(glob).is_some_and(|pattern| pattern.is_match(&file)))
}

fn pattern(glob: &str) -> Option<Regex> {
    let mut regex = String::from("^");
    let mut rest = glob;
    let mut choosing = false;
    while let Some(next) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            regex.push_str("(?:.*/)?");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("**") {
            regex.push_str(".*");
            rest = after;
        } else {
            match next {
                '*' => regex.push_str("[^/]*"),
                '{' => {
                    choosing = true;
                    regex.push_str("(?:");
                }
                '}' if choosing => {
                    choosing = false;
                    regex.push(')');
                }
                ',' if choosing => regex.push('|'),
                other => regex.push_str(&regex::escape(&other.to_string())),
            }
            rest = &rest[next.len_utf8()..];
        }
    }
    regex.push('$');
    Regex::new(&regex).ok()
}
