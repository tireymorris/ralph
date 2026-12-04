use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

const FILES: &str = "{files}";
const FOLDERS: &str = "{dirs}";
const LINES: &str = "{lines}";
/// More changed lines than this in one file run the whole file instead.
const MOST_LINES: usize = 40;
const SCOPED: &str = r"\{files(?::([^}]*))?\}";
const PROSE: [&str; 5] = ["md", "markdown", "txt", "rst", "adoc"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TestRunner {
    pub name: String,
    pub files: Vec<String>,
    pub run: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub runner: String,
    pub command: String,
    pub written: Vec<String>,
    pub mapped: Vec<String>,
    pub folders: Vec<String>,
    pub places: Vec<String>,
}

impl Selected {
    pub fn describe(&self) -> String {
        if !self.places.is_empty() {
            let places = if self.places.len() == 1 {
                "1 place".to_owned()
            } else {
                format!("{} places", self.places.len())
            };
            return format!(
                "{}: {places} the change wrote or edited in {} ({})",
                self.runner,
                counted(self.written.len()),
                self.places.join(", ")
            );
        }
        let mut parts = Vec::new();
        if !self.written.is_empty() {
            parts.push(format!(
                "{} the change wrote or edited ({})",
                counted(self.written.len()),
                self.written.join(", ")
            ));
        }
        if !self.mapped.is_empty() {
            parts.push(format!(
                "{} found to exercise the code it touched ({})",
                counted(self.mapped.len()),
                self.mapped.join(", ")
            ));
        }
        let run = if self.folders.is_empty() {
            String::new()
        } else {
            format!(", run as the tests in {}", self.folders.join(", "))
        };
        format!("{}: {}{run}", self.runner, parts.join("; "))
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
        if self.at.as_ref().is_some_and(|at| !at.contains(LINES)) {
            return named(format!("`at` must contain {LINES}"));
        }
        None
    }

    pub fn is_test(&self, file: &Path) -> bool {
        Globs::new(&self.files).matches(file)
    }

    pub fn command(&self, files: &[String], exists: &dyn Fn(&Path) -> bool) -> String {
        let folders = self.folders(files, exists);
        self.run.replace(FILES, &quoted(files)).replace(FOLDERS, &quoted(&folders))
    }

    fn folders(&self, files: &[String], exists: &dyn Fn(&Path) -> bool) -> Vec<String> {
        let mut folders = Vec::new();
        for file in files.iter().filter(|_| self.run.contains(FOLDERS)).map(Path::new) {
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

#[derive(Debug, PartialEq, Eq)]
pub enum Scope {
    Everything,
    Nothing,
    Files(String),
}

pub fn scope(run: &str, changed: &[PathBuf], exists: &dyn Fn(&Path) -> bool) -> Scope {
    let Some((placeholder, globs)) = scoped(run) else {
        return Scope::Everything;
    };
    let files = named(changed.iter().filter(|file| exists(file) && globs.covers(file)));
    if files.is_empty() {
        return Scope::Nothing;
    }
    Scope::Files(run.replace(&placeholder, &quoted(&files)))
}

pub fn applies_to<'a>(run: &str, files: &'a [PathBuf]) -> Option<Vec<&'a PathBuf>> {
    let (_, globs) = scoped(run)?;
    Some(files.iter().filter(|file| globs.covers(file)).collect())
}

fn scoped(run: &str) -> Option<(String, Globs)> {
    let found = Regex::new(SCOPED).ok()?.captures(run)?;
    let globs: Vec<String> = found
        .get(1)
        .map_or("", |globs| globs.as_str())
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Some((found[0].to_owned(), Globs::new(&globs)))
}

pub fn is_prose(file: &Path) -> bool {
    let extension = file.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    extension.is_some_and(|extension| PROSE.contains(&extension.as_str()))
}

pub fn is_test(runners: &[TestRunner], file: &Path) -> bool {
    runners.iter().any(|runner| runner.is_test(file))
}

/// The tests a change wrote, run where it wrote them: a runner with `at` is given the
/// `file:line` places the change added or changed, and runs any other file, new or not,
/// whole. `added` gives the lines of a file the change added, empty for a new file.
pub fn select_written(
    runners: &[TestRunner],
    changed: &[PathBuf],
    added: &dyn Fn(&Path) -> Vec<u32>,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<Selected> {
    let mut selected = Vec::new();
    for runner in runners {
        let tests = Globs::new(&runner.files);
        let written: Vec<&PathBuf> = changed.iter().filter(|file| tests.matches(file) && exists(file)).collect();
        let mut whole = Vec::new();
        let mut placed = Vec::new();
        let mut places = Vec::new();
        for file in written {
            let lines = runner.at.as_ref().map(|_| added(file)).unwrap_or_default();
            if lines.is_empty() || lines.len() > MOST_LINES {
                whole.push(file);
                continue;
            }
            let name = file.to_string_lossy();
            places.extend(lines.iter().map(|line| format!("{name}:{line}")));
            placed.push(name.into_owned());
        }
        if !places.is_empty()
            && let Some(at) = &runner.at
        {
            selected.push(Selected {
                runner: runner.name.clone(),
                command: at.replace(LINES, &quoted(&places)),
                written: placed,
                mapped: Vec::new(),
                folders: Vec::new(),
                places,
            });
        }
        if !whole.is_empty() {
            let files = named(whole.into_iter());
            selected.push(Selected {
                runner: runner.name.clone(),
                command: runner.command(&files, exists),
                folders: runner.folders(&files, exists),
                written: files,
                mapped: Vec::new(),
                places: Vec::new(),
            });
        }
    }
    selected
}

pub fn select(runners: &[TestRunner], changed: &[PathBuf], mapped: &[PathBuf], exists: &dyn Fn(&Path) -> bool) -> Vec<Selected> {
    let mut selected = Vec::new();
    for runner in runners {
        let tests = Globs::new(&runner.files);
        let chosen = |files: &[PathBuf]| named(files.iter().filter(|file| tests.matches(file) && exists(file)));
        let written = chosen(changed);
        let mut mapped = chosen(mapped);
        mapped.retain(|test| !written.contains(test));
        mapped.dedup();
        if written.is_empty() && mapped.is_empty() {
            continue;
        }
        let files: Vec<String> = written.iter().chain(&mapped).cloned().collect();
        selected.push(Selected {
            runner: runner.name.clone(),
            command: runner.command(&files, exists),
            folders: runner.folders(&files, exists),
            written,
            mapped,
            places: Vec::new(),
        });
    }
    selected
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

    fn covers(&self, file: &Path) -> bool {
        self.0.is_empty() || self.matches(file)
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
