//! The editor screen: one open book, its outline, the page canvas, chat and
//! the live session (if the book is being shared).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{
    Align, CentralPanel, Color32, Frame, Key, Label, Layout, Margin, Panel, Pos2,
    RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui, vec2,
};

use crate::app::{ConfirmAction, Dialog, PromptAction};
use egui_phosphor::regular as icons;

use crate::book::{Book, Chapter, PageInfo, Comment, Element, ElementWire, Kind, ago, branch, now_ms};
use crate::canvas::{Canvas, RemoteCursor, ShownStyle, Style, Tool, adapt, fill_ink, widget_preview};
use crate::commands::{self, Command};
use crate::finder::Entry;
use crate::fit::{Part, Show, fit};
use crate::i18n::{t, tf};
use crate::library::Left;
use crate::net::{ChatLine, Msg, NetEvent, Session};
use crate::picker::Picker;
use crate::settings::Settings;
use crate::settings_dialog::SettingsDialog;
use crate::theme::{self, Avatars, pal};

/// Colours offered for lines and fills: a strong row and a pastel one.
const COLORS: [[u32; 7]; 2] = [
    [0x1E1E1E, 0x868E96, 0xE03131, 0xF08C00, 0x2F9E44, 0x1971C2, 0x9C36B5],
    [0xFFFFFF, 0xE9ECEF, 0xFFC9C9, 0xFFEC99, 0xB2F2BB, 0xA5D8FF, 0xEEBEFA],
];
const RECENT_COLORS: usize = 7;
const WIDTHS: [f32; 3] = [1.5, 3.0, 6.0];

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn rgb3(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Whether two colours look the same. See-through ones lose a little when
/// stored, so they need not match exactly.
fn same_color(a: Color32, b: Color32) -> bool {
    [(a.r(), b.r()), (a.g(), b.g()), (a.b(), b.b())].iter().all(|(x, y)| x.abs_diff(*y) <= 3)
}

/// A colour being mixed in one of the two palettes.
struct Mixing {
    fill: bool,
    /// As seen on screen, so not yet adapted to the theme.
    color: Color32,
    /// Moved since it was last given to the page.
    pending: bool,
    used: bool,
}

#[derive(Default)]
pub struct EditorOut {
    /// Go back to the library.
    pub close: bool,
    pub dialog: Option<Dialog>,
    /// Open the page finder.
    pub find: bool,
    pub settings_changed: bool,
}

/// What the panel on the right shows.
#[derive(Clone, Copy, PartialEq)]
enum SideTab {
    Chat,
    Comments,
}

enum CommentAction {
    Resolve(String, bool),
    Delete(String),
}

/// The panels beside the page.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Outline,
    Palette,
    /// Chat or comments.
    Talk,
}

/// The page keeps at least this width; panels give way to it.
const PAGE_WIDTH: f32 = 320.0;

/// A button of the title bar.
struct BarItem {
    command: Command,
    icon: &'static str,
    name: String,
    /// Shown even when the name is not.
    count: usize,
    tip: &'static str,
    selected: bool,
}

impl BarItem {
    fn label(&self, show: Show) -> String {
        let count = if self.count > 0 { format!(" ({})", self.count) } else { String::new() };
        match show {
            Show::Small => format!("{}{count}", self.icon),
            _ => format!("{} {}{count}", self.icon, self.name),
        }
    }
}

enum OutlineAction {
    /// Inside the given section, or at the top.
    AddChapter(String),
    MoveChapter(String, i32),
    MoveChapterInto(String, String),
    MovePageTo(String, String),
    AddPage(String),
    Select(String),
    /// Go to where this person's cursor is.
    Visit(u64),
    MovePage(String, i32),
}

pub struct Editor {
    pub book: Book,
    pub page: Option<String>,
    /// Pages in the order they were last looked at, the latest first.
    recent: Vec<String>,
    pub canvas: Canvas,
    pub session: Option<Session>,
    pub chat: Vec<ChatLine>,
    /// One-line message shown in the status bar.
    pub notice: Option<String>,
    /// Set when a session we joined as a guest is over; the app then shows
    /// why and goes back to the library.
    pub session_over: Option<String>,
    chat_input: String,
    unread: usize,
    collapsed: HashSet<String>,
    last_save: Instant,
    last_presence: Instant,
    sent_cursor: Option<Pos2>,
    avatars: Avatars,
    /// Where each remote cursor is drawn; eased towards its real position.
    shown_cursors: HashMap<u64, Pos2>,
    /// Fingerprint of the profile last announced to the session.
    profile_sig: Option<blake3::Hash>,
    sent_draft: Vec<Element>,
    last_draft: Instant,
    side_tab: SideTab,
    /// The panels there is room for now, and how wide each was last.
    shown: Vec<Side>,
    side_widths: [f32; 3],
    /// Panels in the order they were last opened, the latest first.
    side_order: Vec<Side>,
    /// The first of those was opened by hand: show it even if the page gets
    /// narrow.
    side_wanted: bool,
    comment_input: String,
    /// Section whose comments are shown; `None` shows the current page's.
    comment_section: Option<String>,
    /// Set from the outline to bring the comments forward.
    open_comments: bool,
    /// Comments of the whole book, re-read when the book changes.
    comments: Vec<Comment>,
    comments_rev: u64,
    /// A widget being dragged out of the palette.
    palette_drag: Option<Tool>,
    last_inbox: Instant,
    mixing: Option<Mixing>,
    icon_picker: Picker<anyhow::Result<Vec<u8>>>,
    image_picker: Picker<std::io::Result<Vec<u8>>>,
    /// The element whose settings were hidden, while it stays selected.
    settings_closed: Option<String>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        if self.book.dirty {
            let _ = self.book.save();
        }
    }
}

impl Editor {
    pub fn new(book: Book, session: Option<Session>, chat: Vec<ChatLine>) -> Self {
        let page = book.outline().iter().flat_map(|c| c.pages.iter()).next().map(|p| p.id.clone());
        Self {
            book,
            page,
            recent: Vec::new(),
            canvas: Canvas::default(),
            session,
            chat,
            notice: None,
            session_over: None,
            chat_input: String::new(),
            unread: 0,
            collapsed: HashSet::new(),
            last_save: Instant::now(),
            last_presence: Instant::now(),
            sent_cursor: None,
            avatars: Avatars::default(),
            shown_cursors: HashMap::new(),
            profile_sig: None,
            sent_draft: Vec::new(),
            last_draft: Instant::now(),
            side_tab: SideTab::Chat,
            shown: Vec::new(),
            side_widths: [210.0, 176.0, 260.0],
            side_order: vec![Side::Outline, Side::Talk, Side::Palette],
            side_wanted: false,
            comment_input: String::new(),
            comment_section: None,
            open_comments: false,
            comments: Vec::new(),
            comments_rev: 0,
            palette_drag: None,
            last_inbox: Instant::now() - Duration::from_secs(60),
            mixing: None,
            icon_picker: Picker::default(),
            image_picker: Picker::default(),
            settings_closed: None,
        }
    }

    fn system_line(&mut self, text: String) {
        self.chat.push(ChatLine { name: String::new(), color: [0; 3], text, ts: now_ms() });
    }

    /// Housekeeping that runs every frame: autosave and network traffic.
    /// Called from `App::logic`, so it also runs while the window is hidden
    /// or minimized: a host keeps serving its guests either way.
    pub fn pump(&mut self, ctx: &egui::Context, settings: &Settings) {
        // Comments left by an AI assistant wait in a queue beside the book.
        if self.last_inbox.elapsed() > Duration::from_secs(2) {
            self.last_inbox = Instant::now();
            for update in self.book.absorb_inbox() {
                if let Some(session) = &self.session {
                    session.broadcast(Msg::Update(update));
                }
            }
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        if self.book.dirty {
            if self.last_save.elapsed() > Duration::from_secs(2) {
                if let Err(e) = self.book.save() {
                    self.notice = Some(tf("Could not save: {e}", &[("e", &e)]));
                }
                self.last_save = Instant::now();
            } else {
                ctx.request_repaint_after(Duration::from_secs(2));
            }
        }

        let updates = self.book.take_outbox();
        let mut ended = None;
        let mut lines = Vec::new();
        if let Some(session) = &mut self.session {
            for update in updates {
                session.broadcast(Msg::Update(update));
            }
            for event in session.poll() {
                match event {
                    NetEvent::Msg(Msg::Update(bytes)) => {
                        if let Err(e) = self.book.import(&bytes) {
                            self.notice = Some(tf("Could not merge a change: {e}", &[("e", &e)]));
                        }
                    }
                    NetEvent::Msg(Msg::Snapshot { book, chat }) => {
                        let _ = self.book.import(&book);
                        if self.chat.is_empty() {
                            self.chat = chat;
                        }
                    }
                    NetEvent::Msg(Msg::Chat(line)) => {
                        self.chat.push(line);
                        let focused = ctx.input(|i| i.viewport().focused) == Some(true);
                        if !focused && settings.message_sound {
                            crate::sound::bubble(settings.sound_volume);
                        }
                        if !self.shown.contains(&Side::Talk) || self.side_tab != SideTab::Chat {
                            self.unread += 1;
                        }
                    }
                    NetEvent::PeerJoined { peer, name, .. } => {
                        let snapshot =
                            Msg::Snapshot { book: self.book.snapshot(), chat: self.chat.clone() };
                        session.send_to(peer, snapshot);
                        // Tell the newcomer who everybody is.
                        session.send_to(
                            peer,
                            Msg::Profile {
                                peer: session.my_id,
                                name: settings.name.clone(),
                                color: settings.color,
                                avatar: settings.avatar.clone(),
                            },
                        );
                        for (id, other) in &session.peers {
                            if *id != peer {
                                session.send_to(
                                    peer,
                                    Msg::Profile {
                                        peer: *id,
                                        name: other.name.clone(),
                                        color: other.color,
                                        avatar: other.avatar.clone(),
                                    },
                                );
                            }
                        }
                        lines.push(tf("{name} joined", &[("name", &name)]));
                    }
                    NetEvent::Refused { version } => {
                        self.notice = Some(tf(
                            "Someone with Flyleaf {theirs} could not join. Everyone needs your version, {mine}.",
                            &[("theirs", &version), ("mine", &crate::net::VERSION)],
                        ));
                    }
                    NetEvent::Msg(Msg::Ended) => {
                        if !session.is_host {
                            self.session_over = Some(t("The host ended the session.").to_owned());
                        }
                    }
                    NetEvent::Failed(e) => {
                        if session.is_host {
                            ended = Some(e);
                        } else if self.session_over.is_none() {
                            self.session_over = Some(e);
                        }
                    }
                    _ => {}
                }
            }
            // Importing never produces outgoing updates, but taking the
            // snapshot above may have flushed a pending local edit.
            for update in self.book.take_outbox() {
                session.broadcast(Msg::Update(update));
            }
            // Announce ourselves once, and again whenever name, colour or
            // picture change in Settings.
            let mut hasher = blake3::Hasher::new();
            hasher.update(settings.name.as_bytes());
            hasher.update(&settings.color);
            hasher.update(&settings.avatar);
            let sig = hasher.finalize();
            if self.profile_sig != Some(sig) {
                session.broadcast(Msg::Profile {
                    peer: session.my_id,
                    name: settings.name.clone(),
                    color: settings.color,
                    avatar: settings.avatar.clone(),
                });
                self.profile_sig = Some(sig);
            }
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        for line in lines {
            self.system_line(line);
        }
        if let Some(reason) = ended {
            self.session = None;
            self.profile_sig = None;
            self.system_line(tf("Session ended: {reason}", &[("reason", &reason)]));
            self.notice = Some(tf("Session ended: {reason}", &[("reason", &reason)]));
        }
    }

    fn send_presence(&mut self, ctx: &egui::Context, settings: &Settings, cursor: Option<Pos2>) {
        let Some(session) = &self.session else { return };
        // Unfinished strokes and drags, so others see them as they happen.
        let draft = self.canvas.draft();
        if draft != self.sent_draft {
            if self.last_draft.elapsed() > Duration::from_millis(40) {
                session.broadcast(Msg::Draft {
                    peer: session.my_id,
                    page: self.page.clone().unwrap_or_default(),
                    els: draft.iter().map(ElementWire::from).collect(),
                });
                self.sent_draft = draft;
                self.last_draft = Instant::now();
            } else {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        let since = self.last_presence.elapsed();
        let moved = cursor != self.sent_cursor;
        if (moved && since > Duration::from_millis(60)) || since > Duration::from_secs(2) {
            let at = cursor.or(self.sent_cursor).unwrap_or(Pos2::ZERO);
            session.broadcast(Msg::Presence {
                peer: session.my_id,
                name: settings.name.clone(),
                color: settings.color,
                page: self.page.clone().unwrap_or_default(),
                x: at.x,
                y: at.y,
                visible: cursor.is_some(),
            });
            self.sent_cursor = cursor;
            self.last_presence = Instant::now();
        }
    }

    pub fn start_sharing(&mut self, ctx: &egui::Context, password: String) {
        self.session = Some(Session::host(ctx, password));
        self.profile_sig = None;
        self.system_line(t("You started sharing this book").to_owned());
    }

    pub fn stop_sharing(&mut self) {
        if self.session.take().is_some() {
            self.system_line(t("Session closed").to_owned());
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, settings: &mut Settings) -> EditorOut {
        let mut out = EditorOut::default();
        let ctx = ui.ctx().clone();

        // Keep the selected page valid: it may have been deleted remotely.
        let outline = self.book.outline();
        let exists = |id: &String| outline.iter().any(|c| c.pages.iter().any(|p| &p.id == id));
        if !self.page.as_ref().is_some_and(exists) {
            self.page =
                outline.iter().flat_map(|c| c.pages.iter()).next().map(|p| p.id.clone());
        }

        // Not while a dialog is open: the page may only be a preview then.
        if self.canvas.keys_enabled && self.page.as_ref() != self.recent.first() {
            if let Some(page) = self.page.clone() {
                self.recent.retain(|id| id != &page);
                self.recent.insert(0, page);
            }
        }

        self.take_pictures();
        if self.comments_rev != self.book.rev {
            self.comments = self.book.comments();
            self.comments_rev = self.book.rev;
        }

        if std::mem::take(&mut self.open_comments) {
            self.side_tab = SideTab::Comments;
            settings.chat_open = true;
            out.settings_changed = true;
            self.bring_forward(Side::Talk);
        }
        self.choose_sides(ui.available_width(), settings);

        self.title_bar(ui, settings, &mut out);
        self.tool_bar(ui, settings, &mut out);
        self.status_bar(ui);
        if self.shown.contains(&Side::Outline) {
            self.outline_panel(ui, &outline, &mut out);
        }
        if self.shown.contains(&Side::Palette) {
            self.palette_panel(ui, settings, &mut out);
        }
        if self.shown.contains(&Side::Talk) {
            if self.side_tab == SideTab::Chat {
                self.unread = 0;
            }
            self.chat_panel(ui, settings, &mut out);
        }

        let mut cursor = None;
        CentralPanel::no_frame().show(ui, |ui| match self.page.clone() {
            Some(page) => {
                // Remote cursors glide to their latest reported position
                // instead of jumping between network updates.
                let dt = ui.ctx().input(|i| i.stable_dt).min(0.1);
                let ease = 1.0 - (-dt * 16.0).exp();
                let mut cursors = Vec::new();
                let mut drafts = Vec::new();
                let mut moving = false;
                if let Some(session) = &self.session {
                    self.shown_cursors.retain(|id, _| session.peers.contains_key(id));
                    for (id, peer) in &session.peers {
                        if peer.draft_page == page && settings.show_drafts {
                            drafts.extend(peer.draft.iter().filter_map(|d| d.to_element()));
                        }
                        if !settings.show_cursors || !peer.visible || peer.page != page {
                            self.shown_cursors.remove(id);
                            continue;
                        }
                        let target = Pos2::new(peer.x, peer.y);
                        let shown = self.shown_cursors.entry(*id).or_insert(target);
                        let gap = target - *shown;
                        if gap.length() * self.canvas.zoom > 0.5 {
                            *shown += gap * ease;
                            moving = true;
                        } else {
                            *shown = target;
                        }
                        cursors.push(RemoteCursor {
                            name: peer.name.clone(),
                            color: rgb3(peer.color),
                            pos: *shown,
                        });
                    }
                }
                if moving {
                    ui.ctx().request_repaint();
                }
                self.canvas.font = settings.text_size.clamp(10.0, 48.0);
                if self.canvas.keymap != settings.keymap {
                    self.canvas.keymap = settings.keymap.clone();
                }
                self.canvas.layout = settings.keyboard_layout();
                self.canvas.wheel_zooms = settings.wheel_zooms;
                self.canvas.pen_pressure = settings.pen_pressure;
                self.canvas.double_click_text = settings.double_click_text;
                cursor = self.canvas.show(
                    ui,
                    &mut self.book,
                    &page,
                    settings.show_grid,
                    settings.show_minimap,
                    &cursors,
                    &drafts,
                );
                if let Some(e) = self.canvas.paste_error.take() {
                    self.notice = Some(e);
                }
            }
            None => {
                let p = pal(ui);
                ui.painter().rect_filled(ui.max_rect(), 0, p.canvas);
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(t("This book has no pages yet. Add one with the + beside a section."))
                            .color(p.text_weak),
                    );
                });
            }
        });
        // Clicking it again brings its settings back.
        if self.canvas.selection.len() != 1 || self.settings_closed.as_ref() != self.canvas.selection.first() {
            self.settings_closed = None;
        }
        if self.page.is_some() && self.canvas.keys_enabled {
            self.element_settings(&ctx);
        }
        self.palette_dragging(&ctx);
        self.send_presence(&ctx, settings, cursor);
        out
    }

    fn is_on(&self, side: Side, settings: &Settings) -> bool {
        match side {
            Side::Outline => settings.show_outline,
            Side::Palette => settings.show_widgets,
            // Chat needs somebody to talk to; comments belong to the book.
            Side::Talk => settings.chat_open && (self.session.is_some() || self.side_tab == SideTab::Comments),
        }
    }

    /// Which of the open panels are shown: those opened last, as long as the
    /// page keeps enough room. The others return when the window grows.
    fn choose_sides(&mut self, width: f32, settings: &Settings) {
        let mut left = width - PAGE_WIDTH;
        let mut shown = Vec::new();
        for (i, &side) in self.side_order.iter().enumerate() {
            if !self.is_on(side, settings) {
                continue;
            }
            // One that was dragged wider can be narrowed again.
            let needs = self.side_widths[side as usize].min([210.0, 176.0, 260.0][side as usize]);
            if needs <= left || (i == 0 && self.side_wanted) {
                left -= needs;
                shown.push(side);
            }
        }
        self.shown = shown;
    }

    /// How wide a panel can get with the page and the panels in `after`, which
    /// are not drawn yet, beside it.
    fn widest(&self, ui: &Ui, after: &[Side]) -> f32 {
        let after = after.iter().filter(|side| self.shown.contains(side));
        ui.available_width() - PAGE_WIDTH - after.map(|side| self.side_widths[*side as usize]).sum::<f32>()
    }

    fn bring_forward(&mut self, side: Side) {
        self.side_order.retain(|other| *other != side);
        self.side_order.insert(0, side);
        self.side_wanted = true;
    }

    /// Show a panel, or hide it if it can be seen. One that is open but had to
    /// give way is brought back.
    fn toggle_side(&mut self, side: Side, settings: &mut Settings) {
        let show = !self.shown.contains(&side);
        match side {
            Side::Outline => settings.show_outline = show,
            Side::Palette => settings.show_widgets = show,
            Side::Talk => settings.chat_open = show,
        }
        if show {
            self.bring_forward(side);
        }
    }

    /// Carry a widget from the palette to the page and drop it there.
    fn palette_dragging(&mut self, ctx: &egui::Context) {
        let Some(tool) = self.palette_drag else { return };
        let (pos, down) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
        let Some(pos) = pos else {
            self.palette_drag = None;
            return;
        };
        if !down {
            self.palette_drag = None;
            if let Some(page) = self.page.clone() {
                if !self.canvas.drop_widget(&mut self.book, &page, tool, pos) {
                    // Let go somewhere else: keep it as the active tool instead.
                    self.canvas.tool = tool;
                }
            }
            return;
        }
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("palette-ghost"));
        let mut painter = ctx.layer_painter(layer);
        painter.set_opacity(0.75);
        let over_page = self.canvas.screen_rect().contains(pos);
        let size = if over_page { self.canvas.drop_size(tool) } else { vec2(90.0, 44.0) };
        let area = egui::Rect::from_center_size(pos, size);
        widget_preview(&painter, area, tool, theme::pal_ctx(ctx));
        ctx.set_cursor_icon(if over_page { egui::CursorIcon::Grabbing } else { egui::CursorIcon::NoDrop });
        ctx.request_repaint();
    }

    // -------------------------------------------------------- widget palette

    fn palette_panel(&mut self, ui: &mut Ui, settings: &mut Settings, out: &mut EditorOut) {
        let p = pal(ui);
        let frame = Frame::new().fill(p.panel);
        Panel::left("ed-palette").exact_size(176.0).resizable(false).frame(frame).show(ui, |ui| {
            Panel::top("palette-head")
                .exact_size(26.0)
                .frame(Frame::NONE)
                .show_separator_line(false)
                .show(ui, |ui| {
                    theme::command_band(ui);
                    ui.horizontal_centered(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new(t("Widgets")).size(12.5).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(6.0);
                            if ui.small_button(t("Hide")).clicked() {
                                settings.show_widgets = false;
                                out.settings_changed = true;
                            }
                        });
                    });
                });

            CentralPanel::default().frame(Frame::new().inner_margin(Margin::same(6))).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    let cell = vec2(((ui.available_width() - 4.0) / 2.0).floor(), 62.0);
                    ui.horizontal_wrapped(|ui| {
                        for tool in Tool::WIDGETS {
                            let (rect, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
                            let active = self.canvas.tool == tool;
                            if active {
                                ui.painter().rect(
                                    rect,
                                    3,
                                    p.sel_bg,
                                    Stroke::new(1.0, p.sel_border),
                                    egui::StrokeKind::Inside,
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(rect, 3, p.hover_bg);
                            }
                            let sample = egui::Rect::from_min_max(
                                rect.min + vec2(6.0, 5.0),
                                rect.max - vec2(6.0, 19.0),
                            );
                            widget_preview(ui.painter(), sample, tool, p);
                            ui.painter().text(
                                egui::pos2(rect.center().x, rect.bottom() - 9.0),
                                egui::Align2::CENTER_CENTER,
                                tool.name(),
                                theme::font(11.0),
                                p.text,
                            );
                            if resp.drag_started() {
                                self.palette_drag = Some(tool);
                            } else if resp.clicked() {
                                self.canvas.tool = tool;
                            }
                            resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(
                                t("Drag it onto the page, or click it and then click on the page."),
                            );
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            t("Widgets dropped in a window, panel or tabs stay inside it. \
                             Hold Alt while dragging to pull one out."),
                        )
                        .size(11.0)
                        .color(p.text_weak),
                    );
                });
            });
        });
    }

    /// The settings of the selected widget or grid, right beside it.
    fn element_settings(&mut self, ctx: &egui::Context) {
        const WIDTH: f32 = 196.0;
        let Some((el, spot)) = self.canvas.settings_of().map(|(el, spot)| (el.clone(), spot)) else { return };
        if self.settings_closed.as_ref() == Some(&el.id) {
            return;
        }
        let Some(page) = self.page.clone() else { return };
        let room = self.canvas.screen_rect().shrink(8.0);
        if !room.intersects(spot) {
            return;
        }
        let outer = WIDTH + 22.0;
        let x = if spot.right() + 14.0 + outer <= room.right() {
            spot.right() + 14.0
        } else if spot.left() - 14.0 - outer >= room.left() {
            spot.left() - 14.0 - outer
        } else {
            room.right() - outer
        };
        let item = |el: &Element| {
            let icon = Tool::ALL.into_iter().chain(Tool::WIDGETS).find(|tool| tool.kind() == Some(el.kind));
            let icon = match el.kind {
                Kind::Text => icons::TEXT_T,
                Kind::Stroke => icons::SCRIBBLE,
                Kind::Image => icons::IMAGE,
                _ => icon.map_or(icons::SHAPES, Tool::icon),
            };
            let text = el.text.lines().next().unwrap_or("").trim();
            format!("{icon}  {}", if text.is_empty() { t(el.kind.label()) } else { text })
        };
        let container = self.canvas.container_of(&el).filter(|c| c.kind.is_container());
        let container = container.map(|c| (c.id.clone(), tf("In: {name}", &[("name", &item(c))])));
        let board = |inner: &Element| {
            let cell = el.grid.cell_at(el.rect(), inner.rect().center()).filter(|_| el.kind == Kind::Grid);
            cell.map(|cell| format!("{}  ", crate::grid::cell_name(cell))).unwrap_or_default()
        };
        // A drawing has many strokes: they say nothing in a list.
        let contents: Vec<(String, String)> = self
            .canvas
            .contents_of(&el.id)
            .into_iter()
            .filter(|inner| inner.kind != Kind::Stroke)
            .map(|inner| (inner.id.clone(), board(inner) + &item(inner)))
            .collect();
        let mut edited = el.clone();
        let mut pick = None;
        let mut close = false;
        egui::Area::new(egui::Id::unique("element-settings"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(x, spot.top()))
            .constrain_to(room)
            .show(ctx, |ui| {
                let p = pal(ui);
                let frame = Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(8)
                    .inner_margin(Margin::same(10));
                frame.show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(el.kind.label())).size(13.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(icons::X).on_hover_text(t("Hide until you click it again")).clicked() {
                                close = true;
                            }
                        });
                    });
                    if let Some((id, name)) = &container {
                        if ui.add(egui::Button::new(RichText::new(name).size(12.0)).truncate()).clicked() {
                            pick = Some(id.clone());
                        }
                    }
                    widget_settings(ui, &mut edited);
                    if !contents.is_empty() {
                        ui.separator();
                        ui.label(RichText::new(t("Inside it")).size(11.5).color(p.text_weak));
                        ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (id, name) in &contents {
                                if theme::list_row(ui, name, false, 0.0, false).clicked() {
                                    pick = Some(id.clone());
                                }
                            }
                        });
                    }
                });
            });
        if edited != el {
            self.canvas.update_element(&mut self.book, &page, &edited);
        }
        if let Some(id) = pick {
            self.canvas.selection = vec![id];
        }
        if close {
            self.settings_closed = Some(el.id);
        }
    }

    // ------------------------------------------------------------ title bar

    fn title_bar(&mut self, ui: &mut Ui, settings: &mut Settings, out: &mut EditorOut) {
        let p = pal(ui);
        let talk = self.shown.contains(&Side::Talk);
        let open_comments =
            self.comments.iter().filter(|c| !c.resolved && Some(&c.target) == self.page.as_ref()).count();
        let share = match &self.session {
            Some(s) if s.is_host => t("Sharing…"),
            Some(_) => t("Connected"),
            None => t("Share"),
        };
        let item = |command, icon, name: &str, tip| BarItem {
            command,
            icon,
            name: name.to_owned(),
            count: 0,
            tip,
            selected: false,
        };
        // From the right end of the bar to the left.
        let mut items = vec![
            item(Command::Settings, icons::GEAR, t("Settings"), t("Settings")),
            BarItem {
                count: open_comments,
                selected: talk && self.side_tab == SideTab::Comments,
                ..item(Command::Comments, icons::NOTE_PENCIL, t("Comments"), t("Comments kept with this page"))
            },
            BarItem {
                selected: self.session.is_some(),
                ..item(Command::Share, icons::SHARE_NETWORK, share, t("Invite others to work on this book with you"))
            },
            item(Command::AskClaude, icons::SPARKLE, t("Ask Claude"), t("Let Claude look at this book, and ask it about it")),
            item(
                Command::Versions,
                icons::CLOCK_COUNTER_CLOCKWISE,
                t("Versions"),
                t("Save and restore versions of this book"),
            ),
            item(Command::CloseBook, icons::CARET_LEFT, t("Books"), t("Back to your books")),
        ];
        // Gives way in this order.
        let mut order = vec![0, 4, 3, 1, 2, 5];
        if self.session.is_some() {
            items.push(BarItem {
                count: self.unread,
                selected: talk && self.side_tab == SideTab::Chat,
                ..item(Command::Chat, icons::CHAT_CIRCLE_TEXT, t("Chat"), t("Talk with the people in this session"))
            });
            order.push(6);
        }

        let title = self.book.title();
        let gap = ui.spacing().item_spacing.x;
        let room = ui.available_width();
        // Faces of the others; the rest of them become a number.
        let faces = if room > 1000.0 { 8 } else if room > 700.0 { 4 } else { 1 };
        let people = self.session.as_ref().map_or(0, |s| s.peers.len());
        let mut fixed = 60.0 + 5.0 * gap; // margins, the book's icon and the separator
        fixed += theme::text_width(ui, &title, 15.0).min(130.0);
        fixed += 2.0 * (theme::bar_button_width(ui, icons::ARROW_U_UP_LEFT) + gap);
        if self.session.is_some() {
            fixed += 7.0 + gap + (people.min(faces) + 1) as f32 * (26.0 + gap) + if people > faces { 30.0 } else { 0.0 };
        }
        let parts: Vec<Part> = items
            .iter()
            .map(|item| Part {
                full: theme::bar_button_width(ui, &item.label(Show::Full)),
                small: theme::bar_button_width(ui, &item.label(Show::Small)),
                menu: item.command != Command::CloseBook,
            })
            .collect();
        let show = fit(&parts, &order, gap, theme::bar_button_width(ui, icons::DOTS_THREE), room - fixed);

        let mut clicked = None;
        let mut visit = None;
        let button = |ui: &mut Ui, i: usize| {
            let item: &BarItem = &items[i];
            if show[i] == Show::Menu {
                return false;
            }
            theme::button_ex(ui, &item.label(show[i]), item.selected, vec2(0.0, 24.0)).on_hover_text(item.tip).clicked()
        };
        Panel::top("ed-title").exact_size(38.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                theme::title_band(ui);
                ui.horizontal_centered(|ui| {
                    ui.add_space(8.0);
                    if button(ui, 5) {
                        clicked = Some(items[5].command);
                    }
                    ui.add_space(8.0);
                    let icon = self.book.icon();
                    let picture = self.avatars.get(ui.ctx(), &icon);
                    let (spot, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    theme::paint_book_icon(ui, spot, picture.as_ref(), p.title_text);
                    let resp = resp.on_hover_text(t("Choose an icon for this book"));
                    if resp.clicked() {
                        clicked = Some(Command::BookIcon);
                    }
                    resp.context_menu(|ui| {
                        if ui.button(t("Choose icon…")).clicked() {
                            ui.close();
                            clicked = Some(Command::BookIcon);
                        }
                        if !icon.is_empty() && ui.button(t("Remove icon")).clicked() {
                            ui.close();
                            self.book.set_icon(Vec::new());
                        }
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(8.0);
                        if show.contains(&Show::Menu) {
                            let more = theme::bar_button(ui, icons::DOTS_THREE).on_hover_text(t("More"));
                            egui::Popup::menu(&more).show(|ui| {
                                for (item, _) in items.iter().zip(&show).filter(|(_, show)| **show == Show::Menu) {
                                    if ui.button(item.label(Show::Full)).clicked() {
                                        clicked = Some(item.command);
                                    }
                                }
                            });
                        }
                        for i in [0, 6, 1, 2, 3, 4] {
                            if i < items.len() && button(ui, i) {
                                clicked = Some(items[i].command);
                            }
                        }
                        theme::bar_separator(ui);
                        let redo = ui
                            .add_enabled_ui(self.book.can_redo(), |ui| {
                                theme::bar_button(ui, icons::ARROW_U_UP_RIGHT).on_hover_text(t("Redo"))
                            })
                            .inner;
                        if redo.clicked() {
                            clicked = Some(Command::Redo);
                        }
                        let undo = ui
                            .add_enabled_ui(self.book.can_undo(), |ui| {
                                theme::bar_button(ui, icons::ARROW_U_UP_LEFT).on_hover_text(t("Undo"))
                            })
                            .inner;
                        if undo.clicked() {
                            clicked = Some(Command::Undo);
                        }
                        if let Some(session) = &self.session {
                            theme::bar_separator(ui);
                            if people > faces {
                                let names: Vec<&str> =
                                    session.peers.values().skip(faces).map(|peer| peer.name.as_str()).collect();
                                let rest = RichText::new(format!("+{}", people - faces)).color(p.title_text);
                                let rest = ui.add(Label::new(rest).sense(Sense::click())).on_hover_text(names.join("\n"));
                                egui::Popup::menu(&rest).show(|ui| {
                                    for (id, peer) in session.peers.iter().skip(faces) {
                                        let label = tf("Go to {name}'s cursor", &[("name", &peer.name)]);
                                        if ui.button(label).clicked() {
                                            visit = Some(*id);
                                        }
                                    }
                                });
                            }
                            for (id, peer) in session.peers.iter().take(faces) {
                                let pic = self.avatars.get(ui.ctx(), &peer.avatar);
                                let color = rgb3(peer.color);
                                let face = theme::avatar(ui, 26.0, &peer.name, color, pic.as_ref(), &peer.name);
                                if wants_to_go(&face.interact(Sense::click()), &peer.name) {
                                    visit = Some(*id);
                                }
                            }
                            let pic = self.avatars.get(ui.ctx(), &settings.avatar);
                            let me = settings.color32();
                            theme::avatar(ui, 26.0, &settings.name, me, pic.as_ref(), t("You"));
                        }
                        // The title gets what is left, and is cut short to fit.
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let text = RichText::new(title.as_str()).size(15.0).strong().color(p.title_text);
                            let label = Label::new(text).truncate().sense(Sense::click());
                            if ui.add(label).on_hover_text(t("Click to rename this book")).clicked() {
                                clicked = Some(Command::RenameBook);
                            }
                        });
                    });
                });
            },
        );
        if let Some(command) = clicked {
            let ctx = ui.ctx().clone();
            self.run(&ctx, command, settings, out);
        }
        if let Some(person) = visit {
            self.go_to_person(person);
        }
    }

    // ------------------------------------------------------------- tool bar

    /// The Line or the Fill button, and the palette it opens.
    fn color_menu(
        &mut self,
        ui: &mut Ui,
        settings: &mut Settings,
        out: &mut EditorOut,
        fill: bool,
        shown: &ShownStyle,
        small: bool,
    ) {
        let p = pal(ui);
        let page = self.page.clone();
        let current = if fill { shown.fill } else { Some(shown.line) };
        let sample = |c: Color32| adapt(fill_ink(c, fill && shown.see_through && shown.can_see_through), p.dark);
        let (icon, name, tip) = if fill {
            (icons::DROP, t("Fill"), t("Colour of the paint bucket, or of the selected shape"))
        } else {
            (icons::PENCIL_LINE, t("Line"), t("Line colour"))
        };
        let swatch_tip = if fill { t("Fill colour") } else { tip };
        let popup_id = ui.scope_id().with(("colours", fill));
        let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let label = color_label(icon, name, small);
        let button = theme::color_button(ui, &label, current.map(sample), open).on_hover_text(tip);

        let mut style = None;
        let popup = egui::Popup::from_toggle_button_response(&button)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
                let mut pick = |ui: &mut Ui, color: Option<Color32>, tip: &str| {
                    let selected = match (color, current) {
                        (Some(a), Some(b)) => same_color(a, b),
                        (None, None) => true,
                        _ => false,
                    };
                    if theme::swatch(ui, color.map(sample), selected, tip).clicked() {
                        style = Some(if fill { Style::Fill(color) } else { Style::Line(color.unwrap_or_default()) });
                        ui.close();
                    }
                };
                let mut none = false;
                if fill {
                    ui.horizontal(|ui| {
                        pick(ui, None, t("No fill"));
                        let words = egui::Label::new(t("No fill")).selectable(false).sense(egui::Sense::click());
                        none = ui.add(words).clicked();
                    });
                }
                for row in COLORS {
                    ui.horizontal(|ui| {
                        for c in row {
                            pick(ui, Some(hex(c)), swatch_tip);
                        }
                    });
                }
                if !settings.recent_colors.is_empty() {
                    ui.label(RichText::new(t("Recent")).size(11.5).color(p.text_weak));
                    ui.horizontal(|ui| {
                        for c in &settings.recent_colors {
                            pick(ui, Some(rgb3(*c)), swatch_tip);
                        }
                    });
                }
                if none {
                    style = Some(Style::Fill(None));
                    ui.close();
                }
                if fill {
                    ui.separator();
                    ui.add_enabled_ui(shown.fill.is_some() && shown.can_see_through, |ui| {
                        ui.horizontal(|ui| {
                            let mut see_through = shown.see_through && shown.can_see_through;
                            let before = see_through;
                            theme::radio(ui, &mut see_through, false, t("Solid"));
                            theme::radio(ui, &mut see_through, true, t("See-through"));
                            if see_through != before {
                                style = Some(Style::SeeThrough(see_through));
                            }
                        });
                    });
                }
                ui.separator();
                let mixing = self.mixing.as_ref().is_some_and(|m| m.fill == fill);
                let label = format!("{} {}", icons::PALETTE, t("Custom colour"));
                if theme::button_ex(ui, &label, mixing, vec2(0.0, 24.0)).clicked() && !mixing {
                    let color = adapt(current.unwrap_or(hex(COLORS[1][5])), p.dark);
                    self.mixing = Some(Mixing { fill, color, pending: false, used: false });
                }
                if let Some(mixing) = self.mixing.as_mut().filter(|m| m.fill == fill) {
                    let opaque = egui::color_picker::Alpha::Opaque;
                    if egui::color_picker::color_picker_color32(ui, &mut mixing.color, opaque) {
                        mixing.pending = true;
                    }
                    // Only once let go of: every change is sent to everyone
                    // in the session.
                    if mixing.pending && !ui.input(|i| i.pointer.any_down()) {
                        mixing.pending = false;
                        mixing.used = true;
                        let color = adapt(mixing.color, p.dark);
                        style = Some(if fill { Style::Fill(Some(color)) } else { Style::Line(color) });
                    }
                }
            });

        if let Some(popup) = &popup {
            // Starting to draw closes the palette too, not only a click.
            let area = popup.response.rect.union(button.rect);
            let beside = ui.input(|i| {
                i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !area.contains(at))
            });
            if beside {
                egui::Popup::close_id(ui.ctx(), popup_id);
            }
        } else if let Some(mixed) = self.mixing.take_if(|m| m.fill == fill) {
            if mixed.used {
                let color = adapt(mixed.color, p.dark);
                let [r, g, b, _] = color.to_array();
                let recent = &mut settings.recent_colors;
                recent.retain(|c| !same_color(rgb3(*c), color));
                if !COLORS.iter().flatten().any(|c| same_color(hex(*c), color)) {
                    recent.insert(0, [r, g, b]);
                }
                recent.truncate(RECENT_COLORS);
                out.settings_changed = true;
            }
        }
        if let Some(style) = style {
            self.canvas.set_style(&mut self.book, page.as_deref(), style);
            // With nothing to colour yet, the next click says what to fill.
            if fill && !shown.fills_selection {
                self.canvas.tool = Tool::Fill;
            }
        }
    }

    /// How much of the tool bar has to be folded up to fit into `room`, from 0
    /// for nothing to 7 for everything that can be.
    fn tool_bar_level(&self, ui: &Ui, room: f32) -> u8 {
        const TOOL: f32 = 32.0;
        const LINE: f32 = 9.0;
        let button = |label: &str| theme::bar_button_width(ui, label) + 2.0;
        let colors = |small| {
            theme::color_button_width(ui, &color_label(icons::PENCIL_LINE, t("Line"), small))
                + theme::color_button_width(ui, &color_label(icons::DROP, t("Fill"), small))
                + 8.0
        };
        let widgets = format!("{} {}", icons::SQUARES_FOUR, t("Widgets"));
        let folded = button(&folded_label(icons::RECTANGLE));
        let zoom = theme::bar_button_width(ui, icons::MAGNIFYING_GLASS_PLUS) + 4.0;
        let width = |level: u8| {
            // The margins, the outline's button and the five basic tools.
            let mut width = 20.0 + 6.0 * TOOL + 5.0 * LINE;
            width += if level < 5 { Tool::SHAPES.len() as f32 * TOOL } else { folded };
            if level < 7 {
                width += TOOL + LINE + button(if level < 1 { &widgets } else { icons::SQUARES_FOUR });
            }
            width += colors(level >= 2);
            width += if level < 3 { WIDTHS.len() as f32 * TOOL } else { folded };
            if level < 6 {
                width += 24.0 + 56.0;
            }
            if level < 4 {
                width += 2.0 * zoom;
            }
            width
        };
        (0..7).find(|level| width(*level) <= room).unwrap_or(7)
    }

    fn tool_bar(&mut self, ui: &mut Ui, settings: &mut Settings, out: &mut EditorOut) {
        let page = self.page.clone();
        let level = self.tool_bar_level(ui, ui.available_width());
        let mut clicked = None;
        Panel::top("ed-tools").exact_size(38.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                theme::command_band(ui);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_space(8.0);
                    let outline = self.shown.contains(&Side::Outline);
                    let tip = t("Show or hide the contents");
                    if theme::icon_tool_button(ui, 30.0, outline, tip, icons::SIDEBAR_SIMPLE, None).clicked() {
                        clicked = Some(Command::Outline);
                    }
                    let groups: [&[Tool]; 2] = [&Tool::BASIC, if level < 5 { &Tool::SHAPES } else { &[] }];
                    for group in groups {
                        theme::bar_separator(ui);
                        for &tool in group {
                            let selected = self.canvas.tool == tool;
                            let key = settings.key_label(crate::keys::Action::Tool(tool));
                            let key = key.as_deref();
                            if theme::icon_tool_button(ui, 30.0, selected, &tool.tip(key), tool.icon(), key)
                                .clicked()
                            {
                                self.canvas.tool = tool;
                            }
                        }
                    }
                    if level >= 5 {
                        // One button for all shapes, showing the one in use.
                        let current = Tool::SHAPES.into_iter().find(|tool| *tool == self.canvas.tool);
                        let label = folded_label(current.unwrap_or(Tool::Rect).icon());
                        let button = theme::button_ex(ui, &label, current.is_some(), vec2(0.0, 24.0))
                            .on_hover_text(t("Shapes and lines"));
                        egui::Popup::menu(&button).show(|ui| {
                            for tool in Tool::SHAPES {
                                let action = crate::keys::Action::Tool(tool);
                                let entry = egui::Button::new(format!("{}  {}", tool.icon(), action.name()))
                                    .selected(self.canvas.tool == tool)
                                    .shortcut_text(settings.key_label(action).unwrap_or_default());
                                if ui.add(entry).clicked() {
                                    self.canvas.tool = tool;
                                }
                            }
                            if level >= 7 {
                                ui.separator();
                                if ui.button(format!("{}  {}", icons::IMAGE, t("Insert a picture"))).clicked() {
                                    clicked = Some(Command::InsertPicture);
                                }
                                if ui.button(format!("{}  {}", icons::SQUARES_FOUR, t("Widgets"))).clicked() {
                                    clicked = Some(Command::Widgets);
                                }
                            }
                        });
                    }
                    if level < 7 {
                        if theme::icon_tool_button(ui, 30.0, false, t("Insert a picture"), icons::IMAGE, None).clicked()
                        {
                            clicked = Some(Command::InsertPicture);
                        }
                        theme::bar_separator(ui);
                        let label = if level < 1 {
                            format!("{} {}", icons::SQUARES_FOUR, t("Widgets"))
                        } else {
                            icons::SQUARES_FOUR.to_owned()
                        };
                        if theme::button_ex(ui, &label, self.shown.contains(&Side::Palette), vec2(0.0, 24.0))
                            .on_hover_text(t("Show or hide the palette of interface widgets"))
                            .clicked()
                        {
                            clicked = Some(Command::Widgets);
                        }
                    }

                    theme::bar_separator(ui);
                    let shown = self.canvas.shown_style();
                    self.color_menu(ui, settings, out, false, &shown, level >= 2);
                    ui.add_space(4.0);
                    self.color_menu(ui, settings, out, true, &shown, level >= 2);
                    theme::bar_separator(ui);
                    let mut thickness = None;
                    let mut widths = |ui: &mut Ui| {
                        for (i, w) in WIDTHS.into_iter().enumerate() {
                            let selected = shown.width == w;
                            let icon = |painter: &egui::Painter, rect: egui::Rect, color: Color32| {
                                painter.line_segment(
                                    [rect.left_center(), rect.right_center()],
                                    Stroke::new(1.0 + i as f32 * 1.5, color),
                                );
                            };
                            if theme::tool_button(ui, 30.0, selected, t("Line thickness"), icon).clicked() {
                                thickness = Some(w);
                            }
                        }
                    };
                    if level < 3 {
                        widths(ui);
                    } else {
                        let button =
                            theme::bar_button(ui, &folded_label(icons::EQUALS)).on_hover_text(t("Line thickness"));
                        egui::Popup::menu(&button).show(|ui| {
                            ui.horizontal(|ui| widths(ui));
                        });
                    }
                    if let Some(w) = thickness {
                        self.canvas.set_style(&mut self.book, page.as_deref(), Style::Width(w));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_space(8.0);
                        if level < 4
                            && theme::bar_button(ui, icons::MAGNIFYING_GLASS_PLUS).on_hover_text(t("Zoom in")).clicked()
                        {
                            clicked = Some(Command::ZoomIn);
                        }
                        let percent = format!("{:.0}%", self.canvas.zoom * 100.0);
                        if level < 6
                            && theme::button_ex(ui, &percent, false, vec2(52.0, 24.0))
                                .on_hover_text(t("Reset the view"))
                                .clicked()
                        {
                            clicked = Some(Command::ResetView);
                        }
                        if level < 4
                            && theme::bar_button(ui, icons::MAGNIFYING_GLASS_MINUS).on_hover_text(t("Zoom out")).clicked()
                        {
                            clicked = Some(Command::ZoomOut);
                        }
                    });
                });
            },
        );
        if let Some(command) = clicked {
            let ctx = ui.ctx().clone();
            self.run(&ctx, command, settings, out);
        }
    }

    /// Use the pictures that were chosen in a file picker.
    fn take_pictures(&mut self) {
        match self.icon_picker.take() {
            Some(Ok(png)) => self.book.set_icon(png),
            Some(Err(e)) => self.notice = Some(tf("That picture could not be used: {e}", &[("e", &e)])),
            None => {}
        }
        // Onto the page shown now, which may be another one than when the
        // picker was opened. Without any page the picture waits for one.
        let Some(page) = self.page.clone() else { return };
        let Some(file) = self.image_picker.take() else { return };
        let result = file.map_err(anyhow::Error::from).and_then(|bytes| {
            let at = self.canvas.view_center();
            self.canvas.insert_image(&mut self.book, &page, bytes, at)
        });
        if let Err(e) = result {
            self.notice = Some(tf("Could not insert that picture: {e}", &[("e", &e)]));
        }
    }

    // ----------------------------------------------------------- status bar

    fn status_bar(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        Panel::bottom("ed-status").exact_size(24.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, p.window);
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.max_rect().top() + 0.5,
                    Stroke::new(1.0, p.border_soft),
                );
                ui.horizontal_centered(|ui| {
                    ui.add_space(8.0);
                    let share = match &self.session {
                        Some(s) => {
                            let n = s.peers.len() + 1;
                            if n == 1 {
                                tf("{status} - 1 person", &[("status", &s.status)])
                            } else {
                                tf("{status} - {n} people", &[("status", &s.status), ("n", &n)])
                            }
                        }
                        None => t("Not shared").to_owned(),
                    };
                    // From the right, so that a long notice is cut short
                    // instead of running into the rest.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(8.0);
                        let saved = if self.book.dirty { t("Saving…") } else { t("All changes saved") };
                        ui.label(RichText::new(saved).size(12.0).color(p.text_weak));
                        let notice = self.notice.clone();
                        if notice.is_some() && ui.small_button(t("Dismiss")).clicked() {
                            self.notice = None;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Label::new(RichText::new(share).size(12.0).color(p.text_weak)).truncate());
                            if let Some(notice) = notice {
                                theme::bar_separator(ui);
                                let text = RichText::new(notice).size(12.0).color(p.text);
                                ui.add(Label::new(text).truncate());
                            }
                        });
                    });
                });
            },
        );
    }

    // -------------------------------------------------------------- outline

    fn outline_panel(
        &mut self,
        ui: &mut Ui,
        outline: &[crate::book::Chapter],
        out: &mut EditorOut,
    ) {
        let p = pal(ui);
        let mut action = None;
        let frame = Frame::new().fill(p.panel).inner_margin(Margin::same(4));
        let most = self.widest(ui, &[Side::Palette, Side::Talk]).clamp(150.0, 380.0);
        let panel = Panel::left("ed-outline")
            .default_size(210.0)
            .size_range(150.0..=most)
            .resizable(true)
            .frame(frame)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t("Contents")).size(12.0).color(p.text_weak));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(t("+ Section")).clicked() {
                            action = Some(OutlineAction::AddChapter(String::new()));
                        }
                        let keys = ui.ctx().format_shortcut(&commands::FIND_PLACE);
                        let tip = format!("{} ({keys})", t("Go to page"));
                        if ui.small_button(icons::MAGNIFYING_GLASS).on_hover_text(tip).clicked() {
                            out.find = true;
                        }
                    });
                });
                ui.add_space(4.0);
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    // Everything nested deeper than this is inside a closed section.
                    let mut closed_at: Option<usize> = None;
                    for chapter in outline {
                        if closed_at.is_some_and(|depth| chapter.depth > depth) {
                            continue;
                        }
                        closed_at = None;
                        let inset = chapter.depth as f32 * 14.0;
                        let open = !self.collapsed.contains(&chapter.id);
                        let label = format!("{}  {}", icons::FOLDER_SIMPLE, chapter.title);
                        let row = theme::list_row(ui, &label, false, 14.0 + inset, true);
                        let c = Pos2::new(row.rect.left() + 11.0 + inset, row.rect.center().y);
                        let tri = if open {
                            vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.5)]
                        } else {
                            vec![c + vec2(-2.5, -4.0), c + vec2(3.5, 0.0), c + vec2(-2.5, 4.0)]
                        };
                        ui.painter().add(Shape::convex_polygon(tri, p.text_weak, Stroke::NONE));
                        let (badge, comments_clicked) = self.comment_badge(ui, row.rect, &chapter.id);
                        if comments_clicked {
                            self.comment_section = Some(chapter.id.clone());
                            self.open_comments = true;
                        }
                        // Out of the way until the pointer comes, unless the
                        // section has nothing else to show.
                        if chapter.pages.is_empty() || ui.rect_contains_pointer(row.rect) {
                            let size = vec2(22.0, row.rect.height());
                            let area = egui::Rect::from_min_size(
                                Pos2::new(row.rect.right() - badge - size.x, row.rect.top()),
                                size,
                            );
                            let add = ui
                                .interact(area, ui.scope_id().with(("add", &chapter.id)), Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(t("Add page"));
                            let color = if add.hovered() { p.text } else { p.text_weak };
                            ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, icons::PLUS, theme::font(12.0), color);
                            if add.clicked() {
                                action = Some(OutlineAction::AddPage(chapter.id.clone()));
                            }
                        }
                        if row.double_clicked() {
                            out.dialog = Some(rename_section_dialog(chapter));
                        } else if row.clicked() {
                            if open {
                                self.collapsed.insert(chapter.id.clone());
                            } else {
                                self.collapsed.remove(&chapter.id);
                            }
                        }
                        row.context_menu(|ui| {
                            if ui.button(t("Add page")).clicked() {
                                action = Some(OutlineAction::AddPage(chapter.id.clone()));
                                ui.close();
                            }
                            if ui.button(t("Add subsection")).clicked() {
                                action = Some(OutlineAction::AddChapter(chapter.id.clone()));
                                ui.close();
                            }
                            if ui.button(t("Comments")).clicked() {
                                self.comment_section = Some(chapter.id.clone());
                                self.open_comments = true;
                                ui.close();
                            }
                            if ui.button(t("Rename…")).clicked() {
                                out.dialog = Some(rename_section_dialog(chapter));
                                ui.close();
                            }
                            if ui.button(t("Move up")).clicked() {
                                action = Some(OutlineAction::MoveChapter(chapter.id.clone(), -1));
                                ui.close();
                            }
                            if ui.button(t("Move down")).clicked() {
                                action = Some(OutlineAction::MoveChapter(chapter.id.clone(), 1));
                                ui.close();
                            }
                            ui.menu_button(t("Move into"), |ui| {
                                if !chapter.parent.is_empty() && ui.button(t("Top level")).clicked() {
                                    action = Some(OutlineAction::MoveChapterInto(chapter.id.clone(), String::new()));
                                    ui.close();
                                }
                                let own = branch(outline, &chapter.id);
                                for target in outline {
                                    if own.iter().any(|c| c.id == target.id) || target.id == chapter.parent {
                                        continue;
                                    }
                                    if ui.button(nested_name(target)).clicked() {
                                        action = Some(OutlineAction::MoveChapterInto(chapter.id.clone(), target.id.clone()));
                                        ui.close();
                                    }
                                }
                            });
                            ui.separator();
                            if ui.button(t("Delete section…")).clicked() {
                                out.dialog = Some(delete_section_dialog(outline, chapter));
                                ui.close();
                            }
                        });
                        if !open {
                            closed_at = Some(chapter.depth);
                            continue;
                        }
                        for page in &chapter.pages {
                            let selected = self.page.as_deref() == Some(page.id.as_str());
                            let label = format!("{}  {}", icons::FILE, page.title);
                            let row = theme::list_row(ui, &label, selected, 22.0 + inset, false);
                            // Who is on this page right now.
                            let (badge, comments_clicked) = self.comment_badge(ui, row.rect, &page.id);
                            if comments_clicked {
                                action = Some(OutlineAction::Select(page.id.clone()));
                                self.open_comments = true;
                            }
                            if let Some(session) = &self.session {
                                let mut x = row.rect.right() - 4.0 - badge;
                                for (id, peer) in session.peers.iter().filter(|(_, peer)| peer.page == page.id) {
                                    let at = Pos2::new(x - 18.0, row.rect.center().y - 9.0);
                                    let spot = egui::Rect::from_min_size(at, vec2(18.0, 18.0));
                                    let pic = self.avatars.get(ui.ctx(), &peer.avatar);
                                    theme::paint_avatar(ui, spot, &peer.name, rgb3(peer.color), pic.as_ref());
                                    let face = ui.interact(spot, ui.scope_id().with(("face", &page.id, id)), Sense::click());
                                    let face = face.on_hover_text(peer.name.as_str());
                                    // One click is still one on the page.
                                    if face.clicked() {
                                        action = Some(OutlineAction::Select(page.id.clone()));
                                    }
                                    if wants_to_go(&face, &peer.name) {
                                        action = Some(OutlineAction::Visit(*id));
                                    }
                                    x -= 20.0;
                                }
                            }
                            if row.double_clicked() {
                                out.dialog = Some(rename_page_dialog(page));
                            } else if row.clicked() {
                                action = Some(OutlineAction::Select(page.id.clone()));
                            }
                            row.context_menu(|ui| {
                                if ui.button(t("Rename…")).clicked() {
                                    out.dialog = Some(rename_page_dialog(page));
                                    ui.close();
                                }
                                if ui.button(t("Comments")).clicked() {
                                    action = Some(OutlineAction::Select(page.id.clone()));
                                    self.open_comments = true;
                                    ui.close();
                                }
                                if ui.button(t("Move up")).clicked() {
                                    action = Some(OutlineAction::MovePage(page.id.clone(), -1));
                                    ui.close();
                                }
                                if ui.button(t("Move down")).clicked() {
                                    action = Some(OutlineAction::MovePage(page.id.clone(), 1));
                                    ui.close();
                                }
                                ui.menu_button(t("Move to section"), |ui| {
                                    for target in outline.iter().filter(|c| c.id != chapter.id) {
                                        if ui.button(nested_name(target)).clicked() {
                                            action = Some(OutlineAction::MovePageTo(page.id.clone(), target.id.clone()));
                                            ui.close();
                                        }
                                    }
                                });
                                ui.separator();
                                if ui.button(t("Delete page…")).clicked() {
                                    out.dialog = Some(delete_page_dialog(page));
                                    ui.close();
                                }
                            });
                        }
                        ui.add_space(4.0);
                    }
                });
            });

        self.side_widths[Side::Outline as usize] = panel.response.rect.width();

        // Going to a page brings its own comments back into the panel.
        if matches!(action, Some(OutlineAction::Select(_))) {
            self.comment_section = None;
        }
        match action {
            Some(OutlineAction::AddChapter(parent)) => out.dialog = Some(new_section_dialog(outline, parent)),
            Some(OutlineAction::AddPage(chapter)) => out.dialog = Some(new_page_dialog(outline, chapter)),
            Some(OutlineAction::Select(page)) => self.page = Some(page),
            Some(OutlineAction::Visit(person)) => self.go_to_person(person),
            Some(OutlineAction::MovePage(page, delta)) => self.book.move_page(&page, delta),
            Some(OutlineAction::MovePageTo(page, chapter)) => self.book.move_page_to(&page, &chapter),
            Some(OutlineAction::MoveChapter(chapter, delta)) => self.book.move_chapter(&chapter, delta),
            Some(OutlineAction::MoveChapterInto(chapter, parent)) => {
                self.collapsed.remove(&parent);
                self.book.move_chapter_into(&chapter, &parent);
            }
            None => {}
        }
    }

    /// All pages for the finder: the ones looked at last come first, and the
    /// current one last, so that Enter alone goes back to the page before.
    pub fn page_entries(&self) -> Vec<Entry<String>> {
        let outline = self.book.outline();
        let mut entries = Vec::new();
        // The names of the sections around the current one.
        let mut trail: Vec<&str> = Vec::new();
        for section in &outline {
            trail.truncate(section.depth);
            trail.push(&section.title);
            for page in &section.pages {
                entries.push(Entry {
                    icon: icons::FILE,
                    name: page.title.clone(),
                    place: trail.join(" / "),
                    keys: String::new(),
                    value: page.id.clone(),
                });
            }
        }
        entries.sort_by_key(|entry| {
            if Some(&entry.value) == self.page.as_ref() {
                return (1, 0);
            }
            (0, self.recent.iter().position(|id| id == &entry.value).unwrap_or(usize::MAX))
        });
        entries
    }

    /// What is on screen, to come back to later.
    pub fn place(&self) -> Option<Left> {
        let Canvas { pan, zoom, .. } = self.canvas;
        Some(Left { page: self.page.clone()?, pan: pan.into(), zoom })
    }

    /// Go back to where the book was left, if that page is still there.
    pub fn return_to(&mut self, left: &Left) {
        self.go_to(&left.page);
        let sound = left.pan.iter().chain([&left.zoom]).all(|n| n.is_finite());
        if sound && self.page.as_ref() == Some(&left.page) {
            self.canvas.pan = left.pan.into();
            self.canvas.zoom = left.zoom.clamp(0.1, 8.0);
        }
    }

    /// Go to a page and show where it is in the outline.
    pub fn go_to(&mut self, page: &str) {
        let outline = self.book.outline();
        let mut section = outline.iter().find(|c| c.pages.iter().any(|p| p.id == page));
        if section.is_none() {
            return;
        }
        while let Some(open) = section {
            self.collapsed.remove(&open.id);
            section = outline.iter().find(|c| c.id == open.parent);
        }
        self.page = Some(page.to_owned());
        self.comment_section = None;
    }

    /// The people in this session, for the finder.
    pub fn people_entries(&self) -> Vec<Entry<u64>> {
        let entry = |(id, peer): (&u64, &crate::net::Peer)| Entry {
            icon: icons::USER,
            name: peer.name.clone(),
            place: t("People").to_owned(),
            keys: String::new(),
            value: *id,
        };
        self.session.iter().flat_map(|session| session.peers.iter().map(entry)).collect()
    }

    /// Go to where somebody's cursor is. Only once: it is not followed.
    pub fn go_to_person(&mut self, id: u64) {
        let Some(peer) = self.session.as_ref().and_then(|session| session.peers.get(&id)) else { return };
        let (name, page, seen) = (peer.name.clone(), peer.page.clone(), peer.seen.clone());
        self.go_to(&page);
        let here = self.page.as_ref() == Some(&page);
        match seen {
            Some((on, x, y)) if here && on == page => self.canvas.center_on(Pos2::new(x, y)),
            _ => self.notice = Some(tf("{name} is not pointing at a page right now", &[("name", &name)])),
        }
    }

    /// The actions that can be done right now.
    pub fn commands(&self) -> Vec<Command> {
        use Command::*;
        let outline = self.book.outline();
        let has_page = self.page.is_some();
        let selected = has_page && !self.canvas.selection.is_empty();
        let tools = crate::keys::Action::all().filter(|a| *a != crate::keys::Action::Delete).map(Key);
        let some = |on: bool, commands: &[Command]| if on { commands.to_vec() } else { Vec::new() };
        let mut list = vec![FindPlace];
        list.extend(some(!outline.is_empty(), &[NewPage]));
        list.extend(some(has_page, &[RenamePage, MovePageUp, MovePageDown, DeletePage]));
        list.push(NewSection);
        list.extend(some(has_page, &[NewSubsection, RenameSection, DeleteSection, InsertPicture]));
        list.extend(some(self.book.can_undo(), &[Undo]));
        list.extend(some(self.book.can_redo(), &[Redo]));
        list.extend(some(has_page, &[SelectAll, Paste, CopyPicture]));
        list.extend(some(selected, &[CopySelection, CutSelection, Duplicate, DeleteSelection]));
        list.extend([ZoomIn, ZoomOut, ResetView, Comments]);
        list.extend(some(self.session.is_some(), &[Chat]));
        list.extend([Share, AskClaude, Versions, RenameBook, BookIcon, Outline, Widgets, Grid, Minimap]);
        list.extend([LightOrDark, Settings, CloseBook]);
        list.extend(tools);
        list
    }

    /// Do one of [`Self::commands`]. Those that need no book are the app's.
    pub fn run(&mut self, ctx: &egui::Context, command: Command, settings: &mut Settings, out: &mut EditorOut) {
        let outline = self.book.outline();
        let page_id = self.page.clone();
        let is_current = |page: &&PageInfo| Some(&page.id) == page_id.as_ref();
        let section = outline.iter().find(|c| c.pages.iter().any(|p| is_current(&p)));
        let page = section.and_then(|c| c.pages.iter().find(is_current));
        match command {
            Command::NewPage => {
                out.dialog = section.or(outline.first()).map(|c| new_page_dialog(&outline, c.id.clone()));
            }
            Command::RenamePage => out.dialog = page.map(rename_page_dialog),
            Command::DeletePage => out.dialog = page.map(delete_page_dialog),
            Command::MovePageUp | Command::MovePageDown => {
                if let Some(page) = page {
                    self.book.move_page(&page.id, if command == Command::MovePageUp { -1 } else { 1 });
                }
            }
            Command::NewSection => out.dialog = Some(new_section_dialog(&outline, String::new())),
            Command::NewSubsection => out.dialog = section.map(|c| new_section_dialog(&outline, c.id.clone())),
            Command::RenameSection => out.dialog = section.map(rename_section_dialog),
            Command::DeleteSection => out.dialog = section.map(|c| delete_section_dialog(&outline, c)),
            Command::RenameBook => out.dialog = Some(rename_book_dialog(self.book.title())),
            Command::BookIcon => self.icon_picker.open_picture(ctx, |file| theme::square_picture(&file)),
            Command::InsertPicture => self.image_picker.open_picture(ctx, std::fs::read),
            Command::Undo => {
                self.book.undo();
            }
            Command::Redo => {
                self.book.redo();
            }
            Command::SelectAll => self.canvas.select_all(),
            Command::CopySelection => {
                self.canvas.copy_selection(ctx, &self.book);
            }
            Command::CopyPicture => {
                let p = theme::pal_ctx(ctx);
                self.canvas.copy_picture(ctx, &self.book, p.dark.then_some(p.canvas));
            }
            Command::CutSelection => {
                if let Some(page) = page {
                    self.canvas.cut_selection(ctx, &mut self.book, &page.id);
                }
            }
            Command::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Command::Duplicate => {
                if let Some(page) = page {
                    self.canvas.duplicate_selection(&mut self.book, &page.id);
                }
            }
            Command::DeleteSelection => {
                if let Some(page) = page {
                    self.canvas.delete_selection(&mut self.book, &page.id);
                }
            }
            Command::ZoomIn => self.canvas.zoom_by(1.25),
            Command::ZoomOut => self.canvas.zoom_by(0.8),
            Command::ResetView => self.canvas.reset_view(),
            Command::Outline => self.toggle_side(Side::Outline, settings),
            Command::Widgets => self.toggle_side(Side::Palette, settings),
            Command::Grid => settings.show_grid = !settings.show_grid,
            Command::Minimap => settings.show_minimap = !settings.show_minimap,
            Command::Comments | Command::Chat => {
                let tab = if command == Command::Chat { SideTab::Chat } else { SideTab::Comments };
                if self.side_tab == tab || !self.shown.contains(&Side::Talk) {
                    self.toggle_side(Side::Talk, settings);
                }
                self.side_tab = tab;
                self.comment_section = None;
            }
            Command::Share => out.dialog = Some(Dialog::Share { password: String::new() }),
            Command::AskClaude => {
                out.dialog = Some(Dialog::Claude(Box::new(crate::connections::Connections::new())));
            }
            Command::Versions => out.dialog = Some(Dialog::Versions { name: String::new() }),
            Command::Settings => out.dialog = Some(Dialog::Settings(Box::new(SettingsDialog::new(settings)))),
            Command::CloseBook => out.close = true,
            Command::Key(crate::keys::Action::Tool(tool)) => self.canvas.tool = tool,
            Command::Key(crate::keys::Action::Delete)
            | Command::FindPlace
            | Command::LightOrDark
            | Command::NewBook
            | Command::NewFolder
            | Command::JoinBook => {}
        }
        out.settings_changed |= matches!(
            command,
            Command::Outline
                | Command::Widgets
                | Command::Grid
                | Command::Minimap
                | Command::Comments
                | Command::Chat
        );
    }

    /// Add a section, with a first page to write on, and go to it.
    pub fn new_chapter(&mut self, parent: &str, title: &str) {
        self.collapsed.remove(parent);
        let chapter = self.book.add_chapter(title, parent);
        self.page = Some(self.book.add_page(&chapter, t("Page 1")));
        self.comment_section = None;
    }

    /// Add a page to a section and go to it.
    pub fn new_page(&mut self, chapter: &str, title: &str) {
        // Somebody else may have deleted the section in the meantime.
        if !self.book.outline().iter().any(|c| c.id == chapter) {
            self.notice = Some(t("That section no longer exists.").to_owned());
            return;
        }
        self.collapsed.remove(chapter);
        self.page = Some(self.book.add_page(chapter, title));
        self.comment_section = None;
    }

    /// The comments button at the right of an outline row: the number of open
    /// comments, or just an icon while the pointer is on the row. Returns the
    /// width used and whether it was clicked.
    fn comment_badge(&self, ui: &Ui, row: egui::Rect, target: &str) -> (f32, bool) {
        let open = self.comments.iter().filter(|c| c.target == target && !c.resolved).count();
        if open == 0 && !ui.rect_contains_pointer(row) {
            return (0.0, false);
        }
        let p = pal(ui);
        let label = if open == 0 {
            icons::NOTE_PENCIL.to_owned()
        } else {
            format!("{} {open}", icons::NOTE_PENCIL)
        };
        let galley = ui.painter().layout_no_wrap(label, theme::font(12.0), p.text_weak);
        let size = vec2(galley.size().x + 10.0, row.height());
        let area = egui::Rect::from_min_size(Pos2::new(row.right() - size.x, row.top()), size);
        let id = ui.scope_id().with(("comments", target));
        let resp = ui
            .interact(area, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(t("Comments"));
        let color = if resp.hovered() { p.text } else { p.text_weak };
        ui.painter().galley_with_override_text_color(area.center() - galley.size() / 2.0, galley, color);
        (size.x, resp.clicked())
    }

    // ------------------------------------------------------------- comments

    /// What the comments panel is about: icon, title and id of the chosen
    /// section, or else of the current page.
    fn comment_subject(&self) -> Option<(&'static str, String, String)> {
        let outline = self.book.outline();
        if let Some(c) = outline.iter().find(|c| Some(&c.id) == self.comment_section.as_ref()) {
            return Some((icons::FOLDER_SIMPLE, c.title.clone(), c.id.clone()));
        }
        outline
            .iter()
            .flat_map(|c| c.pages.iter())
            .find(|pg| Some(&pg.id) == self.page.as_ref())
            .map(|pg| (icons::FILE, pg.title.clone(), pg.id.clone()))
    }

    fn comments_body(&mut self, ui: &mut Ui, settings: &Settings) {
        let p = pal(ui);
        let Some((_, _, target)) = self.comment_subject() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(t("Open a page to see its comments.")).color(p.text_weak));
            });
            return;
        };

        Panel::bottom("comment-input")
            .frame(Frame::new().inner_margin(Margin::same(6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.comment_input)
                        .hint_text(t("Write a comment"))
                        .desired_width(f32::INFINITY),
                );
                let enter = ui.ctx().input(|i| i.key_pressed(Key::Enter));
                if field.lost_focus() && enter {
                    let text = self.comment_input.trim().to_owned();
                    self.comment_input.clear();
                    if !text.is_empty() {
                        self.book.add_comment(&target, &settings.name, settings.color, &text);
                    }
                    field.request_focus();
                }
            });

        let mut action = None;
        CentralPanel::default().frame(Frame::new().inner_margin(Margin::same(8))).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut any = false;
                for comment in self.comments.iter().filter(|c| c.target == target) {
                    any = true;
                    let ink = if comment.resolved { p.text_weak } else { p.text };
                    Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0, p.border_soft))
                        .corner_radius(6)
                        .inner_margin(Margin::same(7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let name = adapt_name(rgb3(comment.color), p.dark);
                                ui.label(RichText::new(comment.author.as_str()).size(11.5).strong().color(name));
                                ui.label(RichText::new(ago(comment.ts)).size(10.5).color(p.text_weak));
                                if comment.resolved {
                                    let done = format!("{} {}", icons::CHECK_CIRCLE, t("resolved"));
                                    ui.label(RichText::new(done).size(10.5).color(p.text_weak));
                                }
                            });
                            ui.label(RichText::new(comment.text.as_str()).size(12.5).color(ink));
                            ui.horizontal(|ui| {
                                let verb = if comment.resolved { t("Reopen") } else { t("Resolve") };
                                if ui.small_button(verb).clicked() {
                                    action = Some(CommentAction::Resolve(comment.id.clone(), !comment.resolved));
                                }
                                if ui.small_button(t("Delete")).clicked() {
                                    action = Some(CommentAction::Delete(comment.id.clone()));
                                }
                            });
                        });
                    ui.add_space(4.0);
                }
                if !any {
                    ui.label(RichText::new(t("No comments yet.")).size(11.5).italics().color(p.text_weak));
                }
            });
        });
        match action {
            Some(CommentAction::Resolve(id, resolved)) => self.book.resolve_comment(&id, resolved),
            Some(CommentAction::Delete(id)) => self.book.delete_comment(&id),
            None => {}
        }
    }

    // ----------------------------------------------------------------- chat

    fn chat_panel(&mut self, ui: &mut Ui, settings: &mut Settings, out: &mut EditorOut) {
        let p = pal(ui);
        let frame = Frame::new().fill(p.panel);
        let most = self.widest(ui, &[]).clamp(200.0, 440.0);
        let mut visit = None;
        let panel = Panel::right("ed-chat")
            .default_size(260.0)
            .size_range(200.0..=most)
            .resizable(true)
            .frame(frame)
            .show(ui, |ui| {
                Panel::top("chat-head")
                    .exact_size(26.0)
                    .frame(Frame::NONE)
                    .show_separator_line(false)
                    .show(ui, |ui| {
                        theme::command_band(ui);
                        ui.horizontal_centered(|ui| {
                            ui.add_space(8.0);
                            let heading = match self.side_tab {
                                SideTab::Chat => t("Chat").to_owned(),
                                SideTab::Comments => match self.comment_subject() {
                                    Some((icon, title, _)) => format!("{} · {icon} {title}", t("Comments")),
                                    None => t("Comments").to_owned(),
                                },
                            };
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(6.0);
                                if ui.small_button(t("Hide")).clicked() {
                                    settings.chat_open = false;
                                    out.settings_changed = true;
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(Label::new(RichText::new(heading).size(12.5).strong()).truncate());
                                });
                            });
                        });
                    });

                if self.side_tab == SideTab::Comments {
                    self.comments_body(ui, settings);
                    return;
                }

                let connected = self.session.is_some();
                Panel::bottom("chat-input")
                    .frame(Frame::new().inner_margin(Margin::same(6)))
                    .show_separator_line(false)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(connected, |ui| {
                            let hint = if connected { t("Write a message") } else { t("Not shared yet") };
                            let field = ui.add(
                                TextEdit::singleline(&mut self.chat_input)
                                    .hint_text(hint)
                                    .desired_width(f32::INFINITY),
                            );
                            let enter = ui.ctx().input(|i| i.key_pressed(Key::Enter));
                            if field.lost_focus() && enter {
                                let text = self.chat_input.trim().to_owned();
                                self.chat_input.clear();
                                if !text.is_empty() {
                                    let line = ChatLine {
                                        name: settings.name.clone(),
                                        color: settings.color,
                                        text,
                                        ts: now_ms(),
                                    };
                                    if let Some(session) = &self.session {
                                        session.broadcast(Msg::Chat(line.clone()));
                                    }
                                    self.chat.push(line);
                                }
                                field.request_focus();
                            }
                        });
                    });

                CentralPanel::default().frame(Frame::new().inner_margin(Margin::same(8))).show(
                    ui,
                    |ui| {
                        if let Some(session) = &self.session {
                            for (id, peer) in &session.peers {
                                ui.horizontal(|ui| {
                                    let pic = self.avatars.get(ui.ctx(), &peer.avatar);
                                    let color = rgb3(peer.color);
                                    let face = theme::avatar(ui, 22.0, &peer.name, color, pic.as_ref(), &peer.name);
                                    let name = RichText::new(peer.name.as_str()).size(12.0);
                                    let name = ui.add(Label::new(name).sense(Sense::click()));
                                    let on_face = wants_to_go(&face.interact(Sense::click()), &peer.name);
                                    if wants_to_go(&name, &peer.name) || on_face {
                                        visit = Some(*id);
                                    }
                                });
                            }
                            if !session.peers.is_empty() {
                                ui.separator();
                            }
                        }
                        if self.chat.is_empty() {
                            let hint = if connected {
                                t("No messages yet.")
                            } else {
                                t("Share this book to chat with the people you invite.")
                            };
                            ui.label(RichText::new(hint).size(12.0).color(p.text_weak));
                        }
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let width = ui.available_width();
                                let gutter = 34.0; // avatar plus the bubble's tail
                                let radius = 11_u8;
                                let mut top_of_run = egui::Pos2::ZERO;
                                for (index, line) in self.chat.iter().enumerate() {
                                    // Session events ("X joined") sit centred between bubbles.
                                    if line.name.is_empty() {
                                        ui.add_space(6.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new(line.text.as_str())
                                                    .size(11.0)
                                                    .italics()
                                                    .color(p.text_weak),
                                            );
                                        });
                                        continue;
                                    }
                                    let same = |other: Option<&ChatLine>| {
                                        other.is_some_and(|o| o.name == line.name && o.color == line.color)
                                    };
                                    let first = !same(index.checked_sub(1).and_then(|i| self.chat.get(i)));
                                    let last = !same(self.chat.get(index + 1));
                                    let mine = line.name == settings.name && line.color == settings.color;
                                    let color = rgb3(line.color);
                                    let ink = if mine { Color32::WHITE } else { p.text };
                                    let faint = if mine { Color32::from_white_alpha(190) } else { p.text_weak };

                                    // The first bubble of a run carries who and when.
                                    let when = crate::book::ago(line.ts);
                                    let header = first.then(|| {
                                        let name = (!mine).then(|| {
                                            ui.painter().layout_no_wrap(
                                                line.name.clone(),
                                                theme::font(11.5),
                                                adapt_name(color, p.dark),
                                            )
                                        });
                                        let time =
                                            ui.painter().layout_no_wrap(when, theme::font(10.0), faint);
                                        (name, time)
                                    });
                                    let header_w = header.as_ref().map_or(0.0, |(name, time)| {
                                        name.as_ref().map_or(0.0, |n| n.size().x + 8.0) + time.size().x
                                    });
                                    let header_h = if header.is_some() { 15.0 } else { 0.0 };

                                    let wrap = ((width - gutter - 10.0) * 0.92 - 20.0).max(40.0);
                                    let body = ui.painter().layout(
                                        line.text.clone(),
                                        theme::font(12.5),
                                        ink,
                                        wrap,
                                    );
                                    let size = vec2(
                                        body.size().x.max(header_w) + 20.0,
                                        body.size().y + header_h + 10.0,
                                    );

                                    // Bubbles of one run touch; runs are set apart.
                                    ui.add_space(if first { 9.0 } else { 1.0 });
                                    let (row, _) =
                                        ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
                                    let left = if mine { row.right() - size.x - 9.0 } else { row.left() + gutter };
                                    let bubble =
                                        egui::Rect::from_min_size(egui::pos2(left, row.top()), size);

                                    // Square off the corners where bubbles of a run meet,
                                    // and the one the tail grows out of.
                                    let joined = 3_u8;
                                    let near_top = if first { 0 } else { joined };
                                    let near_bottom = if last { radius } else { joined };
                                    let corners = if mine {
                                        egui::CornerRadius { nw: radius, sw: radius, ne: near_top, se: near_bottom }
                                    } else {
                                        egui::CornerRadius { ne: radius, se: radius, nw: near_top, sw: near_bottom }
                                    };
                                    let fill = if mine { color } else { p.input_bg };
                                    let edge = if mine { Stroke::NONE } else { Stroke::new(1.0, p.border_soft) };
                                    ui.painter().rect(bubble, corners, fill, edge, egui::StrokeKind::Inside);

                                    if first {
                                        // The tail points at the sender's picture.
                                        let (corner, dir) = if mine {
                                            (bubble.right_top(), 1.0)
                                        } else {
                                            (bubble.left_top(), -1.0)
                                        };
                                        let tip = corner + vec2(8.0 * dir, 0.0);
                                        let base = corner + vec2(0.0, 10.0);
                                        let inner = corner + vec2(-1.5 * dir, 0.0);
                                        ui.painter().add(Shape::convex_polygon(
                                            vec![inner, tip, base, inner + vec2(0.0, 10.0)],
                                            fill,
                                            Stroke::NONE,
                                        ));
                                        if !mine {
                                            ui.painter().line_segment([corner + vec2(0.0, 0.5), tip + vec2(0.0, 0.5)], edge);
                                            ui.painter().line_segment([tip, base], edge);
                                        }
                                        top_of_run = row.left_top();
                                    }

                                    let mut at = bubble.min + vec2(10.0, 5.0);
                                    if let Some((name, time)) = header {
                                        let mut x = at.x;
                                        if let Some(name) = name {
                                            let w = name.size().x;
                                            ui.painter().galley(egui::pos2(x, at.y), name, p.text);
                                            x += w + 8.0;
                                        }
                                        ui.painter().galley(egui::pos2(x, at.y + 1.5), time, faint);
                                        at.y += header_h;
                                    }
                                    ui.painter().galley(at, body, ink);

                                    if !mine && first {
                                        let sender = self
                                            .session
                                            .iter()
                                            .flat_map(|s| &s.peers)
                                            .find(|(_, peer)| peer.name == line.name && peer.color == line.color);
                                        let picture =
                                            sender.and_then(|(_, peer)| self.avatars.get(ui.ctx(), &peer.avatar));
                                        let spot = egui::Rect::from_min_size(top_of_run, vec2(24.0, 24.0));
                                        theme::paint_avatar(ui, spot, &line.name, color, picture.as_ref());
                                        if let Some((id, peer)) = sender {
                                            let face =
                                                ui.interact(spot, ui.scope_id().with(("face", index)), Sense::click());
                                            if wants_to_go(&face, &peer.name) {
                                                visit = Some(*id);
                                            }
                                        }
                                    }
                                }
                            });
                    },
                );
            });
        self.side_widths[Side::Talk as usize] = panel.response.rect.width();
        if let Some(person) = visit {
            self.go_to_person(person);
        }
    }
}

/// Whether somebody's picture was double-clicked, or the same was chosen from
/// its menu.
fn wants_to_go(face: &egui::Response, name: &str) -> bool {
    let mut go = face.double_clicked();
    face.clone().on_hover_text(t("Double-click to go to their cursor"));
    face.context_menu(|ui| {
        if ui.button(tf("Go to {name}'s cursor", &[("name", &name)])).clicked() {
            go = true;
            ui.close();
        }
    });
    go
}

/// A section's name in a menu, set in to show how deep it is.
fn nested_name(chapter: &Chapter) -> String {
    format!("{}{}  {}", "    ".repeat(chapter.depth), icons::FOLDER_SIMPLE, chapter.title)
}

/// The label of the Line or Fill button.
fn color_label(icon: &str, name: &str, small: bool) -> String {
    if small { icon.to_owned() } else { format!("{icon} {name}") }
}

/// The label of a button that stands for several that did not fit.
fn folded_label(icon: &str) -> String {
    format!("{icon} {}", icons::CARET_DOWN)
}

fn prompt(title: &str, label: &str, text: String, action: PromptAction) -> Dialog {
    Dialog::Prompt { title: title.to_owned(), label: label.to_owned(), text, action, focus: true }
}

fn rename_book_dialog(title: String) -> Dialog {
    prompt(t("Rename book"), t("Title"), title, PromptAction::RenameOpenBook)
}

fn rename_page_dialog(page: &PageInfo) -> Dialog {
    prompt(t("Rename page"), t("Title"), page.title.clone(), PromptAction::RenamePage(page.id.clone()))
}

fn rename_section_dialog(section: &Chapter) -> Dialog {
    prompt(t("Rename section"), t("Name"), section.title.clone(), PromptAction::RenameChapter(section.id.clone()))
}

/// A new section inside `parent`, or at the top.
fn new_section_dialog(outline: &[Chapter], parent: String) -> Dialog {
    let n = outline.iter().filter(|c| c.parent == parent).count() + 1;
    let (title, word) = if parent.is_empty() {
        (t("New section"), t("Section"))
    } else {
        (t("New subsection"), t("Subsection"))
    };
    prompt(title, t("Name"), format!("{word} {n}"), PromptAction::NewChapter(parent))
}

fn new_page_dialog(outline: &[Chapter], section: String) -> Dialog {
    let n = outline.iter().find(|c| c.id == section).map_or(0, |c| c.pages.len());
    prompt(t("New page"), t("Title"), tf("Page {n}", &[("n", &(n + 1))]), PromptAction::NewPage(section))
}

fn delete_page_dialog(page: &PageInfo) -> Dialog {
    Dialog::Confirm {
        title: t("Delete page").to_owned(),
        message: tf("Delete the page \"{title}\"?", &[("title", &page.title)]),
        action: ConfirmAction::DeletePage(page.id.clone()),
    }
}

fn delete_section_dialog(outline: &[Chapter], section: &Chapter) -> Dialog {
    let inside = branch(outline, &section.id);
    let pages: usize = inside.iter().map(|c| c.pages.len()).sum();
    let title = &section.title;
    let message = match inside.len() - 1 {
        0 => tf("Delete \"{title}\" and its pages ({pages})?", &[("title", title), ("pages", &pages)]),
        n => tf(
            "Delete \"{title}\", its subsections ({n}) and all their pages ({pages})?",
            &[("title", title), ("n", &n), ("pages", &pages)],
        ),
    };
    Dialog::Confirm {
        title: t("Delete section").to_owned(),
        message,
        action: ConfirmAction::DeleteChapter(section.id.clone()),
    }
}

/// Keep collaborator names readable on the dark panel.
fn adapt_name(c: Color32, dark: bool) -> Color32 {
    if dark { c.lerp_to_gamma(Color32::WHITE, 0.35) } else { c }
}

/// The settings of a widget or grid that are there to change.
fn widget_settings(ui: &mut Ui, el: &mut Element) {
    let p = pal(ui);
    let name = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).size(11.5).color(p.text_weak));
    if el.kind == Kind::Grid {
        let most = crate::grid::MOST_CELLS;
        ui.horizontal(|ui| {
            name(ui, t("Cells"));
            let count = |ui: &mut Ui, n: &mut u16, tip: &str| {
                ui.add(egui::DragValue::new(n).range(1..=most).speed(0.08)).on_hover_text(tip);
            };
            count(ui, &mut el.grid.cols, t("Columns"));
            ui.label("×");
            count(ui, &mut el.grid.rows, t("Rows"));
        });
        theme::checkbox(ui, &mut el.grid.names, t("Cell names (A1, B2)"));
        let size = el.grid.cell_size(el.rect());
        let even = (size.x - size.y).abs() < 0.5;
        if ui.add_enabled_ui(!even, |ui| theme::button(ui, t("Make the cells square"))).inner.clicked() {
            // Around the top left corner, whichever way it was drawn.
            let r = el.rect();
            let side = (size.x * size.y).sqrt();
            (el.x, el.y) = (r.left(), r.top());
            (el.w, el.h) = (side * el.grid.cols as f32, side * el.grid.rows as f32);
        }
        ui.label(RichText::new(t("Drag the paint bucket over cells to colour them.")).size(11.0).color(p.text_weak));
        return;
    }
    if el.kind.has_text() {
        name(ui, match el.kind {
            Kind::UiTabs => t("Tabs, separated by commas"),
            kind if kind.is_container() => t("Title"),
            _ => t("Text"),
        });
        ui.add(TextEdit::singleline(&mut el.text).desired_width(f32::INFINITY));
    }
    if el.kind.is_switch() {
        let mut on = el.value >= 0.5;
        let label = match el.kind {
            Kind::UiToggle => t("On"),
            Kind::UiRadio => t("Selected"),
            _ => t("Checked"),
        };
        theme::checkbox(ui, &mut on, label);
        el.value = if on { 1.0 } else { 0.0 };
    }
    if el.kind.is_level() {
        let before = (el.value * 100.0).round();
        let mut percent = before;
        ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"));
        if percent != before {
            el.value = percent / 100.0;
        }
    }
    if el.kind == Kind::UiTabs {
        name(ui, t("Selected tab"));
        let tabs: Vec<String> =
            el.text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect();
        for (i, tab) in tabs.iter().enumerate() {
            if ui.radio(el.value.round() as usize == i, tab).clicked() {
                el.value = i as f32;
            }
        }
    }
    theme::checkbox(ui, &mut el.disabled, t("Disabled"));
}
