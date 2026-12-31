//! The infinite page canvas: painting, tools, selection, text editing.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{
    CornerRadius,
    Align2, Color32, CursorIcon, Id, Key, Painter, PointerButton, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, TextEdit, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2,
};

use egui_phosphor::regular as icons;

use crate::book::{Book, Element, Kind, new_id};
use crate::commands::COPY_PICTURE;
use crate::flood::{self, Barrier};
use crate::i18n::{t, tf};
use crate::keys::{Action, Keymap, Layout};
use crate::grid::{self, Cell, Change, MOST_CELLS};
use crate::markdown;
use crate::theme::{self, Palette, font, page_font, pal};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Pan,
    Pen,
    Eraser,
    /// The paint bucket.
    Fill,
    Rect,
    Ellipse,
    Diamond,
    Line,
    Arrow,
    Text,
    /// A note with formatting.
    Doc,
    /// Cells to put things in.
    Grid,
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

impl Tool {
    pub const BASIC: [Tool; 5] = [Tool::Select, Tool::Pan, Tool::Pen, Tool::Eraser, Tool::Fill];
    pub const SHAPES: [Tool; 8] = [
        Tool::Rect,
        Tool::Ellipse,
        Tool::Diamond,
        Tool::Line,
        Tool::Arrow,
        Tool::Text,
        Tool::Doc,
        Tool::Grid,
    ];
    /// Interface widgets, offered from the Widgets menu.
    pub const WIDGETS: [Tool; 11] = [
        Tool::UiWindow,
        Tool::UiPanel,
        Tool::UiTabs,
        Tool::UiButton,
        Tool::UiInput,
        Tool::UiDropdown,
        Tool::UiCheck,
        Tool::UiRadio,
        Tool::UiToggle,
        Tool::UiSlider,
        Tool::UiProgress,
    ];

    /// The tools that sit directly on the toolbar, in the order they get their
    /// default keys.
    pub const ALL: [Tool; 13] = [
        Tool::Select,
        Tool::Pan,
        Tool::Pen,
        Tool::Eraser,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Diamond,
        Tool::Line,
        Tool::Arrow,
        Tool::Text,
        Tool::Doc,
        Tool::Fill,
        Tool::Grid,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => t("Select and move"),
            Tool::Pan => t("Pan the page (or hold Space)"),
            Tool::Pen => t("Pen"),
            Tool::Eraser => t("Eraser"),
            Tool::Fill => t("Paint bucket"),
            Tool::Rect => t("Rectangle"),
            Tool::Ellipse => t("Ellipse"),
            Tool::Diamond => t("Diamond"),
            Tool::Line => t("Line"),
            Tool::Arrow => t("Arrow"),
            Tool::Text => t("Text"),
            Tool::Doc => t("Formatted note"),
            Tool::Grid => t("Grid"),
            Tool::UiWindow => t("Window"),
            Tool::UiButton => t("Button"),
            Tool::UiInput => t("Text field"),
            Tool::UiCheck => t("Checkbox"),
            Tool::UiRadio => t("Radio button"),
            Tool::UiToggle => t("Toggle"),
            Tool::UiDropdown => t("Dropdown"),
            Tool::UiSlider => t("Slider"),
            Tool::UiProgress => t("Progress bar"),
            Tool::UiTabs => t("Tabs"),
            Tool::UiPanel => t("Panel"),
        }
    }

    /// Tooltip text; `key` is the label of its shortcut, if it has one.
    pub fn tip(self, key: Option<&str>) -> String {
        let name = match key {
            Some(key) => format!("{}  [{key}]", self.name()),
            None => self.name().to_owned(),
        };
        let more = match self {
            Tool::Pen | Tool::Fill => t("Alt+click takes a colour from the page"),
            Tool::Rect | Tool::Ellipse | Tool::Diamond => t("Hold Shift to make it as wide as it is high"),
            Tool::Line | Tool::Arrow => t("Hold Shift to keep it straight"),
            _ => return name,
        };
        format!("{name}\n{more}")
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Select => icons::CURSOR,
            Tool::Pan => icons::HAND,
            Tool::Pen => icons::PENCIL_SIMPLE,
            Tool::Eraser => icons::ERASER,
            Tool::Fill => icons::PAINT_BUCKET,
            Tool::Rect => icons::RECTANGLE,
            Tool::Ellipse => icons::CIRCLE,
            Tool::Diamond => icons::DIAMOND,
            Tool::Line => icons::LINE_SEGMENT,
            Tool::Arrow => icons::ARROW_UP_RIGHT,
            Tool::Text => icons::TEXT_T,
            Tool::Doc => icons::ARTICLE,
            Tool::Grid => icons::GRID_NINE,
            Tool::UiWindow => icons::APP_WINDOW,
            Tool::UiButton => icons::CURSOR_CLICK,
            Tool::UiInput => icons::TEXTBOX,
            Tool::UiCheck => icons::CHECK_SQUARE,
            Tool::UiRadio => icons::RADIO_BUTTON,
            Tool::UiToggle => icons::TOGGLE_LEFT,
            Tool::UiDropdown => icons::CARET_CIRCLE_DOWN,
            Tool::UiSlider => icons::SLIDERS_HORIZONTAL,
            Tool::UiProgress => icons::BATTERY_MEDIUM,
            Tool::UiTabs => icons::TABS,
            Tool::UiPanel => icons::FRAME_CORNERS,
        }
    }

    pub fn kind(self) -> Option<Kind> {
        Some(match self {
            Tool::Rect => Kind::Rect,
            Tool::Ellipse => Kind::Ellipse,
            Tool::Diamond => Kind::Diamond,
            Tool::Line => Kind::Line,
            Tool::Arrow => Kind::Arrow,
            Tool::Doc => Kind::Doc,
            Tool::Grid => Kind::Grid,
            Tool::UiWindow => Kind::UiWindow,
            Tool::UiButton => Kind::UiButton,
            Tool::UiInput => Kind::UiInput,
            Tool::UiCheck => Kind::UiCheck,
            Tool::UiRadio => Kind::UiRadio,
            Tool::UiToggle => Kind::UiToggle,
            Tool::UiDropdown => Kind::UiDropdown,
            Tool::UiSlider => Kind::UiSlider,
            Tool::UiProgress => Kind::UiProgress,
            Tool::UiTabs => Kind::UiTabs,
            Tool::UiPanel => Kind::UiPanel,
            _ => return None,
        })
    }
}

/// World <-> screen mapping.
#[derive(Clone, Copy)]
struct View {
    origin: Vec2,
    zoom: f32,
}

impl View {
    fn s(&self, w: Pos2) -> Pos2 {
        pos2(w.x * self.zoom + self.origin.x, w.y * self.zoom + self.origin.y)
    }

    fn w(&self, s: Pos2) -> Pos2 {
        pos2((s.x - self.origin.x) / self.zoom, (s.y - self.origin.y) / self.zoom)
    }

    fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.s(r.min), self.s(r.max))
    }
}

enum Drag {
    None,
    Draw(Trace),
    Shape { start: Pos2, cur: Pos2 },
    /// `ids` is the selection plus everything inside selected containers.
    /// `free` is set while Alt is held: the drag may leave its container.
    Move { start: Pos2, cur: Pos2, ids: Vec<String>, free: bool },
    Resize { handle: usize, orig: Element, cur: Pos2 },
    Marquee { start: Pos2, cur: Pos2 },
    Erase { any: bool },
    Paint(Paint),
}

/// A line being drawn, with how hard the pen was pressed where that is known.
#[derive(Default)]
struct Trace {
    points: Vec<Pos2>,
    forces: Vec<Option<u8>>,
}

impl Trace {
    /// Add a point, unless it is closer to the last one than `min`.
    fn add(&mut self, at: Pos2, force: Option<u8>, min: f32) {
        match (self.points.last(), self.forces.last_mut()) {
            (Some(last), Some(felt)) if last.distance(at) < min => *felt = (*felt).max(force),
            _ => {
                self.points.push(at);
                self.forces.push(force);
            }
        }
    }

    /// As stored in elements: empty if no pen was felt.
    fn pressure(&self) -> Vec<u8> {
        // Some systems tell only a moment after the pen came down.
        let Some(mut last) = self.forces.iter().flatten().next().copied() else { return Vec::new() };
        self.forces
            .iter()
            .map(|force| {
                last = force.unwrap_or(last);
                last
            })
            .collect()
    }
}

/// The paint bucket held down. What it was put on decides what it colours on
/// its way: the cells of that grid, or whole shapes.
struct Paint {
    start: Pos2,
    last: Pos2,
    /// The grid whose cells are painted, and the cell it began in.
    board: Option<(String, Cell)>,
    /// Whether it has only been over the empty page, so either may come.
    open: bool,
    /// What was coloured last, to not work it out again on every move.
    done: Option<Pour>,
}

struct Editing {
    id: String,
    buf: String,
    focus: bool,
    /// Keys that wait for the next frame, see `markdown_keys`.
    held: Vec<egui::Event>,
}

pub struct RemoteCursor {
    pub name: String,
    pub color: Color32,
    pub pos: Pos2,
}

enum MenuAction {
    Front,
    Back,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Duplicate,
    Delete,
    EditText,
}

/// One part of how an element looks.
#[derive(Clone, Copy)]
pub enum Style {
    Line(Color32),
    Fill(Option<Color32>),
    SeeThrough(bool),
    Width(f32),
}

/// What the toolbar shows as the current style.
pub struct ShownStyle {
    pub line: Color32,
    /// Without its see-through part.
    pub fill: Option<Color32>,
    pub see_through: bool,
    pub width: f32,
    /// Something selected can be filled.
    pub fills_selection: bool,
    pub can_see_through: bool,
}

/// How solid a see-through fill is, out of 255.
const SEE_THROUGH: u8 = 102;

/// A fill colour, solid or see-through.
pub fn fill_ink(c: Color32, see_through: bool) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, if see_through { SEE_THROUGH } else { 255 })
}

/// How light a colour looks, from 0 to 255.
fn lightness(c: Color32) -> u32 {
    (c.r() as u32 * 299 + c.g() as u32 * 587 + c.b() as u32 * 114) / 1000
}

/// The ink of a filled note: the chosen one, unless it cannot be told from
/// the paper.
pub fn doc_ink(ink: Color32, paper: Color32) -> Color32 {
    if lightness(ink).abs_diff(lightness(paper)) < 75 { note_ink(paper) } else { ink }
}

/// Ink that can be read on a note of this colour.
pub fn note_ink(paper: Color32) -> Color32 {
    if lightness(paper) < 115 { Color32::from_rgb(0xF5, 0xF5, 0xF5) } else { Color32::from_rgb(0x2B, 0x2B, 0x2B) }
}

/// What a click with the paint bucket does.
struct Pour {
    /// The element that is coloured as a whole.
    whole: Option<String>,
    /// The area around the point; coloured by itself if there is no `whole`.
    area: Option<flood::Area>,
    /// Where the coloured area goes in the stack.
    z: f64,
}

impl Pour {
    fn works(&self, has_color: bool) -> bool {
        self.whole.is_some() || (has_color && self.area.as_ref().is_some_and(|area| area.enclosed))
    }
}

pub struct Canvas {
    pub tool: Tool,
    /// The tool as of the last frame, to notice a switch.
    last_tool: Tool,
    pub pan: Vec2,
    pub zoom: f32,
    pub selection: Vec<String>,
    stroke: Color32,
    /// What the paint bucket holds; `None` takes fills away.
    fill: Option<Color32>,
    see_through: bool,
    width: f32,
    pub font: f32,
    pub wheel_zooms: bool,
    /// Lines get thicker when a pen is pressed harder.
    pub pen_pressure: bool,
    /// Where the pointer went since it was pressed, on screen, and how hard
    /// the pen was pressed there. Only while the pencil is in use.
    trail: Vec<(Pos2, Option<u8>)>,
    /// Whether it is still pressed.
    trailing: bool,
    /// How hard the pen was pressed last.
    force: Option<u8>,
    pub double_click_text: bool,
    pub keymap: Keymap,
    pub layout: Layout,
    /// Cleared while a dialog is open so shortcuts do not reach the page.
    pub keys_enabled: bool,
    /// Why the last copy or paste did not work, for the editor to show.
    pub paste_error: Option<String>,
    /// A picture being drawn for the clipboard, and since when.
    copying: Option<(Receiver<anyhow::Result<egui::ColorImage>>, Instant)>,
    /// Something to tell for a moment, and until when.
    said: Option<(String, f64)>,
    /// Where "Paste" was chosen from the menu, and in which frame: the
    /// clipboard's contents arrive in the next one, if it has any.
    paste_at: Option<(Pos2, u64)>,
    /// Where the menu was opened.
    menu_at: Option<Pos2>,
    drag: Drag,
    editing: Option<Editing>,
    elements: Vec<Element>,
    cache_page: String,
    cache_rev: u64,
    textures: HashMap<String, Option<TextureHandle>>,
    last_rect: Rect,
    /// The last thing found out for the bucket's cursor, and for which state
    /// of which page.
    poured: Option<(u64, String, Pour)>,
    /// The lines that show what the current drag lines up with.
    guides: Vec<[Pos2; 2]>,
    /// For measuring text; there once the page has been drawn.
    ctx: Option<egui::Context>,
    /// The picture a colour was last looked up in, if it could be read.
    sampled: Option<(String, Option<image::RgbaImage>)>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            last_tool: Tool::Select,
            pan: vec2(40.0, 40.0),
            zoom: 1.0,
            selection: Vec::new(),
            stroke: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            fill: Some(Color32::from_rgb(0xA5, 0xD8, 0xFF)),
            see_through: false,
            width: 2.0,
            font: 16.0,
            wheel_zooms: false,
            pen_pressure: true,
            trail: Vec::new(),
            trailing: false,
            force: None,
            double_click_text: true,
            keymap: Keymap::default(),
            layout: Layout::English,
            keys_enabled: true,
            paste_error: None,
            copying: None,
            said: None,
            paste_at: None,
            menu_at: None,
            drag: Drag::None,
            editing: None,
            elements: Vec::new(),
            cache_page: String::new(),
            cache_rev: 0,
            textures: HashMap::new(),
            last_rect: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
            poured: None,
            guides: Vec::new(),
            ctx: None,
            sampled: None,
        }
    }
}

/// Stored colours are authored for a light page. On the dark page lightness
/// is flipped while hue is kept, so black ink becomes white ink and a red
/// stays red, and everyone sees a legible drawing in their own theme.
pub fn adapt(c: Color32, dark: bool) -> Color32 {
    if !dark {
        return c;
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let hi = r.max(g).max(b) as i32;
    let lo = r.min(g).min(b) as i32;
    let f = |v: u8| (v as i32 + 255 - hi - lo).clamp(0, 255) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn stroke_points(el: &Element) -> Vec<Pos2> {
    el.points.iter().map(|n| pos2(el.x + n[0] * el.w, el.y + n[1] * el.h)).collect()
}

/// How much wider than its usual width a line is where the pen was pressed
/// this hard. Pressing half as hard as possible gives the usual width.
fn swell(pressure: u8) -> f32 {
    0.25 + 1.5 * pressure as f32 / 255.0
}

/// How wide a freehand line is along `smooth(pts)`, as a share of its usual
/// width. `None` if it is even.
pub fn stroke_widths(el: &Element, pts: &[Pos2]) -> Option<Vec<f32>> {
    if el.pressure.len() != pts.len() || pts.len() < 2 {
        return None;
    }
    if pts.len() == 2 {
        return Some(el.pressure.iter().map(|p| swell(*p)).collect());
    }
    let mut out = vec![swell(el.pressure[0])];
    for (at, force) in pts.windows(2).zip(el.pressure.windows(2)) {
        let steps = smooth_steps(at[0], at[1]);
        let (from, to) = (swell(force[0]), swell(force[1]));
        out.extend((1..=steps).map(|step| from + (to - from) * step as f32 / steps as f32));
    }
    Some(out)
}

/// The width of a line where it is widest.
fn widest(el: &Element) -> f32 {
    el.width * el.pressure.iter().max().map_or(1.0, |p| swell(*p))
}

/// And where it is thinnest.
fn thinnest(el: &Element) -> f32 {
    el.width * el.pressure.iter().min().map_or(1.0, |p| swell(*p))
}

/// Whether a freehand line can hold a fill of its own: its ends meet, or it is
/// an area left by the paint bucket, which has no line at all.
fn is_closed(el: &Element) -> bool {
    if el.width == 0.0 {
        return true;
    }
    let pts = stroke_points(el);
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else { return false };
    let length: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let gap = first.distance(*last);
    pts.len() >= 4 && gap <= el.width * 1.5 + 4.0 && gap <= length * 0.15
}

/// The fill of an element, if it has one that shows.
pub fn shown_fill(el: &Element) -> Option<Color32> {
    el.fill.filter(|_| el.kind != Kind::Stroke || is_closed(el))
}

/// Whether nothing below shows through the inside of this element.
fn is_solid(el: &Element) -> bool {
    match el.kind {
        Kind::Rect | Kind::Ellipse | Kind::Diamond | Kind::Stroke => {
            shown_fill(el).is_some_and(|f| f.is_opaque())
        }
        Kind::Line | Kind::Arrow | Kind::Text => false,
        _ => true,
    }
}

fn square(r: Rect) -> Vec<Pos2> {
    vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
}

/// What the paint bucket stops at when used at `p`: the edge of the element,
/// or for grids that of the cell.
fn edge_at(el: &Element, p: Pos2) -> Vec<Pos2> {
    match el.grid.cell_at(el.rect(), p).filter(|_| el.kind == Kind::Grid) {
        Some(cell) => square(el.grid.cell_rect(el.rect(), cell)),
        None => edge_of(el),
    }
}

/// The edge of an element, in page coordinates.
fn edge_of(el: &Element) -> Vec<Pos2> {
    let r = el.rect();
    match el.kind {
        Kind::Line | Kind::Arrow => vec![pos2(el.x, el.y), pos2(el.x + el.w, el.y + el.h)],
        Kind::Stroke if el.width == 0.0 => stroke_points(el),
        Kind::Stroke => smooth(&stroke_points(el)),
        Kind::Ellipse => (0..64)
            .map(|i| {
                let (sin, cos) = (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
                r.center() + vec2(cos * r.width(), sin * r.height()) / 2.0
            })
            .collect(),
        Kind::Grid => square(r),
        Kind::Diamond => rounded_polygon(
            &[r.center_top(), r.right_center(), r.center_bottom(), r.left_center()],
            corner(r),
        ),
        _ => rounded_polygon(
            &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()],
            corner(r),
        ),
    }
}

/// Whether a point is inside the outline, whose ends are taken as joined.
fn winds_around(outline: &[Pos2], p: Pos2) -> bool {
    let mut winding = 0;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a.y <= p.y) != (b.y <= p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                winding += if b.y > a.y { 1 } else { -1 };
            }
        }
    }
    winding != 0
}

/// Whether the paint bucket works on this element.
fn fillable(el: &Element) -> bool {
    el.kind.takes_fill() || (el.kind == Kind::Stroke && is_closed(el))
}

/// Whether a point is inside what a fill would colour.
fn inside(el: &Element, p: Pos2) -> bool {
    let r = el.rect();
    let from_middle = (p - r.center()) / (r.size() / 2.0).max(Vec2::splat(0.01));
    match el.kind {
        _ if !r.contains(p) => false,
        Kind::Ellipse => from_middle.length() <= 1.0,
        Kind::Diamond => from_middle.x.abs() + from_middle.y.abs() <= 1.0,
        Kind::Stroke => winds_around(&stroke_points(el), p),
        _ => true,
    }
}

/// Colour the inside of a freehand outline: slices between the heights of its
/// points, which never overlap, so see-through colours stay even.
fn paint_inside(painter: &Painter, outline: &[Pos2], color: Color32) {
    let mut heights: Vec<f32> = outline.iter().map(|p| p.y).collect();
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|a, b| *a - *b < 0.01);
    // Every side with its upper end first, and whether it was going down.
    let mut sides: Vec<(Pos2, Pos2, i32)> = (0..outline.len())
        .map(|i| (outline[i], outline[(i + 1) % outline.len()]))
        .map(|(a, b)| if a.y <= b.y { (a, b, 1) } else { (b, a, -1) })
        .collect();
    sides.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut waiting = sides.into_iter().peekable();
    let mut active: Vec<(Pos2, Pos2, i32)> = Vec::new();
    let clip = painter.clip_rect();
    let mut mesh = egui::Mesh::default();
    let mut edges: Vec<(f32, f32, i32)> = Vec::new();
    for band in heights.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let middle = (top + bottom) / 2.0;
        while let Some(side) = waiting.next_if(|side| side.0.y <= middle) {
            active.push(side);
        }
        active.retain(|side| side.1.y > middle);
        if bottom < clip.top() || top > clip.bottom() {
            continue;
        }
        edges.clear();
        for (a, b, turn) in &active {
            let x = |y: f32| a.x + ((y - a.y) / (b.y - a.y)).clamp(0.0, 1.0) * (b.x - a.x);
            edges.push((x(top), x(bottom), *turn));
        }
        edges.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        let mut winding = 0;
        let mut left = (0.0, 0.0);
        for &(x_top, x_bottom, turn) in &edges {
            if winding == 0 {
                left = (x_top, x_bottom);
            }
            winding += turn;
            if winding == 0 {
                let first = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(left.0, top), color);
                mesh.colored_vertex(pos2(x_top, top), color);
                mesh.colored_vertex(pos2(left.1, bottom), color);
                mesh.colored_vertex(pos2(x_bottom, bottom), color);
                mesh.add_triangle(first, first + 1, first + 2);
                mesh.add_triangle(first + 1, first + 2, first + 3);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// The colour that a click with Alt takes, beside the pointer.
fn paint_picker(ctx: &egui::Context, at: Pos2, color: Option<Color32>) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("picker-cursor"));
    let painter = ctx.layer_painter(layer);
    let dark = Color32::from_rgb(0x20, 0x20, 0x20);
    let spot = at + vec2(20.0, 20.0);
    painter.circle_filled(spot, 12.0, Color32::WHITE);
    match color {
        Some(color) => painter.circle_filled(spot, 9.5, color),
        None => painter.line_segment([spot + vec2(-6.0, 6.0), spot + vec2(6.0, -6.0)], Stroke::new(1.5, dark)),
    };
    painter.circle_stroke(spot, 12.0, Stroke::new(1.0, dark));
}

/// The bucket beside the cross of the paint bucket's cursor, with a drop of its
/// colour. Faded where there is nothing to fill; a struck-out drop takes fills
/// away.
fn paint_bucket(ctx: &egui::Context, at: Pos2, color: Option<Color32>, works: bool) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("bucket-cursor"));
    let mut painter = ctx.layer_painter(layer);
    if !works {
        painter.multiply_opacity(0.45);
    }
    let dark = Color32::from_rgb(0x20, 0x20, 0x20);
    let spot = |x: f32, y: f32| at + vec2(30.0, 34.0) + vec2(x, y);
    // Dark lines inside a white rim show up on any page.
    let rim = Stroke::new(3.5, Color32::WHITE);
    let line = Stroke::new(1.4, dark);

    let pot = vec![spot(-11.0, -23.0), spot(-1.5, -12.5), spot(-11.0, -3.5), spot(-20.5, -13.0)];
    let handle = [spot(-17.5, -22.5), spot(-11.0, -15.5)];
    let drop: Vec<Pos2> = std::iter::once(spot(0.0, -10.5))
        .chain((0..=10).map(|i| {
            let angle = (-20.0 + 22.0 * i as f32).to_radians();
            spot(3.6 * angle.cos(), -3.6 + 3.6 * angle.sin())
        }))
        .collect();

    painter.add(Shape::closed_line(pot.clone(), rim));
    painter.line_segment(handle, rim);
    painter.add(Shape::closed_line(drop.clone(), rim));
    painter.add(Shape::convex_polygon(pot, Color32::WHITE, line));
    painter.line_segment(handle, line);
    painter.circle_filled(handle[1], 1.8, dark);
    painter.add(Shape::convex_polygon(drop, color.unwrap_or(Color32::WHITE), line));
    if color.is_none() {
        let red = Stroke::new(1.6, Color32::from_rgb(0xD8, 0x4A, 0x38));
        painter.line_segment([spot(-4.0, 0.5), spot(4.0, -8.5)], red);
    }
}

/// The picture files in pasted text, if it consists of nothing else: file
/// managers copy files as a list of paths or `file://` addresses.
fn picture_files(text: &str) -> Vec<std::path::PathBuf> {
    let file = |line: &str| {
        let path = match line.strip_prefix("file://") {
            Some(address) => {
                let path = percent_decoded(address)?;
                // file:///C:/picture.png
                if cfg!(windows) { path.trim_start_matches('/').to_owned() } else { path }
            }
            None => line.trim_matches('"').to_owned(),
        };
        let path = std::path::PathBuf::from(path);
        let kind = path.extension()?.to_str()?.to_ascii_lowercase();
        let known = ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&kind.as_str());
        (known && path.is_absolute() && path.is_file()).then_some(path)
    };
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(file).collect::<Option<Vec<_>>>().unwrap_or_default()
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let digit = |b: Option<u8>| (b? as char).to_digit(16);
            let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
            out.push((high * 16 + low) as u8);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

fn hit(el: &Element, p: Pos2, tol: f32) -> bool {
    match el.kind {
        Kind::Line | Kind::Arrow => {
            let a = pos2(el.x, el.y);
            let b = pos2(el.x + el.w, el.y + el.h);
            dist_to_segment(p, a, b) <= tol + el.width / 2.0
        }
        Kind::Stroke => {
            let reach = tol + widest(el) / 2.0;
            if !el.rect().expand(reach).contains(p) {
                return false;
            }
            let pts = stroke_points(el);
            pts.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach)
                || (shown_fill(el).is_some() && winds_around(&pts, p))
        }
        _ => el.rect().expand(tol).contains(p),
    }
}

fn handles(el: &Element) -> Vec<Pos2> {
    if el.kind.is_linear() {
        vec![pos2(el.x, el.y), pos2(el.x + el.w, el.y + el.h)]
    } else {
        let r = el.rect();
        vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
    }
}

/// Where a new shape ends with Shift held: as wide as it is high, and lines
/// at even angles.
fn perfect_end(kind: Kind, start: Pos2, cur: Pos2) -> Pos2 {
    let d = cur - start;
    if kind.is_linear() {
        let step = std::f32::consts::PI / 12.0;
        let (sin, cos) = ((d.y.atan2(d.x) / step).round() * step).sin_cos();
        let along = vec2(cos, sin);
        return start + along * d.dot(along);
    }
    let side = d.x.abs().max(d.y.abs());
    start + vec2(side.copysign(d.x), side.copysign(d.y))
}

/// Where a dragged corner goes with Shift held: the proportions stay.
fn perfect_corner(orig: &Element, handle: usize, cur: Pos2) -> Pos2 {
    let all = handles(orig);
    if orig.kind.is_linear() {
        return perfect_end(orig.kind, all[1 - handle], cur);
    }
    let fixed = all[(handle + 2) % 4];
    let (d, size) = (cur - fixed, orig.rect().size().max(Vec2::splat(1.0)));
    let scale = (d.x.abs() / size.x).max(d.y.abs() / size.y);
    fixed + vec2((size.x * scale).copysign(d.x), (size.y * scale).copysign(d.y))
}

fn resized(orig: &Element, handle: usize, cur: Pos2) -> Element {
    let mut el = orig.clone();
    if el.kind.is_linear() {
        if handle == 0 {
            let end = pos2(el.x + el.w, el.y + el.h);
            el.x = cur.x;
            el.y = cur.y;
            el.w = end.x - cur.x;
            el.h = end.y - cur.y;
        } else {
            el.w = cur.x - el.x;
            el.h = cur.y - el.y;
        }
        return el;
    }
    let r = orig.rect();
    let fixed = match handle {
        0 => r.right_bottom(),
        1 => r.left_bottom(),
        2 => r.left_top(),
        _ => r.right_top(),
    };
    let mut nr = Rect::from_two_pos(fixed, cur);
    if nr.width() < 4.0 {
        nr.max.x = nr.min.x + 4.0;
    }
    if nr.height() < 4.0 {
        nr.max.y = nr.min.y + 4.0;
    }
    if el.kind == Kind::Image && orig.w > 0.0 {
        // Pictures keep their proportions.
        let h = nr.width() * orig.h / orig.w;
        if handle < 2 {
            nr.min.y = fixed.y - h;
            nr.max.y = fixed.y;
        } else {
            nr.max.y = nr.min.y + h;
        }
    }
    el.x = nr.min.x;
    el.y = nr.min.y;
    el.w = nr.width();
    el.h = nr.height();
    el
}

fn default_size(kind: Kind) -> Vec2 {
    match kind {
        Kind::UiWindow => vec2(320.0, 220.0),
        Kind::UiButton => vec2(96.0, 30.0),
        Kind::UiInput => vec2(180.0, 28.0),
        Kind::UiCheck | Kind::UiRadio | Kind::UiToggle => vec2(130.0, 22.0),
        Kind::UiDropdown => vec2(160.0, 28.0),
        Kind::UiSlider => vec2(160.0, 22.0),
        Kind::UiProgress => vec2(180.0, 16.0),
        Kind::UiTabs => vec2(320.0, 200.0),
        Kind::UiPanel => vec2(240.0, 160.0),
        Kind::Line | Kind::Arrow => vec2(120.0, 0.0),
        Kind::Text => vec2(240.0, 22.0),
        Kind::Doc => vec2(320.0, 48.0),
        Kind::Grid => vec2(384.0, 384.0),
        _ => vec2(140.0, 90.0),
    }
}

impl Canvas {
    fn sync(&mut self, book: &Book, page: &str) {
        self.elements = book.elements(page);
        self.cache_page = page.to_owned();
        self.cache_rev = book.rev;
        self.selection.retain(|id| self.elements.iter().any(|e| &e.id == id));
    }

    fn commit(&mut self, book: &mut Book, page: &str) {
        book.commit();
        self.sync(book, page);
    }

    fn top_z(&self) -> f64 {
        self.elements.last().map(|e| e.z).unwrap_or(0.0) + 1.0
    }

    fn find(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    fn hit_test(&self, p: Pos2, tol: f32) -> Option<String> {
        self.elements.iter().rev().find(|e| hit(e, p, tol)).map(|e| e.id.clone())
    }

    /// What the paint bucket would fill here: the innermost outline around the
    /// point that is not hidden behind something solid.
    fn fill_target(&self, p: Pos2) -> Option<&Element> {
        let mut best: Option<&Element> = None;
        for el in self.elements.iter().rev().filter(|el| inside(el, p)) {
            if fillable(el) && best.is_none_or(|b| el.rect().area() < b.rect().area()) {
                best = Some(el);
            }
            if is_solid(el) {
                break;
            }
        }
        best
    }

    /// Work out what a click with the paint bucket does. `None` when the point
    /// is on a line or on something that takes no paint.
    fn plan_pour(&self, p: Pos2) -> Option<Pour> {
        let target = self.fill_target(p);
        if let Some(el) = target.filter(|el| el.kind.is_paper() || el.kind.is_widget()) {
            return Some(Pour { whole: Some(el.id.clone()), area: None, z: 0.0 });
        }
        // What is being painted on, if not the page itself.
        let ground = self.elements.iter().rposition(|el| is_solid(el) && inside(el, p));
        if ground.is_some_and(|i| self.elements[i].kind.is_widget() && !self.elements[i].kind.takes_fill()) {
            return None;
        }
        let limit = ground.map(|i| edge_at(&self.elements[i], p));
        let mut barriers = Vec::new();
        for (i, el) in self.elements.iter().enumerate().skip(ground.unwrap_or(0)) {
            let unlined = el.kind == Kind::Text || (el.kind == Kind::Stroke && el.width == 0.0);
            if unlined {
                continue;
            }
            let mut line = edge_at(el, p);
            if !matches!(el.kind, Kind::Line | Kind::Arrow | Kind::Stroke) {
                line.extend(line.first().copied());
            }
            let below = ground == Some(i);
            barriers.push(Barrier { line, width: thinnest(el).max(0.5), below });
        }
        let Some(area) = flood::area_at(p, &barriers, limit.as_deref()) else {
            // Too small a shape to find room in, or right on its line.
            let shape = target.filter(|el| el.kind != Kind::Stroke)?;
            return Some(Pour { whole: Some(shape.id.clone()), area: None, z: 0.0 });
        };
        // Colour the shape itself when nothing divides it, so that the fill
        // stays with it when it is moved.
        let whole = target.filter(|el| {
            let tolerance = if el.kind == Kind::Stroke { 0.02 } else { 0.05 };
            area.enclosed && area.is_inside_of(&edge_at(el, p), tolerance)
        });
        // Directly on the ground, below the lines around the area.
        let z = match ground {
            Some(i) => {
                let z = self.elements[i].z;
                self.elements.get(i + 1).map_or(z + 1.0, |next| (z + next.z) / 2.0)
            }
            None => self.elements.first().map_or(0.0, |el| el.z - 1.0),
        };
        let whole = whole.map(|el| el.id.clone());
        let area = if area.enclosed && whole.is_none() {
            area.refined(p, &barriers, limit.as_deref())
        } else {
            area
        };
        Some(Pour { whole, area: Some(area), z })
    }

    /// Whether the paint bucket does something here, for its cursor.
    fn can_pour(&mut self, p: Pos2, still: bool) -> bool {
        let same_page = |known: &(u64, String, Pour)| known.0 == self.cache_rev && known.1 == self.cache_page;
        let known = self.poured.as_ref().filter(|known| same_page(known));
        if let Some((_, _, pour)) = known {
            if pour.area.as_ref().is_some_and(|area| area.contains(p)) {
                return pour.works(self.fill.is_some());
            }
        }
        // Finding out takes a moment, so not while the pointer is on its way.
        if !still {
            return true;
        }
        let Some(pour) = self.plan_pour(p) else { return false };
        let works = pour.works(self.fill.is_some());
        self.poured = Some((self.cache_rev, self.cache_page.clone(), pour));
        works
    }

    /// The colour that shows at a point, as it is stored. `None` on the empty
    /// page.
    fn color_at(&mut self, book: &Book, p: Pos2, tol: f32, dark: bool) -> Option<Color32> {
        for el in self.elements.iter().rev() {
            let near = |line: &[Pos2]| line.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= tol + widest(el) / 2.0);
            match el.kind {
                Kind::Line | Kind::Arrow | Kind::Text => {
                    if hit(el, p, tol) {
                        return Some(el.stroke);
                    }
                }
                Kind::Stroke if el.width > 0.0 && near(&stroke_points(el)) => return Some(el.stroke),
                Kind::Rect | Kind::Ellipse | Kind::Diamond | Kind::Grid => {
                    let mut line = edge_of(el);
                    line.extend(line.first().copied());
                    if near(&line) {
                        return Some(el.stroke);
                    }
                    let cell = el.grid.cell_at(el.rect(), p).filter(|_| el.kind == Kind::Grid);
                    let color = cell.and_then(|cell| el.grid.cells.get(&cell).copied()).or(el.fill);
                    if let Some(color) = color.filter(|_| inside(el, p)) {
                        return Some(color);
                    }
                }
                Kind::Stroke => {
                    if let Some(color) = shown_fill(el).filter(|_| inside(el, p)) {
                        return Some(color);
                    }
                }
                Kind::Image if inside(el, p) => {
                    if self.sampled.as_ref().is_none_or(|(blob, _)| *blob != el.blob) {
                        let img = book.blob(&el.blob).and_then(|bytes| image::load_from_memory(&bytes).ok());
                        self.sampled = Some((el.blob.clone(), img.map(|img| img.to_rgba8())));
                    }
                    let Some((_, Some(img))) = &self.sampled else { return None };
                    let at = (p - el.rect().min) / el.rect().size() * vec2(img.width() as f32, img.height() as f32);
                    let (x, y) = ((at.x as u32).min(img.width() - 1), (at.y as u32).min(img.height() - 1));
                    let [r, g, b, a] = img.get_pixel(x, y).0;
                    // Pictures look the same on both themes; stored colours do not.
                    if a > 100 {
                        return Some(adapt(Color32::from_rgb(r, g, b), dark));
                    }
                }
                Kind::Doc if inside(el, p) => return Some(el.fill.unwrap_or(el.stroke)),
                _ if el.kind.is_widget() && inside(el, p) => return el.fill.filter(|_| el.kind.takes_fill()),
                _ => {}
            }
        }
        None
    }

    /// Draw or fill with the colour at a point from now on.
    fn pick_color(&mut self, book: &Book, p: Pos2, tol: f32, dark: bool) {
        let Some(color) = self.color_at(book, p, tol, dark) else { return };
        if self.tool == Tool::Fill {
            self.fill = Some(fill_ink(color, false));
            self.see_through = !color.is_opaque();
        } else {
            self.stroke = fill_ink(color, false);
        }
    }

    /// Start colouring with the paint bucket held down.
    fn begin_paint(&mut self, book: &mut Book, page: &str, start: Pos2) -> Drag {
        let target = self.fill_target(start);
        let open = target.is_none();
        let board = target.and_then(|el| self.board_at(el, start));
        book.undo_together(true);
        let done = self.pour(book, page, start);
        Drag::Paint(Paint { start, last: start, board, open, done })
    }

    fn board_at(&self, el: &Element, p: Pos2) -> Option<(String, Cell)> {
        let cell = el.grid.cell_at(el.rect(), p).filter(|_| el.kind == Kind::Grid)?;
        Some((el.id.clone(), cell))
    }

    /// Colour what lies between where the held paint bucket was and `to`.
    fn paint_along(&mut self, book: &mut Book, page: &str, paint: &mut Paint, to: Pos2) {
        let from = std::mem::replace(&mut paint.last, to);
        if from == to {
            return;
        }
        if paint.board.is_some() {
            self.paint_cells(book, page, paint, from, to);
            return;
        }
        let steps = ((to - from).length() * self.zoom / 6.0).ceil().clamp(1.0, 200.0) as u32;
        // Finding the area around a point takes a moment.
        let mut tries = 4;
        for i in 1..=steps {
            let p = from.lerp(to, i as f32 / steps as f32);
            let Some(el) = self.fill_target(p) else { continue };
            if el.kind == Kind::Grid {
                if paint.open {
                    paint.open = false;
                    paint.board = self.board_at(el, p);
                    self.pour(book, page, p);
                    self.paint_cells(book, page, paint, p, to);
                    return;
                }
                continue;
            }
            // Slipping off a small shape does not colour what is behind it.
            let behind = inside(el, paint.start);
            let known = paint.done.as_ref().is_some_and(|done| match &done.area {
                Some(area) => area.contains(p),
                None => done.whole.as_ref() == Some(&el.id),
            });
            if behind || known {
                continue;
            }
            paint.open = false;
            paint.done = self.pour(book, page, p);
            tries -= 1;
            if tries == 0 {
                return;
            }
        }
    }

    fn paint_cells(&mut self, book: &mut Book, page: &str, paint: &Paint, from: Pos2, to: Pos2) {
        let Some((id, first)) = &paint.board else { return };
        let Some(mut el) = self.find(id).cloned() else { return };
        let mut changed = false;
        for cell in el.grid.cells_between(el.rect(), from, to) {
            // The first one was a click: maybe only a part of it is coloured.
            if cell != *first {
                changed |= self.color_cell(&mut el, cell);
            }
        }
        if changed {
            book.put_element(page, &el);
            self.commit(book, page);
        }
    }

    /// Put what the paint bucket holds in a cell. Whether that changes it.
    fn color_cell(&self, el: &mut Element, cell: Cell) -> bool {
        let fill = self.fill.map(|c| fill_ink(c, self.see_through));
        let old = match fill {
            Some(fill) => el.grid.cells.insert(cell, fill),
            None => el.grid.cells.remove(&cell),
        };
        old != fill
    }

    /// Empty the paint bucket at a point. Returns what it did.
    fn pour(&mut self, book: &mut Book, page: &str, at: Pos2) -> Option<Pour> {
        let pour = self.plan_pour(at)?;
        self.carry_out(book, page, at, &pour);
        Some(pour)
    }

    fn carry_out(&mut self, book: &mut Book, page: &str, at: Pos2, pour: &Pour) {
        if let Some(mut el) = pour.whole.as_ref().and_then(|id| self.find(id)).cloned() {
            let see_through = self.see_through && !el.kind.is_paper();
            let fill = self.fill.map(|c| fill_ink(c, see_through));
            if el.kind == Kind::Grid {
                let Some(cell) = el.grid.cell_at(el.rect(), at) else { return };
                if self.color_cell(&mut el, cell) {
                    book.put_element(page, &el);
                    self.commit(book, page);
                }
                return;
            }
            if el.fill == fill {
                return;
            }
            if fill.is_none() && el.kind == Kind::Stroke && el.width == 0.0 {
                // Nothing is left of an area without its paint.
                book.delete_element(page, &el.id);
            } else {
                el.fill = fill;
                book.put_element(page, &el);
            }
            self.commit(book, page);
            return;
        }
        let (Some(color), Some(area)) = (self.fill, pour.area.as_ref().filter(|area| area.enclosed)) else { return };
        let outline = area.outline();
        if outline.len() < 3 {
            return;
        }
        let mut el = self.stroke_element(&outline);
        el.width = 0.0;
        el.stroke = color;
        el.fill = Some(fill_ink(color, self.see_through));
        el.z = pour.z;
        el.parent = self.container_at(&el, &[]);
        book.put_element(page, &el);
        self.commit(book, page);
        self.fix_stacking(book, page);
    }

    /// Centre of what is currently on screen, in page coordinates.
    pub fn view_center(&self) -> Pos2 {
        let c = self.last_rect.size() / 2.0 - self.pan;
        pos2(c.x / self.zoom, c.y / self.zoom)
    }

    pub fn zoom_by(&mut self, factor: f32) {
        let center = self.view_center();
        self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
        self.center_on(center);
    }

    /// Bring this place to the middle of the screen.
    pub fn center_on(&mut self, at: Pos2) {
        self.pan = self.last_rect.size() / 2.0 - at.to_vec2() * self.zoom;
    }

    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = vec2(40.0, 40.0);
    }

    /// The colours and thickness to show in the toolbar: those of what is
    /// selected, or else what the next element will get.
    pub fn shown_style(&self) -> ShownStyle {
        let picked: Vec<&Element> = self.selection.iter().filter_map(|id| self.find(id)).collect();
        let mut shown = ShownStyle {
            line: self.stroke,
            fill: self.fill,
            see_through: self.see_through,
            width: self.width,
            fills_selection: false,
            can_see_through: true,
        };
        if let Some(first) = picked.first() {
            shown.line = first.stroke;
            shown.width = first.width;
            if let Some(el) = picked.iter().find(|e| fillable(e)) {
                shown.fills_selection = true;
                shown.can_see_through = picked.iter().any(|e| fillable(e) && !e.kind.is_paper());
                shown.fill = el.fill.map(|c| fill_ink(c, false));
                if let Some(fill) = el.fill {
                    shown.see_through = !fill.is_opaque();
                }
            }
        }
        shown
    }

    /// Change one part of the style, for what is selected and for what is
    /// drawn next. The rest of what is selected stays as it is.
    pub fn set_style(&mut self, book: &mut Book, page: Option<&str>, style: Style) {
        match style {
            Style::Line(color) => self.stroke = color,
            Style::Fill(color) => self.fill = color,
            Style::SeeThrough(on) => self.see_through = on,
            Style::Width(width) => self.width = width,
        }
        let Some(page) = page else { return };
        let mut changed = false;
        for id in &self.selection {
            let Some(mut el) = self.find(id).cloned() else { continue };
            // A note is paper: always solid.
            let note = el.kind.is_paper();
            match style {
                Style::Line(color) => el.stroke = color,
                Style::Width(width) => el.width = width,
                Style::Fill(color) if fillable(&el) => {
                    let see_through = el.fill.map_or(self.see_through, |f| !f.is_opaque());
                    el.fill = color.map(|c| fill_ink(c, see_through && !note));
                }
                Style::SeeThrough(on) if fillable(&el) && !note => {
                    el.fill = el.fill.map(|c| fill_ink(c, on));
                }
                Style::Fill(_) | Style::SeeThrough(_) => continue,
            }
            book.put_element(page, &el);
            changed = true;
        }
        if changed {
            self.commit(book, page);
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self.elements.iter().map(|e| e.id.clone()).collect();
        self.tool = Tool::Select;
    }

    pub fn delete_selection(&mut self, book: &mut Book, page: &str) {
        if self.selection.is_empty() {
            return;
        }
        let selection = std::mem::take(&mut self.selection);
        for id in self.with_contents(&selection) {
            book.delete_element(page, &id);
        }
        self.commit(book, page);
    }

    /// Copy the selection, for pasting on any page. Returns whether it worked.
    pub fn copy_selection(&mut self, ctx: &egui::Context, book: &Book) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let ids = self.with_contents(&self.selection);
        let elements: Vec<Element> = self.elements.iter().filter(|el| ids.contains(&el.id)).cloned().collect();
        match crate::clip::keep(book, &elements) {
            Ok(text) => {
                ctx.copy_text(text);
                true
            }
            Err(e) => {
                self.paste_error = Some(tf("Could not copy that: {e}", &[("e", &e)]));
                false
            }
        }
    }

    /// Copy the selection, or else the whole page, as a picture for other apps.
    pub fn copy_picture(&mut self, ctx: &egui::Context, book: &Book, dark: Option<Color32>) {
        let ids = self.with_contents(&self.selection);
        let page = View { origin: Vec2::ZERO, zoom: 1.0 };
        let elements: Vec<(Element, Rect)> = self
            .elements
            .iter()
            .filter(|el| ids.is_empty() || ids.contains(&el.id))
            .map(|el| {
                // Taken out of its window, a thing is no longer cut off by it.
                let outside = !ids.is_empty() && !ids.contains(&el.parent);
                let clip = if outside { Rect::EVERYTHING } else { self.clip_of(&el.parent, page, Rect::EVERYTHING) };
                (el.clone(), clip)
            })
            .collect();
        if elements.is_empty() {
            self.say(ctx, t("There is nothing on this page yet"));
            return;
        }
        let draw = crate::render::copy(book, &elements, dark);
        let (done, copying) = std::sync::mpsc::channel();
        self.copying = Some((copying, Instant::now()));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = done.send(draw());
            ctx.request_repaint();
        });
    }

    /// Put the picture on the clipboard once it is drawn.
    fn finish_copying(&mut self, ctx: &egui::Context) {
        let Some((copying, since)) = &self.copying else { return };
        let result = match copying.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!(t("the page is too large to draw"))),
            Err(TryRecvError::Empty) => {
                // Most are done before this would have been read.
                let soon = Duration::from_millis(300);
                match soon.checked_sub(since.elapsed()).filter(|left| !left.is_zero()) {
                    Some(left) => ctx.request_repaint_after(left),
                    None => show_waiting(ctx, t("Making the picture…")),
                }
                return;
            }
        };
        self.copying = None;
        match result {
            Ok(picture) => {
                ctx.copy_image(picture);
                self.say(ctx, t("Copied as a picture"));
            }
            Err(e) => self.paste_error = Some(tf("Could not copy that: {e}", &[("e", &e)])),
        }
    }

    /// Tell something for a moment at the bottom of the page.
    fn say(&mut self, ctx: &egui::Context, what: impl Into<String>) {
        self.said = Some((what.into(), ctx.input(|i| i.time) + 2.5));
    }

    fn show_said(&mut self, ctx: &egui::Context, painter: &Painter, p: &Palette) {
        let Some((what, until)) = &self.said else { return };
        let left = until - ctx.input(|i| i.time);
        if left <= 0.0 {
            self.said = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_secs_f64(left));
        let galley = painter.layout_no_wrap(what.clone(), font(14.0), p.canvas);
        let area = painter.clip_rect();
        let size = galley.size() + vec2(28.0, 16.0);
        let pill = Rect::from_center_size(area.center_bottom() - vec2(0.0, size.y / 2.0 + 20.0), size);
        painter.rect_filled(pill, size.y / 2.0, p.text);
        painter.galley(pill.min + vec2(14.0, 8.0), galley, p.canvas);
    }

    pub fn cut_selection(&mut self, ctx: &egui::Context, book: &mut Book, page: &str) {
        if self.copy_selection(ctx, book) {
            self.delete_selection(book, page);
        }
    }

    /// Put copied things on the page, with their middle at `at`.
    fn put_copied(&mut self, book: &mut Book, page: &str, elements: Vec<Element>, at: Pos2) {
        let Some(bounds) = elements.iter().map(Element::rect).reduce(|a, b| a.union(b)) else { return };
        let mut by = at - bounds.center();
        // Not exactly on top of the last one that was pasted.
        let first = &elements[0];
        let taken = |by: Vec2| {
            let spot = first.rect().translate(by);
            let same = |el: &Element| el.kind == first.kind && (el.rect().min - spot.min).length() < 1.0;
            self.elements.iter().any(|el| same(el) && (el.rect().max - spot.max).length() < 1.0)
        };
        while taken(by) {
            by += Vec2::splat(16.0);
        }

        let originals: Vec<String> = elements.iter().map(|el| el.id.clone()).collect();
        let renamed: HashMap<&String, String> = originals.iter().map(|id| (id, new_id())).collect();
        let mut z = self.top_z();
        let mut pasted = Vec::new();
        for mut el in elements {
            let id = renamed[&el.id].clone();
            el.id = id.clone();
            el.x += by.x;
            el.y += by.y;
            el.z = z;
            z += 1.0;
            match renamed.get(&el.parent) {
                Some(parent) => el.parent = parent.clone(),
                None => {
                    // A window stays on its own; the rest goes into the one
                    // it lands on.
                    el.parent = match el.kind {
                        Kind::UiWindow => String::new(),
                        _ => self.container_at(&el, &originals),
                    };
                    pasted.push(id);
                }
            }
            book.put_element(page, &el);
        }
        self.commit(book, page);
        self.fix_stacking(book, page);
        self.settle(book, page, &pasted, &[]);
        self.selection = pasted;
        self.tool = Tool::Select;
    }

    /// Limit a move so that nothing leaves the container it sits in.
    fn confined_delta(&self, d: Vec2, ids: &[String]) -> Vec2 {
        let mut lo = Vec2::splat(f32::NEG_INFINITY);
        let mut hi = Vec2::splat(f32::INFINITY);
        for el in &self.elements {
            if !ids.contains(&el.id) || ids.contains(&el.parent) {
                continue;
            }
            let Some(parent) = self.find(&el.parent).filter(|c| c.kind.confines()) else { continue };
            let (r, pr) = (el.rect(), parent.rect());
            // Something larger than its container is pinned to the top left.
            let (l, t) = (pr.left() - r.left(), pr.top() - r.top());
            lo = lo.max(vec2(l, t));
            hi = hi.min(vec2((pr.right() - r.right()).max(l), (pr.bottom() - r.bottom()).max(t)));
        }
        let hi = hi.max(lo);
        vec2(d.x.clamp(lo.x, hi.x), d.y.clamp(lo.y, hi.y))
    }

    /// Resize, keeping the dragged corner inside the element's container.
    fn resized_in(&self, orig: &Element, handle: usize, cur: Pos2) -> Element {
        let cur = match self.find(&orig.parent).filter(|c| c.kind.confines()) {
            Some(parent) => parent.rect().clamp(cur),
            None => cur,
        };
        resized(orig, handle, cur)
    }

    /// Where a container is on screen right now, including a drag in progress.
    fn shown_rect(&self, el: &Element) -> Rect {
        match &self.drag {
            Drag::Move { start, cur, ids, .. } if ids.contains(&el.id) => {
                el.rect().translate(*cur - *start)
            }
            Drag::Resize { handle, orig, cur } if orig.id == el.id => {
                self.resized_in(orig, *handle, *cur).rect()
            }
            _ => el.rect(),
        }
    }

    /// The screen area that the contents of `container` may paint in.
    fn clip_of(&self, container: &str, view: View, mut clip: Rect) -> Rect {
        let mut id = container;
        for _ in 0..8 {
            let Some(el) = self.find(id) else { break };
            if el.kind.confines() {
                clip = clip.intersect(view.rect(self.shown_rect(el)));
            }
            id = &el.parent;
        }
        clip
    }

    /// `ids` plus everything inside any containers among them.
    fn with_contents(&self, ids: &[String]) -> Vec<String> {
        let mut out = ids.to_vec();
        let mut i = 0;
        while i < out.len() {
            for el in &self.elements {
                if el.parent == out[i] && !out.contains(&el.id) {
                    out.push(el.id.clone());
                }
            }
            i += 1;
        }
        out
    }

    /// The topmost container under the centre of `el`, ignoring `exclude`.
    fn container_at(&self, el: &Element, exclude: &[String]) -> String {
        let found = self.container_under(el.rect().center(), |c| c.id == el.id || exclude.contains(&c.id));
        found.map(|c| c.id.clone()).unwrap_or_default()
    }

    /// The topmost container at `p`, leaving some out.
    fn container_under(&self, p: Pos2, skip: impl Fn(&Element) -> bool) -> Option<&Element> {
        self.elements.iter().rev().find(|c| c.kind.is_container() && !skip(c) && c.rect().contains(p))
    }

    /// Make sure everything inside a container is painted above it.
    fn fix_stacking(&mut self, book: &mut Book, page: &str) {
        let mut z: HashMap<String, f64> =
            self.elements.iter().map(|e| (e.id.clone(), e.z)).collect();
        let mut top = self.top_z();
        let mut raised: Vec<String> = Vec::new();
        for _ in 0..12 {
            let mut changed = false;
            for el in &self.elements {
                let (Some(&parent_z), Some(&own_z)) = (z.get(&el.parent), z.get(&el.id)) else {
                    continue;
                };
                if parent_z >= own_z {
                    z.insert(el.id.clone(), top);
                    top += 1.0;
                    changed = true;
                    if !raised.contains(&el.id) {
                        raised.push(el.id.clone());
                    }
                }
            }
            if !changed {
                break;
            }
        }
        if raised.is_empty() {
            return;
        }
        for id in raised {
            if let Some(mut el) = self.find(&id).cloned() {
                el.z = z[&id];
                book.put_element(page, &el);
            }
        }
        self.commit(book, page);
    }

    pub fn duplicate_selection(&mut self, book: &mut Book, page: &str) {
        let ids = self.with_contents(&self.selection);
        let renamed: HashMap<String, String> =
            ids.iter().map(|id| (id.clone(), new_id())).collect();
        let mut z = self.top_z();
        let mut copies = Vec::new();
        // In paint order, so the copies stack the same way as the originals.
        for el in self.elements.clone() {
            let Some(copy_id) = renamed.get(&el.id) else { continue };
            let mut copy = el;
            let was_selected = self.selection.contains(&copy.id);
            copy.id = copy_id.clone();
            if let Some(parent) = renamed.get(&copy.parent) {
                copy.parent = parent.clone();
            }
            copy.x += 16.0;
            copy.y += 16.0;
            copy.z = z;
            z += 1.0;
            book.put_element(page, &copy);
            if was_selected {
                copies.push(copy.id);
            }
        }
        if !copies.is_empty() {
            self.commit(book, page);
            self.selection = copies;
            self.tool = Tool::Select;
        }
    }

    fn restack(&mut self, book: &mut Book, page: &str, to_front: bool) {
        let ids = if to_front {
            self.with_contents(&self.selection)
        } else {
            self.selection.clone()
        };
        let mut z = if to_front {
            self.top_z()
        } else {
            self.elements.first().map(|e| e.z).unwrap_or(0.0) - ids.len() as f64 - 1.0
        };
        for el in self.elements.clone() {
            if ids.contains(&el.id) {
                let mut el = el;
                el.z = z;
                z += 1.0;
                book.put_element(page, &el);
            }
        }
        self.commit(book, page);
        self.fix_stacking(book, page);
    }

    fn styled(&self, kind: Kind) -> Element {
        let mut el = Element::new(kind);
        el.stroke = self.stroke;
        el.width = self.width;
        el.font = self.font;
        el.z = self.top_z();
        el.text = default_text(kind).to_owned();
        el
    }

    /// The part of the screen the page was last drawn in.
    pub fn screen_rect(&self) -> Rect {
        self.last_rect
    }

    /// Place a widget dragged out of the palette, centred on a screen
    /// position. Returns false when that is not over the page.
    pub fn drop_widget(&mut self, book: &mut Book, page: &str, tool: Tool, screen: Pos2) -> bool {
        let Some(kind) = tool.kind() else { return false };
        if !self.last_rect.contains(screen) {
            return false;
        }
        if self.cache_page != page {
            self.sync(book, page);
        }
        let view = View { origin: self.last_rect.min.to_vec2() + self.pan, zoom: self.zoom };
        let at = view.w(screen) - default_size(kind) / 2.0;
        // A zero-sized drag makes create_shape use the default size.
        self.create_shape(book, page, kind, at, at);
        true
    }

    /// The size, on screen, a widget of this tool would be dropped at.
    pub fn drop_size(&self, tool: Tool) -> Vec2 {
        tool.kind().map_or(Vec2::ZERO, |kind| default_size(kind) * self.zoom)
    }

    /// Store a changed copy of an element (from its settings).
    pub fn update_element(&mut self, book: &mut Book, page: &str, el: &Element) {
        if let Some(old) = self.find(&el.id) {
            for inner in self.carried(old, el) {
                book.put_element(page, &inner);
            }
        }
        book.put_element(page, el);
        self.commit(book, page);
    }

    fn create_shape(&mut self, book: &mut Book, page: &str, kind: Kind, a: Pos2, b: Pos2) {
        let mut el = self.styled(kind);
        let d = b - a;
        if kind.is_linear() {
            let v = if d.length() < 4.0 { default_size(kind) } else { d };
            el.x = a.x;
            el.y = a.y;
            el.w = v.x;
            el.h = v.y;
        } else {
            let r = if d.x.abs() < 6.0 || d.y.abs() < 6.0 {
                Rect::from_min_size(a, default_size(kind))
            } else {
                Rect::from_two_pos(a, b)
            };
            el.x = r.min.x;
            el.y = r.min.y;
            el.w = r.width();
            el.h = r.height();
        }
        el.parent = self.container_at(&el, &[]);
        book.put_element(page, &el);
        self.commit(book, page);
        if d.x.abs() < 6.0 || d.y.abs() < 6.0 {
            self.settle(book, page, std::slice::from_ref(&el.id), &[]);
        }
        self.selection = vec![el.id.clone()];
        self.tool = Tool::Select;
        if kind.is_paper() {
            self.editing = Some(Editing { id: el.id, buf: String::new(), focus: true, held: Vec::new() });
        }
    }

    fn stroke_element(&self, pts: &[Pos2]) -> Element {
        let bounds = Rect::from_points(pts);
        let w = bounds.width().max(0.01);
        let h = bounds.height().max(0.01);
        let mut el = self.styled(Kind::Stroke);
        el.x = bounds.min.x;
        el.y = bounds.min.y;
        el.w = w;
        el.h = h;
        el.points =
            pts.iter().map(|p| [(p.x - bounds.min.x) / w, (p.y - bounds.min.y) / h]).collect();
        el
    }

    fn traced(&self, trace: &Trace) -> Element {
        let mut el = self.stroke_element(&trace.points);
        el.pressure = trace.pressure();
        el
    }

    /// Note where the pencil goes from the moment it is pressed, with every
    /// position since the last frame rather than just the latest.
    fn follow_pencil(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            // Pens tell how hard they are pressed right before each position.
            let mut felt = None;
            for event in &i.events {
                match event {
                    egui::Event::Touch { force, .. } => felt = *force,
                    egui::Event::PointerMoved(at) => {
                        let felt = felt.take().filter(|_| self.pen_pressure);
                        self.force = felt.map(|f| (f.clamp(0.0, 1.0) * 255.0).round() as u8);
                        if self.trailing {
                            self.trail.push((*at, self.force));
                        }
                    }
                    egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, .. } => {
                        self.trailing = *pressed;
                        if *pressed {
                            self.trail.clear();
                            self.trail.push((*pos, self.force));
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    fn create_stroke(&mut self, book: &mut Book, page: &str, mut trace: Trace) {
        let Some(first) = trace.points.first().copied() else { return };
        if trace.points.len() == 1 {
            trace.points.push(first + vec2(0.5, 0.5));
            trace.forces.push(trace.forces[0]);
        }
        let mut el = self.traced(&trace);
        el.parent = self.container_at(&el, &[]);
        book.put_element(page, &el);
        self.commit(book, page);
    }

    fn ghost(&self, kind: Kind, start: Pos2, cur: Pos2) -> Element {
        let mut ghost = self.styled(kind);
        ghost.id = "draft".to_owned();
        if kind.is_linear() {
            ghost.x = start.x;
            ghost.y = start.y;
            ghost.w = cur.x - start.x;
            ghost.h = cur.y - start.y;
        } else {
            let r = Rect::from_two_pos(start, cur);
            ghost.x = r.min.x;
            ghost.y = r.min.y;
            ghost.w = r.width();
            ghost.h = r.height();
        }
        ghost
    }

    /// What is being drawn or dragged right now and not yet committed, so
    /// collaborators can watch it happen.
    pub fn draft(&self) -> Vec<Element> {
        match &self.drag {
            Drag::Draw(trace) if trace.points.len() >= 2 => {
                let mut el = self.traced(trace);
                el.id = "draft".to_owned();
                vec![el]
            }
            Drag::Shape { start, cur } => {
                self.tool.kind().map(|kind| self.ghost(kind, *start, *cur)).into_iter().collect()
            }
            Drag::Move { start, cur, ids, .. } if cur != start => self
                .elements
                .iter()
                .filter(|el| ids.contains(&el.id))
                .map(|el| {
                    let mut moved = el.clone();
                    moved.x += cur.x - start.x;
                    moved.y += cur.y - start.y;
                    moved
                })
                .collect(),
            Drag::Resize { handle, orig, cur } => {
                let el = self.resized_in(orig, *handle, *cur);
                let mut all = self.carried(orig, &el);
                all.insert(0, el);
                all
            }
            _ => Vec::new(),
        }
    }

    fn create_text(&mut self, book: &mut Book, page: &str, at: Pos2) {
        let mut el = self.styled(Kind::Text);
        let size = default_size(Kind::Text);
        el.x = at.x;
        el.y = at.y - self.font * 0.6;
        el.w = size.x;
        el.h = self.font * 1.4;
        el.parent = self.container_at(&el, &[]);
        book.put_element(page, &el);
        self.commit(book, page);
        self.selection = vec![el.id.clone()];
        self.editing = Some(Editing { id: el.id, buf: String::new(), focus: true, held: Vec::new() });
        self.tool = Tool::Select;
    }

    /// A grid with the cells of a table that was copied in a spreadsheet.
    fn table(&self, ctx: &egui::Context, rows: &[Vec<String>]) -> Vec<Element> {
        const PAD: Vec2 = vec2(8.0, 5.0);
        let most = MOST_CELLS as usize;
        let painter = ctx.layer_painter(egui::LayerId::background());
        let lay = |text: &str, width: f32| painter.layout(text.to_owned(), page_font(self.font), Color32::WHITE, width).size();
        let cells: Vec<(Cell, &String)> = rows
            .iter()
            .take(most)
            .enumerate()
            .flat_map(|(row, cells)| {
                cells.iter().take(most).enumerate().map(move |(col, text)| ((col as u16, row as u16), text))
            })
            .filter(|(_, text)| !text.is_empty())
            .collect();
        // All cells are as large as the fullest one needs.
        let scale = self.font / 16.0;
        let widest = cells.iter().map(|(_, text)| lay(text, f32::INFINITY).x).fold(0.0, f32::max);
        let width = (widest.ceil() + 2.0 + 2.0 * PAD.x).clamp(64.0 * scale, 220.0 * scale);
        let sizes: Vec<Vec2> = cells.iter().map(|(_, text)| lay(text, width - 2.0 * PAD.x)).collect();
        let highest = sizes.iter().map(|size| size.y).fold(0.0, f32::max);
        let height = (highest.ceil() + 2.0 * PAD.y).max(32.0 * scale);

        let mut grid = self.styled(Kind::Grid);
        grid.grid.cols = rows[0].len().min(most) as u16;
        grid.grid.rows = rows.len().min(most) as u16;
        grid.w = grid.grid.cols as f32 * width;
        grid.h = grid.grid.rows as f32 * height;
        let area = grid.rect();
        let mut out = vec![grid];
        for ((cell, text), size) in cells.into_iter().zip(sizes) {
            let mut el = self.styled(Kind::Text);
            let size = vec2(size.x.ceil() + 1.0, size.y);
            let at = out[0].grid.cell_rect(area, cell).center() - size / 2.0;
            (el.x, el.y, el.w, el.h) = (at.x, at.y, size.x, size.y);
            el.text = text.clone();
            el.parent = out[0].id.clone();
            out.push(el);
        }
        out
    }

    /// Put a picture on the page. Large pictures are scaled down first so a
    /// book stays light enough to send to collaborators.
    pub fn insert_image(
        &mut self,
        book: &mut Book,
        page: &str,
        bytes: Vec<u8>,
        at: Pos2,
    ) -> anyhow::Result<()> {
        let img = image::load_from_memory(&bytes)?;
        // Files of kinds that cannot be shown everywhere, such as BMP, become PNG.
        let file = crate::render::mime(&bytes).is_some().then_some(bytes);
        self.insert_picture(book, page, img, file, at)
    }

    /// `file` is the picture as it was stored, if it was.
    fn insert_picture(
        &mut self,
        book: &mut Book,
        page: &str,
        img: image::DynamicImage,
        file: Option<Vec<u8>>,
        at: Pos2,
    ) -> anyhow::Result<()> {
        let large = img.width().max(img.height()) > 2000;
        let img = if large { img.thumbnail(2000, 2000) } else { img };
        let bytes = match file.filter(|_| !large) {
            Some(bytes) => bytes,
            None => {
                let mut out = std::io::Cursor::new(Vec::new());
                img.write_to(&mut out, image::ImageFormat::Png)?;
                out.into_inner()
            }
        };
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let scale = (480.0 / iw.max(ih)).min(1.0);
        let mut el = self.styled(Kind::Image);
        el.w = iw * scale;
        el.h = ih * scale;
        el.x = at.x - el.w / 2.0;
        el.y = at.y - el.h / 2.0;
        el.blob = book.add_blob(bytes);
        el.parent = self.container_at(&el, &[]);
        book.put_element(page, &el);
        self.commit(book, page);
        self.settle(book, page, std::slice::from_ref(&el.id), &[]);
        self.selection = vec![el.id];
        self.tool = Tool::Select;
        Ok(())
    }

    /// Put on the page what was copied from this or another one, cells copied
    /// in a spreadsheet, or pasted pictures: copied ones, such as screenshots, and picture files copied in
    /// a file manager.
    fn paste(&mut self, ctx: &egui::Context, book: &mut Book, page: &str) {
        let typing_elsewhere = self.editing.is_none() && ctx.egui_wants_keyboard_input();
        if !self.keys_enabled || typing_elsewhere {
            return;
        }
        let (mut pictures, mut files, mut texts) = (Vec::new(), Vec::new(), Vec::new());
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::PasteImage(picture) => pictures.push(picture.clone()),
                    // While writing, a path is just text.
                    egui::Event::Paste(text) if self.editing.is_none() => texts.push(text.clone()),
                    _ => {}
                }
            }
        });
        if pictures.is_empty() && texts.is_empty() {
            return;
        }
        let mut copied = Vec::new();
        let mut tables = Vec::new();
        for text in texts {
            match crate::clip::recall(&text) {
                Some(clip) => copied.push(clip),
                None => match crate::table::rows(&text) {
                    Some(table) => tables.push(table),
                    None => files.extend(picture_files(&text)),
                },
            }
        }
        // At the pointer if it is over the page, or else in the middle.
        let pointer = ctx.input(|i| i.pointer.hover_pos()).filter(|at| self.last_rect.contains(*at));
        let now = ctx.cumulative_frame_nr();
        let chosen = self.paste_at.take().filter(|(_, frame)| now <= frame + 3).map(|(at, _)| at);
        let mut at = match (chosen, pointer) {
            (Some(at), _) => at,
            (None, Some(at)) => ((at - self.last_rect.min - self.pan) / self.zoom).to_pos2(),
            (None, None) => self.view_center(),
        };
        for clip in copied {
            let elements = clip.unpack(book);
            self.put_copied(book, page, elements, at);
        }
        for table in tables {
            let elements = self.table(ctx, &table);
            self.put_copied(book, page, elements, at);
            if table.len().max(table[0].len()) > MOST_CELLS as usize {
                self.say(ctx, tf("Only the first {n} rows and columns fit in a grid", &[("n", &MOST_CELLS)]));
            }
        }
        if pictures.is_empty() && files.is_empty() {
            return;
        }
        let mut results = Vec::new();
        let mut added = Vec::new();
        for picture in pictures {
            let [w, h] = picture.resolution();
            let pixels = picture.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
            let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, pixels) else { continue };
            results.push(self.insert_picture(book, page, img.into(), None, at));
            added.append(&mut self.selection);
            at += Vec2::splat(24.0);
        }
        for file in files {
            let bytes = std::fs::read(&file).map_err(anyhow::Error::from);
            results.push(bytes.and_then(|bytes| self.insert_image(book, page, bytes, at)));
            added.append(&mut self.selection);
            at += Vec2::splat(24.0);
        }
        self.selection = added;
        self.paste_error = results
            .into_iter()
            .find_map(|result| result.err())
            .map(|e| tf("Could not insert that picture: {e}", &[("e", &e)]));
    }

    fn texture(&mut self, ctx: &egui::Context, book: &Book, hash: &str) {
        if self.textures.contains_key(hash) {
            return;
        }
        let texture = book
            .blob(hash)
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture(format!("blob-{hash}"), color, egui::TextureOptions::LINEAR)
            });
        self.textures.insert(hash.to_owned(), texture);
    }

    fn finish_editing(&mut self, ui: &Ui, book: &mut Book, page: &str) {
        let Some(edit) = self.editing.take() else { return };
        let Some(mut el) = self.find(&edit.id).cloned() else { return };
        if el.kind == Kind::Text {
            if edit.buf.trim().is_empty() {
                book.delete_element(page, &el.id);
                self.selection.retain(|id| id != &el.id);
            } else {
                // Fit the box to the text that was typed.
                let galley =
                    ui.painter().layout(edit.buf.clone(), page_font(el.font), Color32::WHITE, el.w);
                el.h = galley.size().y.max(el.font * 1.3);
                el.text = edit.buf;
                book.put_element(page, &el);
            }
        } else if el.kind == Kind::Doc {
            el.text = edit.buf;
            if el.text.trim().is_empty() {
                book.delete_element(page, &el.id);
                self.selection.retain(|id| id != &el.id);
            } else {
                el.h = el.h.max(doc_height(ui.painter(), &el));
                book.put_element(page, &el);
            }
        }
        self.commit(book, page);
        if el.kind == Kind::Text {
            self.settle(book, page, std::slice::from_ref(&el.id), std::slice::from_ref(&el.parent));
        }
    }

    /// What is selected once a selection frame from `start` to `cur` is let
    /// go. With Shift, it adds to what was selected.
    fn caught(&self, start: Pos2, cur: Pos2, shift: bool) -> Vec<String> {
        let area = Rect::from_two_pos(start, cur);
        let mut ids = if shift { self.selection.clone() } else { Vec::new() };
        for el in &self.elements {
            if area.intersects(el.rect()) && !ids.contains(&el.id) {
                ids.push(el.id.clone());
            }
        }
        ids
    }

    /// The grids and other containers these are in now.
    fn parents(&self, ids: &[String]) -> Vec<String> {
        ids.iter().filter_map(|id| self.find(id)).map(|el| el.parent.clone()).collect()
    }

    /// The contents of a grid after it changes from `old` to `new`.
    fn carried(&self, old: &Element, new: &Element) -> Vec<Element> {
        if new.kind != Kind::Grid || (old.rect() == new.rect() && old.grid == new.grid) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for el in self.elements.iter().filter(|el| el.parent == old.id) {
            let change = grid::carry((&old.grid, old.rect()), (&new.grid, new.rect()), el.rect());
            out.extend(self.changed(el, change));
        }
        out
    }

    /// An element after a change, with what is in it. Only drawings, shapes
    /// and pictures are scaled; the rest is moved.
    fn changed(&self, el: &Element, change: Change) -> Vec<Element> {
        let mut new = el.clone();
        if scales(el.kind) {
            let at = change.at(pos2(el.x, el.y));
            (new.x, new.y) = (at.x, at.y);
            new.w *= change.scale.x;
            new.h *= change.scale.y;
            return vec![new];
        }
        let by = change.at(el.rect().center()) - el.rect().center();
        let inside = self.with_contents(std::slice::from_ref(&el.id));
        let moved = |el: &Element| Element { x: el.x + by.x, y: el.y + by.y, ..el.clone() };
        self.elements.iter().filter(|el| inside.contains(&el.id)).map(moved).collect()
    }

    /// The things among `ids` that are not inside another one of them.
    fn outermost(&self, ids: &[String]) -> Vec<&Element> {
        ids.iter().filter_map(|id| self.find(id)).filter(|el| !ids.contains(&el.parent)).collect()
    }

    /// Whether a cell has something in it, other than `ids`. Drawings do not
    /// count: they may well be what the cell looks like.
    fn cell_taken(&self, board: &Element, cell: Cell, ids: &[String]) -> bool {
        let area = board.grid.cell_rect(board.rect(), cell);
        self.elements.iter().any(|el| {
            el.parent == board.id
                && !ids.contains(&el.id)
                && el.kind != Kind::Stroke
                && !el.kind.is_linear()
                && area.contains(el.rect().center())
        })
    }

    /// Where these end up when they are dropped: how far they move, and the
    /// grid they come into as one piece, if there is one. Things larger than
    /// a cell go to the one under the mouse, not to the one in their middle.
    fn drop_of(&self, start: Pos2, cur: Pos2, ids: &[String]) -> (Vec2, Option<&Element>) {
        let by = cur - start;
        let roots = self.outermost(ids);
        let Some(bounds) = roots.iter().map(|el| el.rect()).reduce(|a, b| a.union(b)) else { return (by, None) };
        let kept = |el: &&Element| self.find(&el.parent).is_some_and(|c| c.kind.confines());
        if !one_piece(&roots) || roots.iter().any(kept) {
            return (by, None);
        }
        let grid_at = |p| self.container_under(p, |c| ids.contains(&c.id)).filter(|c| c.kind == Kind::Grid);
        let shrinks = |el: &&Element| match el.kind {
            Kind::Line | Kind::Arrow => roots.len() > 1,
            Kind::Text | Kind::Doc => true,
            kind => scales(kind),
        };
        if let Some(board) = grid_at(cur).filter(|board| roots.iter().any(|el| el.parent != board.id)) {
            let size = board.grid.cell_size(board.rect());
            let large = bounds.width() > size.x || bounds.height() > size.y;
            if large && roots.iter().all(shrinks) {
                return (cur - bounds.center(), Some(board));
            }
        }
        (by, grid_at(bounds.center() + by))
    }

    /// Put things that were dropped on a grid in the middle of their cell.
    /// `before` says where each was; what comes from elsewhere is made to fit.
    fn settle(&mut self, book: &mut Book, page: &str, ids: &[String], before: &[String]) {
        let mut groups: Vec<Vec<&Element>> = Vec::new();
        let roots = self.outermost(ids);
        let on_grid: Vec<&Element> = roots
            .into_iter()
            .filter(|el| self.find(&el.parent).is_some_and(|c| c.kind == Kind::Grid))
            .collect();
        let Some(board) = on_grid.first().and_then(|el| self.find(&el.parent)) else { return };
        let Some(bounds) = on_grid.iter().map(|el| el.rect()).reduce(|a, b| a.union(b)) else { return };
        let size = board.grid.cell_size(board.rect());
        if one_piece(&on_grid) || (bounds.width() <= size.x && bounds.height() <= size.y) {
            groups.push(on_grid);
        } else {
            // Several pieces, each in a cell of its own.
            groups.extend(on_grid.into_iter().map(|el| vec![el]));
        }
        let mut changed = Vec::new();
        for group in groups {
            let entering = group.iter().any(|el| !before.contains(&el.parent));
            changed.extend(self.settled(board, &group, entering));
        }
        if changed.is_empty() {
            return;
        }
        for el in changed {
            book.put_element(page, &el);
        }
        self.commit(book, page);
    }

    /// One thing, or a drawing made of several, in the middle of its cell.
    fn settled(&self, board: &Element, group: &[&Element], entering: bool) -> Vec<Element> {
        let Some(bounds) = group.iter().map(|el| el.rect()).reduce(|a, b| a.union(b)) else { return Vec::new() };
        let Some(cell) = board.grid.cell_at(board.rect(), bounds.center()) else { return Vec::new() };
        let area = board.grid.cell_rect(board.rect(), cell);
        let inner = area.shrink(area.width().min(area.height()) * 0.08);
        if let ([el], Some(ctx)) = (group, &self.ctx) {
            if let Some(mut el) = fit_text(ctx, el, inner, entering) {
                el.x = inner.center().x - el.w / 2.0;
                el.y = inner.center().y - el.h / 2.0;
                return vec![el];
            }
        }
        let small = bounds.width() <= area.width() && bounds.height() <= area.height();
        let line = group.len() == 1 && group[0].kind.is_linear();
        let scalable = group.iter().all(|el| scales(el.kind));
        // An arrow between cells, a marked area or a window stay as they are.
        if !small && (!entering || line || !scalable) {
            return Vec::new();
        }
        let scale = if entering && scalable {
            (inner.width() / bounds.width().max(0.01)).min(inner.height() / bounds.height().max(0.01)).min(1.0)
        } else {
            1.0
        };
        let ids: Vec<String> = group.iter().map(|el| el.id.clone()).collect();
        // Next to what is there already, not on top of it.
        let to = if self.cell_taken(board, cell, &ids) {
            let room = ((area.size() - bounds.size() * scale) / 2.0).max(Vec2::ZERO);
            area.center() + (bounds.center() - area.center()).clamp(-room, room)
        } else {
            area.center()
        };
        let change = Change::around(bounds.center(), to, Vec2::splat(scale));
        group.iter().flat_map(|el| self.changed(el, change)).collect()
    }

    /// The cell that what is being moved would settle in.
    fn landing(&self) -> Option<(&Element, Cell)> {
        let Drag::Move { start, cur, ids, .. } = &self.drag else { return None };
        let (by, board) = self.drop_of(*start, *cur, ids);
        let board = board.filter(|_| start != cur)?;
        let roots = self.outermost(ids);
        let entering = roots.iter().any(|el| el.parent != board.id);
        let moved: Vec<Element> =
            roots.iter().map(|el| Element { x: el.x + by.x, y: el.y + by.y, ..(*el).clone() }).collect();
        if self.settled(board, &moved.iter().collect::<Vec<_>>(), entering).is_empty() {
            return None;
        }
        let bounds = moved.iter().map(|el| el.rect()).reduce(|a, b| a.union(b))?;
        Some((board, board.grid.cell_at(board.rect(), bounds.center())?))
    }

    /// The selected element that has settings to show, and where it is on
    /// screen. Not while it is being dragged or written in.
    pub fn settings_of(&self) -> Option<(&Element, Rect)> {
        let [only] = self.selection.as_slice() else { return None };
        let el = self.find(only).filter(|el| el.kind.is_widget() || el.kind == Kind::Grid)?;
        if self.editing.is_some() || !matches!(self.drag, Drag::None) {
            return None;
        }
        let view = View { origin: self.last_rect.min.to_vec2() + self.pan, zoom: self.zoom };
        Some((el, view.rect(el.rect())))
    }

    /// What is directly inside this one, and what this one is in.
    pub fn contents_of(&self, id: &str) -> Vec<&Element> {
        self.elements.iter().filter(|el| el.parent == id).collect()
    }

    pub fn container_of(&self, el: &Element) -> Option<&Element> {
        self.find(&el.parent)
    }

    /// Pull what is being moved or resized into line with what is around it,
    /// when it is close, and note the guides that show it.
    fn line_up(&mut self, snap: bool, visible: Rect) {
        self.guides.clear();
        // On a grid, it goes to the middle of its cell instead.
        if !snap || self.landing().is_some() {
            return;
        }
        let (parent, ids) = match &self.drag {
            Drag::Move { start, cur, ids, free } if start != cur => {
                // The first one that is not inside another one that moves too.
                let first = ids.iter().filter_map(|id| self.find(id)).find(|el| !ids.contains(&el.parent));
                let parent = first.filter(|_| !free).map(|el| el.parent.clone()).unwrap_or_default();
                (parent, ids.clone())
            }
            Drag::Resize { orig, .. } if !orig.kind.is_linear() => {
                (orig.parent.clone(), self.with_contents(std::slice::from_ref(&orig.id)))
            }
            _ => return,
        };
        // Neighbours in the same place, and that place itself. Handwriting
        // and lines have no sides worth lining up with.
        let targets: Vec<Rect> = self
            .elements
            .iter()
            .filter(|el| el.parent == parent || el.id == parent)
            .filter(|el| !ids.contains(&el.id) && el.kind != Kind::Stroke && !el.kind.is_linear())
            .map(|el| el.rect())
            .filter(|r| r.intersects(visible))
            .collect();
        let reach = SNAP / self.zoom;
        let mut guides = Vec::new();
        match &self.drag {
            Drag::Move { start, cur, ids, free } => {
                let rects = ids.iter().filter_map(|id| self.find(id)).map(|el| el.rect());
                let Some(bounds) = rects.reduce(|a, b| a.union(b)) else { return };
                let moving = bounds.translate(*cur - *start);
                let by = vec2(
                    snap_by(&sides(moving, 0), &targets, 0, reach),
                    snap_by(&sides(moving, 1), &targets, 1, reach),
                );
                let mut delta = *cur + by - *start;
                if !free {
                    delta = self.confined_delta(delta, ids);
                }
                let moved = bounds.translate(delta);
                for axis in 0..2 {
                    guides.extend(guides_for(moved, &sides(moved, axis), &targets, axis));
                }
                let to = *start + delta;
                if let Drag::Move { cur, .. } = &mut self.drag {
                    *cur = to;
                }
            }
            Drag::Resize { handle, orig, cur } => {
                // The height of a picture follows from its width.
                let axes = if orig.kind == Kind::Image { 0..1 } else { 0..2 };
                let mut to = *cur;
                for axis in axes.clone() {
                    to[axis] += snap_by(&[(cur[axis], false)], &targets, axis, reach);
                }
                let shown = self.resized_in(orig, *handle, to).rect();
                for axis in axes {
                    guides.extend(guides_for(shown, &[(to[axis], false)], &targets, axis));
                }
                if let Drag::Resize { cur, .. } = &mut self.drag {
                    *cur = to;
                }
            }
            _ => {}
        }
        self.guides = guides;
    }

    fn finish_drag(&mut self, painter: &Painter, book: &mut Book, page: &str, shift: bool) {
        self.guides.clear();
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => {}
            Drag::Draw(trace) => self.create_stroke(book, page, trace),
            Drag::Shape { start, cur } => {
                if let Some(kind) = self.tool.kind() {
                    self.create_shape(book, page, kind, start, cur);
                }
            }
            Drag::Move { start, cur, ids, free } => {
                if cur != start {
                    // Holding Ctrl leaves them where they are put.
                    let settle = !painter.ctx().input(|i| i.modifiers.command);
                    let (d, board) = if settle { self.drop_of(start, cur, &ids) } else { (cur - start, None) };
                    let board = board.map(|board| board.id.clone());
                    let before = self.parents(&ids);
                    for id in &ids {
                        if let Some(mut el) = self.find(id).cloned() {
                            el.x += d.x;
                            el.y += d.y;
                            // Contents stay in their container. Only loose
                            // elements, and ones pulled out with Alt, are
                            // re-homed to whatever they were dropped on.
                            let homeless = self.find(&el.parent).is_none_or(|c| !c.kind.confines());
                            if !ids.contains(&el.parent) && (free || homeless) {
                                el.parent = board.clone().unwrap_or_else(|| self.container_at(&el, &ids));
                            }
                            book.put_element(page, &el);
                        }
                    }
                    self.commit(book, page);
                    self.fix_stacking(book, page);
                    if settle {
                        self.settle(book, page, &ids, &before);
                    }
                }
            }
            Drag::Resize { handle, orig, cur } => {
                let mut el = self.resized_in(&orig, handle, cur);
                if el.kind == Kind::Doc {
                    el.w = el.w.max(80.0);
                    el.h = el.h.max(doc_height(painter, &el));
                }
                for inner in self.carried(&orig, &el) {
                    book.put_element(page, &inner);
                }
                book.put_element(page, &el);
                self.commit(book, page);
            }
            Drag::Marquee { start, cur } => {
                self.selection = self.caught(start, cur, shift);
            }
            Drag::Paint(_) => book.undo_together(false),
            Drag::Erase { any } => {
                if any {
                    self.commit(book, page);
                }
            }
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context, book: &mut Book, page: &str, dark: Option<Color32>) {
        if !self.keys_enabled || self.editing.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let (del, undo, redo, dup, all, esc) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                cmd && !i.modifiers.shift && i.key_pressed(Key::Z),
                cmd && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z))),
                cmd && i.key_pressed(Key::D),
                cmd && i.key_pressed(Key::A),
                i.key_pressed(Key::Escape),
            )
        });
        if del {
            self.delete_selection(book, page);
        }
        if undo {
            book.undo();
            self.sync(book, page);
        }
        if redo {
            book.redo();
            self.sync(book, page);
        }
        if dup {
            self.duplicate_selection(book, page);
        }
        // These come as events of their own, not as keys.
        let (copy, cut) = ctx.input(|i| {
            (i.events.contains(&egui::Event::Copy), i.events.contains(&egui::Event::Cut))
        });
        if ctx.input_mut(|i| i.consume_shortcut(&COPY_PICTURE)) {
            self.copy_picture(ctx, book, dark);
        }
        if cut {
            self.cut_selection(ctx, book, page);
        } else if copy {
            self.copy_selection(ctx, book);
        }
        if all {
            self.select_all();
        }
        if esc {
            self.selection.clear();
            self.tool = Tool::Select;
        }
        for action in self.keymap.pressed(ctx) {
            match action {
                Action::Tool(tool) => self.tool = tool,
                Action::Delete => self.delete_selection(book, page),
            }
        }
        self.settle_tool();
    }

    /// Let go of what is selected when a drawing tool is picked up. Otherwise
    /// it would stay outlined, and choosing a colour to draw with would change
    /// it too.
    fn settle_tool(&mut self) {
        if self.tool != self.last_tool && !matches!(self.tool, Tool::Select | Tool::Pan) {
            self.selection.clear();
        }
        self.last_tool = self.tool;
    }

    /// Draw the page and handle all interaction with it.
    /// Returns the pointer position in page coordinates while it is over the
    /// canvas (used for presence).
    pub fn show(
        &mut self,
        ui: &mut Ui,
        book: &mut Book,
        page: &str,
        show_grid: bool,
        show_minimap: bool,
        cursors: &[RemoteCursor],
        drafts: &[Element],
    ) -> Option<Pos2> {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        self.last_rect = rect;
        self.settle_tool();

        if self.cache_page != page {
            self.selection.clear();
            self.editing = None;
            self.drag = Drag::None;
            book.undo_together(false);
        }
        if self.cache_page != page || self.cache_rev != book.rev {
            self.sync(book, page);
            // Somebody else may have typed into the text being edited.
            if let Some(edit) = &mut self.editing {
                if let Some(el) = self.elements.iter().find(|e| e.id == edit.id) {
                    edit.buf = el.text.clone();
                }
            }
        }

        // ---------------------------------------------------- zoom and pan
        if resp.hovered() {
            let (zoom_delta, scroll, pointer) =
                ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.pointer.hover_pos()));
            let zoom_delta = if self.wheel_zooms && zoom_delta == 1.0 {
                (scroll.y * 0.004).exp()
            } else {
                zoom_delta
            };
            if zoom_delta != 1.0 {
                if let Some(ptr) = pointer {
                    let view = View { origin: rect.min.to_vec2() + self.pan, zoom: self.zoom };
                    let anchor = view.w(ptr);
                    self.zoom = (self.zoom * zoom_delta).clamp(0.1, 8.0);
                    self.pan = (ptr - rect.min) - anchor.to_vec2() * self.zoom;
                }
            } else if scroll != Vec2::ZERO {
                self.pan += scroll;
            }
        }
        self.ctx = Some(ctx.clone());
        let (shift, space) = ctx.input(|i| (i.modifiers.shift, i.key_down(Key::Space)));
        let space = space && self.editing.is_none() && !ctx.egui_wants_keyboard_input();
        let panning = self.tool == Tool::Pan || space;
        if resp.dragged_by(PointerButton::Middle)
            || (panning && resp.dragged_by(PointerButton::Primary))
        {
            self.pan += resp.drag_delta();
        }
        let view = View { origin: rect.min.to_vec2() + self.pan, zoom: self.zoom };
        let tol = 5.0 / self.zoom;
        // With Alt, the pencil and the paint bucket take a colour instead.
        let picking = matches!(self.tool, Tool::Pen | Tool::Fill)
            && !panning
            && matches!(self.drag, Drag::None)
            && ctx.input(|i| i.modifiers.alt);

        if resp.hovered() || resp.dragged() {
            let hover = resp.hover_pos().map(|s| view.w(s));
            let icon = self.cursor_icon(&resp, panning, hover, tol);
            // The cross marks the point; the bucket beside it is drawn here,
            // as systems have none among their cursors.
            if picking {
                if let Some(at) = resp.hover_pos() {
                    let color = self.color_at(book, view.w(at), tol, p.dark);
                    paint_picker(&ctx, at, color.map(|c| adapt(fill_ink(c, false), p.dark)));
                }
            } else if self.tool == Tool::Fill && icon == CursorIcon::Crosshair {
                if let Some(at) = resp.hover_pos() {
                    let still = ctx.input(|i| i.pointer.delta() == Vec2::ZERO);
                    if !still {
                        ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    }
                    let works = self.can_pour(view.w(at), still);
                    paint_bucket(&ctx, at, self.fill.map(|c| adapt(c, p.dark)), works);
                }
            }
            ctx.set_cursor_icon(icon);
        }

        // ----------------------------------------------------------- tools
        if self.tool == Tool::Pen {
            self.follow_pencil(&ctx);
        }
        let pointer_w = resp.interact_pointer_pos().map(|s| view.w(s));
        if !panning {
            if resp.drag_started_by(PointerButton::Primary) {
                let origin = ctx.input(|i| i.pointer.press_origin());
                if let Some(start) = origin.map(|s| view.w(s)).or(pointer_w) {
                    self.drag = match self.tool {
                        _ if picking => {
                            self.pick_color(book, start, tol, p.dark);
                            Drag::None
                        }
                        Tool::Select => self.begin_select_drag(start, tol, shift),
                        Tool::Pen => Drag::Draw(Trace::default()),
                        Tool::Eraser => Drag::Erase { any: false },
                        Tool::Fill => self.begin_paint(book, page, start),
                        Tool::Text | Tool::Pan => Drag::None,
                        _ => Drag::Shape { start, cur: start },
                    };
                }
            }
            if resp.dragged_by(PointerButton::Primary) {
                if let Some(pw) = pointer_w {
                    let mut erase = None;
                    // Contents cannot be dragged out of their container
                    // unless Alt is held.
                    let alt = ctx.input(|i| i.modifiers.alt);
                    let held = match &self.drag {
                        Drag::Move { start, ids, .. } if !alt => {
                            Some(*start + self.confined_delta(pw - *start, ids))
                        }
                        _ => None,
                    };
                    let pw = held.unwrap_or(pw);
                    if let Drag::Move { free, .. } = &mut self.drag {
                        *free = alt;
                    }
                    match &mut self.drag {
                        Drag::Draw(trace) => {
                            let min = 0.75 / self.zoom;
                            for (at, force) in self.trail.drain(..) {
                                trace.add(view.w(at), force, min);
                            }
                            trace.add(pw, self.force, min);
                        }
                        Drag::Shape { start, cur } => {
                            *cur = match self.tool.kind().filter(|_| shift) {
                                Some(kind) => perfect_end(kind, *start, pw),
                                None => pw,
                            };
                        }
                        Drag::Resize { handle, orig, cur } => {
                            *cur = if shift { perfect_corner(orig, *handle, pw) } else { pw };
                        }
                        Drag::Move { cur, .. }
                        | Drag::Marquee { cur, .. } => *cur = pw,
                        Drag::Erase { any } => {
                            if let Some(id) =
                                self.elements.iter().rev().find(|e| hit(e, pw, tol)).map(|e| e.id.clone())
                            {
                                *any = true;
                                erase = Some(id);
                            }
                        }
                        Drag::None | Drag::Paint(_) => {}
                    }
                    self.drag = match std::mem::replace(&mut self.drag, Drag::None) {
                        Drag::Paint(mut paint) => {
                            self.paint_along(book, page, &mut paint, pw);
                            Drag::Paint(paint)
                        }
                        other => other,
                    };
                    // Holding Ctrl leaves things exactly where they are put.
                    let even = shift && matches!(self.drag, Drag::Resize { .. });
                    let snap = !even && !ctx.input(|i| i.modifiers.command);
                    self.line_up(snap, Rect::from_min_max(view.w(rect.min), view.w(rect.max)));
                    if let Some(id) = erase {
                        book.delete_element(page, &id);
                        self.elements.retain(|e| e.id != id);
                        self.selection.retain(|s| s != &id);
                    }
                }
            }
            if resp.drag_stopped() {
                if let Drag::Draw(trace) = &mut self.drag {
                    // The last bit, up to where it was let go.
                    for (at, force) in self.trail.drain(..) {
                        trace.add(view.w(at), force, 0.75 / self.zoom);
                    }
                }
                self.finish_drag(&painter, book, page, shift);
            }

            if resp.clicked() {
                if let Some(at) = pointer_w {
                    match self.tool {
                        _ if picking => self.pick_color(book, at, tol, p.dark),
                        Tool::Select => match self.hit_test(at, tol) {
                            Some(id) if shift => {
                                if let Some(i) = self.selection.iter().position(|s| s == &id) {
                                    self.selection.remove(i);
                                } else {
                                    self.selection.push(id);
                                }
                            }
                            Some(id) => {
                                self.press_in_doc(&painter, book, page, &id, at, view);
                                self.selection = vec![id];
                            }
                            None => self.selection.clear(),
                        },
                        Tool::Text => self.create_text(book, page, at),
                        Tool::Pen => {
                            // A dot, as big as the pen was pressed.
                            let force = self.trail.drain(..).filter_map(|(_, force)| force).max();
                            self.create_stroke(book, page, Trace { points: vec![at], forces: vec![force] });
                        }
                        Tool::Eraser => {
                            if let Some(id) = self.hit_test(at, tol) {
                                book.delete_element(page, &id);
                                self.commit(book, page);
                            }
                        }
                        Tool::Fill => {
                            self.pour(book, page, at);
                        }
                        Tool::Pan => {}
                        tool => {
                            if let Some(kind) = tool.kind() {
                                self.create_shape(book, page, kind, at, at);
                            }
                        }
                    }
                }
            }
            if resp.double_clicked() && self.tool == Tool::Select {
                if let Some(at) = pointer_w {
                    if self.hit_test(at, tol).is_some_and(|id| {
                        // Empty space inside a window or panel counts as page.
                        self.find(&id).is_none_or(|el| {
                            !el.kind.is_container() || (el.kind.confines() && at.y - el.rect().top() <= 26.0)
                        })
                    }) {
                        // The middle of a shape is a place to write; its edge
                        // (or its label) is where the label is edited.
                        if self.double_click_text && self.in_open_middle(ui, at, tol) {
                            self.create_text(book, page, at);
                        } else {
                            self.start_editing_at(at, tol);
                        }
                    } else if self.double_click_text {
                        self.create_text(book, page, at);
                    }
                }
            }
        }

        // ---------------------------------------------------- context menu
        if resp.secondary_clicked() {
            self.menu_at = resp.interact_pointer_pos().map(|s| view.w(s));
            if let Some(at) = self.menu_at {
                match self.hit_test(at, tol) {
                    Some(id) => {
                        if !self.selection.contains(&id) {
                            self.selection = vec![id];
                        }
                        self.tool = Tool::Select;
                    }
                    None => self.selection.clear(),
                }
            }
        }
        let mut action = None;
        let mut picture = false;
        let shortcut = |key| ctx.format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key));
        if self.selection.is_empty() {
            resp.context_menu(|ui| {
                if ui.add(egui::Button::new(t("Paste")).shortcut_text(shortcut(Key::V))).clicked() {
                    action = Some(MenuAction::Paste);
                    ui.close();
                }
                if ui.add(egui::Button::new(t("Copy as picture")).shortcut_text(ctx.format_shortcut(&COPY_PICTURE))).clicked() {
                    picture = true;
                    ui.close();
                }
                if ui.add(egui::Button::new(t("Select all")).shortcut_text(shortcut(Key::A))).clicked() {
                    action = Some(MenuAction::SelectAll);
                    ui.close();
                }
            });
        } else {
            let single_text = self.selection.len() == 1
                && self.find(&self.selection[0]).is_some_and(|e| e.kind.has_text());
            resp.context_menu(|ui| {
                if single_text && ui.button(t("Edit text")).clicked() {
                    action = Some(MenuAction::EditText);
                    ui.close();
                }
                for (name, key, what) in [
                    (t("Cut"), Key::X, MenuAction::Cut),
                    (t("Copy"), Key::C, MenuAction::Copy),
                    (t("Paste"), Key::V, MenuAction::Paste),
                ] {
                    if ui.add(egui::Button::new(name).shortcut_text(shortcut(key))).clicked() {
                        action = Some(what);
                        ui.close();
                    }
                }
                if ui.add(egui::Button::new(t("Copy as picture")).shortcut_text(ctx.format_shortcut(&COPY_PICTURE))).clicked() {
                    picture = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(t("Bring to front")).clicked() {
                    action = Some(MenuAction::Front);
                    ui.close();
                }
                if ui.button(t("Send to back")).clicked() {
                    action = Some(MenuAction::Back);
                    ui.close();
                }
                if ui.button(t("Duplicate")).clicked() {
                    action = Some(MenuAction::Duplicate);
                    ui.close();
                }
                ui.separator();
                let key = self.keymap.key_of(Action::Delete).map(|k| self.layout.label(k));
                let hint = key.unwrap_or_else(|| t("Del").to_owned());
                if ui.add(egui::Button::new(t("Delete")).shortcut_text(hint)).clicked() {
                    action = Some(MenuAction::Delete);
                    ui.close();
                }
            });
        }
        match action {
            Some(MenuAction::Front) => self.restack(book, page, true),
            Some(MenuAction::Back) => self.restack(book, page, false),
            Some(MenuAction::Copy) => {
                self.copy_selection(&ctx, book);
            }
            Some(MenuAction::Cut) => self.cut_selection(&ctx, book, page),
            Some(MenuAction::Paste) => {
                self.paste_at = self.menu_at.map(|at| (at, ctx.cumulative_frame_nr()));
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            Some(MenuAction::SelectAll) => self.select_all(),
            Some(MenuAction::Duplicate) => self.duplicate_selection(book, page),
            Some(MenuAction::Delete) => self.delete_selection(book, page),
            Some(MenuAction::EditText) => {
                if let Some(el) = self.find(&self.selection[0]).cloned() {
                    self.editing = Some(Editing { id: el.id, buf: el.text, focus: true, held: Vec::new() });
                }
            }
            None => {}
        }

        let dark = p.dark.then_some(p.canvas);
        if picture {
            self.copy_picture(&ctx, book, dark);
        }
        self.keyboard(&ctx, book, page, dark);
        self.finish_copying(&ctx);
        self.paste(&ctx, book, page);

        // ------------------------------------------------- dropped pictures
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Ok(bytes) = file.bytes() {
                let at = ctx
                    .pointer_latest_pos()
                    .filter(|s| rect.contains(*s))
                    .map(|s| view.w(s))
                    .unwrap_or_else(|| self.view_center());
                let _ = self.insert_image(book, page, bytes, at);
            }
        }

        // ----------------------------------------------------------- paint
        painter.rect_filled(rect, 0, p.canvas);
        if show_grid {
            paint_grid(&painter, rect, view, p);
        }

        let blobs: Vec<String> = self
            .elements
            .iter()
            .filter(|e| e.kind == Kind::Image && !e.blob.is_empty())
            .map(|e| e.blob.clone())
            .collect();
        for hash in blobs {
            self.texture(&ctx, book, &hash);
        }

        let editing_id = self.editing.as_ref().map(|e| e.id.clone());
        // While a selection frame is drawn, what it would select shows already.
        let caught = match &self.drag {
            Drag::Marquee { start, cur } => Some(self.caught(*start, *cur, shift)),
            _ => None,
        };
        let marked = caught.as_ref().unwrap_or(&self.selection);
        // The contents of a grid move along while it is resized.
        let carried = match &self.drag {
            Drag::Resize { handle, orig, cur } => self.carried(orig, &self.resized_in(orig, *handle, *cur)),
            _ => Vec::new(),
        };
        for el in &self.elements {
            // Somebody else is dragging this one: their live copy is painted below.
            if drafts.iter().any(|d| d.id == el.id) {
                continue;
            }
            let selected = marked.contains(&el.id);
            let shown: Cow<'_, Element> = match &self.drag {
                Drag::Move { start, cur, ids, .. } if ids.contains(&el.id) => {
                    let mut moved = el.clone();
                    moved.x += cur.x - start.x;
                    moved.y += cur.y - start.y;
                    Cow::Owned(moved)
                }
                Drag::Resize { handle, orig, cur } if orig.id == el.id => {
                    Cow::Owned(self.resized_in(orig, *handle, *cur))
                }
                _ => Cow::Borrowed(carried.iter().find(|c| c.id == el.id).unwrap_or(el)),
            };
            // Contents are cut off at the edges of their container, except
            // while being pulled out of it.
            let escaping = matches!(&self.drag, Drag::Move { ids, free: true, .. }
                if ids.contains(&el.id) && !ids.contains(&el.parent));
            let clipped;
            let painter = if escaping || el.parent.is_empty() {
                &painter
            } else {
                clipped = painter.with_clip_rect(self.clip_of(&el.parent, view, painter.clip_rect()));
                &clipped
            };
            let texture = self.textures.get(&shown.blob).and_then(|t| t.as_ref());
            let skip_text = editing_id.as_deref() == Some(el.id.as_str());
            paint_element(painter, view, &shown, p, skip_text, texture);
            // A formatted note grows while it is written: no frame until then.
            if selected && !(skip_text && el.kind == Kind::Doc) {
                paint_selection(painter, view, &shown, p, caught.is_none() && marked.len() == 1);
            }
        }

        // Show which cell of a grid it would go to.
        let ctrl = ctx.input(|i| i.modifiers.command);
        if let Some((board, cell)) = self.landing().filter(|_| !ctrl) {
            let area = view.rect(board.grid.cell_rect(board.rect(), cell));
            painter.rect(area, 0, p.accent.gamma_multiply(0.12), Stroke::new(2.0, p.accent), StrokeKind::Inside);
        }

        // Show which window or panel a dragged element would land in.
        if let Drag::Move { start, cur, ids, free } = &self.drag {
            if cur != start {
                let first = self.selection.first().and_then(|id| self.find(id));
                if let Some(first) = first.filter(|f| *free || self.find(&f.parent).is_none()) {
                    let mut moved = first.clone();
                    moved.x += cur.x - start.x;
                    moved.y += cur.y - start.y;
                    let target = self.container_at(&moved, ids);
                    if let Some(container) = self.find(&target).filter(|c| c.kind.confines()) {
                        painter.rect_stroke(
                            view.rect(container.rect()).expand(2.0),
                            4,
                            Stroke::new(2.0, p.accent),
                            StrokeKind::Outside,
                        );
                    }
                }
            }
        }

        for draft in drafts {
            let texture = self.textures.get(&draft.blob).and_then(|t| t.as_ref());
            let painter = painter.with_clip_rect(self.clip_of(&draft.parent, view, painter.clip_rect()));
            paint_element(&painter, view, draft, p, false, texture);
        }

        match &self.drag {
            Drag::Draw(trace) if trace.points.len() >= 2 => {
                paint_element(&painter, view, &self.traced(trace), p, false, None);
            }
            Drag::Shape { start, cur } => {
                if let Some(kind) = self.tool.kind() {
                    let ghost = self.ghost(kind, *start, *cur);
                    paint_element(&painter, view, &ghost, p, false, None);
                }
            }
            Drag::Marquee { start, cur } => {
                let r = view.rect(Rect::from_two_pos(*start, *cur));
                painter.rect(
                    r,
                    0,
                    p.accent.gamma_multiply(0.15),
                    Stroke::new(1.0, p.accent),
                    StrokeKind::Inside,
                );
            }
            _ => {}
        }

        for line in &self.guides {
            let line = line.map(|at| view.s(at));
            painter.line_segment(line, Stroke::new(1.0, Color32::from_rgb(0xF2, 0x3D, 0x8C)));
        }

        for cursor in cursors {
            paint_cursor(&painter, view.s(cursor.pos), &cursor.name, cursor.color);
        }
        if show_minimap {
            self.minimap(ui, rect, view, p);
        }
        self.show_said(&ctx, &painter, p);

        // ----------------------------------------------------- text editor
        let mut done = false;
        if let Some(edit) = &mut self.editing {
            match self.elements.iter().find(|e| e.id == edit.id) {
                None => done = true,
                Some(el) => {
                    let r = view.rect(el.rect());
                    let size = (el.font * view.zoom).clamp(4.0, 300.0);
                    let (area, align, color) = match el.kind {
                        Kind::Text => {
                            let min = vec2(60.0, size * 1.3);
                            (Rect::from_min_size(r.min, r.size().max(min)), Align2::LEFT_TOP, adapt(el.stroke, p.dark))
                        }
                        Kind::Doc => (r.shrink(DOC_PAD * view.zoom), Align2::LEFT_TOP, doc_inks(el, p).text),
                        Kind::UiWindow => {
                            let bar = Rect::from_min_size(r.min, vec2(r.width(), 24.0 * view.zoom));
                            (bar.shrink2(vec2(8.0 * view.zoom, 2.0)), Align2::LEFT_TOP, p.title_text)
                        }
                        Kind::UiInput | Kind::UiDropdown => {
                            (r.shrink2(vec2(8.0 * view.zoom, 0.0)), Align2::LEFT_CENTER, p.text)
                        }
                        Kind::UiCheck | Kind::UiRadio | Kind::UiToggle => {
                            let lead = if el.kind == Kind::UiToggle { 36.0 } else { 20.0 };
                            let min = pos2(r.left() + lead * view.zoom, r.top());
                            (Rect::from_min_max(min, r.max), Align2::LEFT_CENTER, p.text)
                        }
                        Kind::UiPanel | Kind::UiTabs => {
                            let min = r.min + vec2(8.0, 4.0) * view.zoom;
                            let size = vec2((r.width() - 16.0 * view.zoom).max(20.0), 18.0 * view.zoom);
                            (Rect::from_min_size(min, size), Align2::LEFT_TOP, p.text)
                        }
                        Kind::UiButton => (r, Align2::CENTER_CENTER, p.text),
                        _ => (r.shrink(4.0), Align2::CENTER_CENTER, adapt(el.stroke, p.dark)),
                    };
                    // Widget labels are drawn at a fixed interface size.
                    let size = if el.kind.as_str().starts_with("ui-") {
                        (13.0 * view.zoom).clamp(4.0, 300.0)
                    } else {
                        size
                    };
                    let id = Id::unique(("flyleaf-text", &edit.id));
                    let styled = el.kind == Kind::Doc && markdown_keys(ui.ctx(), id, &mut edit.buf, &mut edit.held);
                    let editor = TextEdit::multiline(&mut edit.buf)
                        .id(id)
                        .frame(egui::Frame::NONE)
                        .font(page_font(size))
                        .text_color(color)
                        .align(align)
                        .desired_rows(1)
                        .desired_width(area.width());
                    let editor = if el.kind == Kind::Doc {
                        // Tab writes, instead of moving on.
                        let editor = editor.lock_focus(true);
                        let hint = t("# title, **bold**, - list, - [ ] to do");
                        editor.hint_text(RichText::new(hint).font(page_font(size)))
                    } else {
                        editor
                    };
                    let te = ui
                        .scope_builder(UiBuilder::new().max_rect(area), |ui| ui.add(editor))
                        .inner;
                    if edit.focus {
                        te.request_focus();
                        edit.focus = false;
                    } else if te.lost_focus() {
                        done = true;
                    }
                    if te.changed() || styled {
                        book.set_text(page, &edit.id, &edit.buf);
                        book.commit();
                    }
                }
            }
        }
        if done {
            self.finish_editing(ui, book, page);
        }

        resp.hover_pos().map(|s| view.w(s))
    }

    /// Clicking a box in a formatted note ticks it, and clicking a link with
    /// Ctrl held opens it.
    fn press_in_doc(&mut self, painter: &Painter, book: &mut Book, page: &str, id: &str, at: Pos2, view: View) {
        let Some(mut el) = self.find(id).filter(|el| el.kind == Kind::Doc).cloned() else { return };
        let inks = doc_inks(&el, &crate::theme::pal_ctx(painter.ctx()));
        let size = el.font * view.zoom;
        let laid = markdown::lay_out(painter, &el.text, (el.rect().width() - 2.0 * DOC_PAD) * view.zoom, size, &inks);
        let from = view.s(el.rect().min + Vec2::splat(DOC_PAD));
        match laid.spot(view.s(at) - from) {
            Some(markdown::Spot::Task(line)) => {
                el.text = markdown::toggle(&el.text, line);
                book.put_element(page, &el);
                self.commit(book, page);
            }
            Some(markdown::Spot::Link(link)) if painter.ctx().input(|i| i.modifiers.command) => {
                // Somebody else may have written it: only what a browser opens.
                if link.starts_with("https://") || link.starts_with("http://") {
                    painter.ctx().open_url(egui::OpenUrl::new_tab(link));
                }
            }
            _ => {}
        }
    }

    /// The pointer shape that says what a press here would do, or what the
    /// drag in progress is doing.
    fn cursor_icon(
        &self,
        resp: &egui::Response,
        panning: bool,
        hover: Option<Pos2>,
        tol: f32,
    ) -> CursorIcon {
        let corner = |el: &Element, handle: usize| {
            if el.kind.is_linear() {
                CursorIcon::Crosshair
            } else if handle % 2 == 0 {
                CursorIcon::ResizeNwSe
            } else {
                CursorIcon::ResizeNeSw
            }
        };
        if resp.dragged_by(PointerButton::Middle) || (panning && resp.dragged()) {
            return CursorIcon::Grabbing;
        }
        if panning {
            return CursorIcon::Grab;
        }
        match &self.drag {
            Drag::Resize { handle, orig, .. } => return corner(orig, *handle),
            Drag::Move { .. } => return CursorIcon::Move,
            Drag::Marquee { .. } | Drag::Shape { .. } | Drag::Draw(_) => return CursorIcon::Crosshair,
            Drag::Erase { .. } => return CursorIcon::NotAllowed,
            Drag::None | Drag::Paint(_) => {}
        }
        let over = hover.and_then(|at| self.hit_test(at, tol));
        match self.tool {
            Tool::Select => {
                if let (Some(at), [only]) = (hover, self.selection.as_slice()) {
                    if let Some(el) = self.find(only) {
                        let grab = tol * 1.6;
                        if let Some(handle) =
                            handles(el).iter().position(|h| (*h - at).length() <= grab)
                        {
                            return corner(el, handle);
                        }
                    }
                }
                match over {
                    Some(id) if self.selection.contains(&id) => CursorIcon::Move,
                    Some(_) => CursorIcon::PointingHand,
                    None => CursorIcon::Default,
                }
            }
            Tool::Text => CursorIcon::Text,
            // The eraser shows when it is over something it would remove.
            Tool::Eraser if over.is_some() => CursorIcon::NotAllowed,
            Tool::Pan => CursorIcon::Grab,
            _ => CursorIcon::Crosshair,
        }
    }

    fn begin_select_drag(&mut self, start: Pos2, tol: f32, shift: bool) -> Drag {
        if self.selection.len() == 1 {
            if let Some(el) = self.find(&self.selection[0]) {
                let grab = tol * 1.6;
                if let Some(handle) =
                    handles(el).iter().position(|h| (*h - start).length() <= grab)
                {
                    return Drag::Resize { handle, orig: el.clone(), cur: start };
                }
            }
        }
        match self.hit_test(start, tol) {
            Some(id) => {
                if !self.selection.contains(&id) {
                    if shift {
                        self.selection.push(id);
                    } else {
                        self.selection = vec![id];
                    }
                }
                let ids = self.with_contents(&self.selection);
                Drag::Move { start, cur: start, ids, free: false }
            }
            None => Drag::Marquee { start, cur: start },
        }
    }

    /// Whether `at` is inside a plain shape, away from its edge and label.
    fn in_open_middle(&self, ui: &Ui, at: Pos2, tol: f32) -> bool {
        let Some(el) = self.hit_test(at, tol).and_then(|id| self.find(&id).cloned()) else {
            return false;
        };
        let r = el.rect();
        let edge = (tol + 6.0 / self.zoom).min(r.width().min(r.height()) * 0.25);
        let d = at - r.center();
        let half = r.size() / 2.0 - Vec2::splat(edge);
        if half.x <= 0.0 || half.y <= 0.0 {
            return false;
        }
        let inside = match el.kind {
            Kind::Rect => d.x.abs() < half.x && d.y.abs() < half.y,
            Kind::Ellipse => (d.x / half.x).powi(2) + (d.y / half.y).powi(2) < 1.0,
            Kind::Diamond => d.x.abs() / half.x + d.y.abs() / half.y < 1.0,
            _ => return false,
        };
        if !inside || el.text.trim().is_empty() {
            return inside;
        }
        let label = ui.painter().layout(
            el.text.clone(),
            page_font(el.font),
            Color32::WHITE,
            (r.width() - 8.0).max(10.0),
        );
        !Rect::from_center_size(r.center(), label.size()).expand(6.0).contains(at)
    }

    fn start_editing_at(&mut self, at: Pos2, tol: f32) {
        if let Some(id) = self.hit_test(at, tol) {
            if let Some(el) = self.find(&id).cloned() {
                if el.kind.has_text() {
                    self.selection = vec![id];
                    self.editing = Some(Editing { id: el.id, buf: el.text, focus: true, held: Vec::new() });
                }
            }
        }
    }
}

// ----------------------------------------------------------------- painting

fn paint_grid(painter: &Painter, rect: Rect, view: View, p: &Palette) {
    let mut step = 24.0 * view.zoom;
    while step < 12.0 {
        step *= 2.0;
    }
    let stroke = Stroke::new(1.0, p.grid);
    let mut x = rect.left() + (view.origin.x - rect.left()).rem_euclid(step);
    while x < rect.right() {
        painter.vline(x, rect.y_range(), stroke);
        x += step;
    }
    let mut y = rect.top() + (view.origin.y - rect.top()).rem_euclid(step);
    while y < rect.bottom() {
        painter.hline(rect.x_range(), y, stroke);
        y += step;
    }
}

/// Corner radius for a shape: generous, but in proportion on small ones.
pub fn corner(r: Rect) -> f32 {
    (r.width().min(r.height()) * 0.2).min(14.0)
}

/// A convex polygon with its corners rounded off. `radius` is how far along
/// each side the rounding starts.
pub fn rounded_polygon(corners: &[Pos2], radius: f32) -> Vec<Pos2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 7);
    for i in 0..n {
        let (prev, at, next) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let (to_prev, to_next) = (prev - at, next - at);
        let cut = radius.min(to_prev.length() * 0.4).min(to_next.length() * 0.4);
        if cut < 0.5 {
            out.push(at);
            continue;
        }
        let a = at + to_prev.normalized() * cut;
        let b = at + to_next.normalized() * cut;
        for step in 0..=6 {
            let t = step as f32 / 6.0;
            out.push(a.lerp(at, t).lerp(at.lerp(b, t), t));
        }
    }
    out
}

/// Asks for patience. Nothing else can be used until it is gone.
fn show_waiting(ctx: &egui::Context, what: &str) {
    let p = theme::pal_ctx(ctx);
    theme::fixed_dialog(ctx, "waiting", what, 280.0, |ui| {
        ui.horizontal(|ui| {
            let (area, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            let turned = ui.input(|i| i.time) as f32 * std::f32::consts::TAU;
            let ring = |i: u32| area.center() + Vec2::angled(turned + i as f32 * std::f32::consts::TAU / 48.0) * 12.0;
            ui.painter().circle_stroke(area.center(), 12.0, Stroke::new(3.0, p.border_soft));
            ui.painter().add(Shape::line((0..=14).map(ring).collect(), Stroke::new(3.0, p.accent)));
            ui.add_space(6.0);
            ui.label(t("Please wait a moment."));
        });
    });
    ctx.request_repaint();
}

fn paint_label(painter: &Painter, area: Rect, text: &str, size: f32, color: Color32, centered: bool) {
    if text.is_empty() || size < 3.0 {
        return;
    }
    let galley = painter.layout(text.to_owned(), page_font(size), color, area.width().max(10.0));
    let pos = if centered {
        area.center() - galley.size() / 2.0
    } else {
        pos2(area.left(), area.center().y - galley.size().y / 2.0)
    };
    painter.with_clip_rect(area.expand(2.0).intersect(painter.clip_rect())).galley(pos, galley, color);
}

/// The keys for writing in a formatted note: Tab, Enter and Backspace in lists,
/// Ctrl+B and Ctrl+I. Returns whether they changed the text.
fn markdown_keys(ctx: &egui::Context, id: Id, text: &mut String, held: &mut Vec<egui::Event>) -> bool {
    use egui::Event;
    use egui::text::{CCursor, CCursorRange};
    use markdown::Edit;
    let ours = |event: &Event| match event {
        Event::Key { key, pressed: true, modifiers, .. } if !modifiers.alt => {
            match (key, modifiers.command, modifiers.shift) {
                (Key::Tab, false, true) => Some(Edit::Outdent),
                (Key::Tab, false, false) => Some(Edit::Indent),
                (Key::Enter, false, false) => Some(Edit::Enter),
                (Key::Backspace, false, false) => Some(Edit::Back),
                (Key::B, true, false) => Some(Edit::Bold),
                (Key::I, true, false) => Some(Edit::Italic),
                _ => None,
            }
        }
        _ => None,
    };
    let typing = |event: &Event| {
        matches!(event, Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Ime(_))
    };
    if !ctx.memory(|m| m.has_focus(id)) {
        held.clear();
        return false;
    }
    let mut events = ctx.input_mut(|i| std::mem::take(&mut i.events));
    events.splice(0..0, held.drain(..));
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let before = text.clone();
    let mut rest = Vec::new();
    let mut busy = false;
    for event in events {
        // What is typed fast can arrive all at once. Keys that come after
        // something the text field handles wait until it has done so.
        if typing(&event) && (!held.is_empty() || (busy && ours(&event).is_some())) {
            held.push(event);
            continue;
        }
        if let Some(edit) = ours(&event) {
            let end = text.chars().count();
            let picked = state.cursor.char_range().map_or(end..end, |range| {
                let range = range.as_sorted_char_range();
                usize::from(range.start)..usize::from(range.end)
            });
            if let Some(picked) = markdown::edit(text, picked, edit) {
                let range = CCursorRange::two(CCursor::new(picked.start), CCursor::new(picked.end));
                state.cursor.set_char_range(Some(range));
                continue;
            }
        }
        busy |= typing(&event);
        rest.push(event);
    }
    ctx.input_mut(|i| i.events = rest);
    if !held.is_empty() {
        ctx.request_repaint();
    }
    state.store(ctx, id);
    *text != before
}

/// How close, on screen, something has to come to line up with another.
const SNAP: f32 = 6.0;

/// The sides of a rectangle along one axis (0 across, 1 down), and its middle.
fn sides(r: Rect, axis: usize) -> [(f32, bool); 3] {
    [(r.min[axis], false), (r.max[axis], false), (r.center()[axis], true)]
}

/// How far to move so that one of `lines` meets the closest line of `targets`.
/// Sides line up with sides, and middles with middles.
fn snap_by(lines: &[(f32, bool)], targets: &[Rect], axis: usize, reach: f32) -> f32 {
    let mut best: Option<f32> = None;
    for target in targets {
        for (to, to_middle) in sides(*target, axis) {
            for (from, middle) in lines {
                let by = to - from;
                if *middle == to_middle && by.abs() <= reach && best.is_none_or(|best| by.abs() < best.abs()) {
                    best = Some(by);
                }
            }
        }
    }
    best.unwrap_or(0.0)
}

/// The guides for the `lines` of `moving` that meet a line of `targets`.
fn guides_for(moving: Rect, lines: &[(f32, bool)], targets: &[Rect], axis: usize) -> Vec<[Pos2; 2]> {
    let mut guides: Vec<([Pos2; 2], bool)> = Vec::new();
    for (at, middle) in lines {
        let meets = |target: &&Rect| {
            sides(**target, axis).iter().any(|(to, to_middle)| to_middle == middle && (to - at).abs() < 0.05)
        };
        let mut span: Option<Rect> = None;
        for target in targets.iter().filter(meets) {
            span = Some(span.unwrap_or(moving).union(*target));
        }
        if let Some(span) = span {
            let line = if axis == 0 {
                [pos2(*at, span.top()), pos2(*at, span.bottom())]
            } else {
                [pos2(span.left(), *at), pos2(span.right(), *at)]
            };
            guides.push((line, *middle));
        }
    }
    // The middle says nothing new when the sides line up already.
    let by_side = guides.iter().any(|(_, middle)| !middle);
    guides.retain(|(_, middle)| !(by_side && *middle));
    guides.into_iter().map(|(line, _)| line).collect()
}

/// Whether these belong together: a single thing, or a drawing of several.
fn one_piece(els: &[&Element]) -> bool {
    els.len() == 1 || els.iter().any(|el| el.kind == Kind::Stroke || el.kind.is_linear())
}

/// Whether a thing can be made smaller to fit in a cell, and looks the same.
fn scales(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Stroke | Kind::Rect | Kind::Ellipse | Kind::Diamond | Kind::Line | Kind::Arrow | Kind::Image
    )
}

/// Text or a note with the size it needs in a cell. `None` for other things.
fn fit_text(ctx: &egui::Context, el: &Element, inner: Rect, entering: bool) -> Option<Element> {
    let painter = ctx.layer_painter(egui::LayerId::background());
    let mut el = el.clone();
    match el.kind {
        Kind::Text => {
            let size = painter.layout(el.text.clone(), page_font(el.font), Color32::WHITE, inner.width().max(10.0)).size();
            if el.text.is_empty() {
                return None;
            }
            el.w = size.x.ceil() + 1.0;
            el.h = size.y.max(el.font * 1.3);
        }
        Kind::Doc if entering || el.rect().width() <= inner.width() * 1.2 => {
            el.w = el.w.min(inner.width()).max(40.0);
            el.h = doc_height(&painter, &el).max(el.h.min(inner.height()));
        }
        _ => return None,
    }
    Some(el)
}

/// Room between the edge of a formatted note and its text.
pub const DOC_PAD: f32 = 12.0;

/// A formatted note is only a shade away from the page, unless it was filled.
fn doc_paper(el: &Element, p: &Palette) -> Color32 {
    // Like every other fill, it follows the theme.
    el.fill.map(|c| adapt(c, p.dark)).unwrap_or_else(|| p.canvas.lerp_to_gamma(p.text, if p.dark { 0.06 } else { 0.04 }))
}

fn doc_inks(el: &Element, p: &Palette) -> markdown::Inks {
    let paper = doc_paper(el, p);
    let text = doc_ink(adapt(el.stroke, p.dark), paper);
    markdown::Inks {
        text,
        weak: paper.lerp_to_gamma(text, 0.6),
        accent: p.accent,
        code: paper.lerp_to_gamma(text, 0.09),
    }
}

/// How high a formatted note has to be to show all of its text.
fn doc_height(painter: &Painter, el: &Element) -> f32 {
    let none = Color32::WHITE;
    let inks = markdown::Inks { text: none, weak: none, accent: none, code: none };
    markdown::lay_out(painter, &el.text, el.rect().width() - 2.0 * DOC_PAD, el.font, &inks).height + 2.0 * DOC_PAD
}

fn paint_element(
    painter: &Painter,
    view: View,
    el: &Element,
    p: &Palette,
    skip_text: bool,
    texture: Option<&TextureHandle>,
) {
    let r = view.rect(el.rect());
    if !painter.clip_rect().intersects(r.expand(el.width * view.zoom + 12.0)) {
        return;
    }
    let zoom = view.zoom;
    let ink = adapt(el.stroke, p.dark);
    let fill = shown_fill(el).map(|c| adapt(c, p.dark));
    let line = Stroke::new((el.width * zoom).max(0.5), ink);
    let size = (el.font * zoom).clamp(1.0, 300.0);
    let text = if skip_text { "" } else { el.text.as_str() };

    match el.kind {
        Kind::Rect => {
            let round = corner(el.rect()) * zoom;
            painter.rect(r, round, fill.unwrap_or(Color32::TRANSPARENT), line, StrokeKind::Middle);
            paint_label(painter, r.shrink(4.0), text, size, ink, true);
        }
        Kind::Ellipse => {
            if let Some(fill) = fill {
                painter.add(Shape::ellipse_filled(r.center(), r.size() / 2.0, fill));
            }
            painter.add(Shape::ellipse_stroke(r.center(), r.size() / 2.0, line));
            paint_label(painter, r.shrink(4.0), text, size, ink, true);
        }
        Kind::Diamond => {
            let pts = rounded_polygon(
                &[r.center_top(), r.right_center(), r.center_bottom(), r.left_center()],
                corner(el.rect()) * zoom,
            );
            painter.add(Shape::convex_polygon(pts, fill.unwrap_or(Color32::TRANSPARENT), line));
            paint_label(painter, r.shrink(4.0), text, size, ink, true);
        }
        Kind::Line | Kind::Arrow => {
            let a = view.s(pos2(el.x, el.y));
            let b = view.s(pos2(el.x + el.w, el.y + el.h));
            painter.line_segment([a, b], line);
            if el.kind == Kind::Arrow && (b - a).length() > 1.0 {
                let dir = (b - a).normalized();
                let len = (9.0 + el.width * 2.5) * zoom;
                let (sin, cos) = 0.45_f32.sin_cos();
                for s in [sin, -sin] {
                    let wing = vec2(dir.x * cos - dir.y * s, dir.x * s + dir.y * cos);
                    painter.line_segment([b, b - wing * len], line);
                }
            }
        }
        Kind::Stroke => {
            let pts: Vec<Pos2> = stroke_points(el).into_iter().map(|w| view.s(w)).collect();
            if let Some(fill) = fill {
                if el.width == 0.0 {
                    paint_inside(painter, &pts, fill);
                } else {
                    paint_inside(painter, &smooth(&pts), fill);
                }
            }
            if el.width > 0.0 {
                match stroke_widths(el, &pts) {
                    Some(widths) => {
                        let widths: Vec<f32> = widths.iter().map(|w| w * line.width).collect();
                        paint_ribbon(painter, &smooth(&pts), &widths, line.color);
                    }
                    None => paint_pencil(painter, &pts, line.width, line.color),
                }
            }
        }
        Kind::Text => {
            if !text.is_empty() && size >= 3.0 {
                let galley = painter.layout(text.to_owned(), page_font(size), ink, r.width().max(10.0));
                painter.galley(r.min, galley, ink);
            }
        }
        Kind::Doc => {
            let inks = doc_inks(el, p);
            let pad = DOC_PAD * zoom;
            let width = r.width() - 2.0 * pad;
            // With its signs while it is being written, and formatted after.
            let raw = skip_text.then(|| painter.layout(el.text.clone(), page_font(size), inks.text, width.max(10.0)));
            let laid = (!skip_text && size >= 3.0).then(|| markdown::lay_out(painter, text, width, size, &inks));
            let inner = raw.map_or(0.0, |raw| raw.size().y).max(laid.as_ref().map_or(0.0, |laid| laid.height));
            // It grows with what is written, also before that is stored.
            let paper = r.with_max_y(r.bottom().max(r.top() + inner + 2.0 * pad));
            painter.rect_filled(paper, 8.0 * zoom, doc_paper(el, p));
            if let Some(laid) = laid {
                let painter = painter.with_clip_rect(paper.intersect(painter.clip_rect()));
                laid.paint(&painter, r.min + Vec2::splat(pad), &inks);
            }
        }
        Kind::Grid => {
            if let Some(fill) = fill {
                painter.rect_filled(r, 0, fill);
            }
            for (cell, color) in el.grid.colors() {
                painter.rect_filled(el.grid.cell_rect(r, cell), 0, adapt(color, p.dark));
            }
            let thin = Stroke::new((el.width * zoom * 0.5).max(0.5), ink.gamma_multiply(0.7));
            for line in grid::dividers(&el.grid, r) {
                painter.line_segment(line, thin);
            }
            painter.rect_stroke(r, 0, Stroke::new((el.width * zoom).max(0.8), ink), StrokeKind::Middle);
            let size = el.grid.cell_size(r);
            let letter = (size.x.min(size.y) * 0.2).min(12.0 * zoom);
            if el.grid.names && letter >= 5.0 {
                for col in 0..el.grid.cols {
                    for row in 0..el.grid.rows {
                        let at = el.grid.cell_rect(r, (col, row)).min + Vec2::splat(letter * 0.3);
                        if painter.clip_rect().expand(20.0).contains(at) {
                            let paper = el.grid.cells.get(&(col, row)).map(|c| adapt(*c, p.dark)).unwrap_or(fill.unwrap_or(p.canvas));
                            let color = doc_ink(ink, paper).gamma_multiply(0.6);
                            painter.text(at, Align2::LEFT_TOP, grid::cell_name((col, row)), font(letter), color);
                        }
                    }
                }
            }
        }
        Kind::Image => match texture {
            Some(texture) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(texture.id(), r, uv, Color32::WHITE);
            }
            None => {
                painter.rect(r, 0, p.panel, Stroke::new(1.0, p.border_soft), StrokeKind::Inside);
                painter.text(r.center(), Align2::CENTER_CENTER, "image", font(12.0), p.text_weak);
            }
        },
        Kind::UiWindow => {
            let bar_h = (24.0 * zoom).min(r.height());
            let (bar, _) = r.split_top_bottom_at_y(r.top() + bar_h);
            let round = (10.0 * zoom).min(bar_h * 0.5);
            painter.rect_filled(r, round, fill.unwrap_or(p.window));
            let top = CornerRadius { nw: round as u8, ne: round as u8, sw: 0, se: 0 };
            painter.rect_filled(bar, top, p.title_top);
            // The gradient starts below the rounded corners, which it cannot follow.
            let straight = Rect::from_min_max(pos2(bar.left(), bar.top() + round), bar.max);
            theme::paint_band(painter, straight, p.title_top, p.title_bot, p.border);
            painter.rect_stroke(r, round, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let x = Rect::from_center_size(
                pos2(bar.right() - 14.0 * zoom, bar.center().y),
                Vec2::splat(10.0 * zoom),
            );
            painter.rect_filled(x, 4.0 * zoom, Color32::from_rgb(0xD8, 0x4A, 0x38));
            let title = bar.shrink2(vec2(8.0 * zoom, 0.0));
            paint_label(painter, title, text, 13.0 * zoom, p.title_text, false);
        }
        Kind::UiButton => {
            theme::paint_soft_glass(painter, r, 8.0 * zoom, &p.btn);
            paint_label(painter, r, text, 13.0 * zoom, p.text, true);
        }
        Kind::UiInput => {
            painter.rect(r, 7.0 * zoom, p.input_bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
            paint_label(painter, r.shrink2(vec2(6.0 * zoom, 0.0)), text, 13.0 * zoom, p.text, false);
        }
        Kind::UiCheck => {
            let side = (14.0 * zoom).min(r.height());
            let boxr = Rect::from_min_size(pos2(r.left(), r.center().y - side / 2.0), Vec2::splat(side));
            painter.rect(boxr, 4.0 * zoom, p.input_bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let tick = Stroke::new(1.6 * zoom, p.accent);
            let at = |x: f32, y: f32| pos2(boxr.left() + x * side, boxr.top() + y * side);
            if el.value >= 0.5 {
                painter.line_segment([at(0.22, 0.52), at(0.42, 0.74)], tick);
                painter.line_segment([at(0.42, 0.74), at(0.8, 0.26)], tick);
            }
            let label = Rect::from_min_max(pos2(boxr.right() + 6.0 * zoom, r.top()), r.max);
            paint_label(painter, label, text, 13.0 * zoom, p.text, false);
        }
        Kind::UiRadio => {
            let side = (14.0 * zoom).min(r.height());
            let c = pos2(r.left() + side / 2.0, r.center().y);
            painter.circle(c, side / 2.0, p.input_bg, Stroke::new(1.0, p.border));
            if el.value >= 0.5 {
                painter.circle_filled(c, side * 0.25, p.accent);
            }
            let label = Rect::from_min_max(pos2(r.left() + side + 6.0 * zoom, r.top()), r.max);
            paint_label(painter, label, text, 13.0 * zoom, p.text, false);
        }
        Kind::UiToggle => {
            let h = (16.0 * zoom).min(r.height());
            let pill = Rect::from_min_size(pos2(r.left(), r.center().y - h / 2.0), vec2(h * 1.9, h));
            let on = el.value >= 0.5;
            painter.rect_filled(pill, h / 2.0, if on { p.accent } else { p.border });
            let x = if on { pill.right() - h / 2.0 } else { pill.left() + h / 2.0 };
            let knob = pos2(x, pill.center().y);
            painter.circle_filled(knob, h * 0.36, Color32::WHITE);
            let label = Rect::from_min_max(pos2(pill.right() + 6.0 * zoom, r.top()), r.max);
            paint_label(painter, label, text, 13.0 * zoom, p.text, false);
        }
        Kind::UiDropdown => {
            theme::paint_soft_glass(painter, r, 8.0 * zoom, &p.btn);
            let arrow_w = (22.0 * zoom).min(r.width());
            let label = Rect::from_min_max(r.min + vec2(8.0 * zoom, 0.0), r.max - vec2(arrow_w, 0.0));
            paint_label(painter, label, text, 13.0 * zoom, p.text, false);
            let c = pos2(r.right() - arrow_w / 2.0, r.center().y);
            let d = 3.5 * zoom;
            let tri = vec![c + vec2(-d, -d * 0.5), c + vec2(d, -d * 0.5), c + vec2(0.0, d * 0.7)];
            painter.add(Shape::convex_polygon(tri, p.text, Stroke::NONE));
        }
        Kind::UiSlider => {
            let y = r.center().y;
            let knob = pos2(r.left() + r.width() * el.value.clamp(0.0, 1.0), y);
            let track = Stroke::new(3.0 * zoom, p.border_soft);
            painter.line_segment([pos2(r.left(), y), pos2(r.right(), y)], track);
            painter.line_segment([pos2(r.left(), y), knob], Stroke::new(3.0 * zoom, p.accent));
            let radius = (7.0 * zoom).min(r.height() / 2.0);
            painter.circle(knob, radius, p.btn.top0, Stroke::new(1.0, p.btn.border));
        }
        Kind::UiProgress => {
            let round = (8.0 * zoom).min(r.height() / 2.0);
            painter.rect(r, round, p.input_bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let mut done = r.shrink(1.5);
            done.max.x = done.min.x + done.width() * el.value.clamp(0.0, 1.0);
            painter.rect_filled(done, (round - 1.5).max(0.0), p.accent);
        }
        Kind::UiPanel => {
            let body = fill.unwrap_or(p.panel);
            painter.rect(r, 10.0 * zoom, body, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let title = Rect::from_min_size(
                r.min + vec2(8.0, 4.0) * zoom,
                vec2((r.width() - 16.0 * zoom).max(1.0), 16.0 * zoom),
            );
            paint_label(painter, title, text, 12.0 * zoom, p.text_weak, false);
        }
        Kind::UiTabs => {
            let bar_h = (26.0 * zoom).min(r.height());
            let page = fill.unwrap_or(p.window);
            let body = Rect::from_min_max(pos2(r.left(), r.top() + bar_h), r.max);
            let round = (8.0 * zoom) as u8;
            let below = CornerRadius { nw: 0, ne: round, sw: round, se: round };
            painter.rect(body, below, page, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let mut x = r.left();
            let size = 13.0 * zoom;
            let tabs = text.split(',').map(str::trim).filter(|t| !t.is_empty());
            let chosen = el.value.round().max(0.0) as usize;
            for (i, tab) in tabs.enumerate() {
                if size < 3.0 {
                    break;
                }
                let galley = painter.layout_no_wrap(tab.to_owned(), page_font(size), p.text);
                let w = galley.size().x + 20.0 * zoom;
                if x + w > r.right() {
                    break;
                }
                // The selected tab is taller and page-coloured.
                let drop = if i == chosen { 0.0 } else { 3.0 * zoom };
                let tab_rect = Rect::from_min_max(pos2(x, r.top() + drop), pos2(x + w, r.top() + bar_h + 1.0));
                let color = if i == chosen { page } else { p.band_bot };
                let above = CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
                painter.rect(tab_rect, above, color, Stroke::new(1.0, p.border), StrokeKind::Inside);
                painter.galley(tab_rect.center() - galley.size() / 2.0, galley, p.text);
                x += w - 1.0;
            }
        }
    }
    if el.disabled && el.kind.is_widget() {
        // Greyed out: wash the widget towards the paper colour.
        painter.rect_filled(r, 8.0 * zoom, p.canvas.gamma_multiply(0.6));
    }
}

/// Paint a small sample of a widget, for the palette.
pub fn widget_preview(painter: &Painter, area: Rect, tool: Tool, p: &Palette) {
    let Some(kind) = tool.kind() else { return };
    let mut el = Element::new(kind);
    el.text = default_text(kind).to_owned();
    let size = default_size(kind);
    let zoom = (area.width() / size.x).min(area.height() / size.y).min(1.0);
    el.w = size.x;
    el.h = size.y;
    let shown = size * zoom;
    let view = View { origin: (area.center() - shown / 2.0).to_vec2(), zoom };
    paint_element(&painter.with_clip_rect(area.intersect(painter.clip_rect())), view, &el, p, false, None);
}

fn default_text(kind: Kind) -> &'static str {
    match kind {
        Kind::UiWindow => t("Window"),
        Kind::UiButton => t("Button"),
        Kind::UiCheck => t("Checkbox"),
        Kind::UiRadio => t("Option"),
        Kind::UiToggle => t("Setting"),
        Kind::UiDropdown => t("Choose…"),
        Kind::UiTabs => t("Tab 1, Tab 2, Tab 3"),
        _ => "",
    }
}

fn paint_selection(painter: &Painter, view: View, el: &Element, p: &Palette, with_handles: bool) {
    let stroke = Stroke::new(1.0, p.accent);
    if !el.kind.is_linear() {
        painter.rect_stroke(view.rect(el.rect()).expand(3.0), 0, stroke, StrokeKind::Outside);
    }
    if with_handles || el.kind.is_linear() {
        for h in handles(el) {
            let r = Rect::from_center_size(view.s(h), Vec2::splat(8.0));
            painter.rect(r, 1, Color32::WHITE, stroke, StrokeKind::Inside);
        }
    }
}

fn paint_cursor(painter: &Painter, at: Pos2, name: &str, color: Color32) {
    let pts = vec![at, at + vec2(0.0, 16.0), at + vec2(4.5, 12.0), at + vec2(11.5, 12.0)];
    painter.add(Shape::convex_polygon(pts, color, Stroke::new(1.0, Color32::WHITE)));
    let galley = painter.layout_no_wrap(name.to_owned(), font(11.0), Color32::WHITE);
    let tag = Rect::from_min_size(at + vec2(12.0, 14.0), galley.size() + vec2(8.0, 4.0));
    painter.rect_filled(tag, 3, color);
    painter.galley(tag.min + vec2(4.0, 2.0), galley, Color32::WHITE);
}

/// Into how many pieces `smooth` cuts the way between two points.
fn smooth_steps(a: Pos2, b: Pos2) -> usize {
    ((a.distance(b) / 4.0) as usize).clamp(1, 8)
}

/// Round off a polyline (in screen space) with a Catmull-Rom spline. Only
/// segments long enough to look angular get extra points, so this costs
/// nothing in storage and little at paint time.
pub fn smooth(pts: &[Pos2]) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * 2);
    out.push(pts[0]);
    let last = pts.len() - 1;
    for i in 0..last {
        let p0 = pts[i.saturating_sub(1)].to_vec2();
        let p1 = pts[i].to_vec2();
        let p2 = pts[i + 1].to_vec2();
        let p3 = pts[(i + 2).min(last)].to_vec2();
        let steps = smooth_steps(pts[i], pts[i + 1]);
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let v = (p1 * 2.0
                + (p2 - p0) * t
                + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
                * 0.5;
            out.push(v.to_pos2());
        }
    }
    out
}

/// Paint a line that is not equally wide all along, with soft edges and round
/// ends and corners.
fn paint_ribbon(painter: &Painter, pts: &[Pos2], widths: &[f32], color: Color32) {
    let feather = 1.0 / painter.ctx().pixels_per_point();
    // Points on top of each other have no direction.
    let mut line: Vec<(Pos2, f32)> = Vec::with_capacity(pts.len());
    for (at, width) in pts.iter().zip(widths) {
        match line.last_mut() {
            Some(last) if last.0.distance(*at) < 0.05 => last.1 = last.1.max(*width),
            _ => line.push((*at, *width)),
        }
    }
    let mut mesh = egui::Mesh::default();
    // Lines thinner than a pixel are paler instead.
    let ink = |width: f32| color.gamma_multiply((width / feather).min(1.0));
    let disc = |mesh: &mut egui::Mesh, at: Pos2, width: f32| {
        let radius = width / 2.0;
        if width <= feather {
            return;
        }
        let sides = (radius * 2.0).clamp(10.0, 48.0) as u32;
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(at, color);
        for side in 0..sides {
            let (sin, cos) = (side as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
            mesh.colored_vertex(at + vec2(cos, sin) * (radius - feather / 2.0), color);
            mesh.colored_vertex(at + vec2(cos, sin) * (radius + feather / 2.0), Color32::TRANSPARENT);
        }
        for side in 0..sides {
            let (a, b) = (first + 1 + side * 2, first + 1 + (side + 1) % sides * 2);
            mesh.add_triangle(first, a, b);
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
        }
    };
    let across = |mesh: &mut egui::Mesh, at: Pos2, width: f32, side: Vec2| {
        let inner = ((width - feather) / 2.0).max(0.0);
        let outer = inner + feather;
        mesh.colored_vertex(at - side * outer, Color32::TRANSPARENT);
        mesh.colored_vertex(at - side * inner, ink(width));
        mesh.colored_vertex(at + side * inner, ink(width));
        mesh.colored_vertex(at + side * outer, Color32::TRANSPARENT);
    };
    let join = |mesh: &mut egui::Mesh| {
        let b = mesh.vertices.len() as u32 - 4;
        let a = b - 4;
        for i in 0..3 {
            mesh.add_triangle(a + i, a + i + 1, b + i);
            mesh.add_triangle(b + i, a + i + 1, b + i + 1);
        }
    };
    let (Some(first), Some(last)) = (line.first().copied(), line.last().copied()) else { return };
    disc(&mut mesh, first.0, first.1);
    if line.len() >= 2 {
        let side = |i: usize| (line[i + 1].0 - line[i].0).normalized().rot90();
        across(&mut mesh, first.0, first.1, side(0));
        for i in 1..line.len() {
            let (at, width) = line[i];
            let before = side(i - 1);
            if i + 1 == line.len() {
                across(&mut mesh, at, width, before);
                join(&mut mesh);
            } else if before.dot(side(i)) > 0.5 {
                across(&mut mesh, at, width, (before + side(i)).normalized());
                join(&mut mesh);
            } else {
                across(&mut mesh, at, width, before);
                join(&mut mesh);
                disc(&mut mesh, at, width);
                across(&mut mesh, at, width, side(i));
            }
        }
        disc(&mut mesh, last.0, last.1);
    }
    painter.add(Shape::mesh(mesh));
}

/// Paint a freehand line.
fn paint_pencil(painter: &Painter, pts: &[Pos2], width: f32, color: Color32) {
    if pts.len() >= 2 {
        painter.add(Shape::line(smooth(pts), Stroke::new(width, color)));
    }
}

impl Canvas {
    /// Overview of the whole page in the corner. Click or drag in it to move
    /// the view.
    fn minimap(&mut self, ui: &mut Ui, canvas: Rect, view: View, p: &Palette) {
        let width = (canvas.width() * 0.24).clamp(110.0, 180.0);
        let size = vec2(width, width / 1.5);
        if canvas.width() < 360.0 || canvas.height() < size.y * 2.0 {
            return;
        }
        let frame = Rect::from_min_size(canvas.right_bottom() - size - vec2(12.0, 12.0), size);
        let response = ui.interact(frame, ui.scope_id().with("minimap"), Sense::click_and_drag());

        let visible = Rect::from_min_max(view.w(canvas.min), view.w(canvas.max));
        let mut bounds = visible;
        for el in &self.elements {
            bounds = bounds.union(el.rect());
        }
        let bounds = bounds.expand(24.0);
        let inner = frame.shrink(4.0);
        let scale = (inner.width() / bounds.width()).min(inner.height() / bounds.height());
        let map = View {
            origin: inner.center().to_vec2() - bounds.center().to_vec2() * scale,
            zoom: scale,
        };

        let painter = ui.painter().with_clip_rect(frame);
        painter.rect(frame, 3, p.window, Stroke::new(1.0, p.border), StrokeKind::Inside);
        for el in &self.elements {
            let ink = adapt(el.stroke, p.dark);
            match el.kind {
                Kind::Line | Kind::Arrow => {
                    let a = map.s(pos2(el.x, el.y));
                    let b = map.s(pos2(el.x + el.w, el.y + el.h));
                    painter.line_segment([a, b], Stroke::new(1.0, ink));
                }
                Kind::Stroke => {
                    let every = (el.points.len() / 24).max(1);
                    let pts: Vec<Pos2> =
                        stroke_points(el).into_iter().step_by(every).map(|w| map.s(w)).collect();
                    painter.add(Shape::line(pts, Stroke::new(1.0, ink)));
                }
                _ => {
                    let r = map.rect(el.rect());
                    let fill = el.fill.map(|c| adapt(c, p.dark)).unwrap_or(p.border_soft);
                    painter.rect_filled(r, 0, fill);
                }
            }
        }
        let window = map.rect(visible);
        painter.rect(
            window,
            1,
            p.accent.gamma_multiply(0.12),
            Stroke::new(1.5, p.accent),
            StrokeKind::Inside,
        );

        if response.hovered() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::PointingHand
            });
        }
        if response.clicked() || response.dragged() {
            if let Some(at) = response.interact_pointer_pos() {
                let target = map.w(at);
                self.pan = canvas.size() / 2.0 - target.to_vec2() * self.zoom;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressing_harder_draws_wider() {
        // A mouse is not felt, so its lines stay even.
        let mut mouse = Trace::default();
        mouse.add(pos2(0.0, 0.0), None, 1.0);
        mouse.add(pos2(9.0, 0.0), None, 1.0);
        assert!(mouse.pressure().is_empty());

        // Felt only after it came down.
        let mut late = Trace::default();
        for (x, force) in [(0.0, None), (9.0, Some(20)), (18.0, None)] {
            late.add(pos2(x, 0.0), force, 1.0);
        }
        assert_eq!(late.pressure(), [20, 20, 20]);

        let mut pen = Trace::default();
        pen.add(pos2(0.0, 0.0), Some(0), 1.0);
        pen.add(pos2(0.1, 0.0), Some(10), 1.0);
        pen.add(pos2(40.0, 0.0), Some(128), 1.0);
        pen.add(pos2(80.0, 5.0), Some(255), 1.0);
        assert_eq!(pen.pressure(), [10, 128, 255]);

        let mut el = Element::new(Kind::Stroke);
        el.pressure = pen.pressure();
        let widths = stroke_widths(&el, &pen.points).unwrap();
        assert_eq!(widths.len(), smooth(&pen.points).len());
        assert!(widths.is_sorted());
        assert!((swell(128) - 1.0).abs() < 0.01);
        el.pressure.pop();
        assert!(stroke_widths(&el, &pen.points).is_none());
    }

    #[test]
    fn shift_makes_perfect_shapes() {
        let start = pos2(100.0, 100.0);
        assert_eq!(perfect_end(Kind::Rect, start, pos2(160.0, 130.0)), pos2(160.0, 160.0));
        assert_eq!(perfect_end(Kind::Ellipse, start, pos2(90.0, 60.0)), pos2(60.0, 60.0));
        let flat = perfect_end(Kind::Line, start, pos2(200.0, 104.0));
        assert!((flat - pos2(200.0, 100.0)).length() < 0.01, "{flat}");
        let mut el = Element::new(Kind::Rect);
        (el.x, el.y, el.w, el.h) = (100.0, 100.0, 40.0, 20.0);
        // The bottom right corner, and the top left one.
        assert_eq!(perfect_corner(&el, 2, pos2(180.0, 121.0)), pos2(180.0, 140.0));
        assert_eq!(perfect_corner(&el, 0, pos2(120.0, 80.0)), pos2(60.0, 80.0));
    }
}
