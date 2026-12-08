//! Built-in DOCX → PDF: the document is read into a small model, written out
//! as Typst markup, and typeset by the embedded Typst compiler using the
//! fonts installed on the PC.

mod emit;
mod model;
mod parse;
mod xml;

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use typst::diag::{FileError, FileResult, Severity};
use typst::foundations::{Bytes, Datetime, Smart};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_kit::fonts::FontStore;
use typst_layout::PagedDocument;

static FONTS: OnceLock<FontStore> = OnceLock::new();

/// System fonts plus Typst's bundled ones. Scanning takes a moment, so the
/// app warms this up in the background at startup.
pub fn fonts() -> &'static FontStore {
    FONTS.get_or_init(|| {
        let mut store = FontStore::new();
        store.extend(typst_kit::fonts::system());
        store.extend(typst_kit::fonts::embedded());
        store
    })
}

struct DocWorld {
    library: LazyHash<Library>,
    main: FileId,
    source: Source,
    files: HashMap<FileId, Bytes>,
}

fn file_id(path: &str) -> FileId {
    let vpath = VirtualPath::new(path).expect("valid virtual path");
    RootedPath::new(VirtualRoot::Project, vpath).intern()
}

impl World for DocWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        fonts().book()
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotSource)
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files
            .get(&id)
            .cloned()
            .ok_or_else(|| FileError::NotFound(id.vpath().get_with_slash().into()))
    }
    fn font(&self, index: usize) -> Option<Font> {
        fonts().font(index)
    }
    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        None
    }
}

/// Typst markup for a document (exposed for debugging and tests).
pub fn to_typst(input: &Path) -> Result<(String, HashMap<String, Vec<u8>>), String> {
    let doc = parse::read(input)?;
    Ok((emit::emit(&doc), doc.files))
}

pub fn typst_to_pdf(markup: String, files: HashMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let main = file_id("/main.typ");
    let world = DocWorld {
        library: LazyHash::new(Library::default()),
        main,
        source: Source::new(main, markup),
        files: files.into_iter().map(|(k, v)| (file_id(&k), Bytes::new(v))).collect(),
    };
    let result = typst::compile::<PagedDocument>(&world);
    let doc = result.output.map_err(|errors| {
        let first = errors
            .iter()
            .find(|e| e.severity == Severity::Error)
            .map(|e| e.message.to_string())
            .unwrap_or_else(|| "unknown error".into());
        format!("Couldn't lay out the document ({first})")
    })?;
    let options = typst_pdf::PdfOptions { creator: Smart::Custom(Some("Convile".into())), ..Default::default() };
    typst_pdf::pdf(&doc, &options).map_err(|e| {
        let msg = e.first().map(|d| d.message.to_string()).unwrap_or_default();
        format!("Couldn't write the PDF ({msg})")
    })
}

pub fn to_pdf(input: &Path, output: &Path) -> Result<(), String> {
    let (markup, files) = to_typst(input)?;
    let pdf = typst_to_pdf(markup, files)?;
    std::fs::write(output, pdf).map_err(|e| e.to_string())
}

/// Converts every .docx in `CONVILE_DOCS` to `<dir>/out/*.pdf` (and keeps
/// the Typst markup next to it). Run by hand:
/// `CONVILE_DOCS=/path cargo test docx_samples -- --ignored --nocapture`
#[cfg(test)]
mod samples {
    #[test]
    #[ignore]
    fn docx_samples() {
        let dir = std::path::PathBuf::from(std::env::var("CONVILE_DOCS").unwrap());
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let mut failed = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("docx") {
                continue;
            }
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let started = std::time::Instant::now();
            let (markup, files) = super::to_typst(&path).unwrap();
            std::fs::write(out.join(format!("{stem}.typ")), &markup).unwrap();
            match super::typst_to_pdf(markup, files) {
                Ok(pdf) => {
                    std::fs::write(out.join(format!("{stem}.pdf")), pdf).unwrap();
                    eprintln!("ok   {stem} ({:?})", started.elapsed());
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("FAIL {stem}: {e}");
                }
            }
        }
        assert_eq!(failed, 0);
    }
}
