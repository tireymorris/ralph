use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use iced::keyboard::{Key, key};
use iced::widget::{
    Column, Container, Row, Scrollable, button, checkbox, column, container, image, markdown, row, scrollable, space, text, text_editor,
    text_input,
};
use iced::{Background, Border, Center, Color, ContentFit, Element, Fill, FillPortion, Font, Length, Padding, Theme, theme};
use ralph_core::fragments::FragmentSource;
use ralph_core::pipeline::RawPhase;
use ralph_core::present;
use ralph_core::state::{RunState, Waiting};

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
const THUMB: (f32, f32) = (112.0, 70.0);
const LONG_NOTE: usize = 24;
const TOOL_CHARS: usize = 120;
const TOOL: &str = "tool: ";
const LATEST_CHARS: usize = 110;
const DEMO_STOP: &str = "The demo";
const PULL_REQUEST: &str = "pull-request";
const PROTOTYPE: &str = "prototype";
const COMPACT_ACTIVITY: f32 = 190.0;
const SIDEBAR_WIDTH: f32 = 264.0;
const DETAILS_WIDTH: f32 = 320.0;
const PAGE_WIDTH: f32 = 720.0;
const STEPS_WIDTH: f32 = 300.0;
const TOUR_WIDTH: f32 = 250.0;
const COMPOSER_HEIGHT: f32 = 96.0;
const FEEDBACK_HEIGHT: f32 = 64.0;
const SUBMIT_HINT: &str = "⌘↩ to send";
const SHARED: &str = "Shared: ";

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
    let inset = Padding::new(24.0).top(24.0_f32.max(12.0 + TITLEBAR));
    if !app.is_repository() {
        return container(welcome(app)).padding(inset).center(Fill).into();
    }
    let page = match (app.tab(), app.selected_state()) {
        (Tab::Runs, Some(state)) => run_view(app, state),
        (Tab::Runs | Tab::New, _) => new_page(app),
        (Tab::Repository, _) => settings_page(app),
        (Tab::Steps, _) => steps_page(app),
    };
    row![sidebar(app), container(page).padding(inset).width(Fill).height(Fill)].into()
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn welcome(app: &App) -> Element<'_, Message> {
    let open = button(text("Open a repository").size(14))
        .padding([10, 18])
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::OpenPressed);
    let mut content = column![
        text("Ralph").size(28),
        text("Describe a change and Ralph designs it, builds it test first, checks it in your running app and opens the pull requests. Pick the git repository to work in.")
            .size(14)
            .color(MUTED)
            .align_x(Center),
        open,
    ]
    .spacing(14)
    .align_x(Center)
    .max_width(480);
    let recents = app.recents();
    if !recents.is_empty() {
        let list = recents.into_iter().fold(column![].spacing(4).width(Fill), |list, path| {
            let line = row![
                text(folder_name(path)).size(13).width(Fill),
                text(path.display().to_string()).size(11).color(FAINT)
            ]
            .spacing(10)
            .align_y(Center);
            list.push(
                button(line)
                    .width(Fill)
                    .padding(10)
                    .style(|_, status| toggle(false, status))
                    .on_press(Message::RepositoryPicked(Some(path.to_owned()))),
            )
        });
        content = content.push(card(column![heading("Recent"), list].spacing(8)));
    }
    content.into()
}

fn sidebar(app: &App) -> Element<'_, Message> {
    let place = |title: &'static str, tab: Tab| {
        button(text(title).size(13))
            .padding([7, 10])
            .width(Fill)
            .style(move |_, status| toggle(matches!(app.tab(), Tab::Repository | Tab::Steps), status))
            .on_press(Message::TabSelected(tab))
    };
    let repository = button(
        row![
            text(folder_name(Path::new(&app.repo_label()))).size(12).color(MUTED),
            text("switch").size(11).color(FAINT)
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding(0)
    .style(button::text)
    .on_press(Message::OpenPressed);
    let new = button(text("New change").size(13).width(Fill).align_x(Center))
        .padding([8, 10])
        .width(Fill)
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::NewPressed);
    let viewing = app.tab() == Tab::Runs;
    let rows = app.run_rows();
    let runs: Element<'_, Message> = if rows.is_empty() {
        container(text("Changes you start appear here.").size(12).color(FAINT))
            .height(Fill)
            .into()
    } else {
        let cards = rows.into_iter().map(|run| run_card(run, viewing));
        scroll(Column::with_children(cards).spacing(4)).spacing(6).height(Fill).into()
    };
    let content = column![
        column![text("Ralph").size(22), repository].spacing(2),
        new,
        heading("Changes"),
        runs,
        place("Settings", Tab::Repository),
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

fn run_card<'a>(run: RunRow, viewing: bool) -> Element<'a, Message> {
    let (label, color) = status_look(run.status);
    let selected = run.selected && viewing;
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

fn new_page(app: &App) -> Element<'_, Message> {
    let input = text_editor(app.composer())
        .placeholder("Add a CSV export to the orders page")
        .on_action(Message::PromptEdited)
        .key_binding(|press| submits(press, Message::StartPressed))
        .padding(12)
        .size(15)
        .min_height(COMPOSER_HEIGHT)
        .style(editing);
    let start = button(text("Start").size(14))
        .padding([11, 22])
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::StartPressed);
    let option = |label: &'static str, on: bool, toggled: fn(bool) -> Message| {
        checkbox(on).label(label).size(16).text_size(13).style(tick).on_toggle(toggled)
    };
    let mut composer = column![
        text("What should Ralph build?").size(22),
        text("Say it the way you would to a teammate. Ralph asks about anything it cannot work out, shows you the design before building, and opens draft pull requests at the end.")
            .size(13)
            .color(MUTED),
        input,
        row![
            option("Don't stop for questions or approvals", app.auto(), Message::AutoToggled),
            option("Check in with me after each slice", app.pause(), Message::PauseToggled),
            space::horizontal(),
            text(SUBMIT_HINT).size(12).color(FAINT),
            start
        ]
        .spacing(20)
        .align_y(Center),
    ]
    .spacing(12);
    if let Some(error) = app.error() {
        composer = composer.push(text(error.to_owned()).size(13).color(BAD));
    }
    let mut page = column![card(composer)].spacing(12).max_width(PAGE_WIDTH);
    if app.environment_lines().is_empty() {
        page = page.push(setup_card(app, false));
    }
    container(page).center_x(Fill).padding(Padding::ZERO.top(48)).into()
}

fn setup_card(app: &App, done: bool) -> Element<'_, Message> {
    let hint = text_input(
        "Optional: anything Ralph should know, like \"start it the way bin/dev does\"",
        app.setup_hint(),
    )
    .on_input(Message::SetupHintChanged)
    .on_submit(Message::SetupPressed)
    .padding(9)
    .style(field);
    let action = if done { "Redo setup" } else { "Set up" };
    let go = button(text(action).size(14)).padding([9, 16]).on_press(Message::SetupPressed);
    let go = if done {
        go.style(|_, status| outline(INK, status))
    } else {
        go.style(|_, status| solid(ACCENT, status))
    };
    let mut content = column![heading("Starting your app")].spacing(12);
    if done {
        content = content.push(pairs(app.environment_lines(), true));
    } else {
        content = content.push(
            text("Ralph doesn't know how to start your app yet, so it can't check its work in it or record a demo. Set up reads the repository, works out how to start it, tries that, and asks you before saving.")
                .size(13)
                .color(MUTED),
        );
    }
    content = content.push(row![hint, go].spacing(8));
    if let Some(error) = app.error().filter(|_| done) {
        content = content.push(text(error.to_owned()).size(13).color(BAD));
    }
    card(content).into()
}

fn pairs(lines: &[String], code: bool) -> Column<'_, Message> {
    lines.iter().fold(column![].spacing(8), |list, line| {
        let (name, detail) = line.split_once(": ").unwrap_or((line.as_str(), ""));
        let detail = if code {
            text(detail).size(12).font(Font::MONOSPACE)
        } else {
            text(detail).size(13)
        };
        list.push(row![text(name).size(13).width(104), detail.color(MUTED).width(Fill)].spacing(10))
    })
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
        let cancel = button(text("Stop").size(13))
            .padding([8, 14])
            .style(|_, status| outline(BAD, status))
            .on_press(Message::CancelPressed);
        header = header.push(cancel);
    }
    let stages = Row::with_children(app.stages().into_iter().map(|(name, step)| chip(name.to_owned(), step))).spacing(2);

    let mut main = column![].spacing(16).width(Fill).height(Fill);
    if let Some(error) = &state.error {
        main = main.push(card(text(error.as_str()).size(13).color(BAD)));
    }
    if let Some(error) = app.error() {
        main = main.push(text(error.to_owned()).size(13).color(BAD));
    }
    let asking = app.waiting().is_some();
    match app.waiting() {
        Some(Waiting::Answers { questions, .. }) => main = main.push(question_form(questions, app.answers())),
        Some(Waiting::Approval { artifact, .. }) => main = main.push(review_form(app, artifact)),
        None => main = main.push(note_form(app)),
    }
    let reviewing = matches!(app.waiting(), Some(Waiting::Approval { .. }));
    let showing = match viewer(app).filter(|_| !reviewing) {
        Some(viewer) => {
            main = main.push(card(column![heading("Demo"), viewer].spacing(10)).height(Fill));
            true
        }
        None => false,
    };
    let quiet = asking || showing;
    if quiet {
        let latest = app.log().last().map(|entry| clipped(&entry.text, LATEST_CHARS)).unwrap_or_default();
        let label = if app.details_open() { "Hide details" } else { "Show details" };
        let toggle = button(text(label).size(12).color(MUTED))
            .padding([4, 8])
            .style(button::text)
            .on_press(Message::DetailsToggled);
        main = main.push(
            row![text(latest).size(12).color(FAINT).width(Fill), toggle]
                .spacing(10)
                .align_y(Center),
        );
    }
    let open = !quiet || app.details_open();
    if open {
        main = main.push(activity(app.log(), quiet, reviewing));
    }
    let mut body = row![main].spacing(16).height(Fill);
    if let Some(details) = details(app).filter(|_| app.details_open() || !quiet) {
        body = body.push(details);
    }
    column![header, stages, body].spacing(14).height(Fill).into()
}

fn note_form(app: &App) -> Element<'_, Message> {
    let (hint, action) = if app.can_cancel() {
        ("Tell Ralph something to keep in mind from here on", "Send note")
    } else {
        ("Ask for more, or say how to pick this back up", "Follow up")
    };
    let note = text_input(hint, app.note())
        .on_input(Message::NoteChanged)
        .on_submit(Message::NotePressed)
        .padding(9)
        .style(field);
    let send = button(text(action).size(14))
        .padding([9, 14])
        .style(|_, status| outline(INK, status))
        .on_press(Message::NotePressed);
    row![note, send].spacing(8).into()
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

fn prose() -> markdown::Settings {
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
    markdown::Settings {
        h1_size: 20.into(),
        h2_size: 17.into(),
        h3_size: 15.into(),
        code_size: 12.into(),
        ..markdown::Settings::with_text_size(14, style)
    }
}

fn tour(app: &App) -> Option<Element<'_, Message>> {
    let stops = app.tour();
    let current = app.tour_stop();
    let (heading, items) = stops.get(current)?;
    let list = stops.iter().enumerate().map(|(index, (heading, _))| {
        let selected = index == current;
        button(text(heading.as_str()).size(13).color(if selected { INK } else { MUTED }))
            .width(Fill)
            .padding([8, 10])
            .style(move |_, status| toggle(selected, status))
            .on_press(Message::StopSelected(index))
            .into()
    });
    let list = scroll(Column::with_children(list).spacing(2)).width(TOUR_WIDTH).height(Fill);
    let step = |label: &'static str, forward: bool, enabled: bool| {
        button(text(label).size(12))
            .padding([5, 10])
            .style(|_, status| outline(INK, status))
            .on_press_maybe(enabled.then_some(Message::StopStepped(forward)))
    };
    let bar = row![
        text(heading.as_str()).size(17).width(Fill),
        text(format!("{} of {}", current + 1, stops.len())).size(12).color(MUTED),
        step("Back", false, current > 0),
        step("Next", true, current + 1 < stops.len()),
    ]
    .spacing(8)
    .align_y(Center);
    let stop: Element<'_, Message> = match viewer(app).filter(|_| heading == DEMO_STOP) {
        Some(viewer) => viewer,
        None => scroll(markdown::view_with(items, prose(), &Document))
            .width(Fill)
            .height(Fill)
            .into(),
    };
    Some(
        row![list, column![bar, stop].spacing(12).width(Fill)]
            .spacing(16)
            .height(Fill)
            .into(),
    )
}

fn review_form<'a>(app: &'a App, artifact: &'a str) -> Element<'a, Message> {
    let document = markdown::view_with(app.review().unwrap_or_default(), prose(), &Document);
    let publishing = artifact == PULL_REQUEST;
    let feedback = text_editor(app.critique())
        .placeholder("What should change?")
        .on_action(Message::FeedbackEdited)
        .key_binding(|press| submits(press, Message::RevisePressed))
        .padding(9)
        .size(14)
        .height(FEEDBACK_HEIGHT)
        .style(editing);
    let revise = button(text("Request changes").size(14))
        .padding([9, 14])
        .style(|_, status| outline(INK, status))
        .on_press(Message::RevisePressed);
    let approve = button(text(if publishing { "Publish" } else { "Approve" }).size(14))
        .padding([9, 18])
        .style(|_, status| solid(GOOD, status))
        .on_press(Message::ApprovePressed);
    let mut actions = row![feedback, revise].spacing(8).align_y(iced::Bottom);
    if publishing {
        let later = button(text("Not now").size(14))
            .padding([9, 14])
            .style(|_, status| outline(INK, status))
            .on_press(Message::DeclinePressed);
        actions = actions.push(later);
    }
    let actions = actions.push(approve);
    let document = scroll(document).width(Fill).height(Fill);
    let touring = tour(app);
    let title = match artifact {
        _ if touring.is_some() => "Review the change".to_owned(),
        PROTOTYPE => "Does this look right?".to_owned(),
        PULL_REQUEST => "Publish these pull requests?".to_owned(),
        _ => format!("Review the {artifact}"),
    };
    let body: Element<'_, Message> = match (touring, viewer(app)) {
        (Some(tour), _) => tour,
        (None, Some(viewer)) => row![container(viewer).width(FillPortion(1)), container(document).width(FillPortion(1))]
            .spacing(16)
            .height(Fill)
            .into(),
        (None, None) => document.into(),
    };
    let content = column![attention(title), body, actions].spacing(12);
    card(content).height(Fill).style(|_| raised(Color { a: 0.55, ..WARN })).into()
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
        let lines = code_lines(code, settings.code_size.0);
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

fn activity(log: &[Entry], compact: bool, brief: bool) -> Element<'_, Message> {
    let said = |entry: &&Entry| !brief || entry.tone != Tone::Plain || entry.text.starts_with(TOOL);
    let entries = log
        .iter()
        .filter(said)
        .fold(column![].spacing(5), |list, entry| list.push(entry_line(entry)));
    let feed = scroll(entries).width(Fill).height(Fill).anchor_bottom();
    let height = if compact { Length::Fixed(COMPACT_ACTIVITY) } else { Fill };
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
        Tone::Plain if entry.text.starts_with(TOOL) => text(clipped(&entry.text[TOOL.len()..], TOOL_CHARS))
            .size(11)
            .font(Font::MONOSPACE)
            .color(FAINT)
            .into(),
        Tone::Plain => text(entry.text.replace("**", "").replace('`', "")).size(13).color(INK).into(),
        Tone::Quiet => text(entry.text.as_str()).size(12).color(FAINT).into(),
        Tone::Good => marked(GOOD, INK),
        Tone::Bad => marked(BAD, BAD),
        Tone::Wait => marked(WARN, WARN),
        Tone::Busy => marked(ACCENT, INK),
    }
}

fn details(app: &App) -> Option<Element<'_, Message>> {
    let sections = app.sections();
    if sections.is_empty() {
        return None;
    }
    let cards = sections.into_iter().fold(column![].spacing(12), |cards, section| {
        let rows: Column<'_, Message> = section.rows.into_iter().map(detail_row).collect();
        cards.push(card(column![heading(section.title), rows.spacing(12)].spacing(10)))
    });
    Some(scroll(cards).width(DETAILS_WIDTH).height(Fill).into())
}

fn viewer(app: &App) -> Option<Element<'_, Message>> {
    let shots = app.shots();
    let transcript = app.transcript().map(|said| {
        let lines = scroll(text(said).size(11).font(Font::MONOSPACE).color(MUTED)).width(Fill);
        container(lines).padding(10).width(Fill).style(|_| well(LINE))
    });
    let Some(current) = shots.get(app.shot()).cloned() else {
        return transcript.map(|transcript| transcript.height(Fill).into());
    };
    let control = |label: &'static str, message: Message| {
        button(text(label).size(12))
            .padding([5, 10])
            .style(|_, status| outline(INK, status))
            .on_press(message)
    };
    let showing = app.frame().cloned().unwrap_or_else(|| current.path.clone());
    let mut bar = row![text(current.caption).size(12).color(MUTED).width(Fill)]
        .spacing(6)
        .align_y(Center);
    if shots.len() > 1 {
        bar = bar
            .push(control("Back", Message::ShotStepped(false)))
            .push(control(if app.playing() { "Pause" } else { "Play" }, Message::PlayToggled))
            .push(control("Next", Message::ShotStepped(true)));
    }
    let picture = button(
        container(image(showing).content_fit(ContentFit::Contain).width(Fill).height(Fill))
            .padding(8)
            .center(Fill)
            .style(|_| well(LINE)),
    )
    .padding(0)
    .width(Fill)
    .height(Fill)
    .style(button::text)
    .on_press(Message::Opened(current.path.to_string_lossy().into_owned()));
    let stage: Element<'_, Message> = match transcript {
        Some(transcript) => row![
            container(picture).width(FillPortion(3)),
            transcript.width(FillPortion(2)).height(Fill)
        ]
        .spacing(10)
        .height(Fill)
        .into(),
        None => picture.into(),
    };
    let mut content = column![bar, stage].spacing(10).height(Fill);
    if shots.len() > 1 {
        let selected = app.shot();
        let thumbs = shots.into_iter().enumerate().map(|(index, shot)| {
            let edge = if index == selected { ACCENT } else { LINE };
            button(
                container(image(shot.path).content_fit(ContentFit::Contain).width(THUMB.0).height(THUMB.1))
                    .padding(2)
                    .style(move |_| well(edge)),
            )
            .padding(0)
            .style(button::text)
            .on_press(Message::ShotSelected(index))
            .into()
        });
        let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).spacing(4);
        content = content.push(scrollable(Row::with_children(thumbs).spacing(6)).direction(scrollable::Direction::Horizontal(bar)));
    }
    Some(content.into())
}

fn submits(press: text_editor::KeyPress, message: Message) -> Option<text_editor::Binding<Message>> {
    let enter = matches!(press.key, Key::Named(key::Named::Enter));
    if enter && press.modifiers.command() {
        Some(text_editor::Binding::Custom(message))
    } else {
        text_editor::Binding::from_key_press(press)
    }
}

fn editing(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: CANVAS.into(),
        border: Border {
            color: if matches!(status, text_editor::Status::Focused { .. }) {
                ACCENT
            } else {
                LINE
            },
            width: 1.0,
            radius: 8.0.into(),
        },
        placeholder: MUTED,
        value: INK,
        selection: tint(ACCENT),
    }
}

fn well(edge: Color) -> container::Style {
    container::Style {
        background: Some(CANVAS.into()),
        border: Border {
            color: edge,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

fn detail_row<'a>(row: present::Row) -> Element<'a, Message> {
    let mut lines = column![].spacing(4).width(Fill);
    lines = if row.note.chars().count() > LONG_NOTE {
        lines.push(text(row.title).size(13)).push(text(row.note).size(11).color(FAINT))
    } else {
        lines.push(row![text(row.title).size(13).width(Fill), text(row.note).size(11).color(MUTED)].spacing(8))
    };
    if !row.tags.is_empty() {
        let tags = row.tags.iter().map(|tag| pill(tag.text, hue(tag.tone)).into());
        lines = lines.push(Row::with_children(tags).spacing(6));
    }
    if !row.detail.is_empty() {
        lines = lines.push(text(row.detail).size(12).color(MUTED));
    }
    lines = row.points.into_iter().fold(lines, |lines, point| {
        lines.push(text(format!("\u{2022} {point}")).size(12).color(FAINT))
    });
    if !row.code.is_empty() {
        lines = lines.push(code_lines(&row.code, 11.0));
    }
    lines = row
        .links
        .into_iter()
        .fold(lines, |lines, link| lines.push(self::link(link.label, &link.target)));
    match row.tone {
        Some(tone) => row![container(dot(hue(tone))).padding([5, 0]), lines].spacing(8).into(),
        None => lines.into(),
    }
}

fn code_lines<'a>(code: &str, size: f32) -> Column<'a, Message> {
    code.lines().fold(column![].spacing(2), |lines, line| {
        let ink = match line.chars().next() {
            Some('+') => GOOD,
            Some('-') => BAD,
            Some('@') => MUTED,
            _ => INK,
        };
        lines.push(text(line.to_owned()).size(size).font(Font::MONOSPACE).color(ink))
    })
}

fn hue(tone: Tone) -> Color {
    match tone {
        Tone::Good => GOOD,
        Tone::Bad => BAD,
        Tone::Wait => WARN,
        Tone::Busy | Tone::Phase => ACCENT,
        Tone::Quiet => MUTED,
        Tone::Plain => INK,
    }
}

fn settings_page<'a>(app: &'a App) -> Element<'a, Message> {
    let flows: Element<'_, Message> = if app.flow_lines().is_empty() {
        text("None yet. A flow is something a person does in your app, step by step. Once Ralph can start your app, it writes flows as it builds and replays them all to check every change.")
            .size(13)
            .color(MUTED)
            .into()
    } else {
        app.flow_lines()
            .iter()
            .fold(column![].spacing(6), |list, line| {
                list.push(row![container(dot(ACCENT)).padding([5, 0]), text(line.as_str()).size(13)].spacing(8))
            })
            .into()
    };
    let section = |title: &'static str, about: &'static str, body: Element<'a, Message>| {
        card(column![column![heading(title), text(about).size(12).color(FAINT)].spacing(4), body].spacing(12))
    };
    let page = column![
        settings_head(app),
        setup_card(app, !app.environment_lines().is_empty()),
        section("Flows", "What Ralph replays in your app before and after each change.", flows),
        section(
            "Checks",
            "The commands a change has to pass, found in this repository.",
            pairs(app.profile_lines(), true).into()
        ),
    ]
    .spacing(12)
    .max_width(PAGE_WIDTH);
    scroll(container(page).center_x(Fill)).height(Fill).into()
}

fn settings_head(app: &App) -> Element<'_, Message> {
    let part = |title: &'static str, tab: Tab| {
        button(text(title).size(13))
            .padding([6, 12])
            .style(move |_, status| toggle(app.tab() == tab, status))
            .on_press(Message::TabSelected(tab))
    };
    row![
        text("Settings").size(22),
        space::horizontal(),
        part("Repository", Tab::Repository),
        part("Steps", Tab::Steps)
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

fn kind_look(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "agent" => ("Agent", "An agent follows the instructions below."),
        "ask" => (
            "Questions",
            "Asks you about anything it can't work out, then waits for your answers.",
        ),
        "prototype" => (
            "Proposal",
            "Mocks the change quickly and records it, so you see it before any real code.",
        ),
        "plan" => (
            "Plan",
            "Plans the code, has the plan reviewed, and splits it into small pull requests.",
        ),
        "slices" => ("Slices", "Splits the work into slices, one pull request each."),
        "gate" => ("Check", "Runs the repository's commands and sends a wrong result back to an agent."),
        "review" => ("Review", "An agent reviews the change and another fixes what it finds."),
        "verify" => (
            "Result",
            "Replays every flow with the change and without it, then walks you through the change.",
        ),
        "demo" => ("Demo", "Records a demo of the flows this change added or changed."),
        "publish" => ("Pull requests", "Pushes the branches and opens draft pull requests."),
        _ => ("Step", ""),
    }
}

fn steps_page(app: &App) -> Element<'_, Message> {
    let viewed = app.viewed_fragment();
    let titled = |name: &str| {
        let known = app.fragment_rows().iter().find(|info| info.name == name);
        known.map_or_else(
            || name.to_owned(),
            |info| info.title.strip_prefix(SHARED).unwrap_or(&info.title).to_owned(),
        )
    };
    let instructions = |name: &str, inset: f32| -> Element<'_, Message> {
        let selected = app.step_index().is_none() && viewed.is_some_and(|viewed| viewed.name == name);
        let edited = app
            .fragment_rows()
            .iter()
            .any(|info| info.name == name && info.source != FragmentSource::Builtin);
        let mut line = row![text(titled(name)).size(12).width(Fill)].spacing(8).align_y(Center);
        if edited {
            line = line.push(pill("edited", ACCENT));
        }
        container(
            button(line)
                .width(Fill)
                .padding([5, 10])
                .style(move |_, status| toggle(selected, status))
                .on_press(Message::FragmentSelected(name.to_owned())),
        )
        .padding(Padding::ZERO.left(inset))
        .into()
    };
    let mut used: Vec<&str> = Vec::new();
    let mut list = column![heading("Steps, in order")].spacing(2);
    for (index, step) in app.step_rows().iter().enumerate() {
        let selected = app.step_index() == Some(index);
        let (kind, _) = kind_look(&step.kind);
        let note = if step.per_slice == Some(true) {
            format!("{kind}, each slice")
        } else {
            kind.to_owned()
        };
        let line = row![
            text(format!("{}", index + 1)).size(11).color(FAINT).width(18),
            text(step.name.as_str()).size(13).width(Fill),
            text(note).size(11).color(FAINT)
        ]
        .spacing(6)
        .align_y(Center);
        list = list.push(
            button(line)
                .width(Fill)
                .padding([7, 10])
                .style(move |_, status| toggle(selected, status))
                .on_press(Message::StepSelected(index)),
        );
        used.extend(step.prompt.as_deref());
        for helper in step.helpers() {
            used.push(helper);
            list = list.push(instructions(helper, 24.0));
        }
    }
    let adds = app.addable().into_iter().map(|kind| {
        button(text(kind_look(kind).0).size(12))
            .padding([5, 10])
            .style(|_, status| outline(INK, status))
            .on_press(Message::StepAdded(kind))
            .into()
    });
    let (shared, rest): (Vec<_>, Vec<_>) = app.fragment_rows().iter().partition(|info| info.title.starts_with(SHARED));
    let other: Vec<_> = rest.into_iter().filter(|info| !used.contains(&info.name.as_str())).collect();
    let mut list = column![
        list,
        heading("Add a step"),
        Row::with_children(adds).spacing(6).wrap().vertical_spacing(6),
        heading("Shared by several steps"),
        Column::with_children(shared.into_iter().map(|info| instructions(&info.name, 0.0))).spacing(2),
    ]
    .spacing(10);
    if !other.is_empty() {
        list = list
            .push(heading("Other instructions"))
            .push(Column::with_children(other.into_iter().map(|info| instructions(&info.name, 0.0))).spacing(2));
    }
    if app.customised() {
        list = list.push(
            button(text("Use the standard steps").size(12))
                .padding([6, 10])
                .style(|_, status| outline(INK, status))
                .on_press(Message::StepsResetPressed),
        );
    }

    let mut body = column![].spacing(12);
    if let Some(step) = app.step() {
        body = body.push(step_form(step));
    }
    if let Some(viewed) = viewed {
        let source = match viewed.source {
            FragmentSource::Builtin => "Built in. Save a change and it applies to this repository only.",
            FragmentSource::User => "Yours, from ~/.config/ralph/fragments. Saving here applies to this repository only.",
            FragmentSource::Repo => "Changed for this repository (.ralph/fragments). Commit the file to share it.",
        };
        let title = if app.step().is_some() {
            "Instructions".to_owned()
        } else {
            viewed.title.clone()
        };
        let size = if app.step().is_some() { 14 } else { 18 };
        let editor = text_editor(app.editor())
            .on_action(Message::FragmentEdited)
            .font(Font::MONOSPACE)
            .size(12)
            .padding(12)
            .height(Fill)
            .style(editing);
        body = body
            .push(column![text(title).size(size), text(source).size(12).color(FAINT)].spacing(4))
            .push(editor);
    } else if app.step().is_some() {
        body = body.push(space::vertical());
    }
    if app.step().is_none() && viewed.is_none() {
        let intro = column![
            text("What every change goes through").size(18),
            text("Each step is an agent with written instructions, or a check Ralph runs itself. Pick one to rename it, change what it is told or how it behaves; add, remove and reorder them to fit how your team works. Words in {{ braces }} are filled in by Ralph for each change.")
                .size(13)
                .color(MUTED)
                .align_x(Center),
        ]
        .spacing(8)
        .align_x(Center)
        .max_width(480);
        body = body.push(container(intro).center(Fill));
    }
    let mut save = button(text("Save").size(14))
        .padding([9, 18])
        .style(|_, status| solid(ACCENT, status));
    if app.edited() || app.steps_changed() {
        save = save.on_press(Message::FragmentSavePressed);
    }
    let mut actions = row![].spacing(8).align_y(Center);
    let unsaved = app.steps_changed().then_some(("Not saved yet.", WARN));
    let status = app
        .error()
        .map(|error| (error, BAD))
        .or(app.notice().map(|notice| (notice, GOOD)))
        .or(unsaved);
    actions = match status {
        Some((message, color)) => actions.push(text(message.to_owned()).size(12).color(color).width(Fill)),
        None => actions.push(space::horizontal()),
    };
    if app.can_reset() {
        actions = actions.push(
            button(text("Use the built-in instructions").size(14))
                .padding([9, 14])
                .style(|_, status| outline(INK, status))
                .on_press(Message::FragmentResetPressed),
        );
    }
    body = body.push(actions.push(save));
    let steps = row![scroll(list).width(STEPS_WIDTH).height(Fill), card(body).height(Fill)].spacing(16);
    column![settings_head(app), steps].spacing(12).into()
}

fn step_form(step: &RawPhase) -> Element<'_, Message> {
    let (kind, about) = kind_look(&step.kind);
    let act = |label: &'static str, color: Color, message: Message| {
        button(text(label).size(12))
            .padding([6, 10])
            .style(move |_, status| outline(color, status))
            .on_press(message)
    };
    let name = text_input("step-name", &step.name)
        .on_input(Message::StepRenamed)
        .padding(8)
        .size(15)
        .width(240)
        .style(field);
    let top = row![
        name,
        pill(kind, ACCENT),
        space::horizontal(),
        act("Move up", INK, Message::StepMoved(true)),
        act("Move down", INK, Message::StepMoved(false)),
        act("Remove", BAD, Message::StepRemoved),
    ]
    .spacing(8)
    .align_y(Center);
    let option = |label: &'static str, on: bool, toggled: fn(bool) -> Message| {
        checkbox(on).label(label).size(16).text_size(13).style(tick).on_toggle(toggled)
    };
    let labelled =
        |label: &'static str, input: Element<'static, Message>| row![text(label).size(13).color(MUTED), input].spacing(8).align_y(Center);
    let mut options = row![].spacing(20).align_y(Center);
    let kind = step.kind.as_str();
    let approves = matches!(kind, "prototype" | "plan" | "slices" | "verify" | "publish") || (kind == "agent" && step.produces.is_some());
    if approves {
        options = options.push(option(
            "Wait for my approval",
            step.approve.unwrap_or(false),
            Message::StepApproveToggled,
        ));
    }
    if matches!(kind, "gate" | "review") || (kind == "agent" && step.produces.is_none()) {
        options = options.push(option(
            "Repeat for each slice",
            step.per_slice == Some(true),
            Message::StepPerSliceToggled,
        ));
    }
    if kind == "gate" {
        let commands = step.commands.clone().unwrap_or_default().join(", ");
        let input = text_input("format, lint, test", &commands)
            .on_input(Message::StepCommandsChanged)
            .padding(7)
            .width(200)
            .style(field);
        options = options.push(labelled("Runs", input.into()));
    }
    let tries = match kind {
        "review" => Some(("Rounds", step.rounds)),
        "gate" | "verify" if step.fix.is_some() => Some(("Tries", step.attempts)),
        _ => None,
    };
    if let Some((label, tries)) = tries {
        let shown = tries.map(|tries| tries.to_string()).unwrap_or_default();
        let input = text_input("3", &shown)
            .on_input(Message::StepTriesChanged)
            .padding(7)
            .width(48)
            .style(field);
        options = options.push(labelled(label, input.into()));
    }
    column![top, text(about).size(13).color(MUTED), options].spacing(10).into()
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
        "cancelling" => ("Stopping", WARN),
        "completed" => ("Completed", GOOD),
        "failed" => ("Failed", BAD),
        "cancelled" => ("Stopped", MUTED),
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
