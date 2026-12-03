#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use ralph_core::chrome::Chrome;
use ralph_core::flow::{self, Browser, Target};
use ralph_core::video;

const PAGE: &str = r#"<!doctype html>
<html><body>
<nav><a href="/about">About us</a></nav>
<main>
  <h1>Todos</h1>
  <label for="title">Title</label> <input id="title">
  <button onclick="setTimeout(() => { const li = document.createElement('li'); li.textContent = document.getElementById('title').value; document.querySelector('ul').append(li); }, 200)">Add</button>
  <ul></ul>
</main>
<footer>served just now</footer>
</body></html>"#;

const TITLED: &str = r#"<!doctype html>
<html><head><title>Todos</title></head><body>
<input aria-label="Title"> <button onclick="document.querySelector('p').textContent = document.querySelector('input').value">Add</button>
<p></p>
</body></html>"#;

const BUSY: &str = r#"<!doctype html>
<html><body><main>Always loading</main>
<script>const poll = () => { for (let i = 0; i < 4; i++) fetch('/slow?' + Math.random()).then(i ? () => {} : poll); }; poll();</script>
</body></html>"#;

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 2048];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let body = if request.starts_with("GET /about") {
                "<html><body><main>We make lists.</main></body></html>"
            } else if request.starts_with("GET /titled") {
                TITLED
            } else if request.starts_with("GET /busy") {
                BUSY
            } else if request.starts_with("GET /slow") {
                std::thread::sleep(Duration::from_millis(300));
                "ok"
            } else {
                PAGE
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://{address}")
}

fn chrome() -> Option<Chrome> {
    let chrome = Chrome::find();
    if chrome.is_none() {
        eprintln!("skipped: Chrome is not installed");
    }
    chrome
}

#[test]
fn a_flow_is_replayed_in_headless_chrome() {
    let Some(chrome) = chrome() else { return };
    let url = serve();
    let dir = tempfile::tempdir().unwrap();
    let flow = flow::parse(
        "todos",
        r##"
[[step]]
visit = "/"
[[step]]
fill = "Title"
value = "Buy milk"
[[step]]
click = "Add"
[[step]]
wait_for = "li"
[[step]]
snapshot = "list"
selector = "ul"
[[step]]
click = "About us"
[[step]]
wait_for = "We make lists."
[[step]]
snapshot = "about"
"##,
    )
    .unwrap();
    let target = Target {
        url: Some(&url),
        dir: dir.path(),
        vars: Vec::new(),
    };

    let replay = flow::replay(&flow, &target, &chrome);

    assert_eq!(replay.failure, None);
    let texts: Vec<&str> = replay.snapshots.iter().map(|snapshot| snapshot.text.trim()).collect();
    assert_eq!(texts, ["Buy milk", "We make lists."]);
}

#[test]
fn a_recorded_flow_is_filmed_and_made_into_a_video() {
    let Some(chrome) = chrome() else { return };
    let url = serve();
    let dir = tempfile::tempdir().unwrap();
    let flow = flow::parse(
        "about",
        "[[step]]\nvisit = \"/\"\n[[step]]\nclick = \"About us\"\n[[step]]\nwait_for = \"We make lists.\"\n",
    )
    .unwrap();
    let target = Target {
        url: Some(&url),
        dir: dir.path(),
        vars: Vec::new(),
    };

    let recording = flow::record(&flow, &target, &chrome, &dir.path().join("demo"));

    assert_eq!(recording.replay.failure, None);
    assert_eq!(
        recording.screenshots.len(),
        2,
        "the wait changes nothing on the page, so it adds no picture"
    );
    let frames = recording.frames.unwrap();
    let mut filmed: Vec<_> = std::fs::read_dir(&frames).unwrap().map(|frame| frame.unwrap().path()).collect();
    filmed.sort();
    assert!(filmed.len() >= video::CLOSING_FRAMES);
    let pictures: Vec<Vec<u8>> = filmed.iter().map(|frame| std::fs::read(frame).unwrap()).collect();
    let still = pictures.chunk_by(|one, next| one == next).map(<[Vec<u8>]>::len).max().unwrap();
    assert!(
        still <= video::HELD_FRAMES + video::CLOSING_FRAMES + 1,
        "a page that is not changing is held for a moment, not filmed for as long as it sits there: {still}"
    );
    assert_eq!(
        video::assemble(&frames, &dir.path().join("out.mp4"), "no-such-encoder").unwrap(),
        None
    );
    match video::assemble(&frames, &dir.path().join("about.mp4"), video::ENCODER).unwrap() {
        Some(made) => assert_eq!(&std::fs::read(made).unwrap()[4..8], b"ftyp"),
        None => eprintln!("skipped: ffmpeg is not installed"),
    }
}

#[test]
fn a_step_that_finds_nothing_says_what_it_looked_for() {
    let Some(chrome) = chrome() else { return };
    let url = serve();
    let mut page = chrome.open().unwrap();
    page.visit(&url).unwrap();

    let picture = page.screenshot().unwrap();
    let click = page.click("Delete everything").unwrap_err();
    let wait = page.wait_for("#missing", Duration::from_millis(300)).unwrap_err();

    assert!(picture.starts_with(b"\x89PNG"));
    assert!(click.contains("Delete everything"), "{click}");
    assert!(wait.contains("#missing") && wait.contains("0.3s"), "{wait}");
}

#[test]
fn a_page_that_never_stops_loading_things_can_still_be_visited_and_left() {
    let Some(chrome) = chrome() else { return };
    let url = serve();
    let dir = tempfile::tempdir().unwrap();
    let flow = flow::parse(
        "two",
        "[[step]]\nvisit = \"/busy\"\n[[step]]\nwait_for = \"Always loading\"\n[[step]]\nvisit = \"/about\"\n[[step]]\nwait_for = \"We make lists.\"\n",
    )
    .unwrap();
    let target = Target {
        url: Some(&url),
        dir: dir.path(),
        vars: Vec::new(),
    };

    let recording = flow::record(&flow, &target, &chrome, &dir.path().join("demo"));

    assert_eq!(recording.replay.failure, None);
}

#[test]
fn a_word_that_is_also_a_tag_in_the_head_finds_what_is_on_the_page() {
    let Some(chrome) = chrome() else { return };
    let url = serve();
    let dir = tempfile::tempdir().unwrap();
    let flow = flow::parse(
        "titled",
        r##"
[[step]]
visit = "/titled"
[[step]]
fill = "Title"
value = "Call mum"
[[step]]
click = "Add"
[[step]]
wait_for = "Call mum"
"##,
    )
    .unwrap();
    let target = Target {
        url: Some(&url),
        dir: dir.path(),
        vars: Vec::new(),
    };

    let replay = flow::replay(&flow, &target, &chrome);

    assert_eq!(replay.failure, None);

    let absent = flow::parse(
        "absent",
        "[[step]]\nvisit = \"/titled\"\n[[step]]\nwait_for = \"title\"\ntimeout_secs = 1\n",
    )
    .unwrap();
    let failure = flow::replay(&absent, &target, &chrome).failure.unwrap();
    assert!(failure.message.contains("did not appear"), "{failure:?}");
}
