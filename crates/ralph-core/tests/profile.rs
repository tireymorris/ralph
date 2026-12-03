#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use ralph_core::error::Error;
use ralph_core::profile::{Profile, Source};

fn write(dir: &Path, file: &str, content: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn command<'a>(profile: &'a Profile, name: &str) -> (&'a str, Source) {
    let command = profile
        .commands
        .get(name)
        .unwrap_or_else(|| panic!("no {name} command in {profile:?}"));
    (command.run.as_str(), command.source)
}

#[test]
fn a_rust_repo_gets_cargo_commands_without_any_config() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");

    let profile = Profile::load(dir.path()).unwrap();

    assert_eq!(profile.stacks, ["rust"]);
    assert_eq!(
        (profile.tests[0].name.as_str(), profile.tests[0].near.as_deref()),
        ("cargo", Some("Cargo.toml"))
    );
    assert_eq!(command(&profile, "format"), ("cargo fmt --all --check", Source::Detected));
    assert!(command(&profile, "lint").0.starts_with("cargo clippy"));
}

#[test]
fn a_node_repo_uses_its_lockfiles_package_manager_and_only_scripts_that_exist() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "package.json",
        r#"{"scripts": {"test": "vitest", "prettier:check": "prettier -c ."}}"#,
    );
    write(dir.path(), "yarn.lock", "");

    let profile = Profile::load(dir.path()).unwrap();

    assert_eq!(command(&profile, "test").0, "yarn run test");
    assert_eq!(command(&profile, "format").0, "yarn run prettier:check");
    assert!(!profile.commands.contains_key("lint"));
}

#[test]
fn a_go_repo_and_a_ruby_repo_are_detected() {
    let go = tempfile::tempdir().unwrap();
    write(go.path(), "go.mod", "module x\n");
    assert_eq!(Profile::load(go.path()).unwrap().tests[0].run, "go test {dirs}");

    let ruby = tempfile::tempdir().unwrap();
    write(ruby.path(), "Gemfile", "");
    write(ruby.path(), "spec/x_spec.rb", "");
    write(ruby.path(), ".rubocop.yml", "");
    let profile = Profile::load(ruby.path()).unwrap();
    assert_eq!(profile.tests[0].run, "bundle exec rspec {files}");
    assert!(!profile.commands.contains_key("test"), "the whole suite is not a check");
    assert_eq!(command(&profile, "lint").0, "bundle exec rubocop");
}

#[test]
fn a_repo_that_tests_with_vitest_gets_a_runner_that_also_finds_related_tests() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "package.json",
        r#"{"scripts": {"test": "vitest"}, "devDependencies": {"vitest": "1"}}"#,
    );
    write(dir.path(), "yarn.lock", "");

    let profile = Profile::load(dir.path()).unwrap();

    let runner = &profile.tests[0];
    assert_eq!((runner.name.as_str(), runner.run.as_str()), ("vitest", "yarn vitest run {files}"));
    assert_eq!(
        runner.related.as_ref().unwrap().run,
        "yarn vitest related --run --passWithNoTests {files}"
    );
}

#[test]
fn a_test_command_in_the_config_is_used_as_it_is_and_runners_in_the_config_replace_detected_ones() {
    let whole = tempfile::tempdir().unwrap();
    write(whole.path(), "Gemfile", "");
    write(whole.path(), "spec/x_spec.rb", "");
    write(whole.path(), ".ralph/config.toml", "[commands]\ntest = \"bin/test\"\n");
    let profile = Profile::load(whole.path()).unwrap();
    assert_eq!(command(&profile, "test"), ("bin/test", Source::Config));
    assert!(profile.tests.is_empty());

    let own = tempfile::tempdir().unwrap();
    write(own.path(), "Gemfile", "");
    write(own.path(), "spec/x_spec.rb", "");
    let config = "[[tests]]\nname = \"minitest\"\nfiles = [\"test/**/*_test.rb\"]\nrun = \"bin/rails test {files}\"\n";
    write(own.path(), ".ralph/config.toml", config);
    let profile = Profile::load(own.path()).unwrap();
    assert_eq!(profile.tests.len(), 1);
    assert_eq!(profile.tests[0].name, "minitest");
}

#[test]
fn a_runner_that_cannot_be_given_files_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        ".ralph/config.toml",
        "[[tests]]\nname = \"all\"\nfiles = [\"spec/**\"]\nrun = \"rspec\"\n",
    );

    let error = Profile::load(dir.path()).unwrap_err();

    assert!(error.to_string().contains("`run` must contain {files}"), "{error}");
}

#[test]
fn repo_config_overrides_detected_commands_and_adds_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");
    write(
        dir.path(),
        ".ralph/config.toml",
        "[commands]\ntest = \"cargo nextest run\"\ntypecheck = \"cargo check\"\n",
    );

    let profile = Profile::load(dir.path()).unwrap();

    assert_eq!(command(&profile, "test"), ("cargo nextest run", Source::Config));
    assert_eq!(command(&profile, "typecheck"), ("cargo check", Source::Config));
    assert_eq!(command(&profile, "format").1, Source::Detected);
}

#[test]
fn convention_files_are_picked_up_and_configured_ones_must_exist() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "CLAUDE.md", "be nice");
    write(dir.path(), "docs/style.md", "style");
    write(dir.path(), ".ralph/config.toml", "[context]\nfiles = [\"docs/style.md\"]\n");

    let profile = Profile::load(dir.path()).unwrap();
    assert_eq!(profile.context_files, ["CLAUDE.md", "docs/style.md"]);

    write(dir.path(), ".ralph/config.toml", "[context]\nfiles = [\"docs/missing.md\"]\n");
    let err = Profile::load(dir.path()).unwrap_err();
    assert!(err.to_string().contains("docs/missing.md"), "{err}");
}

#[test]
fn a_mistyped_config_key_is_reported_with_the_file_name() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), ".ralph/config.toml", "[comands]\ntest = \"x\"\n");

    let err = Profile::load(dir.path()).unwrap_err();

    assert!(matches!(err, Error::Config { .. }));
    assert!(err.to_string().contains("config.toml"), "{err}");
    assert!(err.to_string().contains("comands"), "{err}");
}

#[test]
fn a_repo_with_no_known_stack_has_an_empty_profile() {
    let dir = tempfile::tempdir().unwrap();

    let profile = Profile::load(dir.path()).unwrap();

    assert!(profile.commands.is_empty());
    assert!(profile.stacks.is_empty());
}

#[test]
fn a_test_runner_is_only_detected_where_the_repository_shows_it_is_used() {
    let scripts = tempfile::tempdir().unwrap();
    write(scripts.path(), "requirements.txt", "requests\n");
    assert!(Profile::load(scripts.path()).unwrap().tests.is_empty());

    let tested = tempfile::tempdir().unwrap();
    write(tested.path(), "requirements.txt", "requests\npytest\n");
    assert_eq!(Profile::load(tested.path()).unwrap().tests[0].run, "pytest {files}");

    let rails = tempfile::tempdir().unwrap();
    write(rails.path(), "Gemfile", "");
    write(rails.path(), "bin/rails", "");
    write(rails.path(), "test/models/cart_test.rb", "");
    assert_eq!(Profile::load(rails.path()).unwrap().tests[0].run, "bin/rails test {files}");
}
