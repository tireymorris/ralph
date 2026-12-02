use std::process::ExitCode;
use std::time::Duration;

use ralph_app::app::{App, Message};
use ralph_app::view::{WINDOW, theme, view};
use ralph_core::engine::Engine;

const REFRESH: Duration = Duration::from_millis(300);

fn main() -> ExitCode {
    if let Some(code) = ralph_core::worker::run_if_requested(std::env::args_os()) {
        return ExitCode::from(code as u8);
    }
    let repo = std::env::args_os().nth(1).map_or_else(|| ".".into(), std::path::PathBuf::from);
    let repo = match std::path::absolute(&repo) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("error: {}: {error}", repo.display());
            return ExitCode::FAILURE;
        }
    };
    let result = iced::application(move || App::new(Engine::open(repo.clone())), update, view)
        .title("Ralph")
        .theme(|_: &App| theme())
        .window(window())
        .subscription(|_| iced::time::every(REFRESH).map(|_| Message::Tick))
        .run();
    match result {
        Ok(()) => ExitCode::SUCCESS,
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

fn update(app: &mut App, message: Message) {
    app.update(message);
}
