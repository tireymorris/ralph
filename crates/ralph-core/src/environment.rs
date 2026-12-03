use std::fs::{File, OpenOptions};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::EnvConfig;
use crate::process;

const POLL: Duration = Duration::from_millis(100);
const LOG_TAIL_LINES: usize = 20;

pub struct Running {
    pub name: String,
    pub port: u16,
    pub url: Option<String>,
    server: Option<Child>,
    down: Option<String>,
    dir: PathBuf,
    log: PathBuf,
}

pub fn start(config: &EnvConfig, name: &str, dir: &Path, log: &Path, cancelled: &mut dyn FnMut() -> bool) -> Result<Running, String> {
    let port = free_port()?;
    File::create(log).map_err(|error| format!("{}: {error}", log.display()))?;
    let mut running = Running {
        name: name.to_owned(),
        port,
        url: config.url.as_ref().map(|url| url.replace("{port}", &port.to_string())),
        server: None,
        down: config.down.clone(),
        dir: dir.to_owned(),
        log: log.to_owned(),
    };
    let mut up = running.shell(&config.up)?;
    process::in_own_group(&mut up);
    running.server = Some(
        up.spawn()
            .map_err(|error| format!("could not start the {name} environment: {error}"))?,
    );

    let deadline = Instant::now() + Duration::from_secs(config.ready_timeout_secs);
    loop {
        let exited = match running.server.as_mut().map(Child::try_wait) {
            Some(Ok(Some(status))) => Some(status),
            _ => None,
        };
        if let Some(status) = exited {
            running.server = None;
            if !status.success() {
                return Err(running.failure(&format!("the {name} environment failed to start ({status})")));
            }
        }
        let ready = match &config.ready {
            Some(ready) => running.succeeds(ready)?,
            None => running.server.is_none(),
        };
        if ready {
            break;
        }
        if cancelled() {
            return Err("cancelled".into());
        }
        if Instant::now() >= deadline {
            return Err(running.failure(&format!(
                "the {name} environment was not ready after {}s",
                config.ready_timeout_secs
            )));
        }
        std::thread::sleep(POLL);
    }
    running.seed(config)?;
    Ok(running)
}

impl Running {
    pub fn stop(mut self) {
        self.shut_down();
    }

    pub fn vars(&self) -> Vec<(String, String)> {
        let url = self.url.clone().unwrap_or_default();
        let vars = [
            ("RALPH_ENV", self.name.clone()),
            ("RALPH_PORT", self.port.to_string()),
            ("RALPH_URL", url),
        ];
        vars.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
    }

    pub fn seed(&self, config: &EnvConfig) -> Result<(), String> {
        match config.seed.as_ref().filter(|seed| !self.succeeds(seed).unwrap_or(false)) {
            Some(seed) => Err(self.failure(&format!("seeding the {} environment failed: {seed}", self.name))),
            None => Ok(()),
        }
    }

    fn shell(&self, command: &str) -> Result<Command, String> {
        let log = OpenOptions::new()
            .append(true)
            .open(&self.log)
            .map_err(|error| format!("{}: {error}", self.log.display()))?;
        let errors = log.try_clone().map_err(|error| error.to_string())?;
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command).current_dir(&self.dir);
        shell.envs(self.vars());
        shell.stdin(Stdio::null()).stdout(log).stderr(errors);
        Ok(shell)
    }

    fn succeeds(&self, command: &str) -> Result<bool, String> {
        let status = self
            .shell(command)?
            .status()
            .map_err(|error| format!("could not run {command:?}: {error}"))?;
        Ok(status.success())
    }

    fn failure(&self, message: &str) -> String {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        format!("{message}\n{}", process::tail(&log, LOG_TAIL_LINES)).trim_end().to_owned()
    }

    fn shut_down(&mut self) {
        if let Some(mut server) = self.server.take() {
            process::stop_group(&mut server);
        }
        if let Some(down) = self.down.take() {
            let _ = self.succeeds(&down);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shut_down();
    }
}

fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| format!("could not find a free port: {error}"))?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}
