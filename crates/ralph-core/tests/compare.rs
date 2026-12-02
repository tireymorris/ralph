#![allow(clippy::unwrap_used, clippy::expect_used)]

use ralph_core::compare::{self, Accepted, Kind, Normaliser, Rule};
use ralph_core::flow::Snapshot;

fn snapshot(name: &str, text: &str) -> Snapshot {
    Snapshot {
        name: name.into(),
        text: text.into(),
    }
}

fn plain() -> Normaliser {
    Normaliser::new(&[]).unwrap()
}

#[test]
fn values_that_differ_on_every_run_are_replaced_before_comparing() {
    let text = "Order 3f2504e0-4f89-11d3-9a0c-0305e82c3301\nPlaced 2026-12-02T09:15:42Z, due 2026-12-09\nOpened at 9:15 AM  \nSession 9f86d081884c7d659a2feaa0c55ad015\nTotal 1500";

    let normalised = plain().apply(text, &[]);

    assert_eq!(
        normalised,
        "Order <uuid>\nPlaced <timestamp>, due <date>\nOpened at <time>\nSession <token>\nTotal 1500"
    );
}

#[test]
fn a_repositorys_own_rules_and_each_copys_address_are_replaced_too() {
    let rules = [Rule {
        pattern: r"Order #\d+".into(),
        replace: "Order #<id>".into(),
    }];
    let normaliser = Normaliser::new(&rules).unwrap();

    let normalised = normaliser.apply(
        "Order #4821 at http://localhost:51234/orders",
        &[("http://localhost:51234", "<url>")],
    );

    assert_eq!(normalised, "Order #<id> at <url>/orders");
}

#[test]
fn a_rule_that_is_not_a_pattern_is_rejected_by_name() {
    let rules = [Rule {
        pattern: "Order (".into(),
        replace: "x".into(),
    }];

    let error = Normaliser::new(&rules).err().unwrap();

    assert!(error.contains("Order ("), "{error}");
}

#[test]
fn snapshots_that_match_are_not_differences() {
    let base = [snapshot("list", "Milk\nEggs")];

    assert!(compare::compare("todos", &base, &base.clone()).is_empty());
}

#[test]
fn a_changed_snapshot_is_reported_as_a_readable_diff() {
    let base = [snapshot("list", "Milk\nEggs\nTotal 2")];
    let change = [snapshot("list", "Milk\nEggs\nBread\nTotal 3")];

    let differences = compare::compare("todos", &base, &change);

    assert_eq!(differences.len(), 1);
    assert_eq!(
        (differences[0].flow.as_str(), differences[0].snapshot.as_str(), differences[0].kind),
        ("todos", "list", Kind::Changed)
    );
    assert!(
        differences[0].diff.contains("+Bread") && differences[0].diff.contains("-Total 2"),
        "{}",
        differences[0].diff
    );
}

#[test]
fn a_snapshot_on_only_one_side_is_a_difference() {
    let base = [snapshot("list", "Milk"), snapshot("old-banner", "Sale")];
    let change = [snapshot("list", "Milk"), snapshot("summary", "1 item")];

    let differences = compare::compare("todos", &base, &change);

    let kinds: Vec<(&str, Kind)> = differences.iter().map(|d| (d.snapshot.as_str(), d.kind)).collect();
    assert_eq!(kinds, [("old-banner", Kind::OnlyOnBase), ("summary", Kind::OnlyOnChange)]);
    assert!(differences[1].diff.contains("+1 item"));
}

#[test]
fn an_accepted_difference_is_remembered_until_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/accepted.json");
    let first = compare::compare("todos", &[snapshot("list", "Milk")], &[snapshot("list", "Milk\nBread")]);
    let later = compare::compare("todos", &[snapshot("list", "Milk")], &[snapshot("list", "Milk\nJam")]);

    let mut accepted = Accepted::load(&path).unwrap();
    assert!(!accepted.contains(&first[0]));
    accepted.accept(&first);
    accepted.save(&path).unwrap();

    let reloaded = Accepted::load(&path).unwrap();
    assert!(reloaded.contains(&first[0]));
    assert!(!reloaded.contains(&later[0]));
    assert_eq!(
        first[0].id,
        compare::compare("todos", &[snapshot("list", "Milk")], &[snapshot("list", "Milk\nBread")])[0].id
    );
}
