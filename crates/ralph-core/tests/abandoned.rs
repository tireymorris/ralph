use ralph_core::engine::Engine;
use ralph_core::event::Event;
use ralph_core::state::Status;
use ralph_core::store::RunStore;
use ralph_core::testkit::git_repo;

#[test]
fn a_run_whose_worker_died_is_marked_failed_and_one_still_working_is_left_alone() {
    let dir = git_repo();
    let store = RunStore::for_repo(dir.path());
    let died = store.create_run("add an export", false, false).unwrap();
    let working = store.create_run("add an import", false, false).unwrap();
    for run in [&died, &working] {
        store.append(run, Event::RunStarted).unwrap();
    }
    drop(store.hold(&died));
    let _alive = store.hold(&working).unwrap();

    let runs = Engine::open(dir.path()).runs().unwrap();

    let status = |id| runs.iter().find(|run| &run.id == id).unwrap().state.status;
    assert_eq!(status(&died), Status::Failed);
    assert_eq!(status(&working), Status::Running);
    assert!(store.state(&died).unwrap().error.unwrap().contains("stopped unexpectedly"));
}
