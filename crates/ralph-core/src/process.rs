use std::path::Path;
use std::process::{Child, Command};

pub(crate) fn in_own_group(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
}

pub(crate) fn stop_group(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-TERM", "--", &format!("-{}", child.id())]).status();
    let _ = child.kill();
    let _ = child.wait();
}

pub(crate) fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

pub(crate) fn stop_strays(dirs: &[&Path]) {
    let Ok(listed) = Command::new("lsof").args(["-a", "-d", "cwd", "-F", "pn"]).output() else {
        return;
    };
    let dirs: Vec<_> = dirs.iter().filter_map(|dir| dir.canonicalize().ok()).collect();
    let own = std::process::id().to_string();
    let listed = String::from_utf8_lossy(&listed.stdout);
    let mut pid = "";
    for line in listed.lines() {
        if let Some(found) = line.strip_prefix('p') {
            pid = found;
        } else if let Some(cwd) = line.strip_prefix('n')
            && pid != own
            && dirs.iter().any(|dir| Path::new(cwd).starts_with(dir))
        {
            let _ = Command::new("kill").args(["-TERM", pid]).status();
        }
    }
}
