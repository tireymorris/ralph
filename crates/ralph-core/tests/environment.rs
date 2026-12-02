#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ralph_core::config::EnvConfig;
use ralph_core::engine::Engine;
use ralph_core::environment;
use ralph_core::testkit::git_repo;

fn config(text: &str) -> EnvConfig {
    toml::from_str(text).unwrap()
}

fn start(config: &EnvConfig, dir: &Path) -> Result<environment::Running, String> {
    environment::start(config, "change", dir, &dir.join("env.log"), &mut || false)
}

#[test]
fn an_environment_is_ready_once_its_ready_command_passes_and_is_torn_down_on_stop() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(
        r#"
up = "(sleep 0.3; touch up.flag) & sleep 30"
ready = "test -f up.flag"
down = "touch down.flag"
url = "http://localhost:{port}/app"
"#,
    );

    let running = start(&config, dir.path()).unwrap();

    assert!(dir.path().join("up.flag").exists());
    assert_eq!(
        running.url.as_deref(),
        Some(format!("http://localhost:{}/app", running.port).as_str())
    );
    assert!(!dir.path().join("down.flag").exists());

    let stopping = Instant::now();
    running.stop();

    assert!(dir.path().join("down.flag").exists());
    assert!(
        stopping.elapsed() < Duration::from_secs(5),
        "the server process is stopped, not waited for"
    );
}

#[test]
fn environment_commands_are_told_which_copy_they_serve_and_on_which_port() {
    let dir = tempfile::tempdir().unwrap();
    let config = config("up = 'echo \"$RALPH_ENV $RALPH_PORT $RALPH_URL\" > seen.txt'\nurl = \"http://127.0.0.1:{port}\"\n");

    let running = start(&config, dir.path()).unwrap();

    let seen = fs::read_to_string(dir.path().join("seen.txt")).unwrap();
    assert_eq!(seen.trim(), format!("change {} http://127.0.0.1:{}", running.port, running.port));
}

#[test]
fn a_start_command_that_fails_is_reported_with_its_output() {
    let dir = tempfile::tempdir().unwrap();

    let error = start(&config("up = \"echo 'port already in use'; exit 3\"\n"), dir.path())
        .err()
        .unwrap();

    assert!(error.contains("port already in use"), "{error}");
}

#[test]
fn an_environment_that_never_becomes_ready_times_out_and_is_torn_down() {
    let dir = tempfile::tempdir().unwrap();
    let config = config("up = \"echo starting; sleep 30\"\nready = \"false\"\ndown = \"touch down.flag\"\nready_timeout_secs = 1\n");

    let error = start(&config, dir.path()).err().unwrap();

    assert!(error.contains("not ready after 1s") && error.contains("starting"), "{error}");
    assert!(dir.path().join("down.flag").exists());
}

#[test]
fn seed_data_is_loaded_once_the_environment_is_ready_and_a_failing_seed_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let seeded = config("up = \"touch up.flag\"\nseed = \"test -f up.flag && touch seeded.flag\"\n");
    let broken = config("up = \"true\"\nseed = \"echo 'no such table' >&2; exit 1\"\ndown = \"touch down.flag\"\n");

    start(&seeded, dir.path()).unwrap();
    let error = start(&broken, dir.path()).err().unwrap();

    assert!(dir.path().join("seeded.flag").exists());
    assert!(error.contains("no such table"), "{error}");
    assert!(dir.path().join("down.flag").exists());
}

#[test]
fn the_environment_comes_from_the_repos_config() {
    let repo = git_repo();
    assert_eq!(Engine::open(repo.path()).environment().unwrap(), None);
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        "[env]\nup = \"make dev\"\nready = \"curl -sf $RALPH_URL\"\n",
    )
    .unwrap();

    let environment = Engine::open(repo.path()).environment().unwrap().unwrap();

    assert_eq!(environment.up, "make dev");
    assert_eq!(environment.describe()[..2], ["Start: make dev", "Ready when: curl -sf $RALPH_URL"]);
}

#[test]
fn base_and_change_run_side_by_side_on_their_own_ports() {
    let base_dir = tempfile::tempdir().unwrap();
    let change_dir = tempfile::tempdir().unwrap();
    let config = config("up = 'echo $RALPH_ENV > name.txt; sleep 30'\nready = \"test -f name.txt\"\n");

    let base = environment::start(&config, "base", base_dir.path(), &base_dir.path().join("env.log"), &mut || false).unwrap();
    let change = start(&config, change_dir.path()).unwrap();

    assert_ne!(base.port, change.port);
    assert_eq!(fs::read_to_string(base_dir.path().join("name.txt")).unwrap().trim(), "base");
    assert_eq!(fs::read_to_string(change_dir.path().join("name.txt")).unwrap().trim(), "change");
}
