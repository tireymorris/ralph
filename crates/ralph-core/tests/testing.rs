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
