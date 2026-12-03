#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::{Font, Settings, Size};
use iced_test::Simulator;
use ralph_app::app::{App, Message, Tab};
use ralph_app::view::{WINDOW, theme, view};
use ralph_core::engine::Engine;

const PASSES: usize = 6;
const USAGE: &str = "usage: drive REPO PICTURE.png (look | instructions | settings | expand [N] | start PROMPT | setup HINT | approve | decline | details | next | revise TEXT | note TEXT | follow TEXT | stop | discard)";

fn shoot(app: &App, path: &PathBuf) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_file_name(format!("{}-wgpu.png", path.file_stem().unwrap().to_string_lossy())));
    let settings = Settings {
        default_font: Font::with_name("Arial"),
        ..Settings::default()
    };
    let mut ui = Simulator::with_size(settings, Size::new(WINDOW.0, WINDOW.1), view(app));
    for _ in 0..PASSES {
        let _ = ui.snapshot(&theme()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }
    let stem = path.with_extension("");
    ui.snapshot(&theme()).unwrap().matches_image(&stem).unwrap();
}

fn main() {
    if let Some(code) = ralph_core::worker::run_if_requested(std::env::args_os()) {
        std::process::exit(code);
    }
    let mut args = std::env::args().skip(1);
    let (Some(repo), Some(picture), Some(action)) = (args.next(), args.next(), args.next()) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let said = args.collect::<Vec<String>>().join(" ");
    let mut app = App::new(Engine::open(std::path::absolute(repo).unwrap()));
    if let Some(run) = std::env::var("DRIVE_RUN").ok().and_then(|run| run.parse().ok()) {
        app.update(Message::RunSelected(run));
    }
    let before = app.waiting().cloned();
    let mut waits = true;
    match action.as_str() {
        "look" => waits = false,
        "instructions" => {
            app.update(Message::TabSelected(Tab::Instructions));
            waits = false;
        }
        "expand" => {
            app.update(Message::ExpandToggled);
            for _ in 0..said.parse().unwrap_or(0) {
                app.update(Message::ShotStepped(true));
            }
            waits = false;
        }
        "settings" => {
            app.update(Message::TabSelected(Tab::Repository));
            waits = false;
        }
        "start" => {
            app.update(Message::PromptChanged(said));
            app.update(Message::StartPressed);
        }
        "setup" => {
            app.update(Message::SetupHintChanged(said));
            app.update(Message::SetupPressed);
        }
        "approve" => app.update(Message::ApprovePressed),
        "decline" => app.update(Message::DeclinePressed),
        "details" => {
            app.update(Message::DetailsToggled);
            waits = false;
        }
        "next" => {
            for _ in 0..said.parse().unwrap_or(1) {
                app.update(Message::StopStepped(true));
            }
            waits = false;
        }
        "revise" => {
            app.update(Message::FeedbackChanged(said));
            app.update(Message::RevisePressed);
        }
        "note" => {
            app.update(Message::NoteChanged(said));
            app.update(Message::NotePressed);
            waits = false;
        }
        "follow" => {
            app.update(Message::NoteChanged(said));
            app.update(Message::NotePressed);
            std::thread::sleep(Duration::from_secs(5));
            app.update(Message::Tick);
        }
        "stop" => app.update(Message::CancelPressed),
        "discard" => {
            app.update(Message::DiscardPressed);
            app.update(Message::DiscardConfirmed);
            waits = false;
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
    if let Some(error) = app.error() {
        println!("error: {error}");
    }
    let limit = std::env::var("DRIVE_WAIT").ok().and_then(|secs| secs.parse().ok()).unwrap_or(900);
    let deadline = Instant::now() + Duration::from_secs(limit);
    let settled = |app: &App| {
        let finished = matches!(app.selected_status(), Some("completed" | "failed" | "cancelled"));
        finished || app.waiting().is_some_and(|waiting| Some(waiting) != before.as_ref())
    };
    while waits && app.error().is_none() && !settled(&app) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(300));
        app.update(Message::Tick);
    }
    app.update(Message::Tick);
    shoot(&app, &PathBuf::from(&picture));
    println!("status: {:?}", app.selected_status());
    println!("waiting: {:?}", app.waiting());
    for entry in app.log().iter().rev().take(25).rev() {
        println!("  {}", entry.text);
    }
}
