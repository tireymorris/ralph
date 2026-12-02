use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use headless_chrome::browser::default_executable;
use headless_chrome::protocol::cdp::Page::CaptureScreenshotFormatOption;
use headless_chrome::{Browser as Process, LaunchOptions, Tab};

use crate::flow::{Browser, Page};

const POLL: Duration = Duration::from_millis(50);
const IDLE: Duration = Duration::from_secs(60 * 60);
const WINDOW: (u32, u32) = (1280, 900);
const FINDERS: &str = include_str!("chrome.js");

pub struct Chrome {
    executable: PathBuf,
}

struct ChromePage {
    tab: Arc<Tab>,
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
        Ok(Box::new(ChromePage { tab, _process: process }))
    }
}

impl ChromePage {
    fn call(&self, function: &str, arguments: &[&str]) -> Result<serde_json::Value, String> {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|argument| serde_json::Value::from(*argument).to_string())
            .collect();
        let script = format!(
            "(() => {{ {FINDERS}\nreturn JSON.stringify({function}({})); }})()",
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

impl Page for ChromePage {
    fn visit(&mut self, url: &str) -> Result<(), String> {
        let visited = self.tab.navigate_to(url).and_then(|tab| tab.wait_until_navigated());
        visited.map(|_| ()).map_err(|error| format!("could not open {url}: {error}"))
    }

    fn click(&mut self, target: &str) -> Result<(), String> {
        self.call("click", &[target]).map(|_| ())
    }

    fn fill(&mut self, target: &str, value: &str) -> Result<(), String> {
        self.call("fill", &[target, value]).map(|_| ())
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

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        let picture = self.tab.capture_screenshot(CaptureScreenshotFormatOption::Png, None, None, true);
        picture.map_err(|error| format!("could not take a screenshot: {error}"))
    }

    fn text(&mut self, selector: Option<&str>) -> Result<String, String> {
        let reply = self.call("text", &[selector.unwrap_or("body")])?;
        Ok(reply.get("value").and_then(|value| value.as_str()).unwrap_or_default().to_owned())
    }
}
