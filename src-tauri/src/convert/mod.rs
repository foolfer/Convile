//! Which formats convert into which, and dispatching to the right engine.

mod audio;
pub mod docx;
pub mod ffmpeg;
mod images;
pub mod office;
mod pdf;
mod process;
mod sheets;

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct Target {
    /// File extension of the result, e.g. "docx".
    pub id: String,
    /// Short label shown on the ring, e.g. "DOCX".
    pub label: String,
    /// Human description, e.g. "Word document".
    pub desc: String,
    /// What does the work, e.g. "Microsoft Word" (shown on hover).
    pub engine: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct SourceInfo {
    pub ext: String,
    pub label: String,
    pub desc: String,
    pub targets: Vec<Target>,
    /// Explains why nothing (or less than usual) is offered.
    pub note: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub outputs: Vec<String>,
    pub errors: Vec<String>,
}

/// Lower-case extension with common aliases folded together.
pub fn ext_of(path: &Path) -> String {
    let e = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match e.as_str() {
        "jpeg" | "jpe" | "jfif" => "jpg".into(),
        "tif" => "tiff".into(),
        "htm" => "html".into(),
        "oga" => "ogg".into(),
        "aif" => "aiff".into(),
        _ => e,
    }
}

pub fn describe(ext: &str) -> &'static str {
    match ext {
        "pdf" => "PDF document",
        "docx" => "Word document",
        "doc" => "Word 97–2003 document",
        "odt" => "OpenDocument text",
        "rtf" => "Rich Text",
        "txt" => "Plain text",
        "html" => "Web page",
        "xlsx" => "Excel workbook",
        "xlsm" => "Excel macro workbook",
        "xls" => "Excel 97–2003 workbook",
        "ods" => "OpenDocument sheet",
        "csv" => "Comma-separated values",
        "tsv" => "Tab-separated values",
        "json" => "JSON data",
        "pptx" => "PowerPoint presentation",
        "ppt" => "PowerPoint 97–2003",
        "odp" => "OpenDocument slides",
        "png" => "PNG image",
        "jpg" => "JPEG image",
        "webp" => "WebP image",
        "gif" => "GIF image",
        "bmp" => "Bitmap image",
        "tiff" => "TIFF image",
        "ico" => "Windows icon",
        "tga" => "Targa image",
        "qoi" => "QOI image",
        "mp3" => "MP3 audio",
        "wav" => "WAV audio",
        "flac" => "FLAC lossless audio",
        "ogg" => "Ogg Vorbis audio",
        "m4a" => "AAC audio (M4A)",
        "aac" => "AAC audio",
        "opus" => "Opus audio",
        "aiff" => "AIFF audio",
        "wma" => "Windows Media audio",
        "ape" => "Monkey's Audio",
        "wv" => "WavPack audio",
        "ac3" => "Dolby Digital audio",
        "amr" => "AMR voice recording",
        "mp4" | "m4v" => "MP4 video",
        "mov" => "QuickTime video",
        "webm" => "WebM video",
        "mkv" => "Matroska video",
        "avi" => "AVI video",
        _ => "File",
    }
}

const IMAGE_IN: &[&str] = &["png", "jpg", "webp", "gif", "bmp", "tiff", "ico", "tga", "qoi"];
const IMAGE_OUT: &[&str] = &["png", "jpg", "pdf", "webp", "ico", "gif", "bmp", "tiff"];

/// Audio the built-in decoder reads (videos: their audio track).
const AUDIO_IN: &[&str] = &["mp3", "wav", "flac", "ogg", "m4a", "aac", "aiff", "mp4", "m4v", "mov"];
/// Audio and video only FFmpeg reads.
const FFMPEG_IN: &[&str] = &["wma", "opus", "webm", "mkv", "avi", "ape", "wv", "ac3", "amr"];
/// Formats on the audio ring, in order. The last two need FFmpeg.
const AUDIO_OUT: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus"];
const AUDIO_NATIVE_OUT: &[&str] = &["mp3", "wav", "flac", "ogg"];

const DOC_IN: &[&str] = &["docx", "doc", "odt", "rtf", "txt", "html"];
const SHEET_BOOK_IN: &[&str] = &["xlsx", "xlsm", "xls", "ods"];
const SLIDES_IN: &[&str] = &["pptx", "ppt", "odp"];

enum Engine {
    /// DOCX → PDF: Microsoft Word if installed, else the built-in engine.
    Docx,
    Image,
    Audio,
    Ffmpeg,
    Sheet,
    Office(office::Kind),
}

/// Every conversion Convile knows about, in the order they appear on the ring
/// (the first one lands closest to the screen edge).
fn routes(ext: &str) -> Vec<(&'static str, Engine)> {
    use office::Kind::*;
    let mut r: Vec<(&'static str, Engine)> = Vec::new();
    let e = ext;

    if IMAGE_IN.contains(&e) {
        for t in IMAGE_OUT {
            if *t != e {
                r.push((t, Engine::Image));
            }
        }
        return r;
    }

    if AUDIO_IN.contains(&e) || FFMPEG_IN.contains(&e) {
        let native_in = AUDIO_IN.contains(&e);
        for t in AUDIO_OUT {
            if *t == e {
                continue;
            }
            let engine = if native_in && AUDIO_NATIVE_OUT.contains(t) { Engine::Audio } else { Engine::Ffmpeg };
            r.push((t, engine));
        }
        return r;
    }

    match e {
        "csv" => {
            r.push(("xlsx", Engine::Sheet));
            r.push(("json", Engine::Sheet));
            r.push(("pdf", Engine::Office(Sheet)));
            r.push(("tsv", Engine::Sheet));
        }
        "tsv" => {
            r.push(("xlsx", Engine::Sheet));
            r.push(("csv", Engine::Sheet));
            r.push(("json", Engine::Sheet));
        }
        "json" => {
            r.push(("xlsx", Engine::Sheet));
            r.push(("csv", Engine::Sheet));
        }
        _ if SHEET_BOOK_IN.contains(&e) => {
            if e != "xlsx" {
                r.push(("xlsx", Engine::Sheet));
            }
            r.push(("csv", Engine::Sheet));
            r.push(("pdf", Engine::Office(Sheet)));
            r.push(("json", Engine::Sheet));
        }
        "pdf" => {
            r.push(("docx", Engine::Office(PdfImport)));
            r.push(("txt", Engine::Office(PdfImport)));
        }
        _ if DOC_IN.contains(&e) => {
            for t in ["pdf", "docx", "odt", "rtf", "txt"] {
                if t == e {
                    continue;
                }
                let engine = if e == "docx" && t == "pdf" { Engine::Docx } else { Engine::Office(Document) };
                r.push((t, engine));
            }
        }
        _ if SLIDES_IN.contains(&e) => {
            r.push(("pdf", Engine::Office(Slides)));
            if e != "pptx" {
                r.push(("pptx", Engine::Office(Slides)));
            }
        }
        _ => {}
    }
    r
}

fn label(ext: &str) -> String {
    ext.to_uppercase()
}

pub fn source_info(path: &Path) -> SourceInfo {
    let ext = ext_of(path);
    let caps = office::caps();
    let mut targets = Vec::new();
    let mut needs_office = false;
    let mut needs_ffmpeg = false;

    for (t, engine) in routes(&ext) {
        let engine_name = match engine {
            Engine::Image => Some("Built-in".to_string()),
            Engine::Docx => Some(if caps.word { "Microsoft Word" } else { "Built-in" }.to_string()),
            Engine::Sheet => Some("Built-in".to_string()),
            Engine::Audio => Some("Built-in".to_string()),
            Engine::Ffmpeg => {
                if ffmpeg::find().is_none() {
                    needs_ffmpeg = true;
                }
                ffmpeg::find().map(|_| "FFmpeg".to_string())
            }
            Engine::Office(kind) => {
                let name = caps.engine_name(kind);
                if name.is_none() {
                    needs_office = true;
                }
                name
            }
        };
        if let Some(engine) = engine_name {
            targets.push(Target {
                id: t.to_string(),
                label: label(t),
                desc: describe(t).to_string(),
                engine,
            });
        }
    }

    let note = if ext.is_empty() {
        Some("This file has no extension".into())
    } else if targets.is_empty() && needs_ffmpeg {
        Some("Needs FFmpeg to be installed".into())
    } else if targets.is_empty() && needs_office {
        Some("Needs Microsoft Office or LibreOffice".into())
    } else if targets.is_empty() {
        Some(format!(".{ext} files can't be converted yet"))
    } else {
        None
    };

    SourceInfo {
        label: if ext.is_empty() { "FILE".into() } else { label(&ext) },
        desc: describe(&ext).to_string(),
        ext,
        targets,
        note,
    }
}

/// Converts one file, returning the file(s) written.
pub fn convert(input: &Path, target: &str) -> Result<Vec<PathBuf>, String> {
    if !input.is_file() {
        return Err(format!("{} is not a file", display_name(input)));
    }
    let ext = ext_of(input);
    let engine = routes(&ext)
        .into_iter()
        .find(|(t, _)| *t == target)
        .map(|(_, e)| e)
        .ok_or_else(|| format!("Can't convert {} to {}", label(&ext), label(target)))?;

    match engine {
        Engine::Docx => {
            let out = unique_output(input, target, None);
            if office::caps().word {
                office::convert(office::Kind::Document, input, &out, target)?;
            } else {
                docx::to_pdf(input, &out)?;
            }
            Ok(vec![out])
        }
        Engine::Image => {
            let out = unique_output(input, target, None);
            images::convert(input, &out, target)?;
            Ok(vec![out])
        }
        Engine::Sheet => sheets::convert(input, &ext, target),
        Engine::Audio => {
            let out = unique_output(input, target, None);
            match audio::convert(input, &out, target) {
                Ok(()) => Ok(vec![out]),
                // e.g. an MP4 whose audio isn't AAC: let FFmpeg try.
                Err(e) if ffmpeg::find().is_some() => {
                    ffmpeg::convert(input, &out, target).map_err(|_| e)?;
                    Ok(vec![out])
                }
                Err(e) => Err(e),
            }
        }
        Engine::Ffmpeg => {
            let out = unique_output(input, target, None);
            ffmpeg::convert(input, &out, target)?;
            Ok(vec![out])
        }
        Engine::Office(kind) => {
            let out = unique_output(input, target, None);
            office::convert(kind, input, &out, target)?;
            Ok(vec![out])
        }
    }
}

pub fn display_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// `dir/stem.ext`, or `dir/stem (2).ext` etc. if that already exists.
/// `suffix` is appended to the stem, e.g. " - Sheet1".
pub fn unique_output(input: &Path, ext: &str, suffix: Option<&str>) -> PathBuf {
    let dir = input.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "converted".into());
    let base = match suffix {
        Some(s) => format!("{stem}{s}"),
        None => stem,
    };
    let mut candidate = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_never_offer_same_format() {
        for ext in IMAGE_IN.iter().chain(AUDIO_IN).chain(FFMPEG_IN).chain(DOC_IN).chain(SHEET_BOOK_IN).chain(SLIDES_IN) {
            for (t, _) in routes(ext) {
                assert_ne!(*ext, t);
            }
        }
    }

    #[test]
    fn aliases() {
        assert_eq!(ext_of(Path::new("a/B.JPEG")), "jpg");
        assert_eq!(ext_of(Path::new("x.tif")), "tiff");
    }
}

/// Real-file check, run by hand:
/// `CONVILE_SAMPLES=/path/to/dir cargo test samples -- --ignored --nocapture`
/// Converts every file in the folder to every format the ring would offer.
#[cfg(test)]
mod sample_files {
    #[test]
    #[ignore]
    fn samples() {
        let dir = std::path::PathBuf::from(std::env::var("CONVILE_SAMPLES").unwrap());
        let mut failed = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let info = super::source_info(&path);
            for t in info.targets {
                match super::convert(&path, &t.id) {
                    Ok(outs) => eprintln!("ok   {} -> {} ({})", path.display(), outs[0].display(), t.engine),
                    Err(e) => {
                        failed += 1;
                        eprintln!("FAIL {} -> {}: {e}", path.display(), t.id)
                    }
                }
            }
        }
        assert_eq!(failed, 0);
    }
}
