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
| DOCX | PDF | built in (Word if installed) |
| DOCX, DOC, ODT, RTF, TXT, HTML | PDF, DOCX, ODT, RTF, TXT* | Word or LibreOffice |
| PDF | DOCX, TXT* | Word or LibreOffice |
| PPTX, PPT, ODP | PDF, PPTX* | PowerPoint or LibreOffice |
| MP3, WAV, FLAC, OGG, M4A, AAC, AIFF | MP3, WAV, FLAC, OGG, M4A†, OPUS† | built in |
| MP4, M4V, MOV (audio track) | MP3, WAV, FLAC, OGG, M4A†, OPUS† | built in |
| WMA, OPUS, WEBM, MKV, AVI, APE, WV, AC3, AMR | MP3, WAV, FLAC, OGG, M4A, OPUS | FFmpeg† |

\* These formats appear on the ring only if **Microsoft Office** or **LibreOffice** is installed. Convile uses Office when it is installed, because its PDF → Word conversion is much better.

DOCX → PDF works without any office suite: Convile reads the document itself (styles, lists, tables, images, headers and footers, footnotes, page numbers) and typesets it with the embedded [Typst](https://typst.app) engine, using the fonts installed on the PC. When Word is installed, Convile lets Word do it instead, for a pixel-perfect result.

† These need **FFmpeg**. Convile finds it on `PATH` or next to `Convile.exe`, or where winget, Chocolatey or Scoop put it. The quickest way to install it is `winget install Gyan.FFmpeg`.

Details:

- Photos are rotated according to their EXIF orientation.
- Transparent images converted to JPG get a white background.
- Images converted to PDF are placed on an A4 page.
- CSV files can be UTF-8, UTF-16, or the Windows "ANSI" code page that Excel uses. Semicolon-separated CSV is detected automatically, with comma decimals (`3,14`).
- Values such as `00123` or 16-digit card numbers stay text and are not turned into numbers.
- Workbooks with several sheets become one CSV per sheet.
- Audio settings:
  - MP3: 256 kbps (128 kbps for mono)
  - OGG: Vorbis quality 6
  - M4A: AAC at 256 kbps
  - Opus: 160 kbps
  - FLAC and WAV keep 24-bit depth from 24-bit sources
- Title, artist, album, year, genre, track number and cover art carry over to MP3, OGG and FLAC.
- Surround audio is folded to stereo for MP3 and OGG.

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
    audio.rs          audio decoding (Symphonia), MP3/OGG/FLAC/WAV encoding
    ffmpeg.rs         optional FFmpeg engine (M4A, Opus, WMA, video)
    pdf.rs            minimal PDF writer for image → PDF
    sheets.rs         CSV / TSV / JSON / XLSX / XLS / ODS
    office.rs         Word / Excel / PowerPoint (COM) and LibreOffice
    docx/             built-in DOCX → PDF: reader, Word layout model, Typst writer
```

## Ideas for later

- OCR for scanned PDFs (Tesseract)
- Video → video (MP4, WebM, GIF)
- PDF pages → images, merging PDFs
- HEIC photos (via Windows' own image codecs)
- A settings window: output folder, which edge to use, ring size
