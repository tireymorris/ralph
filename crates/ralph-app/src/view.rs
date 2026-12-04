use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use iced::keyboard::{Key, key};
use iced::widget::{
    Column, Container, Row, Scrollable, button, checkbox, column, container, image, markdown, pick_list, row, scrollable, space, text,
    text_editor, text_input,
};
use iced::{
    Background, Border, Center, Color, ContentFit, Element, Fill, FillPortion, Font, Length, Padding, Shadow, Theme, Vector, theme,
};
use ralph_core::fragments::FragmentSource;
use ralph_core::present;
use ralph_core::state::{RunState, Status, Waiting};

use crate::app::{App, Entry, Message, RunRow, Shot, Step, Tab, Tone};

pub const WINDOW: (f32, f32) = (1320.0, 860.0);

const INK: Color = Color::from_rgb8(0xEC, 0xED, 0xF1);
const MUTED: Color = Color::from_rgb8(0x9A, 0x9F, 0xAC);
const FAINT: Color = Color::from_rgb8(0x62, 0x67, 0x74);
const CANVAS: Color = Color::from_rgb8(0x0E, 0x0F, 0x13);
const SIDEBAR: Color = Color::from_rgb8(0x0A, 0x0B, 0x0E);
const SURFACE: Color = Color::from_rgb8(0x16, 0x18, 0x1E);
const RAISED: Color = Color::from_rgb8(0x1F, 0x22, 0x2A);
const LINE: Color = Color::from_rgb8(0x26, 0x2A, 0x33);
const ACCENT: Color = Color::from_rgb8(0x8B, 0x93, 0xFF);
const GOOD: Color = Color::from_rgb8(0x45, 0xD4, 0x94);
const WARN: Color = Color::from_rgb8(0xF4, 0xB0, 0x4E);
const BAD: Color = Color::from_rgb8(0xF2, 0x6B, 0x76);
const BLACK: Color = Color::from_rgb8(0x05, 0x05, 0x07);

const TITLEBAR: f32 = if cfg!(target_os = "macos") { 28.0 } else { 0.0 };
const THUMB: (f32, f32) = (112.0, 70.0);
const LONG_NOTE: usize = 24;
const TOOL_CHARS: usize = 120;
const TOOL: &str = "tool: ";
const LATEST_CHARS: usize = 110;
const DEMO_STOP: &str = "The demo";
const PULL_REQUEST: &str = "pull-request";
const PROPOSAL: &str = "proposal";
const PLAN: &str = "plan";
const TOUR: &str = "tour";
const DIFFERENCES: &str = "differences";
const ENVIRONMENT: &str = "environment";
const COMPACT_ACTIVITY: f32 = 190.0;
const SIDEBAR_WIDTH: f32 = 272.0;
const DETAILS_WIDTH: f32 = 320.0;
const PAGE_WIDTH: f32 = 720.0;
const LIST_WIDTH: f32 = 280.0;
const TOUR_WIDTH: f32 = 250.0;
const COMPOSER_HEIGHT: f32 = 112.0;
const FEEDBACK_HEIGHT: f32 = 44.0;
const BADGE: f32 = 22.0;
const SUBMIT_HINT: &str = "⌘↩ to start";
const SHARED: &str = "Shared: ";
const VIEWER_KEYS: &str = "← → step through   space plays   esc closes";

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

pub fn shortcut(pressed: &Key) -> Option<Message> {
    match pressed {
        Key::Named(key::Named::Escape) => Some(Message::Escaped),
        Key::Named(key::Named::ArrowLeft) => Some(Message::ShotStepped(false)),
        Key::Named(key::Named::ArrowRight) => Some(Message::ShotStepped(true)),
        Key::Named(key::Named::Space) => Some(Message::PlayToggled),
        _ => None,
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let inset = Padding::new(28.0).top(28.0_f32.max(12.0 + TITLEBAR));
    if !app.is_repository() {
        return container(welcome(app)).padding(inset).center(Fill).into();
    }
    if app.expanded() {
        return lightbox(app);
    }
    let page = match (app.tab(), app.selected_state()) {
        (Tab::Runs, Some(state)) => run_view(app, state),
        (Tab::Runs | Tab::New, _) => new_page(app),
        (Tab::Repository, _) => settings_page(app),
        (Tab::Instructions, _) => instructions_page(app),
    };
    row![sidebar(app), container(page).padding(inset).width(Fill).height(Fill)].into()
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn welcome(app: &App) -> Element<'_, Message> {
    let open = button(text("Open a repository").size(14))
        .padding([11, 20])
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::OpenPressed);
    let mut content = column![
        text("Ralph").size(34),
        text("Describe a change. Ralph shows you a mock, plans the code, builds it test first and opens draft pull requests.")
            .size(15)
            .color(MUTED)
            .align_x(Center),
        open,
    ]
    .spacing(16)
    .align_x(Center)
    .max_width(460);
    if let Some(error) = app.error() {
        content = content.push(text(error.to_owned()).size(13).color(BAD));
    }
    let recents = app.recents();
    if !recents.is_empty() {
        let list = recents.into_iter().fold(column![].spacing(2).width(Fill), |list, path| {
            let line = row![
                text(folder_name(path)).size(13).width(Fill),
                text(path.display().to_string()).size(11).color(FAINT)
            ]
            .spacing(10)
            .align_y(Center);
            list.push(
                button(line)
                    .width(Fill)
                    .padding([9, 10])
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
            .style(move |_, status| toggle(app.tab() == tab, status))
            .on_press(Message::TabSelected(tab))
    };
    let repository = button(
        row![
            text(folder_name(Path::new(&app.repo_label()))).size(13).width(Fill),
            text("Change").size(11).color(FAINT)
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([8, 10])
    .width(Fill)
    .style(|_, status| outline(INK, status))
    .on_press(Message::OpenPressed);
    let new = button(text("New change").size(13).width(Fill).align_x(Center))
        .padding([9, 10])
        .width(Fill)
        .style(|_, status| solid(ACCENT, status))
        .on_press(Message::NewPressed);
    let viewing = app.tab() == Tab::Runs;
    let rows = app.run_rows();
    let runs: Element<'_, Message> = if rows.is_empty() {
        container(text("Nothing yet. Changes you start show up here.").size(12).color(FAINT))
            .padding([0, 10])
            .height(Fill)
            .into()
    } else {
        let cards = rows.into_iter().map(|run| run_card(run, viewing));
        scroll(Column::with_children(cards).spacing(2)).spacing(6).height(Fill).into()
    };
    let content = column![
        text("Ralph").size(20),
        repository,
        new,
        container(heading("Changes")).padding(Padding::ZERO.top(6).left(10)),
        runs,
        column![place("Settings", Tab::Repository), place("Instructions", Tab::Instructions)].spacing(2),
    ]
    .spacing(12);
    container(content)
        .padding(Padding::new(14.0).top(16.0 + TITLEBAR))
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
        text(clipped(&run.prompt, 58)).size(13).color(if selected { INK } else { MUTED }),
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
        .padding(14)
        .size(15)
        .min_height(COMPOSER_HEIGHT)
        .style(editing);
    let start = button(text("Start").size(14))
        .padding([10, 22])
        .style(|_, status| solid(ACCENT, status))
        .on_press_maybe((!app.prompt().trim().is_empty()).then_some(Message::StartPressed));
    let option = |label: &'static str, on: bool, toggled: fn(bool) -> Message| {
        checkbox(on).label(label).size(16).text_size(13).style(tick).on_toggle(toggled)
    };
    let mut composer = column![
        input,
        row![
            option("Run without stopping for my approval", app.auto(), Message::AutoToggled),
            option("Pause after each pull request", app.pause(), Message::PauseToggled),
            space::horizontal(),
            text(SUBMIT_HINT).size(12).color(FAINT),
            start
        ]
        .spacing(20)
        .align_y(Center),
    ]
    .spacing(14);
    if let Some(error) = app.error() {
        composer = composer.push(text(error.to_owned()).size(13).color(BAD));
    }
    let intro = column![
        text("What do you want to change?").size(26),
        text("Write it the way you'd tell a teammate. You approve a recording of it and a plan before Ralph writes the real code, and nothing is published until you say so.")
            .size(14)
            .color(MUTED),
    ]
    .spacing(8);
    let mut page = column![intro, card(composer)].spacing(18).max_width(PAGE_WIDTH);
    if app.environment_lines().is_empty() {
        page = page.push(setup_card(app, false));
    }
    container(page).center_x(Fill).padding(Padding::ZERO.top(56)).into()
}

fn setup_card(app: &App, done: bool) -> Element<'_, Message> {
    let hint = text_input("Optional: a hint, like \"start it the way bin/dev does\"", app.setup_hint())
        .on_input(Message::SetupHintChanged)
        .on_submit(Message::SetupPressed)
        .padding(10)
        .style(field);
    let action = if done { "Set up again" } else { "Set up" };
    let go = button(text(action).size(14)).padding([10, 16]).on_press(Message::SetupPressed);
    let go = if done {
        go.style(|_, status| outline(INK, status))
    } else {
        go.style(|_, status| solid(ACCENT, status))
    };
    let mut content = column![].spacing(12);
    if done {
        content = content
            .push(titled("Your app", "How Ralph starts your app to try a change in it."))
            .push(pairs(app.environment_lines(), true));
    } else {
        content = content.push(titled(
            "Ralph can't start your app yet",
            "Until it can, it has no way to show you a mock, record a demo or compare before and after. Set up reads the repository, tries starting the app, and asks you before saving anything.",
        ));
    }
    content = content.push(row![hint, go].spacing(8));
    if let Some(error) = app.error().filter(|_| done) {
        content = content.push(text(error.to_owned()).size(13).color(BAD));
    }
    card(content).into()
}

fn titled<'a>(title: &'a str, about: &'a str) -> Column<'a, Message> {
    column![text(title).size(15), text(about).size(13).color(MUTED)].spacing(4)
}

fn pairs(lines: &[String], code: bool) -> Column<'_, Message> {
    lines.iter().fold(column![].spacing(8), |list, line| {
        let (name, detail) = line.split_once(": ").unwrap_or((line.as_str(), ""));
        let detail = if code {
            text(detail).size(12).font(Font::MONOSPACE)
        } else {
            text(detail).size(13)
        };
        list.push(row![text(name).size(13).color(MUTED).width(104), detail.color(INK).width(Fill)].spacing(10))
    })
}

fn doing(phase: &str) -> &'static str {
    match phase {
        "setup" => "Working out how to start your app",
        "proposal" => "Showing it in your app",
        "plan" => "Planning the code",
        "tests" => "Writing the tests",
        "red" => "Checking the tests fail first",
        "implement" => "Writing the code",
        "checks" => "Running the checks",
        "review" => "Reviewing the code",
        "recheck" => "Running the checks again",
        "result" => "Comparing before and after",
        "publish" => "Opening the pull requests",
        _ => "Working",
    }
}

fn run_view<'a>(app: &'a App, state: &'a RunState) -> Element<'a, Message> {
    let header = run_header(app, state);
    let mut main = column![].spacing(16).width(Fill).height(Fill);
    if let Some(error) = &state.error {
        main = main.push(card(titled("This change stopped", error.as_str())).style(|_| raised(Color { a: 0.5, ..BAD })));
    }
    if let Some(error) = app.error() {
        main = main.push(text(error.to_owned()).size(13).color(BAD));
    }
    let reviewing = match app.waiting() {
        Some(Waiting::Approval { artifact, .. }) => {
            main = main.push(review_form(app, artifact));
            true
        }
        None => false,
    };
    if !reviewing && let Some(outcome) = outcome(state) {
        main = main.push(outcome);
    }
    let showing = match viewer(app).filter(|_| !reviewing) {
        Some(viewer) => {
            main = main.push(card(column![heading("Demo"), viewer].spacing(10)).height(Fill));
            true
        }
        None => false,
    };
    let quiet = reviewing || showing;
    if quiet {
        let latest = app.log().last().map(|entry| clipped(&entry.text, LATEST_CHARS)).unwrap_or_default();
        let label = if app.details_open() { "Hide activity" } else { "Show activity" };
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
    if !quiet || app.details_open() {
        main = main.push(activity(app.log(), quiet, reviewing));
    }
    if !reviewing {
        main = main.push(note_form(app));
    }
    let mut body = row![main].spacing(16).height(Fill);
    if let Some(details) = details(app).filter(|_| app.details_open() || !quiet) {
        body = body.push(details);
    }
    column![header, stepper(app.stages()), body].spacing(18).height(Fill).into()
}

fn run_header<'a>(app: &'a App, state: &'a RunState) -> Row<'a, Message> {
    let (label, color) = status_look(state.status.label());
    let mut facts = row![pill(label, color)].spacing(10).align_y(Center);
    let busy = matches!(state.status, Status::Running | Status::Pending);
    if let Some(phase) = app.step_name().filter(|_| busy) {
        facts = facts.push(text(doing(phase)).size(13).color(MUTED));
    }
    if let Some(branch) = &state.branch {
        facts = facts.push(text(branch.as_str()).size(11).font(Font::MONOSPACE).color(FAINT));
    }
    let mut header = row![column![text(clipped(&state.prompt, 110)).size(20), facts].spacing(8).width(Fill)]
        .spacing(12)
        .align_y(Center);
    if app.can_cancel() {
        let cancel = button(text("Stop").size(13))
            .padding([8, 14])
            .style(|_, status| outline(BAD, status))
            .on_press(Message::CancelPressed);
        header = header.push(cancel);
    }
    if app.can_discard() && app.discarding() {
        let keep = button(text("Keep").size(13))
            .padding([8, 14])
            .style(|_, status| outline(INK, status))
            .on_press(Message::DiscardDropped);
        let discard = button(text("Delete its branches and worktree").size(13))
            .padding([8, 14])
            .style(|_, status| outline(BAD, status))
            .on_press(Message::DiscardConfirmed);
        header = header.push(keep).push(discard);
    } else if app.can_discard() {
        let discard = button(text("Discard").size(13))
            .padding([8, 14])
            .style(|_, status| outline(MUTED, status))
            .on_press(Message::DiscardPressed);
        header = header.push(discard);
    }
    header
}

fn outcome(state: &RunState) -> Option<Element<'_, Message>> {
    if state.status != Status::Completed || state.setup.is_some() {
        return None;
    }
    let content = if state.pull_requests.is_empty() {
        let branch = state.branch.as_deref().unwrap_or_default();
        column![
            text("Built, not published").size(15),
            text("The work is committed in this repository. Follow up below to keep going from here.")
                .size(13)
                .color(MUTED),
            text(branch.to_owned()).size(12).font(Font::MONOSPACE).color(INK),
        ]
    } else {
        let noun = if state.pull_requests.len() == 1 {
            "Draft pull request opened"
        } else {
            "Draft pull requests opened"
        };
        let links = state.pull_requests.iter().map(|url| link(url.as_str(), url));
        column![text(noun).size(15), Column::with_children(links).spacing(6)]
    };
    Some(card(content.spacing(8)).style(|_| raised(Color { a: 0.4, ..GOOD })).into())
}

fn stepper<'a>(stages: Vec<(&'static str, Step)>) -> Element<'a, Message> {
    let count = stages.len();
    let mut line = row![].spacing(10).align_y(Center);
    for (index, (name, step)) in stages.into_iter().enumerate() {
        let (edge, fill, number, ink) = match step {
            Step::Done => (Color::TRANSPARENT, tint(GOOD), GOOD, MUTED),
            Step::Current => (Color::TRANSPARENT, ACCENT, CANVAS, INK),
            Step::Failed => (Color::TRANSPARENT, BAD, CANVAS, INK),
            Step::Pending => (LINE, Color::TRANSPARENT, FAINT, FAINT),
        };
        let badge = container(text(format!("{}", index + 1)).size(11).color(number))
            .center_x(BADGE)
            .center_y(BADGE)
            .style(move |_| container::Style {
                background: Some(fill.into()),
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius: (BADGE / 2.0).into(),
                },
                ..container::Style::default()
            });
        line = line.push(row![badge, text(name).size(13).color(ink)].spacing(8).align_y(Center));
        if index + 1 < count {
            let reached = if step == Step::Done { Color { a: 0.45, ..GOOD } } else { LINE };
            line = line.push(
                container(space::horizontal())
                    .width(Fill)
                    .height(1)
                    .style(move |_| container::Style {
                        background: Some(reached.into()),
                        ..container::Style::default()
                    }),
            );
        }
    }
    line.into()
}

fn note_form(app: &App) -> Element<'_, Message> {
    let (hint, action) = if app.can_cancel() {
        ("Tell Ralph something to keep in mind from here on", "Send")
    } else {
        ("Ask for more, or say what to fix, and Ralph picks this change back up", "Follow up")
    };
    let note = text_input(hint, app.note())
        .on_input(Message::NoteChanged)
        .on_submit(Message::NotePressed)
        .padding(10)
        .style(field);
    let send = button(text(action).size(14))
        .padding([10, 16])
        .style(|_, status| outline(INK, status))
        .on_press_maybe((!app.note().trim().is_empty()).then_some(Message::NotePressed));
    row![note, send].spacing(8).into()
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
    let bar = row![
        text(heading.as_str()).size(17).width(Fill),
        text(format!("{} of {}", current + 1, stops.len())).size(12).color(MUTED),
        control("Previous stop", (current > 0).then_some(Message::StopStepped(false))),
        control("Next stop", (current + 1 < stops.len()).then_some(Message::StopStepped(true))),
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

struct Ask {
    title: &'static str,
    about: &'static str,
    approve: &'static str,
}

fn ask(artifact: &str, fixing: bool) -> Ask {
    let (title, about, approve) = match artifact {
        PROPOSAL if fixing => (
            "Is this the problem?",
            "Your app as it is today, with no code changed. Say what's off if this isn't the problem you meant, before Ralph plans the fix.",
            "That's the problem",
        ),
        PROPOSAL => (
            "Is this what you meant?",
            "A quick mock, recorded in your app. None of it is final code, so say what's off before Ralph plans the real thing.",
            "Looks right",
        ),
        PLAN => (
            "Review the plan",
            "How Ralph will build it, and the pull requests it will open. Approving starts the build.",
            "Approve and build",
        ),
        TOUR => (
            "Review the change",
            "A walk through what was built, starting with the demo. Approve it and you choose whether to publish.",
            "Approve",
        ),
        DIFFERENCES => (
            "Review what changed on screen",
            "Ralph replayed your app before and after the change. This is everything that came out different.",
            "Approve",
        ),
        ENVIRONMENT => (
            "Save this setup?",
            "Ralph started your app this way and it worked. Saving writes it to .ralph in this repository.",
            "Save setup",
        ),
        _ if artifact.starts_with(PULL_REQUEST) => (
            "Open the pull requests?",
            "Ralph pushes the branches and opens these as drafts. Nothing leaves your machine until you do.",
            "Open pull requests",
        ),
        _ => (
            "Ready for the next pull request?",
            "This one is built and passing. Have a look before Ralph starts the next.",
            "Continue",
        ),
    };
    Ask { title, about, approve }
}

fn review_form<'a>(app: &'a App, artifact: &'a str) -> Element<'a, Message> {
    let publishing = artifact.starts_with(PULL_REQUEST);
    let asked = ask(artifact, app.fixing());
    let feedback = text_editor(app.critique())
        .placeholder("Something off? Say what should change")
        .on_action(Message::FeedbackEdited)
        .key_binding(|press| submits(press, Message::RevisePressed))
        .padding(11)
        .size(14)
        .min_height(FEEDBACK_HEIGHT)
        .style(editing);
    let revise = button(text("Request changes").size(14))
        .padding([11, 16])
        .style(|_, status| outline(INK, status))
        .on_press_maybe((!app.feedback().trim().is_empty()).then_some(Message::RevisePressed));
    let approve = button(text(asked.approve).size(14))
        .padding([11, 20])
        .style(|_, status| solid(GOOD, status))
        .on_press(Message::ApprovePressed);
    let mut actions = row![feedback, revise].spacing(8).align_y(iced::Bottom);
    if publishing {
        let later = button(text("Not now").size(14))
            .padding([11, 16])
            .style(|_, status| outline(INK, status))
            .on_press(Message::DeclinePressed);
        actions = actions.push(later);
    }
    let actions = actions.push(approve);
    let document = scroll(markdown::view_with(app.review().unwrap_or_default(), prose(), &Document))
        .width(Fill)
        .height(Fill);
    let body: Element<'_, Message> = match (tour(app), viewer(app)) {
        (Some(tour), _) => tour,
        (None, Some(viewer)) => row![container(viewer).width(FillPortion(3)), container(document).width(FillPortion(2))]
            .spacing(20)
            .height(Fill)
            .into(),
        (None, None) => document.into(),
    };
    let head = row![
        container(dot(WARN)).padding([7, 0]),
        column![text(asked.title).size(18), text(asked.about).size(13).color(MUTED)].spacing(4)
    ]
    .spacing(10);
    let content = column![head, rule(), body, rule(), actions].spacing(14);
    card(content)
        .padding(20)
        .height(Fill)
        .style(|_| raised(Color { a: 0.5, ..WARN }))
        .into()
}

fn rule<'a>() -> Container<'a, Message> {
    container(space::horizontal()).width(Fill).height(1).style(|_| container::Style {
        background: Some(LINE.into()),
        ..container::Style::default()
    })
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
        container(lines).padding(12).width(Fill).style(|_| well(LINE)).into()
    }
}

fn activity(log: &[Entry], compact: bool, brief: bool) -> Element<'_, Message> {
    let said = |entry: &&Entry| !brief || entry.tone != Tone::Plain || entry.text.starts_with(TOOL);
    let entries = log
        .iter()
        .filter(said)
        .fold(column![].spacing(6), |list, entry| list.push(entry_line(entry)));
    let feed: Element<'_, Message> = if log.is_empty() {
        container(text("Starting up…").size(13).color(FAINT)).height(Fill).into()
    } else {
        scroll(entries).width(Fill).height(Fill).anchor_bottom().into()
    };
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
        Tone::Phase => container(text(doing(&entry.text)).size(12).color(ACCENT))
            .padding(Padding::ZERO.top(10))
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

fn control<'a>(label: &'a str, message: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(12))
        .padding([6, 11])
        .style(|_, status| outline(INK, status))
        .on_press_maybe(message)
        .into()
}

fn filmstrip<'a>(app: &App) -> Element<'a, Message> {
    let selected = app.shot();
    let thumbs = app.shots().into_iter().enumerate().map(|(index, shot)| {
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
    scrollable(Row::with_children(thumbs).spacing(6))
        .direction(scrollable::Direction::Horizontal(bar))
        .into()
}

fn playback<'a>(app: &App, count: usize) -> Vec<Element<'a, Message>> {
    if count < 2 {
        return Vec::new();
    }
    vec![
        control("Back", Some(Message::ShotStepped(false))),
        control(if app.playing() { "Pause" } else { "Play" }, Some(Message::PlayToggled)),
        control("Next", Some(Message::ShotStepped(true))),
    ]
}

fn viewer(app: &App) -> Option<Element<'_, Message>> {
    let shots = app.shots();
    let Some(current) = shots.get(app.shot()).cloned() else {
        let said = app.transcript()?;
        let lines = scroll(text(said).size(11).font(Font::MONOSPACE).color(MUTED)).width(Fill);
        return Some(container(lines).padding(12).width(Fill).height(Fill).style(|_| well(LINE)).into());
    };
    let bar = Row::with_children(playback(app, shots.len()))
        .push(control("Full view", Some(Message::ExpandToggled)))
        .spacing(6)
        .align_y(Center);
    let bar = row![text(current.caption.clone()).size(12).color(MUTED).width(Fill), bar]
        .spacing(10)
        .align_y(Center);
    let framed = |picture: PathBuf| -> Element<'_, Message> {
        button(
            container(image(picture).content_fit(ContentFit::Contain).width(Fill).height(Fill))
                .padding(8)
                .center(Fill)
                .style(|_| well(LINE)),
        )
        .padding(0)
        .width(Fill)
        .height(Fill)
        .style(button::text)
        .on_press(Message::ExpandToggled)
        .into()
    };
    let mut content = column![bar, pictures(app, &current, framed)].spacing(10).height(Fill);
    if shots.len() > 1 {
        content = content.push(filmstrip(app));
    }
    Some(content.into())
}

fn pictures<'a>(app: &App, shot: &Shot, framed: impl Fn(PathBuf) -> Element<'a, Message>) -> Element<'a, Message> {
    let after = framed(app.frame().cloned().unwrap_or_else(|| shot.path.clone()));
    let Some(before) = &shot.before else {
        return after;
    };
    let before = framed(app.frame_before().cloned().unwrap_or_else(|| before.clone()));
    let side = |label: &'a str, picture: Element<'a, Message>| column![text(label).size(12).color(MUTED), picture].spacing(6).width(Fill);
    row![side("Before", before), side("After", after)].spacing(12).height(Fill).into()
}

fn lightbox(app: &App) -> Element<'_, Message> {
    let shots = app.shots();
    let Some(current) = shots.get(app.shot()).cloned() else {
        return space::horizontal().into();
    };
    let mut bar = row![
        text(current.flow.clone()).size(15),
        text(format!("{} of {}", app.shot() + 1, shots.len())).size(12).color(MUTED),
        space::horizontal()
    ]
    .spacing(12)
    .align_y(Center);
    bar = playback(app, shots.len()).into_iter().fold(bar, Row::push);
    let opens = |video: &PathBuf| Some(Message::Opened(video.to_string_lossy().into_owned()));
    if let Some(video) = app.video_before() {
        bar = bar.push(control("Open the video from before", opens(video)));
    }
    if let Some(video) = app.video() {
        bar = bar.push(control("Open the video", opens(video)));
    }
    bar = bar
        .push(control(
            "Open the file",
            Some(Message::Opened(current.path.to_string_lossy().into_owned())),
        ))
        .push(
            button(text("Close").size(12))
                .padding([6, 14])
                .style(|_, status| solid(INK, status))
                .on_press(Message::Escaped),
        );
    let framed = |picture: PathBuf| -> Element<'_, Message> {
        container(image(picture).content_fit(ContentFit::Contain).width(Fill).height(Fill))
            .center(Fill)
            .into()
    };
    let mut content = column![bar.spacing(6), pictures(app, &current, framed)].spacing(16).height(Fill);
    if shots.len() > 1 {
        content = content.push(container(filmstrip(app)).center_x(Fill));
    }
    content = content.push(container(text(VIEWER_KEYS).size(11).color(FAINT)).center_x(Fill));
    container(content)
        .padding(Padding::new(20.0).top(20.0_f32.max(8.0 + TITLEBAR)))
        .width(Fill)
        .height(Fill)
        .style(|_| container::Style {
            background: Some(BLACK.into()),
            ..container::Style::default()
        })
        .into()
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
        text("None yet. Ralph writes one for each thing a change lets people do, and keeps it for next time.")
            .size(13)
            .color(FAINT)
            .into()
    } else {
        app.flow_lines()
            .iter()
            .fold(column![].spacing(6), |list, line| {
                list.push(row![container(dot(ACCENT)).padding([5, 0]), text(line.as_str()).size(13)].spacing(8))
            })
            .into()
    };
    let section =
        |title: &'static str, about: &'static str, body: Element<'a, Message>| card(column![titled(title, about), body].spacing(12));
    let runner_status = app
        .error()
        .map(|message| (message, BAD))
        .or(app.notice().map(|message| (message, GOOD)));
    let mut runner_settings = column![
        row![
            text("Runner").width(Fill),
            pick_list(
                ["Claude Code", "Pi", "Mock"].map(str::to_owned),
                Some(app.runner_label().to_owned()),
                Message::RunnerSelected
            )
            .width(220)
        ]
        .align_y(Center),
        text("RALPH_RUNNER in the environment takes precedence over this setting.")
            .size(12)
            .color(FAINT)
    ]
    .spacing(8);
    if let Some((message, color)) = runner_status {
        runner_settings = runner_settings.push(text(message.to_owned()).size(12).color(color));
    }
    let page = column![
        page_head("Settings", "What Ralph knows about this repository."),
        section(
            "Agent runner",
            "The coding agent Ralph uses for new changes in this repository.",
            runner_settings.into()
        ),
        setup_card(app, !app.environment_lines().is_empty()),
        section(
            "Flows",
            "Things a person does in your app, step by step. Ralph replays them all before and after every change.",
            flows
        ),
        section(
            "Checks",
            "The commands a change has to pass, as found in this repository.",
            pairs(app.profile_lines(), true).into()
        ),
    ]
    .spacing(14)
    .max_width(PAGE_WIDTH);
    scroll(container(page).center_x(Fill)).height(Fill).into()
}

fn page_head<'a>(title: &'a str, about: &'a str) -> Column<'a, Message> {
    column![text(title).size(26), text(about).size(14).color(MUTED)].spacing(6)
}

fn instructions_page(app: &App) -> Element<'_, Message> {
    let viewed = app.viewed_fragment();
    let entry = |info: &ralph_core::fragments::FragmentInfo| -> Element<'_, Message> {
        let selected = viewed.is_some_and(|viewed| viewed.name == info.name);
        let title = info.title.strip_prefix(SHARED).unwrap_or(&info.title).to_owned();
        let mut line = row![text(title).size(13).width(Fill)].spacing(8).align_y(Center);
        if info.source != FragmentSource::Builtin {
            line = line.push(pill("Edited", ACCENT));
        }
        button(line)
            .width(Fill)
            .padding([7, 10])
            .style(move |_, status| toggle(selected, status))
            .on_press(Message::FragmentSelected(info.name.clone()))
            .into()
    };
    let (shared, steps): (Vec<_>, Vec<_>) = app.fragment_rows().iter().partition(|info| info.title.starts_with(SHARED));
    let list = column![
        container(heading("Each step")).padding([0, 10]),
        Column::with_children(steps.into_iter().map(entry)).spacing(2),
        container(heading("Used by every step")).padding(Padding::ZERO.top(8).left(10)),
        Column::with_children(shared.into_iter().map(entry)).spacing(2),
    ]
    .spacing(8);

    let mut body = column![].spacing(14);
    if let Some(viewed) = viewed {
        let source = match viewed.source {
            FragmentSource::Builtin => "Ralph's own wording. Saving a change keeps it in this repository only.",
            FragmentSource::User => "Your wording, from ~/.config/ralph/fragments. Saving here keeps the change in this repository only.",
            FragmentSource::Repo => {
                "Changed for this repository, in .ralph/fragments. Ralph keeps it out of git; add it yourself to share it with your team."
            }
        };
        let title = viewed.title.strip_prefix(SHARED).unwrap_or(&viewed.title);
        let editor = text_editor(app.editor())
            .on_action(Message::FragmentEdited)
            .font(Font::MONOSPACE)
            .size(12)
            .padding(14)
            .height(Fill)
            .style(editing);
        body = body.push(titled(title, source)).push(editor);
    } else {
        body = body.push(space::vertical());
    }
    let save = button(text("Save").size(14))
        .padding([10, 20])
        .style(|_, status| solid(ACCENT, status))
        .on_press_maybe(app.edited().then_some(Message::FragmentSavePressed));
    let status = app.error().map(|error| (error, BAD)).or(app.notice().map(|notice| (notice, GOOD)));
    let mut actions = row![].spacing(8).align_y(Center);
    actions = match status {
        Some((message, color)) => actions.push(text(message.to_owned()).size(12).color(color).width(Fill)),
        None => actions.push(space::horizontal()),
    };
    if app.can_reset() {
        actions = actions.push(
            button(text("Restore Ralph's wording").size(14))
                .padding([10, 16])
                .style(|_, status| outline(INK, status))
                .on_press(Message::FragmentResetPressed),
        );
    }
    body = body.push(actions.push(save));
    let editor = row![scroll(list).width(LIST_WIDTH).height(Fill), card(body).padding(20).height(Fill)].spacing(16);
    column![
        page_head(
            "Instructions",
            "What Ralph tells its agents at each step. Edit the wording to fit how your team works; words in {{ braces }} are filled in for each change."
        ),
        editor
    ]
    .spacing(18)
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
        "cancelling" => ("Stopping", WARN),
        "completed" => ("Done", GOOD),
        "failed" => ("Failed", BAD),
        "cancelled" => ("Stopped", MUTED),
        _ => ("Starting", MUTED),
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
    text(title).size(12).color(FAINT).into()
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
    container(content).padding(18).width(Fill).style(|_| raised(LINE))
}

fn raised(edge: Color) -> container::Style {
    container::Style {
        background: Some(SURFACE.into()),
        border: Border {
            color: edge,
            width: 1.0,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color { a: 0.35, ..BLACK },
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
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
