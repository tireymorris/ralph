#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::text_editor;
use iced::{Settings, Size};
use iced_test::Simulator;
use iced_test::selector::Candidate;
use ralph_app::app::{App, Message, Section, Step, Tab, Tone};
use ralph_app::view::{WINDOW, view};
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

fn shown(app: &App) -> Vec<String> {
    let mut texts = Vec::new();
    let mut ui = Simulator::with_size(Settings::default(), Size::new(WINDOW.0, WINDOW.1), view(app));
    let _ = ui.find(|candidate: Candidate<'_>| {
        match candidate {
            Candidate::Text { content, .. } => texts.push(content.to_owned()),
            Candidate::TextInput { state, .. } => texts.push(state.text().to_owned()),
            _ => {}
        }
        None::<()>
    });
    texts
}

fn shows(app: &App, text: &str) -> bool {
    shown(app).iter().any(|shown| shown == text)
}

fn section(app: &App, title: &str) -> Section {
    let found = app.sections().into_iter().find(|section| section.title == title);
    found.unwrap_or_else(|| panic!("no {title} section"))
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
    let shown = shown(&app);
    assert!(shown.contains(&"hello from the runner".to_owned()), "{shown:?}");
    assert_eq!(app.log().last().map(|entry| entry.text.as_str()), Some("completed"));
    assert!(shown.contains(&"completed".to_owned()) && shown.contains(&"Completed".to_owned()));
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

    assert!(shows(&app, "cancelled") && shows(&app, "Stopped"));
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
fn selecting_another_run_shows_that_run() {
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

    assert_eq!(app.selected_state().map(|state| state.prompt.as_str()), Some("first"));
    assert_eq!(app.log().last().map(|entry| entry.text.as_str()), Some("completed"));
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
        app.profile_lines().contains(&"Test: cargo test --workspace (detected)".to_owned()),
        "{:?}",
        app.profile_lines()
    );

    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[comands]\n").unwrap();
    app.update(Message::Tick);

    assert!(app.profile_lines()[0].contains("comands"), "{:?}", app.profile_lines());
}

#[test]
fn instructions_are_listed_with_the_steps_and_can_be_changed_and_put_back() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::TabSelected(Tab::Steps));
    assert!(shows(&app, "implement") && shows(&app, "Fixing failed checks") && shows(&app, "Test-first rules"));
    assert!(!shows(&app, "edited"));

    app.update(Message::FragmentSelected("tdd".into()));
    assert!(shows(&app, "Shared: Test-first rules"));
    assert!(app.editor().text().contains("test"), "the built-in instructions are loaded");
    assert!(!app.edited() && !app.can_reset());

    app.update(Message::FragmentEdited(text_editor::Action::SelectAll));
    let ours = text_editor::Edit::Paste(Arc::new("Our tdd rules.".into()));
    app.update(Message::FragmentEdited(text_editor::Action::Edit(ours)));
    assert!(app.edited());
    app.update(Message::FragmentSavePressed);

    let saved = std::fs::read_to_string(dir.path().join(".ralph/fragments/tdd.md")).unwrap();
    assert_eq!(saved, "Our tdd rules.\n");
    assert!(shows(&app, "edited") && shows(&app, "Use the built-in instructions"));
    assert!(!app.edited());

    app.update(Message::FragmentResetPressed);

    assert!(!dir.path().join(".ralph/fragments/tdd.md").exists());
    assert!(!shows(&app, "edited") && !app.editor().text().contains("Our tdd rules."));
}

#[test]
fn a_step_is_renamed_given_its_own_instructions_reordered_and_the_standard_steps_come_back() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::TabSelected(Tab::Steps));
    assert!(!app.customised() && !shows(&app, "Use the standard steps"));

    app.update(Message::StepSelected(1));
    assert!(shows(&app, "Wait for my approval") && shows(&app, "Instructions"));
    app.update(Message::StepRenamed("Tech Plan".into()));
    app.update(Message::StepAdded("agent"));
    assert_eq!(app.step_index(), Some(2));
    app.update(Message::StepRenamed("threat model".into()));
    assert!(app.steps_changed() && shows(&app, "Not saved yet."));
    app.update(Message::FragmentSavePressed);

    assert_eq!(app.error(), None);
    let names: Vec<&str> = app.step_rows().iter().map(|step| step.name.as_str()).collect();
    assert_eq!(names[..4], ["proposal", "tech-plan", "threat-model", "tests"]);
    assert!(dir.path().join(".ralph/fragments/threat-model.md").exists());
    let config = std::fs::read_to_string(dir.path().join(".ralph/config.toml")).unwrap();
    assert!(
        config.contains("name = \"threat-model\"\nkind = \"agent\"\nprompt = \"threat-model\""),
        "{config}"
    );
    assert!(!app.steps_changed() && app.customised() && shows(&app, "Use the standard steps"));

    app.update(Message::StepMoved(true));
    app.update(Message::StepRemoved);
    assert_eq!(app.step_rows()[1].name, "tech-plan");
    assert_eq!(app.step_rows().len(), 10);

    app.update(Message::StepsResetPressed);

    assert_eq!(app.step_rows()[1].name, "plan");
    assert!(!app.customised());
}

#[test]
fn steps_that_cannot_run_are_not_saved_and_the_reason_is_shown() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    let plan = app.step_rows().iter().position(|step| step.kind == "plan").unwrap();
    app.update(Message::StepSelected(plan));
    app.update(Message::StepRemoved);
    assert!(app.addable().contains(&"plan"));
    app.update(Message::FragmentSavePressed);

    assert!(app.error().is_some_and(|error| error.contains("slices")), "{:?}", app.error());
    assert!(!dir.path().join(".ralph/config.toml").exists());
}

#[test]
fn instructions_that_cannot_be_used_are_not_saved_and_the_reason_is_shown() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::FragmentSelected("tdd".into()));
    app.update(Message::FragmentEdited(text_editor::Action::SelectAll));
    let broken = text_editor::Edit::Paste(Arc::new("{% if %}".into()));
    app.update(Message::FragmentEdited(text_editor::Action::Edit(broken)));

    app.update(Message::FragmentSavePressed);

    assert!(
        app.error().is_some_and(|error| error.starts_with("fragment tdd:")),
        "{:?}",
        app.error()
    );
    assert!(!dir.path().join(".ralph/fragments").exists());
}

#[test]
fn setting_up_from_settings_tries_how_to_start_the_app_and_saves_it_once_approved() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("environment", "up = \"true\"\n");
    let mut app = interactive_app(&dir, runner);
    assert!(shows(&app, "Set up"), "a new repository is offered setup where a change is started");
    app.update(Message::TabSelected(Tab::Repository));
    assert!(shows(&app, "Set up") && !shows(&app, "Redo setup"));

    app.update(Message::SetupHintChanged("like bin/dev".into()));
    app.update(Message::SetupPressed);
    tick_until(&mut app, waiting_for_approval);

    assert_eq!((app.tab(), app.setup_hint()), (Tab::Runs, ""));
    assert!(shows(&app, "Review the environment"));
    assert_eq!(app.stages(), [("Set up", Step::Current)]);
    assert!(app.environment_lines().is_empty(), "nothing is saved before approval");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    app.update(Message::TabSelected(Tab::Repository));

    assert!(
        shows(&app, "Redo setup") && shows(&app, "Start") && shows(&app, "true"),
        "{:?}",
        shown(&app)
    );
    app.update(Message::NewPressed);
    assert!(!shows(&app, "Set up"));
}

#[test]
fn a_folder_that_is_not_a_repository_offers_to_open_one_and_remembers_it() {
    let (folder, dir, config) = (
        tempfile::tempdir().unwrap(),
        ralph_core::testkit::git_repo(),
        tempfile::tempdir().unwrap(),
    );
    let recents = config.path().join("ralph/recent");
    let mut app = App::with_recents(Engine::open(folder.path()), recents.clone());
    assert!(shows(&app, "Open a repository") && !shows(&app, "New change"));

    app.update(Message::RepositoryPicked(Some(dir.path().to_owned())));

    assert!(shows(&app, "What should Ralph build?") && shows(&app, "New change"));
    assert_eq!(std::fs::read_to_string(&recents).unwrap(), dir.path().display().to_string());
    let later = App::with_recents(Engine::open(folder.path()), recents);
    assert_eq!(later.recents(), [dir.path()]);
}

#[test]
fn the_pipeline_is_shown() {
    let dir = ralph_core::testkit::git_repo();
    let app = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(
        app.pipeline_lines()[1],
        "plan: Writes the plan for the code, has it reviewed for code quality, and splits it into small pull requests. Waits for your approval."
    );
}

#[test]
fn the_environment_is_shown_when_the_repository_configures_one() {
    let dir = ralph_core::testkit::git_repo();
    assert!(app(&dir, MockRunner::with_lines(["x"])).environment_lines().is_empty());
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[env]\nup = \"make dev\"\n").unwrap();

    let app = app(&dir, MockRunner::with_lines(["x"]));

    assert_eq!(app.environment_lines()[0], "Start: make dev");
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

    let flows = section(&app, "Flow results");
    assert_eq!(flows.rows.len(), 1);
    assert!(
        flows.rows[0]
            .text()
            .starts_with("hello (on the change)\n   failed at step 1, run exit 3")
    );
    assert!(shows(&app, "FLOW RESULTS") && shows(&app, &flows.rows[0].detail));
}

#[test]
fn the_change_is_reviewed_as_a_tour_one_stop_at_a_time() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    let config = "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\ntour = \"tour\"\n";
    std::fs::write(dir.path().join(".ralph/config.toml"), config).unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "configure ralph"]);
    let runner = MockRunner::with_lines(["x"])
        .writing_file("notes.txt", "remember the milk\n")
        .committing()
        .writing("tour", "## Notes are kept in a file\nThe task asks for notes.\nHunks: H1\n");
    let mut app = interactive_app(&dir, runner);

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let headings: Vec<&str> = app.tour().iter().map(|(heading, _)| heading.as_str()).collect();
    assert_eq!(headings, ["1. Notes are kept in a file", "What changed on screen"]);
    assert!(shows(&app, "Review the change") && shows(&app, "1 of 2") && shows(&app, "+remember the milk"));

    app.update(Message::StopStepped(true));

    assert!(shows(&app, "2 of 2") && !shows(&app, "+remember the milk"));
    assert_eq!(app.tour_stop(), 1);

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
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

    assert!(app.sections().iter().all(|section| section.title != "Differences"));
    assert!(
        matches!(app.waiting(), Some(Waiting::Approval { content, .. }) if content.contains("### files/listing") && content.contains("**Not sorted**") && content.contains("+extra.txt"))
    );

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));

    assert!(section(&app, "Differences").text()[0].starts_with("files/listing (changed) [accepted]\n"));
    assert!(shows(&app, "accepted") && !shows(&app, "not sorted"));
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

    let demo = section(&app, "Demo");
    assert_eq!((demo.rows[0].title.as_str(), demo.rows[0].links.len()), ("tour", 1));
    assert!(demo.rows[0].links[0].target.ends_with("transcript.txt"));
    assert!(!shows(&app, "transcript.txt") && shows(&app, "Show details"));
    app.update(Message::DetailsToggled);
    assert!(shows(&app, "tour") && shows(&app, "transcript.txt") && shows(&app, "Hide details"));
    assert!(app.gallery().is_empty(), "a demo of commands has no pictures");
    assert!(
        app.transcript().is_some_and(|said| said.contains("hello")),
        "{:?}",
        app.transcript()
    );
    assert!(
        shown(&app).iter().any(|shown| shown.contains("hello")),
        "the transcript is read on the page"
    );
}

#[test]
fn the_phases_of_the_selected_run_show_how_far_it_has_come() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]));
    assert!(app.steps().is_empty());

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let stages = |app: &App| app.stages().into_iter().map(|stage| stage.1).collect::<Vec<_>>();
    assert_eq!(app.stages()[0], ("Proposal", Step::Current));
    assert!(shows(&app, "Proposal") && shows(&app, "Plan") && shows(&app, "Build") && shows(&app, "Result"));
    assert!(!shows(&app, "recheck"), "the steps themselves stay in settings");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.stages()[1].1 == Step::Current && waiting_for_approval(app));
    assert_eq!(stages(&app), [Step::Done, Step::Current, Step::Pending, Step::Pending]);
}

#[test]
fn the_activity_log_marks_phases_and_keeps_long_documents_out() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["reading the code"]));

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let log = app.log();
    assert!(log.iter().any(|entry| entry.tone == Tone::Phase && entry.text == "proposal"));
    assert!(
        log.iter()
            .any(|entry| entry.tone == Tone::Plain && entry.text == "reading the code")
    );
    let waiting = log.last().unwrap();
    assert_eq!(
        (waiting.tone, waiting.text.as_str()),
        (Tone::Wait, "waiting for approval of the prototype")
    );
    assert!(app.review().is_some(), "the document itself is shown in the review card");
}

#[test]
fn a_change_is_written_on_its_own_screen_and_then_its_run_takes_over() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    assert_eq!(app.tab(), Tab::New);
    assert!(shows(&app, "What should Ralph build?") && shows(&app, "Start"));

    start(&mut app);
    assert_eq!(app.tab(), Tab::Runs);
    assert!(!shows(&app, "What should Ralph build?"));

    app.update(Message::NewPressed);
    assert!(shows(&app, "What should Ralph build?"));
    let run = app.run_rows()[0].id.clone();
    app.update(Message::RunSelected(run));
    assert_eq!(app.tab(), Tab::Runs);
}

#[test]
fn questions_are_answered_in_the_app_before_the_design_is_written() {
    let dir = ralph_core::testkit::classic_repo();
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
    let dir = ralph_core::testkit::classic_repo();
    let runner = MockRunner::with_lines(["x"]);
    let mut app = interactive_app(&dir, runner.clone());
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);
    assert!(app.review().is_some() && shows(&app, "Review the design"));
    assert!(matches!(app.waiting(), Some(Waiting::Approval { content, .. }) if content.contains("mock architecture")));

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
    assert!(app.sections().iter().all(|section| section.title != "Slices"));

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert_eq!(app.waiting(), None);
    let slices = section(&app, "Slices").text();
    assert!(
        slices[0].starts_with("1. Mock slice (built on ") && slices[0].contains("\n   The mock outcome."),
        "{slices:?}"
    );
    assert!(shows(&app, "1. Mock slice") && shows(&app, "The mock outcome."));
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
    let notes = |app: &App| -> Vec<String> { section(app, "Slices").rows.into_iter().map(|row| row.note).collect() };
    assert!(
        notes(&app)[0].starts_with("building on ") && notes(&app)[1] == "pending",
        "{:?}",
        notes(&app)
    );

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert!(notes(&app).iter().all(|note| note.starts_with("built on ")), "{:?}", notes(&app));
}

#[test]
fn a_prototypes_screenshots_are_shown_while_it_waits_for_approval() {
    let dir = ralph_core::testkit::classic_repo();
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
    assert_eq!(app.shots()[0].caption, "Proposal, 1 of 1");
    assert!(shows(&app, "Proposal, 1 of 1") && !shows(&app, "Next"));
}

#[test]
fn a_note_typed_on_the_run_page_reaches_a_running_run() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000))
        .delay(Duration::from_millis(5))
        .finishing_when("use the blue one");
    let mut app = app(&dir, runner);
    start(&mut app);
    assert!(shows(&app, "Send note") && !shows(&app, "Follow up"));

    app.update(Message::NotePressed);
    assert_eq!(app.error(), Some("say what should change"));
    app.update(Message::NoteChanged("use the blue one".into()));
    app.update(Message::NotePressed);

    assert_eq!(app.note(), "");
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert!(shows(&app, "note: use the blue one"));
}

#[test]
fn feedback_typed_on_a_finished_run_adds_a_slice_to_it() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]).committing());
    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert!(shows(&app, "Follow up") && !shows(&app, "Send note"));

    app.update(Message::NoteChanged("Tidy the names".into()));
    app.update(Message::NotePressed);

    tick_until(&mut app, |app| {
        app.selected_status() == Some("completed") && section(app, "Slices").rows.len() == 2
    });
    assert!(shows(&app, "2. Tidy the names") && shows(&app, "follow-up: Tidy the names"));
}

fn publishing_repo() -> (tempfile::TempDir, tempfile::TempDir) {
    let dir = ralph_core::testkit::git_repo();
    let origin = tempfile::tempdir().unwrap();
    ralph_core::testkit::git(origin.path(), &["init", "-q", "--bare"]);
    ralph_core::testkit::git(dir.path(), &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    let config = "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"publish\"\nkind = \"publish\"\nprompt = \"pr-description\"\ncommand = [\"false\"]\n";
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), config).unwrap();
    (dir, origin)
}

#[test]
fn publishing_is_offered_at_the_end_and_can_be_left_for_later() {
    let (dir, _origin) = publishing_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]).touching("thing.txt").committing());
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);
    assert!(shows(&app, "Publish these pull requests?") && shows(&app, "Publish") && !shows(&app, "Approve"));

    app.update(Message::DeclinePressed);

    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert!(app.log().iter().any(|entry| entry.text.contains("not published")));
}

#[test]
fn a_proposal_is_watched_and_sent_back_before_the_plan_is_reviewed() {
    let dir = ralph_core::testkit::git_repo();
    let flow = "[[step]]\nrun = \"cat notes.txt\"\nsnapshot = \"notes\"\n";
    let runner = MockRunner::with_lines(["x"])
        .writing_file("notes.txt", "remember the milk\n")
        .writing_file(".ralph/flows/notes.toml", flow)
        .committing();
    let mut app = interactive_app(&dir, runner.clone());
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    assert!(shows(&app, "Does this look right?") && !shows(&app, "ACTIVITY"));
    assert!(
        app.transcript().is_some_and(|said| said.contains("remember the milk")),
        "{:?}",
        app.transcript()
    );

    app.update(Message::FeedbackChanged("bigger text".into()));
    app.update(Message::RevisePressed);
    tick_until(&mut app, waiting_for_approval);
    assert!(runner.prompts().iter().any(|prompt| prompt.contains("bigger text")));

    app.update(Message::ApprovePressed);
    tick_until(
        &mut app,
        |app| matches!(app.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "plan"),
    );
    assert!(shows(&app, "Review the plan"));
}

fn on_screen(capability: Capability) -> &'static str {
    match capability {
        Capability::StartRun => "Start",
        Capability::CancelRun => "Stop",
        Capability::AnswerQuestions => "Send answers",
        Capability::Approve => "Approve",
        Capability::Revise => "Request changes",
        Capability::Decline => "Not now",
        Capability::SetUp => "Set up",
        Capability::SaveFragment => "Save",
        Capability::ResetFragment => "Use the built-in instructions",
        Capability::Steer => "Send note",
        Capability::FollowUp => "Follow up",
        Capability::ListRuns => "CHANGES",
        Capability::ShowRun => "Completed",
        Capability::ListSlices => "SLICES",
        Capability::ShowPrototype => "Proposal, 1 of 1",
        Capability::WatchRun => "ACTIVITY",
        Capability::ShowProfile => "CHECKS",
        Capability::ListFragments => "SHARED BY SEVERAL STEPS",
        Capability::SavePipeline => "Save",
        Capability::ResetPipeline => "Use the standard steps",
        Capability::ShowFragment => "Shared: Test-first rules",
        Capability::ShowPipeline => "STEPS, IN ORDER",
        Capability::ShowEnvironment => "STARTING YOUR APP",
        Capability::ListFlows => "FLOWS",
        Capability::ShowFlowResults => "FLOW RESULTS",
        Capability::ShowDifferences => "DIFFERENCES",
        Capability::ShowDemo => "DEMO",
    }
}

#[test]
fn everything_the_engine_can_do_appears_on_screen_in_the_app() {
    let mut seen: Vec<String> = Vec::new();
    let waiting_on = |artifact: &'static str| move |app: &App| matches!(app.waiting(), Some(Waiting::Approval { artifact: waiting, .. }) if waiting == artifact);

    let dir = ralph_core::testkit::classic_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/fragments")).unwrap();
    std::fs::write(dir.path().join(".ralph/fragments/tdd.md"), "my tdd rules").unwrap();
    let design = ralph_core::runner::MOCK_DESIGN.replace("User interface: no", "User interface: yes");
    let runner = MockRunner::with_lines(["x"])
        .writing("clarify-questions", "- Which database?\n")
        .writing("design", design)
        .drawing("page.png")
        .committing();
    let mut app = interactive_app(&dir, runner);
    seen.extend(shown(&app));
    start(&mut app);
    tick_until(&mut app, |app| matches!(app.waiting(), Some(Waiting::Answers { .. })));
    seen.extend(shown(&app));
    app.update(Message::AnswerChanged(0, "postgres".into()));
    app.update(Message::AnswersSubmitted);
    for artifact in ["design", "prototype", "slices"] {
        tick_until(&mut app, waiting_on(artifact));
        seen.extend(shown(&app));
        app.update(Message::ApprovePressed);
    }
    tick_until(&mut app, |app| app.waiting().is_none());
    seen.extend(shown(&app));
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    seen.extend(shown(&app));
    app.update(Message::TabSelected(Tab::Repository));
    seen.extend(shown(&app));
    app.update(Message::FragmentSelected("tdd".into()));
    seen.extend(shown(&app));

    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    let config = "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\n\n[[pipeline]]\nname = \"demo\"\nkind = \"demo\"\n";
    std::fs::write(dir.path().join(".ralph/config.toml"), config).unwrap();
    let flow = "demo = true\n\n[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n";
    std::fs::write(dir.path().join(".ralph/flows/files.toml"), flow).unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("extra.txt"));
    start(&mut app);
    tick_until(&mut app, waiting_on("differences"));
    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    app.update(Message::DetailsToggled);
    seen.extend(shown(&app));
    app.update(Message::TabSelected(Tab::Steps));
    seen.extend(shown(&app));

    let (dir, _origin) = publishing_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("thing.txt").committing());
    app.update(Message::AutoToggled(true));
    start(&mut app);
    tick_until(&mut app, waiting_on("pull-request"));
    seen.extend(shown(&app));

    for capability in Capability::ALL {
        let text = on_screen(capability);
        assert!(
            seen.iter().any(|seen| seen == text),
            "{capability:?}: nothing on screen reads {text:?}"
        );
    }
}
