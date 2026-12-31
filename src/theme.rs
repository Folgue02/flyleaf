//! Look and feel: the app's own Windows 7 flavoured skin (glass gradients, thin
//! dark borders, soft blue hover glow) and three modelled on Windows 11, GTK
//! and macOS, each in a light and a dark variant, plus the
//! handful of custom-painted widgets the rest of the app is built from.

use egui::{
    Align2, Color32, Context, CornerRadius, Direction, FontFamily, FontId, Frame, Id, Margin,
    Painter, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, StrokeKind, TextureHandle, Theme, Ui,
    Vec2, vec2,
};

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::i18n::t;
use crate::settings::{Look, ThemeChoice};

/// A two-band "glass" gradient with an outer border and an inner highlight.
#[derive(Clone, Copy)]
pub struct Glass {
    pub top0: Color32,
    pub top1: Color32,
    pub bot0: Color32,
    pub bot1: Color32,
    pub border: Color32,
    /// The highlight inside the border; on a flat button, its lower edge.
    pub inner: Color32,
    /// One plain colour instead of gradients.
    pub flat: bool,
    pub round: u8,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn glass(top0: u32, top1: u32, bot0: u32, bot1: u32, border: u32, inner: u32) -> Glass {
    Glass {
        top0: rgb(top0),
        top1: rgb(top1),
        bot0: rgb(bot0),
        bot1: rgb(bot1),
        border: rgb(border),
        inner: rgb(inner),
        flat: false,
        round: 3,
    }
}

/// A plain button face: fill, border and the colour of the lower edge.
const fn flat(fill: u32, border: u32, edge: u32, round: u8) -> Glass {
    Glass { flat: true, round, ..glass(fill, fill, fill, fill, border, edge) }
}

pub struct Palette {
    pub dark: bool,
    pub look: Look,
    /// Dialog and general chrome background.
    pub window: Color32,
    /// Side panels and lists.
    pub panel: Color32,
    /// The drawing surface.
    pub canvas: Color32,
    pub grid: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    /// Command bar gradient.
    pub band_top: Color32,
    pub band_bot: Color32,
    /// Title / header gradient.
    pub title_top: Color32,
    pub title_bot: Color32,
    pub title_text: Color32,
    pub accent: Color32,
    pub sel_bg: Color32,
    pub sel_border: Color32,
    pub hover_bg: Color32,
    pub input_bg: Color32,
    pub btn: Glass,
    pub btn_hot: Glass,
    pub btn_down: Glass,
    pub btn_off: Glass,
    /// Fill and text of the main button of a dialog, and of checked boxes.
    /// The classic look has neither.
    pub primary: (Color32, Color32),
    /// Fill of a main button that deletes or ends something.
    pub danger: Color32,
    /// Corners of dialogs.
    pub window_round: u8,
    /// Height of a dialog's title bar.
    pub bar_height: f32,
    /// Height of the buttons at the bottom of a dialog.
    pub row_height: f32,
}

static LIGHT: Palette = Palette {
    dark: false,
    look: Look::Classic,
    window: rgb(0xF0F0F0),
    panel: rgb(0xF7F9FC),
    canvas: rgb(0xFFFFFF),
    grid: rgb(0xE6EAF0),
    text: rgb(0x1E1E1E),
    text_weak: rgb(0x6D6D6D),
    border: rgb(0x9AA3AE),
    border_soft: rgb(0xD3DAE3),
    band_top: rgb(0xFAFCFE),
    band_bot: rgb(0xDCE6F4),
    title_top: rgb(0xCBDDF3),
    title_bot: rgb(0xA6C2E4),
    title_text: rgb(0x16263C),
    accent: rgb(0x3399FF),
    sel_bg: rgb(0xCDE6FF),
    sel_border: rgb(0x7DA2CE),
    hover_bg: rgb(0xE5F1FB),
    input_bg: rgb(0xFFFFFF),
    btn: glass(0xF2F2F2, 0xEBEBEB, 0xDDDDDD, 0xCFCFCF, 0x707070, 0xFCFCFC),
    btn_hot: glass(0xEAF6FD, 0xD9F0FC, 0xBEE6FD, 0xA7D9F5, 0x3C7FB1, 0xFAFDFE),
    btn_down: glass(0xE5F4FC, 0xC4E5F6, 0x98D1EF, 0x68B3DB, 0x2C628B, 0xB9DCEE),
    btn_off: glass(0xF4F4F4, 0xF4F4F4, 0xF4F4F4, 0xF4F4F4, 0xADB2B5, 0xFCFCFC),
    primary: (rgb(0), rgb(0)),
    danger: rgb(0xD8_4A_38),
    window_round: 6,
    bar_height: 28.0,
    row_height: 24.0,
};

static DARK: Palette = Palette {
    dark: true,
    look: Look::Classic,
    window: rgb(0x2D2F33),
    panel: rgb(0x26282C),
    canvas: rgb(0x1B1C1F),
    grid: rgb(0x2A2C31),
    text: rgb(0xE6E6E6),
    text_weak: rgb(0x9A9DA3),
    border: rgb(0x121316),
    border_soft: rgb(0x3C3F45),
    band_top: rgb(0x40444B),
    band_bot: rgb(0x2F3237),
    title_top: rgb(0x3B4A5E),
    title_bot: rgb(0x2A3545),
    title_text: rgb(0xE8EEF6),
    accent: rgb(0x4AA3F0),
    sel_bg: rgb(0x2F4F6F),
    sel_border: rgb(0x5C94C8),
    hover_bg: rgb(0x33404D),
    input_bg: rgb(0x1E1F22),
    btn: glass(0x565B63, 0x4C5058, 0x41454C, 0x3A3D43, 0x17181B, 0x6A6F78),
    btn_hot: glass(0x5B7389, 0x4F6880, 0x3F6183, 0x36577A, 0x6DB3EC, 0x7F9BB4),
    btn_down: glass(0x3A5670, 0x33506B, 0x274868, 0x1F3E5C, 0x8CC7F5, 0x2B4057),
    btn_off: glass(0x3A3C41, 0x3A3C41, 0x3A3C41, 0x3A3C41, 0x2A2B2F, 0x44474D),
    primary: (rgb(0), rgb(0)),
    danger: rgb(0xD8_4A_38),
    window_round: 6,
    bar_height: 28.0,
    row_height: 24.0,
};

static WINDOWS_LIGHT: Palette = Palette {
    dark: false,
    look: Look::Windows,
    window: rgb(0xF3F3F3),
    panel: rgb(0xF9F9F9),
    canvas: rgb(0xFFFFFF),
    grid: rgb(0xE9E9E9),
    text: rgb(0x1B1B1B),
    text_weak: rgb(0x5F5F5F),
    border: rgb(0xC4C4C4),
    border_soft: rgb(0xE0E0E0),
    band_top: rgb(0xF9F9F9),
    band_bot: rgb(0xF9F9F9),
    title_top: rgb(0xF3F3F3),
    title_bot: rgb(0xF3F3F3),
    title_text: rgb(0x1B1B1B),
    accent: rgb(0x005FB8),
    sel_bg: rgb(0xD6E6F5),
    sel_border: rgb(0xA9CBE9),
    hover_bg: rgb(0xEAEAEA),
    input_bg: rgb(0xFFFFFF),
    btn: flat(0xFDFDFD, 0xD0D0D0, 0xB4B4B4, 4),
    btn_hot: flat(0xF4F4F4, 0xD0D0D0, 0xB4B4B4, 4),
    btn_down: flat(0xD6E6F5, 0x7FB0DC, 0x7FB0DC, 4),
    btn_off: flat(0xF5F5F5, 0xE0E0E0, 0xE0E0E0, 4),
    primary: (rgb(0x005FB8), rgb(0xFFFFFF)),
    danger: rgb(0xC42B1C),
    window_round: 8,
    bar_height: 32.0,
    row_height: 28.0,
};

static WINDOWS_DARK: Palette = Palette {
    dark: true,
    look: Look::Windows,
    window: rgb(0x202020),
    panel: rgb(0x272727),
    canvas: rgb(0x1A1A1A),
    grid: rgb(0x2B2B2B),
    text: rgb(0xF3F3F3),
    text_weak: rgb(0xA8A8A8),
    border: rgb(0x484848),
    border_soft: rgb(0x353535),
    band_top: rgb(0x2B2B2B),
    band_bot: rgb(0x2B2B2B),
    title_top: rgb(0x202020),
    title_bot: rgb(0x202020),
    title_text: rgb(0xF3F3F3),
    accent: rgb(0x60CDFF),
    sel_bg: rgb(0x2C4655),
    sel_border: rgb(0x3F6B82),
    hover_bg: rgb(0x333333),
    input_bg: rgb(0x1E1E1E),
    btn: flat(0x343434, 0x414141, 0x4A4A4A, 4),
    btn_hot: flat(0x3D3D3D, 0x484848, 0x525252, 4),
    btn_down: flat(0x27485A, 0x4A93B5, 0x4A93B5, 4),
    btn_off: flat(0x2A2A2A, 0x333333, 0x333333, 4),
    primary: (rgb(0x60CDFF), rgb(0x000000)),
    danger: rgb(0xC42B1C),
    window_round: 8,
    bar_height: 32.0,
    row_height: 28.0,
};

static GTK_LIGHT: Palette = Palette {
    dark: false,
    look: Look::Gtk,
    window: rgb(0xFAFAFB),
    panel: rgb(0xEBEBED),
    canvas: rgb(0xFFFFFF),
    grid: rgb(0xEAEAEA),
    text: rgb(0x2E2E33),
    text_weak: rgb(0x66666C),
    border: rgb(0xC4C4C8),
    border_soft: rgb(0xDCDCDF),
    band_top: rgb(0xFAFAFB),
    band_bot: rgb(0xFAFAFB),
    title_top: rgb(0xEBEBED),
    title_bot: rgb(0xEBEBED),
    title_text: rgb(0x2E2E33),
    accent: rgb(0x3584E4),
    sel_bg: rgb(0xD3E3F9),
    sel_border: rgb(0xA9C8F2),
    hover_bg: rgb(0xDFDFE2),
    input_bg: rgb(0xFFFFFF),
    btn: flat(0xE4E4E6, 0xE4E4E6, 0xE4E4E6, 8),
    btn_hot: flat(0xD9D9DC, 0xD9D9DC, 0xD9D9DC, 8),
    btn_down: flat(0xC6C6CB, 0xC6C6CB, 0xC6C6CB, 8),
    btn_off: flat(0xF0F0F1, 0xF0F0F1, 0xF0F0F1, 8),
    primary: (rgb(0x3584E4), rgb(0xFFFFFF)),
    danger: rgb(0xC01C28),
    window_round: 14,
    bar_height: 38.0,
    row_height: 30.0,
};

static GTK_DARK: Palette = Palette {
    dark: true,
    look: Look::Gtk,
    window: rgb(0x222226),
    panel: rgb(0x2E2E32),
    canvas: rgb(0x1D1D20),
    grid: rgb(0x2B2B2F),
    text: rgb(0xF2F2F4),
    text_weak: rgb(0xA8A8AE),
    border: rgb(0x505056),
    border_soft: rgb(0x3C3C41),
    band_top: rgb(0x2A2A2E),
    band_bot: rgb(0x2A2A2E),
    title_top: rgb(0x2E2E32),
    title_bot: rgb(0x2E2E32),
    title_text: rgb(0xF2F2F4),
    accent: rgb(0x78AEED),
    sel_bg: rgb(0x2F4768),
    sel_border: rgb(0x48699A),
    hover_bg: rgb(0x3A3A3F),
    input_bg: rgb(0x2B2B2F),
    btn: flat(0x3D3D42, 0x3D3D42, 0x3D3D42, 8),
    btn_hot: flat(0x48484E, 0x48484E, 0x48484E, 8),
    btn_down: flat(0x5C5C64, 0x5C5C64, 0x5C5C64, 8),
    btn_off: flat(0x303034, 0x303034, 0x303034, 8),
    primary: (rgb(0x3584E4), rgb(0xFFFFFF)),
    danger: rgb(0xC01C28),
    window_round: 14,
    bar_height: 38.0,
    row_height: 30.0,
};

static MAC_LIGHT: Palette = Palette {
    dark: false,
    look: Look::Mac,
    window: rgb(0xECECEE),
    panel: rgb(0xF4F4F6),
    canvas: rgb(0xFFFFFF),
    grid: rgb(0xEAEAED),
    text: rgb(0x1D1D1F),
    text_weak: rgb(0x67676C),
    border: rgb(0xC2C2C6),
    border_soft: rgb(0xD9D9DC),
    band_top: rgb(0xF7F7F8),
    band_bot: rgb(0xF7F7F8),
    title_top: rgb(0xE6E6E9),
    title_bot: rgb(0xE6E6E9),
    title_text: rgb(0x1D1D1F),
    accent: rgb(0x007AFF),
    sel_bg: rgb(0xCFE3FF),
    sel_border: rgb(0xA3C9FB),
    hover_bg: rgb(0xE3E3E6),
    input_bg: rgb(0xFFFFFF),
    btn: flat(0xFFFFFF, 0xD2D2D6, 0xBCBCC1, 6),
    btn_hot: flat(0xF5F5F7, 0xD2D2D6, 0xBCBCC1, 6),
    btn_down: flat(0xD3D3D9, 0xBEBEC4, 0xBEBEC4, 6),
    btn_off: flat(0xF2F2F3, 0xDEDEE0, 0xDEDEE0, 6),
    primary: (rgb(0x007AFF), rgb(0xFFFFFF)),
    danger: rgb(0xD92D20),
    window_round: 11,
    bar_height: 30.0,
    row_height: 26.0,
};

static MAC_DARK: Palette = Palette {
    dark: true,
    look: Look::Mac,
    window: rgb(0x2A2A2C),
    panel: rgb(0x252527),
    canvas: rgb(0x1C1C1E),
    grid: rgb(0x2A2A2D),
    text: rgb(0xF5F5F7),
    text_weak: rgb(0xA5A5AA),
    border: rgb(0x4C4C4F),
    border_soft: rgb(0x3B3B3E),
    band_top: rgb(0x323234),
    band_bot: rgb(0x323234),
    title_top: rgb(0x38383A),
    title_bot: rgb(0x38383A),
    title_text: rgb(0xF5F5F7),
    accent: rgb(0x0A84FF),
    sel_bg: rgb(0x1F4470),
    sel_border: rgb(0x356AA6),
    hover_bg: rgb(0x39393C),
    input_bg: rgb(0x1E1E20),
    btn: flat(0x49494C, 0x545458, 0x545458, 6),
    btn_hot: flat(0x545458, 0x5E5E62, 0x5E5E62, 6),
    btn_down: flat(0x68686E, 0x74747A, 0x74747A, 6),
    btn_off: flat(0x363638, 0x404042, 0x404042, 6),
    primary: (rgb(0x0A72E0), rgb(0xFFFFFF)),
    danger: rgb(0xD92D20),
    window_round: 11,
    bar_height: 30.0,
    row_height: 26.0,
};

/// The look in use. Kept here, not in the egui context, so that painting code
/// can get at the palette from anywhere.
static LOOK: AtomicU8 = AtomicU8::new(0);

pub fn palette(look: Look, dark: bool) -> &'static Palette {
    match (look, dark) {
        (Look::Classic, false) => &LIGHT,
        (Look::Classic, true) => &DARK,
        (Look::Windows, false) => &WINDOWS_LIGHT,
        (Look::Windows, true) => &WINDOWS_DARK,
        (Look::Gtk, false) => &GTK_LIGHT,
        (Look::Gtk, true) => &GTK_DARK,
        (Look::Mac, false) => &MAC_LIGHT,
        (Look::Mac, true) => &MAC_DARK,
    }
}

fn current(dark: bool) -> &'static Palette {
    let now = LOOK.load(Ordering::Relaxed);
    let look = Look::ALL.into_iter().find(|l| *l as u8 == now).unwrap_or(Look::Classic);
    palette(look, dark)
}

pub fn pal(ui: &Ui) -> &'static Palette {
    current(ui.visuals().dark_mode)
}

pub fn pal_ctx(ctx: &Context) -> &'static Palette {
    current(ctx.theme() == Theme::Dark)
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Text on the page itself, in the friendlier page typeface.
pub fn page_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(PAGE_FONT.into()))
}

/// Patrick Hand by Patrick Wagesreiter, SIL Open Font License 1.1.
pub const PATRICK_HAND: &[u8] = include_bytes!("../assets/fonts/patrick-hand/PatrickHand-Regular.ttf");
pub const PATRICK_HAND_LICENSE: &str = include_str!("../assets/fonts/patrick-hand/OFL.txt");

/// Patrick Hand is drawn small for its size; this evens it out.
pub const PAGE_FONT_SCALE: f32 = 1.1;

/// Name of the font family used for everything written on a page.
pub const PAGE_FONT: &str = "page";

fn visuals_for(p: &Palette) -> egui::Visuals {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r = CornerRadius::same(p.btn.round);

    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.weak_bg_fill = p.panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_soft);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.corner_radius = r;

    v.widgets.inactive.bg_fill = p.btn.top1;
    v.widgets.inactive.weak_bg_fill = p.btn.bot0;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.btn.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.corner_radius = r;

    v.widgets.hovered.bg_fill = p.btn_hot.top1;
    v.widgets.hovered.weak_bg_fill = p.btn_hot.bot0;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.btn_hot.border);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.corner_radius = r;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = p.btn_down.top1;
    v.widgets.active.weak_bg_fill = p.btn_down.bot0;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.btn_down.border);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.active.corner_radius = r;
    v.widgets.active.expansion = 0.0;

    if p.look != Look::Classic {
        // Text fields share these, and need an outline even where buttons
        // have none.
        v.widgets.inactive.bg_stroke.color = p.border;
        v.widgets.hovered.bg_stroke.color = p.text_weak;
        v.widgets.active.bg_stroke.color = p.accent;
        v.slider_trailing_fill = true;
    }

    v.widgets.open = v.widgets.hovered;

    v.selection.bg_fill = p.sel_bg;
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.hyperlink_color = p.accent;
    v.extreme_bg_color = p.input_bg;
    v.faint_bg_color = p.hover_bg;
    v.panel_fill = p.window;
    v.window_fill = p.window;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(p.window_round);
    v.menu_corner_radius = CornerRadius::same(if p.look == Look::Classic { 3 } else { 8 });
    let shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 140 } else { 70 }),
    };
    v.window_shadow = shadow;
    v.popup_shadow = Shadow { blur: 8, offset: [0, 2], ..shadow };
    v
}

/// Install the light and dark variants of a look and pick the active one.
pub fn apply(ctx: &Context, choice: ThemeChoice, look: Look) {
    LOOK.store(look as u8, Ordering::Relaxed);
    ctx.set_visuals_of(Theme::Light, visuals_for(palette(look, false)));
    ctx.set_visuals_of(Theme::Dark, visuals_for(palette(look, true)));
    ctx.set_theme(match choice {
        ThemeChoice::System => egui::ThemePreference::System,
        ThemeChoice::Light => egui::ThemePreference::Light,
        ThemeChoice::Dark => egui::ThemePreference::Dark,
    });
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(6.0, 5.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        style.spacing.interact_size.y = 22.0;
        style.spacing.menu_margin = Margin::same(4);
    });
}

// ---------------------------------------------------------------- painting

pub fn paint_glass(painter: &Painter, rect: Rect, g: &Glass) {
    if g.flat {
        painter.rect(rect, g.round, g.top0, Stroke::new(1.0, g.border), StrokeKind::Inside);
        if g.inner != g.border {
            let x = rect.x_range().shrink(f32::from(g.round));
            painter.hline(x, rect.bottom() - 0.5, Stroke::new(1.0, g.inner));
        }
        return;
    }
    let inner = rect.shrink(1.0);
    let (top, bot) = inner.split_top_bottom_at_fraction(0.5);
    painter.add(Shape::gradient_rect(top, Direction::TopDown, [g.top0, g.top1]));
    painter.add(Shape::gradient_rect(bot, Direction::TopDown, [g.bot0, g.bot1]));
    painter.rect_stroke(inner, 2, Stroke::new(1.0, g.inner), StrokeKind::Inside);
    painter.rect_stroke(rect, 3, Stroke::new(1.0, g.border), StrokeKind::Inside);
}

/// The glass look with generously rounded corners, for widgets on a page.
pub fn paint_soft_glass(painter: &Painter, rect: Rect, round: f32, g: &Glass) {
    let round = round.min(rect.height() * 0.35).min(rect.width() * 0.35);
    let (top, _) = rect.split_top_bottom_at_fraction(0.5);
    painter.rect_filled(rect, round, g.bot1);
    let upper = CornerRadius { nw: round as u8, ne: round as u8, sw: 0, se: 0 };
    painter.rect_filled(top, upper, g.top0);
    // Gradients cannot follow the corners, so they fill the part in between.
    let mid = rect.center().y;
    let a = Rect::from_min_max(egui::pos2(rect.left(), rect.top() + round), egui::pos2(rect.right(), mid));
    let b = Rect::from_min_max(egui::pos2(rect.left(), mid), egui::pos2(rect.right(), rect.bottom() - round));
    painter.add(Shape::gradient_rect(a, Direction::TopDown, [g.top0, g.top1]));
    painter.add(Shape::gradient_rect(b, Direction::TopDown, [g.bot0, g.bot1]));
    painter.rect_stroke(rect, round, Stroke::new(1.0, g.border), StrokeKind::Inside);
}

/// A vertical gradient strip with a hairline along the bottom edge.
pub fn paint_band(painter: &Painter, rect: Rect, top: Color32, bot: Color32, line: Color32) {
    painter.add(Shape::gradient_rect(rect, Direction::TopDown, [top, bot]));
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, line));
}

/// The title bar of a dialog; the flat looks follow its rounded corners.
fn paint_title(painter: &Painter, rect: Rect, round: u8, p: &Palette) {
    if p.look == Look::Classic {
        paint_band(painter, rect, p.title_top, p.title_bot, p.border);
        return;
    }
    let corners = CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
    painter.rect_filled(rect, corners, p.title_top);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border_soft));
}

/// Paint the command-bar gradient behind everything in `ui`.
pub fn command_band(ui: &Ui) {
    let p = pal(ui);
    paint_band(ui.painter(), ui.max_rect(), p.band_top, p.band_bot, p.border);
}

/// Paint the title gradient behind everything in `ui`.
pub fn title_band(ui: &Ui) {
    let p = pal(ui);
    paint_band(ui.painter(), ui.max_rect(), p.title_top, p.title_bot, p.border);
}

// ----------------------------------------------------------------- widgets

/// Standard push button.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    button_ex(ui, text, false, vec2(76.0, 24.0))
}

/// The main button of a window, coloured in the native looks.
pub fn main_button(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    let fill = (p.look != Look::Classic).then_some(p.primary);
    push_button(ui, text, false, vec2(76.0, p.row_height), fill)
}

/// Compact button used inside bars.
pub fn bar_button(ui: &mut Ui, text: &str) -> Response {
    button_ex(ui, text, false, vec2(0.0, 24.0))
}

pub fn button_ex(ui: &mut Ui, text: &str, selected: bool, min_size: Vec2) -> Response {
    push_button(ui, text, selected, min_size, None)
}

/// The width of a [`bar_button`] with this text.
pub fn bar_button_width(ui: &Ui, text: &str) -> f32 {
    text_width(ui, text, 13.0) + 20.0
}

pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font(size), Color32::WHITE).size().x
}

/// `fill` gives a coloured button: its fill and the colour of its text.
fn push_button(
    ui: &mut Ui,
    text: &str,
    selected: bool,
    min_size: Vec2,
    fill: Option<(Color32, Color32)>,
) -> Response {
    let p = pal(ui);
    let enabled = ui.is_enabled();
    let fill = fill.filter(|_| enabled);
    let color = match fill {
        Some((_, text)) => text,
        None if enabled => p.text,
        None => p.text_weak,
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font(13.0), color);
    let size = (galley.size() + vec2(20.0, 8.0)).max(min_size);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let g = if !enabled {
            &p.btn_off
        } else if response.is_pointer_button_down_on() || selected {
            &p.btn_down
        } else if response.hovered() || response.has_focus() {
            &p.btn_hot
        } else {
            &p.btn
        };
        if let Some((fill, _)) = fill {
            let strength = if response.is_pointer_button_down_on() {
                0.8
            } else if response.hovered() {
                0.9
            } else {
                1.0
            };
            ui.painter().rect_filled(rect, p.btn.round, fill.gamma_multiply(strength));
            if response.has_focus() {
                let line = Stroke::new(1.5, p.text);
                ui.painter().rect_stroke(rect, p.btn.round, line, StrokeKind::Inside);
            }
        } else {
            paint_glass(ui.painter(), rect, g);
        }
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    response
}

/// Square toolbar button: flat until hovered, glassy when hot or selected.
/// `icon` paints into the given rect with the given colour.
pub fn tool_button(
    ui: &mut Ui,
    size: f32,
    selected: bool,
    tip: &str,
    icon: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let p = pal(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.is_pointer_button_down_on() || selected {
            paint_glass(ui.painter(), rect, &p.btn_down);
        } else if response.hovered() {
            paint_glass(ui.painter(), rect, &p.btn_hot);
        }
        let color = if ui.is_enabled() { p.text } else { p.text_weak };
        icon(ui.painter(), rect.shrink(size * 0.24), color);
    }
    response.on_hover_text(tip)
}

/// Toolbar button showing an icon-font glyph, with an optional shortcut
/// hint in the corner.
pub fn icon_tool_button(
    ui: &mut Ui,
    size: f32,
    selected: bool,
    tip: &str,
    icon: &str,
    key: Option<&str>,
) -> Response {
    let p = pal(ui);
    let response = tool_button(ui, size, selected, tip, |painter, rect, color| {
        painter.text(rect.center(), Align2::CENTER_CENTER, icon, font(size * 0.62), color);
    });
    if let Some(key) = key {
        ui.painter().text(
            response.rect.right_bottom() - vec2(3.0, 1.5),
            Align2::RIGHT_BOTTOM,
            key,
            font(8.5),
            p.text_weak,
        );
    }
    response
}

/// A sample of a colour. See-through ones show squares behind them, `None`
/// a slash.
fn paint_sample(painter: &Painter, rect: Rect, color: Option<Color32>, p: &Palette) {
    painter.rect_filled(rect, 2, p.input_bg);
    match color {
        Some(c) => {
            if !c.is_opaque() {
                let half = rect.size() / 2.0;
                let dark = Color32::from_gray(130);
                painter.rect_filled(Rect::from_min_size(rect.min, half), 0, dark);
                painter.rect_filled(Rect::from_min_size(rect.center(), half), 0, dark);
            }
            painter.rect_filled(rect, 2, c);
        }
        None => {
            let line = Stroke::new(1.5, rgb(0xD8_4A_38));
            painter.line_segment([rect.left_bottom(), rect.right_top()], line);
        }
    }
    painter.rect_stroke(rect, 2, Stroke::new(1.0, p.border), StrokeKind::Inside);
}

/// The width of a [`color_button`] with this label.
pub fn color_button_width(ui: &Ui, label: &str) -> f32 {
    text_width(ui, label, 13.0) + 54.0
}

/// Toolbar button that opens a palette: its label, the current colour and a
/// small arrow.
pub fn color_button(ui: &mut Ui, label: &str, color: Option<Color32>, open: bool) -> Response {
    let p = pal(ui);
    let enabled = ui.is_enabled();
    let ink = if enabled { p.text } else { p.text_weak };
    let label = ui.painter().layout_no_wrap(label.to_owned(), font(13.0), ink);
    let size = vec2(label.size().x + 54.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let g = if !enabled {
            &p.btn_off
        } else if response.is_pointer_button_down_on() || open {
            &p.btn_down
        } else if response.hovered() || response.has_focus() {
            &p.btn_hot
        } else {
            &p.btn
        };
        paint_glass(ui.painter(), rect, g);
        let y = rect.center().y;
        ui.painter().galley(Pos2::new(rect.left() + 8.0, y - label.size().y / 2.0), label, ink);
        let sample = Rect::from_center_size(Pos2::new(rect.right() - 29.0, y), Vec2::splat(14.0));
        if enabled {
            paint_sample(ui.painter(), sample, color, p);
        }
        let arrow = Pos2::new(rect.right() - 11.0, y);
        ui.painter().text(arrow, Align2::CENTER_CENTER, egui_phosphor::regular::CARET_DOWN, font(10.0), ink);
    }
    response
}

/// Colour swatch button. `None` paints the "no fill" slash.
pub fn swatch(ui: &mut Ui, color: Option<Color32>, selected: bool, tip: &str) -> Response {
    let p = pal(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let inner = rect.shrink(2.0);
        paint_sample(ui.painter(), inner, color, p);
        if selected || response.hovered() {
            let c = if selected { p.accent } else { p.sel_border };
            ui.painter().rect_stroke(rect, 3, Stroke::new(1.5, c), StrokeKind::Inside);
        }
    }
    response.on_hover_text(tip)
}

/// Full-width selectable list row (Explorer style). Returns the response and
/// the rect so callers can overlay extra controls.
pub fn list_row(ui: &mut Ui, text: &str, selected: bool, indent: f32, bold: bool) -> Response {
    let p = pal(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        if selected {
            ui.painter().rect(
                rect,
                if p.look == Look::Classic { 2 } else { p.btn.round },
                p.sel_bg,
                Stroke::new(1.0, if p.look == Look::Classic { p.sel_border } else { p.sel_bg }),
                StrokeKind::Inside,
            );
        } else if response.hovered() {
            let round = if p.look == Look::Classic { 2 } else { p.btn.round };
            ui.painter().rect_filled(rect, round, p.hover_bg);
        }
        let size = if bold { 13.0 } else { 12.5 };
        let clip = ui.painter().with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
        // The typeface has no bold: it is painted twice, a bit apart.
        for shift in if bold { &[0.0, 0.6][..] } else { &[0.0] } {
            let at = Pos2::new(rect.left() + 8.0 + indent + shift, rect.center().y);
            clip.text(at, Align2::LEFT_CENTER, text, font(size), p.text);
        }
    }
    response
}

/// Round avatar: the profile picture when there is one, otherwise the first
/// letter of `name` on the person's colour.
pub fn avatar(
    ui: &mut Ui,
    size: f32,
    name: &str,
    color: Color32,
    picture: Option<&TextureHandle>,
    tip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_avatar(ui, rect.shrink(1.0), name, color, picture);
    }
    response.on_hover_text(tip)
}

/// Paint an avatar into `rect` without allocating space for it.
pub fn paint_avatar(
    ui: &Ui,
    rect: Rect,
    name: &str,
    color: Color32,
    picture: Option<&TextureHandle>,
) {
    let radius = rect.width() / 2.0;
    match picture {
        Some(texture) => {
            egui::Image::from_texture(texture).corner_radius(radius).paint_at(ui, rect);
        }
        None => {
            ui.painter().circle_filled(rect.center(), radius, color);
            let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                letter,
                font(radius * 1.15),
                Color32::WHITE,
            );
        }
    }
    // The ring is in the person's colour so cursor, chat and avatar match.
    ui.painter().circle_stroke(rect.center(), radius, Stroke::new(1.5, color));
}

/// Decoded profile pictures, keyed by content so a changed picture reloads.
#[derive(Default)]
pub struct Avatars {
    map: HashMap<blake3::Hash, Option<TextureHandle>>,
}

impl Avatars {
    pub fn get(&mut self, ctx: &Context, png: &[u8]) -> Option<TextureHandle> {
        if png.is_empty() {
            return None;
        }
        let key = blake3::hash(png);
        self.map
            .entry(key)
            .or_insert_with(|| {
                let rgba = image::load_from_memory(png).ok()?.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                let name = format!("avatar-{}", key.to_hex());
                Some(ctx.load_texture(name, pixels, egui::TextureOptions::LINEAR))
            })
            .clone()
    }
}

/// A picture file as a small square PNG.
pub fn square_picture(file: &std::path::Path) -> anyhow::Result<Vec<u8>> {
    make_avatar(&std::fs::read(file)?)
}

/// A book's icon, or a plain book symbol when it has none.
pub fn paint_book_icon(ui: &Ui, rect: Rect, picture: Option<&TextureHandle>, color: Color32) {
    match picture {
        Some(texture) => {
            let radius = CornerRadius::same((rect.width() * 0.2) as u8);
            egui::Image::from_texture(texture).corner_radius(radius).paint_at(ui, rect);
        }
        None => {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                egui_phosphor::regular::BOOK_BOOKMARK,
                font(rect.width() * 0.8),
                color,
            );
        }
    }
}

/// Turn any picture file into a small square PNG suitable for sending to
/// collaborators.
pub fn make_avatar(file: &[u8]) -> anyhow::Result<Vec<u8>> {
    let img = image::load_from_memory(file)?;
    let side = img.width().min(img.height());
    let (x, y) = ((img.width() - side) / 2, (img.height() - side) / 2);
    let square = img.crop_imm(x, y, side, side).thumbnail(96, 96);
    let mut out = std::io::Cursor::new(Vec::new());
    square.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// Thin vertical divider for bars.
pub fn bar_separator(ui: &mut Ui) {
    let p = pal(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, 22.0), Sense::hover());
    let x = rect.center().x;
    ui.painter().vline(x - 0.5, rect.y_range(), Stroke::new(1.0, p.border_soft));
    ui.painter().vline(x + 0.5, rect.y_range(), Stroke::new(1.0, p.input_bg.gamma_multiply(0.5)));
}

/// The button in a dialog's title bar that closes it. Returns whether it was
/// clicked.
fn close_button(ui: &Ui, bar: Rect, p: &Palette) -> bool {
    let y = bar.center().y;
    let (x_at, x_size) = match p.look {
        Look::Classic => (bar.right() - 20.0, vec2(28.0, 18.0)),
        Look::Windows => (bar.right() - 21.0, vec2(42.0, bar.height())),
        Look::Gtk => (bar.right() - 20.0, Vec2::splat(24.0)),
        Look::Mac => (bar.left() + 16.0, Vec2::splat(16.0)),
    };
    let x_rect = Rect::from_center_size(Pos2::new(x_at, y), x_size);
    let x = ui.interact(x_rect, ui.scope_id().with("close"), Sense::click());
    let c = x_rect.center();
    let hot = x.hovered();
    let (xc, d) = match p.look {
        Look::Classic => {
            if hot {
                ui.painter().rect_filled(x_rect, 3, p.danger);
            }
            (if hot { Color32::WHITE } else { p.title_text }, 4.0)
        }
        Look::Windows => {
            if hot {
                let ne = p.window_round.saturating_sub(1);
                ui.painter().rect_filled(x_rect, CornerRadius { ne, ..CornerRadius::ZERO }, p.danger);
            }
            (if hot { Color32::WHITE } else { p.title_text }, 4.5)
        }
        Look::Gtk => {
            let fill = if hot { p.btn_down.top0 } else { p.btn_hot.top0 };
            ui.painter().circle_filled(c, 12.0, fill);
            (p.title_text, 3.5)
        }
        Look::Mac => {
            ui.painter().circle_filled(c, 6.0, rgb(0xFF5F57));
            // The cross only shows under the pointer.
            (if hot { rgb(0x7A1410) } else { Color32::TRANSPARENT }, 2.5)
        }
    };
    ui.painter().line_segment([c + vec2(-d, -d), c + vec2(d, d)], Stroke::new(1.5, xc));
    ui.painter().line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.5, xc));
    x.clicked()
}

/// A modal dialog with a title bar in the style of the current look.
/// Returns the closure's value and whether the user asked to close it.
pub fn dialog<R>(
    ctx: &Context,
    id: &str,
    title: &str,
    width: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> (R, bool) {
    any_dialog(ctx, id, title, width, true, add_contents)
}

/// A dialog without a close button, that Escape and clicks beside it do not
/// close either. It has to offer its own way out.
pub fn fixed_dialog<R>(
    ctx: &Context,
    id: &str,
    title: &str,
    width: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    any_dialog(ctx, id, title, width, false, add_contents).0
}

fn any_dialog<R>(
    ctx: &Context,
    id: &str,
    title: &str,
    width: f32,
    closable: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> (R, bool) {
    let p = pal_ctx(ctx);
    // Never wider than the window.
    let width = width.min(ctx.content_rect().width() - 24.0).max(200.0);
    let frame = Frame::new()
        .fill(p.window)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(p.window_round)
        .shadow(Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if p.dark { 160 } else { 90 }),
        });
    let mut close = false;
    let modal = egui::Modal::new(Id::unique(id)).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (bar, _) = ui.allocate_exact_size(vec2(width, p.bar_height), Sense::hover());
        paint_title(ui.painter(), bar, p.window_round.saturating_sub(1), p);
        let y = bar.center().y;
        let (at, align) = match p.look {
            Look::Classic | Look::Windows => (Pos2::new(bar.left() + 10.0, y), Align2::LEFT_CENTER),
            Look::Gtk | Look::Mac => (bar.center(), Align2::CENTER_CENTER),
        };
        ui.painter().text(at, align, title, font(13.0), p.title_text);
        if closable && close_button(ui, bar, p) {
            close = true;
        }
        Frame::new()
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                add_contents(ui)
            })
            .inner
    });
    if modal.should_close() {
        close = true;
    }
    (modal.inner, close)
}

/// Right-aligned OK / Cancel style row. Returns the index of the clicked
/// label. Labels are given in English and shown translated. The first one is
/// the main action: the native looks colour it, and GTK and macOS put it at the
/// far right.
pub fn dialog_buttons(ui: &mut Ui, labels: &[&str]) -> Option<usize> {
    let p = pal(ui);
    let mut clicked = None;
    ui.add_space(6.0);
    let mut order: Vec<usize> = (0..labels.len()).collect();
    if matches!(p.look, Look::Classic | Look::Windows) {
        order.reverse();
    }
    // A fixed height: a centred row would otherwise take all the height there
    // is, and a dialog that had been tall could never shrink again.
    let row = vec2(ui.available_width(), p.row_height);
    ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        for i in order {
            let label = labels[i];
            let harmful = ["Delete", "Stop", "Leave"].iter().any(|w| label.starts_with(w));
            let fill = if p.look == Look::Classic || i != 0 || label == "Close" {
                None
            } else if harmful {
                Some((p.danger, Color32::WHITE))
            } else {
                Some(p.primary)
            };
            if push_button(ui, t(label), false, vec2(76.0, p.row_height), fill).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

// ----------------------------------------------------- check boxes and such

/// A check box in the style of the current look.
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    if pal(ui).look == Look::Classic {
        return ui.checkbox(on, text);
    }
    let mut response = choice(ui, *on, text, false);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// One of a group of round options, in the style of the current look.
pub fn radio<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, text: &str) -> Response {
    if pal(ui).look == Look::Classic {
        return ui.radio_value(value, this, text);
    }
    let mut response = choice(ui, *value == this, text, true);
    if response.clicked() && *value != this {
        *value = this;
        response.mark_changed();
    }
    response
}

fn choice(ui: &mut Ui, on: bool, text: &str, round: bool) -> Response {
    let p = pal(ui);
    let enabled = ui.is_enabled();
    let color = if enabled { p.text } else { p.text_weak };
    let wrap = (ui.available_width() - 24.0).max(40.0);
    let galley = ui.painter().layout(text.to_owned(), font(13.0), color, wrap);
    let size = vec2(24.0 + galley.size().x, galley.size().y.max(22.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let kind = if round { egui::Role::RadioButton } else { egui::Role::CheckBox };
    response.widget_info(|| egui::WidgetInfo::selected(kind, enabled, on, text));
    if ui.is_rect_visible(rect) {
        let mark = Rect::from_center_size(Pos2::new(rect.left() + 9.0, rect.center().y), Vec2::splat(16.0));
        let radius = if round { 8.0 } else { 4.0 };
        let (fill, line) = match (on, enabled) {
            (true, true) => (p.primary.0, p.primary.0),
            (true, false) => (p.border, p.border),
            (false, _) if response.hovered() => (p.hover_bg, p.text_weak),
            (false, _) => (p.input_bg, p.text_weak),
        };
        let painter = ui.painter();
        painter.rect(mark, radius, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        let c = mark.center();
        if on && round {
            painter.circle_filled(c, 3.2, p.primary.1);
        } else if on {
            let tick = vec![c + vec2(-3.8, 0.2), c + vec2(-1.2, 2.9), c + vec2(3.9, -2.9)];
            painter.add(Shape::line(tick, Stroke::new(1.8, p.primary.1)));
        }
        if response.has_focus() {
            painter.rect_stroke(mark.expand(2.0), radius + 2.0, Stroke::new(1.5, p.accent), StrokeKind::Inside);
        }
        painter.galley(Pos2::new(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, color);
    }
    response
}

/// A small picture of a look with its name, to choose it by.
pub fn look_card(ui: &mut Ui, look: Look, selected: bool) -> Response {
    let p = pal(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(118.0, 100.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, look.name())
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        let line = if selected { Stroke::new(2.0, p.accent) } else { Stroke::new(1.0, p.border) };
        painter.rect(rect, 6, p.hover_bg, line, StrokeKind::Inside);
    }
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 13.0),
        Align2::CENTER_CENTER,
        look.name(),
        font(12.0),
        p.text,
    );

    // The rest is painted with the colours of the look being shown.
    let q = palette(look, p.dark);
    let win = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(102.0, 66.0));
    let round = q.window_round.min(8);
    painter.rect_filled(win, round, q.window);
    let bar = Rect::from_min_size(win.min, vec2(win.width(), 15.0));
    paint_title(painter, bar, round, q);
    painter.rect_stroke(win, round, Stroke::new(1.0, q.border), StrokeKind::Inside);
    let y = bar.center().y;
    match look {
        Look::Mac => {
            for (i, color) in [0xFF5F57, 0xFEBC2E, 0x28C840].into_iter().enumerate() {
                painter.circle_filled(Pos2::new(win.left() + 9.0 + i as f32 * 7.0, y), 2.4, rgb(color));
            }
        }
        Look::Gtk => {
            painter.circle_filled(Pos2::new(win.right() - 9.0, y), 4.0, q.btn_down.top0);
        }
        Look::Classic | Look::Windows => {
            let c = Pos2::new(win.right() - 9.0, y);
            let line = Stroke::new(1.0, q.title_text);
            painter.line_segment([c + vec2(-2.5, -2.5), c + vec2(2.5, 2.5)], line);
            painter.line_segment([c + vec2(-2.5, 2.5), c + vec2(2.5, -2.5)], line);
        }
    }
    for (i, width) in [62.0, 44.0].into_iter().enumerate() {
        let at = win.min + vec2(9.0, 23.0 + i as f32 * 8.0);
        painter.rect_filled(Rect::from_min_size(at, vec2(width, 3.0)), 1, q.text_weak);
    }
    let row = win.bottom() - 19.0;
    let plain = Rect::from_min_size(Pos2::new(win.right() - 73.0, row), vec2(30.0, 13.0));
    let main = plain.translate(vec2(34.0, 0.0));
    let small = |g: &Glass| Glass { round: g.round.min(4), ..*g };
    paint_glass(painter, plain, &small(&q.btn));
    if look == Look::Classic {
        paint_glass(painter, main, &small(&q.btn_hot));
    } else {
        painter.rect_filled(main, q.btn.round.min(4), q.primary.0);
    }
    response
}
