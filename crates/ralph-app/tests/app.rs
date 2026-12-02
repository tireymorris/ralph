#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ralph_app::app::{App, Message};
use ralph_core::command::Capability;
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::runner::MockRunner;

fn app(dir: &tempfile::TempDir, runner: MockRunner) -> App {
    App::new(Engine::with_spawner(dir.path(), Box::new(ThreadSpawner::new(Arc::new(runner)))))
}

fn tick_until(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app) {
        assert!(Instant::now() < deadline, "timed out; status = {:?}", app.selected_status());
        std::thread::sleep(Duration::from_millis(10));
        app.update(Message::Tick);
    }
}

#[test]
fn starting_a_run_shows_its_output_and_final_status() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["hello from the runner"]));

    app.update(Message::PromptChanged("add a thing".into()));
    app.update(Message::StartPressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));

    assert_eq!(app.prompt(), "");
    assert_eq!(app.run_rows().len(), 1);
    assert_eq!(app.run_rows()[0].prompt, "add a thing");
    assert!(
        app.timeline().iter().any(|line| line == "hello from the runner"),
        "{:?}",
        app.timeline()
    );
    assert_eq!(app.timeline().last().map(String::as_str), Some("completed"));
    assert!(!app.can_cancel());
}

#[test]
fn cancelling_the_selected_run_stops_it() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000)).delay(Duration::from_millis(5));
    let mut app = app(&dir, runner);
    app.update(Message::PromptChanged("long job".into()));
    app.update(Message::StartPressed);
    tick_until(&mut app, App::can_cancel);

    app.update(Message::CancelPressed);
    tick_until(&mut app, |app| app.selected_status() == Some("cancelled"));

    assert_eq!(app.timeline().last().map(String::as_str), Some("cancelled"));
}

#[test]
fn a_blank_prompt_shows_an_error_and_starts_nothing() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));

    app.update(Message::StartPressed);

    assert_eq!(app.error(), Some("a prompt is required"));
    assert!(app.run_rows().is_empty());

    app.update(Message::PromptChanged("now valid".into()));
    assert_eq!(app.error(), None);
}

#[test]
fn selecting_another_run_shows_that_runs_timeline() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    for prompt in ["first", "second"] {
        app.update(Message::PromptChanged(prompt.into()));
        app.update(Message::StartPressed);
        tick_until(&mut app, |app| app.selected_status() == Some("completed"));
        std::thread::sleep(Duration::from_millis(3));
    }
    let first = app.run_rows().iter().find(|row| row.prompt == "first").unwrap().id.clone();

    app.update(Message::RunSelected(first));

    assert_eq!(app.timeline().first().map(String::as_str), Some("created: first"));
}

#[test]
fn existing_runs_are_listed_when_the_app_opens() {
    let dir = ralph_core::testkit::git_repo();
    let mut first = app(&dir, MockRunner::with_lines(["x"]));
    first.update(Message::PromptChanged("earlier".into()));
    first.update(Message::StartPressed);
    tick_until(&mut first, |app| app.selected_status() == Some("completed"));

    let reopened = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(reopened.run_rows().len(), 1);
    assert_eq!(reopened.run_rows()[0].status, "completed");
}

#[test]
fn the_repo_profile_is_shown_and_config_mistakes_are_reported() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    assert!(
        app.profile_lines().contains(&"test: cargo test --workspace (detected)".to_owned()),
        "{:?}",
        app.profile_lines()
    );

    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[comands]\n").unwrap();
    app.update(Message::Tick);

    assert!(app.profile_lines()[0].contains("comands"), "{:?}", app.profile_lines());
}

#[test]
fn fragments_are_listed_with_their_source_and_can_be_read() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/fragments")).unwrap();
    std::fs::write(dir.path().join(".ralph/fragments/tdd.md"), "our tdd rules").unwrap();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::PromptChanged("p".into()));
    app.update(Message::StartPressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    let run = app.run_rows()[0].id.clone();

    assert!(
        app.fragment_rows().contains(&("tdd".to_owned(), "repo")),
        "{:?}",
        app.fragment_rows()
    );
    assert!(app.fragment_rows().contains(&("implement".to_owned(), "built-in")));

    app.update(Message::FragmentSelected("tdd".into()));
    assert_eq!(app.viewed_fragment(), Some(("tdd", "our tdd rules")));

    app.update(Message::RunSelected(run));
    assert_eq!(app.viewed_fragment(), None);
}

#[test]
fn the_pipeline_is_shown() {
    let dir = ralph_core::testkit::git_repo();
    let app = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(app.pipeline_lines()[0], "implement: agent, prompt fragment implement");
}

#[test]
fn every_engine_capability_has_a_place_in_the_app() {
    for capability in Capability::ALL {
        assert!(!App::surface_for(capability).is_empty());
    }
}
