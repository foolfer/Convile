//! The document model, plus Word's style inheritance and list numbering.
//! All lengths are in points.

use std::collections::HashMap;

use super::xml::{El, Node};

pub fn twips(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().map(|t| t / 20.0)
}

pub fn on(el: &El) -> bool {
    !matches!(el.val(), Some("0") | Some("false") | Some("off") | Some("none"))
}

// ------------------------------------------------------------ text properties

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum VAlign {
    #[default]
    Baseline,
    Super,
    Sub,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FontRef {
    Name(String),
    Major,
    Minor,
}

/// Run (character) properties as written in the XML: `None` = inherit.
#[derive(Clone, Debug, Default)]
pub struct RunPr {
    pub font: Option<FontRef>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub valign: Option<VAlign>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub hidden: Option<bool>,
    pub spacing: Option<f32>,
}

impl RunPr {
    pub fn merge(&mut self, o: &RunPr) {
        macro_rules! m {
            ($($f:ident),*) => { $( if o.$f.is_some() { self.$f = o.$f.clone(); } )* };
        }
        m!(font, size, bold, italic, underline, strike, color, highlight, valign, caps, small_caps, hidden, spacing);
    }

    pub fn parse(rpr: &El) -> RunPr {
        let mut p = RunPr::default();
        for e in rpr.elems() {
            match e.name.as_str() {
                "rFonts" => {
                    if let Some(f) = e.attr("w:ascii").or_else(|| e.attr("w:hAnsi")) {
                        p.font = Some(FontRef::Name(f.to_string()));
                    } else if let Some(t) = e.attr("w:asciiTheme").or_else(|| e.attr("w:hAnsiTheme")) {
                        p.font = Some(if t.starts_with("major") { FontRef::Major } else { FontRef::Minor });
                    }
                }
                "sz" => p.size = e.val().and_then(|v| v.parse::<f32>().ok()).map(|v| v / 2.0),
                "b" => p.bold = Some(on(e)),
                "i" => p.italic = Some(on(e)),
                "u" => p.underline = Some(!matches!(e.val(), Some("none") | Some("0"))),
                "strike" | "dstrike" => p.strike = Some(on(e)),
                "color" => {
                    p.color = e
                        .val()
                        .filter(|v| *v != "auto" && v.len() == 6)
                        .map(|v| v.to_uppercase());
                }
                "highlight" => p.highlight = e.val().and_then(highlight_hex).map(String::from),
                "shd" => {
                    if let Some(f) = e.attr("w:fill").filter(|f| *f != "auto" && f.len() == 6) {
                        if !f.eq_ignore_ascii_case("FFFFFF") {
                            p.highlight = Some(f.to_uppercase());
                        }
                    }
                }
                "vertAlign" => {
                    p.valign = Some(match e.val() {
                        Some("superscript") => VAlign::Super,
                        Some("subscript") => VAlign::Sub,
                        _ => VAlign::Baseline,
                    })
                }
                "caps" => p.caps = Some(on(e)),
                "smallCaps" => p.small_caps = Some(on(e)),
                "vanish" | "specVanish" => p.hidden = Some(on(e)),
                "spacing" => p.spacing = e.val().and_then(twips),
                _ => {}
            }
        }
        p
    }
}

fn highlight_hex(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        _ => return None,
    })
}

/// Fully resolved run properties.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub valign: VAlign,
    pub caps: bool,
    pub small_caps: bool,
    pub hidden: bool,
    pub spacing: f32,
}

// ------------------------------------------------------------ paragraph properties

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineRule {
    /// A multiple of single spacing (1.0, 1.15, 2.0…).
    Auto(f32),
    Exact(f32),
    AtLeast(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
    Clear,
}

#[derive(Clone, Debug, Default)]
pub struct ParaPr {
    pub style: Option<String>,
    pub align: Option<Align>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub line: Option<LineRule>,
    pub ind_left: Option<f32>,
    pub ind_right: Option<f32>,
    pub first_line: Option<f32>,
    pub hanging: Option<f32>,
    pub num: Option<(String, usize)>,
    pub keep_next: Option<bool>,
    pub page_break_before: Option<bool>,
    pub contextual: Option<bool>,
    pub tabs: Option<Vec<(f32, TabKind)>>,
    pub shading: Option<String>,
    /// Paragraph borders (top, bottom, left, right), each with its gap to
    /// the text in points.
    pub borders: Option<[Option<(Border, f32)>; 4]>,
    /// Properties of the paragraph mark (used for empty paragraphs).
    pub mark: RunPr,
}

impl ParaPr {
    pub fn merge(&mut self, o: &ParaPr) {
        macro_rules! m {
            ($($f:ident),*) => { $( if o.$f.is_some() { self.$f = o.$f.clone(); } )* };
        }
        m!(style, align, before, after, line, ind_left, ind_right, num, keep_next, page_break_before, contextual, shading, borders);
        // First-line and hanging indents replace each other.
        if o.first_line.is_some() || o.hanging.is_some() {
            self.first_line = o.first_line;
            self.hanging = o.hanging;
        }
        if let Some(t) = &o.tabs {
            let mut tabs = self.tabs.clone().unwrap_or_default();
            for (pos, kind) in t {
                tabs.retain(|(p, _)| (p - pos).abs() > 0.5);
                if *kind != TabKind::Clear {
                    tabs.push((*pos, *kind));
                }
            }
            tabs.sort_by(|a, b| a.0.total_cmp(&b.0));
            self.tabs = Some(tabs);
        }
        self.mark.merge(&o.mark);
    }

    pub fn parse(ppr: &El) -> ParaPr {
        let mut p = ParaPr::default();
        for e in ppr.elems() {
            match e.name.as_str() {
                "pStyle" => p.style = e.val().map(String::from),
                "jc" => {
                    p.align = Some(match e.val() {
                        Some("center") => Align::Center,
                        Some("right") | Some("end") => Align::Right,
                        Some("both") | Some("distribute") => Align::Justify,
                        _ => Align::Left,
                    })
                }
                "spacing" => {
                    if e.attr("w:beforeAutospacing").is_some_and(|v| v == "1" || v == "true") {
                        p.before = Some(14.0);
                    } else if let Some(v) = e.attr("w:before").and_then(twips) {
                        p.before = Some(v);
                    }
                    if e.attr("w:afterAutospacing").is_some_and(|v| v == "1" || v == "true") {
                        p.after = Some(14.0);
                    } else if let Some(v) = e.attr("w:after").and_then(twips) {
                        p.after = Some(v);
                    }
                    if let Some(l) = e.attr("w:line").and_then(|v| v.parse::<f32>().ok()) {
                        p.line = Some(match e.attr("w:lineRule") {
                            Some("exact") => LineRule::Exact(l / 20.0),
                            Some("atLeast") => LineRule::AtLeast(l / 20.0),
                            _ => LineRule::Auto(l / 240.0),
                        });
                    }
                }
                "ind" => {
                    p.ind_left = e.attr("w:left").or_else(|| e.attr("w:start")).and_then(twips).or(p.ind_left);
                    p.ind_right = e.attr("w:right").or_else(|| e.attr("w:end")).and_then(twips).or(p.ind_right);
                    if let Some(v) = e.attr("w:hanging").and_then(twips) {
                        p.hanging = Some(v);
                        p.first_line = Some(0.0);
                    } else if let Some(v) = e.attr("w:firstLine").and_then(twips) {
                        p.first_line = Some(v);
                        p.hanging = Some(0.0);
                    }
                }
                "numPr" => {
                    let id = e.child("numId").and_then(|n| n.val()).map(String::from);
                    let lvl = e
                        .child("ilvl")
                        .and_then(|n| n.val())
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if let Some(id) = id {
                        p.num = Some((id, lvl));
                    }
                }
                "keepNext" => p.keep_next = Some(on(e)),
                "pageBreakBefore" => p.page_break_before = Some(on(e)),
                "contextualSpacing" => p.contextual = Some(on(e)),
                "pBdr" => {
                    let side = |names: &[&str]| {
                        let b = names.iter().find_map(|n| e.child(n))?;
                        let space = b.attr("w:space").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                        let wrap = El { children: vec![Node::El(b.clone())], ..El::default() };
                        Some((parse_border_set(&wrap)?, space))
                    };
                    p.borders = Some([
                        side(&["top"]),
                        side(&["bottom"]),
                        side(&["left", "start"]),
                        side(&["right", "end"]),
                    ]);
                }
                "shd" => {
                    p.shading = e
                        .attr("w:fill")
                        .filter(|f| *f != "auto" && f.len() == 6)
                        .map(|f| f.to_uppercase())
                }
                "tabs" => {
                    let tabs = e
                        .children_named("tab")
                        .filter_map(|t| {
                            let pos = t.attr("w:pos").and_then(twips)?;
                            let kind = match t.val() {
                                Some("center") => TabKind::Center,
                                Some("right") | Some("end") => TabKind::Right,
                                Some("decimal") => TabKind::Decimal,
                                Some("clear") => TabKind::Clear,
                                _ => TabKind::Left,
                            };
                            Some((pos, kind))
                        })
                        .collect();
                    p.tabs = Some(tabs);
                }
                "rPr" => p.mark = RunPr::parse(e),
                _ => {}
            }
        }
        p
    }
}

// ------------------------------------------------------------ styles

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub based_on: Option<String>,
    pub ppr: ParaPr,
    pub rpr: RunPr,
    /// Table styles: whether they draw cell borders.
    pub table_borders: Option<Border>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: String,
}

#[derive(Debug, Default)]
pub struct Styles {
    pub styles: HashMap<String, Style>,
    pub default_para: Option<String>,
    pub default_char: Option<String>,
    pub doc_rpr: RunPr,
    pub doc_ppr: ParaPr,
    pub major_font: Option<String>,
    pub minor_font: Option<String>,
    /// Style of the table being read, whose paragraph and run properties
    /// apply to the text in its cells.
    pub table_style: Option<String>,
}

pub fn parse_border_set(el: &El) -> Option<Border> {
    // Any visible edge (inside edges count) means the table has a grid.
    let mut found = None;
    for e in el.elems() {
        let v = e.val().unwrap_or("nil");
        if v == "nil" || v == "none" {
            continue;
        }
        let width = e
            .attr("w:sz")
            .and_then(|s| s.parse::<f32>().ok())
            .map(|s| (s / 8.0).max(0.25))
            .unwrap_or(0.5);
        let color = e
            .attr("w:color")
            .filter(|c| *c != "auto" && c.len() == 6)
            .unwrap_or("000000")
            .to_uppercase();
        found = Some(Border { width, color });
    }
    found
}

impl Styles {
    pub fn parse(styles: Option<&El>, theme: Option<&El>) -> Styles {
        let mut s = Styles::default();
        if let Some(theme) = theme {
            let font = |kind: &str| {
                theme
                    .find(kind)
                    .and_then(|f| f.child("latin"))
                    .and_then(|l| l.attr("typeface"))
                    .filter(|t| !t.is_empty())
                    .map(String::from)
            };
            s.major_font = font("majorFont");
            s.minor_font = font("minorFont");
        }
        let Some(root) = styles else { return s };

        if let Some(dd) = root.child("docDefaults") {
            if let Some(r) = dd.child("rPrDefault").and_then(|r| r.child("rPr")) {
                s.doc_rpr = RunPr::parse(r);
            }
            if let Some(p) = dd.child("pPrDefault").and_then(|p| p.child("pPr")) {
                s.doc_ppr = ParaPr::parse(p);
            }
        }
        for st in root.children_named("style") {
            let Some(id) = st.attr("w:styleId") else { continue };
            let kind = st.attr("w:type").unwrap_or("paragraph");
            let is_default = matches!(st.attr("w:default"), Some("1") | Some("true"));
            if is_default && kind == "paragraph" {
                s.default_para = Some(id.to_string());
            }
            if is_default && kind == "character" {
                s.default_char = Some(id.to_string());
            }
            let style = Style {
                based_on: st.child("basedOn").and_then(|b| b.val()).map(String::from),
                ppr: st.child("pPr").map(ParaPr::parse).unwrap_or_default(),
                rpr: st.child("rPr").map(RunPr::parse).unwrap_or_default(),
                table_borders: st
                    .child("tblPr")
                    .and_then(|t| t.child("tblBorders"))
                    .and_then(parse_border_set),
            };
            s.styles.insert(id.to_string(), style);
        }
        s
    }

    /// The style and its ancestors, root first.
    pub fn chain(&self, id: &str) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut cur = Some(id.to_string());
        while let Some(c) = cur {
            if out.len() > 20 {
                break; // a cycle
            }
            match self.styles.get(&c) {
                Some(st) => {
                    out.push(st);
                    cur = st.based_on.clone();
                }
                None => break,
            }
        }
        out.reverse();
        out
    }

    pub fn para_style(&self, ppr: &ParaPr) -> Option<String> {
        ppr.style.clone().or_else(|| self.default_para.clone())
    }

    /// Effective paragraph properties: defaults ← style chain ← direct.
    pub fn resolve_para(&self, direct: &ParaPr) -> ParaPr {
        let mut p = self.doc_ppr.clone();
        let id = self.para_style(direct);
        // A table style beats the default paragraph style, not other ones.
        let table_wins = id == self.default_para;
        let table: Vec<&Style> = self.table_style.as_deref().map(|t| self.chain(t)).unwrap_or_default();
        if !table_wins {
            table.iter().for_each(|st| p.merge(&st.ppr));
        }
        if let Some(id) = id {
            for st in self.chain(&id) {
                p.merge(&st.ppr);
            }
            p.style = Some(id);
        }
        if table_wins {
            table.iter().for_each(|st| p.merge(&st.ppr));
        }
        p.merge(direct);
        p
    }

    /// Effective run properties for a run inside a paragraph of `para_style`.
    pub fn resolve_run(&self, para_style: Option<&str>, char_style: Option<&str>, direct: &RunPr) -> Run {
        let mut r = self.doc_rpr.clone();
        let table_wins = para_style.is_none() || para_style == self.default_para.as_deref();
        let table: Vec<&Style> = self.table_style.as_deref().map(|t| self.chain(t)).unwrap_or_default();
        if !table_wins {
            table.iter().for_each(|st| r.merge(&st.rpr));
        }
        if let Some(id) = para_style {
            for st in self.chain(id) {
                r.merge(&st.rpr);
            }
        }
        if table_wins {
            table.iter().for_each(|st| r.merge(&st.rpr));
        }
        if let Some(id) = char_style {
            for st in self.chain(id) {
                r.merge(&st.rpr);
            }
        }
        r.merge(direct);
        self.finish(&r)
    }

    pub fn finish(&self, r: &RunPr) -> Run {
        let font = match &r.font {
            Some(FontRef::Name(n)) => n.clone(),
            Some(FontRef::Major) => self.major_font.clone().unwrap_or_else(|| "Calibri Light".into()),
            Some(FontRef::Minor) | None => self.minor_font.clone().unwrap_or_else(|| {
                if r.font.is_none() && self.minor_font.is_none() {
                    "Times New Roman".into()
                } else {
                    "Calibri".into()
                }
            }),
        };
        Run {
            font,
            size: r.size.unwrap_or(10.0),
            bold: r.bold.unwrap_or(false),
            italic: r.italic.unwrap_or(false),
            underline: r.underline.unwrap_or(false),
            strike: r.strike.unwrap_or(false),
            color: r.color.clone(),
            highlight: r.highlight.clone(),
            valign: r.valign.unwrap_or_default(),
            caps: r.caps.unwrap_or(false),
            small_caps: r.small_caps.unwrap_or(false),
            hidden: r.hidden.unwrap_or(false),
            spacing: r.spacing.unwrap_or(0.0),
        }
    }
}

// ------------------------------------------------------------ numbering

#[derive(Clone, Debug, Default)]
pub struct Level {
    pub fmt: String,
    pub text: String,
    pub start: u32,
    pub ppr: ParaPr,
    pub rpr: RunPr,
    /// What follows the label: "tab" (default), "space" or "nothing".
    pub suffix: String,
}

#[derive(Debug, Default)]
pub struct Numbering {
    abstracts: HashMap<String, Vec<Level>>,
    /// numId → (abstractNumId, level start overrides)
    nums: HashMap<String, (String, HashMap<usize, u32>)>,
    counters: HashMap<String, [u32; 9]>,
}

impl Numbering {
    pub fn parse(root: Option<&El>) -> Numbering {
        let mut n = Numbering::default();
        let Some(root) = root else { return n };
        for a in root.children_named("abstractNum") {
            let Some(id) = a.attr("w:abstractNumId") else { continue };
            let mut levels = vec![Level::default(); 9];
            for l in a.children_named("lvl") {
                let Some(i) = l.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < 9) else {
                    continue;
                };
                levels[i] = Level {
                    fmt: l.child("numFmt").and_then(|f| f.val()).unwrap_or("decimal").to_string(),
                    text: l.child("lvlText").and_then(|f| f.val()).unwrap_or("").to_string(),
                    start: l.child("start").and_then(|f| f.val()).and_then(|v| v.parse().ok()).unwrap_or(1),
                    ppr: l.child("pPr").map(ParaPr::parse).unwrap_or_default(),
                    rpr: l.child("rPr").map(RunPr::parse).unwrap_or_default(),
                    suffix: l.child("suff").and_then(|f| f.val()).unwrap_or("tab").to_string(),
                };
            }
            n.abstracts.insert(id.to_string(), levels);
        }
        for num in root.children_named("num") {
            let Some(id) = num.attr("w:numId") else { continue };
            let Some(abs) = num.child("abstractNumId").and_then(|a| a.val()) else { continue };
            let mut overrides = HashMap::new();
            for o in num.children_named("lvlOverride") {
                if let (Some(i), Some(s)) = (
                    o.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok()),
                    o.child("startOverride").and_then(|s| s.val()).and_then(|v| v.parse::<u32>().ok()),
                ) {
                    overrides.insert(i, s);
                }
            }
            n.nums.insert(id.to_string(), (abs.to_string(), overrides));
        }
        n
    }

    pub fn level(&self, num_id: &str, lvl: usize) -> Option<&Level> {
        let (abs, _) = self.nums.get(num_id)?;
        self.abstracts.get(abs)?.get(lvl)
    }

    /// Advances the counter for this list item and returns its label.
    pub fn next_label(&mut self, num_id: &str, lvl: usize) -> Option<String> {
        if num_id == "0" {
            return None;
        }
        let (abs, overrides) = self.nums.get(num_id)?.clone();
        let levels = self.abstracts.get(&abs)?.clone();
        let level = levels.get(lvl)?;
        let start_of = |i: usize| overrides.get(&i).copied().unwrap_or(levels[i].start);

        let counters = self.counters.entry(num_id.to_string()).or_insert([0; 9]);
        if counters[lvl] == 0 {
            counters[lvl] = start_of(lvl);
        } else {
            counters[lvl] += 1;
        }
        for (i, c) in counters.iter_mut().enumerate().skip(lvl + 1) {
            *c = 0;
            let _ = i;
        }

        if level.fmt == "none" {
            return Some(String::new());
        }
        if level.fmt == "bullet" {
            return Some(bullet_char(&level.text));
        }
        let mut label = level.text.clone();
        for i in 0..=lvl {
            let value = if counters[i] == 0 { start_of(i) } else { counters[i] };
            let fmt = if level.fmt == "decimal" && i != lvl { "decimal" } else { levels[i].fmt.as_str() };
            label = label.replace(&format!("%{}", i + 1), &format_number(value, fmt));
        }
        Some(label)
    }
}

/// List bullets are often private-use characters from the Symbol or
/// Wingdings fonts; map them to real Unicode.
pub fn bullet_char(text: &str) -> String {
    let c = text.chars().next().unwrap_or('•');
    map_symbol(c).to_string()
}

pub fn map_symbol(c: char) -> char {
    let code = c as u32;
    let low = if (0xF000..=0xF0FF).contains(&code) { code - 0xF000 } else { code };
    if code < 0xF000 && c != 'o' && c != '§' {
        return c;
    }
    match low {
        0xB7 => '•',
        0xA7 => '▪',
        0xA8 => '◆',
        0xD8 => '➢',
        0xFC => '✓',
        0x76 => '❖',
        0x6C => '●',
        0x6E => '■',
        0x71 => '❑',
        0x6F => '◦', // 'o' in Courier New
        0xD7 => '×',
        _ => '•',
    }
}

pub fn format_number(n: u32, fmt: &str) -> String {
    match fmt {
        "lowerLetter" => letters(n).to_lowercase(),
        "upperLetter" => letters(n),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "decimalZero" => format!("{n:02}"),
        "ordinal" => format!("{n}."),
        _ => n.to_string(),
    }
}

fn letters(n: u32) -> String {
    // Word repeats the letter: a … z, aa … zz.
    if n == 0 {
        return String::new();
    }
    let c = (b'A' + ((n - 1) % 26) as u8) as char;
    std::iter::repeat_n(c, ((n - 1) / 26 + 1) as usize).collect()
}

fn roman(mut n: u32) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

// ------------------------------------------------------------ content model

#[derive(Clone, Debug)]
pub struct PageSetup {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    pub header: f32,
    pub footer: f32,
    pub columns: usize,
}

impl Default for PageSetup {
    fn default() -> Self {
        // US Letter, 1" margins: Word's default.
        PageSetup {
            width: 612.0,
            height: 792.0,
            top: 72.0,
            right: 72.0,
            bottom: 72.0,
            left: 72.0,
            header: 36.0,
            footer: 36.0,
            columns: 1,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Inline {
    Text(String, Run),
    Tab(Run),
    LineBreak,
    PageBreak,
    Image { path: String, width: f32, height: f32 },
    Link { url: String, content: Vec<Inline> },
    Footnote(Vec<Block>),
    PageNumber(Run),
    /// A footnote's own number, inside the footnote text.
    NoteNumber(Run),
    PageCount(Run),
    TextBox { width: f32, blocks: Vec<Block> },
}

#[derive(Clone, Debug)]
pub struct Para {
    pub props: ParaPr,
    pub label: Option<(String, Run, String)>,
    pub mark: Run,
    pub inlines: Vec<Inline>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub colspan: usize,
    pub rowspan: usize,
    pub fill: Option<String>,
    pub valign: Option<String>,
    /// Covered by a vertically merged cell above.
    pub merged_away: bool,
    pub vmerge: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub header: bool,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub columns: Vec<f32>,
    pub rows: Vec<Row>,
    pub border: Option<Border>,
    pub align: Align,
    pub indent: f32,
    pub cell_margin: (f32, f32, f32, f32),
}

#[derive(Clone, Debug)]
pub enum Block {
    Para(Para),
    Table(Table),
    PageBreak,
}

#[derive(Clone, Debug, Default)]
pub struct Section {
    pub page: PageSetup,
    pub blocks: Vec<Block>,
    pub header: Option<Vec<Block>>,
    pub footer: Option<Vec<Block>>,
}

#[derive(Debug, Default)]
pub struct Document {
    pub title: Option<String>,
    pub author: Option<String>,
    pub sections: Vec<Section>,
    /// Space between paragraphs is after + before (else the larger one).
    pub add_spacing: bool,
    /// Image files used, by virtual path ("/media/image1.png").
    pub files: HashMap<String, Vec<u8>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(format_number(4, "lowerRoman"), "iv");
        assert_eq!(format_number(28, "upperLetter"), "BB");
        assert_eq!(format_number(3, "decimalZero"), "03");
        assert_eq!(bullet_char("\u{F0B7}"), "•");
        assert_eq!(bullet_char("o"), "◦");
        assert_eq!(bullet_char("–"), "–");
    }
}
