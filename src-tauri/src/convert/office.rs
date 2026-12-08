//! Documents, presentations and spreadsheet→PDF go through an office suite:
//! Microsoft Office (driven through COM from PowerShell) when it is installed,
//! otherwise LibreOffice in headless mode.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Word-processor documents (docx, odt, rtf, txt, html…).
    Document,
    /// PDF opened for editing (PDF → Word). Word does this well.
    PdfImport,
    /// Spreadsheets to PDF.
    Sheet,
    /// Presentations.
    Slides,
}

#[derive(Debug, Default)]
pub struct Caps {
    pub word: bool,
    pub excel: bool,
    pub powerpoint: bool,
    pub soffice: Option<PathBuf>,
}

impl Caps {
    fn ms_app(&self, kind: Kind) -> bool {
        match kind {
            Kind::Document | Kind::PdfImport => self.word,
            Kind::Sheet => self.excel,
            Kind::Slides => self.powerpoint,
        }
    }

    pub fn engine_name(&self, kind: Kind) -> Option<String> {
        if self.ms_app(kind) {
            Some(
                match kind {
                    Kind::Document | Kind::PdfImport => "Microsoft Word",
                    Kind::Sheet => "Microsoft Excel",
                    Kind::Slides => "Microsoft PowerPoint",
                }
                .into(),
            )
        } else if self.soffice.is_some() {
            Some("LibreOffice".into())
        } else {
            None
        }
    }
}

static CAPS: OnceLock<Caps> = OnceLock::new();

/// What is installed. Detected once (call early, from a background thread).
pub fn caps() -> &'static Caps {
    CAPS.get_or_init(detect)
}

#[cfg(windows)]
fn detect() -> Caps {
    use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);
    let has = |progid: &str| hkcr.open_subkey(format!("{progid}\\CLSID")).is_ok();

    let mut soffice = None;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for key in ["SOFTWARE\\LibreOffice\\UNO\\InstallPath", "SOFTWARE\\WOW6432Node\\LibreOffice\\UNO\\InstallPath"] {
        if let Ok(k) = hklm.open_subkey(key) {
            if let Ok(dir) = k.get_value::<String, _>("") {
                let p = PathBuf::from(dir).join("soffice.exe");
                if p.is_file() {
                    soffice = Some(p);
                    break;
                }
            }
        }
    }
    if soffice.is_none() {
        for base in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Ok(pf) = std::env::var(base) {
                let p = Path::new(&pf).join("LibreOffice\\program\\soffice.exe");
                if p.is_file() {
                    soffice = Some(p);
                    break;
                }
            }
        }
    }

    Caps {
        word: has("Word.Application"),
        excel: has("Excel.Application"),
        powerpoint: has("PowerPoint.Application"),
        soffice,
    }
}

#[cfg(not(windows))]
fn detect() -> Caps {
    let soffice = ["soffice", "libreoffice"].iter().find_map(|name| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join(name))
                .find(|p| p.is_file())
        })
    });
    Caps { soffice, ..Default::default() }
}

pub fn convert(kind: Kind, input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let caps = caps();
    let result = if caps.ms_app(kind) {
        microsoft(kind, input, output, target)
    } else if let Some(soffice) = &caps.soffice {
        libreoffice(soffice, kind, input, output, target)
    } else {
        Err("This conversion needs Microsoft Office or LibreOffice".into())
    };
    if result.is_ok() && !output.is_file() {
        return Err("The office app finished but didn't write a file".into());
    }
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

// ------------------------------------------------------------ Microsoft Office

const WORD_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$app = New-Object -ComObject Word.Application
try {
  $app.Visible = $false
  $app.DisplayAlerts = 0
  $doc = $app.Documents.Open([string]$env:CONVILE_IN, $false, $true, $false)
  try { $doc.SaveAs2([string]$env:CONVILE_OUT, [int]$env:CONVILE_FMT) }
  finally { $doc.Close(0) }
} finally {
  $app.Quit(0)
  [void][Runtime.InteropServices.Marshal]::ReleaseComObject($app)
}
"#;

const EXCEL_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$app = New-Object -ComObject Excel.Application
try {
  $app.Visible = $false
  $app.DisplayAlerts = $false
  $wb = $app.Workbooks.Open([string]$env:CONVILE_IN, 0, $true)
  try { $wb.ExportAsFixedFormat(0, [string]$env:CONVILE_OUT) }
  finally { $wb.Close($false) }
} finally {
  $app.Quit()
  [void][Runtime.InteropServices.Marshal]::ReleaseComObject($app)
}
"#;

const POWERPOINT_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$app = New-Object -ComObject PowerPoint.Application
try {
  $p = $app.Presentations.Open([string]$env:CONVILE_IN, -1, 0, 0)
  try { $p.SaveAs([string]$env:CONVILE_OUT, [int]$env:CONVILE_FMT) }
  finally { $p.Close() }
} finally {
  $app.Quit()
  [void][Runtime.InteropServices.Marshal]::ReleaseComObject($app)
}
"#;

fn microsoft(kind: Kind, input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let (script, fmt) = match kind {
        Kind::Document | Kind::PdfImport => (
            WORD_PS,
            match target {
                "pdf" => 17,  // wdFormatPDF
                "docx" => 16, // wdFormatDocumentDefault
                "odt" => 23,  // wdFormatOpenDocumentText
                "rtf" => 6,   // wdFormatRTF
                "txt" => 7,   // wdFormatUnicodeText
                "html" => 10, // wdFormatFilteredHTML
                _ => return Err(format!("Word can't save {target}")),
            },
        ),
        Kind::Sheet => (EXCEL_PS, 0),
        Kind::Slides => (
            POWERPOINT_PS,
            match target {
                "pdf" => 32,  // ppSaveAsPDF
                "pptx" => 24, // ppSaveAsOpenXMLPresentation
                _ => return Err(format!("PowerPoint can't save {target}")),
            },
        ),
    };

    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);

    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"])
        .arg(encoded)
        // Paths travel in environment variables: no quoting problems.
        .env("CONVILE_IN", absolute(input))
        .env("CONVILE_OUT", absolute(output))
        .env("CONVILE_FMT", fmt.to_string());
    run(cmd, Duration::from_secs(300))
}

// ------------------------------------------------------------ LibreOffice

fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file:///");
    for b in s.trim_start_matches('/').bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                url.push(b as char)
            }
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

fn libreoffice(soffice: &Path, kind: Kind, input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let filter = match target {
        "docx" => "docx:MS Word 2007 XML",
        "txt" => "txt:Text (encoded):UTF8",
        "pptx" => "pptx:Impress MS PowerPoint 2007 XML",
        other => other,
    };
    let outdir = tempfile::tempdir().map_err(|e| e.to_string())?;
    // A private profile, so a LibreOffice window the user has open doesn't
    // swallow our request.
    let profile = std::env::temp_dir().join("convile-libreoffice-profile");

    let mut cmd = Command::new(soffice);
    cmd.arg(format!("-env:UserInstallation={}", file_url(&profile)))
        .args(["--headless", "--norestore", "--nologo", "--nodefault"]);
    if kind == Kind::PdfImport {
        cmd.arg("--infilter=writer_pdf_import");
    }
    cmd.arg("--convert-to")
        .arg(filter)
        .arg("--outdir")
        .arg(outdir.path())
        .arg(absolute(input));
    run(cmd, Duration::from_secs(300))?;

    let produced = std::fs::read_dir(outdir.path())
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_file())
        .ok_or("LibreOffice couldn't convert this file")?;
    if std::fs::rename(&produced, output).is_err() {
        std::fs::copy(&produced, output).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ------------------------------------------------------------ process helper

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

fn run(mut cmd: Command, timeout: Duration) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd.spawn().map_err(|e| format!("Couldn't start the converter: {e}"))?;
    let pid = child.id();

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });

    match rx.recv_timeout(timeout) {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            Err(friendly(&stderr))
        }
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => {
            kill_tree(pid);
            Err("The conversion took too long and was stopped".into())
        }
    }
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

/// PowerShell errors are long; keep the first meaningful line.
fn friendly(stderr: &str) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("At line") && !l.starts_with('+'))
        .unwrap_or("The office app reported an error");
    let line = line.trim_start_matches("Exception calling").trim();
    let mut s: String = line.chars().take(180).collect();
    if line.chars().count() > 180 {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls() {
        assert_eq!(
            file_url(Path::new("C:\\Users\\Ann Lee\\tmp")),
            "file:///C:/Users/Ann%20Lee/tmp"
        );
    }
}
