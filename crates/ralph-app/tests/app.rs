#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ralph_app::app::{App, Message, Step, Tab, Tone};
use ralph_core::command::Capability;
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::runner::MockRunner;
use ralph_core::state::Waiting;

fn app(dir: &tempfile::TempDir, runner: MockRunner) -> App {
    let mut app = interactive_app(dir, runner);
    app.update(Message::AutoToggled(true));
    app
}

fn interactive_app(dir: &tempfile::TempDir, runner: MockRunner) -> App {
    App::new(Engine::with_spawner(dir.path(), Box::new(ThreadSpawner::new(Arc::new(runner)))))
}

fn start(app: &mut App) {
    app.update(Message::PromptChanged("add a thing".into()));
    app.update(Message::StartPressed);
}

fn waiting_for_approval(app: &App) -> bool {
    matches!(app.waiting(), Some(Waiting::Approval { .. }))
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

    assert_eq!(
        app.pipeline_lines()[1],
        "design: agent, prompt fragment design, writes the design, waits for approval"
    );
}

#[test]
fn the_environment_is_shown_when_the_repository_configures_one() {
    let dir = ralph_core::testkit::git_repo();
    assert!(app(&dir, MockRunner::with_lines(["x"])).environment_lines().is_empty());
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[env]\nup = \"make dev\"\n").unwrap();

    let app = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(app.environment_lines()[0], "up: make dev");
}

#[test]
fn the_repositorys_flows_are_listed() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    std::fs::write(dir.path().join(".ralph/flows/about.toml"), "[[step]]\nvisit = \"/about\"\n").unwrap();

    let app = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(app.flow_lines(), ["about (1 step)"]);
}

#[test]
fn a_runs_flow_results_are_shown() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    std::fs::write(
        dir.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join(".ralph/flows/hello.toml"), "[[step]]\nrun = \"exit 3\"\n").unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = app(&dir, MockRunner::with_lines(["x"]));

    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("failed"));

    assert_eq!(app.flow_result_lines().len(), 1);
    assert!(app.flow_result_lines()[0].starts_with("hello on the change: failed at step 1, run exit 3"));
}

#[test]
fn differences_from_before_the_change_are_shown_and_accepted_in_the_app() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\n").unwrap();
    std::fs::write(
        dir.path().join(".ralph/flows/files.toml"),
        "[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("extra.txt"));

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    assert_eq!(app.difference_lines(), ["files/listing (changed), not sorted"]);
    assert!(matches!(app.waiting(), Some(Waiting::Approval { content, .. }) if content.contains("+extra.txt")));

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));

    assert_eq!(app.difference_lines(), ["files/listing (changed), accepted"]);
}

#[test]
fn a_runs_demo_is_listed_with_its_files() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    std::fs::write(
        dir.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"demo\"\nkind = \"demo\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".ralph/flows/tour.toml"),
        "demo = true\n\n[[step]]\nrun = \"echo hello\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = app(&dir, MockRunner::with_lines(["x"]));

    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));

    assert_eq!(app.demo_lines().len(), 2);
    assert_eq!(app.demo_lines()[0], "tour");
    assert!(app.demo_lines()[1].ends_with("transcript.txt"));
    assert!(app.gallery().is_empty(), "a demo of commands has no pictures");
}

#[test]
fn the_phases_of_the_selected_run_show_how_far_it_has_come() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]));
    assert!(app.steps().is_empty());

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let steps = app.steps();
    assert_eq!((steps[0].0.as_str(), steps[0].1), ("clarify", Step::Done));
    assert_eq!((steps[1].0.as_str(), steps[1].1), ("design", Step::Current));
    assert_eq!(steps.last().map(|step| step.1), Some(Step::Pending));
}

#[test]
fn the_activity_log_marks_phases_and_keeps_long_documents_out() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["reading the code"]));

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let log = app.log();
    assert!(log.iter().any(|entry| entry.tone == Tone::Phase && entry.text == "design"));
    assert!(
        log.iter()
            .any(|entry| entry.tone == Tone::Plain && entry.text == "reading the code")
    );
    let waiting = log.last().unwrap();
    assert_eq!(
        (waiting.tone, waiting.text.as_str()),
        (Tone::Wait, "waiting for approval of the design")
    );
    assert!(app.review().is_some(), "the document itself is shown in the review card");
}

#[test]
fn the_repository_settings_have_their_own_tab() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    assert_eq!(app.tab(), Tab::Runs);

    app.update(Message::FragmentSelected("tdd".into()));
    assert_eq!(app.tab(), Tab::Repository);

    app.update(Message::TabSelected(Tab::Runs));
    assert_eq!(app.tab(), Tab::Runs);
}

#[test]
fn every_engine_capability_has_a_place_in_the_app() {
    for capability in Capability::ALL {
        assert!(!App::surface_for(capability).is_empty());
    }
}

#[test]
fn questions_are_answered_in_the_app_before_the_design_is_written() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("clarify-questions", "- Which database?\n- Behind a flag?\n");
    let mut app = interactive_app(&dir, runner.clone());
    start(&mut app);
    tick_until(&mut app, |app| matches!(app.waiting(), Some(Waiting::Answers { .. })));

    assert_eq!(app.selected_status(), Some("waiting"));
    assert_eq!(app.answers(), ["", ""]);
    app.update(Message::AnswerChanged(0, "postgres".into()));
    app.update(Message::AnswerChanged(1, "no".into()));
    app.update(Message::AnswersSubmitted);
    tick_until(&mut app, waiting_for_approval);

    assert!(app.answers().is_empty());
    assert!(runner.prompts().pop().unwrap().contains("postgres"));
}

#[test]
fn a_design_can_be_sent_back_and_then_approved_in_the_app() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(["x"]);
    let mut app = interactive_app(&dir, runner.clone());
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);
    assert!(app.timeline().last().unwrap().contains("mock architecture"));

    app.update(Message::FeedbackChanged("smaller steps".into()));
    app.update(Message::RevisePressed);
    assert_eq!(app.feedback(), "");
    tick_until(&mut app, waiting_for_approval);
    assert!(runner.prompts().pop().unwrap().contains("smaller steps"));

    app.update(Message::ApprovePressed);
    tick_until(
        &mut app,
        |app| matches!(app.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "slices"),
    );
    assert!(app.slice_lines().is_empty());

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert_eq!(app.waiting(), None);
    assert_eq!(app.slice_lines(), ["1. Mock slice (built): The mock outcome."]);
}

#[test]
fn requesting_changes_without_saying_what_keeps_the_run_waiting() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]));
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    app.update(Message::RevisePressed);

    assert_eq!(app.error(), Some("say what should change"));
    assert!(waiting_for_approval(&app));
}

#[test]
fn a_run_started_with_the_pause_box_ticked_waits_between_slices() {
    let dir = ralph_core::testkit::git_repo();
    let two = "[[slice]]\nname = \"One\"\noutcome = \"First.\"\ntests = [\"a\"]\n\n[[slice]]\nname = \"Two\"\noutcome = \"Second.\"\ntests = [\"b\"]\n";
    let mut app = app(&dir, MockRunner::with_lines(["x"]).writing("slices", two).committing());
    app.update(Message::PauseToggled(true));
    start(&mut app);

    tick_until(&mut app, waiting_for_approval);
    assert_eq!(app.slice_lines(), ["1. One (building): First.", "2. Two (pending): Second."]);

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert_eq!(app.slice_lines(), ["1. One (built): First.", "2. Two (built): Second."]);
}

#[test]
fn a_prototypes_screenshots_are_shown_while_it_waits_for_approval() {
    let dir = ralph_core::testkit::git_repo();
    let design = ralph_core::runner::MOCK_DESIGN.replace("User interface: no", "User interface: yes");
    let runner = MockRunner::with_lines(["x"])
        .writing("design", design)
        .drawing("page.png")
        .committing();
    let mut app = interactive_app(&dir, runner);
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);
    assert!(app.prototype_screenshots().is_empty());

    app.update(Message::ApprovePressed);
    tick_until(
        &mut app,
        |app| matches!(app.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "prototype"),
    );

    assert_eq!(app.prototype_screenshots().len(), 1);
    assert!(app.prototype_screenshots()[0].ends_with("page.png"));
}
