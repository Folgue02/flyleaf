//! Text with formatting, written as Markdown: what formatted notes hold.
//! Unlike in strict Markdown, a new line stays a new line.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use crate::theme::page_font;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Paragraph,
    /// From 1, the largest, to 6.
    Heading(u8),
    Bullet,
    Number(String),
    /// Something to do, and whether it is done.
    Task(bool),
    Quote,
    Code,
    Rule,
    Blank,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub kind: Kind,
    /// How deep a list item is nested.
    pub depth: usize,
    pub spans: Vec<Span>,
    /// Which line of the text this is.
    pub source: usize,
}

pub fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut in_code = false;
    for (source, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            let span = Span { text: line.to_owned(), code: true, ..Span::default() };
            lines.push(Line { kind: Kind::Code, depth: 0, spans: vec![span], source });
            continue;
        }
        let body = line.trim_start();
        let space: usize = line[..line.len() - body.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let (kind, rest) = kind_of(body.trim_end());
        let list = matches!(kind, Kind::Bullet | Kind::Number(_) | Kind::Task(_));
        let mut spans = Vec::new();
        inline(rest, &Span::default(), &mut spans);
        lines.push(Line { kind, depth: if list { (space / 2).min(6) } else { 0 }, spans, source });
    }
    lines
}

fn kind_of(body: &str) -> (Kind, &str) {
    if body.is_empty() {
        return (Kind::Blank, "");
    }
    let bare: String = body.chars().filter(|c| *c != ' ').collect();
    if bare.len() >= 3 && ["-", "*", "_"].iter().any(|mark| bare.replace(mark, "").is_empty()) {
        return (Kind::Rule, "");
    }
    let hashes = body.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') {
        return (Kind::Heading(hashes as u8), body[hashes..].trim());
    }
    if let Some(rest) = body.strip_prefix('>') {
        return (Kind::Quote, rest.trim_start());
    }
    if let Some((mark, rest)) = body.split_once(' ') {
        if ["-", "*", "+"].contains(&mark) {
            let rest = rest.trim_start();
            for (sign, done) in [("[ ]", false), ("[]", false), ("[x]", true), ("[X]", true)] {
                if let Some(rest) = rest.strip_prefix(sign).filter(|rest| rest.is_empty() || rest.starts_with(' ')) {
                    return (Kind::Task(done), rest.trim_start());
                }
            }
            return (Kind::Bullet, rest);
        }
        let digits = mark.trim_end_matches(['.', ')']);
        if digits.len() + 1 == mark.len() && digits.len() < 10 && digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() {
            return (Kind::Number(format!("{digits}.")), rest.trim_start());
        }
    }
    (Kind::Paragraph, body)
}

/// The end of what starts with `mark`: where the closing one is in `rest`.
fn closing(rest: &str, mark: &str) -> Option<usize> {
    let mut before = ' ';
    let mut skip = 0;
    for (i, c) in rest.char_indices() {
        if i < skip {
            before = c;
            continue;
        }
        if c == '\\' {
            skip = i + 1 + rest[i + 1..].chars().next().map_or(0, char::len_utf8);
        } else if rest[i..].starts_with(mark) {
            let mut at = i;
            let sign = &mark[..1];
            // "**" inside of "*", and the end of "***".
            let run = rest[i..].len() - rest[i..].trim_start_matches(sign).len();
            if mark.len() == 1 && run == 2 {
                skip = i + 2;
                before = c;
                continue;
            }
            if run > mark.len() {
                at = i + run - mark.len();
            }
            let after = rest[at + mark.len()..].chars().next();
            let whole_word = sign != "_" || !after.is_some_and(char::is_alphanumeric);
            if i > 0 && !before.is_whitespace() && whole_word {
                return Some(at);
            }
            skip = i + run;
        }
        before = c;
    }
    None
}

fn inline(text: &str, style: &Span, out: &mut Vec<Span>) {
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut Vec<Span>| {
        if !plain.is_empty() {
            out.push(Span { text: std::mem::take(plain), ..style.clone() });
        }
    };
    let mut i = 0;
    let mut before = ' ';
    'next: while let Some(c) = text[i..].chars().next() {
        let rest = &text[i..];
        if c == '\\' {
            if let Some(escaped) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
                plain.push(escaped);
                before = escaped;
                i += 1 + escaped.len_utf8();
                continue;
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`').filter(|end| *end > 0) {
                flush(&mut plain, out);
                out.push(Span { text: rest[1..1 + end].to_owned(), code: true, ..style.clone() });
                i += end + 2;
                before = c;
                continue;
            }
        }
        if c == '[' && style.link.is_none() {
            if let Some((label, address)) = rest[1..].split_once("](") {
                if let Some(end) = address.find(')').filter(|_| !label.is_empty() && !label.contains(['[', '\n'])) {
                    flush(&mut plain, out);
                    let link = Some(address[..end].trim().to_owned());
                    inline(label, &Span { link, ..style.clone() }, out);
                    i += 1 + label.len() + 2 + end + 1;
                    before = ')';
                    continue;
                }
            }
        }
        if style.link.is_none() && !before.is_alphanumeric() && (rest.starts_with("https://") || rest.starts_with("http://")) {
            let address = rest.split(char::is_whitespace).next().unwrap_or(rest);
            let address = address.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '*', '_', '~']);
            if address.len() > 8 {
                flush(&mut plain, out);
                out.push(Span { text: address.to_owned(), link: Some(address.to_owned()), ..style.clone() });
                i += address.len();
                before = 'a';
                continue;
            }
        }
        for mark in ["**", "__", "~~", "*", "_"] {
            if !rest.starts_with(mark) {
                continue;
            }
            let inner = &rest[mark.len()..];
            let opens = inner.chars().next().is_some_and(|c| !c.is_whitespace());
            if opens && !(mark.starts_with('_') && before.is_alphanumeric()) {
                if let Some(end) = closing(inner, mark) {
                    flush(&mut plain, out);
                    let mut style = style.clone();
                    match mark {
                        "**" | "__" => style.bold = true,
                        "~~" => style.strike = true,
                        _ => style.italic = true,
                    }
                    inline(&inner[..end], &style, out);
                    i += end + 2 * mark.len();
                    before = '*';
                    continue 'next;
                }
            }
            // Not a mark after all.
            plain.push_str(mark);
            i += mark.len();
            before = '*';
            continue 'next;
        }
        plain.push(c);
        before = c;
        i += c.len_utf8();
    }
    flush(&mut plain, out);
}

/// Tick, or untick, the thing to do on this line of the text.
pub fn toggle(text: &str, line: usize) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    if let Some(line) = lines.get_mut(line) {
        for (from, to) in [("[ ]", "[x]"), ("[]", "[x]"), ("[x]", "[ ]"), ("[X]", "[ ]")] {
            // The first bracket is the box: only the list's sign is before it.
            if line.find('[').is_some_and(|at| line[at..].starts_with(from)) {
                *line = line.replacen(from, to, 1);
                break;
            }
        }
    }
    lines.join("\n")
}

/// A change made with the keyboard while writing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edit {
    Indent,
    Outdent,
    /// Enter, which goes on with a list.
    Enter,
    /// Backspace, which takes away the sign of an empty list item.
    Back,
    Bold,
    Italic,
}

/// What starts a list item.
#[derive(Clone, PartialEq, Debug)]
enum Sign {
    Plain(char),
    Number(u32, char),
    Task(char),
}

impl Sign {
    /// The sign of the item after this one.
    fn next(&self) -> Sign {
        match self {
            Sign::Number(n, dot) => Sign::Number(n.saturating_add(1), *dot),
            other => other.clone(),
        }
    }

    /// The same kind of sign, at the start of a list.
    fn first(&self) -> Sign {
        match self {
            Sign::Number(_, dot) => Sign::Number(1, *dot),
            other => other.clone(),
        }
    }

    fn write(&self) -> String {
        match self {
            Sign::Plain(sign) => format!("{sign} "),
            Sign::Number(n, dot) => format!("{n}{dot} "),
            Sign::Task(sign) => format!("{sign} [ ] "),
        }
    }
}

/// A line that is a list item.
struct ListItem {
    /// The spaces before it.
    indent: usize,
    sign: Sign,
    /// Where its text starts, in characters.
    body: usize,
}

fn item(line: &str) -> Option<ListItem> {
    let rest = line.trim_start();
    let indent = line.chars().count() - rest.chars().count();
    let (mark, after) = rest.split_once(' ')?;
    let sign = match kind_of(rest).0 {
        Kind::Rule => return None,
        // Without anything after it, the sign still counts.
        Kind::Bullet | Kind::Paragraph if ["-", "*", "+"].contains(&mark) => Sign::Plain(mark.chars().next()?),
        Kind::Task(_) => Sign::Task(mark.chars().next()?),
        Kind::Number(_) | Kind::Paragraph => {
            let dot = mark.chars().last().filter(|c| ['.', ')'].contains(c))?;
            Sign::Number(mark[..mark.len() - 1].parse().ok()?, dot)
        }
        _ => return None,
    };
    let mut text = after.trim_start();
    if matches!(sign, Sign::Task(_)) {
        text = text[text.find(']')? + 1..].trim_start();
    }
    Some(ListItem { indent, sign, body: line.chars().count() - text.chars().count() })
}

/// The sign that goes on with the list at this depth above line `at`, if
/// there is one.
fn sign_at(lines: &[String], at: usize, indent: usize) -> Option<Sign> {
    for line in lines[..at].iter().rev() {
        let above = item(line)?;
        if above.indent == indent {
            return Some(above.sign.next());
        }
        if above.indent < indent {
            return None;
        }
    }
    None
}

/// Count on after line `at` of a numbered list.
fn renumber(lines: &mut [String], at: usize) {
    let Some(ListItem { indent, sign: mut last @ Sign::Number(..), .. }) = item(&lines[at]) else { return };
    for line in &mut lines[at + 1..] {
        let Some(found) = item(line) else { return };
        if found.indent > indent {
            continue;
        }
        let (Sign::Number(old, _), Sign::Number(before, _)) = (&found.sign, &last) else { return };
        // Already right, or left out on purpose.
        if found.indent < indent || old > before {
            return;
        }
        last = last.next();
        let rest: String = line.chars().skip(found.body).collect();
        *line = format!("{}{}{rest}", " ".repeat(indent), last.write());
    }
}

/// What the keys do to a list item. `None` when it is nothing special.
fn edit_list(text: &mut String, cursor: usize, edit: Edit) -> Option<usize> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut at = 0;
    let mut column = cursor;
    while column > lines.get(at)?.chars().count() {
        column -= lines[at].chars().count() + 1;
        at += 1;
    }
    if lines[..at].iter().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1 {
        return None;
    }
    let ListItem { indent, sign, body } = item(&lines[at])?;
    if column < body {
        return None;
    }
    let content: String = lines[at].chars().skip(body).collect();
    let empty = content.trim().is_empty();
    // The item with another sign, and the cursor right after it.
    let moved = |lines: &mut Vec<String>, indent: usize, sign: Sign| {
        let start = " ".repeat(indent) + &sign.write();
        let column = start.chars().count();
        lines[at] = start + &content;
        renumber(lines, at);
        column
    };
    match edit {
        Edit::Enter if !empty => {
            let before: String = lines[at].chars().take(column).collect();
            let after: String = lines[at].chars().skip(column).collect();
            let start = " ".repeat(indent) + &sign.next().write();
            lines[at] = before;
            at += 1;
            column = start.chars().count();
            lines.insert(at, start + after.trim_start());
            renumber(&mut lines, at);
        }
        // An empty item is the end of the list, one level at a time.
        Edit::Enter | Edit::Outdent if empty && indent > 0 => {
            let outer = lines[..at].iter().rev().map_while(|line| item(line)).map(|i| i.indent).find(|i| *i < indent);
            let outer = outer.unwrap_or(0);
            let sign = sign_at(&lines, at, outer).unwrap_or(sign.first());
            column = moved(&mut lines, outer, sign);
        }
        Edit::Enter | Edit::Back if empty => {
            lines[at].clear();
            column = 0;
        }
        Edit::Indent if empty || column == body => {
            let sign = sign_at(&lines, at, indent + 2).unwrap_or(sign.first());
            column = moved(&mut lines, indent + 2, sign);
        }
        _ => return None,
    }
    let cursor = lines[..at].iter().map(|line| line.chars().count() + 1).sum::<usize>() + column;
    *text = lines.join("\n");
    Some(cursor)
}

/// Change what is selected in `text`, counted in characters, and return what
/// is selected afterwards. `None` when the key only does what it always does.
pub fn edit(text: &mut String, picked: Range<usize>, edit: Edit) -> Option<Range<usize>> {
    if picked.is_empty() {
        if let Some(cursor) = edit_list(text, picked.start, edit) {
            return Some(cursor..cursor);
        }
    }
    let mut chars: Vec<char> = text.chars().collect();
    let Range { mut start, mut end } = picked.start.min(chars.len())..picked.end.min(chars.len());
    match edit {
        Edit::Enter | Edit::Back => return None,
        Edit::Indent if !chars[start..end].contains(&'\n') => {
            chars.splice(start..end, [' ', ' ']);
            start += 2;
            end = start;
        }
        Edit::Indent | Edit::Outdent => {
            // Every line that is touched, from the last one, so that what is
            // before stays where it is.
            let first = chars[..start].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
            let last = if end > start && chars[end - 1] == '\n' { end - 1 } else { end };
            let starts = (first..last).filter(|i| chars[*i] == '\n').map(|i| i + 1);
            for at in std::iter::once(first).chain(starts).collect::<Vec<_>>().into_iter().rev() {
                if edit == Edit::Indent {
                    chars.splice(at..at, [' ', ' ']);
                    start += if at < start { 2 } else { 0 };
                    end += 2;
                } else {
                    let spaces = chars[at..].iter().take(2).take_while(|c| **c == ' ').count();
                    let gone = if chars.get(at) == Some(&'\t') { 1 } else { spaces };
                    chars.drain(at..at + gone);
                    start = if at < start { start.saturating_sub(gone).max(at) } else { start };
                    end = end.saturating_sub(gone).max(start);
                }
            }
        }
        Edit::Bold | Edit::Italic => {
            // Signs only count right next to a letter.
            while start < end && chars[start].is_whitespace() {
                start += 1;
            }
            while end > start && chars[end - 1].is_whitespace() {
                end -= 1;
            }
            let size = if edit == Edit::Bold { 2 } else { 1 };
            // One star is italic, two are bold and three are both.
            let has = |stars: usize| if size == 2 { stars >= 2 } else { stars % 2 == 1 };
            let stars = |part: &mut dyn Iterator<Item = &char>| part.take_while(|c| **c == '*').count();
            let around = stars(&mut chars[..start].iter().rev()).min(stars(&mut chars[end..].iter()));
            let within = stars(&mut chars[start..end].iter()).min(stars(&mut chars[start..end].iter().rev()));
            if has(around) {
                chars.drain(end..end + size);
                chars.drain(start - size..start);
                start -= size;
                end -= size;
            } else if has(within) && end - start > 2 * within {
                chars.drain(end - size..end);
                chars.drain(start..start + size);
                end -= 2 * size;
            } else {
                chars.splice(end..end, vec!['*'; size]);
                chars.splice(start..start, vec!['*'; size]);
                start += size;
                end += size;
            }
        }
    }
    *text = chars.into_iter().collect();
    Some(start..end)
}

/// How much larger a heading is than the text.
pub fn scale(kind: &Kind) -> f32 {
    match kind {
        Kind::Heading(1) => 1.7,
        Kind::Heading(2) => 1.4,
        Kind::Heading(3) => 1.2,
        _ => 1.0,
    }
}

/// Room above a line, as a part of the text size.
pub fn gap(kind: &Kind) -> f32 {
    match kind {
        Kind::Heading(_) => 0.35,
        Kind::Rule | Kind::Code => 0.0,
        _ => 0.12,
    }
}

pub struct Inks {
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub code: Color32,
}

enum Item {
    Text { at: Vec2, galley: Arc<Galley>, bold: Option<Arc<Galley>>, size: f32, links: Vec<(Range<usize>, String)> },
    Dot(Vec2, f32),
    Box { rect: Rect, done: bool, line: usize },
    Rule(f32),
    Bar(f32, f32),
    CodeBack(f32, f32),
}

/// A formatted text, ready to be painted.
pub struct Laid {
    pub height: f32,
    width: f32,
    size: f32,
    items: Vec<Item>,
}

/// What is at some place of a formatted text.
pub enum Spot {
    /// The box of the thing to do on this line of the text.
    Task(usize),
    Link(String),
}

fn galleys(painter: &Painter, spans: &[Span], heading: bool, faint: bool, size: f32, width: f32, inks: &Inks) -> (Arc<Galley>, Option<Arc<Galley>>, Vec<(Range<usize>, String)>) {
    let job = |only_bold: bool| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width.max(10.0);
        for span in spans {
            let mut color = if span.link.is_some() {
                inks.accent
            } else if faint {
                inks.weak
            } else {
                inks.text
            };
            if only_bold && !(span.bold || heading) {
                color = Color32::TRANSPARENT;
            }
            let font = if span.code { FontId::new(size * 0.85, FontFamily::Monospace) } else { page_font(size) };
            let line = |on: bool| if on && !only_bold { Stroke::new((size * 0.06).max(0.7), color) } else { Stroke::NONE };
            job.append(&span.text, 0.0, TextFormat {
                font_id: font,
                color,
                italics: span.italic,
                strikethrough: line(span.strike),
                underline: line(span.link.is_some()),
                background: if span.code && !only_bold { inks.code } else { Color32::TRANSPARENT },
                ..TextFormat::default()
            });
        }
        painter.layout_job(job)
    };
    let mut links = Vec::new();
    let mut from = 0;
    for span in spans {
        let to = from + span.text.chars().count();
        if let Some(link) = &span.link {
            links.push((from..to, link.clone()));
        }
        from = to;
    }
    // The page's typeface has no bold: it is painted twice, a bit apart.
    let bold = (heading || spans.iter().any(|span| span.bold)).then(|| job(true));
    (job(false), bold, links)
}

pub fn lay_out(painter: &Painter, text: &str, width: f32, size: f32, inks: &Inks) -> Laid {
    let mut items = Vec::new();
    let mut y = 0.0;
    for line in parse(text) {
        if y > 0.0 {
            y += gap(&line.kind) * size;
        }
        let big = size * scale(&line.kind);
        let row = big * 1.25;
        match &line.kind {
            Kind::Blank => {
                y += size * 0.6;
                continue;
            }
            Kind::Rule => {
                items.push(Item::Rule(y + size * 0.5));
                y += size;
                continue;
            }
            _ => {}
        }
        let mut x = line.depth as f32 * size * 1.3;
        match &line.kind {
            Kind::Bullet => x += size * 1.1,
            Kind::Task(_) => x += size * 1.45,
            Kind::Number(number) => {
                let galley = painter.layout_no_wrap(number.clone(), page_font(size), inks.weak);
                let lead = (galley.size().x + size * 0.35).max(size * 1.3);
                items.push(Item::Text { at: vec2(x + lead - size * 0.35 - galley.size().x, y), galley, bold: None, size, links: Vec::new() });
                x += lead;
            }
            Kind::Quote => x += size * 0.9,
            Kind::Code => x += size * 0.5,
            _ => {}
        }
        let heading = matches!(line.kind, Kind::Heading(_));
        let faint = matches!(line.kind, Kind::Quote | Kind::Task(true));
        let spans = if line.kind == Kind::Code {
            // The whole block has the background, not each piece of text.
            let none = Inks { code: Color32::TRANSPARENT, ..*inks };
            galleys(painter, &line.spans, false, false, big, width - x - size * 0.5, &none)
        } else {
            galleys(painter, &line.spans, heading, faint, big, width - x, inks)
        };
        let (galley, bold, links) = spans;
        let height = galley.size().y.max(row.min(galley.size().y + big));
        let first = galley.rows.first().map_or(row, |row| row.rect().height());
        match line.kind {
            Kind::Bullet => items.push(Item::Dot(vec2(x - size * 0.55, y + first * 0.55), size * 0.13)),
            Kind::Task(done) => {
                let side = size * 0.9;
                let at = pos2(x - size * 1.3, y + (first - side) / 2.0);
                items.push(Item::Box { rect: Rect::from_min_size(at, Vec2::splat(side)), done, line: line.source });
            }
            Kind::Quote => items.push(Item::Bar(y - gap(&line.kind) * size, y + height)),
            Kind::Code => items.push(Item::CodeBack(y, y + height)),
            _ => {}
        }
        items.push(Item::Text { at: vec2(x, y), galley, bold, size: big, links });
        y += height;
    }
    Laid { height: y, width, size, items }
}

impl Laid {
    pub fn paint(&self, painter: &Painter, at: Pos2, inks: &Inks) {
        let place = |rect: Rect| rect.translate(at.to_vec2());
        // Backgrounds first.
        for item in &self.items {
            if let Item::CodeBack(top, bottom) = item {
                let rect = Rect::from_min_max(pos2(0.0, *top), pos2(self.width, *bottom));
                painter.rect_filled(place(rect), 0, inks.code);
            }
        }
        for item in &self.items {
            match item {
                Item::Text { at: offset, galley, bold, size, .. } => {
                    painter.galley(at + *offset, galley.clone(), inks.text);
                    if let Some(bold) = bold {
                        painter.galley(at + *offset + vec2(size * 0.045, 0.0), bold.clone(), inks.text);
                    }
                }
                Item::Dot(center, radius) => {
                    painter.circle_filled(at + *center, radius.max(0.8), inks.text);
                }
                Item::Box { rect, done, .. } => {
                    let rect = place(*rect);
                    let side = rect.width();
                    let line = Stroke::new((side * 0.09).max(0.8), if *done { inks.accent } else { inks.weak });
                    painter.rect_stroke(rect, side * 0.22, line, egui::StrokeKind::Inside);
                    if *done {
                        let spot = |x: f32, y: f32| rect.min + vec2(x, y) * side;
                        let tick = Stroke::new((side * 0.13).max(1.0), inks.accent);
                        painter.line_segment([spot(0.23, 0.52), spot(0.43, 0.73)], tick);
                        painter.line_segment([spot(0.43, 0.73), spot(0.79, 0.28)], tick);
                    }
                }
                Item::Rule(y) => {
                    let line = Stroke::new((self.size * 0.07).max(0.8), inks.weak.gamma_multiply(0.5));
                    painter.hline(at.x..=at.x + self.width, at.y + y, line);
                }
                Item::Bar(top, bottom) => {
                    let line = Stroke::new((self.size * 0.17).max(1.0), inks.weak.gamma_multiply(0.5));
                    painter.vline(at.x + self.size * 0.25, at.y + top..=at.y + bottom, line);
                }
                Item::CodeBack(..) => {}
            }
        }
    }

    /// What is at `p`, seen from the top left corner.
    pub fn spot(&self, p: Vec2) -> Option<Spot> {
        self.items.iter().find_map(|item| match item {
            Item::Box { rect, line, .. } if rect.expand(rect.width() * 0.2).contains(p.to_pos2()) => {
                Some(Spot::Task(*line))
            }
            Item::Text { at, galley, links, .. } if !links.is_empty() => {
                let p = p - *at;
                let row = galley.rows.iter().find(|row| row.rect().contains(p.to_pos2()))?;
                let _ = row;
                let CCursor { index, .. } = galley.cursor_from_pos(p);
                links.iter().find(|(range, _)| range.contains(&index.into())).map(|(_, link)| Spot::Link(link.clone()))
            }
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written back with simple signs: B bold, I italic, S struck, C code.
    fn show(text: &str) -> String {
        let mut spans = Vec::new();
        inline(text, &Span::default(), &mut spans);
        let one = |s: &Span| {
            let signs = [(s.bold, 'B'), (s.italic, 'I'), (s.strike, 'S'), (s.code, 'C')];
            let signs: String = signs.iter().filter(|(on, _)| *on).map(|(_, sign)| *sign).collect();
            let link = s.link.as_ref().map(|link| format!("->{link}")).unwrap_or_default();
            if signs.is_empty() && link.is_empty() { s.text.clone() } else { format!("{signs}<{}{link}>", s.text) }
        };
        spans.iter().map(one).collect()
    }

    #[test]
    fn styles() {
        assert_eq!(show("a **b** c"), "a B<b> c");
        assert_eq!(show("*a* and _b_"), "I<a> and I<b>");
        assert_eq!(show("***both***"), "BI<both>");
        assert_eq!(show("**a *b* c**"), "B<a >BI<b>B< c>");
        assert_eq!(show("*a **b** c*"), "I<a >BI<b>I< c>");
        assert_eq!(show("~~old~~ `x*y*`"), "S<old> C<x*y*>");
        assert_eq!(show("**añó** ñ"), "B<añó> ñ");
    }

    #[test]
    fn not_styles() {
        for text in ["2 * 3 * 4", "snake_case_name", "**open", "a ** b", "*", "**", "[x] y", "`", "~~", "a_b"] {
            assert_eq!(show(text), text);
        }
        assert_eq!(show(r"\*no\*"), "*no*");
        assert_eq!(show(r"end\"), r"end\");
    }

    #[test]
    fn links() {
        assert_eq!(show("see [it](https://a.b/c) now"), "see <it->https://a.b/c> now");
        assert_eq!(show("go https://a.b/c_d."), "go <https://a.b/c_d->https://a.b/c_d>.");
    }

    #[test]
    fn kinds() {
        let kinds = |text: &str| parse(text).into_iter().map(|l| (l.kind, l.depth)).collect::<Vec<_>>();
        assert_eq!(kinds("# a\n### b\n#c"), [(Kind::Heading(1), 0), (Kind::Heading(3), 0), (Kind::Paragraph, 0)]);
        assert_eq!(kinds("- a\n  - b\n\t* c"), [(Kind::Bullet, 0), (Kind::Bullet, 1), (Kind::Bullet, 2)]);
        assert_eq!(kinds("- [ ] a\n- [x] b\n1. c\n2) d"), [
            (Kind::Task(false), 0),
            (Kind::Task(true), 0),
            (Kind::Number("1.".to_owned()), 0),
            (Kind::Number("2.".to_owned()), 0),
        ]);
        assert_eq!(kinds("> q\n\n---\n```\n# x\n```\n2024 was"), [
            (Kind::Quote, 0),
            (Kind::Blank, 0),
            (Kind::Rule, 0),
            (Kind::Code, 0),
            (Kind::Paragraph, 0),
        ]);
        assert_eq!(parse("```\na\n```\n- [ ] b")[1].source, 3);
    }

    /// `[` and `]` are where the selection starts and ends.
    fn keyed(text: &str, change: Edit) -> String {
        let at = |sign| text.chars().filter(|c| *c == sign || sign == '[' || *c != '[').position(|c| c == sign).unwrap();
        let (start, end) = (at('['), at(']'));
        let mut text = text.replace(['[', ']'], "");
        let Some(picked) = edit(&mut text, start..end, change) else { return "as always".to_owned() };
        let mut chars: Vec<char> = text.chars().collect();
        chars.insert(picked.end, ']');
        chars.insert(picked.start, '[');
        chars.into_iter().collect()
    }

    #[test]
    fn styling_keys() {
        for (text, key, after) in [
            ("a [ñu] c", Edit::Bold, "a **[ñu]** c"),
            ("a **[ñu]** c", Edit::Bold, "a [ñu] c"),
            ("a [**b**] c", Edit::Bold, "a [b] c"),
            ("a [b ]c", Edit::Italic, "a *[b]* c"),
            ("a **[b]** c", Edit::Italic, "a ***[b]*** c"),
            ("a ***[b]*** c", Edit::Italic, "a **[b]** c"),
            ("a ***[b]*** c", Edit::Bold, "a *[b]* c"),
            ("a *[b]* c", Edit::Bold, "a ***[b]*** c"),
            ("a []", Edit::Bold, "a **[]**"),
            ("a **[]**", Edit::Bold, "a []"),
        ] {
            assert_eq!(keyed(text, key), after, "{text}");
        }
    }

    #[test]
    fn indenting_keys() {
        for (text, key, after) in [
            ("- a[]", Edit::Indent, "- a  []"),
            ("x[yz]", Edit::Indent, "x  []"),
            ("- [a\n- b]\n- c", Edit::Indent, "  - [a\n  - b]\n- c"),
            ("  - a[]", Edit::Outdent, "- a[]"),
            ("[]  a", Edit::Outdent, "[]a"),
            ("  - [a\n  - b]\n  - c", Edit::Outdent, "- [a\n- b]\n  - c"),
            ("a[]", Edit::Outdent, "a[]"),
            ("[]", Edit::Indent, "  []"),
        ] {
            assert_eq!(keyed(text, key), after, "{text}");
        }
    }

    #[test]
    fn list_keys() {
        for (text, key, after) in [
            ("- a[]", Edit::Enter, "- a\n- []"),
            ("* a[]b", Edit::Enter, "* a\n* []b"),
            ("  - [x] a[]", Edit::Back, "as always"),
            ("- a\n- []", Edit::Enter, "- a\n[]"),
            ("- a\n- []", Edit::Back, "- a\n[]"),
            ("- a\n  - b[]", Edit::Enter, "- a\n  - b\n  - []"),
            ("- a\n  - b\n  - []", Edit::Enter, "- a\n  - b\n- []"),
            ("1. a\n  - b\n  - []", Edit::Enter, "1. a\n  - b\n2. []"),
            ("1. a\n2. []", Edit::Indent, "1. a\n  1. []"),
            ("1. a\n  1. b\n  2. []", Edit::Outdent, "1. a\n  1. b\n2. []"),
            ("1. a\n  1. b\n2. []", Edit::Indent, "1. a\n  1. b\n  2. []"),
            ("1. a[]\n2. b\n  - x\n3. c", Edit::Enter, "1. a\n2. []\n3. b\n  - x\n4. c"),
            ("9) a[]", Edit::Enter, "9) a\n10) []"),
            ("- a\n- []b", Edit::Indent, "- a\n  - []b"),
            ("[]- a", Edit::Enter, "as always"),
            ("text[]", Edit::Enter, "as always"),
            ("text []", Edit::Back, "as always"),
            ("---[]", Edit::Enter, "as always"),
            ("- - -[]", Edit::Enter, "as always"),
            ("-[]", Edit::Enter, "as always"),
            ("2024 was[]", Edit::Enter, "as always"),
            ("```\n- a[]", Edit::Enter, "as always"),
        ] {
            assert_eq!(keyed(text, key), after, "{text}");
        }
        // The brackets of a task would be mixed up with the selection.
        let mut text = "- [x] a".to_owned();
        assert_eq!(edit(&mut text, 7..7, Edit::Enter), Some(14..14));
        assert_eq!(text, "- [x] a\n- [ ] ");
        assert_eq!(edit(&mut text, 14..14, Edit::Enter), Some(8..8));
        assert_eq!(text, "- [x] a\n");
    }

    #[test]
    fn ticking() {
        let text = "- [ ] a [x]\n- [x] b";
        assert_eq!(toggle(text, 0), "- [x] a [x]\n- [x] b");
        assert_eq!(toggle(text, 1), "- [ ] a [x]\n- [ ] b");
        assert_eq!(toggle(text, 9), text);
    }
}
