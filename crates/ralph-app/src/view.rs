use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use iced::widget::{
    Column, Container, Row, Scrollable, button, checkbox, column, container, image, markdown, row, scrollable, space, text, text_input,
};
use iced::{Background, Border, Center, Color, Element, Fill, FillPortion, Font, Padding, Theme, theme};
use ralph_core::compare::{Sorted, Verdict};
use ralph_core::state::{Demo, FlowState, RunState, SliceState, SliceStatus, Waiting};

use crate::app::{App, Entry, Message, RunRow, Step, Tab, Tone};

pub const WINDOW: (f32, f32) = (1280.0, 820.0);

const INK: Color = Color::from_rgb8(0xE7, 0xE9, 0xEE);
const MUTED: Color = Color::from_rgb8(0x8B, 0x91, 0x9E);
const FAINT: Color = Color::from_rgb8(0x5A, 0x60, 0x6D);
const CANVAS: Color = Color::from_rgb8(0x0D, 0x0E, 0x11);
const SIDEBAR: Color = Color::from_rgb8(0x09, 0x0A, 0x0C);
const SURFACE: Color = Color::from_rgb8(0x15, 0x17, 0x1C);
const RAISED: Color = Color::from_rgb8(0x1D, 0x20, 0x27);
const LINE: Color = Color::from_rgb8(0x25, 0x29, 0x32);
const ACCENT: Color = Color::from_rgb8(0x7C, 0x8B, 0xFF);
const GOOD: Color = Color::from_rgb8(0x3F, 0xCF, 0x8E);
const WARN: Color = Color::from_rgb8(0xF2, 0xA6, 0x3B);
const BAD: Color = Color::from_rgb8(0xF0, 0x61, 0x6D);

const TITLEBAR: f32 = if cfg!(target_os = "macos") { 28.0 } else { 0.0 };
const SCREENSHOT_HEIGHT: f32 = 180.0;
const SIDEBAR_WIDTH: f32 = 264.0;
const DETAILS_WIDTH: f32 = 320.0;

pub fn theme() -> Theme {
    Theme::custom(
        "Ralph",
        theme::Palette {
            background: CANVAS,
            text: INK,
            primary: ACCENT,
            success: GOOD,
            warning: WARN,
            danger: BAD,
        },
    )
}

pub fn view(app: &App) -> Element<'_, Message> {
    let page = match app.tab() {
        Tab::Runs => runs_page(app),
        Tab::Repository => repository_page(app),
    };
    let inset = Padding::new(24.0).top(24.0_f32.max(12.0 + TITLEBAR));
    row![sidebar(app), container(page).padding(inset).width(Fill).height(Fill)].into()
}

fn sidebar(app: &App) -> Element<'_, Message> {
    let label = app.repo_label();
    let name = Path::new(&label)
        .file_name()
        .map_or(label.clone(), |name| name.to_string_lossy().into_owned());
    let tab = |title: &'static str, tab: Tab| {
        button(text(title).size(13).width(Fill).align_x(Center))
            .padding([6, 10])
            .width(Fill)
            .style(move |_, status| toggle(app.tab() == tab, status))
            .on_press(Message::TabSelected(tab))
    };
    let rows = app.run_rows();
    let runs: Element<'_, Message> = if rows.is_empty() {
        text("Runs you start appear here.").size(12).color(MUTED).into()
    } else {
        scroll(rows.into_iter().fold(column![].spacing(4), |list, run| list.push(run_card(run))))
            .spacing(6)
            .height(Fill)
            .into()
    };
    let content = column![
        column![text("Ralph").size(22), text(name).size(12).color(MUTED)].spacing(2),
        row![tab("Runs", Tab::Runs), tab("Repository", Tab::Repository)].spacing(4),
        heading("Runs"),
        runs,
    ]
    .spacing(14);
    container(content)
        .padding(Padding::new(16.0).top(16.0 + TITLEBAR))
        .width(SIDEBAR_WIDTH)
        .height(Fill)
        .style(|_| container::Style {
            background: Some(SIDEBAR.into()),
            ..container::Style::default()
        })
        .into()
}

fn run_card<'a>(run: RunRow) -> Element<'a, Message> {
    let (label, color) = status_look(run.status);
    let selected = run.selected;
    let content = column![
        text(clipped(&run.prompt, 64)).size(13),
        row![
            dot(color),
            text(label).size(11).color(color).width(Fill),
            text(age(run.updated_at_ms)).size(11).color(FAINT)
        ]
        .spacing(6)
        .align_y(Center),
    ]
    .spacing(6);
    button(content)
        .width(Fill)
        .padding(10)
        .style(move |_, status| toggle(selected, status))
        .on_press(Message::RunSelected(run.id))
        .into()
}

fn runs_page(app: &App) -> Element<'_, Message> {
    let run: Element<'_, Message> = match app.selected_state() {
        Some(state) => run_view(app, state),
        None => empty_state(),
    };
    column![composer(app), run].spacing(16).into()
}

fn composer(app: &App) -> Element<'_, Message> {
    let input = text_input("What should Ralph build?", app.prompt())
        .on_input(Message::PromptChanged)
        .on_submit(Message::StartPressed)
        .padding(10)
        .style(field);
    let start = button(text("Start run").size(14))
        .padding([10, 18])
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::StartPressed);
    let auto = checkbox(app.auto())
        .label("Run without stopping for questions or approvals")
        .size(16)
        .text_size(13)
        .style(tick)
        .on_toggle(Message::AutoToggled);
    let pause = checkbox(app.pause())
        .label("Pause after each slice")
        .size(16)
        .text_size(13)
        .style(tick)
        .on_toggle(Message::PauseToggled);
    let mut content = column![row![input, start].spacing(8), row![auto, pause].spacing(20)].spacing(10);
    if let Some(error) = app.error() {
        content = content.push(text(error.to_owned()).size(13).color(BAD));
    }
    card(content).into()
}

fn empty_state<'a>() -> Element<'a, Message> {
    let message = column![
        text("No run selected").size(18),
        text("Describe a change above. Ralph asks what it needs to know, designs it, builds it test first in small slices, checks it against your flows and opens the pull requests.")
            .size(14)
            .color(MUTED)
            .align_x(Center),
    ]
    .spacing(8)
    .align_x(Center)
    .max_width(520);
    container(message).center(Fill).into()
}

fn run_view<'a>(app: &'a App, state: &'a RunState) -> Element<'a, Message> {
    let (label, color) = status_look(state.status.label());
    let mut facts = row![pill(label, color)].spacing(10).align_y(Center);
    if let Some(branch) = &state.branch {
        facts = facts.push(text(branch.as_str()).size(12).font(Font::MONOSPACE).color(MUTED));
    }
    let mut header = row![column![text(clipped(&state.prompt, 120)).size(18), facts].spacing(6).width(Fill)]
        .spacing(12)
        .align_y(Center);
    if app.can_cancel() {
        let cancel = button(text("Cancel run").size(13))
            .padding([8, 14])
            .style(|_, status| outline(BAD, status))
            .on_press(Message::CancelPressed);
        header = header.push(cancel);
    }
    let steps = Row::with_children(app.steps().into_iter().map(|(name, step)| chip(name, step)))
        .spacing(2)
        .wrap()
        .vertical_spacing(2);

    let mut main = column![].spacing(16).width(Fill).height(Fill);
    if let Some(error) = &state.error {
        main = main.push(card(text(error.as_str()).size(13).color(BAD)));
    }
    let asking = app.waiting().is_some();
    match app.waiting() {
        Some(Waiting::Answers { questions, .. }) => main = main.push(question_form(questions, app.answers())),
        Some(Waiting::Approval { artifact, .. }) => main = main.push(review_form(app, artifact)),
        None => {}
    }
    main = main.push(activity(app.log(), asking));

    let mut body = row![main].spacing(16).height(Fill);
    if let Some(details) = details(app, state) {
        body = body.push(details);
    }
    column![header, steps, body].spacing(14).height(Fill).into()
}

fn chip<'a>(name: String, step: Step) -> Element<'a, Message> {
    let (mark, ink, fill) = match step {
        Step::Done => (GOOD, MUTED, Color::TRANSPARENT),
        Step::Current => (ACCENT, INK, tint(ACCENT)),
        Step::Failed => (BAD, INK, tint(BAD)),
        Step::Pending => (LINE, FAINT, Color::TRANSPARENT),
    };
    container(row![dot(mark), text(name).size(12).color(ink)].spacing(6).align_y(Center))
        .padding([4, 9])
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

fn question_form<'a>(questions: &'a [String], answers: &'a [String]) -> Element<'a, Message> {
    let form = questions
        .iter()
        .zip(answers)
        .enumerate()
        .fold(column![].spacing(8), |form, (index, (question, answer))| {
            form.push(text(format!("{}. {question}", index + 1)).size(14)).push(
                text_input("Your answer", answer)
                    .on_input(move |answer| Message::AnswerChanged(index, answer))
                    .on_submit(Message::AnswersSubmitted)
                    .padding(9)
                    .style(field),
            )
        });
    let send = button(text("Send answers").size(14))
        .padding([9, 16])
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::AnswersSubmitted);
    let content = column![
        attention("Ralph has questions before it designs this"),
        scroll(form).width(Fill),
        row![space::horizontal(), send],
    ]
    .spacing(12);
    card(content).style(|_| raised(Color { a: 0.55, ..WARN })).into()
}

fn review_form<'a>(app: &'a App, artifact: &'a str) -> Element<'a, Message> {
    let palette = theme::Palette {
        background: SURFACE,
        text: INK,
        primary: ACCENT,
        success: GOOD,
        warning: WARN,
        danger: BAD,
    };
    let style = markdown::Style {
        inline_code_color: INK,
        inline_code_highlight: markdown::Highlight {
            background: RAISED.into(),
            border: Border {
                color: LINE,
                width: 1.0,
                radius: 4.0.into(),
            },
        },
        ..markdown::Style::from_palette(palette)
    };
    let settings = markdown::Settings {
        h1_size: 20.into(),
        h2_size: 17.into(),
        h3_size: 15.into(),
        code_size: 12.into(),
        ..markdown::Settings::with_text_size(14, style)
    };
    let document = markdown::view_with(app.review().unwrap_or_default(), settings, &Document);
    let feedback = text_input("What should change?", app.feedback())
        .on_input(Message::FeedbackChanged)
        .on_submit(Message::RevisePressed)
        .padding(9)
        .style(field);
    let revise = button(text("Request changes").size(14))
        .padding([9, 14])
        .style(|_, status| outline(INK, status))
        .on_press(Message::RevisePressed);
    let approve = button(text("Approve").size(14))
        .padding([9, 18])
        .style(|_, status| solid(GOOD, status))
        .on_press(Message::ApprovePressed);
    let content = column![
        attention(format!("Review the {artifact}")),
        scroll(document).width(Fill).height(Fill),
        row![feedback, revise, approve].spacing(8),
    ]
    .spacing(12);
    card(content)
        .height(FillPortion(3))
        .style(|_| raised(Color { a: 0.55, ..WARN }))
        .into()
}

struct Document;

impl<'a> markdown::Viewer<'a, Message> for Document {
    fn on_link_click(url: markdown::Uri) -> Message {
        Message::Opened(url)
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        _language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let lines = code.lines().fold(column![].spacing(2), |lines, line| {
            let ink = match line.chars().next() {
                Some('+') => GOOD,
                Some('-') => BAD,
                Some('@') => MUTED,
                _ => INK,
            };
            lines.push(text(line).size(settings.code_size).font(Font::MONOSPACE).color(ink))
        });
        container(lines)
            .padding(12)
            .width(Fill)
            .style(|_| container::Style {
                background: Some(CANVAS.into()),
                border: Border {
                    color: LINE,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..container::Style::default()
            })
            .into()
    }
}

fn attention<'a>(title: impl text::IntoFragment<'a>) -> Row<'a, Message> {
    row![dot(WARN), text(title).size(15)].spacing(8).align_y(Center)
}

fn activity(log: &[Entry], compact: bool) -> Element<'_, Message> {
    let entries = log.iter().fold(column![].spacing(5), |list, entry| list.push(entry_line(entry)));
    let feed = scroll(entries).width(Fill).height(Fill).anchor_bottom();
    let height = if compact { FillPortion(2) } else { Fill };
    card(column![heading("Activity"), feed].spacing(10)).height(height).into()
}

fn entry_line(entry: &Entry) -> Element<'_, Message> {
    let marked = |color: Color, ink: Color| -> Element<'_, Message> {
        row![container(dot(color)).padding([5, 0]), text(entry.text.as_str()).size(13).color(ink)]
            .spacing(8)
            .into()
    };
    match entry.tone {
        Tone::Phase => container(text(entry.text.to_uppercase()).size(11).color(ACCENT))
            .padding(Padding::ZERO.top(8))
            .into(),
        Tone::Plain => text(entry.text.as_str()).size(12).font(Font::MONOSPACE).color(INK).into(),
        Tone::Quiet => text(entry.text.as_str()).size(12).color(FAINT).into(),
        Tone::Good => marked(GOOD, INK),
        Tone::Bad => marked(BAD, BAD),
        Tone::Wait => marked(WARN, WARN),
    }
}

fn details<'a>(app: &'a App, state: &'a RunState) -> Option<Element<'a, Message>> {
    let shots = app.gallery();
    let sections: [(&str, usize, Column<'_, Message>); 6] = [
        (
            "Pull requests",
            state.pull_requests.len(),
            state.pull_requests.iter().map(|url| link(url.as_str(), url)).collect(),
        ),
        ("Slices", state.slices.len(), state.slices.iter().map(slice_row).collect()),
        (
            "Differences",
            state.differences.len(),
            state.differences.iter().map(difference_row).collect(),
        ),
        ("Flows", state.flows.len(), state.flows.iter().map(flow_row).collect()),
        ("Demo", state.demos.len(), state.demos.iter().map(demo_row).collect()),
        ("Screenshots", shots.len(), shots.iter().map(|path| screenshot(path)).collect()),
    ];
    if sections.iter().all(|(_, count, _)| *count == 0) {
        return None;
    }
    let cards = sections
        .into_iter()
        .filter(|(_, count, _)| *count > 0)
        .fold(column![].spacing(12), |cards, (title, _, body)| {
            cards.push(card(column![heading(title), body.spacing(10)].spacing(10)))
        });
    Some(scroll(cards).width(DETAILS_WIDTH).height(Fill).into())
}

fn screenshot<'a>(path: &Path) -> Element<'a, Message> {
    button(image(path.to_path_buf()).width(Fill).height(SCREENSHOT_HEIGHT))
        .padding(0)
        .style(button::text)
        .on_press(Message::Opened(path.to_string_lossy().into_owned()))
        .into()
}

fn slice_row(state: &SliceState) -> Element<'_, Message> {
    let color = match state.status {
        SliceStatus::Pending => LINE,
        SliceStatus::Building => ACCENT,
        SliceStatus::Built => GOOD,
        SliceStatus::Stopped => BAD,
    };
    let mut lines = column![
        row![
            text(state.slice.name.as_str()).size(13).width(Fill),
            text(state.status.label()).size(11).color(MUTED)
        ]
        .spacing(8),
        text(state.slice.outcome.as_str()).size(12).color(MUTED),
    ]
    .spacing(3);
    if let Some(url) = &state.pull_request {
        lines = lines.push(link(url, url));
    }
    row![container(dot(color)).padding([5, 0]), lines].spacing(8).into()
}

fn flow_row(flow: &FlowState) -> Element<'_, Message> {
    let (color, detail) = match &flow.failure {
        Some(failure) => (
            if flow.target == "base" { MUTED } else { BAD },
            format!("failed at step {}, {}: {}", failure.step, failure.description, failure.message),
        ),
        None => {
            let count = flow.snapshots.len();
            (
                GOOD,
                format!("passed, {count} {}", if count == 1 { "snapshot" } else { "snapshots" }),
            )
        }
    };
    let lines = column![
        row![
            text(flow.flow.as_str()).size(13).width(Fill),
            text(format!("on the {}", flow.target)).size(11).color(MUTED)
        ]
        .spacing(8),
        text(detail).size(12).color(MUTED),
    ]
    .spacing(3);
    row![container(dot(color)).padding([5, 0]), lines].spacing(8).into()
}

fn difference_row(sorted: &Sorted) -> Element<'_, Message> {
    let verdict = match sorted.verdict {
        Some(Verdict::Intended) => Some(pill("intended", GOOD)),
        Some(Verdict::Regression) => Some(pill("regression", BAD)),
        None if sorted.accepted => None,
        None => Some(pill("unsorted", MUTED)),
    };
    let accepted = sorted.accepted.then(|| pill("accepted", ACCENT));
    let tags = Row::with_children(verdict.into_iter().chain(accepted).map(Into::into)).spacing(6);
    let name = format!("{}/{}", sorted.difference.flow, sorted.difference.snapshot);
    let mut lines = column![text(name).size(13), tags].spacing(5);
    if !sorted.reason.is_empty() {
        lines = lines.push(text(sorted.reason.as_str()).size(12).color(MUTED));
    }
    lines.into()
}

fn demo_row(demo: &Demo) -> Element<'_, Message> {
    let files = demo.files().fold(column![].spacing(2), |files, path| {
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
        files.push(link(name.into_owned(), &path.to_string_lossy()))
    });
    let mut lines = column![text(demo.flow.as_str()).size(13), files].spacing(4);
    if let Some(url) = &demo.url {
        lines = lines.push(link(url, url));
    }
    lines.into()
}

fn repository_page(app: &App) -> Element<'_, Message> {
    let pairs = |lines: &'_ [String]| {
        lines.iter().fold(column![].spacing(8), |list, line| {
            let (name, detail) = line.split_once(": ").unwrap_or((line.as_str(), ""));
            list.push(
                row![
                    text(name.to_owned()).size(13).width(96),
                    text(detail.to_owned()).size(13).color(MUTED).width(Fill)
                ]
                .spacing(10),
            )
        })
    };
    let section = |title: &'static str, hint: &'static str, lines: &'_ [String]| {
        let body: Element<'_, Message> = if lines.is_empty() {
            text(hint).size(13).color(MUTED).into()
        } else {
            pairs(lines).into()
        };
        card(column![heading(title), body].spacing(12))
    };
    let flows = app.flow_lines().iter().fold(column![].spacing(6), |list, line| {
        list.push(row![container(dot(ACCENT)).padding([5, 0]), text(line.as_str()).size(13)].spacing(8))
    });
    let flows: Element<'_, Message> = if app.flow_lines().is_empty() {
        text("No flows yet. Add one in .ralph/flows/<name>.toml and Ralph replays it to verify every change.")
            .size(13)
            .color(MUTED)
            .into()
    } else {
        flows.into()
    };
    let settings = column![
        section("Pipeline", "", app.pipeline_lines()),
        section(
            "Environment",
            "No environment. Set [env] up in .ralph/config.toml so Ralph can start the app for flows and demos.",
            app.environment_lines()
        ),
        card(column![heading("Flows"), flows].spacing(12)),
        section("Repo profile", "", app.profile_lines()),
    ]
    .spacing(12);

    let viewed = app.viewed_fragment();
    let names = Row::with_children(app.fragment_rows().iter().map(|(name, source)| {
        let selected = viewed.is_some_and(|(viewed, _)| viewed == name);
        let label = if *source == "built-in" {
            name.clone()
        } else {
            format!("{name} · {source}")
        };
        button(text(label).size(12))
            .padding([4, 10])
            .style(move |_, status| toggle(selected, status))
            .on_press(Message::FragmentSelected(name.clone()))
            .into()
    }))
    .spacing(4)
    .wrap()
    .vertical_spacing(4);
    let body: Element<'_, Message> = match viewed {
        Some((name, body)) => column![
            text(name.to_owned()).size(15),
            scroll(text(body.to_owned()).size(12).font(Font::MONOSPACE))
                .width(Fill)
                .height(Fill),
        ]
        .spacing(8)
        .into(),
        None => {
            text("Pick a fragment to read it. To change one, save your own as .ralph/fragments/<name>.md; a new name adds a new fragment.")
                .size(13)
                .color(MUTED)
                .into()
        }
    };
    let fragments = card(column![heading("Prompt fragments"), names, body].spacing(12)).height(Fill);

    row![
        scroll(settings).width(FillPortion(1)).height(Fill),
        container(fragments).width(FillPortion(1)).height(Fill)
    ]
    .spacing(16)
    .into()
}

fn age(at_ms: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_millis() as u64);
    match now.saturating_sub(at_ms) / 60_000 {
        0 => "now".to_owned(),
        minutes @ 1..60 => format!("{minutes}m"),
        minutes @ 60..1440 => format!("{}h", minutes / 60),
        minutes => format!("{}d", minutes / 1440),
    }
}

fn status_look(status: &str) -> (&'static str, Color) {
    match status {
        "running" => ("Running", ACCENT),
        "waiting" => ("Needs you", WARN),
        "cancelling" => ("Cancelling", WARN),
        "completed" => ("Completed", GOOD),
        "failed" => ("Failed", BAD),
        "cancelled" => ("Cancelled", MUTED),
        _ => ("Pending", MUTED),
    }
}

fn clipped(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= limit && line.len() == text.trim_end().len() {
        return line.to_owned();
    }
    let kept: String = line.chars().take(limit.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

fn heading<'a>(title: &'a str) -> Element<'a, Message> {
    text(title.to_uppercase()).size(10).color(FAINT).into()
}

fn link<'a>(label: impl text::IntoFragment<'a>, target: &str) -> Element<'a, Message> {
    button(text(label).size(12).color(ACCENT))
        .padding(0)
        .style(button::text)
        .on_press(Message::Opened(target.to_owned()))
        .into()
}

fn scroll<'a>(content: impl Into<Element<'a, Message>>) -> Scrollable<'a, Message> {
    let bar = scrollable::Scrollbar::new().width(6).scroller_width(6).spacing(8);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(|theme, status| {
            let mut style = scrollable::default(theme, status);
            let held = matches!(status, scrollable::Status::Dragged { .. } | scrollable::Status::Hovered { .. });
            style.vertical_rail.background = None;
            style.vertical_rail.scroller.background = if held { FAINT } else { LINE }.into();
            style.vertical_rail.scroller.border = Border {
                radius: 3.0.into(),
                ..Border::default()
            };
            style
        })
}

fn dot<'a>(color: Color) -> Container<'a, Message> {
    container(space::horizontal().width(8))
        .width(8)
        .height(8)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
}

fn pill<'a>(label: &'a str, color: Color) -> Container<'a, Message> {
    container(text(label).size(11).color(color))
        .padding([3, 9])
        .style(move |_| container::Style {
            background: Some(tint(color).into()),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Container<'a, Message> {
    container(content).padding(16).width(Fill).style(|_| raised(LINE))
}

fn raised(edge: Color) -> container::Style {
    container::Style {
        background: Some(SURFACE.into()),
        border: Border {
            color: edge,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..container::Style::default()
    }
}

fn tint(color: Color) -> Color {
    Color { a: 0.16, ..color }
}

fn solid(color: Color, status: button::Status) -> button::Style {
    let shade = match status {
        button::Status::Hovered | button::Status::Pressed => 0.88,
        _ => 1.0,
    };
    button::Style {
        background: Some(Background::Color(Color { a: shade, ..color })),
        text_color: CANVAS,
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

fn outline(color: Color, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if hovered { tint(color) } else { Color::TRANSPARENT }.into()),
        text_color: color,
        border: Border {
            color: if color == INK { LINE } else { Color { a: 0.45, ..color } },
            width: 1.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    }
}

fn toggle(selected: bool, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let fill = match (selected, hovered) {
        (true, _) => RAISED,
        (false, true) => SURFACE,
        (false, false) => Color::TRANSPARENT,
    };
    button::Style {
        background: Some(fill.into()),
        text_color: if selected { INK } else { MUTED },
        border: Border {
            color: if selected { LINE } else { Color::TRANSPARENT },
            width: 1.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    }
}

fn tick(_: &Theme, status: checkbox::Status) -> checkbox::Style {
    let checked = matches!(
        status,
        checkbox::Status::Active { is_checked: true } | checkbox::Status::Hovered { is_checked: true }
    );
    checkbox::Style {
        background: if checked { ACCENT } else { CANVAS }.into(),
        icon_color: CANVAS,
        border: Border {
            color: if checked { ACCENT } else { LINE },
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(MUTED),
    }
}

fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let base = text_input::default(theme, status);
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: CANVAS.into(),
        value: INK,
        selection: tint(ACCENT),
        border: Border {
            color: if focused { ACCENT } else { LINE },
            width: 1.0,
            radius: 8.0.into(),
        },
        placeholder: MUTED,
        ..base
    }
}
