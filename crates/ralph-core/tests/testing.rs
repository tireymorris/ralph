#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ralph_core::testing::{self, Scope, Selected, TestRunner};

fn runner(name: &str, files: &str, run: &str) -> TestRunner {
    TestRunner {
        name: name.into(),
        files: vec![files.into()],
        run: run.into(),
        near: None,
        example: None,
        at: None,
    }
}

fn rspec() -> TestRunner {
    runner("rspec", "spec/**/*_spec.rb", "bundle exec rspec {files}")
}

fn vitest() -> TestRunner {
    runner("vitest", "**/*.{test,spec}.{js,ts}", "yarn vitest run {files}")
}

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

fn selected(runners: &[TestRunner], on_disk: &[&str], changed: &[&str], mapped: &[&str]) -> Vec<Selected> {
    let exists = |file: &Path| on_disk.iter().any(|known| Path::new(known) == file);
    testing::select(runners, &paths(changed), &paths(mapped), &exists)
}

fn commands(selected: &[Selected]) -> Vec<&str> {
    selected.iter().map(|tests| tests.command.as_str()).collect()
}

const RAILS: [&str; 5] = [
    "spec/models/trip_spec.rb",
    "spec/requests/trips_spec.rb",
    "app/models/trip.rb",
    "app/javascript/footer.vue",
    "spec/javascript/footer.spec.js",
];

#[test]
fn the_test_files_a_change_wrote_are_run_each_by_the_runner_they_belong_to() {
    let changed = ["spec/models/trip_spec.rb", "app/models/trip.rb", "spec/javascript/footer.spec.js"];

    let selected = selected(&[rspec(), vitest()], &RAILS, &changed, &[]);

    assert_eq!(
        commands(&selected),
        [
            "bundle exec rspec 'spec/models/trip_spec.rb'",
            "yarn vitest run 'spec/javascript/footer.spec.js'"
        ]
    );
}

#[test]
fn the_tests_found_to_exercise_the_change_are_run_with_the_ones_it_wrote() {
    let changed = ["spec/models/trip_spec.rb", "app/models/trip.rb"];
    let mapped = ["spec/requests/trips_spec.rb", "spec/models/trip_spec.rb"];

    let selected = selected(&[rspec(), vitest()], &RAILS, &changed, &mapped);

    assert_eq!(
        commands(&selected),
        ["bundle exec rspec 'spec/models/trip_spec.rb' 'spec/requests/trips_spec.rb'"]
    );
    assert_eq!(
        selected[0].describe(),
        "rspec: 1 test file the change wrote or edited (spec/models/trip_spec.rb); 1 test file found to exercise the code it touched (spec/requests/trips_spec.rb)"
    );
}

#[test]
fn a_runner_that_tests_by_folder_is_given_the_folders_of_the_tests() {
    let go = runner("go", "**/*_test.go", "go test {dirs}");
    let on_disk = ["cart/cart_test.go", "orders/orders_test.go", "main_test.go"];

    let selected = selected(&[go], &on_disk, &["cart/cart_test.go"], &["orders/orders_test.go", "main_test.go"]);

    assert_eq!(commands(&selected), ["go test './cart' './orders' '.'"]);
}

#[test]
fn a_runner_that_tests_by_package_is_given_the_package_each_file_belongs_to() {
    let cargo = TestRunner {
        near: Some("Cargo.toml".into()),
        ..runner("cargo", "**/*.rs", "cargo test {dirs}")
    };
    let on_disk = [
        "Cargo.toml",
        "crates/core/Cargo.toml",
        "crates/core/src/deep/cart.rs",
        "crates/core/tests/cart.rs",
    ];

    let selected = selected(
        &[cargo],
        &on_disk,
        &["crates/core/src/deep/cart.rs", "crates/core/tests/cart.rs"],
        &[],
    );

    assert_eq!(commands(&selected), ["cargo test './crates/core'"]);
}

#[test]
fn a_deleted_file_and_a_file_no_runner_knows_select_nothing() {
    let changed = ["spec/models/gone_spec.rb", "README.md"];

    assert_eq!(
        selected(
            &[rspec(), vitest()],
            &RAILS,
            &changed,
            &["spec/models/gone_spec.rb", "app/models/trip.rb"]
        ),
        []
    );
}

#[test]
fn a_check_that_takes_files_is_given_the_changed_ones_it_applies_to() {
    let exists = |file: &Path| file != Path::new("app/gone.rb");
    let changed = paths(&["app/cart.rb", "app/gone.rb", "app/cart.js", "README.md"]);

    let lint = testing::scope("rubocop {files: **/*.rb **/Gemfile}", &changed, &exists);
    let format = testing::scope("prettier --check {files}", &paths(&["app/cart.js"]), &exists);

    assert_eq!(lint, Scope::Files("rubocop 'app/cart.rb'".into()));
    assert_eq!(format, Scope::Files("prettier --check 'app/cart.js'".into()));
    assert_eq!(
        testing::scope("rubocop {files: **/*.rb}", &paths(&["README.md"]), &exists),
        Scope::Nothing
    );
    assert_eq!(testing::scope("cargo fmt --check", &changed, &exists), Scope::Everything);
}

fn rspec_at() -> TestRunner {
    TestRunner {
        at: Some("bundle exec rspec {lines}".into()),
        ..rspec()
    }
}

fn written(runners: &[TestRunner], on_disk: &[&str], changed: &[&str], added: &[(&str, &[u32])]) -> Vec<Selected> {
    let exists = |file: &Path| on_disk.iter().any(|known| Path::new(known) == file);
    let lines = |file: &Path| {
        added
            .iter()
            .find(|(known, _)| Path::new(known) == file)
            .map(|(_, lines)| lines.to_vec())
            .unwrap_or_default()
    };
    testing::select_written(runners, &paths(changed), &lines, &exists)
}

#[test]
fn a_runner_that_runs_tests_by_line_is_given_the_lines_the_change_wrote() {
    let changed = ["spec/requests/trips_spec.rb", "app/models/trip.rb"];

    let selected = written(&[rspec_at()], &RAILS, &changed, &[("spec/requests/trips_spec.rb", &[412, 430])]);

    assert_eq!(
        commands(&selected),
        ["bundle exec rspec 'spec/requests/trips_spec.rb:412' 'spec/requests/trips_spec.rb:430'"]
    );
    assert_eq!(
        selected[0].describe(),
        "rspec: 2 places the change wrote or edited in 1 test file (spec/requests/trips_spec.rb:412, spec/requests/trips_spec.rb:430)"
    );
}

#[test]
fn a_new_test_file_and_one_with_many_changed_lines_are_run_whole_beside_the_places() {
    let changed = ["spec/requests/trips_spec.rb", "spec/models/trip_spec.rb", "app/models/trip.rb"];
    let many: Vec<u32> = (1..=41).collect();

    let selected = written(&[rspec_at()], &RAILS, &changed, &[("spec/requests/trips_spec.rb", &many)]);

    assert_eq!(
        commands(&selected),
        ["bundle exec rspec 'spec/requests/trips_spec.rb' 'spec/models/trip_spec.rb'"]
    );

    let selected = written(&[rspec_at()], &RAILS, &changed, &[("spec/requests/trips_spec.rb", &[7])]);

    assert_eq!(
        commands(&selected),
        [
            "bundle exec rspec 'spec/requests/trips_spec.rb:7'",
            "bundle exec rspec 'spec/models/trip_spec.rb'"
        ]
    );
}

#[test]
fn a_runner_without_at_runs_the_files_the_change_wrote_whole() {
    let changed = ["spec/requests/trips_spec.rb"];

    let selected = written(&[rspec()], &RAILS, &changed, &[("spec/requests/trips_spec.rb", &[412])]);

    assert_eq!(commands(&selected), ["bundle exec rspec 'spec/requests/trips_spec.rb'"]);
}

#[test]
fn at_must_say_where_the_lines_go() {
    let runner = TestRunner {
        at: Some("bundle exec rspec".into()),
        ..rspec()
    };

    assert_eq!(runner.problem().unwrap(), "the test runner rspec: `at` must contain {lines}");
}

#[test]
fn the_lines_a_change_added_leave_out_blank_lines_deletions_and_new_files() {
    let repo = ralph_core::testkit::git_repo();
    let dir = repo.path();
    let git = |args: &[&str]| ralph_core::testkit::git(dir, args);
    std::fs::write(dir.join("a_spec.rb"), "one\ntwo\nthree\nfour\n").unwrap();
    std::fs::write(dir.join("gone_spec.rb"), "one\ntwo\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    let base = base.trim();
    std::fs::write(dir.join("a_spec.rb"), "one\nTWO\n\nthree\nfour\nfive\n").unwrap();
    std::fs::write(dir.join("gone_spec.rb"), "one\n").unwrap();
    std::fs::write(dir.join("new_spec.rb"), "one\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "tests"]);

    let added = |file: &str| ralph_core::git::added_lines(dir, base, Path::new(file)).unwrap();

    assert_eq!(added("a_spec.rb"), [2, 6]);
    assert!(added("gone_spec.rb").is_empty());
    assert!(added("new_spec.rb").is_empty());
}
