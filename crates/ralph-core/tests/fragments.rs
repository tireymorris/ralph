#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use ralph_core::fragments::{FragmentSource, Fragments};
use serde_json::json;

fn write(dir: &Path, file: &str, content: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn source(fragments: &Fragments, name: &str) -> FragmentSource {
    fragments
        .list()
        .into_iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no fragment {name}"))
        .source
}

#[test]
fn built_in_fragments_are_available_without_any_setup() {
    let repo = tempfile::tempdir().unwrap();

    let fragments = Fragments::load(repo.path(), None).unwrap();

    for name in ["implement", "conventions", "tdd", "commit-rules"] {
        assert_eq!(source(&fragments, name), FragmentSource::Builtin);
    }
}

#[test]
fn a_repo_fragment_replaces_the_built_in_one_of_the_same_name() {
    let repo = tempfile::tempdir().unwrap();
    write(repo.path(), ".ralph/fragments/tdd.md", "Our house TDD rules.");

    let fragments = Fragments::load(repo.path(), None).unwrap();

    assert_eq!(source(&fragments, "tdd"), FragmentSource::Repo);
    assert_eq!(fragments.text("tdd").unwrap(), "Our house TDD rules.");
    assert!(
        fragments
            .render(
                "implement",
                &json!({"prompt": "p", "artifacts": {},
        "slice": null, "flows": false, "profile": {"commands": {}, "context_files": []}})
            )
            .unwrap()
            .contains("Our house TDD rules.")
    );
}

#[test]
fn user_fragments_beat_built_ins_and_repo_fragments_beat_both() {
    let (repo, user) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(user.path(), "fragments/tdd.md", "user tdd");
    write(user.path(), "fragments/commit-rules.md", "user commits");
    write(repo.path(), ".ralph/fragments/commit-rules.md", "repo commits");

    let fragments = Fragments::load(repo.path(), Some(user.path())).unwrap();

    assert_eq!(source(&fragments, "tdd"), FragmentSource::User);
    assert_eq!(fragments.text("commit-rules").unwrap(), "repo commits");
    assert_eq!(source(&fragments, "conventions"), FragmentSource::Builtin);
}

#[test]
fn a_new_fragment_can_be_added_and_included_from_another() {
    let repo = tempfile::tempdir().unwrap();
    write(repo.path(), ".ralph/fragments/security.md", "Never log secrets.");
    write(
        repo.path(),
        ".ralph/fragments/review.md",
        "Review {{ prompt }}.\n{% include \"security\" %}",
    );

    let fragments = Fragments::load(repo.path(), None).unwrap();

    assert_eq!(source(&fragments, "security"), FragmentSource::Repo);
    assert_eq!(
        fragments.render("review", &json!({"prompt": "the diff"})).unwrap(),
        "Review the diff.\nNever log secrets."
    );
}

#[test]
fn rendering_fills_in_the_prompt_and_the_repos_commands() {
    let repo = tempfile::tempdir().unwrap();
    let fragments = Fragments::load(repo.path(), None).unwrap();
    let context = json!({
        "artifacts": {},
        "slice": null, "flows": false,
        "prompt": "add a logout button",
        "profile": {"commands": {"test": {"run": "cargo test --workspace"}}, "context_files": ["CLAUDE.md"]},
    });

    let rendered = fragments.render("implement", &context).unwrap();

    assert!(rendered.contains("add a logout button"), "{rendered}");
    assert!(rendered.contains("cargo test --workspace"), "{rendered}");
    assert!(rendered.contains("CLAUDE.md"), "{rendered}");
}

#[test]
fn a_typo_in_a_fragment_is_reported_with_the_fragments_name() {
    let repo = tempfile::tempdir().unwrap();
    write(repo.path(), ".ralph/fragments/broken.md", "Hello {{ promt }}");
    write(repo.path(), ".ralph/fragments/dangling.md", "{% include \"nope\" %}");
    let fragments = Fragments::load(repo.path(), None).unwrap();

    let typo = fragments.render("broken", &json!({"prompt": "x"})).unwrap_err().to_string();
    let dangling = fragments.render("dangling", &json!({})).unwrap_err().to_string();
    let missing = fragments.render("absent", &json!({})).unwrap_err().to_string();

    assert!(typo.contains("broken"), "{typo}");
    assert!(dangling.contains("nope"), "{dangling}");
    assert!(missing.contains("absent"), "{missing}");
}
