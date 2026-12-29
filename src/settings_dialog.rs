//! The Settings window. Everything is edited on a draft: nothing takes effect
//! until Save, and closing with unsaved changes asks first.

use egui::{Color32, Context, RichText, ScrollArea, Slider, TextEdit, Ui, vec2};
use egui_phosphor::regular as icons;

use crate::assistants::{self, Status};
use crate::i18n::{Language, t, tf};
use crate::keys::{self, Action, Group, Keymap, Layout};
use crate::settings::{Look, Settings, ThemeChoice, books_dir};
use crate::theme::{self, Avatars};

const USER_COLORS: [[u8; 3]; 8] = [
    [0x2f, 0x7e, 0xd8],
    [0xd8, 0x4a, 0x38],
    [0x2e, 0x9e, 0x5b],
    [0x9b, 0x59, 0xb6],
    [0xe0, 0x8a, 0x1e],
    [0x1a, 0xa3, 0xa3],
    [0xd6, 0x3f, 0x8c],
    [0x6b, 0x72, 0x80],
];

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Profile,
    Appearance,
    Page,
    Keys,
    Sharing,
    Assistant,
    Files,
    About,
}

impl Section {
    const ALL: [(Section, &'static str, &'static str); 8] = [
        (Section::Profile, icons::USER, "Profile"),
        (Section::Appearance, icons::PALETTE, "Appearance"),
        (Section::Page, icons::PENCIL_SIMPLE, "Page"),
        (Section::Keys, icons::KEYBOARD, "Keybinds"),
        (Section::Sharing, icons::USERS, "Sharing and chat"),
        (Section::Assistant, icons::ROBOT, "AI assistant"),
        (Section::Files, icons::FOLDER_SIMPLE, "Files"),
        (Section::About, icons::INFO, "About"),
    ];
}

pub enum Outcome {
    Open,
    /// Close and forget the draft.
    Discard,
    /// Apply the draft and keep the window open.
    Apply,
    /// Apply the draft and close.
    Save,
}

pub struct SettingsDialog {
    pub draft: Settings,
    section: Section,
    /// The "you have unsaved changes" question is showing.
    asking: bool,
    picture_error: Option<String>,
    copied: bool,
    /// The action waiting for a key to be pressed.
    capturing: Option<Action>,
    /// The action being dragged onto a key.
    dragging: Option<Action>,
    ai: Status,
    ai_wanted: bool,
    /// Point Claude at this copy of Flyleaf again.
    ai_refresh: bool,
    /// What the last Apply did, shown until something changes again.
    applied: Option<String>,
    /// The app's icon, loaded the first time About is shown.
    logo: Option<egui::TextureHandle>,
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong());
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).weak());
}

/// An action with its icon and name, and its key at the right.
fn keybind_row(ui: &mut Ui, width: f32, action: Action, key: Option<&str>, waiting: bool) -> egui::Response {
    let p = theme::pal(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), egui::Sense::click_and_drag());
    let spoken = format!("{}, {}", action.name(), key.unwrap_or(t("no key")));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &spoken));
    let hot = response.hovered() || response.has_focus();
    let (fill, line) = if waiting {
        (p.sel_bg, egui::Stroke::new(1.5, p.accent))
    } else if hot {
        (p.hover_bg, egui::Stroke::new(1.0, p.border))
    } else {
        (p.panel, egui::Stroke::new(1.0, p.border_soft))
    };
    ui.painter().rect(rect, 5, fill, line, egui::StrokeKind::Inside);

    // The key, drawn as a key cap; just a dash when there is none.
    let label = if waiting { "…" } else { key.unwrap_or("–") };
    let color = if key.is_some() || waiting { p.text } else { p.text_weak };
    let text = ui.painter().layout_no_wrap(label.to_owned(), theme::font(12.0), color);
    let size = vec2((text.size().x + 12.0).max(22.0), 20.0);
    let cap = egui::Rect::from_min_size(egui::pos2(rect.right() - size.x - 4.0, rect.top() + 4.0), size);
    if key.is_some() || waiting {
        let line = egui::Stroke::new(1.0, p.border);
        ui.painter().rect(cap, 4, p.input_bg, line, egui::StrokeKind::Inside);
    }
    ui.painter().galley(cap.center() - text.size() / 2.0, text, color);

    let y = rect.center().y;
    let painter = ui.painter().with_clip_rect(rect.with_max_x(cap.left() - 4.0).intersect(ui.clip_rect()));
    let left = egui::Align2::LEFT_CENTER;
    painter.text(egui::pos2(rect.left() + 8.0, y), left, action.icon(), theme::font(15.0), p.text);
    painter.text(egui::pos2(rect.left() + 31.0, y), left, action.name(), theme::font(12.5), p.text);
    response.on_hover_cursor(egui::CursorIcon::Grab)
}

/// Show a folder in the system's file manager.
fn open_folder(path: &std::path::Path) {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Ok(mut child) = std::process::Command::new(program).arg(path).spawn() {
        // Collect the helper when it ends so it does not linger.
        std::thread::spawn(move || child.wait());
    }
}

impl SettingsDialog {
    pub fn new(current: &Settings) -> Self {
        let ai = assistants::status();
        Self {
            draft: current.clone(),
            section: Section::Profile,
            asking: false,
            picture_error: None,
            copied: false,
            capturing: None,
            dragging: None,
            ai,
            ai_wanted: matches!(ai, Status::Connected | Status::Stale),
            ai_refresh: false,
            applied: None,
            logo: None,
        }
    }

    /// The draft has just been applied: carry on from here.
    pub fn after_apply(&mut self, assistant: Option<String>) {
        self.ai = assistants::status();
        self.ai_wanted = matches!(self.ai, Status::Connected | Status::Stale);
        self.ai_refresh = false;
        self.applied = Some(assistant.unwrap_or_else(|| t("Changes applied.").to_owned()));
    }

    fn ai_changed(&self) -> bool {
        let connected = matches!(self.ai, Status::Connected | Status::Stale);
        self.ai_wanted != connected || (self.ai_wanted && self.ai_refresh)
    }

    /// Carry out the assistant part of the draft. Returns what to tell the
    /// user, if anything changed.
    pub fn apply_assistant(&self) -> Option<String> {
        if !self.ai_changed() {
            return None;
        }
        let result = if self.ai_wanted { assistants::connect() } else { assistants::disconnect() };
        Some(match result {
            Ok(()) if self.ai_wanted => {
                t("Claude is connected. Restart Claude, then ask it about your Flyleaf books.").to_owned()
            }
            Ok(()) => t("Claude is disconnected. Restart Claude to finish.").to_owned(),
            Err(e) => tf("Your other settings were saved, but Claude's connection could not be changed: {e}", &[("e", &e)]),
        })
    }

    pub fn show(&mut self, ctx: &Context, current: &Settings, avatars: &mut Avatars) -> Outcome {
        let changed = self.draft != *current || self.ai_changed();
        // Read before drawing, so the key press that raises the question
        // cannot also dismiss it.
        let was_asking = self.asking;
        self.capture_key(ctx);

        // Stay inside the window even when it is small or scaled up, so that
        // Save can always be reached.
        let screen = ctx.content_rect();
        let width = (screen.width() - 60.0).clamp(300.0, 720.0);
        let height = (screen.height() - 150.0).clamp(120.0, 380.0);

        let (clicked, x) = theme::dialog(ctx, "dlg-settings", t("Settings"), width, |ui| {
            // The body is a fixed block with its columns placed inside it, so
            // nothing in them can change the size of the window.
            let (body, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
            let list = egui::Rect::from_min_size(body.min, vec2(150.0, height));
            let line = theme::pal(ui).border_soft;
            ui.painter().vline(list.right() + 7.0, body.y_range(), egui::Stroke::new(1.0, line));

            let mut left = ui.new_child(egui::UiBuilder::new().id_salt("settings-list").max_rect(list));
            left.spacing_mut().item_spacing.y = 2.0;
            for (section, icon, name) in Section::ALL {
                let label = format!("{icon}  {}", t(name));
                if theme::list_row(&mut left, &label, self.section == section, 0.0, false).clicked() {
                    self.section = section;
                    self.capturing = None;
                }
            }

            let options = egui::Rect::from_min_max(egui::pos2(list.right() + 15.0, body.top()), body.max);
            let mut right = ui.new_child(egui::UiBuilder::new().id_salt("settings-options").max_rect(options));
            right.shrink_clip_rect(options);
            ScrollArea::vertical()
                .id_salt(("settings-section", self.section as u8))
                .auto_shrink([false, false])
                .show(&mut right, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    match self.section {
                        Section::Profile => self.profile(ui, avatars),
                        Section::Appearance => self.appearance(ui),
                        Section::Page => self.page(ui),
                        Section::Keys => self.keybinds(ui),
                        Section::Sharing => self.sharing(ui),
                        Section::Assistant => self.assistant(ui),
                        Section::Files => self.files(ui),
                        Section::About => self.about(ui),
                    }
                });
            if changed {
                self.applied = None;
                hint(ui, t("You have unsaved changes."));
            } else {
                hint(ui, self.applied.as_deref().unwrap_or(" "));
            }
            theme::dialog_buttons(ui, &["Save", "Apply", "Cancel"])
        });

        if was_asking {
            let (answer, dismissed) =
                theme::dialog(ctx, "dlg-settings-unsaved", t("Unsaved changes"), 380.0, |ui| {
                    ui.label(t("Save the changes you made to your settings?"));
                    theme::dialog_buttons(ui, &["Save", "Don't save", "Keep editing"])
                });
            return match answer {
                Some(0) => Outcome::Save,
                Some(1) => Outcome::Discard,
                Some(_) => {
                    self.asking = false;
                    Outcome::Open
                }
                None => {
                    self.asking = !dismissed;
                    Outcome::Open
                }
            };
        }
        if clicked == Some(0) {
            return Outcome::Save;
        }
        if clicked == Some(1) {
            let changed = self.draft != *current || self.ai_changed();
            return if changed { Outcome::Apply } else { Outcome::Open };
        }
        if clicked.is_some() || x {
            // Compare again: this frame may have made the first change.
            if self.draft != *current || self.ai_changed() {
                self.asking = true;
                ctx.request_repaint();
                return Outcome::Open;
            }
            return Outcome::Discard;
        }
        Outcome::Open
    }

    pub fn profile(&mut self, ui: &mut Ui, avatars: &mut Avatars) {
        let draft = &mut self.draft;
        heading(ui, t("Name"));
        ui.add(TextEdit::singleline(&mut draft.name).desired_width(240.0));
        hint(ui, t("Shown to the people you share books with."));
        ui.add_space(8.0);

        heading(ui, t("Colour"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for c in USER_COLORS {
                let color = Color32::from_rgb(c[0], c[1], c[2]);
                let tip = t("Shown on your cursor and chat messages");
                if theme::swatch(ui, Some(color), draft.color == c, tip).clicked() {
                    draft.color = c;
                }
            }
        });
        ui.add_space(8.0);

        heading(ui, t("Picture"));
        let picture = avatars.get(ui.ctx(), &draft.avatar);
        ui.horizontal(|ui| {
            theme::avatar(ui, 48.0, &draft.name, draft.color32(), picture.as_ref(), t("Your picture"));
            if theme::button(ui, t("Choose…")).clicked() {
                let picked = rfd::FileDialog::new()
                    .add_filter(t("Pictures"), &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                    .pick_file();
                if let Some(path) = picked {
                    let made = std::fs::read(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|bytes| theme::make_avatar(&bytes));
                    self.picture_error = None;
                    match made {
                        Ok(png) => draft.avatar = png,
                        Err(e) => self.picture_error = Some(tf("That picture could not be used: {e}", &[("e", &e)])),
                    }
                }
            }
            if !draft.avatar.is_empty() && theme::button(ui, t("Remove")).clicked() {
                draft.avatar.clear();
            }
        });
        if let Some(error) = &self.picture_error {
            ui.label(RichText::new(error.as_str()).color(ui.visuals().error_fg_color));
        }
    }

    fn appearance(&mut self, ui: &mut Ui) {
        heading(ui, &format!("{} {}", icons::GLOBE, t("Language")));
        let automatic = tf("Automatic · {name}", &[("name", &Language::of_computer().name())]);
        let shown = self.draft.language.map_or(automatic.clone(), |l| l.name().to_owned());
        egui::ComboBox::from_id_salt("language").width(210.0).selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.draft.language, None, automatic);
            for language in Language::ALL {
                ui.selectable_value(&mut self.draft.language, Some(language), language.name());
            }
        });
        hint(ui, t("Automatic uses the language of this computer."));
        ui.add_space(8.0);
        self.look(ui);
        ui.add_space(8.0);

        heading(ui, t("Size of the app"));
        let mut percent = (self.draft.scale * 100.0).round();
        ui.add(Slider::new(&mut percent, 75.0..=175.0).step_by(5.0).suffix("%"));
        self.draft.scale = percent / 100.0;
        hint(ui, t("Makes text, buttons and panels larger or smaller. Ctrl + and Ctrl - change it too, at any time."));
        ui.add_space(8.0);

        heading(ui, t("Panels"));
        theme::checkbox(ui, &mut self.draft.show_minimap, t("Show the minimap"));
        theme::checkbox(ui, &mut self.draft.show_widgets, t("Show the widget palette"));
    }

    /// The style, and light or dark.
    pub fn look(&mut self, ui: &mut Ui) {
        heading(ui, t("Style"));
        ui.horizontal_wrapped(|ui| {
            for look in Look::ALL {
                if theme::look_card(ui, look, self.draft.look == look).clicked() {
                    self.draft.look = look;
                }
            }
        });
        ui.add_space(8.0);

        heading(ui, t("Light or dark"));
        ui.horizontal(|ui| {
            theme::radio(ui, &mut self.draft.theme, ThemeChoice::System, t("Same as system"));
            theme::radio(ui, &mut self.draft.theme, ThemeChoice::Light, t("Light"));
            theme::radio(ui, &mut self.draft.theme, ThemeChoice::Dark, t("Dark"));
        });
    }

    fn page(&mut self, ui: &mut Ui) {
        heading(ui, t("Background"));
        theme::checkbox(ui, &mut self.draft.show_grid, t("Show a grid"));
        ui.add_space(8.0);

        heading(ui, t("Writing"));
        theme::checkbox(ui, &mut self.draft.double_click_text, t("Double-click an empty spot to start typing"));
        ui.horizontal(|ui| {
            ui.label(t("Size of new text"));
            ui.add(Slider::new(&mut self.draft.text_size, 10.0..=48.0).step_by(1.0));
        });
        ui.add_space(8.0);

        heading(ui, t("Mouse wheel"));
        theme::radio(ui, &mut self.draft.wheel_zooms, false, t("Moves the page (hold Ctrl to zoom)"));
        theme::radio(ui, &mut self.draft.wheel_zooms, true, t("Zooms in and out"));
    }

    /// While an action waits for its key, take the next key press for it.
    fn capture_key(&mut self, ctx: &Context) {
        let Some(action) = self.capturing else { return };
        // Escape stops waiting; it must not also close the window.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.capturing = None;
            return;
        }
        let key = ctx.input(|i| i.events.iter().filter_map(keys::pressed_position).find(|k| keys::bindable(*k)));
        if let Some(key) = key {
            self.draft.keymap.bind(action, key);
            self.capturing = None;
        }
    }

    fn keybinds(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui);
        let layout = self.draft.keyboard_layout();
        let blue = p.accent;

        ui.horizontal(|ui| {
            ui.label(t("Keyboard"));
            let automatic = tf("Automatic · {name}", &[("name", &self.draft.seen_layout.name())]);
            let shown = match self.draft.layout {
                None => automatic.clone(),
                Some(layout) => layout.name().to_owned(),
            };
            egui::ComboBox::from_id_salt("keyboard-layout").width(210.0).selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.draft.layout, None, automatic);
                for layout in Layout::ALL {
                    ui.selectable_value(&mut self.draft.layout, Some(layout), layout.name());
                }
            });
        });
        match self.capturing {
            Some(action) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tf("Press a key for \"{name}\", or Esc to cancel.", &[("name", &action.name())])).color(blue));
                    if self.draft.keymap.key_of(action).is_some() && ui.small_button(t("Remove shortcut")).clicked() {
                        self.draft.keymap.unbind(action);
                        self.capturing = None;
                    }
                });
            }
            None => hint(ui, t("Drag a tool onto a key, or click it and press the key you want.")),
        }

        // The keyboard, each row set in a little further like the real thing.
        let gap = 3.0;
        let side = ((ui.available_width() - 14.0) / 13.2 - gap).clamp(16.0, 36.0);
        let pitch = side + gap;
        let (area, _) = ui.allocate_exact_size(vec2(pitch * 13.0, pitch * 4.0), egui::Sense::hover());
        let mut spots = Vec::new();
        for (r, row) in keys::ROWS.iter().enumerate() {
            let inset = [0.0, 0.45, 0.7, 1.15][r] * pitch;
            for (c, key) in row.iter().enumerate() {
                let min = area.min + vec2(inset + c as f32 * pitch, r as f32 * pitch);
                spots.push((*key, egui::Rect::from_min_size(min, vec2(side, side))));
            }
        }
        let pointer = ui.ctx().input(|i| i.pointer.latest_pos());
        for (key, rect) in &spots {
            let action = self.draft.keymap.action_at(*key);
            let sense = if action.is_some() { egui::Sense::click_and_drag() } else { egui::Sense::hover() };
            let resp = ui.interact(*rect, ui.scope_id().with(("key", key.name())), sense);
            let target = self.dragging.is_some() && pointer.is_some_and(|at| rect.contains(at));
            let waiting = action.is_some() && action == self.capturing;
            let (fill, line) = if target || waiting {
                (p.sel_bg, egui::Stroke::new(2.0, blue))
            } else if action.is_some() && resp.hovered() {
                (p.hover_bg, egui::Stroke::new(1.0, p.border))
            } else if action.is_some() {
                (p.input_bg, egui::Stroke::new(1.0, p.border))
            } else {
                (p.panel, egui::Stroke::new(1.0, p.border_soft))
            };
            ui.painter().rect(*rect, 5, fill, line, egui::StrokeKind::Inside);
            let color = if action.is_some() { p.text } else { p.text_weak };
            ui.painter().text(
                rect.min + vec2(4.0, 2.0),
                egui::Align2::LEFT_TOP,
                layout.label(*key),
                theme::font(side * 0.3),
                color,
            );
            let Some(action) = action else { continue };
            ui.painter().text(
                rect.center() + vec2(side * 0.12, side * 0.14),
                egui::Align2::CENTER_CENTER,
                action.icon(),
                theme::font(side * 0.5),
                p.text,
            );
            if resp.drag_started() {
                self.dragging = Some(action);
                self.capturing = None;
            } else if resp.clicked() {
                self.capturing = Some(action);
            }
            resp.on_hover_text(action.name()).on_hover_cursor(egui::CursorIcon::Grab);
        }
        ui.add_space(4.0);

        // Every tool, including those without a key yet, in two columns when
        // there is room.
        let columns = if ui.available_width() >= 400.0 { 2 } else { 1 };
        let width = (ui.available_width() - 14.0 - 8.0 * (columns - 1) as f32) / columns as f32;
        for group in Group::ALL {
            ui.add_space(6.0);
            heading(ui, group.name());
            let actions: Vec<Action> = Action::all().filter(|a| a.group() == group).collect();
            for row in actions.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for action in row {
                        let key = self.draft.keymap.key_of(*action).map(|key| layout.label(key));
                        let waiting = self.capturing == Some(*action);
                        let resp = keybind_row(ui, width, *action, key.as_deref(), waiting);
                        if resp.drag_started() {
                            self.dragging = Some(*action);
                            self.capturing = None;
                        } else if resp.clicked() {
                            self.capturing = Some(*action);
                        }
                    }
                });
            }
        }
        ui.add_space(8.0);
        if theme::button(ui, t("Restore default keybinds")).clicked() {
            self.draft.keymap = Keymap::default();
            self.capturing = None;
        }
        hint(
            ui,
            t("Dropping a tool on a key that is in use swaps the two. Delete, Backspace, Esc, \
             Space and the Ctrl shortcuts always stay the same."),
        );

        if let Some(action) = self.dragging {
            if let Some(at) = pointer {
                let id = egui::Id::unique("keybind-ghost");
                let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
                let ghost = egui::Rect::from_center_size(at, vec2(30.0, 30.0));
                painter.rect(ghost, 6, p.input_bg, egui::Stroke::new(1.0, blue), egui::StrokeKind::Inside);
                painter.text(at, egui::Align2::CENTER_CENTER, action.icon(), theme::font(17.0), p.text);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if !ui.ctx().input(|i| i.pointer.primary_down()) {
                let hit = spots.iter().find(|(_, rect)| pointer.is_some_and(|at| rect.contains(at)));
                if let Some((key, _)) = hit {
                    self.draft.keymap.bind(action, *key);
                }
                self.dragging = None;
            }
        }
    }

    fn sharing(&mut self, ui: &mut Ui) {
        heading(ui, t("While working together"));
        theme::checkbox(ui, &mut self.draft.show_cursors, t("Show other people's cursors"));
        theme::checkbox(ui, &mut self.draft.show_drafts, t("Show what others are drawing before they finish"));
        ui.add_space(8.0);

        heading(ui, t("Chat sound"));
        theme::checkbox(ui, &mut self.draft.message_sound, t("Play a sound when a message arrives in the background"));
        ui.add_enabled_ui(self.draft.message_sound, |ui| {
            ui.horizontal(|ui| {
                ui.label(t("Volume"));
                let mut percent = (self.draft.sound_volume * 100.0).round();
                ui.add(Slider::new(&mut percent, 10.0..=200.0).step_by(10.0).suffix("%"));
                self.draft.sound_volume = percent / 100.0;
                if theme::button(ui, t("Listen")).clicked() {
                    crate::sound::bubble(self.draft.sound_volume);
                }
            });
        });
    }

    fn assistant(&mut self, ui: &mut Ui) {
        heading(ui, "Claude");
        let found = self.ai != Status::NotInstalled;
        ui.add_enabled_ui(found, |ui| {
            theme::checkbox(ui, &mut self.ai_wanted, t("Let Claude see my books"));
        });
        match self.ai {
            Status::NotInstalled => hint(ui, t("Claude Desktop was not found on this computer.")),
            Status::Stale if self.ai_wanted => {
                hint(ui, t("Flyleaf has moved since you connected Claude, so it needs connecting again."));
                theme::checkbox(ui, &mut self.ai_refresh, t("Connect again"));
            }
            _ => {}
        }
        hint(
            ui,
            t("Claude can look at the pages of all your books and leave comments. It cannot change \
             your pages. Pages it looks at are sent to Claude. Untick this to remove the \
             connection completely."),
        );
        ui.add_space(8.0);
        heading(ui, "Claude Code");
        if theme::button(ui, t("Copy setup command")).clicked() {
            ui.ctx().copy_text(assistants::claude_code_command());
            self.copied = true;
        }
        hint(ui, if self.copied { t("Copied. Paste it into a terminal and press Enter.") } else { t("For people who use Claude in a terminal.") });
    }

    fn files(&mut self, ui: &mut Ui) {
        heading(ui, t("Your books"));
        let dir = books_dir();
        hint(ui, &dir.display().to_string());
        if theme::button(ui, t("Open folder")).clicked() {
            open_folder(&dir);
        }
        hint(ui, t("Books are saved on this computer automatically. Copy this folder to back them up."));
        ui.add_space(8.0);

        heading(ui, t("Start over"));
        if theme::button(ui, t("Restore default settings")).clicked() {
            // Who you are and which books you have are not preferences.
            self.draft = Settings {
                name: self.draft.name.clone(),
                color: self.draft.color,
                avatar: self.draft.avatar.clone(),
                seen_layout: self.draft.seen_layout,
                language: self.draft.language,
                welcomed: self.draft.welcomed,
                ..Settings::default()
            };
        }
        hint(ui, t("Your name, colour, picture, language and books are kept. Takes effect when you save."));
    }

    fn about(&mut self, ui: &mut Ui) {
        let logo = self.logo.get_or_insert_with(|| {
            let png = include_bytes!("../packaging/icons/flyleaf-128.png");
            let pixels = match image::load_from_memory(png) {
                Ok(picture) => {
                    let rgba = picture.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    egui::ColorImage::from_rgba_unmultiplied(size, &rgba)
                }
                Err(_) => egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]),
            };
            ui.ctx().load_texture("flyleaf-logo", pixels, egui::TextureOptions::LINEAR)
        });
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(logo.id(), rect, uv, Color32::WHITE);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Flyleaf").size(22.0).strong());
                ui.label(tf("Version {n}", &[("n", &env!("CARGO_PKG_VERSION"))]));
                hint(ui, &format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH));
            });
        });
        ui.add_space(8.0);

        ui.label(t("Books of pages you can write, draw and sketch on, alone or together."));
        hint(
            ui,
            t("Sharing goes straight from one computer to the other, encrypted, with no server of ours in between."),
        );
        ui.add_space(8.0);

        heading(ui, t("Built with"));
        for (name, what, url) in [
            ("egui", t("for the interface"), "https://github.com/emilk/egui"),
            ("Loro", t("for editing together and version history"), "https://loro.dev"),
            ("iroh", t("for direct connections between computers"), "https://iroh.computer"),
            ("Phosphor", t("for the icons"), "https://phosphoricons.com"),
            ("Patrick Hand", t("for text on pages"), "https://fonts.google.com/specimen/Patrick+Hand"),
        ] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.hyperlink_to(name, url);
                ui.label(RichText::new(what).weak());
            });
        }
        ui.collapsing(t("Patrick Hand license"), |ui| {
            ui.label(RichText::new(theme::PATRICK_HAND_LICENSE).size(10.5));
        });
        ui.add_space(8.0);

        heading(ui, t("Licence"));
        ui.label("Copyright © 2026 Folgue. Flyleaf License 1.0.");
        hint(ui, t("You may read the code and share unmodified copies. Modified versions may not be distributed."));
        ui.collapsing(t("Read the full licence"), |ui| {
            ui.label(RichText::new(include_str!("../LICENSE")).size(11.0));
        });
        ui.add_space(8.0);

        if theme::button(ui, t("Copy version details")).clicked() {
            ui.ctx().copy_text(format!(
                "Flyleaf {} ({} {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
        }
    }
}
