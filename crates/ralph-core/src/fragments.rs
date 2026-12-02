use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;

use minijinja::{Environment, UndefinedBehavior};
use serde::Serialize;

use crate::config;
use crate::error::{Error, Result};

const EXTENSION: &str = "md";
const BUILTIN: [(&str, &str); 19] = [
    ("address-review", include_str!("../fragments/address-review.md")),
    ("clarify", include_str!("../fragments/clarify.md")),
    ("commit-rules", include_str!("../fragments/commit-rules.md")),
    ("conventions", include_str!("../fragments/conventions.md")),
    ("design", include_str!("../fragments/design.md")),
    ("fix", include_str!("../fragments/fix.md")),
    ("fix-flow", include_str!("../fragments/fix-flow.md")),
    ("flows", include_str!("../fragments/flows.md")),
    ("implement", include_str!("../fragments/implement.md")),
    ("pr-description", include_str!("../fragments/pr-description.md")),
    ("prototype", include_str!("../fragments/prototype.md")),
    ("repo-context", include_str!("../fragments/repo-context.md")),
    ("review", include_str!("../fragments/review.md")),
    ("slices", include_str!("../fragments/slices.md")),
    ("task", include_str!("../fragments/task.md")),
    ("tdd", include_str!("../fragments/tdd.md")),
    ("tests-must-fail", include_str!("../fragments/tests-must-fail.md")),
    ("triage", include_str!("../fragments/triage.md")),
    ("write-tests", include_str!("../fragments/write-tests.md")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FragmentSource {
    Builtin,
    User,
    Repo,
}

impl FragmentSource {
    pub fn label(self) -> &'static str {
        match self {
            FragmentSource::Builtin => "built-in",
            FragmentSource::User => "user",
            FragmentSource::Repo => "repo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FragmentInfo {
    pub name: String,
    pub source: FragmentSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FragmentDetail {
    pub name: String,
    pub source: FragmentSource,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Fragments {
    entries: Arc<BTreeMap<String, (FragmentSource, String)>>,
}

impl Fragments {
    pub fn load(repo: &Path, user_dir: Option<&Path>) -> Result<Self> {
        let mut entries: BTreeMap<String, (FragmentSource, String)> = BUILTIN
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (FragmentSource::Builtin, text.trim_end().to_owned())))
            .collect();
        if let Some(user_dir) = user_dir {
            read_layer(&user_dir.join("fragments"), FragmentSource::User, &mut entries)?;
        }
        read_layer(&config::config_dir(repo).join("fragments"), FragmentSource::Repo, &mut entries)?;
        Ok(Self {
            entries: Arc::new(entries),
        })
    }

    pub fn list(&self) -> Vec<FragmentInfo> {
        self.entries
            .iter()
            .map(|(name, (source, _))| FragmentInfo {
                name: name.clone(),
                source: *source,
            })
            .collect()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Result<FragmentDetail> {
        let (source, text) = self.entries.get(name).ok_or_else(|| missing(name))?;
        Ok(FragmentDetail {
            name: name.to_owned(),
            source: *source,
            text: text.clone(),
        })
    }

    pub fn text(&self, name: &str) -> Result<&str> {
        self.entries.get(name).map(|(_, text)| text.as_str()).ok_or_else(|| missing(name))
    }

    pub fn render(&self, name: &str, context: &impl Serialize) -> Result<String> {
        if !self.contains(name) {
            return Err(missing(name));
        }
        let entries = Arc::clone(&self.entries);
        let mut env = Environment::new();
        env.set_undefined_behavior(UndefinedBehavior::Strict);
        env.set_loader(move |name| Ok(entries.get(name).map(|(_, text)| text.clone())));
        let failed = |err: minijinja::Error| Error::Fragment {
            name: name.to_owned(),
            message: format!("{err:#}"),
        };
        env.get_template(name).map_err(failed)?.render(context).map_err(failed)
    }
}

fn missing(name: &str) -> Error {
    Error::Fragment {
        name: name.to_owned(),
        message: "no such fragment".to_owned(),
    }
}

fn read_layer(dir: &Path, source: FragmentSource, entries: &mut BTreeMap<String, (FragmentSource, String)>) -> Result<()> {
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(Error::io(dir)(err)),
    };
    for entry in listing {
        let path = entry.map_err(Error::io(dir))?.path();
        let (Some(stem), Some(extension)) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|e| e.to_str())) else {
            continue;
        };
        if extension == EXTENSION {
            let text = fs::read_to_string(&path).map_err(Error::io(&path))?;
            entries.insert(stem.to_owned(), (source, text.trim_end().to_owned()));
        }
    }
    Ok(())
}
