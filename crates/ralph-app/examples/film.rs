#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::{Font, Settings, Size};
use iced_test::Simulator;
use ralph_app::app::{App, Message};
use ralph_app::view::{WINDOW, theme, view};
use ralph_core::engine::Engine;
use ralph_core::state::Waiting;

const TYPED_AT_ONCE: usize = 3;

struct Film {
    folder: PathBuf,
    taken: usize,
}

impl Film {
    fn shoot(&mut self, app: &App, kind: &str, passes: usize) {
        let settings = Settings {
            default_font: Font::with_name("Arial"),
            ..Settings::default()
        };
        let mut ui = Simulator::with_size(settings, Size::new(WINDOW.0, WINDOW.1), view(app));
        for _ in 1..passes {
            let _ = ui.snapshot(&theme()).unwrap();
            std::thread::sleep(Duration::from_millis(250));
        }
        self.taken += 1;
        let stem = self.folder.join(format!("f-{:05}", self.taken));
        ui.snapshot(&theme()).unwrap().matches_image(&stem).unwrap();
        let mut list = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.folder.join("frames.txt"))
            .unwrap();
        writeln!(list, "f-{:05}-wgpu.png {kind}", self.taken).unwrap();
    }

    fn walk_shots(&mut self, app: &mut App) {
        for _ in 1..app.shots().len() {
            app.update(Message::ShotStepped(true));
            self.shoot(app, "step", 5);
        }
    }
}

fn main() {
    if let Some(code) = ralph_core::worker::run_if_requested(std::env::args_os()) {
        std::process::exit(code);
    }
    let mut args = std::env::args().skip(1);
    let (Some(repo), Some(folder)) = (args.next(), args.next()) else {
        eprintln!("usage: film REPO FOLDER [PROMPT]");
        std::process::exit(2);
    };
    let prompt = args.collect::<Vec<String>>().join(" ");
    std::fs::create_dir_all(&folder).unwrap();
    let taken = std::fs::read_dir(&folder)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .is_ok_and(|entry| entry.path().extension().is_some_and(|kind| kind == "png"))
        })
        .count();
    let mut film = Film {
        folder: Path::new(&folder).to_path_buf(),
        taken,
    };
    let mut app = App::new(Engine::open(std::path::absolute(repo).unwrap()));
    let mut handled: Option<Waiting> = None;
    if !prompt.is_empty() {
        app.update(Message::NewPressed);
        film.shoot(&app, "hold", 3);
        let letters = prompt.chars().collect::<Vec<char>>();
        for end in (TYPED_AT_ONCE..letters.len()).step_by(TYPED_AT_ONCE) {
            app.update(Message::PromptChanged(letters[..end].iter().collect()));
            film.shoot(&app, "type", 1);
        }
        app.update(Message::PromptChanged(prompt));
        film.shoot(&app, "hold", 1);
        app.update(Message::StartPressed);
    }
    loop {
        app.update(Message::Tick);
        if let Some(error) = app.error() {
            println!("error: {error}");
            break;
        }
        if matches!(app.selected_status(), Some("completed" | "failed" | "cancelled")) {
            film.shoot(&app, "long", 5);
            break;
        }
        let waiting = app.waiting().cloned();
        if waiting.is_none() || waiting == handled {
            film.shoot(&app, "work", 2);
            std::thread::sleep(Duration::from_millis(700));
            continue;
        }
        let Some(Waiting::Approval { phase, .. }) = waiting.clone() else {
            break;
        };
        println!("waiting at {phase}");
        handled = waiting;
        film.shoot(&app, "long", 6);
        match phase.as_str() {
            "proposal" => {
                film.walk_shots(&mut app);
                film.shoot(&app, "long", 3);
                app.update(Message::ApprovePressed);
            }
            "plan" => app.update(Message::ApprovePressed),
            "result" => {
                film.walk_shots(&mut app);
                film.shoot(&app, "hold", 3);
                for _ in 1..app.tour().len() {
                    app.update(Message::StopStepped(true));
                    film.shoot(&app, "long", 4);
                }
                app.update(Message::ApprovePressed);
            }
            "publish" => app.update(Message::DeclinePressed),
            _ => break,
        }
    }
    println!("status: {:?}", app.selected_status());
    println!(
        "waiting: {:?}",
        app.waiting().map(|Waiting::Approval { phase, artifact, .. }| (phase, artifact))
    );
}
