use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

const FILES: &str = "{files}";
const PATH: &str = "{path}";
const FOLDERS: &str = "{dirs}";
const TEST_PREFIX: &str = "test_";
const TEST_SUFFIXES: [&str; 5] = ["_spec", "_test", "Tests", "Test", "Spec"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TestRunner {
    pub name: String,
    pub files: Vec<String>,
    pub run: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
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

pub struct Tree<'a> {
    pub root: &'a Path,
    pub tracked: &'a [PathBuf],
    pub exists: &'a dyn Fn(&Path) -> bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub runner: String,
    pub command: String,
    pub written: Vec<String>,
    pub paired: Vec<String>,
    pub folders: Vec<String>,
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
        if !self.folders.is_empty() {
            parts.push(format!("the tests in {}", self.folders.join(", ")));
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
        if !self.run.contains(FILES) && !self.run.contains(FOLDERS) {
            return named(format!("`run` must contain {FILES} or {FOLDERS}"));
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
        Globs::new(&self.files).matches(file)
    }

    pub fn by_folder(&self) -> bool {
        self.run.contains(FOLDERS)
    }

    pub fn command(&self, files: &[String], exists: &dyn Fn(&Path) -> bool) -> String {
        let folders = self.folders(files.iter().map(Path::new), exists);
        self.run.replace(FILES, &quoted(files)).replace(FOLDERS, &quoted(&folders))
    }

    fn folders<'a>(&self, files: impl Iterator<Item = &'a Path>, exists: &dyn Fn(&Path) -> bool) -> Vec<String> {
        let mut folders = Vec::new();
        for file in files {
            let found = match &self.near {
                Some(marker) => file.ancestors().skip(1).find(|folder| exists(&folder.join(marker))),
                None => file.parent(),
            };
            let Some(found) = found else { continue };
            let shown = if found.as_os_str().is_empty() {
                ".".to_owned()
            } else {
                format!("./{}", found.to_string_lossy())
            };
            if !folders.contains(&shown) {
                folders.push(shown);
            }
        }
        folders
    }
}

pub fn written(runners: &[TestRunner], changed: &[PathBuf], tree: &Tree<'_>) -> Vec<Selected> {
    select(runners, changed, tree, false)
}

pub fn affected(runners: &[TestRunner], changed: &[PathBuf], tree: &Tree<'_>) -> Vec<Selected> {
    select(runners, changed, tree, true)
}

fn select(runners: &[TestRunner], changed: &[PathBuf], tree: &Tree<'_>, around: bool) -> Vec<Selected> {
    let present: Vec<&PathBuf> = changed.iter().filter(|file| (tree.exists)(file)).collect();
    let mut selected = Vec::new();
    for runner in runners {
        let tests = Globs::new(&runner.files);
        let (written, others): (Vec<&PathBuf>, Vec<&PathBuf>) = present.iter().partition(|file| tests.matches(file));
        if runner.by_folder() {
            let sources = Globs::new(&runner.sources);
            let touched = others.iter().filter(|file| around && sources.matches(file));
            let folders = runner.folders(written.iter().chain(touched).map(|file| file.as_path()), tree.exists);
            if !folders.is_empty() {
                selected.push(Selected {
                    runner: runner.name.clone(),
                    command: runner.run.replace(FOLDERS, &quoted(&folders)),
                    written: Vec::new(),
                    paired: Vec::new(),
                    folders,
                    sources: Vec::new(),
                });
            }
            continue;
        }
        let written = named(written.iter());
        let mut paired = Vec::new();
        if around {
            let known: Vec<&PathBuf> = tree.tracked.iter().filter(|file| tests.matches(file)).collect();
            for file in &others {
                let mut found: Vec<PathBuf> = runner.pairs.iter().filter_map(|pair| pair.test_for(file)).collect();
                found.retain(|test| (tree.exists)(test));
                if found.is_empty() {
                    found = named_after(file, &known);
                }
                for test in named(found.iter()) {
                    if !written.contains(&test) && !paired.contains(&test) {
                        paired.push(test);
                    }
                }
            }
        }
        if !written.is_empty() || !paired.is_empty() {
            let files: Vec<String> = written.iter().chain(&paired).cloned().collect();
            selected.push(Selected {
                runner: runner.name.clone(),
                command: runner.run.replace(FILES, &quoted(&files)),
                written,
                paired,
                folders: Vec::new(),
                sources: Vec::new(),
            });
        }
        let Some(related) = runner.related.as_ref().filter(|_| around) else {
            continue;
        };
        let wanted = Globs::new(&related.sources);
        let sources = named(others.iter().filter(|file| wanted.matches(file)));
        if !sources.is_empty() {
            let placed = named(sources.iter().map(|source| tree.root.join(source)));
            selected.push(Selected {
                runner: runner.name.clone(),
                command: related.run.replace(FILES, &quoted(&placed)),
                written: Vec::new(),
                paired: Vec::new(),
                folders: Vec::new(),
                sources,
            });
        }
    }
    selected
}

fn named_after(source: &Path, tests: &[&PathBuf]) -> Vec<PathBuf> {
    let (Some(subject), kind) = (stem(source), source.extension()) else {
        return Vec::new();
    };
    let folders = |file: &Path| -> Vec<String> {
        let parents = file.parent().into_iter().flat_map(Path::components);
        parents.map(|part| part.as_os_str().to_string_lossy().into_owned()).collect()
    };
    let here = folders(source);
    let shared = |test: &Path| {
        let there = folders(test);
        here.iter()
            .rev()
            .zip(there.iter().rev())
            .take_while(|(one, other)| one == other)
            .count()
    };
    let about = |test: &&&PathBuf| test.extension() == kind && stem(test).is_some_and(|name| tested(&name) == subject);
    let scored: Vec<(usize, &PathBuf)> = tests.iter().filter(about).map(|test| (shared(test), *test)).collect();
    let best = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
    if best == 0 && scored.len() > 1 {
        return Vec::new();
    }
    let closest = scored.into_iter().filter(|(score, _)| *score == best);
    closest.map(|(_, test)| test.clone()).collect()
}

fn stem(file: &Path) -> Option<String> {
    let name = file.file_name()?.to_string_lossy();
    name.split('.').next().filter(|stem| !stem.is_empty()).map(str::to_owned)
}

fn tested(name: &str) -> &str {
    let name = name.strip_prefix(TEST_PREFIX).unwrap_or(name);
    TEST_SUFFIXES
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix).filter(|rest| !rest.is_empty()))
        .unwrap_or(name)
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

struct Globs(Vec<Regex>);

impl Globs {
    fn new(globs: &[String]) -> Self {
        Self(globs.iter().filter_map(|glob| pattern(glob)).collect())
    }

    fn matches(&self, file: &Path) -> bool {
        let file = file.to_string_lossy();
        self.0.iter().any(|pattern| pattern.is_match(&file))
    }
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
