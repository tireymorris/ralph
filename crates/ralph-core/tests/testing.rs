#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ralph_core::testing::{self, Pair, Related, Selected, TestRunner, Tree};

fn runner(name: &str, files: &str, run: &str) -> TestRunner {
    TestRunner {
        name: name.into(),
        files: vec![files.into()],
        run: run.into(),
        sources: Vec::new(),
        near: None,
        pairs: Vec::new(),
        related: None,
    }
}

fn rspec() -> TestRunner {
    runner("rspec", "spec/**/*_spec.rb", "bundle exec rspec {files}")
}

fn vitest() -> TestRunner {
    TestRunner {
        related: Some(Related {
            sources: vec!["**/*.{js,ts,vue}".into()],
            run: "yarn vitest related --run {files}".into(),
        }),
        ..runner("vitest", "**/*.{test,spec}.{js,ts}", "yarn vitest run {files}")
    }
}

fn paths(files: &[&str]) -> Vec<PathBuf> {
    files.iter().map(PathBuf::from).collect()
}

fn selected(runners: &[TestRunner], on_disk: &[&str], changed: &[&str], around: bool) -> Vec<Selected> {
    let tracked = paths(on_disk);
    let exists = |file: &Path| tracked.iter().any(|known| known == file);
    let tree = Tree {
        root: Path::new("/repo"),
        tracked: &tracked,
        exists: &exists,
    };
    if around {
        testing::affected(runners, &paths(changed), &tree)
    } else {
        testing::written(runners, &paths(changed), &tree)
    }
}

fn commands(selected: &[Selected]) -> Vec<&str> {
    selected.iter().map(|tests| tests.command.as_str()).collect()
}

const RAILS: [&str; 7] = [
    "spec/models/trip_spec.rb",
    "spec/models/client_spec.rb",
    "spec/serializers/client_spec.rb",
    "app/models/client.rb",
    "app/models/untested.rb",
    "app/javascript/footer.vue",
    "spec/javascript/footer.spec.js",
];

#[test]
fn before_the_change_is_made_only_the_tests_it_wrote_are_run() {
    let changed = ["spec/models/trip_spec.rb", "app/models/client.rb", "spec/javascript/footer.spec.js"];

    let selected = selected(&[rspec(), vitest()], &RAILS, &changed, false);

    assert_eq!(
        commands(&selected),
        [
            "bundle exec rspec 'spec/models/trip_spec.rb'",
            "yarn vitest run 'spec/javascript/footer.spec.js'"
        ]
    );
}

#[test]
fn afterwards_the_test_named_after_each_file_it_touched_is_run_as_well() {
    let changed = [
        "spec/models/trip_spec.rb",
        "app/models/client.rb",
        "app/models/untested.rb",
        "app/javascript/footer.vue",
    ];

    let selected = selected(&[rspec(), vitest()], &RAILS, &changed, true);

    assert_eq!(
        commands(&selected),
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
fn a_test_is_found_by_its_name_wherever_the_repository_keeps_it() {
    let cases = [
        (rspec(), "lib/cart.rb", "spec/cart_spec.rb"),
        (
            runner("pytest", "**/test_*.py", "pytest {files}"),
            "src/shop/cart.py",
            "tests/test_cart.py",
        ),
        (
            runner("minitest", "test/**/*_test.rb", "bin/rails test {files}"),
            "app/models/cart.rb",
            "test/models/cart_test.rb",
        ),
        (
            runner("junit", "**/*Test.java", "gradle test {files}"),
            "src/main/shop/Cart.java",
            "src/test/shop/CartTest.java",
        ),
    ];
    for (runner, source, test) in cases {
        let selected = selected(std::slice::from_ref(&runner), &[source, test], &[source], true);

        assert_eq!(selected.len(), 1, "{source}");
        assert_eq!(selected[0].paired, [test]);
    }
}

#[test]
fn a_name_shared_by_tests_in_unrelated_places_is_not_guessed_at() {
    let on_disk = ["lib/index.rb", "spec/cart/index_spec.rb", "spec/orders/index_spec.rb"];

    assert_eq!(selected(&[rspec()], &on_disk, &["lib/index.rb"], true), []);
}

#[test]
fn a_pair_the_repository_states_is_used_before_any_name() {
    let stated = TestRunner {
        pairs: vec![Pair {
            source: "app/{path}.rb".into(),
            test: "spec/unit/{path}_checks.rb".into(),
        }],
        ..runner("rspec", "spec/**/*.rb", "bundle exec rspec {files}")
    };
    let on_disk = ["app/cart.rb", "spec/unit/cart_checks.rb", "spec/cart_spec.rb"];

    let selected = selected(&[stated], &on_disk, &["app/cart.rb"], true);

    assert_eq!(selected[0].paired, ["spec/unit/cart_checks.rb"]);
}

#[test]
fn a_runner_that_tests_by_folder_is_given_the_folders_of_what_changed() {
    let go = TestRunner {
        sources: vec!["**/*.go".into()],
        ..runner("go", "**/*_test.go", "go test {dirs}")
    };
    let on_disk = ["cart/cart.go", "cart/cart_test.go", "orders/orders.go", "main.go"];

    let before = selected(
        std::slice::from_ref(&go),
        &on_disk,
        &["cart/cart_test.go", "orders/orders.go"],
        false,
    );
    let after = selected(&[go], &on_disk, &["cart/cart_test.go", "orders/orders.go", "main.go"], true);

    assert_eq!(commands(&before), ["go test './cart'"]);
    assert_eq!(commands(&after), ["go test './cart' './orders' '.'"]);
    assert_eq!(after[0].describe(), "go: the tests in ./cart, ./orders, .");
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
        true,
    );

    assert_eq!(commands(&selected), ["cargo test './crates/core'"]);
}

#[test]
fn a_deleted_file_and_a_file_no_runner_knows_select_nothing() {
    let changed = ["spec/models/gone_spec.rb", "README.md"];

    assert_eq!(selected(&[rspec(), vitest()], &RAILS, &changed, true), []);
}
