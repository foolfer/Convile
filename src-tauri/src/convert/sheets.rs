//! CSV / TSV / JSON / XLSX / XLS / ODS, converted natively.

use std::path::{Path, PathBuf};

use calamine::{open_workbook_auto, Data, Reader};
use rust_xlsxwriter::{Format, FormatBorder, Workbook};
use serde_json::{Map, Value};

use super::unique_output;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Empty,
    Text(String),
    Num(f64),
    Bool(bool),
}

pub type Table = Vec<Vec<Cell>>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn convert(input: &Path, from: &str, to: &str) -> Result<Vec<PathBuf>, String> {
    let sheets: Vec<(String, Table)> = match from {
        "csv" | "tsv" => vec![(sheet_name_from(input), read_csv(input, from == "tsv")?)],
        "json" => vec![(sheet_name_from(input), read_json(input)?)],
        _ => read_workbook(input)?,
    };
    let sheets: Vec<_> = sheets.into_iter().filter(|(_, t)| !t.is_empty()).collect();
    if sheets.is_empty() {
        return Err("The file has no data in it".into());
    }

    match to {
        "xlsx" => {
            let out = unique_output(input, "xlsx", None);
            write_xlsx(&sheets, &out)?;
            Ok(vec![out])
        }
        "csv" | "tsv" => {
            let delim = if to == "tsv" { b'\t' } else { b',' };
            let many = sheets.len() > 1;
            let mut outs = Vec::new();
            for (name, table) in &sheets {
                let suffix = format!(" - {}", safe_file_part(name));
                let out = unique_output(input, to, many.then_some(suffix.as_str()));
                write_csv(table, &out, delim)?;
                outs.push(out);
            }
            Ok(outs)
        }
        "json" => {
            let value = if sheets.len() == 1 {
                table_to_json(&sheets[0].1)
            } else {
                let mut m = Map::new();
                for (name, t) in &sheets {
                    m.insert(name.clone(), table_to_json(t));
                }
                Value::Object(m)
            };
            let out = unique_output(input, "json", None);
            let text = serde_json::to_string_pretty(&value).map_err(err)?;
            std::fs::write(&out, text).map_err(err)?;
            Ok(vec![out])
        }
        _ => Err(format!("Unknown target {to}")),
    }
}

fn sheet_name_from(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Sheet1".into())
}

fn safe_file_part(s: &str) -> String {
    s.chars()
        .map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c })
        .collect()
}

// ---------------------------------------------------------------- reading

/// Text files are usually UTF-8, but Excel on Windows still writes CSV in the
/// system "ANSI" code page (e.g. Windows-1251 for Cyrillic).
fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        let (s, _, _) = encoding_rs::UTF_16LE.decode(bytes);
        return s.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            let (s, _, _) = system_codepage().decode(bytes);
            s.into_owned()
        }
    }
}

#[cfg(windows)]
fn system_codepage() -> &'static encoding_rs::Encoding {
    let cp = unsafe { windows_sys::Win32::Globalization::GetACP() };
    codepage::to_encoding(cp as u16).unwrap_or(encoding_rs::WINDOWS_1252)
}

#[cfg(not(windows))]
fn system_codepage() -> &'static encoding_rs::Encoding {
    encoding_rs::WINDOWS_1252
}

/// Picks the separator that occurs most in the first line (outside quotes).
fn sniff_delimiter(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or("");
    let mut counts = [(b',', 0usize), (b';', 0), (b'\t', 0), (b'|', 0)];
    let mut quoted = false;
    for b in first.bytes() {
        if b == b'"' {
            quoted = !quoted;
        } else if !quoted {
            for c in counts.iter_mut() {
                if c.0 == b {
                    c.1 += 1;
                }
            }
        }
    }
    counts
        .iter()
        .max_by_key(|c| c.1)
        .filter(|c| c.1 > 0)
        .map(|c| c.0)
        .unwrap_or(b',')
}

pub fn read_csv(path: &Path, tab: bool) -> Result<Table, String> {
    let text = decode_text(&std::fs::read(path).map_err(err)?);
    parse_csv(&text, if tab { b'\t' } else { sniff_delimiter(&text) })
}

pub fn parse_csv(text: &str, delim: u8) -> Result<Table, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut table = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| format!("Couldn't read the CSV: {e}"))?;
        table.push(rec.iter().map(|f| infer(f, delim == b';')).collect());
    }
    Ok(table)
}

/// Turns CSV text into a typed cell. Things that look numeric but would lose
/// information as numbers (zip codes "01234", card numbers, "1e5") stay text.
fn infer(raw: &str, comma_decimal: bool) -> Cell {
    let s = raw.trim();
    if s.is_empty() {
        return Cell::Empty;
    }
    let digits = s.trim_start_matches(['-', '+']);
    let looks_numeric = !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit() || c == '.' || (comma_decimal && c == ','))
        && digits.chars().filter(|c| c.is_ascii_digit()).count() <= 15
        && !(digits.len() > 1 && digits.starts_with('0') && !digits[1..].starts_with(['.', ',']));
    if looks_numeric {
        let normalized = if comma_decimal { s.replace(',', ".") } else { s.to_string() };
        if normalized.matches('.').count() <= 1 {
            if let Ok(n) = normalized.parse::<f64>() {
                return Cell::Num(n);
            }
        }
    }
    Cell::Text(raw.to_string())
}

pub fn read_json(path: &Path) -> Result<Table, String> {
    let text = decode_text(&std::fs::read(path).map_err(err)?);
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("Not valid JSON: {e}"))?;
    json_to_table(&v)
}

pub fn json_to_table(v: &Value) -> Result<Table, String> {
    // Accept a bare array, or an object wrapping one (e.g. {"data": [...]}).
    let rows = match v {
        Value::Array(a) => a,
        Value::Object(o) => o
            .values()
            .find_map(|v| v.as_array())
            .ok_or("The JSON has no list of rows to turn into a table")?,
        _ => return Err("The JSON has no list of rows to turn into a table".into()),
    };

    let scalar = |v: &Value| match v {
        Value::Null => Cell::Empty,
        Value::Bool(b) => Cell::Bool(*b),
        Value::Number(n) => n.as_f64().map(Cell::Num).unwrap_or(Cell::Text(n.to_string())),
        Value::String(s) => Cell::Text(s.clone()),
        other => Cell::Text(other.to_string()),
    };

    if rows.iter().all(|r| r.is_object()) {
        let mut headers: Vec<String> = Vec::new();
        for r in rows {
            for k in r.as_object().unwrap().keys() {
                if !headers.contains(k) {
                    headers.push(k.clone());
                }
            }
        }
        let mut t = vec![headers.iter().map(|h| Cell::Text(h.clone())).collect::<Vec<_>>()];
        for r in rows {
            let o = r.as_object().unwrap();
            t.push(headers.iter().map(|h| o.get(h).map(scalar).unwrap_or(Cell::Empty)).collect());
        }
        Ok(t)
    } else {
        Ok(rows
            .iter()
            .map(|r| match r {
                Value::Array(cells) => cells.iter().map(scalar).collect(),
                other => vec![scalar(other)],
            })
            .collect())
    }
}

pub fn read_workbook(path: &Path) -> Result<Vec<(String, Table)>, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| format!("Can't open the workbook: {e}"))?;
    let mut out = Vec::new();
    for name in wb.sheet_names().to_owned() {
        let range = match wb.worksheet_range(&name) {
            Ok(r) => r,
            Err(_) => continue, // chart sheets etc.
        };
        let table: Table = range
            .rows()
            .map(|row| row.iter().map(data_to_cell).collect())
            .collect();
        out.push((name, trim_table(table)));
    }
    Ok(out)
}

fn data_to_cell(d: &Data) -> Cell {
    match d {
        Data::Empty => Cell::Empty,
        Data::Int(i) => Cell::Num(*i as f64),
        Data::Float(f) => Cell::Num(*f),
        Data::Bool(b) => Cell::Bool(*b),
        Data::String(s) => Cell::Text(s.clone()),
        Data::DateTime(dt) => match dt.as_datetime() {
            Some(t) if t.time() == chrono_midnight() => Cell::Text(t.date().to_string()),
            Some(t) => Cell::Text(t.format("%Y-%m-%d %H:%M:%S").to_string()),
            None => Cell::Num(dt.as_f64()),
        },
        Data::DateTimeIso(s) | Data::DurationIso(s) => Cell::Text(s.clone()),
        Data::Error(e) => Cell::Text(format!("#{e:?}")),
    }
}

fn chrono_midnight() -> chrono::NaiveTime {
    chrono::NaiveTime::MIN
}

/// Drops trailing empty rows and columns.
fn trim_table(mut t: Table) -> Table {
    while t.last().is_some_and(|r| r.iter().all(|c| *c == Cell::Empty)) {
        t.pop();
    }
    for row in t.iter_mut() {
        while row.last() == Some(&Cell::Empty) {
            row.pop();
        }
    }
    t
}

// ---------------------------------------------------------------- writing

fn num_to_string(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn cell_text(c: &Cell) -> String {
    match c {
        Cell::Empty => String::new(),
        Cell::Text(s) => s.clone(),
        Cell::Num(n) => num_to_string(*n),
        Cell::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
    }
}

pub fn write_csv(t: &Table, out: &Path, delim: u8) -> Result<(), String> {
    let mut buf = Vec::new();
    // A BOM makes Excel open UTF-8 CSV correctly instead of guessing.
    buf.extend_from_slice(b"\xEF\xBB\xBF");
    {
        let mut w = csv::WriterBuilder::new()
            .delimiter(delim)
            .flexible(true)
            .from_writer(&mut buf);
        for row in t {
            w.write_record(row.iter().map(cell_text)).map_err(err)?;
        }
        w.flush().map_err(err)?;
    }
    std::fs::write(out, buf).map_err(err)
}

fn sheet_title(name: &str, used: &mut Vec<String>) -> String {
    let mut base: String = name
        .chars()
        .map(|c| if "[]:*?/\\".contains(c) { '_' } else { c })
        .collect::<String>()
        .trim_matches('\'')
        .chars()
        .take(31)
        .collect();
    if base.trim().is_empty() {
        base = "Sheet".into();
    }
    let mut title = base.clone();
    let mut n = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&title)) {
        let tail = format!(" ({n})");
        title = format!("{}{tail}", base.chars().take(31 - tail.len()).collect::<String>());
        n += 1;
    }
    used.push(title.clone());
    title
}

pub fn write_xlsx(sheets: &[(String, Table)], out: &Path) -> Result<(), String> {
    let mut wb = Workbook::new();
    let header = Format::new()
        .set_bold()
        .set_background_color("#EEF2F7")
        .set_border_bottom(FormatBorder::Thin);
    let mut used = Vec::new();

    for (name, table) in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(sheet_title(name, &mut used)).map_err(err)?;
        let has_header = looks_like_header(table);

        for (r, row) in table.iter().enumerate() {
            let r32 = r as u32;
            for (c, cell) in row.iter().enumerate() {
                let c16 = c as u16;
                let res = match (cell, has_header && r == 0) {
                    (Cell::Empty, _) => Ok(&mut *ws),
                    (c, true) => ws.write_string_with_format(r32, c16, cell_text(c), &header),
                    (Cell::Text(s), _) => ws.write_string(r32, c16, s),
                    (Cell::Num(n), _) => ws.write_number(r32, c16, *n),
                    (Cell::Bool(b), _) => ws.write_boolean(r32, c16, *b),
                };
                res.map_err(err)?;
            }
        }
        if has_header {
            ws.set_freeze_panes(1, 0).map_err(err)?;
            let cols = table.iter().map(Vec::len).max().unwrap_or(1).max(1);
            ws.autofilter(0, 0, table.len().saturating_sub(1) as u32, (cols - 1) as u16)
                .map_err(err)?;
        }
        ws.autofit();
    }
    wb.save(out).map_err(|e| format!("Couldn't save the workbook: {e}"))
}

/// First row is a header if it is all non-empty, distinct text.
fn looks_like_header(t: &Table) -> bool {
    let Some(first) = t.first() else { return false };
    if t.len() < 2 || first.is_empty() {
        return false;
    }
    let mut seen = Vec::new();
    for c in first {
        match c {
            Cell::Text(s) if !s.trim().is_empty() && !seen.contains(s) => seen.push(s.clone()),
            _ => return false,
        }
    }
    true
}

fn cell_json(c: &Cell) -> Value {
    match c {
        Cell::Empty => Value::Null,
        Cell::Text(s) => Value::String(s.clone()),
        Cell::Bool(b) => Value::Bool(*b),
        Cell::Num(n) if n.fract() == 0.0 && n.abs() < 9e15 => Value::from(*n as i64),
        Cell::Num(n) => serde_json::Number::from_f64(*n).map(Value::Number).unwrap_or(Value::Null),
    }
}

pub fn table_to_json(t: &Table) -> Value {
    if looks_like_header(t) {
        let keys: Vec<String> = t[0].iter().map(cell_text).collect();
        Value::Array(
            t[1..]
                .iter()
                .map(|row| {
                    let mut m = Map::new();
                    for (i, k) in keys.iter().enumerate() {
                        m.insert(k.clone(), row.get(i).map(cell_json).unwrap_or(Value::Null));
                    }
                    Value::Object(m)
                })
                .collect(),
        )
    } else {
        Value::Array(t.iter().map(|r| Value::Array(r.iter().map(cell_json).collect())).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_types_carefully() {
        assert_eq!(infer("42", false), Cell::Num(42.0));
        assert_eq!(infer("-3.5", false), Cell::Num(-3.5));
        assert_eq!(infer("3,5", true), Cell::Num(3.5));
        assert_eq!(infer("3,5", false), Cell::Text("3,5".into()));
        assert_eq!(infer("01234", false), Cell::Text("01234".into()));
        assert_eq!(infer("0.5", false), Cell::Num(0.5));
        assert_eq!(infer("4111111111111111", false), Cell::Text("4111111111111111".into()));
        assert_eq!(infer("1.2.3", false), Cell::Text("1.2.3".into()));
        assert_eq!(infer("", false), Cell::Empty);
    }

    #[test]
    fn sniffs_semicolons() {
        assert_eq!(sniff_delimiter("a;b;\"c,d\"\n1;2;3"), b';');
        assert_eq!(sniff_delimiter("a,b\n"), b',');
    }

    #[test]
    fn csv_to_xlsx_to_csv_and_json() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("people.csv");
        std::fs::write(&src, "name,age,zip\nАня,31,01234\n\"Smith, J\",40,90210\n").unwrap();

        let x = convert(&src, "csv", "xlsx").unwrap();
        assert_eq!(x[0].file_name().unwrap(), "people.xlsx");

        let back = read_workbook(&x[0]).unwrap();
        assert_eq!(back[0].1[1][0], Cell::Text("Аня".into()));
        assert_eq!(back[0].1[1][1], Cell::Num(31.0));
        assert_eq!(back[0].1[1][2], Cell::Text("01234".into()));

        // people.csv exists, so the round trip must not overwrite it.
        let c = convert(&x[0], "xlsx", "csv").unwrap();
        assert_eq!(c[0].file_name().unwrap(), "people (2).csv");
        let text = std::fs::read_to_string(&c[0]).unwrap();
        assert!(text.contains("\"Smith, J\",40,90210"));

        let j = convert(&src, "csv", "json").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&j[0]).unwrap()).unwrap();
        assert_eq!(v[0]["name"], "Аня");
        assert_eq!(v[0]["age"], 31);
        assert_eq!(v[1]["zip"], 90210);
    }

    #[test]
    fn json_objects_to_table() {
        let v: Value = serde_json::from_str(r#"{"items":[{"a":1},{"a":2,"b":"x"}]}"#).unwrap();
        let t = json_to_table(&v).unwrap();
        assert_eq!(t[0], vec![Cell::Text("a".into()), Cell::Text("b".into())]);
        assert_eq!(t[2], vec![Cell::Num(2.0), Cell::Text("x".into())]);
    }
}
