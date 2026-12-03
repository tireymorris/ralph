use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const FRAMES_PER_SECOND: u32 = 10;
pub const FRAME_INTERVAL: Duration = Duration::from_millis(100);
pub const CLOSING_FRAMES: usize = 15;
pub const HELD_FRAMES: usize = 10;
pub const HELD_STRIDE: usize = 8;
const STILL_PER_MILLE: usize = 3;
pub const ENCODER: &str = "ffmpeg";

pub fn barely_differs(before: usize, after: usize) -> bool {
    before.abs_diff(after) * 1000 <= before.max(after) * STILL_PER_MILLE
}

pub fn assemble(frames: &Path, output: &Path, encoder: &str) -> Result<Option<PathBuf>, String> {
    let encoded = Command::new(encoder)
        .args(["-y", "-loglevel", "error", "-framerate", &FRAMES_PER_SECOND.to_string(), "-i"])
        .arg(frames.join("%05d.jpg"))
        .args([
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(output)
        .output();
    match encoded {
        Ok(done) if done.status.success() => Ok(Some(output.to_owned())),
        Ok(done) => Err(format!(
            "{encoder} could not make the video: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not run {encoder}: {error}")),
    }
}
