use ralph_core::command::{Command, Outcome};
use ralph_core::engine::Engine;
use ralph_core::testkit::git_repo;

#[test]
fn the_standard_steps_can_be_reordered_renamed_and_put_back() {
    let dir = git_repo();
    let engine = Engine::open(dir.path());
    let mut steps = engine.steps().unwrap();
    assert_eq!(steps[0].name, "proposal");
    assert_eq!(steps.len(), 10);

    steps.remove(0);
    steps[0].name = "blueprint".into();
    let saved = engine.dispatch(Command::SavePipeline { steps: steps.clone() }).unwrap();

    assert_eq!(saved, Outcome::PipelineSaved);
    assert_eq!(engine.steps().unwrap(), steps);
    let config = std::fs::read_to_string(dir.path().join(".ralph/config.toml")).unwrap();
    assert!(config.contains("[[pipeline]]\nname = \"blueprint\""), "{config}");

    engine.dispatch(Command::ResetPipeline).unwrap();

    assert_eq!(engine.steps().unwrap()[0].name, "proposal");
    let config = std::fs::read_to_string(dir.path().join(".ralph/config.toml")).unwrap();
    assert!(!config.contains("pipeline"), "{config}");
}

#[test]
fn steps_that_cannot_run_are_refused_and_the_rest_of_the_config_is_kept() {
    let dir = git_repo();
    std::fs::create_dir_all(dir.path().join(".ralph")).unwrap();
    std::fs::write(dir.path().join(".ralph/config.toml"), "[env]\nup = \"make dev\"\n").unwrap();
    let engine = Engine::open(dir.path());
    let mut steps = engine.steps().unwrap();
    let slices = steps.iter().position(|step| step.kind == "plan").unwrap();
    steps.remove(slices);

    let refused = engine.dispatch(Command::SavePipeline { steps }).unwrap_err().to_string();

    assert!(refused.contains("needs a plan or slices step before it"), "{refused}");

    let mut steps = engine.steps().unwrap();
    steps.pop();
    engine.dispatch(Command::SavePipeline { steps }).unwrap();

    let config = std::fs::read_to_string(dir.path().join(".ralph/config.toml")).unwrap();
    assert!(config.starts_with("[env]\nup = \"make dev\"\n\n[[pipeline]]"), "{config}");
    assert_eq!(engine.steps().unwrap().len(), 9);
}
