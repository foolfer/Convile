//! Turns the document model into Typst markup.
//!
//! Every paragraph becomes its own `#block` with explicit spacing, fonts and
//! line height, so Typst's defaults never leak into the result. Text goes in
//! as string literals, so nothing in the document can be read as markup.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::model::*;

/// Line height of "single" spacing and the ascent, as fractions of the font
/// size, matching what Word uses for common fonts (from their OS/2 metrics).
fn metrics(font: &str) -> (f32, f32) {
    let f = font.to_lowercase();
    let has = |k: &str| f.contains(k);
    if has("calibri") || has("carlito") {
        (1.2207, 0.952)
    } else if has("cambria") || has("caladea") {
        (1.1719, 0.950)
    } else if has("aptos") {
        (1.22, 0.94)
    } else if has("times") || has("liberation serif") || has("tinos") {
        (1.15, 0.91)
    } else if has("courier") || has("liberation mono") || has("cousine") {
        (1.1328, 0.833)
    } else if has("consolas") {
        (1.171, 0.92)
    } else if has("georgia") || has("gelasio") {
        (1.1362, 0.917)
    } else if has("verdana") {
        (1.2153, 1.005)
    } else if has("tahoma") {
        (1.207, 1.0)
    } else if has("segoe") {
        (1.3301, 1.079)
    } else if has("open sans") {
        (1.3618, 1.069)
    } else if has("roboto") {
        (1.1719, 0.928)
    } else {
        // Arial, Helvetica, Liberation Sans and most others.
        (1.15, 0.92)
    }
}

/// The font itself, then look-alikes with the same letter widths (so lines
/// and pages break in the same places), then general fallbacks.
fn font_stack(name: &str) -> Vec<String> {
    let lower = name.to_lowercase();
    let mut v: Vec<&str> = vec![name];
    let alike: &[&str] = match lower.as_str() {
        "calibri" | "calibri light" => &["Calibri", "Carlito"],
        "cambria" => &["Caladea"],
        "arial" | "helvetica" | "arial nova" => &["Arial", "Liberation Sans", "Arimo"],
        "times new roman" | "times" => &["Times New Roman", "Liberation Serif", "Tinos"],
        "courier new" | "courier" => &["Courier New", "Liberation Mono", "Cousine"],
        "aptos" | "aptos display" | "aptos narrow" => &["Aptos", "Calibri", "Carlito"],
        "georgia" => &["Georgia", "Gelasio"],
        _ => &[],
    };
    v.extend_from_slice(alike);
    let serif = ["serif", "garamond", "georgia", "times", "merriweather", "lora", "playfair", "cambria", "book", "palatino"]
        .iter()
        .any(|k| lower.contains(k))
        && !lower.contains("sans");
    let mono = ["mono", "consolas", "courier", "code", "menlo"].iter().any(|k| lower.contains(k));
    if mono {
        v.extend_from_slice(&["Consolas", "Courier New", "Liberation Mono", "DejaVu Sans Mono"]);
    } else if serif {
        v.extend_from_slice(&["Times New Roman", "Liberation Serif", "Libertinus Serif"]);
    }
    v.extend_from_slice(&["Arial", "Liberation Sans", "Segoe UI", "DejaVu Sans", "Libertinus Serif"]);
    let mut out: Vec<String> = Vec::new();
    for f in v {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(f)) {
            out.push(f.to_string());
        }
    }
    out
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' | '\r' => o.push(' '),
            '\t' => o.push(' '),
            c if (c as u32) < 0x20 => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn pt(v: f32) -> String {
    format!("{:.2}pt", v)
}

fn rgb(hex: &str) -> String {
    format!("rgb(\"#{hex}\")")
}

/// Where the paragraph sits: needed for tab stops and image sizing.
#[derive(Clone, Copy)]
struct Frame {
    /// Page x of the text column's left edge, if known (not in table cells).
    origin: Option<f32>,
    /// Available width.
    width: f32,
}

pub struct Emitter {
    out: String,
    fonts: HashMap<String, String>,
    font_defs: String,
    add_spacing: bool,
}

pub fn emit(doc: &Document) -> String {
    let mut e = Emitter { out: String::new(), fonts: HashMap::new(), font_defs: String::new(), add_spacing: doc.add_spacing };
    let mut last_page: Option<String> = None;
    for section in &doc.sections {
        let page = e.page_rule(section);
        if last_page.as_deref() != Some(&page) {
            e.out.push_str(&page);
            e.out.push('\n');
            last_page = Some(page);
        }
        let s = &section.page;
        let frame = Frame { origin: Some(s.left), width: s.width - s.left - s.right };
        let body = e.blocks(&section.blocks, frame);
        e.out.push_str(&body);
        e.out.push('\n');
    }

    let mut head = String::new();
    let mut meta = Vec::new();
    if let Some(t) = &doc.title {
        meta.push(format!("title: {}", esc(t)));
    }
    if let Some(a) = &doc.author {
        meta.push(format!("author: {}", esc(a)));
    }
    if !meta.is_empty() {
        let _ = writeln!(head, "#set document({})", meta.join(", "));
    }
    head.push_str(PREAMBLE);
    head.push_str(&e.font_defs);
    head + &e.out
}

const PREAMBLE: &str = r#"#set text(hyphenate: false, overhang: false, lang: "en")
#set par(spacing: 0pt, leading: 0pt, justify: false, first-line-indent: 0pt, hanging-indent: 0pt, linebreaks: "simple", justification-limits: (spacing: (min: 100%, max: 1000%)))
#set block(spacing: 0pt)
#set table(stroke: none, inset: 0pt)
#set footnote.entry(separator: line(length: 30%, stroke: 0.5pt), gap: 2pt, clearance: 8pt)
#show footnote.entry: it => {
  let n = numbering(it.note.numbering, ..counter(footnote).at(it.note.location()))
  show "\u{E000}": n
  it.note.body
}
#let tabto(origin, stops) = context {
  let x = here().position().x - origin
  let next = none
  for s in stops {
    if s > x + 0.5pt { next = s; break }
  }
  if next == none { next = (calc.floor(x / 36pt) + 1) * 36pt }
  h(next - x)
}
"#;

impl Emitter {
    fn font(&mut self, name: &str) -> String {
        if let Some(v) = self.fonts.get(name) {
            return v.clone();
        }
        let var = format!("f{}", self.fonts.len());
        let list: Vec<String> = font_stack(name).iter().map(|f| esc(f)).collect();
        let _ = writeln!(self.font_defs, "#let {var} = ({},)", list.join(", "));
        self.fonts.insert(name.to_string(), var.clone());
        var
    }

    fn page_rule(&mut self, s: &Section) -> String {
        let p = &s.page;
        let body_frame = Frame { origin: Some(p.left), width: p.width - p.left - p.right };
        let header = match &s.header {
            Some(b) if !b.is_empty() => format!(
                "block(height: 100%, width: 100%, align(top, pad(top: {})[{}]))",
                pt(p.header.min(p.top)),
                self.blocks(b, body_frame)
            ),
            _ => "none".into(),
        };
        let footer = match &s.footer {
            Some(b) if !b.is_empty() => format!(
                "block(height: 100%, width: 100%, align(bottom, pad(bottom: {})[{}]))",
                pt(p.footer.min(p.bottom)),
                self.blocks(b, body_frame)
            ),
            _ => "none".into(),
        };
        format!(
            "#set page(width: {}, height: {}, margin: (top: {}, bottom: {}, left: {}, right: {}), columns: {}, header: {header}, footer: {footer}, header-ascent: 0pt, footer-descent: 0pt)",
            pt(p.width),
            pt(p.height),
            pt(p.top),
            pt(p.bottom),
            pt(p.left),
            pt(p.right),
            p.columns
        )
    }

    fn blocks(&mut self, blocks: &[Block], frame: Frame) -> String {
        let mut out = String::new();
        let mut prev: Option<&Para> = None;
        for b in blocks {
            match b {
                Block::PageBreak => {
                    out.push_str("#pagebreak(weak: true)\n");
                    prev = None;
                }
                Block::Table(t) => {
                    if let Some(p) = prev {
                        let after = p.props.after.unwrap_or(0.0);
                        if after > 0.0 {
                            let _ = writeln!(out, "#v({}, weak: true)", pt(after));
                        }
                    }
                    out.push_str(&self.table(t, frame));
                    out.push('\n');
                    prev = None;
                }
                Block::Para(p) => {
                    let mut gap = p.props.before.unwrap_or(0.0);
                    if let Some(q) = prev {
                        let same_style = q.props.style == p.props.style;
                        let contextual = same_style
                            && q.props.contextual == Some(true)
                            && p.props.contextual == Some(true);
                        if contextual {
                            gap = 0.0;
                        } else {
                            let after = q.props.after.unwrap_or(0.0);
                            gap = if self.add_spacing { gap + after } else { gap.max(after) };
                        }
                    }
                    if gap > 0.0 {
                        let _ = writeln!(out, "#v({}, weak: true)", pt(gap));
                    }
                    out.push_str(&self.para(p, frame));
                    out.push('\n');
                    prev = Some(p);
                }
            }
        }
        if let Some(p) = prev {
            let after = p.props.after.unwrap_or(0.0);
            if after > 0.0 {
                let _ = writeln!(out, "#v({})", pt(after));
            }
        }
        out
    }

    fn para(&mut self, p: &Para, frame: Frame) -> String {
        let pr = &p.props;
        let size = p.mark.size.max(1.0);
        // Line height follows the largest font in the paragraph.
        let (big_font, big_size) = p
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Text(t, r) if !t.trim().is_empty() => Some((r.font.as_str(), r.size)),
                _ => None,
            })
            .fold((p.mark.font.as_str(), 0.0f32), |acc, (f, s)| if s > acc.1 { (f, s) } else { acc });
        let size = if big_size > 0.0 { big_size } else { size };
        let (single, ascent) = metrics(big_font);
        let natural = single * size;
        let leading = match pr.line.unwrap_or(LineRule::Auto(1.0)) {
            LineRule::Auto(m) => (m - 1.0) * natural,
            LineRule::Exact(x) => x - natural,
            LineRule::AtLeast(x) => (x - natural).max(0.0),
        }
        .max(-0.3 * size);

        let left = pr.ind_left.unwrap_or(0.0);
        let right = pr.ind_right.unwrap_or(0.0).max(0.0);
        let hanging = pr.hanging.unwrap_or(0.0).max(0.0);
        let first = pr.first_line.unwrap_or(0.0).max(0.0);
        let inset_left = (left - hanging).max(0.0);

        let align = match pr.align.unwrap_or_default() {
            // `start`, not `left`: Typst only applies first-line indents to
            // start-aligned paragraphs.
            Align::Left | Align::Justify => "start",
            Align::Center => "center",
            Align::Right => "right",
        };
        let justify = pr.align == Some(Align::Justify);

        let inner = Frame {
            origin: frame.origin.map(|o| o),
            width: (frame.width - inset_left - right).max(20.0),
        };

        let mut content = String::new();
        if let Some((label, run, suffix)) = &p.label {
            let l = if label == "\u{2022}" {
                // Word draws bullets from Symbol, whose dot is bigger than
                // the one in most text fonts.
                let big = Run { size: run.size * 1.7, ..run.clone() };
                // Fixed edges keep the bigger glyph from making the line taller.
                let (single, ascent) = metrics(&run.font);
                format!(
                    "text(top-edge: {}, bottom-edge: {}, baseline: {}, {})",
                    pt(ascent * run.size),
                    pt(-(single - ascent) * run.size),
                    pt(run.size * 0.12),
                    self.text(label, &big)
                )
            } else {
                self.text(label, run)
            };
            match suffix.as_str() {
                "space" => {
                    let _ = write!(content, "#{l}#{}", self.text(" ", run));
                }
                "nothing" => {
                    let _ = write!(content, "#{l}");
                }
                _ if hanging > 0.0 => {
                    let _ = write!(content, "#box(width: {})[#{l}]", pt(hanging));
                }
                _ => {
                    let _ = write!(content, "#{l}#h(6pt)");
                }
            }
        }

        // Tab stops (measured from the text column's left edge).
        let mut stops: Vec<f32> = pr
            .tabs
            .clone()
            .unwrap_or_default()
            .iter()
            .filter(|(_, k)| *k != TabKind::Clear)
            .map(|(p, _)| *p)
            .collect();
        if hanging > 0.0 && p.label.is_none() {
            stops.push(left);
        }
        stops.sort_by(|a, b| a.total_cmp(b));
        let has_end_tab = pr
            .tabs
            .as_ref()
            .is_some_and(|t| t.iter().any(|(_, k)| matches!(k, TabKind::Right | TabKind::Center)));
        let tab_count = p.inlines.iter().filter(|i| matches!(i, Inline::Tab(_))).count();
        let mut tabs_seen = 0;

        let mut visible = false;
        for (idx, i) in p.inlines.iter().enumerate() {
            match i {
                Inline::Tab(_) => {
                    tabs_seen += 1;
                    visible = true;
                    let last = tabs_seen == tab_count;
                    if has_end_tab && last {
                        content.push_str("#h(1fr)");
                    } else if let Some(o) = inner.origin {
                        let list: String = stops.iter().map(|s| format!("{}, ", pt(*s))).collect();
                        let _ = write!(content, "#tabto({}, ({list}))", pt(o));
                    } else {
                        content.push_str("#h(18pt)");
                    }
                }
                _ => {
                    let first_in_note = idx == 0;
                    let s = self.inline(i, inner, first_in_note && false);
                    if !s.is_empty() {
                        visible = true;
                        content.push_str(&s);
                    }
                }
            }
        }
        if !visible && p.label.is_none() {
            let _ = write!(content, "#hide({})", self.text("X", &p.mark));
        }

        // Word's line height includes the gap below the last line too; Typst
        // only puts leading between lines, so pad the bottom with it.
        let mut pad = [0.0f32; 4]; // top, bottom, left, right
        let mut stroke = String::new();
        if let Some(b) = &pr.borders {
            for (i, name) in ["top", "bottom", "left", "right"].iter().enumerate() {
                if let Some((border, space)) = &b[i] {
                    pad[i] = space + border.width;
                    let _ = write!(stroke, "{name}: {} + {}, ", pt(border.width), rgb(&border.color));
                }
            }
        }
        let mut opts = format!(
            "width: 100%, inset: (top: {}, left: {}, right: {}, bottom: {})",
            pt(pad[0]),
            pt(inset_left),
            pt(right),
            pt(leading.max(0.0) + pad[1])
        );
        if !stroke.is_empty() {
            // Side borders sit outside the text indent, as in Word.
            let _ = write!(opts, ", stroke: ({stroke}), outset: (left: {}, right: {})", pt(pad[2]), pt(pad[3]));
        }
        if pr.keep_next == Some(true) {
            opts.push_str(", sticky: true");
        }
        if let Some(fill) = &pr.shading {
            let _ = write!(opts, ", fill: {}", rgb(fill));
        }
        format!(
            "#block({opts})[#set par(leading: {}, justify: {justify}, first-line-indent: (amount: {}, all: true), hanging-indent: {});#set text(top-edge: {:.4}em, bottom-edge: {:.4}em);#set align({align});{content}]",
            pt(leading),
            pt(first),
            pt(if p.label.is_some() || hanging > 0.0 { hanging } else { 0.0 }),
            ascent,
            -(single - ascent),
        )
    }

    /// `text(...)` for a string with these run properties, without the `#`.
    fn text(&mut self, s: &str, r: &Run) -> String {
        let font = self.font(&r.font);
        let shown = if r.caps { s.to_uppercase() } else { s.to_string() };
        let mut t = format!("text(font: {font}, size: {}", pt(r.size));
        if r.bold {
            t.push_str(", weight: \"bold\"");
        }
        if r.italic {
            t.push_str(", style: \"italic\"");
        }
        if let Some(c) = &r.color {
            let _ = write!(t, ", fill: {}", rgb(c));
        }
        if r.spacing.abs() > 0.01 {
            let _ = write!(t, ", tracking: {}", pt(r.spacing));
        }
        if r.small_caps && !r.caps && shown.chars().any(|c| c.is_lowercase()) {
            // Most fonts have no real small caps, so draw lowercase letters
            // as smaller capitals, as Word does.
            let small = t.replacen(&format!("size: {}", pt(r.size)), &format!("size: {}", pt(r.size * 0.8)), 1);
            let mut parts = String::from("[");
            let mut chunk = String::new();
            let mut lower = None;
            let flush = |parts: &mut String, chunk: &mut String, lower: bool| {
                if !chunk.is_empty() {
                    let base = if lower { &small } else { &t };
                    let _ = write!(parts, "#{base}, {})", esc(&std::mem::take(chunk)));
                }
            };
            for c in shown.chars() {
                let is_lower = c.is_lowercase();
                if lower.is_some_and(|l| l != is_lower) {
                    flush(&mut parts, &mut chunk, lower.unwrap());
                }
                lower = Some(is_lower);
                chunk.extend(if is_lower { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] });
            }
            flush(&mut parts, &mut chunk, lower.unwrap_or(false));
            parts.push(']');
            let plain = Run { small_caps: false, ..r.clone() };
            return self.decorate(parts, &plain);
        }
        let _ = write!(t, ", {})", esc(&shown));
        self.decorate(t, r)
    }

    fn decorate(&self, mut t: String, r: &Run) -> String {
        if r.small_caps {
            t = format!("smallcaps({t})");
        }
        if r.underline {
            t = format!("underline({t})");
        }
        if r.strike {
            t = format!("strike({t})");
        }
        match r.valign {
            VAlign::Super => t = format!("super(typographic: false, {t})"),
            VAlign::Sub => t = format!("sub(typographic: false, {t})"),
            VAlign::Baseline => {}
        }
        if let Some(h) = &r.highlight {
            t = format!("highlight(fill: {}, top-edge: \"ascender\", bottom-edge: \"descender\", {t})", rgb(h));
        }
        t
    }

    fn inline(&mut self, i: &Inline, frame: Frame, _first: bool) -> String {
        match i {
            Inline::Text(s, r) => {
                if r.hidden || s.is_empty() {
                    String::new()
                } else {
                    format!("#{}", self.text(s, r))
                }
            }
            Inline::Tab(_) => "#h(18pt)".into(),
            Inline::LineBreak => "#linebreak()".into(),
            Inline::PageBreak => String::new(),
            Inline::Image { path, width, height } => {
                let (mut w, mut h) = (*width, *height);
                if w > frame.width && w > 0.0 {
                    h *= frame.width / w;
                    w = frame.width;
                }
                format!("#box(image({}, width: {}, height: {}, fit: \"stretch\"))", esc(path), pt(w), pt(h))
            }
            Inline::Link { url, content } => {
                let inner: String = content.iter().map(|c| self.inline(c, frame, false)).collect();
                if inner.is_empty() {
                    String::new()
                } else {
                    format!("#link({})[{inner}]", esc(url))
                }
            }
            Inline::Footnote(blocks) => {
                let mut blocks = blocks.clone();
                trim_note_start(&mut blocks);
                let body = self.blocks(&blocks, Frame { origin: None, width: frame.width });
                format!("#footnote[{body}]")
            }
            // Replaced by the note's number in the footnote.entry show rule.
            Inline::NoteNumber(r) => format!("#{}", self.text("\u{E000}", r)),
            Inline::PageNumber(r) => {
                let t = self.text("", r);
                format!("#{}", t.replacen("\"\")", "context counter(page).display())", 1))
            }
            Inline::PageCount(r) => {
                let t = self.text("", r);
                format!(
                    "#{}",
                    t.replacen("\"\")", "context str(counter(page).final().first()))", 1)
                )
            }
            Inline::TextBox { width, blocks } => {
                let w = if *width > 0.0 { width.min(frame.width) } else { frame.width };
                let body = self.blocks(blocks, Frame { origin: None, width: w });
                format!("#box(width: {})[{body}]", pt(w))
            }
        }
    }

    fn table(&mut self, t: &Table, frame: Frame) -> String {
        let avail = (frame.width - t.indent.max(0.0)).max(20.0);
        let ncols = t
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.colspan).sum::<usize>())
            .max()
            .unwrap_or(1)
            .max(1);
        let widths: Vec<f32> = if t.columns.len() >= ncols {
            let cols = &t.columns[..ncols];
            let total: f32 = cols.iter().sum();
            let k = if total > avail { avail / total } else { 1.0 };
            cols.iter().map(|w| w * k).collect()
        } else {
            vec![avail / ncols as f32; ncols]
        };
        let columns: Vec<String> = widths.iter().map(|w| pt(*w)).collect();
        let stroke = match &t.border {
            Some(b) => format!("{} + {}", pt(b.width), rgb(&b.color)),
            None => "none".into(),
        };
        let (mt, mr, mb, ml) = t.cell_margin;

        let mut header_cells = String::new();
        let mut body_cells = String::new();
        let header_rows = t.rows.iter().take_while(|r| r.header).count();
        for (ri, row) in t.rows.iter().enumerate() {
            let mut col = 0;
            for c in &row.cells {
                let span_w: f32 = widths[col.min(ncols - 1)..(col + c.colspan).min(ncols)].iter().sum();
                col += c.colspan;
                if c.merged_away {
                    continue;
                }
                let inner = Frame { origin: None, width: (span_w - ml - mr).max(10.0) };
                let body = self.blocks(&c.blocks, inner);
                let mut args = Vec::new();
                if c.colspan > 1 {
                    args.push(format!("colspan: {}", c.colspan));
                }
                if c.rowspan > 1 {
                    args.push(format!("rowspan: {}", c.rowspan));
                }
                if let Some(f) = &c.fill {
                    args.push(format!("fill: {}", rgb(f)));
                }
                match c.valign.as_deref() {
                    Some("center") => args.push("align: horizon".into()),
                    Some("bottom") => args.push("align: bottom".into()),
                    _ => {}
                }
                let cell = format!("table.cell({})[{body}],\n", args.join(", "));
                if ri < header_rows {
                    header_cells.push_str(&cell);
                } else {
                    body_cells.push_str(&cell);
                }
            }
        }
        let header = if header_rows > 0 && header_rows < t.rows.len() {
            format!("table.header(repeat: true,\n{header_cells}),\n")
        } else {
            body_cells = header_cells + &body_cells;
            String::new()
        };
        let align = match t.align {
            Align::Center => "center",
            Align::Right => "right",
            _ => "left",
        };
        format!(
            "#block(width: 100%, inset: (left: {}))[#align({align})[#table(columns: ({},), stroke: {stroke}, inset: (top: {}, right: {}, bottom: {}, left: {}), align: top + left,\n{header}{body_cells})]]",
            pt(t.indent.max(0.0)),
            columns.join(", "),
            pt(mt),
            pt(mr),
            pt(mb),
            pt(ml),
        )
    }
}

/// Footnote text starts with the reference mark and a space; Typst adds its
/// own number, so drop the leading space.
fn trim_note_start(blocks: &mut [Block]) {
    // The note's own number comes from its `footnoteRef` mark; add one if
    // the note has none.
    let has_number = blocks.iter().any(|b| match b {
        Block::Para(p) => p.inlines.iter().any(|i| matches!(i, Inline::NoteNumber(_))),
        _ => false,
    });
    if !has_number {
        if let Some(Block::Para(p)) = blocks.first_mut() {
            let mut run = p.mark.clone();
            run.valign = VAlign::Super;
            p.inlines.insert(0, Inline::NoteNumber(run));
            p.inlines.insert(1, Inline::Text(" ".into(), p.mark.clone()));
            return;
        }
    }
    if let Some(Block::Para(p)) = blocks.first_mut() {
        if let Some(Inline::Text(t, _)) = p.inlines.first_mut() {
            *t = t.trim_start().to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_strings() {
        assert_eq!(esc(r#"a "b" \ #c"#), r#""a \"b\" \\ #c""#);
    }

    #[test]
    fn stacks_prefer_metric_twins() {
        let s = font_stack("Calibri");
        assert_eq!(&s[..2], &["Calibri".to_string(), "Carlito".to_string()]);
        assert!(font_stack("Georgia").contains(&"Liberation Serif".to_string()));
    }
}
