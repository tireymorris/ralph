#![allow(clippy::unwrap_used, clippy::expect_used)]

use ralph_core::compare::{Difference, Kind, Sorted, Verdict};
use ralph_core::event::Event;
use ralph_core::present::{self, Entry, Step, Tone};
use ralph_core::slice::Slice;
use ralph_core::state::{SliceState, SliceStatus};

#[test]
fn a_phase_starting_becomes_a_heading_and_bookkeeping_events_are_left_out() {
    let started = Event::PhaseStarted {
        phase: "design".into(),
        kind: "agent".into(),
    };
    let entry = Entry::of(&started).unwrap();

    assert_eq!((entry.tone, entry.text.as_str()), (Tone::Phase, "design"));
    assert_eq!(entry.line(), "\n# design");
    assert_eq!(Entry::of(&Event::PhaseCompleted { phase: "design".into() }), None);
}

#[test]
fn a_slice_reads_the_same_wherever_it_is_shown() {
    let state = SliceState {
        slice: Slice {
            name: "Show the total".into(),
            outcome: "A shopper sees the total.".into(),
            tests: vec!["the total sums every line".into()],
        },
        status: SliceStatus::Building,
        branch: Some("ralph/1-1-show-the-total".into()),
        pull_request: None,
    };

    let section = present::slices(&[state]);

    assert_eq!(section.title, "Slices");
    assert_eq!(section.rows[0].tone, Some(Tone::Busy));
    assert_eq!(
        section.text(),
        ["1. Show the total (building on ralph/1-1-show-the-total)\n   A shopper sees the total.\n   - the total sums every line"]
    );
}

#[test]
fn a_difference_carries_its_verdict_reason_and_diff() {
    let sorted = Sorted {
        difference: Difference {
            id: "abc".into(),
            flow: "files".into(),
            snapshot: "listing".into(),
            kind: Kind::Changed,
            diff: "+export.csv".into(),
        },
        verdict: Some(Verdict::Intended),
        reason: "the task adds an export".into(),
        accepted: true,
    };

    let text = present::differences(&[sorted]).text();

    assert_eq!(
        text,
        ["files/listing (changed) [intended] [accepted]\n   the task adds an export\n+export.csv"]
    );
}

#[test]
fn phases_before_the_current_one_are_done() {
    let phases = ["design".to_owned(), "implement".to_owned(), "publish".to_owned()];
    let records = [
        ralph_core::event::Record {
            seq: 0,
            at_ms: 0,
            event: Event::RunCreated {
                prompt: "p".into(),
                auto: false,
                pause: false,
            },
        },
        ralph_core::event::Record {
            seq: 1,
            at_ms: 0,
            event: Event::PhaseStarted {
                phase: "implement".into(),
                kind: "agent".into(),
            },
        },
    ];
    let state = ralph_core::state::RunState::fold(&records).unwrap();

    let steps: Vec<Step> = present::steps(&phases, &state).into_iter().map(|(_, step)| step).collect();

    assert_eq!(steps, [Step::Done, Step::Current, Step::Pending]);
}
