use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use headless_chrome::browser::default_executable;
use headless_chrome::browser::tab::EventListener;
use headless_chrome::protocol::cdp::Page::{CaptureScreenshotFormatOption, StartScreencastFormatOption};
use headless_chrome::protocol::cdp::types::Event;
use headless_chrome::{Browser as Process, LaunchOptions, Tab};

use crate::flow::{Browser, Page};
use crate::video;

const POLL: Duration = Duration::from_millis(50);
const SETTLE: Duration = Duration::from_millis(200);
const LOADING: Duration = Duration::from_secs(5);
const OPENING: Duration = Duration::from_secs(60);
const LEAVING: &str = "window.ralphLeaving = true";
const ARRIVED: &str = "window.ralphLeaving !== true && document.readyState !== 'loading'";
const SCREENSHOT: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(10 * 60);
const WINDOW: (u32, u32) = (1280, 900);
const FRAME_QUALITY: u32 = 80;
const FIRST_FRAME_WAITS: u32 = 30;
const SCROLLING: Duration = Duration::from_millis(600);
const POINTING: Duration = Duration::from_millis(450);
const BEAT: Duration = Duration::from_millis(700);
const CLICKABLE: &str = "clickable";
const FIELD: &str = "field";
const FINDERS: &str = include_str!("chrome.js");

pub struct Chrome {
    executable: PathBuf,
}

struct Filming {
    stop: Arc<AtomicBool>,
    camera: JoinHandle<()>,
    listener: Weak<dyn EventListener<Event> + Send + Sync>,
}

struct ChromePage {
    tab: Arc<Tab>,
    filming: Option<Filming>,
    _process: Process,
}

impl Chrome {
    pub fn find() -> Option<Self> {
        default_executable().ok().map(|executable| Self { executable })
    }
}

pub struct Installed;

impl Browser for Installed {
    fn open(&self) -> Result<Box<dyn Page>, String> {
        let chrome = Chrome::find().ok_or("this flow opens a page but Chrome is not installed; install it or set CHROME to its path")?;
        chrome.open()
    }
}

impl Browser for Chrome {
    fn open(&self) -> Result<Box<dyn Page>, String> {
        let options = LaunchOptions::default_builder()
            .path(Some(self.executable.clone()))
            .window_size(Some(WINDOW))
            .idle_browser_timeout(IDLE)
            .build()
            .map_err(|error| format!("could not configure Chrome: {error}"))?;
        let process = Process::new(options).map_err(|error| format!("could not start Chrome: {error}"))?;
        let tab = process.new_tab().map_err(|error| format!("could not open a tab: {error}"))?;
        Ok(Box::new(ChromePage {
            tab,
            filming: None,
            _process: process,
        }))
    }
}

impl ChromePage {
    fn call(&self, function: &str, arguments: &[&str]) -> Result<serde_json::Value, String> {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|argument| serde_json::Value::from(*argument).to_string())
            .collect();
        let script = format!(
            "(() => {{ try {{ {FINDERS}\nreturn JSON.stringify({function}({})); }} catch (error) {{ return JSON.stringify({{ error: String(error) }}); }} }})()",
            arguments.join(", ")
        );
        let result = self.tab.evaluate(&script, false).map_err(|error| error.to_string())?;
        let text = result
            .value
            .as_ref()
            .and_then(|value| value.as_str())
            .ok_or("the page returned nothing")?;
        let reply: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        match reply.get("error").and_then(|error| error.as_str()) {
            Some(error) => Err(error.to_owned()),
            None => Ok(reply),
        }
    }
}

impl ChromePage {
    fn show(&self, target: &str, kind: &str) -> Result<(), String> {
        if self.filming.is_none() {
            return Ok(());
        }
        let moved = self.call("reveal", &[target, kind])?;
        if moved.get("moved").and_then(serde_json::Value::as_bool) == Some(true) {
            std::thread::sleep(SCROLLING);
        }
        self.call("point", &[target, kind])?;
        std::thread::sleep(POINTING);
        Ok(())
    }

    fn beat(&self) {
        if self.filming.is_some() {
            std::thread::sleep(BEAT);
        }
    }

    fn settle(&self) {
        std::thread::sleep(SETTLE);
        let deadline = Instant::now() + LOADING;
        while Instant::now() < deadline {
            let loaded = self.tab.evaluate("document.readyState", false).ok().and_then(|state| state.value);
            if loaded.as_ref().and_then(|state| state.as_str()) == Some("complete") {
                return;
            }
            std::thread::sleep(POLL);
        }
    }
}

impl Drop for ChromePage {
    fn drop(&mut self) {
        self.cut();
    }
}

impl Page for ChromePage {
    fn visit(&mut self, url: &str) -> Result<(), String> {
        let failed = |problem: String| format!("could not open {url}: {problem}");
        let _ = self.tab.evaluate(LEAVING, false);
        self.tab.navigate_to(url).map_err(|error| failed(error.to_string()))?;
        let deadline = Instant::now() + OPENING;
        while Instant::now() < deadline {
            let arrived = self.tab.evaluate(ARRIVED, false).ok().and_then(|arrived| arrived.value);
            if arrived.as_ref().and_then(serde_json::Value::as_bool) == Some(true) {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
        Err(failed(format!("the page had not loaded after {}s", OPENING.as_secs())))
    }

    fn click(&mut self, target: &str) -> Result<(), String> {
        self.show(target, CLICKABLE)?;
        self.call("click", &[target])?;
        self.beat();
        Ok(())
    }

    fn fill(&mut self, target: &str, value: &str) -> Result<(), String> {
        self.show(target, FIELD)?;
        self.call("fill", &[target, value])?;
        self.beat();
        Ok(())
    }

    fn wait_for(&mut self, target: &str, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let present = self
                .call("present", &[target])
                .ok()
                .and_then(|reply| reply.get("value").and_then(|value| value.as_bool()));
            if present == Some(true) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("{target:?} did not appear within {}s", timeout.as_secs_f32()));
            }
            std::thread::sleep(POLL);
        }
    }

    fn film(&mut self, frames: &Path) -> Result<(), String> {
        std::fs::create_dir_all(frames).map_err(|error| format!("{}: {error}", frames.display()))?;
        let latest: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
        let (sessions, shown) = mpsc::channel();
        let (seen, sessions) = (Arc::clone(&latest), Mutex::new(sessions));
        let listener: Arc<dyn EventListener<Event> + Send + Sync> = Arc::new(move |event: &Event| {
            let Event::PageScreencastFrame(frame) = event else { return };
            if let (Ok(picture), Ok(mut seen)) = (BASE64_STANDARD.decode(&frame.params.data), seen.lock()) {
                *seen = Some(picture);
            }
            if let Ok(sessions) = sessions.lock() {
                let _ = sessions.send(frame.params.session_id);
            }
        });
        let listener = self.tab.add_event_listener(listener).map_err(|error| error.to_string())?;
        let started = self
            .tab
            .start_screencast(Some(StartScreencastFormatOption::Jpeg), Some(FRAME_QUALITY), None, None, Some(1));
        started.map_err(|error| format!("could not start filming: {error}"))?;
        let (stop, tab, frames) = (Arc::new(AtomicBool::new(false)), Arc::clone(&self.tab), frames.to_owned());
        let stopped = Arc::clone(&stop);
        let camera = std::thread::spawn(move || {
            let mut count = 0;
            let mut closing = video::CLOSING_FRAMES;
            let mut patience = FIRST_FRAME_WAITS;
            let mut last: Option<Vec<u8>> = None;
            let mut held = 0;
            while closing > 0 {
                let empty = latest.lock().is_ok_and(|latest| latest.is_none());
                if stopped.load(Ordering::Relaxed) && empty && patience > 0 {
                    patience -= 1;
                    std::thread::sleep(video::FRAME_INTERVAL);
                } else if stopped.load(Ordering::Relaxed) {
                    closing -= 1;
                } else {
                    std::thread::sleep(video::FRAME_INTERVAL);
                }
                for session in shown.try_iter() {
                    let _ = tab.ack_screencast(session);
                }
                if let Some(picture) = latest.lock().ok().and_then(|latest| latest.clone()) {
                    let same = last.as_ref() == Some(&picture);
                    let still = last.as_ref().is_some_and(|last| video::barely_differs(last.len(), picture.len()));
                    held = if still { held + 1 } else { 0 };
                    let glimpse = !same && held % video::HELD_STRIDE == 0;
                    if held < video::HELD_FRAMES || glimpse || stopped.load(Ordering::Relaxed) {
                        count += 1;
                        let _ = std::fs::write(frames.join(format!("{count:05}.jpg")), &picture);
                    }
                    last = Some(picture);
                }
            }
        });
        self.filming = Some(Filming { stop, camera, listener });
        Ok(())
    }

    fn cut(&mut self) {
        if let Some(Filming { stop, camera, listener }) = self.filming.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = camera.join();
            let _ = self.tab.stop_screencast();
            let _ = self.tab.remove_event_listener(&listener);
        }
    }

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        self.settle();
        let (taken, picture) = mpsc::channel();
        let tab = Arc::clone(&self.tab);
        std::thread::spawn(move || {
            let _ = taken.send(tab.capture_screenshot(CaptureScreenshotFormatOption::Png, None, None, true));
        });
        match picture.recv_timeout(SCREENSHOT) {
            Ok(picture) => picture.map_err(|error| format!("could not take a screenshot: {error}")),
            Err(_) => Err(format!("could not take a screenshot within {}s", SCREENSHOT.as_secs())),
        }
    }

    fn text(&mut self, selector: Option<&str>) -> Result<String, String> {
        let reply = self.call("text", &[selector.unwrap_or("body")])?;
        Ok(reply.get("value").and_then(|value| value.as_str()).unwrap_or_default().to_owned())
    }
}
