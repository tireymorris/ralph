use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::config::{self, RepoConfig};
use crate::error::{Error, Result};

const CONVENTION_FILES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Detected,
    Config,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Detected => "detected",
            Source::Config => "config",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandSpec {
    pub run: String,
    pub source: Source,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Profile {
    pub stacks: Vec<String>,
    pub commands: BTreeMap<String, CommandSpec>,
    pub context_files: Vec<String>,
}

impl Profile {
    pub fn load(repo: &Path) -> Result<Self> {
        Self::from_config(repo, &RepoConfig::load(repo)?)
    }

    pub fn from_config(repo: &Path, config: &RepoConfig) -> Result<Self> {
        let mut profile = Self::default();
        for detect in [detect_rust, detect_go, detect_ruby, detect_node, detect_python] {
            if let Some((stack, commands)) = detect(repo) {
                profile.stacks.push(stack.to_owned());
                for (name, run) in commands {
                    profile.commands.entry(name.to_owned()).or_insert(CommandSpec {
                        run,
                        source: Source::Detected,
                    });
                }
            }
        }
        profile.context_files = CONVENTION_FILES
            .iter()
            .filter(|file| repo.join(file).is_file())
            .map(|file| (*file).to_owned())
            .collect();

        for (name, run) in &config.commands {
            let spec = CommandSpec {
                run: run.clone(),
                source: Source::Config,
            };
            profile.commands.insert(name.clone(), spec);
        }
        for file in &config.context.files {
            if !repo.join(file).is_file() {
                let message = format!("context file {file:?} does not exist");
                return Err(Error::Config {
                    path: config::config_path(repo),
                    message,
                });
            }
            if !profile.context_files.contains(file) {
                profile.context_files.push(file.clone());
            }
        }
        Ok(profile)
    }

    pub fn describe(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "Built with: {}",
            if self.stacks.is_empty() {
                "nothing Ralph recognises".to_owned()
            } else {
                self.stacks.join(", ")
            }
        )];
        lines.extend(
            self.commands
                .iter()
                .map(|(name, command)| format!("{}: {} ({})", capitalised(name), command.run, command.source.label())),
        );
        lines.extend(self.context_files.iter().map(|file| format!("Reads: {file}")));
        lines
    }
}

fn capitalised(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

type Detected = (&'static str, Vec<(&'static str, String)>);

fn detect_rust(repo: &Path) -> Option<Detected> {
    repo.join("Cargo.toml").is_file().then(|| {
        let commands = vec![
            ("format", "cargo fmt --all --check".to_owned()),
            ("lint", "cargo clippy --workspace --all-targets -- -D warnings".to_owned()),
            ("test", "cargo test --workspace".to_owned()),
        ];
        ("rust", commands)
    })
}

fn detect_go(repo: &Path) -> Option<Detected> {
    repo.join("go.mod").is_file().then(|| {
        let commands = vec![
            ("format", "test -z \"$(gofmt -l .)\"".to_owned()),
            ("lint", "go vet ./...".to_owned()),
            ("test", "go test ./...".to_owned()),
        ];
        ("go", commands)
    })
}

fn detect_ruby(repo: &Path) -> Option<Detected> {
    if !repo.join("Gemfile").is_file() {
        return None;
    }
    let mut commands = Vec::new();
    if repo.join("spec").is_dir() {
        commands.push(("test", "bundle exec rspec".to_owned()));
    } else if repo.join("bin/rails").is_file() {
        commands.push(("test", "bin/rails test".to_owned()));
    }
    if repo.join(".rubocop.yml").is_file() {
        commands.push(("lint", "bundle exec rubocop".to_owned()));
    }
    Some(("ruby", commands))
}

fn detect_node(repo: &Path) -> Option<Detected> {
    let manifest: serde_json::Value = serde_json::from_str(&fs::read_to_string(repo.join("package.json")).ok()?).ok()?;
    let manager = [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn")]
        .into_iter()
        .find_map(|(lockfile, manager)| repo.join(lockfile).is_file().then_some(manager))
        .unwrap_or("npm");
    let script = |candidates: &[&str]| {
        candidates
            .iter()
            .find(|name| manifest["scripts"][**name].is_string())
            .map(|name| format!("{manager} run {name}"))
    };
    let commands = [
        ("format", script(&["format:check", "prettier:check", "format"])),
        ("lint", script(&["lint"])),
        ("test", script(&["test"])),
    ];
    Some(("node", commands.into_iter().filter_map(|(name, run)| Some((name, run?))).collect()))
}

fn detect_python(repo: &Path) -> Option<Detected> {
    let pyproject = fs::read_to_string(repo.join("pyproject.toml")).ok();
    if pyproject.is_none() && !repo.join("requirements.txt").is_file() {
        return None;
    }
    let mut commands = vec![("test", "pytest".to_owned())];
    if pyproject.is_some_and(|text| text.contains("ruff")) {
        commands.push(("format", "ruff format --check .".to_owned()));
        commands.push(("lint", "ruff check .".to_owned()));
    }
    Some(("python", commands))
}
