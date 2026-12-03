use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use ralph_app::app::{App, Message};
use ralph_app::view::{WINDOW, shortcut, theme, view};
use ralph_core::engine::Engine;
use ralph_core::id::RunId;
use ralph_core::store::RunStore;
use ralph_core::workspace::CONFIG_DIR_ENV;

const REFRESH: Duration = Duration::from_millis(300);
const BEAT: Duration = Duration::from_millis(1500);
const FRAME: Duration = Duration::from_millis(100);
const RECENTS_FILE: &str = "recent";
const HELP: &str = "\
Ralph takes a change from a sentence to draft pull requests.

Usage: ralph [REPOSITORY]

Opens the app on REPOSITORY, or on the current folder when it is a git repository, or on the
repository you last had open. Everything else happens in the window:

  New change     describe what to build
  Changes        follow a change through its four stages and review each one:
                 a mock of it, the plan, the build, and the result before publishing
  Settings       let Ralph work out how to start your app; see its flows and checks
  Instructions   change the wording Ralph gives its agents at each step

  -h, --help      Print this help
  -V, --version   Print the version
  --timings [RUN] Print where the time went in a change of the repository in the current
                  folder: the newest one, the one named RUN, or `all` for one line each";

fn main() -> ExitCode {
    if let Some(code) = ralph_core::worker::run_if_requested(std::env::args_os()) {
        return ExitCode::from(code as u8);
    }
    let asked = std::env::args().nth(1);
    match asked.as_deref() {
        Some("--version" | "-V") => {
            println!("ralph {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("--timings") => return timings(std::env::args().nth(2).as_deref()),
        _ => {}
    }
    let recents = std::env::var_os(CONFIG_DIR_ENV)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("ralph")))
        .map(|dir| dir.join(RECENTS_FILE));
    let last = || {
        let listed = recents.as_ref().and_then(|file| std::fs::read_to_string(file).ok())?;
        listed.lines().next().map(PathBuf::from).filter(|path| path.is_dir())
    };
    let here = PathBuf::from(".");
    let repo = match asked {
        Some(repo) => PathBuf::from(repo),
        None if ralph_core::git::is_repository(&here) => here,
        None => last().unwrap_or(here),
    };
    let repo = match std::path::absolute(&repo) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("error: {}: {error}", repo.display());
            return ExitCode::FAILURE;
        }
    };
    let open = move || match &recents {
        Some(file) => App::with_recents(Engine::open(repo.clone()), file.clone()),
        None => App::new(Engine::open(repo.clone())),
    };
    let result = iced::application(open, update, view)
        .title("Ralph")
        .theme(|_: &App| theme())
        .window(window())
        .subscription(|app| {
            let refresh = iced::time::every(REFRESH).map(|_| Message::Tick);
            let mut listening = vec![refresh];
            if app.playing() {
                let beat = if app.frame().is_some() { FRAME } else { BEAT };
                listening.push(iced::time::every(beat).map(|_| Message::Beat));
            }
            if app.expanded() {
                listening.push(iced::keyboard::listen().filter_map(|event| match event {
                    iced::keyboard::Event::KeyPressed { key, .. } => shortcut(&key),
                    _ => None,
                }));
            }
            iced::Subscription::batch(listening)
        })
        .run();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn timings(asked: Option<&str>) -> ExitCode {
    let store = RunStore::for_repo(&PathBuf::from("."));
    let shown = match asked {
        Some("all") => store.list().map(|runs| {
            let lines: Vec<String> = runs
                .iter()
                .rev()
                .filter_map(|run| {
                    let report = store.timings(&run.id).ok()?;
                    let prompt = run.state.prompt.lines().next().unwrap_or_default();
                    Some(format!("{}  {:<9}  {}  {prompt}", run.id, run.state.status.label(), report.total()))
                })
                .collect();
            lines.join("\n")
        }),
        Some(id) => id.parse::<RunId>().and_then(|id| store.timings(&id)).map(|report| report.render()),
        None => store.list().and_then(|runs| match runs.first() {
            Some(run) => store.timings(&run.id).map(|report| format!("{}\n{}", run.id, report.render())),
            None => Ok("no changes in this repository yet".to_owned()),
        }),
    };
    match shown {
        Ok(shown) => {
            println!("{shown}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn window() -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(WINDOW.0, WINDOW.1),
        min_size: Some(iced::Size::new(960.0, 600.0)),
        #[cfg(target_os = "macos")]
        platform_specific: iced::window::settings::PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        ..iced::window::Settings::default()
    }
}

fn update(app: &mut App, message: Message) -> iced::Task<Message> {
    if matches!(message, Message::OpenPressed) {
        let picked = rfd::AsyncFileDialog::new().set_title("Open a repository").pick_folder();
        return iced::Task::perform(picked, |folder| {
            Message::RepositoryPicked(folder.map(|folder| folder.path().to_owned()))
        });
    }
    app.update(message);
    iced::Task::none()
}
