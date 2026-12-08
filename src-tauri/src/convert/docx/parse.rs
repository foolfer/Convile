//! Reads a .docx package into the document model.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

use super::model::*;
use super::xml::{self, El, Node};

struct Package {
    zip: zip::ZipArchive<Cursor<Vec<u8>>>,
}

impl Package {
    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let name = name.trim_start_matches('/');
        let mut f = self.zip.by_name(name).ok()?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).ok()?;
        Some(buf)
    }

    fn xml(&mut self, name: &str) -> Result<Option<El>, String> {
        match self.read(name) {
            Some(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                xml::parse(&text).map(Some)
            }
            None => Ok(None),
        }
    }

    /// Relationship id → target path inside the package (or external URL).
    fn rels(&mut self, part: &str) -> HashMap<String, (String, bool)> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let rels_path = format!("{dir}/_rels/{file}.rels");
        let mut out = HashMap::new();
        if let Ok(Some(root)) = self.xml(&rels_path) {
            for r in root.children_named("Relationship") {
                let (Some(id), Some(target)) = (r.attr("Id"), r.attr("Target")) else { continue };
                let external = r.attr("TargetMode") == Some("External");
                let resolved = if external || target.starts_with('/') {
                    target.trim_start_matches('/').to_string()
                } else {
                    normalize(&format!("{dir}/{target}"))
                };
                out.insert(id.to_string(), (resolved, external));
            }
        }
        out
    }
}

fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

pub fn read(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "This isn't a valid Word document".to_string())?;
    let mut pkg = Package { zip };

    // The main part is usually word/document.xml; the package says for sure.
    let main = pkg
        .rels("/")
        .into_values()
        .map(|(t, _)| t)
        .find(|t| t.ends_with("document.xml") || t.ends_with("document2.xml"))
        .unwrap_or_else(|| "word/document.xml".to_string());
    let doc = pkg.xml(&main)?.ok_or("This isn't a valid Word document")?;
    let rels = pkg.rels(&main);

    let by_type = |suffix: &str| {
        rels.values()
            .find(|(t, ext)| !ext && t.ends_with(suffix))
            .map(|(t, _)| t.clone())
    };
    let styles_el = match by_type("styles.xml") {
        Some(p) => pkg.xml(&p)?,
        None => None,
    };
    let theme_el = match rels.values().find(|(t, _)| t.contains("theme/")).map(|(t, _)| t.clone()) {
        Some(p) => pkg.xml(&p)?,
        None => None,
    };
    let numbering_el = match by_type("numbering.xml") {
        Some(p) => pkg.xml(&p)?,
        None => None,
    };

    let mut cx = Ctx {
        styles: Styles::parse(styles_el.as_ref(), theme_el.as_ref()),
        numbering: Numbering::parse(numbering_el.as_ref()),
        files: HashMap::new(),
        notes: HashMap::new(),
    };

    for kind in ["footnotes.xml", "endnotes.xml"] {
        if let Some(p) = by_type(kind) {
            if let Some(root) = pkg.xml(&p)? {
                let note_rels = pkg.rels(&p);
                for note in root.elems() {
                    let Some(id) = note.attr("w:id") else { continue };
                    if note.attr("w:type").is_some_and(|t| t != "normal") {
                        continue;
                    }
                    let blocks = cx.blocks(note, &mut pkg, &note_rels);
                    cx.notes.insert(format!("{kind}:{id}"), blocks);
                }
            }
        }
    }

    let body = doc.child("body").ok_or("The document has no body")?;
    let mut document = Document::default();

    // Sections: a paragraph carrying <w:sectPr> ends one; the body's own
    // <w:sectPr> describes the last.
    let mut current = Vec::new();
    let mut header: Option<Vec<Block>> = None;
    let mut footer: Option<Vec<Block>> = None;
    let finish_section = |cx: &mut Ctx,
                              pkg: &mut Package,
                              blocks: Vec<Block>,
                              sect: Option<&El>,
                              header: &mut Option<Vec<Block>>,
                              footer: &mut Option<Vec<Block>>|
     -> Section {
        let mut page = PageSetup::default();
        if let Some(s) = sect {
            if let Some(sz) = s.child("pgSz") {
                page.width = sz.attr("w:w").and_then(twips).unwrap_or(page.width);
                page.height = sz.attr("w:h").and_then(twips).unwrap_or(page.height);
            }
            if let Some(m) = s.child("pgMar") {
                let g = |k: &str, d: f32| m.attr(k).and_then(twips).map(f32::abs).unwrap_or(d);
                page.top = g("w:top", page.top);
                page.bottom = g("w:bottom", page.bottom);
                page.left = g("w:left", page.left);
                page.right = g("w:right", page.right);
                page.header = g("w:header", page.header);
                page.footer = g("w:footer", page.footer);
            }
            if let Some(c) = s.child("cols") {
                page.columns = c.attr("w:num").and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, 4);
            }
            // Headers/footers are inherited from the previous section
            // unless this one names its own.
            for (kind, slot) in [("headerReference", &mut *header), ("footerReference", &mut *footer)] {
                let reference = s
                    .children_named(kind)
                    .find(|h| h.attr("w:type").unwrap_or("default") == "default");
                if let Some(id) = reference.and_then(|h| h.attr("r:id")) {
                    if let Some((target, _)) = rels.get(id) {
                        if let Ok(Some(root)) = pkg.xml(target) {
                            let part_rels = pkg.rels(target);
                            *slot = Some(cx.blocks(&root, pkg, &part_rels));
                        }
                    }
                }
            }
        }
        Section { page, blocks, header: header.clone(), footer: footer.clone() }
    };

    for el in body.elems() {
        match el.name.as_str() {
            "sectPr" => {}
            _ => {
                let section_end = (el.name == "p")
                    .then(|| el.child("pPr").and_then(|p| p.child("sectPr")))
                    .flatten();
                current.extend(cx.block(el, &mut pkg, &rels));
                if let Some(s) = section_end {
                    let blocks = std::mem::take(&mut current);
                    let sec = finish_section(&mut cx, &mut pkg, blocks, Some(s), &mut header, &mut footer);
                    document.sections.push(sec);
                }
            }
        }
    }
    let sec = finish_section(&mut cx, &mut pkg, current, body.child("sectPr"), &mut header, &mut footer);
    document.sections.push(sec);

    if let Ok(Some(core)) = pkg.xml("docProps/core.xml") {
        let get = |n: &str| core.child(n).map(|e| e.text()).filter(|t| !t.trim().is_empty());
        document.title = get("title");
        document.author = get("creator");
    }
    // Word uses the larger of "space after" and the next "space before",
    // unless this compatibility option asks it to add them.
    if let Ok(Some(settings)) = pkg.xml("word/settings.xml") {
        document.add_spacing = settings.find("doNotUseHTMLParagraphAutoSpacing").is_some_and(|e| e.val() != Some("0") && e.val() != Some("false"));
    }
    document.files = cx.files;
    Ok(document)
}

struct Ctx {
    styles: Styles,
    numbering: Numbering,
    files: HashMap<String, Vec<u8>>,
    notes: HashMap<String, Vec<Block>>,
}

/// State of a complex field (`fldChar begin … separate … end`).
#[derive(Default)]
struct FieldState {
    depth: usize,
    instr: String,
    /// Showing the field's cached result?
    in_result: bool,
    /// Result replaced by a live value (page numbers).
    suppress: bool,
}

impl Ctx {
    /// Block-level content of a container (body, cell, header, note…).
    fn blocks(&mut self, container: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>) -> Vec<Block> {
        let mut out = Vec::new();
        for el in container.elems() {
            out.extend(self.block(el, pkg, rels));
        }
        out
    }

    fn block(&mut self, el: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>) -> Vec<Block> {
        match el.name.as_str() {
            "p" => self.paragraph(el, pkg, rels),
            "tbl" => vec![Block::Table(self.table(el, pkg, rels))],
            "sdt" => el.child("sdtContent").map(|c| self.blocks(c, pkg, rels)).unwrap_or_default(),
            "customXml" | "ins" | "smartTag" => self.blocks(el, pkg, rels),
            _ => Vec::new(),
        }
    }

    fn paragraph(&mut self, p: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>) -> Vec<Block> {
        let direct = p.child("pPr").map(ParaPr::parse).unwrap_or_default();
        let mut props = self.styles.resolve_para(&direct);

        // List items take indents from the numbering level unless the
        // paragraph sets its own.
        let mut label = None;
        if let Some((num_id, lvl)) = props.num.clone() {
            if let Some(level) = self.numbering.level(&num_id, lvl).cloned() {
                let mut with_level = self.styles.doc_ppr.clone();
                if let Some(id) = self.styles.para_style(&direct) {
                    for st in self.styles.chain(&id) {
                        with_level.merge(&st.ppr);
                    }
                }
                with_level.merge(&level.ppr);
                with_level.merge(&direct);
                with_level.style = props.style.clone();
                props = with_level;
                if let Some(text) = self.numbering.next_label(&num_id, lvl) {
                    let mut rpr = props.mark.clone();
                    rpr.merge(&level.rpr);
                    // Bullets drawn in Symbol/Wingdings are mapped to Unicode,
                    // so don't ask for those fonts.
                    if matches!(&rpr.font, Some(FontRef::Name(f)) if is_symbol_font(f)) {
                        rpr.font = None;
                    }
                    let run = self.styles.resolve_run(props.style.as_deref(), None, &rpr);
                    if !text.is_empty() {
                        label = Some((text, run, level.suffix.clone()));
                    }
                }
            }
        }

        let style = props.style.clone();
        let mark = self.styles.resolve_run(style.as_deref(), None, &props.mark);
        let mut inlines = Vec::new();
        let mut field = FieldState::default();
        self.inlines(p, pkg, rels, style.as_deref(), &mut inlines, &mut field);

        // Split at hard page breaks: Typst can't break a page inside a block.
        let mut out = Vec::new();
        if props.page_break_before == Some(true) {
            out.push(Block::PageBreak);
        }
        let mut chunk = Vec::new();
        let mut first = true;
        for i in inlines {
            if matches!(i, Inline::PageBreak) {
                out.push(Block::Para(self.make_para(&props, &mut label, &mark, std::mem::take(&mut chunk), first)));
                out.push(Block::PageBreak);
                first = false;
            } else {
                chunk.push(i);
            }
        }
        // A paragraph that only held a page break leaves no empty line.
        if first || !chunk.is_empty() {
            out.push(Block::Para(self.make_para(&props, &mut label, &mark, chunk, first)));
        }
        out
    }

    fn make_para(
        &self,
        props: &ParaPr,
        label: &mut Option<(String, Run, String)>,
        mark: &Run,
        inlines: Vec<Inline>,
        first: bool,
    ) -> Para {
        let mut props = props.clone();
        if !first {
            props.before = Some(0.0);
            props.page_break_before = None;
        }
        Para { props, label: label.take(), mark: mark.clone(), inlines }
    }

    #[allow(clippy::too_many_arguments)]
    fn inlines(
        &mut self,
        parent: &El,
        pkg: &mut Package,
        rels: &HashMap<String, (String, bool)>,
        pstyle: Option<&str>,
        out: &mut Vec<Inline>,
        field: &mut FieldState,
    ) {
        for el in parent.elems() {
            match el.name.as_str() {
                "r" => self.run(el, pkg, rels, pstyle, out, field),
                "hyperlink" => {
                    let mut content = Vec::new();
                    self.inlines(el, pkg, rels, pstyle, &mut content, field);
                    let url = el
                        .attr("r:id")
                        .and_then(|id| rels.get(id))
                        .filter(|(_, ext)| *ext)
                        .map(|(t, _)| t.clone());
                    match url {
                        Some(url) => out.push(Inline::Link { url, content }),
                        None => out.extend(content),
                    }
                }
                "fldSimple" => {
                    let instr = el.attr("w:instr").unwrap_or("").trim().to_uppercase();
                    let mut content = Vec::new();
                    self.inlines(el, pkg, rels, pstyle, &mut content, field);
                    let run = first_run(&content).unwrap_or_else(|| self.styles.resolve_run(pstyle, None, &RunPr::default()));
                    if instr.starts_with("PAGE") {
                        out.push(Inline::PageNumber(run));
                    } else if instr.starts_with("NUMPAGES") || instr.starts_with("SECTIONPAGES") {
                        out.push(Inline::PageCount(run));
                    } else {
                        out.extend(content);
                    }
                }
                "ins" | "smartTag" | "customXml" | "bdo" | "dir" => {
                    self.inlines(el, pkg, rels, pstyle, out, field)
                }
                "sdt" => {
                    if let Some(c) = el.child("sdtContent") {
                        self.inlines(c, pkg, rels, pstyle, out, field);
                    }
                }
                "oMath" | "oMathPara" => {
                    let run = self.styles.resolve_run(pstyle, None, &RunPr::default());
                    let mut text = String::new();
                    collect_named_text(el, "t", &mut text);
                    if !text.is_empty() {
                        out.push(Inline::Text(text, run));
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        r: &El,
        pkg: &mut Package,
        rels: &HashMap<String, (String, bool)>,
        pstyle: Option<&str>,
        out: &mut Vec<Inline>,
        field: &mut FieldState,
    ) {
        let direct = r.child("rPr").map(RunPr::parse).unwrap_or_default();
        let cstyle = r
            .child("rPr")
            .and_then(|p| p.child("rStyle"))
            .and_then(|s| s.val())
            .map(String::from);
        let run = self.styles.resolve_run(pstyle, cstyle.as_deref(), &direct);

        for c in r.elems() {
            match c.name.as_str() {
                "fldChar" => match c.attr("w:fldCharType") {
                    Some("begin") => {
                        field.depth += 1;
                        if field.depth == 1 {
                            field.instr.clear();
                            field.in_result = false;
                            field.suppress = false;
                        }
                    }
                    Some("separate") if field.depth == 1 => {
                        let instr = field.instr.trim().to_uppercase();
                        field.in_result = true;
                        if instr.starts_with("PAGE") {
                            out.push(Inline::PageNumber(run.clone()));
                            field.suppress = true;
                        } else if instr.starts_with("NUMPAGES") || instr.starts_with("SECTIONPAGES") {
                            out.push(Inline::PageCount(run.clone()));
                            field.suppress = true;
                        }
                    }
                    Some("end") => {
                        field.depth = field.depth.saturating_sub(1);
                        if field.depth == 0 {
                            field.in_result = false;
                            field.suppress = false;
                        }
                    }
                    _ => {}
                },
                "instrText" if field.depth > 0 && !field.in_result => field.instr.push_str(&c.text()),
                _ if field.depth > 0 && (!field.in_result || field.suppress) => {}
                _ if run.hidden => {}
                "t" => push_text(out, c.text(), &run),
                "tab" | "ptab" => out.push(Inline::Tab(run.clone())),
                "br" => match c.attr("w:type") {
                    Some("page") => out.push(Inline::PageBreak),
                    _ => out.push(Inline::LineBreak),
                },
                "cr" => out.push(Inline::LineBreak),
                "noBreakHyphen" => push_text(out, "\u{2011}".into(), &run),
                "softHyphen" => push_text(out, "\u{AD}".into(), &run),
                "sym" => {
                    let ch = c
                        .attr("w:char")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .and_then(char::from_u32)
                        .map(map_symbol);
                    if let Some(ch) = ch {
                        push_text(out, ch.to_string(), &run);
                    }
                }
                "drawing" | "pict" | "object" => self.drawing(c, pkg, rels, out),
                "footnoteRef" | "endnoteRef" => out.push(Inline::NoteNumber(run.clone())),
                "footnoteReference" | "endnoteReference" => {
                    let kind = if c.name == "footnoteReference" { "footnotes.xml" } else { "endnotes.xml" };
                    if let Some(note) = c.attr("w:id").and_then(|id| self.notes.get(&format!("{kind}:{id}"))) {
                        out.push(Inline::Footnote(note.clone()));
                    }
                }
                "AlternateContent" => {
                    if let Some(choice) = c.child("Choice") {
                        let fake = El { name: "r".into(), children: choice.children.clone(), ..Default::default() };
                        self.run(&fake, pkg, rels, pstyle, out, field);
                    }
                }
                _ => {}
            }
        }
    }

    fn drawing(&mut self, d: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>, out: &mut Vec<Inline>) {
        let (mut w, mut h) = (0.0f32, 0.0f32);
        if let Some(ext) = d.find("extent") {
            w = ext.attr("cx").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 12700.0;
            h = ext.attr("cy").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 12700.0;
        }

        // Text boxes: keep their text.
        if let Some(txbx) = d.find("txbxContent") {
            let blocks = self.blocks(txbx, pkg, rels);
            if !blocks.is_empty() {
                out.push(Inline::TextBox { width: w, blocks });
            }
            return;
        }

        let embed = d
            .find("blip")
            .and_then(|b| b.attr("r:embed"))
            .or_else(|| d.find("imagedata").and_then(|i| i.attr("r:id")));
        let Some((target, external)) = embed.and_then(|id| rels.get(id)).cloned() else { return };
        if external {
            return;
        }
        let Some(bytes) = pkg.read(&target) else { return };
        let Some((vpath, bytes, natural)) = prepare_image(&target, bytes) else { return };
        if w <= 0.0 || h <= 0.0 {
            // VML images have no DrawingML extent; use the pixel size.
            let (nw, nh) = natural;
            w = nw as f32 * 0.75;
            h = nh as f32 * 0.75;
        }
        self.files.entry(vpath.clone()).or_insert(bytes);
        out.push(Inline::Image { path: vpath, width: w, height: h });
    }

    fn table(&mut self, t: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>) -> Table {
        let id = t.child("tblPr").and_then(|p| p.child("tblStyle")).and_then(|s| s.val()).map(String::from);
        let outer = std::mem::replace(&mut self.styles.table_style, id);
        let table = self.table_inner(t, pkg, rels);
        self.styles.table_style = outer;
        table
    }

    fn table_inner(&mut self, t: &El, pkg: &mut Package, rels: &HashMap<String, (String, bool)>) -> Table {
        let tpr = t.child("tblPr");
        let style_id = tpr.and_then(|p| p.child("tblStyle")).and_then(|s| s.val());
        let mut border = tpr.and_then(|p| p.child("tblBorders")).and_then(parse_border_set);
        if border.is_none() {
            if let Some(id) = style_id {
                border = self.styles.chain(id).iter().rev().find_map(|s| s.table_borders.clone());
            }
        }
        let align = match tpr.and_then(|p| p.child("jc")).and_then(|j| j.val()) {
            Some("center") => Align::Center,
            Some("right") | Some("end") => Align::Right,
            _ => Align::Left,
        };
        let indent = tpr
            .and_then(|p| p.child("tblInd"))
            .and_then(|i| i.attr("w:w"))
            .and_then(twips)
            .unwrap_or(0.0);
        let mut margin = (0.0, 5.4, 0.0, 5.4);
        if let Some(m) = tpr.and_then(|p| p.child("tblCellMar")) {
            let g = |names: &[&str], d: f32| {
                names
                    .iter()
                    .find_map(|n| m.child(n))
                    .and_then(|e| e.attr("w:w"))
                    .and_then(twips)
                    .unwrap_or(d)
            };
            margin = (g(&["top"], 0.0), g(&["right", "end"], 5.4), g(&["bottom"], 0.0), g(&["left", "start"], 5.4));
        }

        let columns: Vec<f32> = t
            .child("tblGrid")
            .map(|g| g.children_named("gridCol").filter_map(|c| c.attr("w:w").and_then(twips)).collect())
            .unwrap_or_default();

        let mut rows = Vec::new();
        for tr in t.children_named("tr") {
            let header = tr
                .child("trPr")
                .and_then(|p| p.child("tblHeader"))
                .is_some_and(on);
            let mut cells = Vec::new();
            for tc in tr.elems().filter(|e| e.name == "tc" || e.name == "sdt") {
                let tc = if tc.name == "sdt" {
                    match tc.child("sdtContent").and_then(|c| c.child("tc")) {
                        Some(c) => c,
                        None => continue,
                    }
                } else {
                    tc
                };
                let tcpr = tc.child("tcPr");
                if border.is_none() {
                    border = tcpr.and_then(|p| p.child("tcBorders")).and_then(parse_border_set);
                }
                let colspan = tcpr
                    .and_then(|p| p.child("gridSpan"))
                    .and_then(|g| g.val())
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1usize)
                    .max(1);
                let vmerge = tcpr
                    .and_then(|p| p.child("vMerge"))
                    .map(|v| v.val() == Some("restart"));
                let fill = tcpr
                    .and_then(|p| p.child("shd"))
                    .and_then(|s| s.attr("w:fill"))
                    .filter(|f| *f != "auto" && f.len() == 6)
                    .map(|f| f.to_uppercase());
                let valign = tcpr.and_then(|p| p.child("vAlign")).and_then(|v| v.val()).map(String::from);
                cells.push(Cell {
                    blocks: self.blocks(tc, pkg, rels),
                    colspan,
                    rowspan: 1,
                    fill,
                    valign,
                    merged_away: vmerge == Some(false),
                    vmerge,
                });
            }
            rows.push(Row { cells, header });
        }
        compute_rowspans(&mut rows);

        let ncols = rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.colspan).sum::<usize>())
            .max()
            .unwrap_or(1)
            .max(1);
        let columns = if columns.len() >= ncols && columns.iter().all(|w| *w > 0.0) {
            columns
        } else {
            Vec::new() // decided at layout time from the text width
        };
        Table { columns, rows, border, align, indent, cell_margin: margin }
    }
}

/// Turns Word's vMerge markers into rowspans.
fn compute_rowspans(rows: &mut [Row]) {
    // Grid column at which each cell starts.
    let starts: Vec<Vec<usize>> = rows
        .iter()
        .map(|r| {
            let mut col = 0;
            r.cells
                .iter()
                .map(|c| {
                    let s = col;
                    col += c.colspan;
                    s
                })
                .collect()
        })
        .collect();
    for ri in 0..rows.len() {
        for ci in 0..rows[ri].cells.len() {
            if rows[ri].cells[ci].vmerge != Some(true) {
                continue;
            }
            let col = starts[ri][ci];
            let mut span = 1;
            for (rj, row) in rows.iter().enumerate().skip(ri + 1) {
                let below = starts[rj].iter().position(|s| *s == col).map(|k| &row.cells[k]);
                match below {
                    Some(c) if c.vmerge == Some(false) => span += 1,
                    _ => break,
                }
            }
            rows[ri].cells[ci].rowspan = span;
        }
    }
}

fn is_symbol_font(f: &str) -> bool {
    let f = f.to_lowercase();
    f == "symbol" || f.starts_with("wingdings") || f == "webdings"
}

fn first_run(inlines: &[Inline]) -> Option<Run> {
    inlines.iter().find_map(|i| match i {
        Inline::Text(_, r) => Some(r.clone()),
        _ => None,
    })
}

fn push_text(out: &mut Vec<Inline>, text: String, run: &Run) {
    if text.is_empty() {
        return;
    }
    if let Some(Inline::Text(prev, prev_run)) = out.last_mut() {
        if prev_run == run {
            prev.push_str(&text);
            return;
        }
    }
    out.push(Inline::Text(text, run.clone()));
}

fn collect_named_text(el: &El, name: &str, out: &mut String) {
    for c in &el.children {
        if let Node::El(e) = c {
            if e.name == name {
                out.push_str(&e.text());
            } else {
                collect_named_text(e, name, out);
            }
        }
    }
}

/// Typst reads PNG, JPEG, GIF, WebP and SVG. Other raster formats (BMP,
/// TIFF…) are re-encoded as PNG; vector EMF/WMF can't be shown.
fn prepare_image(target: &str, bytes: Vec<u8>) -> Option<(String, Vec<u8>, (u32, u32))> {
    let name = target.rsplit('/').next().unwrap_or("image");
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    if ext == "svg" {
        return Some((format!("/media/{name}"), bytes, (100, 100)));
    }
    let img = image::load_from_memory(&bytes).ok()?;
    let size = (img.width(), img.height());
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => Some((format!("/media/{name}"), bytes, size)),
        _ => {
            let mut png = Vec::new();
            img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
            let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
            Some((format!("/media/{stem}.png"), png, size))
        }
    }
}
