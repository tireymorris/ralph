#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::{Event, Record};
use ralph_core::runner::MockRunner;
use ralph_core::state::Status;
use ralph_core::store::RunStore;
use ralph_core::timing::{self, Span, Usage, Work};

const WAIT: Duration = Duration::from_secs(10);

fn at(at_ms: u64, event: Event) -> Record {
    Record { seq: 0, at_ms, event }
}

fn started(phase: &str) -> Event {
    Event::PhaseStarted {
        phase: phase.into(),
        kind: "agent".into(),
    }
}

fn completed(phase: &str) -> Event {
    Event::PhaseCompleted { phase: phase.into() }
}

fn said(text: &str) -> Event {
    Event::Output { text: text.into() }
}

fn span(work: Work, name: &str, phase: &str, start_ms: u64, took_ms: u64) -> Span {
    Span {
        work,
        name: name.into(),
        phase: phase.into(),
        slice: None,
        start_ms,
        took_ms,
        ok: true,
        usage: None,
    }
}

fn a_run() -> (Vec<Record>, Vec<Span>) {
    let records = vec![
        at(0, Event::RunStarted),
        at(2_000, started("plan")),
        at(3_000, said("tool: Bash cargo test")),
        at(8_000, said("tool: Read src/lib.rs")),
        at(9_000, said("done")),
        at(62_000, completed("plan")),
        at(
            63_000,
            Event::SliceStarted {
                index: 1,
                name: "one".into(),
                branch: "b".into(),
            },
        ),
        at(63_000, started("checks")),
        at(73_000, completed("checks")),
        at(73_000, Event::SliceCompleted { index: 1 }),
        at(74_000, Event::RunCompleted),
    ];
    let mut agent = span(Work::Agent, "plan", "plan", 2_000, 20_000);
    agent.usage = Some(Usage {
        turns: 7,
        cost_usd: 0.5,
        output_tokens: 1200,
        ..Usage::default()
    });
    let mut check = span(Work::Check, "lint", "checks", 63_000, 9_000);
    check.slice = Some(1);
    let spans = vec![
        span(Work::Environment, "prepare-change", timing::START, 100, 1_500),
        agent,
        span(Work::Wait, "your reply", "plan", 22_000, 40_000),
        check,
    ];
    (records, spans)
}

#[test]
fn a_report_splits_each_step_into_what_the_time_went_on() {
    let (records, spans) = a_run();

    let report = timing::report(&records, &spans);

    assert_eq!((report.working_ms, report.waiting_ms), (34_000, 40_000));
    let named: Vec<(&str, Option<u32>, u64)> = report
        .steps
        .iter()
        .map(|step| (step.phase.as_str(), step.slice, step.wall_ms))
        .collect();
    assert_eq!(
        named,
        [
            (timing::START, None, 2_000),
            ("plan", None, 60_000),
            (timing::BETWEEN, None, 2_000),
            ("checks", Some(1), 10_000)
        ]
    );
    let plan = &report.steps[1];
    assert_eq!((plan.working_ms(), plan.waiting_ms(), plan.other_ms()), (20_000, 40_000, 0));
    assert_eq!(report.steps[3].other_ms(), 1_000);
}

#[test]
fn a_report_says_what_each_agent_cost_and_which_tools_it_waited_on() {
    let (records, spans) = a_run();

    let report = timing::report(&records, &spans);

    let plan = &report.agents[0];
    assert_eq!(
        (plan.name.as_str(), plan.runs, plan.took_ms, plan.usage.turns),
        ("plan", 1, 20_000, 7)
    );
    assert_eq!((plan.tools["Bash"].calls, plan.tools["Bash"].ms), (1, 5_000));
    assert_eq!((plan.tools["Read"].calls, plan.tools["Read"].ms), (1, 1_000));
    assert_eq!(report.slowest[0].name, "plan");
    assert!(report.slowest.iter().all(|span| span.work != Work::Wait));
}

#[test]
fn a_report_reads_as_a_headline_and_as_tables() {
    let (records, spans) = a_run();

    let report = timing::report(&records, &spans);

    assert_eq!(
        report.headline(),
        "took 34s of work and 40s waiting for you: start 2.0s, plan 20s, between steps 2.0s, checks 10s"
    );
    let shown = report.render();
    assert!(
        shown.contains("Step            Time  Agents  Checks  Environment  Other  Waiting"),
        "{shown}"
    );
    assert!(
        shown.contains("plan             20s     20s       -            -      -      40s"),
        "{shown}"
    );
    assert!(
        shown.contains("slice 1 checks   10s       -    9.0s            -   1.0s        -"),
        "{shown}"
    );
    assert!(shown.contains("$0.50"), "{shown}");
    assert!(shown.contains("Bash x1 5.0s, Read x1 1.0s"), "{shown}");
}

#[test]
fn a_run_still_working_is_timed_up_to_its_last_sign_of_life() {
    let records = vec![at(0, Event::RunStarted), at(1_000, started("plan"))];
    let spans = vec![span(Work::Agent, "plan", "plan", 1_000, 4_000)];

    let report = timing::report(&records, &spans);

    assert_eq!(report.working_ms, 5_000);
    assert_eq!(report.steps[1].wall_ms, 4_000);
}

#[test]
fn a_run_records_what_it_spent_its_time_on_and_sums_it_up() {
    let dir = ralph_core::testkit::git_repo();
    let engine = Engine::with_spawner(dir.path(), Box::new(ThreadSpawner::new(Arc::new(MockRunner::with_lines(["one"])))));
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: "add a thing".into(),
            auto: true,
            pause: false,
        })
        .unwrap()
    else {
        panic!("the run did not start");
    };
    let state = engine.wait_until_finished(&run, WAIT).unwrap();
    assert_eq!(state.status, Status::Completed);

    let store = RunStore::for_repo(dir.path());
    let spans = store.spans(&run).unwrap();
    let agents: Vec<(&str, &str)> = spans
        .iter()
        .filter(|span| span.work == Work::Agent)
        .map(|span| (span.phase.as_str(), span.name.as_str()))
        .collect();
    assert!(agents.contains(&("plan", "plan")), "{agents:?}");
    assert!(agents.contains(&("plan", "plan-review")), "{agents:?}");
    assert!(agents.contains(&("implement", "implement")), "{agents:?}");
    let built = spans.iter().find(|span| span.name == "implement").unwrap();
    assert_eq!(built.slice, Some(1));
    assert!(
        spans
            .iter()
            .any(|span| span.name == "add the worktree" && span.phase == timing::START)
    );

    let report = store.timings(&run).unwrap();
    assert!(report.steps.iter().any(|step| step.phase == "plan"));
    let events = engine.events(&run, 0).unwrap();
    let summed = events.iter().rev().nth(1).map(|record| record.event.describe()).unwrap();
    assert!(summed.starts_with("took "), "{summed}");
}
