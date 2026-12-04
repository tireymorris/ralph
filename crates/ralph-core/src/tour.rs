use std::collections::HashSet;

const FILE: &str = "diff --git ";
const HUNK: &str = "@@ ";
const STOP: &str = "## ";
const PLACED: &str = "hunks:";
const SHOWN_LINES: usize = 80;
pub const SCREEN: &str = "What changed on screen";
pub const REST: &str = "Everything else";
pub const NOTHING_DIFFERS: &str = "No recorded flow shows anything different before and after the change.";
pub const NO_FLOWS: &str = "This repository has no recorded flows, so nothing was compared on screen.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub id: String,
    pub file: String,
    pub place: String,
    pub diff: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub heading: String,
    pub prose: String,
    pub hunks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tour {
    pub stops: Vec<Stop>,
    pub hunks: Vec<Hunk>,
}

impl Tour {
    pub fn render(&self, screen: &str) -> String {
        render(&self.stops, &self.hunks, screen)
    }
}

pub fn hunks(diff: &str) -> Vec<Hunk> {
    let mut found: Vec<Hunk> = Vec::new();
    let mut file = String::new();
    let mut header = String::new();
    let mut open = false;
    let mut push = |file: &str, place: String, diff: String| {
        let id = format!("H{}", found.len() + 1);
        found.push(Hunk {
            id,
            file: file.to_owned(),
            place,
            diff,
        });
    };
    let mut body = String::new();
    let mut place = String::new();
    for line in diff.lines() {
        let starts_file = line.starts_with(FILE);
        let starts_hunk = line.starts_with(HUNK);
        if starts_file || starts_hunk {
            if open {
                push(&file, std::mem::take(&mut place), std::mem::take(&mut body));
            } else if starts_file && !header.is_empty() {
                push(&file, "the whole file".to_owned(), std::mem::take(&mut header));
            }
            open = starts_hunk;
        }
        if starts_file {
            file = line.rsplit_once(" b/").map_or(line, |(_, path)| path).to_owned();
            header.clear();
        } else if starts_hunk {
            header.clear();
            place = lines(line);
            body = format!("{line}\n");
        } else if open {
            body.push_str(line);
            body.push('\n');
        } else if !line.starts_with("index ") && !line.starts_with("--- ") && !line.starts_with("+++ ") {
            header.push_str(line);
            header.push('\n');
        }
    }
    if open {
        push(&file, place, body);
    } else if !header.is_empty() {
        push(&file, "the whole file".to_owned(), header);
    }
    found
}

fn lines(hunk: &str) -> String {
    let after = hunk.split(' ').find_map(|part| part.strip_prefix('+')).unwrap_or_default();
    let (start, count) = after.split_once(',').unwrap_or((after, "1"));
    let (start, count): (u32, u32) = (start.parse().unwrap_or(0), count.parse().unwrap_or(1));
    match count {
        0 => format!("removed at line {start}"),
        1 => format!("line {start}"),
        _ => format!("lines {start}–{}", start + count - 1),
    }
}

pub fn listing(hunks: &[Hunk]) -> String {
    let sections = hunks.iter().map(|hunk| {
        let total = hunk.diff.lines().count();
        let shown: Vec<&str> = hunk.diff.lines().take(SHOWN_LINES).collect();
        let more = if total > SHOWN_LINES {
            format!("… {} more lines\n", total - SHOWN_LINES)
        } else {
            String::new()
        };
        format!(
            "### {} `{}`, {}\n\n```diff\n{}\n{more}```",
            hunk.id,
            hunk.file,
            hunk.place,
            shown.join("\n")
        )
    });
    sections.collect::<Vec<_>>().join("\n\n")
}

pub fn parse(written: &str) -> Vec<Stop> {
    let mut stops: Vec<Stop> = Vec::new();
    for line in written.lines() {
        if let Some(heading) = line.strip_prefix(STOP) {
            stops.push(Stop {
                heading: heading.trim().to_owned(),
                prose: String::new(),
                hunks: Vec::new(),
            });
            continue;
        }
        let Some(stop) = stops.last_mut() else { continue };
        let placed = line.trim().to_lowercase().starts_with(PLACED);
        if placed {
            let ids = line.trim()[PLACED.len()..].split(|c: char| c == ',' || c.is_whitespace());
            stop.hunks
                .extend(ids.map(|id| id.trim_matches('`').to_uppercase()).filter(|id| !id.is_empty()));
        } else {
            stop.prose.push_str(line);
            stop.prose.push('\n');
        }
    }
    stops
}

pub fn unplaced(stops: &[Stop], hunks: &[Hunk]) -> Vec<String> {
    let placed = |id: &str| stops.iter().any(|stop| stop.hunks.iter().any(|placed| placed == id));
    hunks.iter().filter(|hunk| !placed(&hunk.id)).map(|hunk| hunk.id.clone()).collect()
}

pub fn render(stops: &[Stop], hunks: &[Hunk], screen: &str) -> String {
    let left = unplaced(stops, hunks);
    let rest = (!left.is_empty()).then(|| Stop {
        heading: REST.to_owned(),
        prose: "The tour did not place these changes.".to_owned(),
        hunks: left,
    });
    let mut shown: HashSet<String> = HashSet::new();
    let sections = stops.iter().chain(rest.iter()).enumerate().map(|(index, stop)| {
        let changes: Vec<String> = stop
            .hunks
            .iter()
            .filter(|id| !shown.contains(*id))
            .filter_map(|id| hunks.iter().find(|hunk| &hunk.id == id))
            .map(|hunk| format!("`{}`, {}\n\n```diff\n{}```", hunk.file, hunk.place, hunk.diff))
            .collect();
        shown.extend(stop.hunks.iter().cloned());
        format!(
            "## {}. {}\n\n{}\n\n{}",
            index + 1,
            stop.heading,
            stop.prose.trim(),
            changes.join("\n\n")
        )
    });
    let mut sections: Vec<String> = sections.map(|section| section.trim_end().to_owned()).collect();
    sections.push(format!("## {SCREEN}\n\n{screen}"));
    sections.join("\n\n")
}
