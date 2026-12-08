//! FFmpeg is optional. When it is installed (on PATH, via winget, Chocolatey,
//! Scoop, or next to Convile.exe), Convile also offers M4A and Opus, and reads
//! formats the built-in decoder can't (WMA, Opus, WebM, MKV, AVI, …).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use super::process::{absolute, run};

static FFMPEG: OnceLock<Option<PathBuf>> = OnceLock::new();

pub fn find() -> Option<&'static Path> {
    FFMPEG.get_or_init(locate).as_deref()
}

fn locate() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(d);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&paths));
    }
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if let Some(d) = env("LOCALAPPDATA") {
        dirs.push(d.join("Microsoft\\WinGet\\Links"));
    }
    if let Some(d) = env("ProgramData") {
        dirs.push(d.join("chocolatey\\bin"));
    }
    if let Some(d) = env("USERPROFILE") {
        dirs.push(d.join("scoop\\shims"));
    }
    dirs.push(PathBuf::from("C:\\ffmpeg\\bin"));
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

pub fn convert(input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let ffmpeg = find().ok_or("This conversion needs FFmpeg")?;
    let codec: &[&str] = match target {
        "mp3" => &["-c:a", "libmp3lame", "-b:a", "256k"],
        "m4a" => &["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"],
        // Opus only knows the standard layouts; remap e.g. "5.1(side)".
        "opus" => &[
            "-af",
            "aformat=channel_layouts=mono|stereo|5.1|7.1",
            "-c:a",
            "libopus",
            "-b:a",
            "160k",
            "-mapping_family",
            "1",
        ],
        "ogg" => &["-c:a", "libvorbis", "-q:a", "6"],
        "flac" => &["-c:a", "flac"],
        "wav" => &["-c:a", "pcm_s16le"],
        _ => return Err(format!("FFmpeg: unknown target {target}")),
    };
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(absolute(input))
        // Audio only, keeping the song info.
        .args(["-vn", "-map", "0:a:0", "-map_metadata", "0"])
        .args(codec)
        .arg(absolute(output));
    let res = run(cmd, Duration::from_secs(900));
    if res.is_err() {
        let _ = std::fs::remove_file(output);
    }
    res
}
