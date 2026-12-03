use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};
use crate::event::{Control, Event, Record};
use crate::id::RunId;
use crate::state::{RunState, RunSummary};
use crate::timing::{self, Report, Span};

const EVENTS_FILE: &str = "events.ndjson";
const CONTROL_FILE: &str = "control.ndjson";
const TIMINGS_FILE: &str = "timings.ndjson";
const WORKER_FILE: &str = "worker.lock";
const ID_ATTEMPTS: u32 = 16;

#[derive(Debug, Clone)]
pub struct RunStore {
    root: PathBuf,
}

impl RunStore {
    pub fn for_repo(repo: &Path) -> Self {
        Self {
            root: state_dir(repo).join("runs"),
        }
    }

    pub fn create_run(&self, prompt: &str, auto: bool, pause: bool) -> Result<RunId> {
        fs::create_dir_all(&self.root).map_err(Error::io(&self.root))?;
        let mut attempt = 0;
        let id = loop {
            let id = RunId::generate(attempt);
            match fs::create_dir(self.run_dir(&id)) {
                Ok(()) => break id,
                Err(err) if err.kind() == ErrorKind::AlreadyExists && attempt < ID_ATTEMPTS => attempt += 1,
                Err(err) => return Err(Error::io(self.run_dir(&id))(err)),
            }
        };
        self.append(
            &id,
            Event::RunCreated {
                prompt: prompt.to_owned(),
                auto,
                pause,
            },
        )?;
        Ok(id)
    }

    pub fn append(&self, id: &RunId, event: Event) -> Result<()> {
        let record = Record {
            seq: 0,
            at_ms: now_ms(),
            event,
        };
        append_line(&self.run_dir(id).join(EVENTS_FILE), &record)
    }

    pub fn events(&self, id: &RunId, from_seq: u64) -> Result<Vec<Record>> {
        let path = self.existing_run_dir(id)?.join(EVENTS_FILE);
        let mut records: Vec<Record> = read_lines(&path)?;
        for (seq, record) in records.iter_mut().enumerate() {
            record.seq = seq as u64;
        }
        Ok(records.split_off((from_seq as usize).min(records.len())))
    }

    pub fn record_span(&self, id: &RunId, span: &Span) -> Result<()> {
        append_line(&self.run_dir(id).join(TIMINGS_FILE), span)
    }

    pub fn spans(&self, id: &RunId) -> Result<Vec<Span>> {
        read_lines(&self.existing_run_dir(id)?.join(TIMINGS_FILE))
    }

    pub fn timings(&self, id: &RunId) -> Result<Report> {
        Ok(timing::report(&self.events(id, 0)?, &self.spans(id)?))
    }

    pub fn state(&self, id: &RunId) -> Result<RunState> {
        let records = self.events(id, 0)?;
        RunState::fold(&records).ok_or_else(|| Error::RunNotFound { run: id.clone() })
    }

    pub fn list(&self) -> Result<Vec<RunSummary>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(Error::io(&self.root)(err)),
        };
        let mut runs = Vec::new();
        for entry in entries {
            let entry = entry.map_err(Error::io(&self.root))?;
            let Ok(id) = entry.file_name().to_string_lossy().parse::<RunId>() else {
                continue;
            };
            if let Ok(state) = self.state(&id) {
                runs.push(RunSummary { id, state });
            }
        }
        runs.sort_by(|a, b| b.state.created_at_ms.cmp(&a.state.created_at_ms).then_with(|| b.id.cmp(&a.id)));
        Ok(runs)
    }

    pub fn send_control(&self, id: &RunId, control: Control) -> Result<()> {
        append_line(&self.existing_run_dir(id)?.join(CONTROL_FILE), &control)
    }

    pub fn hold(&self, id: &RunId) -> Option<File> {
        let starting = self.run_dir(id).join(format!("{WORKER_FILE}.{}", std::process::id()));
        let held = File::create(&starting).ok()?;
        held.lock().ok()?;
        fs::rename(&starting, self.run_dir(id).join(WORKER_FILE)).ok().map(|()| held)
    }

    pub fn release(&self, id: &RunId) {
        let _ = fs::remove_file(self.run_dir(id).join(WORKER_FILE));
    }

    pub fn abandoned(&self, id: &RunId) -> bool {
        File::open(self.run_dir(id).join(WORKER_FILE)).is_ok_and(|held| held.try_lock().is_ok())
    }

    pub fn has_run(&self, id: &RunId) -> bool {
        self.run_dir(id).exists()
    }

    pub fn controls(&self, id: &RunId) -> Result<Vec<Control>> {
        read_lines(&self.run_dir(id).join(CONTROL_FILE))
    }

    pub fn remove(&self, id: &RunId) -> Result<()> {
        let dir = self.existing_run_dir(id)?;
        fs::remove_dir_all(&dir).map_err(Error::io(&dir))
    }

    pub fn artifact_path(&self, id: &RunId, name: &str) -> PathBuf {
        self.run_dir(id).join(name)
    }

    fn run_dir(&self, id: &RunId) -> PathBuf {
        self.root.join(id.as_str())
    }

    fn existing_run_dir(&self, id: &RunId) -> Result<PathBuf> {
        let dir = self.run_dir(id);
        if dir.join(EVENTS_FILE).is_file() {
            Ok(dir)
        } else {
            Err(Error::RunNotFound { run: id.clone() })
        }
    }
}

pub fn state_dir(repo: &Path) -> PathBuf {
    repo.join(".ralph").join("state")
}

pub fn worktree_dir(repo: &Path, id: &RunId) -> PathBuf {
    state_dir(repo).join("worktrees").join(id.as_str())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

fn append_line<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut line = serde_json::to_string(value).map_err(|source| Error::Corrupt {
        path: path.to_owned(),
        line: 0,
        source,
    })?;
    line.push('\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path).map_err(Error::io(path))?;
    file.write_all(line.as_bytes()).map_err(Error::io(path))
}

fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(Error::io(path)(err)),
    };
    let mut values = Vec::new();
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(Error::io(path))?;
        if line.trim().is_empty() {
            continue;
        }
        values.push(serde_json::from_str(&line).map_err(|source| Error::Corrupt {
            path: path.to_owned(),
            line: index + 1,
            source,
        })?);
    }
    Ok(values)
}
