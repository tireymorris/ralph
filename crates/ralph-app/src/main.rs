use std::process::ExitCode;
use std::time::Duration;

use iced::widget::{Column, button, checkbox, column, container, image, row, scrollable, text, text_input};
use iced::{Element, Fill};
use ralph_app::app::{App, Message};
use ralph_core::engine::Engine;
use ralph_core::state::Waiting;

const REFRESH: Duration = Duration::from_millis(300);
const SCREENSHOT_HEIGHT: f32 = 260.0;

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

fn update(app: &mut App, message: Message) {
    app.update(message);
}

fn view(app: &App) -> Element<'_, Message> {
    let composer = row![
        text_input("What should Ralph build?", app.prompt())
            .on_input(Message::PromptChanged)
            .on_submit(Message::StartPressed)
            .padding(10),
        button("Start run").on_press(Message::StartPressed).padding(10),
    ]
    .spacing(8);
    let auto = checkbox(app.auto())
        .label("Run without stopping for questions or approvals")
        .on_toggle(Message::AutoToggled);
    let pause = checkbox(app.pause())
        .label("Pause after each slice")
        .on_toggle(Message::PauseToggled);

    let runs = app.run_rows().into_iter().fold(column![].spacing(4), |list, run| {
        let label = text(format!("{}  {}", run.status, run.prompt)).size(14);
        let style = if run.selected { button::primary } else { button::secondary };
        list.push(button(label).width(Fill).style(style).on_press(Message::RunSelected(run.id)))
    });

    let lines = |lines: &[String]| {
        lines
            .iter()
            .fold(column![].spacing(2), |list, line| list.push(text(line.clone()).size(12)))
    };
    let fragments = app.fragment_rows().iter().fold(column![].spacing(2), |list, (name, source)| {
        let label = text(format!("{name} ({source})")).size(12);
        list.push(
            button(label)
                .style(button::text)
                .padding(2)
                .on_press(Message::FragmentSelected(name.clone())),
        )
    });
    let slices = app.slice_lines();
    let flow_results = app.flow_result_lines();
    let differences = app.difference_lines();
    let demo = app.demo_lines();
    let settings = column![
        text(if slices.is_empty() { "" } else { "Slices" }).size(14),
        lines(&slices),
        text(if flow_results.is_empty() { "" } else { "Flow results" }).size(14),
        lines(&flow_results),
        text(if differences.is_empty() { "" } else { "Differences" }).size(14),
        lines(&differences),
        text(if demo.is_empty() { "" } else { "Demo" }).size(14),
        lines(&demo),
        text("Pipeline").size(14),
        lines(app.pipeline_lines()),
        text(if app.environment_lines().is_empty() { "" } else { "Environment" }).size(14),
        lines(app.environment_lines()),
        text(if app.flow_lines().is_empty() { "" } else { "Flows" }).size(14),
        lines(app.flow_lines()),
        text("Repo profile").size(14),
        lines(app.profile_lines()),
        text("Fragments").size(14),
        fragments,
    ]
    .spacing(6);

    let main_pane = if let Some((name, body)) = app.viewed_fragment() {
        column![
            text(format!("Fragment: {name}")).size(18),
            scrollable(text(body.to_owned()).size(14)).width(Fill).height(Fill)
        ]
    } else {
        let timeline = app
            .timeline()
            .iter()
            .fold(column![].spacing(2), |lines, line| lines.push(text(line.as_str()).size(14)));
        let header = row![
            text(app.selected_status().unwrap_or("no run selected")).size(18).width(Fill),
            button("Cancel run").on_press_maybe(app.can_cancel().then_some(Message::CancelPressed)),
        ]
        .spacing(8);
        let pane = column![header, scrollable(timeline).width(Fill).height(Fill).anchor_bottom()];
        let shots = app.gallery();
        let pane = if shots.is_empty() {
            pane
        } else {
            let gallery = shots.into_iter().fold(row![].spacing(8), |gallery, path| {
                gallery.push(image(path).height(SCREENSHOT_HEIGHT))
            });
            pane.push(scrollable(gallery).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::default())))
        };
        match app.waiting() {
            Some(Waiting::Answers { questions, .. }) => pane.push(question_form(questions, app.answers())),
            Some(Waiting::Approval { artifact, .. }) => pane.push(review_form(artifact, app.feedback())),
            None => pane,
        }
    };

    let mut page = column![text(app.repo_label()).size(12), composer, row![auto, pause].spacing(16)].spacing(12);
    if let Some(error) = app.error() {
        page = page.push(text(error.to_owned()).style(text::danger));
    }
    page = page.push(
        row![
            column![scrollable(runs).height(Fill), scrollable(settings).height(Fill)]
                .spacing(12)
                .width(340),
            main_pane.spacing(8).width(Fill),
        ]
        .spacing(16)
        .height(Fill),
    );
    container(page).padding(16).into()
}

fn question_form<'a>(questions: &'a [String], answers: &'a [String]) -> Column<'a, Message> {
    let form = questions
        .iter()
        .zip(answers)
        .enumerate()
        .fold(column![].spacing(6), |form, (index, (question, answer))| {
            form.push(text(format!("{}. {question}", index + 1)).size(14)).push(
                text_input("Your answer", answer)
                    .on_input(move |answer| Message::AnswerChanged(index, answer))
                    .padding(8),
            )
        });
    form.push(button("Send answers").on_press(Message::AnswersSubmitted).padding(8))
}

fn review_form<'a>(artifact: &'a str, feedback: &'a str) -> Column<'a, Message> {
    column![
        text(format!("Review the {artifact} above.")).size(14),
        row![
            button("Approve").on_press(Message::ApprovePressed).padding(8),
            text_input("What should change?", feedback)
                .on_input(Message::FeedbackChanged)
                .on_submit(Message::RevisePressed)
                .padding(8),
            button("Request changes")
                .style(button::secondary)
                .on_press(Message::RevisePressed)
                .padding(8),
        ]
        .spacing(8),
    ]
    .spacing(6)
}
