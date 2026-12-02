#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::{Font, Settings, Size};
use iced_test::Simulator;
use ralph_app::app::{App, Message, Tab};
use ralph_app::view::{WINDOW, theme, view};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::runner::{MOCK_DESIGN, MockRunner};
use ralph_core::state::Waiting;
use ralph_core::testkit::{git, git_repo};

const SLICES: &str = "[[slice]]\nname = \"Show the cart total\"\noutcome = \"A shopper sees the total of the cart update as items are added.\"\ntests = [\"the total sums every line\", \"an empty cart shows zero\"]\n\n[[slice]]\nname = \"Apply a discount code\"\noutcome = \"A shopper with a valid code pays less.\"\ntests = [\"a valid code reduces the total\", \"an unknown code is refused\"]\n";
const VERIFY: &str = "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\ntriage = \"triage\"\n\n[[pipeline]]\nname = \"demo\"\nkind = \"demo\"\n";

fn out() -> Option<PathBuf> {
    std::env::var_os("RALPH_SCREENS_DIR").map(PathBuf::from)
}

fn shoot(app: &App, name: &str) {
    let Some(dir) = out() else { return };
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    let _ = fs::remove_file(dir.join(format!("{name}-tiny-skia.png")));
    let settings = Settings {
        default_font: Font::with_name("Arial"),
        ..Settings::default()
    };
    let mut ui = Simulator::with_size(settings, Size::new(WINDOW.0, WINDOW.1), view(app));
    let _ = ui.snapshot(&theme()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(ui.snapshot(&theme()).unwrap().matches_image(&path).unwrap());
}

fn app(dir: &Path, runner: MockRunner) -> App {
    App::new(Engine::with_spawner(dir, Box::new(ThreadSpawner::new(Arc::new(runner)))))
}

fn start(app: &mut App, prompt: &str) {
    app.update(Message::PromptChanged(prompt.into()));
    app.update(Message::StartPressed);
}

fn tick_until(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(app) {
        assert!(Instant::now() < deadline, "timed out; status = {:?}", app.selected_status());
        std::thread::sleep(Duration::from_millis(10));
        app.update(Message::Tick);
    }
}

fn waiting_on(artifact: &'static str) -> impl Fn(&App) -> bool {
    move |app| matches!(app.waiting(), Some(Waiting::Approval { artifact: waiting, .. }) if waiting == artifact)
}

#[test]
fn the_screens_a_person_sees_from_an_empty_repository_to_a_built_stack() {
    if out().is_none() {
        eprintln!("skipped: set RALPH_SCREENS_DIR to write screenshots of the app");
        return;
    }
    let dir = git_repo();
    let runner = MockRunner::with_lines(["Reading the cart module", "Wrote the failing tests", "All checks pass"])
        .writing(
            "clarify-questions",
            "- Should the total include tax?\n- Which currencies must be supported?\n",
        )
        .writing("design", MOCK_DESIGN.replace("User interface: no", "User interface: yes"))
        .writing("slices", SLICES)
        .drawing("cart.png")
        .committing();
    let mut app = app(dir.path(), runner);
    shoot(&app, "01-empty");

    app.update(Message::StartPressed);
    shoot(&app, "02-blank-prompt-error");

    start(&mut app, "Show a running total in the cart and support discount codes");
    tick_until(&mut app, |app| matches!(app.waiting(), Some(Waiting::Answers { .. })));
    app.update(Message::AnswerChanged(0, "No, tax is added at checkout".into()));
    shoot(&app, "03-questions");

    app.update(Message::AnswerChanged(1, "Only USD for now".into()));
    app.update(Message::AnswersSubmitted);
    tick_until(&mut app, waiting_on("design"));
    shoot(&app, "04-design-approval");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, waiting_on("prototype"));
    for path in app.gallery() {
        fs::copy(out().unwrap().join("04-design-approval-wgpu.png"), path).unwrap();
    }
    shoot(&app, "05-prototype-approval");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, waiting_on("slices"));
    app.update(Message::FeedbackChanged("Split the discount slice in two".into()));
    shoot(&app, "06-slices-approval");

    app.update(Message::FeedbackChanged(String::new()));
    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    shoot(&app, "07-completed-stack");

    app.update(Message::TabSelected(Tab::Steps));
    shoot(&app, "08-steps");
    app.update(Message::StepSelected(7));
    shoot(&app, "12-step-check");
    app.update(Message::StepSelected(1));
    shoot(&app, "19-step-agent");
    app.update(Message::TabSelected(Tab::Repository));
    shoot(&app, "13-settings-before-setup");
    app.update(Message::NewPressed);
    shoot(&app, "14-new-change-with-runs");

    let elsewhere = tempfile::tempdir().unwrap();
    let recents = elsewhere.path().join("recent");
    fs::write(&recents, format!("{}\n/Users/sam/code/storefront", dir.path().display())).unwrap();
    let welcome = App::with_recents(ralph_core::engine::Engine::open(elsewhere.path()), recents);
    shoot(&welcome, "15-welcome");
}

#[test]
fn the_screens_for_differences_and_a_demo() {
    if out().is_none() {
        return;
    }
    let dir = git_repo();
    fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    fs::write(
        dir.path().join(".ralph/config.toml"),
        format!("{VERIFY}\n[env]\nup = \"true\"\nurl = \"http://localhost:{{port}}\"\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join(".ralph/flows/files.toml"),
        "demo = true\n\n[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n",
    )
    .unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let runner = MockRunner::with_lines(["Added the export file"])
        .touching("export.csv")
        .writing("verification", "- `files/listing`: intended, the task adds an export file\n");
    let mut app = app(dir.path(), runner);

    start(&mut app, "Add a CSV export");
    tick_until(&mut app, waiting_on("differences"));
    shoot(&app, "09-differences-approval");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    shoot(&app, "10-completed-with-demo");

    start(&mut app, "Rename the export");
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    shoot(&app, "11-two-runs");
    app.update(Message::TabSelected(Tab::Repository));
    shoot(&app, "16-settings-after-setup");
}

#[test]
fn the_screens_for_setting_up() {
    if out().is_none() {
        return;
    }
    let dir = git_repo();
    let environment = "up = \"bin/dev --port $RALPH_PORT\"\nready = \"true\"\nurl = \"http://localhost:{port}\"\n";
    let runner = MockRunner::with_lines(["Read Procfile.dev and bin/dev", "Started Rails and Vite on a free port"])
        .writing("environment", environment.replace("bin/dev --port $RALPH_PORT", "true"))
        .writing_file(".ralph/flows/sign-in.toml", "[[step]]\nrun = \"true\"\nsnapshot = \"signed-in\"\n");
    let mut app = app(dir.path(), runner);
    app.update(Message::SetupHintChanged("start it the way ~/bin/dev does, without ngrok".into()));
    shoot(&app, "17-new-change-offers-setup");
    app.update(Message::SetupPressed);
    tick_until(&mut app, waiting_on("environment"));
    shoot(&app, "18-setup-approval");
}
