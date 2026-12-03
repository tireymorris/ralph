#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::text_editor;
use iced::{Settings, Size};
use iced_test::Simulator;
use iced_test::selector::Candidate;
use ralph_app::app::{App, Message, Section, Step, Tab, Tone};
use ralph_app::view::{WINDOW, shortcut, view};
use ralph_core::command::Capability;
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::runner::MockRunner;
use ralph_core::state::Waiting;

const PIXEL: [u8; 70] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73,
    68, 65, 84, 120, 218, 99, 100, 96, 248, 95, 15, 0, 2, 135, 1, 128, 235, 71, 186, 146, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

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

fn waiting_on(artifact: &'static str) -> impl Fn(&App) -> bool {
    move |app| matches!(app.waiting(), Some(Waiting::Approval { artifact: waiting, .. }) if waiting == artifact)
}

fn approve_up_to(app: &mut App, artifact: &'static str) {
    for earlier in ["proposal", "plan"].into_iter().take_while(|earlier| *earlier != artifact) {
        tick_until(app, waiting_on(earlier));
        app.update(Message::ApprovePressed);
    }
    tick_until(app, waiting_on(artifact));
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
    assert_eq!(app.log().last().map(|entry| entry.text.as_str()), Some("Done"));
    assert!(shown.contains(&"Done".to_owned()));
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
fn a_stopped_change_can_be_discarded_with_its_worktree_and_branches_after_a_second_press() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000)).delay(Duration::from_millis(5));
    let mut app = app(&dir, runner);
    app.update(Message::PromptChanged("long job".into()));
    app.update(Message::StartPressed);
    tick_until(&mut app, App::can_cancel);
    app.update(Message::CancelPressed);
    tick_until(&mut app, |app| app.selected_status() == Some("cancelled"));
    let branches = || ralph_core::testkit::git(dir.path(), &["branch", "--list", "ralph/*"]);
    assert!(!branches().is_empty());

    app.update(Message::DiscardPressed);
    assert!(shows(&app, "Delete its branches and worktree") && !branches().is_empty());
    app.update(Message::DiscardConfirmed);

    assert_eq!(branches(), "");
    assert!(app.run_rows().is_empty());
    assert!(
        !dir.path()
            .join(".ralph/state/worktrees")
            .read_dir()
            .is_ok_and(|mut left| left.next().is_some())
    );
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
    assert_eq!(app.log().last().map(|entry| entry.text.as_str()), Some("Done"));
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
fn switching_repositories_loads_the_new_repo_runner() {
    let first = ralph_core::testkit::git_repo();
    let second = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(first.path().join(".ralph")).unwrap();
    std::fs::write(first.path().join(".ralph/config.toml"), "runner = \"claude\"\n").unwrap();
    std::fs::create_dir_all(second.path().join(".ralph")).unwrap();
    std::fs::write(second.path().join(".ralph/config.toml"), "runner = \"mock\"\n").unwrap();
    let mut app = interactive_app(&first, MockRunner::with_lines(["x"]));
    assert_eq!(app.runner_label(), "Claude Code");

    app.update(Message::RepositoryPicked(Some(second.path().to_owned())));

    assert_eq!(app.runner_label(), "Mock");
}

#[test]
fn the_runner_can_be_changed_from_settings_and_is_saved_to_repo_config() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[env]\nup = \"bin/dev\"\n").unwrap();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::TabSelected(Tab::Repository));

    assert!(shows(&app, "Agent runner"), "{:?}", shown(&app));
    assert_eq!(app.runner_label(), "Pi");
    app.update(Message::RunnerSelected("Pi".into()));

    let config = std::fs::read_to_string(dir.path().join(".ralph/config.toml")).unwrap();
    assert!(config.contains(r#"runner = "pi""#), "{config}");
    assert!(config.contains("bin/dev"), "existing settings are preserved: {config}");
    assert_eq!(app.runner_label(), "Pi");
}

#[test]
fn the_repo_profile_is_shown_and_config_mistakes_are_reported() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    assert!(
        app.profile_lines()
            .contains(&"Lint: cargo clippy --workspace --all-targets -- -D warnings (detected)".to_owned()),
        "{:?}",
        app.profile_lines()
    );

    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[comands]\n").unwrap();
    app.update(Message::Tick);

    assert!(app.profile_lines()[0].contains("comands"), "{:?}", app.profile_lines());
}

#[test]
fn instructions_are_listed_and_can_be_changed_and_put_back() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    app.update(Message::TabSelected(Tab::Instructions));
    assert!(shows(&app, "Fixing failed checks") && shows(&app, "Test-first rules"));
    assert!(app.viewed_fragment().is_some(), "the first instructions are open");
    assert!(!shows(&app, "Edited"));

    app.update(Message::FragmentSelected("tdd".into()));
    assert_eq!(app.viewed_fragment().map(|viewed| viewed.name.as_str()), Some("tdd"));
    assert!(app.editor().text().contains("test"), "the built-in instructions are loaded");
    assert!(!app.edited() && !app.can_reset());

    app.update(Message::FragmentEdited(text_editor::Action::SelectAll));
    let ours = text_editor::Edit::Paste(Arc::new("Our tdd rules.".into()));
    app.update(Message::FragmentEdited(text_editor::Action::Edit(ours)));
    assert!(app.edited());
    app.update(Message::FragmentSavePressed);

    let saved = std::fs::read_to_string(dir.path().join(".ralph/fragments/tdd.md")).unwrap();
    assert_eq!(saved, "Our tdd rules.\n");
    assert!(shows(&app, "Edited") && shows(&app, "Restore Ralph's wording"));
    assert!(!app.edited());

    app.update(Message::FragmentResetPressed);

    assert!(!dir.path().join(".ralph/fragments/tdd.md").exists());
    assert!(!shows(&app, "Edited") && !app.editor().text().contains("Our tdd rules."));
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
    assert!(shows(&app, "Set up") && !shows(&app, "Set up again"));

    app.update(Message::SetupHintChanged("like bin/dev".into()));
    app.update(Message::SetupPressed);
    tick_until(&mut app, waiting_for_approval);

    assert_eq!((app.tab(), app.setup_hint()), (Tab::Runs, ""));
    assert!(shows(&app, "Save this setup?") && shows(&app, "Save setup"));
    assert_eq!(app.stages(), [("Set up", Step::Current)]);
    assert!(app.environment_lines().is_empty(), "nothing is saved before approval");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    app.update(Message::TabSelected(Tab::Repository));

    assert!(
        shows(&app, "Set up again") && shows(&app, "Start") && shows(&app, "true"),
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

    assert!(shows(&app, "What do you want to change?") && shows(&app, "New change"));
    assert_eq!(std::fs::read_to_string(&recents).unwrap(), dir.path().display().to_string());
    let later = App::with_recents(Engine::open(folder.path()), recents);
    assert_eq!(later.recents(), [dir.path()]);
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
    std::fs::write(dir.path().join(".ralph/flows/hello.toml"), "[[step]]\nrun = \"exit 3\"\n").unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = app(&dir, MockRunner::with_lines(["x"]));

    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("failed"));

    let flows = section(&app, "Flows");
    assert_eq!(flows.rows.len(), 1);
    assert!(
        flows.rows[0]
            .text()
            .starts_with("hello (on the change)\n   failed at step 1, run exit 3")
    );
    assert!(shows(&app, "Flows") && shows(&app, &flows.rows[0].detail));
}

#[test]
fn the_change_is_reviewed_as_a_tour_one_stop_at_a_time() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(["x"])
        .writing_file("notes.txt", "remember the milk\n")
        .committing()
        .writing("tour", "## Notes are kept in a file\nThe task asks for notes.\nHunks: H1\n");
    let mut app = interactive_app(&dir, runner);

    start(&mut app);
    approve_up_to(&mut app, "tour");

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
    std::fs::write(
        dir.path().join(".ralph/flows/files.toml"),
        "[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("extra.txt"));

    start(&mut app);
    approve_up_to(&mut app, "differences");

    assert!(
        matches!(app.waiting(), Some(Waiting::Approval { content, .. }) if content.contains("files/listing") && content.contains("+extra.txt"))
    );
    assert!(shows(&app, "Review what changed on screen"));

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));

    assert!(section(&app, "Before and after").text()[0].starts_with("files/listing (changed) [accepted]\n"));
    assert!(shows(&app, "accepted") && !shows(&app, "not sorted"));
}

#[test]
fn a_runs_demo_is_listed_with_its_files() {
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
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
    assert!(!shows(&app, "transcript.txt") && shows(&app, "Show activity"));
    app.update(Message::DetailsToggled);
    assert!(shows(&app, "tour") && shows(&app, "transcript.txt") && shows(&app, "Hide activity"));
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
    assert!(app.stages().is_empty());

    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    let stages = |app: &App| app.stages().into_iter().map(|stage| stage.1).collect::<Vec<_>>();
    assert_eq!(app.stages()[0], ("Proposal", Step::Current));
    assert!(shows(&app, "Proposal") && shows(&app, "Plan") && shows(&app, "Build") && shows(&app, "Result"));
    assert!(!shows(&app, "recheck"));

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
        (Tone::Wait, "Waiting for you to review the proposal")
    );
    assert!(app.review().is_some(), "the document itself is shown in the review card");
}

#[test]
fn a_change_is_written_on_its_own_screen_and_then_its_run_takes_over() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    assert_eq!(app.tab(), Tab::New);
    assert!(shows(&app, "What do you want to change?") && shows(&app, "Start"));

    start(&mut app);
    assert_eq!(app.tab(), Tab::Runs);
    assert!(!shows(&app, "What do you want to change?"));

    app.update(Message::NewPressed);
    assert!(shows(&app, "What do you want to change?"));
    let run = app.run_rows()[0].id.clone();
    app.update(Message::RunSelected(run));
    assert_eq!(app.tab(), Tab::Runs);
}

#[test]
fn a_plan_can_be_sent_back_and_then_approved_in_the_app() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(["x"]);
    let mut app = interactive_app(&dir, runner.clone());
    start(&mut app);
    approve_up_to(&mut app, "plan");
    assert!(app.review().is_some() && shows(&app, "Review the plan") && shows(&app, "Approve and build"));
    assert!(
        matches!(app.waiting(), Some(Waiting::Approval { content, .. }) if content.contains("mock approach") && content.contains("Mock slice"))
    );
    assert!(app.sections().iter().all(|section| section.title != "Build"));

    app.update(Message::FeedbackChanged("smaller steps".into()));
    app.update(Message::RevisePressed);
    assert_eq!(app.feedback(), "");
    tick_until(&mut app, |app| {
        runner.prompts().iter().any(|prompt| prompt.contains("smaller steps")) && waiting_for_approval(app)
    });

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    assert_eq!(app.waiting(), None);
    let slices = section(&app, "Build").text();
    assert!(
        slices[0].starts_with("1. Mock slice (built on ") && slices[0].contains("\n   The mock outcome."),
        "{slices:?}"
    );
    assert!(shows(&app, "1. Mock slice") && shows(&app, "The mock outcome."));
}

#[test]
fn a_recording_opens_in_a_view_that_fills_the_window_and_is_stepped_with_the_keyboard() {
    use iced::keyboard::{Key, key::Named};
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    app.update(Message::ExpandToggled);
    assert!(!app.expanded(), "there is nothing to show yet");

    let pictures = tempfile::tempdir().unwrap();
    let shots: Vec<_> = ["one.png", "two.png"].iter().map(|name| pictures.path().join(name)).collect();
    for shot in &shots {
        std::fs::write(shot, PIXEL).unwrap();
    }
    let demo = ralph_core::state::Demo {
        flow: "checkout".into(),
        screenshots: shots,
        transcript: None,
        video: Some(pictures.path().join("demo.mp4")),
        url: None,
        before: None,
    };
    let recorded = ralph_core::event::Event::DemoRecorded {
        phase: "result".into(),
        demo,
        failure: None,
    };
    let run = app.run_rows()[0].id.clone();
    ralph_core::store::RunStore::for_repo(dir.path()).append(&run, recorded).unwrap();
    app.update(Message::Tick);
    assert!(shows(&app, "Full view") && shows(&app, "checkout, 1 of 2") && shows(&app, "New change"));

    app.update(Message::ExpandToggled);

    assert!(app.expanded() && app.video().is_some());
    assert!(shows(&app, "Close") && shows(&app, "Open the video") && shows(&app, "1 of 2"));
    assert!(!shows(&app, "New change"), "the recording has the whole window");
    app.update(shortcut(&Key::Named(Named::ArrowRight)).unwrap());
    assert!(shows(&app, "2 of 2"));
    app.update(shortcut(&Key::Named(Named::Escape)).unwrap());
    assert!(!app.expanded() && shows(&app, "New change"));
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
    let notes = |app: &App| -> Vec<String> { section(app, "Build").rows.into_iter().map(|row| row.note).collect() };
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
fn a_note_typed_on_the_run_page_reaches_a_running_run() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000))
        .delay(Duration::from_millis(5))
        .finishing_when("use the blue one");
    let mut app = app(&dir, runner);
    start(&mut app);
    assert!(shows(&app, "Send") && !shows(&app, "Follow up"));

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
    assert!(shows(&app, "Follow up") && !shows(&app, "Send"));

    app.update(Message::NoteChanged("Tidy the names".into()));
    app.update(Message::NotePressed);

    tick_until(&mut app, |app| {
        app.selected_status() == Some("completed") && section(app, "Build").rows.len() == 2
    });
    assert!(shows(&app, "2. Tidy the names") && shows(&app, "follow-up: Tidy the names"));
}

fn publishing_repo() -> (tempfile::TempDir, tempfile::TempDir) {
    let dir = ralph_core::testkit::git_repo();
    let origin = tempfile::tempdir().unwrap();
    ralph_core::testkit::git(origin.path(), &["init", "-q", "--bare"]);
    ralph_core::testkit::git(dir.path(), &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    let config = "[publish]\ncommand = [\"false\"]\n";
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
    assert!(shows(&app, "Open the pull requests?") && shows(&app, "Open pull requests") && !shows(&app, "Approve"));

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

    assert!(shows(&app, "Is this what you meant?") && shows(&app, "Looks right") && !shows(&app, "Activity"));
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
        Capability::DiscardRun => "Discard",
        Capability::Approve => "Approve",
        Capability::Revise => "Request changes",
        Capability::Decline => "Not now",
        Capability::SetUp => "Set up",
        Capability::SaveFragment => "Save",
        Capability::ResetFragment => "Restore Ralph's wording",
        Capability::Steer => "Send",
        Capability::FollowUp => "Follow up",
        Capability::ListRuns => "Changes",
        Capability::ShowRun => "Done",
        Capability::ListSlices => "Build",
        Capability::ShowProposal => "Is this what you meant?",
        Capability::WatchRun => "Activity",
        Capability::ShowProfile => "Checks",
        Capability::ListFragments => "Used by every step",
        Capability::ShowFragment => "Test-first rules",
        Capability::ShowEnvironment => "Your app",
        Capability::ListFlows => "files (1 step)",
        Capability::ShowFlowResults => "on the change",
        Capability::ShowDifferences => "Before and after",
        Capability::ShowDemo => "Demo",
    }
}

#[test]
fn everything_the_engine_can_do_appears_on_screen_in_the_app() {
    let mut seen: Vec<String> = Vec::new();
    let dir = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    std::fs::create_dir_all(dir.path().join(".ralph/fragments")).unwrap();
    std::fs::write(dir.path().join(".ralph/fragments/tdd.md"), "my tdd rules").unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[env]\nup = \"true\"\n").unwrap();
    let flow = "demo = true\n\n[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n";
    std::fs::write(dir.path().join(".ralph/flows/files.toml"), flow).unwrap();
    ralph_core::testkit::git(dir.path(), &["add", "-A"]);
    ralph_core::testkit::git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("extra.txt"));
    seen.extend(shown(&app));
    start(&mut app);
    for artifact in ["proposal", "plan"] {
        tick_until(&mut app, waiting_on(artifact));
        seen.extend(shown(&app));
        app.update(Message::ApprovePressed);
    }
    tick_until(&mut app, |app| app.waiting().is_none());
    seen.extend(shown(&app));
    tick_until(&mut app, waiting_on("differences"));
    seen.extend(shown(&app));
    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    seen.extend(shown(&app));
    app.update(Message::DetailsToggled);
    seen.extend(shown(&app));
    app.update(Message::TabSelected(Tab::Repository));
    seen.extend(shown(&app));
    app.update(Message::TabSelected(Tab::Instructions));
    app.update(Message::FragmentSelected("tdd".into()));
    seen.extend(shown(&app));

    let (dir, _origin) = publishing_repo();
    let mut app = interactive_app(&dir, MockRunner::with_lines(["x"]).touching("thing.txt").committing());
    app.update(Message::AutoToggled(true));
    seen.extend(shown(&app));
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);
    seen.extend(shown(&app));

    for capability in Capability::ALL {
        let text = on_screen(capability);
        assert!(
            seen.iter().any(|seen| seen == text),
            "{capability:?}: nothing on screen reads {text:?}"
        );
    }
}

#[test]
fn a_fix_is_proposed_as_the_problem_to_confirm() {
    let dir = ralph_core::testkit::git_repo();
    let flow = "[[step]]\nrun = \"echo teh typo\"\nsnapshot = \"readme\"\n";
    let runner = MockRunner::with_lines(["x"])
        .writing_file(".ralph/flows/readme.toml", flow)
        .writing("proposal", "Kind: fix\n\n## What you will see\nThe typo.\n");
    let mut app = interactive_app(&dir, runner);
    start(&mut app);
    tick_until(&mut app, waiting_for_approval);

    assert!(shows(&app, "Is this the problem?") && shows(&app, "That's the problem"));
    assert!(!shows(&app, "Kind: fix") && !shows(&app, "Looks right"));
}

#[test]
fn a_demo_recorded_before_the_change_too_is_shown_beside_the_one_after() {
    let dir = ralph_core::testkit::git_repo();
    let mut app = app(&dir, MockRunner::with_lines(["x"]));
    start(&mut app);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    let pictures = tempfile::tempdir().unwrap();
    let shot = |name: &str| {
        let path = pictures.path().join(name);
        std::fs::write(&path, PIXEL).unwrap();
        path
    };
    let before = ralph_core::state::Demo {
        flow: "checkout".into(),
        screenshots: vec![shot("before.png")],
        transcript: None,
        video: Some(pictures.path().join("before.mp4")),
        url: None,
        before: None,
    };
    let demo = ralph_core::state::Demo {
        screenshots: vec![shot("one.png"), shot("two.png")],
        video: Some(pictures.path().join("after.mp4")),
        before: Some(Box::new(before.clone())),
        ..before
    };
    let recorded = ralph_core::event::Event::DemoRecorded {
        phase: "result".into(),
        demo,
        failure: None,
    };
    let run = app.run_rows()[0].id.clone();
    ralph_core::store::RunStore::for_repo(dir.path()).append(&run, recorded).unwrap();
    app.update(Message::Tick);

    assert!(shows(&app, "Before") && shows(&app, "After") && shows(&app, "checkout, 1 of 2"));
    assert!(
        app.shots()
            .iter()
            .all(|shot| shot.before.as_ref().is_some_and(|path| path.ends_with("before.png")))
    );
    app.update(Message::ExpandToggled);
    assert!(shows(&app, "Open the video from before") && shows(&app, "Open the video"));
}
