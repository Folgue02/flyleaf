//! Plain-text export of a book, written so a language model (or a person)
//! can follow what is on each page without seeing it.

use std::collections::HashMap;
use std::fmt::Write as _;

use egui::{Pos2, Rect};

use crate::book::{Book, Comment, Element, Kind, branch};
use crate::grid::cell_name;

/// How much of the book to export.
pub enum Scope {
    Page(String),
    Section(String),
    Book,
}

/// UTC calendar date of a millisecond timestamp, as `YYYY-MM-DD`.
fn date(ts_ms: i64) -> String {
    let days = ts_ms.div_euclid(86_400_000);
    // Days-to-civil conversion (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn one_line(text: &str) -> String {
    text.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ")
}

fn hex(c: egui::Color32) -> String {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// How an element is referred to from elsewhere, such as an arrow's end.
fn name(el: &Element) -> String {
    let text = one_line(&el.text);
    if text.is_empty() {
        format!("{} at ({:.0}, {:.0})", el.kind.label(), el.rect().left(), el.rect().top())
    } else {
        format!("{} \"{}\"", el.kind.label(), text)
    }
}

/// The smallest shape or widget a line end touches, if any.
fn anchor<'a>(els: &'a [Element], at: Pos2, skip: &str) -> Option<&'a Element> {
    els.iter()
        .filter(|e| e.id != skip && !e.kind.is_linear() && e.kind != Kind::Stroke)
        .filter(|e| e.rect().expand(14.0).contains(at))
        .min_by(|a, b| a.rect().area().total_cmp(&b.rect().area()))
}

fn describe(el: &Element, els: &[Element]) -> String {
    let r = el.rect();
    let text = one_line(&el.text);
    if el.kind.is_linear() {
        let (a, b) = (Pos2::new(el.x, el.y), Pos2::new(el.x + el.w, el.y + el.h));
        let end = |at: Pos2| match anchor(els, at, &el.id) {
            Some(target) => name(target),
            None => format!("({:.0}, {:.0})", at.x, at.y),
        };
        let mut out = format!("{} from {} to {}", el.kind.label(), end(a), end(b));
        if !text.is_empty() {
            let _ = write!(out, ", labelled \"{text}\"");
        }
        return out;
    }

    let mut out = el.kind.label().to_owned();
    match el.kind {
        Kind::UiTabs => {
            let tabs: Vec<&str> =
                el.text.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
            let chosen = tabs.get(el.value.round().max(0.0) as usize).copied().unwrap_or("");
            let _ = write!(out, " with tabs [{}], \"{chosen}\" selected", tabs.join(", "));
        }
        Kind::Grid => {
            let _ = write!(out, " of {} columns × {} rows (cells are named like C4: column C, row 4)", el.grid.cols, el.grid.rows);
        }
        _ if !text.is_empty() => {
            let _ = write!(out, " \"{text}\"");
        }
        _ => {}
    }
    if el.kind.is_switch() {
        let state = match (el.kind, el.value >= 0.5) {
            (Kind::UiToggle, true) => "on",
            (Kind::UiToggle, false) => "off",
            (Kind::UiRadio, true) => "selected",
            (Kind::UiRadio, false) => "not selected",
            (_, true) => "checked",
            (_, false) => "unchecked",
        };
        let _ = write!(out, ", {state}");
    }
    if el.kind.is_level() {
        let _ = write!(out, ", at {:.0}%", el.value.clamp(0.0, 1.0) * 100.0);
    }
    if el.disabled {
        out.push_str(", disabled");
    }
    let _ = write!(out, " — at ({:.0}, {:.0}), size {:.0} × {:.0}", r.left(), r.top(), r.width(), r.height());
    if !el.kind.is_widget() && !matches!(el.kind, Kind::Image | Kind::Doc | Kind::Text) {
        if let Some(fill) = el.fill {
            let _ = write!(out, ", fill {}", hex(fill));
            if !fill.is_opaque() {
                out.push_str(" (see-through)");
            }
        }
    }
    if el.kind == Kind::Grid {
        let colors: Vec<String> =
            el.grid.colors().map(|(cell, color)| format!("{} {}", cell_name(cell), hex(color))).collect();
        if !colors.is_empty() {
            let _ = write!(out, ", coloured cells: {}", colors.join(", "));
        }
    }
    if let Some(board) = els.iter().find(|board| board.id == el.parent && board.kind == Kind::Grid) {
        if let Some(cell) = board.grid.cell_at(board.rect(), r.center()) {
            let _ = write!(out, ", in cell {}", cell_name(cell));
        }
    }
    out
}

fn write_level(
    out: &mut String,
    parent: &str,
    depth: usize,
    els: &[Element],
    children: &HashMap<&str, Vec<&Element>>,
) {
    let Some(list) = children.get(parent) else { return };
    let indent = "  ".repeat(depth);
    let mut list = list.clone();
    // Reading order: top to bottom, then left to right.
    list.sort_by(|a, b| {
        let (ra, rb) = (a.rect(), b.rect());
        ra.top().total_cmp(&rb.top()).then(ra.left().total_cmp(&rb.left()))
    });
    let mut strokes: Option<(usize, Rect)> = None;
    for el in list {
        if el.kind == Kind::Stroke {
            let (n, area) = strokes.unwrap_or((0, el.rect()));
            strokes = Some((n + 1, area.union(el.rect())));
            continue;
        }
        let _ = writeln!(out, "{indent}- {}", describe(el, els));
        if depth < 8 {
            write_level(out, &el.id, depth + 1, els, children);
        }
    }
    if let Some((n, area)) = strokes {
        let _ = writeln!(
            out,
            "{indent}- {n} freehand pen stroke(s), not describable in text, within ({:.0}, {:.0}) to ({:.0}, {:.0})",
            area.left(),
            area.top(),
            area.right(),
            area.bottom()
        );
    }
}

fn write_comments(out: &mut String, comments: &[Comment], target: &str, heading: &str) {
    let mut any = false;
    for c in comments.iter().filter(|c| c.target == target) {
        if !any {
            let _ = writeln!(out, "**{heading}**\n");
            any = true;
        }
        let state = if c.resolved { " (resolved)" } else { "" };
        let _ = writeln!(out, "- {}, {}{state}: {}", c.author, date(c.ts), one_line(&c.text));
    }
    if any {
        out.push('\n');
    }
}

fn write_page(out: &mut String, book: &Book, page: &str) {
    let els = book.elements(page);
    if els.is_empty() {
        out.push_str("_This page is empty._\n\n");
        return;
    }
    let mut children: HashMap<&str, Vec<&Element>> = HashMap::new();
    for el in &els {
        // Something whose container is gone is listed at the top level.
        let known = els.iter().any(|e| e.id == el.parent);
        let parent = if known { el.parent.as_str() } else { "" };
        children.entry(parent).or_default().push(el);
    }
    out.push_str("**Content**\n\n");
    write_level(out, "", 0, &els, &children);
    out.push('\n');
}

/// The chosen part of the book as Markdown.
pub fn markdown(book: &Book, scope: &Scope) -> String {
    let comments = book.comments();
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", book.title());
    out.push_str(
        "Exported from Flyleaf, a whiteboard notebook. Each page lists what is on it. \
         Positions are in page units: x grows to the right, y grows downward, and sizes \
         are width × height. Indented items sit inside the item above them.\n\n",
    );
    let outline = book.outline();
    let chosen: Vec<String> = match scope {
        Scope::Section(id) => branch(&outline, id).iter().map(|c| c.id.clone()).collect(),
        _ => Vec::new(),
    };
    // Titles of the sections around the current one, outermost first.
    let mut path: Vec<String> = Vec::new();
    for chapter in outline {
        path.truncate(chapter.depth);
        path.push(chapter.title.clone());
        let wanted = match scope {
            Scope::Book => true,
            Scope::Section(_) => chosen.contains(&chapter.id),
            Scope::Page(id) => chapter.pages.iter().any(|p| p.id == *id),
        };
        if !wanted {
            continue;
        }
        let _ = writeln!(out, "## Section: {}\n", path.join(" / "));
        write_comments(&mut out, &comments, &chapter.id, "Comments on this section");
        for page in &chapter.pages {
            if matches!(scope, Scope::Page(id) if *id != page.id) {
                continue;
            }
            let _ = writeln!(out, "### Page: {}\n", page.title);
            write_comments(&mut out, &comments, &page.id, "Comments on this page");
            write_page(&mut out, book, &page.id);
        }
    }
    out
}
