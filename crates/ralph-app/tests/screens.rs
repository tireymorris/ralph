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
use ralph_core::runner::MockRunner;
use ralph_core::state::Waiting;
use ralph_core::testkit::{git, git_repo};

const SLICES: &str = "[[slice]]\nname = \"Show the cart total\"\noutcome = \"A shopper sees the total of the cart update as items are added.\"\ntests = [\"the total sums every line\", \"an empty cart shows zero\"]\n\n[[slice]]\nname = \"Apply a discount code\"\noutcome = \"A shopper with a valid code pays less.\"\ntests = [\"a valid code reduces the total\", \"an unknown code is refused\"]\n";
const PLAN: &str = "## Approach\nKeep the total in `Cart`, recomputed whenever a line changes, and render it from the cart partial. Discount codes are looked up in a new `Discount` model and applied as a line of their own.\n\n## Risks\nRounding: totals are kept in cents and formatted at the edge.\n\n## Tests\nUnit tests for the sum and the discount, and one flow that adds two items and applies a code.\n";
const TOUR: &str =
    "## The cart keeps its own total\nEvery change to a line recomputes the total, so the page never adds prices itself.\nHunks: H1\n";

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
    fs::create_dir_all(dir.path().join(".ralph/flows")).unwrap();
    fs::write(
        dir.path().join(".ralph/config.toml"),
        "[env]\nup = \"true\"\nurl = \"http://localhost:{port}\"\n",
    )
    .unwrap();
    let flow = "demo = true\n\n[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n";
    fs::write(dir.path().join(".ralph/flows/cart.toml"), flow).unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "add a flow"]);
    let runner = MockRunner::with_lines(["Reading the cart module", "Wrote the failing tests", "All checks pass"])
        .writing("plan", PLAN)
        .writing("slices", SLICES)
        .writing("tour", TOUR)
        .writing("verification", "- `cart/listing`: intended, the task adds the cart total\n")
        .writing_file("cart.rb", "class Cart\n  def total = lines.sum(&:price)\nend\n")
        .committing();
    let mut app = app(dir.path(), runner);
    shoot(&app, "01-new-change");

    app.update(Message::StartPressed);
    shoot(&app, "02-blank-prompt-error");

    start(&mut app, "Show a running total in the cart and support discount codes");
    tick_until(&mut app, waiting_on("proposal"));
    shoot(&app, "03-proposal");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, waiting_on("plan"));
    app.update(Message::FeedbackChanged("Split the discount work in two".into()));
    shoot(&app, "04-plan");

    app.update(Message::FeedbackChanged(String::new()));
    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| {
        app.waiting().is_some() || app.selected_status() == Some("completed")
    });
    shoot(&app, "05-result");
    app.update(Message::StopStepped(true));
    shoot(&app, "06-result-next-stop");

    app.update(Message::ApprovePressed);
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    shoot(&app, "07-done");
    app.update(Message::DetailsToggled);
    shoot(&app, "08-done-with-activity");

    app.update(Message::TabSelected(Tab::Instructions));
    shoot(&app, "09-instructions");
    app.update(Message::TabSelected(Tab::Repository));
    shoot(&app, "10-settings");
    app.update(Message::NewPressed);
    shoot(&app, "11-new-change-with-runs");

    let elsewhere = tempfile::tempdir().unwrap();
    let recents = elsewhere.path().join("recent");
    fs::write(&recents, format!("{}\n/Users/sam/code/storefront", dir.path().display())).unwrap();
    let welcome = App::with_recents(ralph_core::engine::Engine::open(elsewhere.path()), recents);
    shoot(&welcome, "12-welcome");
}

#[test]
fn the_screens_for_a_recording_in_the_window_and_filling_it() {
    let Some(pictures) = out() else { return };
    let dir = git_repo();
    let mut app = app(dir.path(), MockRunner::with_lines(["Added the export file"]));
    app.update(Message::AutoToggled(true));
    start(&mut app, "Add a CSV export to the orders page");
    tick_until(&mut app, |app| app.selected_status() == Some("completed"));
    shoot(&app, "13-done-without-recordings");

    let taken = ["01-new-change-wgpu.png", "04-plan-wgpu.png", "10-settings-wgpu.png"];
    let screenshots: Vec<PathBuf> = taken.iter().map(|name| pictures.join(name)).filter(|path| path.exists()).collect();
    if screenshots.is_empty() {
        return;
    }
    let demo = ralph_core::state::Demo {
        flow: "export-orders".into(),
        screenshots,
        transcript: None,
        video: Some(pictures.join("demo.mp4")),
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
    shoot(&app, "14-recording");
    app.update(Message::ExpandToggled);
    app.update(Message::ShotStepped(true));
    shoot(&app, "15-recording-full-view");
    app.update(Message::ExpandToggled);

    let earlier = ralph_core::state::Demo {
        flow: "export-orders".into(),
        screenshots: taken
            .iter()
            .rev()
            .map(|name| pictures.join(name))
            .filter(|path| path.exists())
            .collect(),
        transcript: None,
        video: Some(pictures.join("before.mp4")),
        url: None,
        before: None,
    };
    let paired = ralph_core::event::Event::DemoRecorded {
        phase: "result".into(),
        demo: ralph_core::state::Demo {
            screenshots: earlier.screenshots.iter().rev().cloned().collect(),
            before: Some(Box::new(earlier.clone())),
            ..earlier
        },
        failure: None,
    };
    ralph_core::store::RunStore::for_repo(dir.path()).append(&run, paired).unwrap();
    app.update(Message::Tick);
    shoot(&app, "15b-recording-before-and-after");
    app.update(Message::ExpandToggled);
    shoot(&app, "15c-recording-before-and-after-full-view");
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
    shoot(&app, "16-new-change-offers-setup");
    app.update(Message::SetupPressed);
    tick_until(&mut app, waiting_on("environment"));
    shoot(&app, "17-setup-approval");
}
