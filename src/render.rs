//! Draws a page to a picture without a window: the page is written as SVG and
//! rasterized. Used to show pages to AI assistants, always in the light theme as
//! the result is read on its own, and to copy them as pictures.

use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use anyhow::{Result, anyhow};
use base64::Engine as _;
use egui::{Color32, Rect, pos2, vec2};
use resvg::{tiny_skia, usvg};

use crate::book::{Book, Element, Kind};
use crate::i18n::t;

/// Longest side of a rendered page, in pixels. Large enough to read labels,
/// small enough for an assistant to take in whole.
const MAX_SIDE: f32 = 1568.0;
const INK: &str = "#1E1E1E";
const WEAK: &str = "#6D6D6D";
const BORDER: &str = "#9AA3AE";
const ACCENT: &str = "#3399FF";

fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
}

#[derive(Clone, Copy, PartialEq)]
enum Across {
    Left,
    Center,
}

#[derive(Clone, Copy, PartialEq)]
enum Down {
    Top,
    Middle,
}

/// How wide a piece of text is on the page.
fn measure(text: &str, size: f32) -> f32 {
    static FACE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    let face = FACE.get_or_init(|| ttf_parser::Face::parse(crate::theme::PATRICK_HAND, 0).ok());
    let em = |c: char| {
        let known = face.as_ref().and_then(|face| {
            let advance = face.glyph_hor_advance(face.glyph_index(c)?)?;
            Some(advance as f32 / face.units_per_em() as f32)
        });
        // Characters of other scripts come from other fonts.
        known.unwrap_or(if c.is_ascii() || c.is_alphabetic() && (c as u32) < 0x1100 { 0.5 } else { 1.0 })
    };
    text.chars().map(em).sum::<f32>() * size * crate::theme::PAGE_FONT_SCALE
}

/// Break text into lines that fit `width`.
fn wrap(text: &str, width: f32, size: f32) -> Vec<String> {
    // Rounding must not break a text whose box was fitted to it.
    let width = width + size * 0.1;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            if !line.is_empty() && measure(&format!("{line} {word}"), size) > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            if measure(word, size) <= width {
                line.push_str(word);
                continue;
            }
            // Longer than a whole line, so it is cut where the line ends.
            for c in word.chars() {
                line.push(c);
                if line.chars().count() > 1 && measure(&line, size) > width {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        lines.push(line);
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn text_block(out: &mut String, area: Rect, text: &str, size: f32, color: &str, across: Across, down: Down) {
    if text.trim().is_empty() {
        return;
    }
    let lines = wrap(text, area.width().max(20.0), size);
    let line_h = size * 1.3;
    let glyphs = size * crate::theme::PAGE_FONT_SCALE;
    let block_h = line_h * lines.len() as f32;
    let top = match down {
        Down::Top => area.top(),
        Down::Middle => area.center().y - block_h / 2.0,
    };
    let (x, anchor) = match across {
        Across::Left => (area.left(), "start"),
        Across::Center => (area.center().x, "middle"),
    };
    for (i, line) in lines.iter().enumerate() {
        let y = top + line_h * i as f32 + size;
        let _ = writeln!(
            out,
            r#"<text x="{x:.1}" y="{y:.1}" font-size="{glyphs:.1}" fill="{color}" text-anchor="{anchor}">{}</text>"#,
            esc(line)
        );
    }
}

/// Formatted text, from its Markdown.
fn formatted(out: &mut String, area: Rect, text: &str, size: f32, color: &str) {
    use crate::markdown::{Kind, gap, parse, scale};
    let mut y = area.top();
    for line in parse(text) {
        y += gap(&line.kind) * size;
        let big = size * scale(&line.kind);
        let row = big * 1.3;
        let mut x = area.left() + line.depth as f32 * size * 1.3;
        match &line.kind {
            Kind::Blank => {
                y += size * 0.6;
                continue;
            }
            Kind::Rule => {
                let at = y + size * 0.5;
                let _ = writeln!(out, r#"<line x1="{}" y1="{at}" x2="{}" y2="{at}" stroke="{BORDER}"/>"#, area.left(), area.right());
                y += size;
                continue;
            }
            Kind::Bullet => {
                let _ = writeln!(out, r#"<circle cx="{}" cy="{}" r="{}" fill="{color}"/>"#, x + size * 0.55, y + row * 0.55, size * 0.13);
                x += size * 1.1;
            }
            Kind::Task(done) => {
                let (left, top, side) = (x + size * 0.15, y + (row - size * 0.9) / 2.0, size * 0.9);
                let _ = writeln!(out, r#"<rect x="{left}" y="{top}" width="{side}" height="{side}" rx="3" fill="none" stroke="{WEAK}"/>"#);
                if *done {
                    let at = |a: f32, b: f32| format!("{:.1},{:.1}", left + a * side, top + b * side);
                    let _ = writeln!(out, r#"<polyline points="{} {} {}" fill="none" stroke="{ACCENT}" stroke-width="1.8"/>"#, at(0.23, 0.52), at(0.43, 0.73), at(0.79, 0.28));
                }
                x += size * 1.45;
            }
            Kind::Number(number) => {
                text_block(out, Rect::from_min_size(pos2(x, y), vec2(60.0, row)), number, size, WEAK, Across::Left, Down::Top);
                x += size * 1.3;
            }
            Kind::Quote => {
                let _ = writeln!(out, r#"<line x1="{0}" y1="{y}" x2="{0}" y2="{1}" stroke="{BORDER}" stroke-width="3"/>"#, x + size * 0.25, y + row);
                x += size * 0.9;
            }
            Kind::Code => x += size * 0.5,
            Kind::Paragraph | Kind::Heading(_) => {}
        }
        let heading = matches!(line.kind, Kind::Heading(_));
        // Words, each with the look of the piece it comes from.
        let words = line.spans.iter().flat_map(|span| span.text.split_inclusive(' ').map(move |word| (span, word)));
        let room = (area.right() - x).max(big * 2.0) + big * 0.1;
        let mut rows = vec![String::new()];
        let mut used = 0.0;
        for (span, word) in words {
            if used > 0.0 && used + measure(word.trim_end(), big) > room {
                rows.push(String::new());
                used = 0.0;
            }
            used += measure(word, big);
            let mut look = String::new();
            if span.bold || heading {
                // The page's typeface has no bold of its own.
                let _ = write!(look, r#" stroke="{color}" stroke-width="{:.2}""#, big * 0.045);
            }
            if span.italic {
                look.push_str(r#" font-style="italic""#);
            }
            if span.strike {
                look.push_str(r#" text-decoration="line-through""#);
            }
            if span.code {
                look.push_str(r#" font-family="Hack, Patrick Hand" font-size="0.85em""#);
            }
            if span.link.is_some() {
                let _ = write!(look, r#" fill="{ACCENT}" text-decoration="underline""#);
            }
            if let Some(row) = rows.last_mut() {
                let _ = write!(row, "<tspan{look}>{}</tspan>", esc(word));
            }
        }
        for content in rows {
            let glyphs = big * crate::theme::PAGE_FONT_SCALE;
            let _ = writeln!(out, r#"<text x="{x:.1}" y="{:.1}" font-size="{glyphs:.1}" fill="{color}" xml:space="preserve">{content}</text>"#, y + big);
            y += row;
        }
    }
}

/// The kind of a picture file, if it is one that browsers, SVG and AI
/// assistants can show.
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// A stored picture in a format that can be shown everywhere: as it is, or as
/// PNG (books may hold BMP files from before those were converted).
fn showable(bytes: Vec<u8>) -> Option<(&'static str, Vec<u8>)> {
    if let Some(mime) = mime(&bytes) {
        return Some((mime, bytes));
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::load_from_memory(&bytes).ok()?.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(("image/png", out.into_inner()))
}

/// One picture on a page, on its own and as large as it is stored. Large files
/// are sent as JPEG, since assistants refuse results that are too long.
pub fn picture(book: &Book, el: &Element) -> Result<(&'static str, Vec<u8>)> {
    const MOST: usize = 700_000;
    let missing = || anyhow!("this picture is missing or damaged");
    let (mime, bytes) = book.blob(&el.blob).and_then(showable).ok_or_else(missing)?;
    if bytes.len() <= MOST {
        return Ok((mime, bytes));
    }
    // JPEG has no transparency: on white, like the page.
    let mut flat = image::load_from_memory(&bytes)?.to_rgba8();
    for pixel in flat.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let on_white = |v: u8| ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        pixel.0 = [on_white(r), on_white(g), on_white(b), 255];
    }
    let mut img = image::DynamicImage::from(image::DynamicImage::from(flat).to_rgb8());
    loop {
        for quality in [90, 75, 60] {
            let mut out = Vec::new();
            img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality))?;
            if out.len() <= MOST {
                return Ok(("image/jpeg", out));
            }
        }
        img = img.thumbnail(img.width() * 3 / 4, img.height() * 3 / 4);
    }
}

fn element(out: &mut String, book: &Book, el: &Element, look: &Look) {
    let r = el.rect();
    let (x, y, w, h) = (r.left(), r.top(), r.width(), r.height());
    let ink = hex(el.stroke);
    let fill = el.fill.map(hex).unwrap_or_else(|| "none".to_owned());
    let sw = el.width.max(0.5);
    let text = el.text.as_str();
    let label = |out: &mut String, area: Rect, across: Across| {
        text_block(out, area, text, 13.0, INK, across, Down::Middle);
    };
    if el.disabled {
        out.push_str("<g opacity=\"0.45\">\n");
    }
    match el.kind {
        Kind::Rect => {
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{}" fill="{fill}" stroke="{ink}" stroke-width="{sw}"/>"#, crate::canvas::corner(r));
            text_block(out, r.shrink(4.0), text, el.font, &ink, Across::Center, Down::Middle);
        }
        Kind::Ellipse => {
            let c = r.center();
            let _ = writeln!(out, r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="{fill}" stroke="{ink}" stroke-width="{sw}"/>"#, c.x, c.y, w / 2.0, h / 2.0);
            text_block(out, r.shrink(4.0), text, el.font, &ink, Across::Center, Down::Middle);
        }
        Kind::Diamond => {
            let c = r.center();
            let sides = [pos2(c.x, r.top()), pos2(r.right(), c.y), pos2(c.x, r.bottom()), pos2(r.left(), c.y)];
            let mut points = String::new();
            for p in crate::canvas::rounded_polygon(&sides, crate::canvas::corner(r)) {
                let _ = write!(points, "{:.1},{:.1} ", p.x, p.y);
            }
            let _ = writeln!(out, r#"<polygon points="{points}" fill="{fill}" stroke="{ink}" stroke-width="{sw}"/>"#);
            text_block(out, r.shrink(4.0), text, el.font, &ink, Across::Center, Down::Middle);
        }
        Kind::Grid => {
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{fill}"/>"#);
            for (cell, color) in el.grid.colors() {
                let c = el.grid.cell_rect(r, cell);
                let _ = writeln!(out, r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"/>"#, c.left(), c.top(), c.width(), c.height(), hex(color));
            }
            for [a, b] in crate::grid::dividers(&el.grid, r) {
                let _ = writeln!(out, r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{ink}" stroke-width="{}" stroke-opacity="0.7"/>"#, a.x, a.y, b.x, b.y, sw * 0.5);
            }
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="none" stroke="{ink}" stroke-width="{sw}"/>"#);
            // Named for Claude in any case, so that it can say which one it means.
            let named = look.names || el.grid.names;
            let letter = (el.grid.cell_size(r).min_elem() * 0.2).min(12.0);
            for (col, row) in (0..el.grid.cols).flat_map(|col| (0..el.grid.rows).map(move |row| (col, row))).filter(|_| named && letter >= 4.0) {
                let at = el.grid.cell_rect(r, (col, row)).min;
                let _ = writeln!(out, r#"<text x="{}" y="{}" font-size="{letter}" fill="{WEAK}">{}</text>"#, at.x + letter * 0.3, at.y + letter * 1.2, crate::grid::cell_name((col, row)));
            }
        }
        Kind::Line | Kind::Arrow => {
            let (a, b) = (pos2(el.x, el.y), pos2(el.x + el.w, el.y + el.h));
            let _ = writeln!(out, r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{ink}" stroke-width="{sw}" stroke-linecap="round"/>"#, a.x, a.y, b.x, b.y);
            let d = b - a;
            if el.kind == Kind::Arrow && d.length() > 1.0 {
                let dir = d.normalized();
                let len = 10.0 + sw * 2.0;
                for turn in [0.45_f32, -0.45] {
                    let (s, c) = turn.sin_cos();
                    let wing = vec2(dir.x * c - dir.y * s, dir.x * s + dir.y * c);
                    let tip = b - wing * len;
                    let _ = writeln!(out, r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{ink}" stroke-width="{sw}" stroke-linecap="round"/>"#, b.x, b.y, tip.x, tip.y);
                }
            }
        }
        Kind::Stroke => {
            let points: Vec<egui::Pos2> =
                el.points.iter().map(|p| egui::pos2(el.x + p[0] * el.w, el.y + p[1] * el.h)).collect();
            let mut line = String::new();
            for p in crate::canvas::smooth(&points) {
                let _ = write!(line, "{:.1},{:.1} ", p.x, p.y);
            }
            if el.width == 0.0 {
                line.clear();
                for p in &points {
                    let _ = write!(line, "{:.1},{:.1} ", p.x, p.y);
                }
            }
            if let Some(fill) = crate::canvas::shown_fill(el).map(hex) {
                let _ = writeln!(out, r#"<polygon points="{line}" fill="{fill}" fill-rule="nonzero" stroke="none"/>"#);
            }
            if el.width == 0.0 {
                return;
            }
            // Lines of a pen that was pressed more and less, piece by piece.
            if let Some(widths) = crate::canvas::stroke_widths(el, &points) {
                let pts = crate::canvas::smooth(&points);
                for (at, w) in pts.windows(2).zip(widths.windows(2)) {
                    let _ = writeln!(out, r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{ink}" stroke-width="{:.2}" stroke-linecap="round"/>"#, at[0].x, at[0].y, at[1].x, at[1].y, sw * (w[0] + w[1]) / 2.0);
                }
                return;
            }
            let _ = writeln!(out, r#"<polyline points="{line}" fill="none" stroke="{ink}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round"/>"#);
        }
        Kind::Text => {
            let area = Rect::from_min_size(r.min, vec2(w.max(60.0), h));
            text_block(out, area, text, el.font, &ink, Across::Left, Down::Top);
        }
        Kind::Doc => {
            // On a dark page notes are a little lighter than it.
            let plain = if look.dark.is_some() { "#D6D6D6" } else { "#F6F6F6" };
            let paper = el.fill.map(hex).unwrap_or_else(|| plain.to_owned());
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="{paper}"/>"#);
            let text_ink = el.fill.map_or(ink, |fill| hex(crate::canvas::doc_ink(el.stroke, fill)));
            formatted(out, r.shrink(crate::canvas::DOC_PAD), text, el.font, &text_ink);
        }
        Kind::Image => {
            let data = book.blob(&el.blob).and_then(showable);
            match data {
                Some((mime, bytes)) => {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                    let _ = writeln!(out, r#"<image x="{x}" y="{y}" width="{w}" height="{h}" preserveAspectRatio="none" href="data:{mime};base64,{b64}"/>"#);
                }
                None => {
                    let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#F7F9FC" stroke="{BORDER}"/>"##);
                    text_block(out, r, "picture", 12.0, WEAK, Across::Center, Down::Middle);
                }
            }
        }
        Kind::UiWindow => {
            let body = el.fill.map(hex).unwrap_or_else(|| "#F0F0F0".to_owned());
            let bar = h.min(24.0);
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10" fill="{body}" stroke="{BORDER}"/>"#);
            let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{bar}" rx="10" fill="#B8CFEA" stroke="{BORDER}"/>"##);
            let _ = writeln!(out, r##"<rect x="{}" y="{}" width="10" height="10" rx="4" fill="#D84A38"/>"##, r.right() - 19.0, y + bar / 2.0 - 5.0);
            let title = Rect::from_min_size(pos2(x + 8.0, y), vec2((w - 36.0).max(10.0), bar));
            text_block(out, title, text, 13.0, "#16263C", Across::Left, Down::Middle);
        }
        Kind::UiPanel => {
            let body = el.fill.map(hex).unwrap_or_else(|| "#F7F9FC".to_owned());
            let _ = writeln!(out, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10" fill="{body}" stroke="{BORDER}"/>"#);
            let title = Rect::from_min_size(pos2(x + 8.0, y + 4.0), vec2((w - 16.0).max(10.0), 16.0));
            text_block(out, title, text, 12.0, WEAK, Across::Left, Down::Middle);
        }
        Kind::UiTabs => {
            let bar = h.min(26.0);
            let page = el.fill.map(hex).unwrap_or_else(|| "#F0F0F0".to_owned());
            let _ = writeln!(out, r#"<rect x="{x}" y="{}" width="{w}" height="{}" fill="{page}" stroke="{BORDER}"/>"#, y + bar, (h - bar).max(0.0));
            let chosen = el.value.round().max(0.0) as usize;
            let mut tx = x;
            for (i, tab) in text.split(',').map(str::trim).filter(|t| !t.is_empty()).enumerate() {
                let tw = tab.chars().count() as f32 * 7.0 + 20.0;
                if tx + tw > r.right() {
                    break;
                }
                let drop = if i == chosen { 0.0 } else { 3.0 };
                let color = if i == chosen { page.as_str() } else { "#DDE3EA" };
                let _ = writeln!(out, r#"<rect x="{tx}" y="{}" width="{tw}" height="{}" fill="{color}" stroke="{BORDER}"/>"#, y + drop, bar - drop + 1.0);
                let area = Rect::from_min_size(pos2(tx, y + drop), vec2(tw, bar - drop));
                text_block(out, area, tab, 13.0, INK, Across::Center, Down::Middle);
                tx += tw - 1.0;
            }
        }
        Kind::UiButton => {
            let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="#E9EDF2" stroke="#8E98A4"/>"##);
            label(out, r, Across::Center);
        }
        Kind::UiInput => {
            let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="7" fill="#FFFFFF" stroke="{BORDER}"/>"##);
            label(out, r.shrink2(vec2(6.0, 0.0)), Across::Left);
        }
        Kind::UiDropdown => {
            let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="#E9EDF2" stroke="#8E98A4"/>"##);
            label(out, Rect::from_min_max(pos2(x + 8.0, y), pos2(r.right() - 22.0, r.bottom())), Across::Left);
            let c = pos2(r.right() - 11.0, r.center().y);
            let _ = writeln!(out, r#"<polygon points="{},{} {},{} {},{}" fill="{INK}"/>"#, c.x - 3.5, c.y - 1.8, c.x + 3.5, c.y - 1.8, c.x, c.y + 2.5);
        }
        Kind::UiCheck => {
            let top = r.center().y - 7.0;
            let _ = writeln!(out, r##"<rect x="{x}" y="{top}" width="14" height="14" rx="4" fill="#FFFFFF" stroke="{BORDER}"/>"##);
            if el.value >= 0.5 {
                let _ = writeln!(out, r#"<polyline points="{},{} {},{} {},{}" fill="none" stroke="{ACCENT}" stroke-width="1.8"/>"#, x + 3.0, top + 7.3, x + 5.9, top + 10.4, x + 11.2, top + 3.6);
            }
            label(out, Rect::from_min_max(pos2(x + 20.0, y), r.max), Across::Left);
        }
        Kind::UiRadio => {
            let c = pos2(x + 7.0, r.center().y);
            let _ = writeln!(out, r##"<circle cx="{}" cy="{}" r="7" fill="#FFFFFF" stroke="{BORDER}"/>"##, c.x, c.y);
            if el.value >= 0.5 {
                let _ = writeln!(out, r#"<circle cx="{}" cy="{}" r="3.5" fill="{ACCENT}"/>"#, c.x, c.y);
            }
            label(out, Rect::from_min_max(pos2(x + 20.0, y), r.max), Across::Left);
        }
        Kind::UiToggle => {
            let on = el.value >= 0.5;
            let top = r.center().y - 8.0;
            let _ = writeln!(out, r#"<rect x="{x}" y="{top}" width="30" height="16" rx="8" fill="{}"/>"#, if on { ACCENT } else { BORDER });
            let _ = writeln!(out, r##"<circle cx="{}" cy="{}" r="5.8" fill="#FFFFFF"/>"##, if on { x + 22.0 } else { x + 8.0 }, top + 8.0);
            label(out, Rect::from_min_max(pos2(x + 36.0, y), r.max), Across::Left);
        }
        Kind::UiSlider => {
            let cy = r.center().y;
            let knob = x + w * el.value.clamp(0.0, 1.0);
            let _ = writeln!(out, r##"<line x1="{x}" y1="{cy}" x2="{}" y2="{cy}" stroke="#D3DAE3" stroke-width="3"/>"##, r.right());
            let _ = writeln!(out, r#"<line x1="{x}" y1="{cy}" x2="{knob}" y2="{cy}" stroke="{ACCENT}" stroke-width="3"/>"#);
            let _ = writeln!(out, r##"<circle cx="{knob}" cy="{cy}" r="7" fill="#F4F6F9" stroke="#8E98A4"/>"##);
        }
        Kind::UiProgress => {
            let _ = writeln!(out, r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="#FFFFFF" stroke="{BORDER}"/>"##);
            let done = (w - 3.0).max(0.0) * el.value.clamp(0.0, 1.0);
            let _ = writeln!(out, r#"<rect x="{}" y="{}" width="{done}" height="{}" rx="6" fill="{ACCENT}"/>"#, x + 1.5, y + 1.5, (h - 3.0).max(0.0));
        }
    }
    if el.disabled {
        out.push_str("</g>\n");
    }
}

/// What a picture is for.
struct Look {
    /// Name the cells of all grids.
    names: bool,
    /// The colour of the page, if it is a dark one.
    dark: Option<Color32>,
    /// Longest side in pixels.
    most: f32,
}

/// Colours as they show on a dark page. All of them are attributes, and there
/// is no `="` in the texts, where quotes are written as `&quot;`.
fn darkened(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(at) = rest.find("=\"#") {
        let (before, color) = rest.split_at(at + 3);
        out.push_str(before);
        let length = color.find('"').unwrap_or(0);
        let digits = u32::from_str_radix(&color[..length], 16).ok().filter(|_| length == 6 || length == 8);
        match digits {
            Some(digits) => {
                let [r, g, b, a] = if length == 8 { digits } else { digits << 8 | 0xFF }.to_be_bytes();
                let shown = crate::canvas::adapt(Color32::from_rgba_unmultiplied(r, g, b, a), true);
                out.push_str(&hex(shown)[1..]);
            }
            None => out.push_str(&color[..length]),
        }
        rest = &color[length..];
    }
    out + rest
}

/// Elements as an SVG document, with its pixel size. Each comes with the part
/// of the page it shows in, since windows cut off what is in them.
fn svg(book: &Book, els: &[(Element, Rect)], look: &Look) -> (String, u32, u32) {
    let bounds = els
        .iter()
        .map(|(el, clip)| el.rect().expand(el.width + 2.0).intersect(*clip))
        .filter(Rect::is_positive)
        .reduce(|a, b| a.union(b))
        .map(|r| r.expand(24.0))
        .unwrap_or(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 400.0)));
    let side = bounds.width().max(bounds.height()).max(1.0);
    // Small pages are enlarged a little so text stays legible; big ones shrink.
    let scale = (look.most / side).clamp(0.02, 2.0);
    let (pw, ph) = ((bounds.width() * scale).ceil().max(1.0), (bounds.height() * scale).ceil().max(1.0));
    let mut out = String::new();
    let _ = writeln!(
        out,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{pw}" height="{ph}" viewBox="{} {} {} {}" font-family="{}">"##,
        bounds.left(),
        bounds.top(),
        bounds.width(),
        bounds.height(),
        esc(family())
    );
    // Adapted to the dark theme along with the rest, and that undoes itself.
    let paper = hex(look.dark.map_or(Color32::WHITE, |paper| crate::canvas::adapt(paper, true)));
    let _ = writeln!(
        out,
        r##"<rect x="{}" y="{}" width="{}" height="{}" fill="{paper}"/>"##,
        bounds.left(),
        bounds.top(),
        bounds.width(),
        bounds.height()
    );
    for (i, (el, clip)) in els.iter().enumerate() {
        if *clip == Rect::EVERYTHING {
            element(&mut out, book, el, look);
            continue;
        }
        let (x, y, w, h) = (clip.left(), clip.top(), clip.width().max(0.0), clip.height().max(0.0));
        let _ = writeln!(out, r##"<clipPath id="c{i}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath><g clip-path="url(#c{i})">"##);
        element(&mut out, book, el, look);
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    let out = if look.dark.is_some() { darkened(&out) } else { out };
    (out, pw as u32, ph as u32)
}

/// The name the page font has in its file.
fn family() -> &'static str {
    static FAMILY: OnceLock<String> = OnceLock::new();
    FAMILY.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(crate::theme::PATRICK_HAND.to_vec());
        let name = db.faces().next().and_then(|face| face.families.first().map(|f| f.0.clone()));
        name.unwrap_or_else(|| "sans-serif".to_owned())
    })
}

/// Fonts for rendering: the page font first, so pictures look like the page on
/// every computer, then the interface and system fonts for other characters.
fn fonts() -> &'static Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(crate::theme::PATRICK_HAND.to_vec());
        db.load_font_data(epaint_default_fonts::UBUNTU_LIGHT.to_vec());
        db.load_font_data(epaint_default_fonts::HACK_REGULAR.to_vec());
        db.load_system_fonts();
        db.set_sans_serif_family(family());
        Arc::new(db)
    })
}

/// The page as a PNG picture, for AI assistants.
pub fn png(book: &Book, page: &str) -> Result<Vec<u8>> {
    let els: Vec<(Element, Rect)> = book.elements(page).into_iter().map(|el| (el, Rect::EVERYTHING)).collect();
    let (svg, w, h) = svg(book, &els, &Look { names: true, dark: None, most: MAX_SIDE });
    draw(&svg, w, h)?.encode_png().map_err(|e| anyhow!("{e}"))
}

/// Elements as a picture for the clipboard, with the colours they have on
/// screen: `dark` is the colour of the page if it is a dark one. Drawing takes
/// a moment, so that is left to what this returns, which needs no book.
pub fn copy(
    book: &Book,
    els: &[(Element, Rect)],
    dark: Option<Color32>,
) -> impl FnOnce() -> Result<egui::ColorImage> + Send + 'static {
    // Sharp enough to read when shared, and no larger than chats take.
    let (svg, w, h) = svg(book, els, &Look { names: false, dark, most: 4000.0 });
    move || {
        let drawn = draw(&svg, w, h)?;
        let size = [drawn.width() as usize, drawn.height() as usize];
        Ok(egui::ColorImage::from_rgba_premultiplied(size, drawn.data()))
    }
}

fn draw(svg: &str, w: u32, h: u32) -> Result<tiny_skia::Pixmap> {
    let options = usvg::Options { font_family: family().to_owned(), ..Default::default() };
    let db = fonts().clone();
    let resolver = usvg::FontdbResolver::new(move || db);
    let resolvers = usvg::Resolvers { font: &resolver, ..usvg::Resolvers::default() };
    let tree = usvg::Tree::from_str(svg, &options, &resolvers).map_err(|e| anyhow!("{e}"))?;
    let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1)).ok_or_else(|| anyhow!(t("the page is too large to draw")))?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    Ok(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_where_they_do_on_the_page() {
        assert!(measure("mmmm", 16.0) > measure("iiii", 16.0) * 1.5);
        let text = "Everyone hides a treasure";
        let width = measure(text, 16.0);
        assert_eq!(wrap(text, width, 16.0), [text]);
        assert_eq!(wrap(text, width * 0.9, 16.0), ["Everyone hides a", "treasure"]);
        assert!(wrap("Donaudampfschifffahrt", 40.0, 16.0).len() > 2);
        assert_eq!(wrap("a\n\nb", 40.0, 16.0), ["a", "", "b"]);
    }

    #[test]
    fn dark_colours() {
        let svg = r##"<a fill="#FFFFFF" stroke="#1E1E1E66"><t>x=&quot;#FFFFFF&quot; #FFFFFF ñ</t></a>"##;
        let dark = r##"<a fill="#000000" stroke="#E1E1E166"><t>x=&quot;#FFFFFF&quot; #FFFFFF ñ</t></a>"##;
        // Rounding of see-through colours may be off by a little.
        let same = darkened(svg);
        assert_eq!(same.len(), dark.len());
        assert!(same.starts_with(r##"<a fill="#000000" stroke="#E"##) && same.ends_with(&dark[29..]), "{same}");
    }
}
