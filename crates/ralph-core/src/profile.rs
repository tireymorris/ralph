use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::config::{self, RepoConfig};
use crate::error::{Error, Result};
use crate::testing::TestRunner;

const CONVENTION_FILES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];
const TEST: &str = "test";
const SCRIPTS: &str = "js,jsx,ts,tsx,mjs,cjs";
const RUBY: &str = "**/*.rb **/*.rake **/Gemfile **/Rakefile";
const PRETTY: &str = "**/*.js **/*.jsx **/*.ts **/*.tsx **/*.mjs **/*.cjs **/*.vue **/*.svelte **/*.css **/*.scss **/*.less";
const CHECK_TIMEOUT_SECS: u64 = 1200;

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
    pub tests: Vec<TestRunner>,
    pub context_files: Vec<String>,
    pub check_timeout_secs: u64,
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

        profile.check_timeout_secs = config.checks.timeout_secs.unwrap_or(CHECK_TIMEOUT_SECS);
        for (name, run) in &config.commands {
            if run.trim().is_empty() {
                profile.commands.remove(name);
                continue;
            }
            let spec = CommandSpec {
                run: run.clone(),
                source: Source::Config,
            };
            profile.commands.insert(name.clone(), spec);
        }
        if let Some(problem) = config.tests.iter().find_map(TestRunner::problem) {
            return Err(Error::Config {
                path: config::config_path(repo),
                message: problem,
            });
        }
        profile.tests = if !config.tests.is_empty() {
            config.tests.clone()
        } else if config.commands.contains_key(TEST) {
            Vec::new()
        } else {
            [
                detect_rspec,
                detect_minitest,
                detect_cargo_tests,
                detect_go_tests,
                detect_node_tests,
                detect_pytest,
            ]
            .iter()
            .filter_map(|detect| detect(repo))
            .collect()
        };
        if !profile.tests.is_empty() {
            profile.commands.remove(TEST);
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
        lines.extend(
            self.tests
                .iter()
                .map(|runner| format!("Tests with {}: {} (only the ones a change needs)", runner.name, runner.run)),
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
        commands.push(("lint", format!("bundle exec rubocop --force-exclusion {{files: {RUBY}}}")));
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
    let depends = |name: &str| manifest["devDependencies"][name].is_string() || manifest["dependencies"][name].is_string();
    let exec = match manager {
        "pnpm" => "pnpm exec",
        "yarn" => "yarn",
        _ => "npx",
    };
    let prettier = depends("prettier").then(|| format!("{exec} prettier --check {{files: {PRETTY}}}"));
    let commands = [
        ("format", prettier.or_else(|| script(&["format:check", "prettier:check", "format"]))),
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
        commands.push(("format", "ruff format --check {files: **/*.py}".to_owned()));
        commands.push(("lint", "ruff check {files: **/*.py}".to_owned()));
    }
    Some(("python", commands))
}

fn runner(name: &str, files: &[&str], run: &str) -> TestRunner {
    TestRunner {
        name: name.to_owned(),
        files: files.iter().map(|glob| (*glob).to_owned()).collect(),
        run: run.to_owned(),
        near: None,
        example: None,
        at: None,
    }
}

fn mentions(repo: &Path, files: &[&str], word: &str) -> bool {
    let said = |file: &&str| fs::read_to_string(repo.join(file)).is_ok_and(|text| text.contains(word));
    files.iter().any(said)
}

fn detect_rspec(repo: &Path) -> Option<TestRunner> {
    let used = repo.join(".rspec").is_file() || repo.join("spec").is_dir();
    (repo.join("Gemfile").is_file() && used).then(|| TestRunner {
        at: Some("bundle exec rspec {lines}".to_owned()),
        ..runner("rspec", &["spec/**/*_spec.rb"], "bundle exec rspec {files}")
    })
}

fn detect_minitest(repo: &Path) -> Option<TestRunner> {
    if !repo.join("Gemfile").is_file() || !repo.join("test").is_dir() {
        return None;
    }
    let files = ["test/**/*_test.rb", "test/**/test_*.rb"];
    if repo.join("bin/rails").is_file() {
        return Some(TestRunner {
            at: Some("bin/rails test {lines}".to_owned()),
            ..runner("minitest", &files, "bin/rails test {files}")
        });
    }
    let run = "bundle exec ruby -Itest -Ilib -e 'ARGV.each { |file| require File.expand_path(file) }' {files}";
    Some(runner("minitest", &files, run))
}

fn detect_cargo_tests(repo: &Path) -> Option<TestRunner> {
    repo.join("Cargo.toml").is_file().then(|| TestRunner {
        near: Some("Cargo.toml".to_owned()),
        ..runner(
            "cargo",
            &["**/*.rs"],
            "for crate in {dirs}; do cargo test --manifest-path \"$crate/Cargo.toml\" || exit 1; done",
        )
    })
}

fn detect_go_tests(repo: &Path) -> Option<TestRunner> {
    repo.join("go.mod")
        .is_file()
        .then(|| runner("go", &["**/*_test.go"], "go test {dirs}"))
}

fn detect_node_tests(repo: &Path) -> Option<TestRunner> {
    let manifest: serde_json::Value = serde_json::from_str(&fs::read_to_string(repo.join("package.json")).ok()?).ok()?;
    let depends = |name: &str| manifest["devDependencies"][name].is_string() || manifest["dependencies"][name].is_string();
    let exec = [("pnpm-lock.yaml", "pnpm exec"), ("yarn.lock", "yarn")]
        .into_iter()
        .find_map(|(lockfile, exec)| repo.join(lockfile).is_file().then_some(exec))
        .unwrap_or("npx");
    let (name, run) = if depends("vitest") {
        ("vitest", "vitest run {files}")
    } else if depends("jest") {
        ("jest", "jest {files}")
    } else {
        return None;
    };
    let files = [
        format!("**/*.{{test,spec}}.{{{SCRIPTS}}}"),
        format!("**/__tests__/**/*.{{{SCRIPTS}}}"),
    ];
    Some(TestRunner {
        files: files.to_vec(),
        ..runner(name, &[], &format!("{exec} {run}"))
    })
}

fn detect_pytest(repo: &Path) -> Option<TestRunner> {
    let configured = ["pytest.ini", "conftest.py", "tests/conftest.py"];
    let declared = ["pyproject.toml", "requirements.txt", "requirements-dev.txt", "setup.cfg", "tox.ini"];
    let used = configured.iter().any(|file| repo.join(file).is_file()) || mentions(repo, &declared, "pytest");
    used.then(|| runner("pytest", &["**/test_*.py", "**/*_test.py"], "pytest {files}"))
}
