//! The book document.
//!
//! A book is a single Loro CRDT document, which is what makes simultaneous
//! editing and history work without any coordinating server:
//!
//! ```text
//! meta      map   { id, title, created }
//! chapters  map   chapter-id -> map { title, order }
//! pages     map   page-id    -> map { title, chapter, order }
//! p:<page>  map   element-id -> map { kind, x, y, w, h, ..., text: Text }
//! blobs     map   hash -> bytes            (images)
//! versions  map   version-id -> map { name, author, ts, f }
//! ```
//!
//! Every property is last-writer-wins per key, text bodies are real
//! character-merging text, so two people can restyle, move and type in the
//! same element without clobbering each other.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use egui::Color32;
use loro::{
    Container, ExportMode, Frontiers, LoroDoc, LoroMap, LoroText, LoroValue, Subscription,
    UndoManager, UpdateOptions, ValueOrContainer,
};
use serde::{Deserialize, Serialize};

use crate::i18n::{t, tf};
use crate::grid::{Cell, Grid, MOST_CELLS};
use crate::settings::books_dir;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn new_id() -> String {
    format!("{:016x}", rand::random::<u64>())
}

// ------------------------------------------------------------------ elements

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Stroke,
    Rect,
    Ellipse,
    Diamond,
    Line,
    Arrow,
    Text,
    /// A note with formatting, written as Markdown.
    Doc,
    /// Cells to put things in, such as a game board.
    Grid,
    Image,
    UiWindow,
    UiButton,
    UiInput,
    UiCheck,
    UiRadio,
    UiToggle,
    UiDropdown,
    UiSlider,
    UiProgress,
    UiTabs,
    UiPanel,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Stroke => "stroke",
            Kind::Rect => "rect",
            Kind::Ellipse => "ellipse",
            Kind::Diamond => "diamond",
            Kind::Line => "line",
            Kind::Arrow => "arrow",
            Kind::Text => "text",
            Kind::Doc => "doc",
            Kind::Grid => "grid",
            Kind::Image => "image",
            Kind::UiWindow => "ui-window",
            Kind::UiButton => "ui-button",
            Kind::UiInput => "ui-input",
            Kind::UiCheck => "ui-check",
            Kind::UiRadio => "ui-radio",
            Kind::UiToggle => "ui-toggle",
            Kind::UiDropdown => "ui-dropdown",
            Kind::UiSlider => "ui-slider",
            Kind::UiProgress => "ui-progress",
            Kind::UiTabs => "ui-tabs",
            Kind::UiPanel => "ui-panel",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "stroke" => Kind::Stroke,
            "rect" => Kind::Rect,
            "ellipse" => Kind::Ellipse,
            "diamond" => Kind::Diamond,
            "line" => Kind::Line,
            "arrow" => Kind::Arrow,
            "text" => Kind::Text,
            // Sticky notes, from before 0.5: see `from_sticky_note`.
            "doc" | "note" => Kind::Doc,
            "grid" => Kind::Grid,
            "image" => Kind::Image,
            "ui-window" => Kind::UiWindow,
            "ui-button" => Kind::UiButton,
            "ui-input" => Kind::UiInput,
            "ui-check" => Kind::UiCheck,
            "ui-radio" => Kind::UiRadio,
            "ui-toggle" => Kind::UiToggle,
            "ui-dropdown" => Kind::UiDropdown,
            "ui-slider" => Kind::UiSlider,
            "ui-progress" => Kind::UiProgress,
            "ui-tabs" => Kind::UiTabs,
            "ui-panel" => Kind::UiPanel,
            _ => return None,
        })
    }

    /// Lines are defined by two end points rather than a box.
    pub fn is_linear(self) -> bool {
        matches!(self, Kind::Line | Kind::Arrow)
    }

    /// Whether double-clicking the element edits its text.
    pub fn has_text(self) -> bool {
        !matches!(
            self,
            Kind::Stroke | Kind::Line | Kind::Arrow | Kind::Image | Kind::Grid | Kind::UiSlider | Kind::UiProgress
        )
    }

    /// Whether a fill colour shows on this kind.
    pub fn takes_fill(self) -> bool {
        matches!(
            self,
            Kind::Rect
                | Kind::Ellipse
                | Kind::Diamond
                | Kind::Doc
                | Kind::Grid
                | Kind::UiWindow
                | Kind::UiPanel
                | Kind::UiTabs
        )
    }

    /// Paper to write on: always solid, and filled as a whole.
    pub fn is_paper(self) -> bool {
        self == Kind::Doc
    }

    pub fn is_widget(self) -> bool {
        self.as_str().starts_with("ui-")
    }

    /// Whether `Element::value` means "on or off" for this kind.
    pub fn is_switch(self) -> bool {
        matches!(self, Kind::UiCheck | Kind::UiRadio | Kind::UiToggle)
    }

    /// Whether `Element::value` is a level between 0 and 1.
    pub fn is_level(self) -> bool {
        matches!(self, Kind::UiSlider | Kind::UiProgress)
    }

    /// What a freshly placed widget of this kind shows.
    pub fn default_value(self) -> f32 {
        match self {
            Kind::UiCheck | Kind::UiRadio | Kind::UiToggle => 1.0,
            Kind::UiSlider => 0.4,
            Kind::UiProgress => 0.6,
            _ => 0.0,
        }
    }

    /// A plain-language name, used in exports.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Stroke => "Freehand stroke",
            Kind::Rect => "Rectangle",
            Kind::Ellipse => "Ellipse",
            Kind::Diamond => "Diamond",
            Kind::Line => "Line",
            Kind::Arrow => "Arrow",
            Kind::Text => "Text",
            Kind::Doc => "Formatted note",
            Kind::Grid => "Grid",
            Kind::Image => "Picture",
            Kind::UiWindow => "Window",
            Kind::UiButton => "Button",
            Kind::UiInput => "Text field",
            Kind::UiCheck => "Checkbox",
            Kind::UiRadio => "Radio button",
            Kind::UiToggle => "Toggle",
            Kind::UiDropdown => "Dropdown",
            Kind::UiSlider => "Slider",
            Kind::UiProgress => "Progress bar",
            Kind::UiTabs => "Tabs",
            Kind::UiPanel => "Panel",
        }
    }

    /// Containers hold whatever is dropped inside them: move the container
    /// and its contents come along.
    pub fn is_container(self) -> bool {
        self.confines() || self == Kind::Grid
    }

    /// Containers that keep their contents in: they are cut off at the edge,
    /// and only leave with Alt held. Things come and go freely on a grid.
    pub fn confines(self) -> bool {
        matches!(self, Kind::UiWindow | Kind::UiPanel | Kind::UiTabs)
    }
}

/// One thing on a page. Coordinates are in page ("world") units.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: String,
    pub kind: Kind,
    /// Origin. For lines this is the start point and `(w, h)` is the vector
    /// to the end point (so both may be negative).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub stroke: Color32,
    pub fill: Option<Color32>,
    pub width: f32,
    pub font: f32,
    /// Paint order; higher is on top.
    pub z: f64,
    pub text: String,
    /// Freehand points, normalised to the element box (0..1).
    pub points: Vec<[f32; 2]>,
    /// How hard the pen was pressed at each of the points (0..255), or empty
    /// for lines that are equally wide all along.
    pub pressure: Vec<u8>,
    /// Key into the book's blob store (images).
    pub blob: String,
    /// Id of the container this element sits in, or empty.
    pub parent: String,
    /// Widget state: on/off for checkboxes, radio buttons and toggles, the
    /// level (0..1) of sliders and progress bars, the selected tab of tabs.
    pub value: f32,
    /// Widget drawn greyed out.
    pub disabled: bool,
    /// The cells, if this is a grid.
    pub grid: Grid,
}

impl Element {
    pub fn new(kind: Kind) -> Self {
        Self {
            id: new_id(),
            kind,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            stroke: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            fill: None,
            width: 2.0,
            font: 16.0,
            z: 0.0,
            text: String::new(),
            points: Vec::new(),
            pressure: Vec::new(),
            blob: String::new(),
            parent: String::new(),
            value: kind.default_value(),
            disabled: false,
            grid: Grid::default(),
        }
    }

    /// Bounding box with positive size.
    pub fn rect(&self) -> egui::Rect {
        egui::Rect::from_two_pos(
            egui::pos2(self.x, self.y),
            egui::pos2(self.x + self.w, self.y + self.h),
        )
    }
}

fn pack_color(c: Color32) -> i64 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    ((r as i64) << 24) | ((g as i64) << 16) | ((b as i64) << 8) | a as i64
}

fn unpack_color(v: i64) -> Color32 {
    Color32::from_rgba_unmultiplied((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn pack_points(points: &[[f32; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(points.len() * 8);
    for p in points {
        out.extend_from_slice(&p[0].to_le_bytes());
        out.extend_from_slice(&p[1].to_le_bytes());
    }
    out
}

fn unpack_points(bytes: &[u8]) -> Vec<[f32; 2]> {
    bytes
        .chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                f32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            ]
        })
        .collect()
}

// ------------------------------------------------------- LoroValue plumbing

fn field<'a>(v: &'a LoroValue, key: &str) -> Option<&'a LoroValue> {
    match v {
        LoroValue::Map(m) => m.get(key),
        _ => None,
    }
}

fn f64_of(v: &LoroValue, key: &str) -> f64 {
    match field(v, key) {
        Some(LoroValue::Double(d)) => *d,
        Some(LoroValue::I64(i)) => *i as f64,
        _ => 0.0,
    }
}

fn i64_of(v: &LoroValue, key: &str) -> Option<i64> {
    match field(v, key) {
        Some(LoroValue::I64(i)) => Some(*i),
        Some(LoroValue::Double(d)) => Some(*d as i64),
        _ => None,
    }
}

fn str_of(v: &LoroValue, key: &str) -> String {
    match field(v, key) {
        Some(LoroValue::String(s)) => (**s).clone(),
        _ => String::new(),
    }
}

fn bytes_of(v: &LoroValue, key: &str) -> Vec<u8> {
    match field(v, key) {
        Some(LoroValue::Binary(b)) => (**b).clone(),
        _ => Vec::new(),
    }
}

fn entries(v: &LoroValue) -> Vec<(&String, &LoroValue)> {
    match v {
        LoroValue::Map(m) => m.iter().collect(),
        _ => Vec::new(),
    }
}

fn child_map(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key) {
        Some(ValueOrContainer::Container(Container::Map(m))) => Some(m),
        _ => None,
    }
}

fn child_or_new(map: &LoroMap, key: &str) -> Option<LoroMap> {
    child_map(map, key).or_else(|| map.insert_container(key, LoroMap::new()).ok())
}

/// Sticky notes became formatted notes. They keep the colours they showed:
/// yellow paper unless they were filled, and an ink that suited it.
fn from_sticky_note(el: &mut Element) {
    let paper = el.fill.unwrap_or(Color32::from_rgb(0xFF, 0xF2, 0xA8));
    el.fill = Some(paper);
    el.stroke = crate::canvas::note_ink(paper);
}

/// Write only when the value actually changes, so no-op edits create no
/// history and no network traffic.
fn set(map: &LoroMap, key: &str, value: impl Into<LoroValue>) {
    let value = value.into();
    if let Some(ValueOrContainer::Value(old)) = map.get(key) {
        if old == value {
            return;
        }
    }
    let _ = map.insert(key, value);
}

/// Every coloured cell is stored by itself, so that two people can colour
/// different ones at the same time.
const CELL: &str = "cell:";

fn grid_from_value(v: &LoroValue) -> Grid {
    let count = |key| i64_of(v, key).map(|n| n.clamp(1, MOST_CELLS as i64) as u16);
    let cell = |(key, color): (&String, &LoroValue)| {
        let (col, row) = key.strip_prefix(CELL)?.split_once(',')?;
        let LoroValue::I64(color) = color else { return None };
        Some(((col.parse().ok()?, row.parse().ok()?), unpack_color(*color)))
    };
    let usual = Grid::default();
    Grid {
        cols: count("cols").unwrap_or(usual.cols),
        rows: count("rows").unwrap_or(usual.rows),
        names: matches!(field(v, "names"), Some(LoroValue::Bool(true))),
        cells: entries(v).into_iter().filter_map(cell).collect(),
    }
}

fn put_grid(m: &LoroMap, grid: &Grid) {
    set(m, "cols", grid.cols as i64);
    set(m, "rows", grid.rows as i64);
    set(m, "names", grid.names);
    let old = grid_from_value(&m.get_value());
    for cell in old.cells.keys().filter(|cell| !grid.cells.contains_key(cell)) {
        let _ = m.delete(&format!("{CELL}{},{}", cell.0, cell.1));
    }
    for ((col, row), color) in &grid.cells {
        set(m, &format!("{CELL}{col},{row}"), pack_color(*color));
    }
}

fn element_from_value(id: &str, v: &LoroValue) -> Option<Element> {
    let name = str_of(v, "kind");
    let kind = Kind::parse(&name)?;
    let fill = i64_of(v, "fill").filter(|f| *f >= 0).map(unpack_color);
    let mut el = Element {
        id: id.to_owned(),
        kind,
        x: f64_of(v, "x") as f32,
        y: f64_of(v, "y") as f32,
        w: f64_of(v, "w") as f32,
        h: f64_of(v, "h") as f32,
        stroke: unpack_color(i64_of(v, "stroke").unwrap_or(0x1E1E1EFF)),
        fill,
        width: f64_of(v, "width") as f32,
        font: (f64_of(v, "font") as f32).max(6.0),
        z: f64_of(v, "z"),
        text: str_of(v, "text"),
        points: unpack_points(&bytes_of(v, "pts")),
        // Lines from before pens were felt are even.
        pressure: bytes_of(v, "press").to_vec(),
        blob: str_of(v, "blob"),
        parent: str_of(v, "parent"),
        // Widgets made before state existed keep the look they had.
        value: match field(v, "value") {
            Some(_) => f64_of(v, "value") as f32,
            None => kind.default_value(),
        },
        disabled: matches!(field(v, "disabled"), Some(LoroValue::Bool(true))),
        grid: if kind == Kind::Grid { grid_from_value(v) } else { Grid::default() },
    };
    if name == "note" {
        from_sticky_note(&mut el);
    }
    Some(el)
}

// ------------------------------------------------------------------ outline

#[derive(Clone, Debug)]
pub struct PageInfo {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    /// Id of the section this one is in; empty at the top.
    pub parent: String,
    /// 0 for top-level sections, 1 for sections inside those, and so on.
    pub depth: usize,
    /// Only the pages directly in this section.
    pub pages: Vec<PageInfo>,
}

/// The section with this id and everything nested in it, as a slice of the
/// outline.
pub fn branch<'a>(outline: &'a [Chapter], id: &str) -> &'a [Chapter] {
    let Some(start) = outline.iter().position(|c| c.id == id) else { return &[] };
    let depth = outline[start].depth;
    let len = outline[start + 1..].iter().take_while(|c| c.depth > depth).count();
    &outline[start..=start + len]
}

/// A remark attached to a page or a section, kept outside the page itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub id: String,
    /// Id of the page or section it is attached to.
    pub target: String,
    pub author: String,
    pub color: [u8; 3],
    pub ts: i64,
    pub text: String,
    pub resolved: bool,
}

#[derive(Clone, Debug)]
pub struct Version {
    pub id: String,
    pub name: String,
    pub author: String,
    pub ts: i64,
    frontiers: Vec<u8>,
}

/// Order sections so that each is followed by the ones nested in it. Expects
/// them sorted; a section whose parent is gone, or that ended up inside itself
/// through simultaneous moves, is shown at the top.
fn nest(mut rest: Vec<Chapter>) -> Vec<Chapter> {
    fn take(rest: &mut Vec<Chapter>, out: &mut Vec<Chapter>, mut chapter: Chapter, depth: usize) {
        let id = chapter.id.clone();
        chapter.depth = depth;
        out.push(chapter);
        while let Some(i) = rest.iter().position(|c| c.parent == id) {
            let child = rest.remove(i);
            take(rest, out, child, depth + 1);
        }
    }
    let ids: Vec<String> = rest.iter().map(|c| c.id.clone()).collect();
    for chapter in &mut rest {
        if !ids.contains(&chapter.parent) {
            chapter.parent.clear();
        }
    }
    let mut out = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        let i = rest.iter().position(|c| c.parent.is_empty()).unwrap_or(0);
        let mut top = rest.remove(i);
        top.parent.clear();
        take(&mut rest, &mut out, top, 0);
    }
    out
}

/// Lightweight listing entry, stored next to the book so the library screen
/// never has to load whole documents.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BookInfo {
    pub id: String,
    pub title: String,
    pub modified: i64,
    pub pages: usize,
    /// Small PNG, kept in a file of its own. Empty means none.
    #[serde(skip)]
    pub icon: Vec<u8>,
}

// --------------------------------------------------------------------- book

pub struct Book {
    pub id: String,
    doc: LoroDoc,
    undo: UndoManager,
    outbox: Arc<Mutex<Vec<Vec<u8>>>>,
    _sub: Subscription,
    /// Bumped on every local or remote change; UI caches key off this.
    pub rev: u64,
    /// Has changes not yet written to disk.
    pub dirty: bool,
}

fn book_path(id: &str) -> PathBuf {
    books_dir().join(format!("{id}.flyleaf"))
}

/// Changes made from outside the app (by an assistant) wait here until the
/// app merges them, so two programs never write the same book file.
fn inbox_dir(id: &str) -> PathBuf {
    books_dir().join(format!("{id}.inbox"))
}

fn inbox_files(id: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(inbox_dir(id))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("update"))
        .collect();
    files.sort();
    files
}

fn icon_path(id: &str) -> PathBuf {
    books_dir().join(format!("{id}.png"))
}

fn info_path(id: &str) -> PathBuf {
    books_dir().join(format!("{id}.json"))
}

impl Book {
    fn wrap(doc: LoroDoc) -> Result<Book> {
        doc.set_record_timestamp(true);
        let id = str_of(&doc.get_map("meta").get_deep_value(), "id");
        if id.is_empty() {
            return Err(anyhow!(t("not a Flyleaf book")));
        }
        let outbox: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let sink = outbox.clone();
        let sub = doc.subscribe_local_update(Box::new(move |bytes| {
            if let Ok(mut queue) = sink.lock() {
                queue.push(bytes.clone());
            }
            true
        }));
        let mut undo = UndoManager::new(&doc);
        undo.set_merge_interval(400);
        Ok(Book { id, doc, undo, outbox, _sub: sub, rev: 1, dirty: false })
    }

    /// A fresh book with one chapter and one empty page.
    pub fn create(title: &str) -> Result<Book> {
        let doc = LoroDoc::new();
        let meta = doc.get_map("meta");
        meta.insert("id", new_id().as_str())?;
        meta.insert("title", title)?;
        meta.insert("created", now_ms())?;
        doc.commit();
        let mut book = Book::wrap(doc)?;
        let chapter = book.add_chapter(t("Section 1"), "");
        book.add_page(&chapter, t("Page 1"));
        book.commit();
        // Creation is not something to undo or to broadcast.
        book.undo = UndoManager::new(&book.doc);
        book.undo.set_merge_interval(400);
        book.take_outbox();
        Ok(book)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Book> {
        let doc = LoroDoc::from_snapshot(bytes).map_err(|e| anyhow!("{e}"))?;
        Book::wrap(doc)
    }

    pub fn load(id: &str) -> Result<Book> {
        let bytes = std::fs::read(book_path(id))?;
        Book::from_bytes(&bytes)
    }

    /// Open a book for reading from outside the app, including queued
    /// changes that the app has not merged yet. Never writes the book file.
    pub fn load_with_inbox(id: &str) -> Result<Book> {
        let mut book = Book::load(id)?;
        for path in inbox_files(id) {
            if let Ok(bytes) = std::fs::read(&path) {
                let _ = book.import(&bytes);
            }
        }
        book.dirty = false;
        Ok(book)
    }

    /// Queue the changes just made (from outside the app) for the app to
    /// merge, instead of saving the book file.
    pub fn queue_external(&mut self) -> Result<()> {
        self.commit();
        let dir = inbox_dir(&self.id);
        std::fs::create_dir_all(&dir)?;
        for update in self.take_outbox() {
            let name = format!("{:020}-{}", now_ms(), new_id());
            let tmp = dir.join(format!("{name}.tmp"));
            std::fs::write(&tmp, &update)?;
            std::fs::rename(&tmp, dir.join(format!("{name}.update")))?;
        }
        self.dirty = false;
        Ok(())
    }

    /// Merge queued outside changes into this book and save it. Returns the
    /// merged updates so a host can pass them on to its guests.
    pub fn absorb_inbox(&mut self) -> Vec<Vec<u8>> {
        let files = inbox_files(&self.id);
        if files.is_empty() {
            return Vec::new();
        }
        let mut merged = Vec::new();
        let mut done = Vec::new();
        for path in files {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            // A file that cannot be merged would never go away: drop it too.
            if self.import(&bytes).is_ok() {
                merged.push(bytes);
            }
            done.push(path);
        }
        // Only forget the queue once its content is safely in the book file.
        if self.save().is_ok() {
            for path in done {
                let _ = std::fs::remove_file(path);
            }
            let _ = std::fs::remove_dir(inbox_dir(&self.id));
        }
        merged
    }

    pub fn exists(id: &str) -> bool {
        book_path(id).exists()
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.doc.commit();
        self.doc.export(ExportMode::snapshot()).unwrap_or_default()
    }

    /// Everything this replica knows, as an update blob another replica of
    /// the same book can merge.
    pub fn all_updates(&self) -> Vec<u8> {
        self.doc.commit();
        self.doc.export(ExportMode::all_updates()).unwrap_or_default()
    }

    pub fn save(&mut self) -> Result<()> {
        let bytes = self.snapshot();
        let path = book_path(&self.id);
        let tmp = path.with_extension("flyleaf.tmp");
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, &path)?;
        let info = BookInfo {
            id: self.id.clone(),
            title: self.title(),
            modified: now_ms(),
            pages: self.outline().iter().map(|c| c.pages.len()).sum(),
            icon: self.icon(),
        };
        if info.icon.is_empty() {
            let _ = std::fs::remove_file(icon_path(&self.id));
        } else if std::fs::read(icon_path(&self.id)).ok().as_ref() != Some(&info.icon) {
            std::fs::write(icon_path(&self.id), &info.icon)?;
        }
        std::fs::write(info_path(&self.id), serde_json::to_vec(&info)?)?;
        self.dirty = false;
        Ok(())
    }

    /// Finish the current batch of edits: one undo step, one network update.
    pub fn commit(&mut self) {
        self.doc.commit();
        self.rev += 1;
        self.dirty = true;
    }

    /// Merge changes made elsewhere.
    pub fn import(&mut self, bytes: &[u8]) -> Result<()> {
        self.doc.import(bytes).map_err(|e| anyhow!("{e}"))?;
        self.rev += 1;
        self.dirty = true;
        Ok(())
    }

    /// Local updates produced since the last call, ready to send to peers.
    pub fn take_outbox(&mut self) -> Vec<Vec<u8>> {
        self.outbox.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
    }

    /// Between `true` and `false`, all that is done here is undone at once.
    pub fn undo_together(&mut self, on: bool) {
        self.undo.group_end();
        if on {
            let _ = self.undo.group_start();
        }
    }

    pub fn undo(&mut self) {
        self.undo.group_end();
        self.doc.commit();
        if self.undo.undo().unwrap_or(false) {
            self.commit();
        }
    }

    pub fn redo(&mut self) {
        self.doc.commit();
        if self.undo.redo().unwrap_or(false) {
            self.commit();
        }
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    // ------------------------------------------------------------- outline

    pub fn title(&self) -> String {
        str_of(&self.doc.get_map("meta").get_deep_value(), "title")
    }

    pub fn set_title(&mut self, title: &str) {
        set(&self.doc.get_map("meta"), "title", title);
        self.commit();
    }

    /// The book's icon as a small PNG; empty when it has none.
    pub fn icon(&self) -> Vec<u8> {
        match self.doc.get_map("meta").get("icon") {
            Some(ValueOrContainer::Value(LoroValue::Binary(b))) => (*b).clone(),
            _ => Vec::new(),
        }
    }

    /// Set the icon; an empty one removes it.
    pub fn set_icon(&mut self, png: Vec<u8>) {
        set(&self.doc.get_map("meta"), "icon", png);
        self.commit();
    }

    /// All sections, each followed by the sections nested in it.
    pub fn outline(&self) -> Vec<Chapter> {
        let chapters = self.doc.get_map("chapters").get_deep_value();
        let pages = self.doc.get_map("pages").get_deep_value();

        let mut out: Vec<(f64, Chapter)> = entries(&chapters)
            .into_iter()
            .map(|(id, v)| {
                let chapter = Chapter {
                    id: id.clone(),
                    title: str_of(v, "title"),
                    parent: str_of(v, "parent"),
                    depth: 0,
                    pages: Vec::new(),
                };
                (f64_of(v, "order"), chapter)
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        let mut out = nest(out.into_iter().map(|(_, c)| c).collect());

        let mut all: Vec<(f64, String, PageInfo)> = entries(&pages)
            .into_iter()
            .map(|(id, v)| {
                let page = PageInfo { id: id.clone(), title: str_of(v, "title") };
                (f64_of(v, "order"), str_of(v, "chapter"), page)
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.2.id.cmp(&b.2.id)));
        for (_, chapter_id, page) in all {
            // A page whose chapter was deleted by someone else at the same
            // moment is kept, under the first chapter.
            let idx = out.iter().position(|c| c.id == chapter_id).unwrap_or(0);
            if let Some(chapter) = out.get_mut(idx) {
                chapter.pages.push(page);
            }
        }
        out
    }

    fn next_order(&self, root: &str) -> f64 {
        let v = self.doc.get_map(root).get_deep_value();
        entries(&v).iter().map(|(_, e)| f64_of(e, "order")).fold(0.0, f64::max) + 1.0
    }

    /// Add a section inside `parent`, or at the top when that is empty.
    pub fn add_chapter(&mut self, title: &str, parent: &str) -> String {
        let id = new_id();
        let order = self.next_order("chapters");
        if let Some(m) = child_or_new(&self.doc.get_map("chapters"), &id) {
            set(&m, "title", title);
            set(&m, "parent", parent);
            set(&m, "order", order);
        }
        self.commit();
        id
    }

    /// Put a section inside another (or at the top), after what is there.
    pub fn move_chapter_into(&mut self, id: &str, parent: &str) {
        let outline = self.outline();
        if branch(&outline, id).iter().any(|c| c.id == parent) {
            return;
        }
        let order = self.next_order("chapters");
        if let Some(m) = child_map(&self.doc.get_map("chapters"), id) {
            set(&m, "parent", parent);
            set(&m, "order", order);
        }
        self.commit();
    }

    /// Move a section one place up or down among its neighbours.
    pub fn move_chapter(&mut self, id: &str, delta: i32) {
        let outline = self.outline();
        let Some(me) = outline.iter().find(|c| c.id == id) else { return };
        let siblings: Vec<&Chapter> =
            outline.iter().filter(|c| c.parent == me.parent && c.depth == me.depth).collect();
        let at = siblings.iter().position(|c| c.id == id).unwrap_or(0) as i32 + delta;
        if let Some(other) = usize::try_from(at).ok().and_then(|i| siblings.get(i)) {
            self.swap_order("chapters", id, &other.id);
            self.commit();
        }
    }

    /// Put a page at the end of another section.
    pub fn move_page_to(&mut self, id: &str, chapter: &str) {
        let order = self.next_order("pages");
        if let Some(m) = child_map(&self.doc.get_map("pages"), id) {
            set(&m, "chapter", chapter);
            set(&m, "order", order);
        }
        self.commit();
    }

    fn swap_order(&self, root: &str, a: &str, b: &str) {
        let map = self.doc.get_map(root);
        let v = map.get_deep_value();
        let order = |id: &str| field(&v, id).map(|e| f64_of(e, "order")).unwrap_or(0.0);
        if let (Some(ma), Some(mb)) = (child_map(&map, a), child_map(&map, b)) {
            set(&ma, "order", order(b));
            set(&mb, "order", order(a));
        }
    }

    pub fn add_page(&mut self, chapter: &str, title: &str) -> String {
        let id = new_id();
        let order = self.next_order("pages");
        if let Some(m) = child_or_new(&self.doc.get_map("pages"), &id) {
            set(&m, "title", title);
            set(&m, "chapter", chapter);
            set(&m, "order", order);
        }
        self.commit();
        id
    }

    pub fn rename_chapter(&mut self, id: &str, title: &str) {
        if let Some(m) = child_map(&self.doc.get_map("chapters"), id) {
            set(&m, "title", title);
        }
        self.commit();
    }

    pub fn rename_page(&mut self, id: &str, title: &str) {
        if let Some(m) = child_map(&self.doc.get_map("pages"), id) {
            set(&m, "title", title);
        }
        self.commit();
    }

    pub fn delete_page(&mut self, id: &str) {
        let _ = self.doc.get_map("pages").delete(id);
        self.drop_comments(&[id]);
        self.commit();
    }

    pub fn delete_chapter(&mut self, id: &str) {
        let pages = self.doc.get_map("pages");
        let chapters = self.doc.get_map("chapters");
        let mut gone = Vec::new();
        // The section, the sections nested in it, and all their pages.
        for chapter in branch(&self.outline(), id) {
            for page in &chapter.pages {
                let _ = pages.delete(&page.id);
                gone.push(page.id.clone());
            }
            let _ = chapters.delete(&chapter.id);
            gone.push(chapter.id.clone());
        }
        let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
        self.drop_comments(&gone);
        self.commit();
    }

    /// Move a page one slot up (`delta = -1`) or down (`delta = 1`) inside
    /// its chapter.
    pub fn move_page(&mut self, id: &str, delta: i32) {
        let pages_map = self.doc.get_map("pages");
        let orders = pages_map.get_deep_value();
        for chapter in self.outline() {
            let Some(idx) = chapter.pages.iter().position(|p| p.id == id) else { continue };
            let other = idx as i32 + delta;
            if other < 0 || other as usize >= chapter.pages.len() {
                return;
            }
            let other_id = &chapter.pages[other as usize].id;
            let a = field(&orders, id).map(|v| f64_of(v, "order")).unwrap_or(0.0);
            let b = field(&orders, other_id).map(|v| f64_of(v, "order")).unwrap_or(0.0);
            if let (Some(ma), Some(mb)) =
                (child_map(&pages_map, id), child_map(&pages_map, other_id))
            {
                set(&ma, "order", b);
                set(&mb, "order", a);
            }
        }
        self.commit();
    }

    // ------------------------------------------------------------ elements

    fn page_map(&self, page: &str) -> LoroMap {
        self.doc.get_map(format!("p:{page}").as_str())
    }

    /// All elements of a page in paint order.
    pub fn elements(&self, page: &str) -> Vec<Element> {
        let v = self.page_map(page).get_deep_value();
        let mut out: Vec<Element> = entries(&v)
            .into_iter()
            .filter_map(|(id, e)| element_from_value(id, e))
            .collect();
        out.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Create or update an element. Does not commit.
    pub fn put_element(&mut self, page: &str, el: &Element) {
        let pm = self.page_map(page);
        let Some(m) = child_or_new(&pm, &el.id) else { return };
        set(&m, "kind", el.kind.as_str());
        set(&m, "x", el.x as f64);
        set(&m, "y", el.y as f64);
        set(&m, "w", el.w as f64);
        set(&m, "h", el.h as f64);
        set(&m, "stroke", pack_color(el.stroke));
        set(&m, "fill", el.fill.map(pack_color).unwrap_or(-1));
        set(&m, "width", el.width as f64);
        set(&m, "font", el.font as f64);
        set(&m, "z", el.z);
        set(&m, "parent", el.parent.as_str());
        if el.kind.is_widget() {
            set(&m, "value", el.value as f64);
            set(&m, "disabled", el.disabled);
        }
        if el.kind == Kind::Grid {
            put_grid(&m, &el.grid);
        }
        if !el.blob.is_empty() {
            set(&m, "blob", el.blob.as_str());
        }
        if !el.points.is_empty() {
            set(&m, "pts", pack_points(&el.points));
        }
        if !el.pressure.is_empty() {
            set(&m, "press", el.pressure.clone());
        }
        let text = match m.get("text") {
            Some(ValueOrContainer::Container(Container::Text(t))) => Some(t),
            _ => m.insert_container("text", LoroText::new()).ok(),
        };
        if let Some(text) = text {
            if text.to_string() != el.text {
                let _ = text.update(&el.text, UpdateOptions::default());
            }
        }
    }

    /// Update just the text body (character-level merge). Does not commit.
    pub fn set_text(&mut self, page: &str, id: &str, new_text: &str) {
        let Some(m) = child_map(&self.page_map(page), id) else { return };
        if let Some(ValueOrContainer::Container(Container::Text(t))) = m.get("text") {
            if t.to_string() != new_text {
                let _ = t.update(new_text, UpdateOptions::default());
            }
        }
    }

    /// Does not commit.
    pub fn delete_element(&mut self, page: &str, id: &str) {
        let _ = self.page_map(page).delete(id);
    }

    // --------------------------------------------------------------- blobs

    pub fn add_blob(&mut self, bytes: Vec<u8>) -> String {
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let blobs = self.doc.get_map("blobs");
        if blobs.get(&hash).is_none() {
            let _ = blobs.insert(&hash, bytes);
        }
        hash
    }

    pub fn blob(&self, hash: &str) -> Option<Vec<u8>> {
        match self.doc.get_map("blobs").get(hash) {
            Some(ValueOrContainer::Value(LoroValue::Binary(b))) => Some((*b).clone()),
            _ => None,
        }
    }

    // ------------------------------------------------------------ comments

    /// Every comment in the book, oldest first.
    pub fn comments(&self) -> Vec<Comment> {
        let v = self.doc.get_map("comments").get_deep_value();
        let mut out: Vec<Comment> = entries(&v)
            .into_iter()
            .map(|(id, e)| {
                let rgb = i64_of(e, "color").unwrap_or(0x6B7280);
                Comment {
                    id: id.clone(),
                    target: str_of(e, "target"),
                    author: str_of(e, "author"),
                    color: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
                    ts: i64_of(e, "ts").unwrap_or(0),
                    text: str_of(e, "text"),
                    resolved: matches!(field(e, "resolved"), Some(LoroValue::Bool(true))),
                }
            })
            .collect();
        out.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Attach a comment to a page or section.
    pub fn add_comment(&mut self, target: &str, author: &str, color: [u8; 3], text: &str) {
        if let Some(m) = child_or_new(&self.doc.get_map("comments"), &new_id()) {
            let rgb = (color[0] as i64) << 16 | (color[1] as i64) << 8 | color[2] as i64;
            set(&m, "target", target);
            set(&m, "author", author);
            set(&m, "color", rgb);
            set(&m, "ts", now_ms());
            set(&m, "text", text);
            set(&m, "resolved", false);
        }
        self.commit();
    }

    pub fn resolve_comment(&mut self, id: &str, resolved: bool) {
        if let Some(m) = child_map(&self.doc.get_map("comments"), id) {
            set(&m, "resolved", resolved);
        }
        self.commit();
    }

    pub fn delete_comment(&mut self, id: &str) {
        let _ = self.doc.get_map("comments").delete(id);
        self.commit();
    }

    /// Remove the comments attached to things that are being deleted. Does
    /// not commit.
    fn drop_comments(&mut self, targets: &[&str]) {
        let map = self.doc.get_map("comments");
        for comment in self.comments() {
            if targets.contains(&comment.target.as_str()) {
                let _ = map.delete(&comment.id);
            }
        }
    }

    // ------------------------------------------------------------ versions

    /// Named checkpoints, newest first.
    pub fn versions(&self) -> Vec<Version> {
        let v = self.doc.get_map("versions").get_deep_value();
        let mut out: Vec<Version> = entries(&v)
            .into_iter()
            .map(|(id, e)| Version {
                id: id.clone(),
                name: str_of(e, "name"),
                author: str_of(e, "author"),
                ts: i64_of(e, "ts").unwrap_or(0),
                frontiers: bytes_of(e, "f"),
            })
            .collect();
        out.sort_by(|a, b| b.ts.cmp(&a.ts));
        out
    }

    fn write_version(&self, v: &Version) {
        if let Some(m) = child_or_new(&self.doc.get_map("versions"), &v.id) {
            set(&m, "name", v.name.as_str());
            set(&m, "author", v.author.as_str());
            set(&m, "ts", v.ts);
            set(&m, "f", v.frontiers.clone());
        }
    }

    /// Record the current state of the whole book as a named version.
    pub fn create_version(&mut self, name: &str, author: &str) {
        self.doc.commit();
        let version = Version {
            id: new_id(),
            name: name.to_owned(),
            author: author.to_owned(),
            ts: now_ms(),
            frontiers: self.doc.oplog_frontiers().encode(),
        };
        self.write_version(&version);
        self.commit();
    }

    pub fn delete_version(&mut self, id: &str) {
        let _ = self.doc.get_map("versions").delete(id);
        self.commit();
    }

    /// Bring the book back to a version. This is itself a normal edit (it
    /// appends the inverse changes), so it syncs to collaborators. The
    /// list of versions stays as it is.
    pub fn restore_version(&mut self, id: &str) -> Result<()> {
        let target = self
            .versions()
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| anyhow!(t("version not found")))?;
        let frontiers = Frontiers::decode(&target.frontiers).map_err(|e| anyhow!("{e}"))?;
        self.commit();
        let keep = self.versions();
        self.doc.revert_to(&frontiers).map_err(|e| anyhow!("{e}"))?;
        // Reverting also rolled back the version list; put it back.
        for version in &keep {
            self.write_version(version);
        }
        self.commit();
        Ok(())
    }

    /// Save a version as a separate, independent book. Returns its id.
    pub fn fork_version(&self, id: &str) -> Result<String> {
        let target = self
            .versions()
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| anyhow!(t("version not found")))?;
        let frontiers = Frontiers::decode(&target.frontiers).map_err(|e| anyhow!("{e}"))?;
        let doc = self.doc.fork_at(&frontiers).map_err(|e| anyhow!("{e}"))?;
        let meta = doc.get_map("meta");
        let new_book_id = new_id();
        let title = format!("{} ({})", str_of(&meta.get_deep_value(), "title"), target.name);
        meta.insert("id", new_book_id.as_str())?;
        meta.insert("title", title.as_str())?;
        doc.commit();
        let mut book = Book::wrap(doc)?;
        book.save()?;
        Ok(new_book_id)
    }
}

// ------------------------------------------------------------------ library

pub fn list_books() -> Vec<BookInfo> {
    let mut out = Vec::new();
    if let Ok(dir) = std::fs::read_dir(books_dir()) {
        for entry in dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(mut info) = serde_json::from_slice::<BookInfo>(&bytes) {
                    if Book::exists(&info.id) {
                        info.icon = std::fs::read(icon_path(&info.id)).unwrap_or_default();
                        out.push(info);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

pub fn delete_book(id: &str) {
    let _ = std::fs::remove_file(book_path(id));
    let _ = std::fs::remove_file(info_path(id));
    let _ = std::fs::remove_file(icon_path(id));
    for path in inbox_files(id) {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir(inbox_dir(id));
}

/// "3 minutes ago" style rendering of a millisecond timestamp.
pub fn ago(ts_ms: i64) -> String {
    let secs = ((now_ms() - ts_ms) / 1000).max(0);
    match secs {
        0..=59 => t("just now").to_owned(),
        60..=3599 => tf("{n} min ago", &[("n", &(secs / 60))]),
        3600..=86_399 => tf("{n} h ago", &[("n", &(secs / 3600))]),
        86_400..=172_799 => t("1 day ago").to_owned(),
        _ => tf("{n} days ago", &[("n", &(secs / 86_400))]),
    }
}

/// Serializable copy of an [`Element`], used to show collaborators what
/// somebody is in the middle of drawing or dragging before it is committed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ElementWire {
    id: String,
    kind: String,
    rect: [f32; 4],
    stroke: [u8; 4],
    fill: Option<[u8; 4]>,
    width: f32,
    font: f32,
    text: String,
    points: Vec<[f32; 2]>,
    blob: String,
    parent: String,
    value: f32,
    disabled: bool,
    /// Absent in what older versions copied.
    #[serde(default)]
    grid: Option<GridWire>,
    /// Absent in what older versions copied.
    #[serde(default)]
    pressure: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct GridWire {
    cols: u16,
    rows: u16,
    names: bool,
    cells: Vec<(Cell, [u8; 4])>,
}

impl From<&Element> for ElementWire {
    fn from(el: &Element) -> Self {
        Self {
            id: el.id.clone(),
            kind: el.kind.as_str().to_owned(),
            rect: [el.x, el.y, el.w, el.h],
            stroke: el.stroke.to_srgba_unmultiplied(),
            fill: el.fill.map(|c| c.to_srgba_unmultiplied()),
            width: el.width,
            font: el.font,
            text: el.text.clone(),
            points: el.points.clone(),
            blob: el.blob.clone(),
            parent: el.parent.clone(),
            value: el.value,
            disabled: el.disabled,
            grid: (el.kind == Kind::Grid).then(|| GridWire {
                cols: el.grid.cols,
                rows: el.grid.rows,
                names: el.grid.names,
                cells: el.grid.cells.iter().map(|(cell, c)| (*cell, c.to_srgba_unmultiplied())).collect(),
            }),
            pressure: el.pressure.clone(),
        }
    }
}

impl ElementWire {
    pub fn to_element(&self) -> Option<Element> {
        let color = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        let mut el = Element {
            id: self.id.clone(),
            kind: Kind::parse(&self.kind)?,
            x: self.rect[0],
            y: self.rect[1],
            w: self.rect[2],
            h: self.rect[3],
            stroke: color(self.stroke),
            fill: self.fill.map(color),
            width: self.width,
            font: self.font.max(6.0),
            z: f64::MAX,
            text: self.text.clone(),
            points: self.points.clone(),
            pressure: self.pressure.clone(),
            blob: self.blob.clone(),
            parent: self.parent.clone(),
            value: self.value,
            disabled: self.disabled,
            grid: self.grid.as_ref().map_or_else(Grid::default, |grid| Grid {
                cols: grid.cols.clamp(1, MOST_CELLS),
                rows: grid.rows.clamp(1, MOST_CELLS),
                names: grid.names,
                cells: grid.cells.iter().map(|(cell, c)| (*cell, color(*c))).collect(),
            }),
        };
        if self.kind == "note" {
            from_sticky_note(&mut el);
        }
        Some(el)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painting_is_undone_at_once() {
        let mut book = Book::create("a").unwrap();
        let page = book.outline()[0].pages[0].id.clone();
        let mut el = Element::new(Kind::Grid);
        book.put_element(&page, &el);
        book.commit();
        book.undo_together(true);
        for col in 0..3 {
            el.grid.cells.insert((col, 0), Color32::RED);
            book.put_element(&page, &el);
            book.commit();
            // Longer than what is undone together anyway.
            std::thread::sleep(std::time::Duration::from_millis(450));
        }
        book.undo_together(false);
        book.undo();
        assert_eq!(book.elements(&page).len(), 1);
        assert!(book.elements(&page)[0].grid.cells.is_empty());
        book.redo();
        assert_eq!(book.elements(&page)[0].grid.cells.len(), 3);
    }

    #[test]
    fn grids_are_stored() {
        let mut book = Book::create("a").unwrap();
        let page = book.outline()[0].pages[0].id.clone();
        let mut el = Element::new(Kind::Grid);
        let red = Color32::from_rgb(0xE0, 0x31, 0x31);
        el.grid = Grid { cols: 9, rows: 3, names: true, cells: [((8, 2), red), ((0, 0), red)].into() };
        book.put_element(&page, &el);
        assert_eq!(book.elements(&page)[0].grid, el.grid);
        assert_eq!(ElementWire::from(&el).to_element().unwrap().grid, el.grid);
        el.grid.cells.remove(&(0, 0));
        book.put_element(&page, &el);
        assert_eq!(book.elements(&page)[0].grid, el.grid);
        // Copied by a version without grids.
        let old = serde_json::to_value(ElementWire::from(&Element::new(Kind::Rect))).unwrap();
        let mut old = old.as_object().unwrap().clone();
        old.remove("grid");
        assert!(serde_json::from_value::<ElementWire>(old.into()).unwrap().to_element().is_some());
    }

    #[test]
    fn pen_pressure_is_stored() {
        let mut book = Book::create("a").unwrap();
        let page = book.outline()[0].pages[0].id.clone();
        let mut el = Element::new(Kind::Stroke);
        el.points = vec![[0.0, 0.0], [1.0, 1.0]];
        // Drawn with a mouse, or by a version that did not feel pens.
        book.put_element(&page, &el);
        assert!(book.elements(&page)[0].pressure.is_empty());
        el.pressure = vec![20, 250];
        book.put_element(&page, &el);
        assert_eq!(book.elements(&page)[0].pressure, el.pressure);
        assert_eq!(ElementWire::from(&el).to_element().unwrap().pressure, el.pressure);
        let mut old = serde_json::to_value(ElementWire::from(&el)).unwrap();
        old.as_object_mut().unwrap().remove("pressure");
        assert!(serde_json::from_value::<ElementWire>(old).unwrap().to_element().unwrap().pressure.is_empty());
    }

    #[test]
    fn sticky_notes_become_formatted_notes() {
        let old = |fill: Option<Color32>| {
            let mut wire = ElementWire::from(&Element { fill, text: "a".to_owned(), ..Element::new(Kind::Doc) });
            wire.kind = "note".to_owned();
            wire.to_element().unwrap()
        };
        let plain = old(None);
        assert_eq!((plain.kind, plain.text.as_str()), (Kind::Doc, "a"));
        assert_eq!(plain.fill, Some(Color32::from_rgb(0xFF, 0xF2, 0xA8)));
        assert_eq!(plain.stroke, Color32::from_rgb(0x2B, 0x2B, 0x2B));
        let dark = Color32::from_rgb(0x20, 0x30, 0x60);
        assert_eq!((old(Some(dark)).fill, old(Some(dark)).stroke), (Some(dark), Color32::from_rgb(0xF5, 0xF5, 0xF5)));
    }
}
