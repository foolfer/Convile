//! A tiny PDF writer: one page with one JPEG image on it.

use std::fmt::Write as _;

/// A4 in PDF points.
const A4: (f64, f64) = (595.28, 841.89);
const MARGIN: f64 = 28.0;

/// Builds a single-page PDF showing `jpeg` (a baseline RGB JPEG of `w`×`h`
/// pixels). The page is A4, turned to match the image, and the image is
/// centred and scaled to fit — but never enlarged past its natural 96 dpi size.
pub fn image_pdf(jpeg: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (pw, ph) = if w > h { (A4.1, A4.0) } else { A4 };
    let natural = (w as f64 * 0.75, h as f64 * 0.75);
    let fit = ((pw - 2.0 * MARGIN) / natural.0).min((ph - 2.0 * MARGIN) / natural.1);
    let s = fit.min(1.0);
    let (dw, dh) = (natural.0 * s, natural.1 * s);
    let (dx, dy) = ((pw - dw) / 2.0, (ph - dh) / 2.0);

    let content = format!("q {dw:.3} 0 0 {dh:.3} {dx:.3} {dy:.3} cm /Im0 Do Q");

    let mut out: Vec<u8> = Vec::new();
    let mut offsets = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        let n = offsets.len();
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(
        &mut out,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] \
             /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>"
        )
        .as_bytes(),
    );
    let mut img = format!(
        "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        jpeg.len()
    )
    .into_bytes();
    img.extend_from_slice(jpeg);
    img.extend_from_slice(b"\nendstream");
    obj(&mut out, &img);
    obj(
        &mut out,
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes(),
    );

    let xref_at = out.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for o in &offsets {
        let _ = writeln!(xref, "{o:010} 00000 n ");
    }
    let _ = write!(
        xref,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
        offsets.len() + 1
    );
    out.extend_from_slice(xref.as_bytes());
    out
}
