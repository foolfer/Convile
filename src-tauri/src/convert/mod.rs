//! Which formats convert into which, and dispatching to the right engine.

mod images;
pub mod office;
mod pdf;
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
        _ => "File",
    }
}

const IMAGE_IN: &[&str] = &["png", "jpg", "webp", "gif", "bmp", "tiff", "ico", "tga", "qoi"];
const IMAGE_OUT: &[&str] = &["png", "jpg", "pdf", "webp", "ico", "gif", "bmp", "tiff"];

const DOC_IN: &[&str] = &["docx", "doc", "odt", "rtf", "txt", "html"];
const SHEET_BOOK_IN: &[&str] = &["xlsx", "xlsm", "xls", "ods"];
const SLIDES_IN: &[&str] = &["pptx", "ppt", "odp"];

enum Engine {
    Image,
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
                if t != e {
                    r.push((t, Engine::Office(Document)));
                }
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

    for (t, engine) in routes(&ext) {
        let engine_name = match engine {
            Engine::Image => Some("Built-in".to_string()),
            Engine::Sheet => Some("Built-in".to_string()),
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
        Engine::Image => {
            let out = unique_output(input, target, None);
            images::convert(input, &out, target)?;
            Ok(vec![out])
        }
        Engine::Sheet => sheets::convert(input, &ext, target),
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
        for ext in IMAGE_IN.iter().chain(DOC_IN).chain(SHEET_BOOK_IN).chain(SLIDES_IN) {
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
