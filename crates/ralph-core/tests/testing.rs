#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ralph_core::testing::{self, Pair, Related, TestRunner};

fn rspec() -> TestRunner {
    TestRunner {
        name: "rspec".into(),
        files: vec!["spec/**/*_spec.rb".into()],
        run: "bundle exec rspec {files}".into(),
        pairs: vec![Pair {
            source: "app/{path}.rb".into(),
            test: "spec/{path}_spec.rb".into(),
        }],
        related: None,
    }
}

fn vitest() -> TestRunner {
    TestRunner {
        name: "vitest".into(),
        files: vec!["**/*.{test,spec}.{js,ts}".into()],
        run: "yarn vitest run {files}".into(),
        pairs: Vec::new(),
        related: Some(Related {
            sources: vec!["**/*.{js,ts,vue}".into()],
            run: "yarn vitest related --run {files}".into(),
        }),
    }
}

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

const ON_DISK: [&str; 5] = [
    "spec/models/trip_spec.rb",
    "spec/models/client_spec.rb",
    "app/models/client.rb",
    "app/javascript/footer.vue",
    "spec/javascript/footer.spec.js",
];

fn exists(file: &Path) -> bool {
    ON_DISK.iter().any(|known| Path::new(known) == file)
}

#[test]
fn before_the_change_is_made_only_the_tests_it_wrote_are_run() {
    let changed = paths(&["spec/models/trip_spec.rb", "app/models/client.rb", "spec/javascript/footer.spec.js"]);

    let selected = testing::written(&[rspec(), vitest()], &changed, &exists);

    let commands: Vec<&str> = selected.iter().map(|tests| tests.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "bundle exec rspec 'spec/models/trip_spec.rb'",
            "yarn vitest run 'spec/javascript/footer.spec.js'"
        ]
    );
}

#[test]
fn afterwards_the_tests_for_the_code_it_touched_are_run_as_well() {
    let changed = paths(&[
        "spec/models/trip_spec.rb",
        "app/models/client.rb",
        "app/models/untested.rb",
        "app/javascript/footer.vue",
    ]);

    let selected = testing::affected(&[rspec(), vitest()], &changed, &exists, Path::new("/repo"));

    let commands: Vec<&str> = selected.iter().map(|tests| tests.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "bundle exec rspec 'spec/models/trip_spec.rb' 'spec/models/client_spec.rb'",
            "yarn vitest related --run '/repo/app/javascript/footer.vue'"
        ]
    );
    assert_eq!(
        selected[0].describe(),
        "rspec: 1 test file the change wrote or edited (spec/models/trip_spec.rb); 1 test file for code it touched (spec/models/client_spec.rb)"
    );
}

#[test]
fn a_deleted_file_and_a_file_no_runner_knows_select_nothing() {
    let changed = paths(&["spec/models/gone_spec.rb", "README.md"]);

    assert_eq!(testing::affected(&[rspec(), vitest()], &changed, &exists, Path::new("/repo")), []);
}
