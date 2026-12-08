# Convile

Drag a file to the right edge of the screen. A ring of formats opens. Drop the file on the one you want. The converted file appears next to the original.

Convile is a small Windows tray app built with [Tauri 2](https://tauri.app) (Rust + a web UI).

## How it works

1. **Edge sensor.** While idle, Convile has no window on screen at all. A background thread checks the mouse about 60 times a second. When a drag that began elsewhere reaches the right edge of the rightmost monitor, Convile shows a transparent panel under the cursor.
2. **Ring.** Windows tells the panel which files are being dragged. The ring shows only the formats those files can be converted to. The most likely choice sits closest to the edge.
3. **Drop.** Dropping on a slice converts the file. A card then offers **Open** and **Show in folder**. Dropping anywhere else cancels.

Existing files are never overwritten: a second conversion of `report.pdf` produces `report (2).docx`.

Clicks that start at the screen edge, such as on a scrollbar, never open the panel. Only drags that start away from the edge do.

## What converts to what

| From | To | Engine |
|---|---|---|
| PNG, JPG, WEBP, GIF, BMP, TIFF, ICO, TGA, QOI | PNG, JPG, PDF, WEBP, ICO, GIF, BMP, TIFF | built in |
| CSV | XLSX, JSON, TSV, PDF* | built in (PDF via office) |
| TSV | XLSX, CSV, JSON | built in |
| JSON (list of rows) | XLSX, CSV | built in |
| XLSX, XLSM, XLS, ODS | CSV, JSON, XLSX, PDF* | built in (PDF via office) |
| DOCX, DOC, ODT, RTF, TXT, HTML | PDF, DOCX, ODT, RTF, TXT* | Word or LibreOffice |
| PDF | DOCX, TXT* | Word or LibreOffice |
| PPTX, PPT, ODP | PDF, PPTX* | PowerPoint or LibreOffice |

\* These formats appear on the ring only if **Microsoft Office** or **LibreOffice** is installed. Convile uses Office when it is installed, because its PDF → Word conversion is much better.

Details:

- Photos are rotated according to their EXIF orientation.
- Transparent images converted to JPG get a white background.
- Images converted to PDF are placed on an A4 page.
- CSV files can be UTF-8, UTF-16, or the Windows "ANSI" code page that Excel uses. Semicolon-separated CSV is detected automatically, with comma decimals (`3,14`).
- Values such as `00123` or 16-digit card numbers stay text and are not turned into numbers.
- Workbooks with several sheets become one CSV per sheet.

## Install

Every push builds a Windows installer with GitHub Actions. To get it, open the repository's **Actions** tab, open the latest *Build Windows installer* run, and download **Convile-windows-installer**. Then run the `.exe`.

The tray icon menu has **Start with Windows** and **Quit**.

## Develop

Requirements: [Rust](https://rustup.rs), [Node.js](https://nodejs.org), and the WebView2 runtime (already included in Windows 10 and 11).

```bash
npm install
```

```bash
npm run dev
```

```bash
npm test
```

```bash
npm run build
```

`npm run dev` runs the app, `npm test` runs the converter tests, and `npm run build` writes the installer to `src-tauri/target/release/bundle/`.

## Project layout

```
src/                  the panel UI (plain HTML/CSS/JS, no build step)
  main.js             ring geometry, drag handling, result cards
  styles.css
src-tauri/
  src/edge.rs         edge sensor and window placement
  src/lib.rs          commands, tray menu, autostart
  src/convert/
    mod.rs            which format converts to which; output naming
    images.rs         image conversions (image crate)
    pdf.rs            minimal PDF writer for image → PDF
    sheets.rs         CSV / TSV / JSON / XLSX / XLS / ODS
    office.rs         Word / Excel / PowerPoint (COM) and LibreOffice
```

## Ideas for later

- OCR for scanned PDFs (Tesseract)
- Audio and video formats (FFmpeg)
- PDF pages → images, merging PDFs
- HEIC photos (via Windows' own image codecs)
- A settings window: output folder, which edge to use, ring size
