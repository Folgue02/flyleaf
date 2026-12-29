//! Top level: which screen is showing (library or editor) and which dialog
//! is open on top of it.

use anyhow::Result;
use egui::{
    Align, CentralPanel, Context, Frame, Key, Layout, Margin, Panel, Rect,
    RichText, ScrollArea, Sense, TextEdit, Ui, vec2, Stroke,
};

use egui_phosphor::regular as icons;

use crate::assistants::{self, Status};
use crate::book::{self, Book, BookInfo};
use crate::editor::Editor;
use crate::net::{ChatLine, Msg, NetEvent, Session};
use crate::i18n::{t, tf};
use crate::keys::LayoutWatcher;
use crate::library::{Folder, Item, Library};
use crate::settings::Settings;
use crate::settings_dialog::{Outcome, SettingsDialog};
use crate::theme::{self, Avatars, font, pal};
use crate::welcome::Welcome;

pub enum PromptAction {
    NewBook,
    NewFolder,
    RenameFolder(String),
    RenameBook(String),
    RenameOpenBook,
    RenameChapter(String),
    RenamePage(String),
    /// Inside the given section, or at the top.
    NewChapter(String),
    /// In the given section.
    NewPage(String),
}

pub enum ConfirmAction {
    DeleteBook(String),
    DeleteFolder(String),
    DeleteChapter(String),
    DeletePage(String),
    RestoreVersion(String),
}

impl ConfirmAction {
    fn verb(&self) -> &'static str {
        match self {
            ConfirmAction::RestoreVersion(_) => "Restore",
            _ => "Delete",
        }
    }
}

pub enum Dialog {
    /// The setup at the first start.
    Welcome(Box<Welcome>),
    Settings(Box<SettingsDialog>),
    Prompt { title: String, label: String, text: String, action: PromptAction, focus: bool },
    Confirm { title: String, message: String, action: ConfirmAction },
    Share { password: String },
    Join { code: String, password: String, error: Option<String> },
    Versions { name: String },
    /// `scope`: 0 page, 1 section, 2 book. `built` is the scope `text` was
    /// made for.
    /// Connect Claude, or a question to take to it.
    Claude { status: Status, outcome: Option<String>, copied: bool },
    /// Save as text or as a picture.
    Export { scope: usize, built: Option<usize>, text: String },
    Message { title: String, text: String },
}

enum ShareCmd {
    Start,
    Copy(String),
    Stop,
    Close,
}

enum VersionCmd {
    Save,
    Restore(String, String),
    Fork(String),
    Delete(String),
    Close,
}

enum CardAction {
    Open(String),
    Rename(String, String),
    Delete(String, String),
    ChooseIcon(String),
    RemoveIcon(String),
    OpenFolder(String),
    RenameFolder(String, String),
    DeleteFolder(String, String),
    Move(Item, String),
}

pub struct App {
    settings: Settings,
    books: Vec<BookInfo>,
    library: Library,
    /// The folder being looked at; empty for the top of the library.
    folder: String,
    editor: Option<Box<Editor>>,
    dialog: Option<Dialog>,
    /// A join attempt in progress, before the book has arrived.
    joining: Option<Session>,
    /// Changes that arrived before the snapshot they build on.
    early_updates: Vec<Vec<u8>>,
    avatars: Avatars,
    layout_watcher: LayoutWatcher,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        let mut fonts = egui::FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        // Page text is handwritten; the interface fonts fill in for characters
        // it does not have.
        let hand = egui::FontData::from_static(theme::PATRICK_HAND)
            .tweak(egui::FontTweak { scale: theme::PAGE_FONT_SCALE, ..Default::default() });
        fonts.font_data.insert("patrick-hand".to_owned(), hand.into());
        let mut page = vec!["patrick-hand".to_owned()];
        page.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
        fonts.families.insert(egui::FontFamily::Name(theme::PAGE_FONT.into()), page);
        cc.egui_ctx.set_fonts(fonts);
        settings.apply(&cc.egui_ctx);
        let dialog = (!settings.welcomed).then(|| Dialog::Welcome(Box::new(Welcome::new(&settings))));
        Self {
            settings,
            books: book::list_books(),
            library: Library::load(),
            folder: String::new(),
            editor: None,
            dialog,
            joining: None,
            early_updates: Vec::new(),
            avatars: Avatars::default(),
            layout_watcher: LayoutWatcher::default(),
        }
    }

    fn message(&mut self, title: &str, text: impl Into<String>) {
        self.dialog = Some(Dialog::Message { title: title.to_owned(), text: text.into() });
    }

    fn open_book(&mut self, id: &str) {
        match Book::load(id) {
            Ok(book) => self.editor = Some(Box::new(Editor::new(book, None, Vec::new()))),
            Err(e) => self.message(t("Could not open the book"), e.to_string()),
        }
    }

    /// Ctrl + and Ctrl - change the size of the app, Ctrl 0 resets it. The
    /// result is the same saved setting that the Settings window edits.
    fn scale_shortcuts(&mut self, ctx: &Context) {
        use egui::gui_zoom::kb_shortcuts as keys;
        let pressed = |shortcut| ctx.input_mut(|i| i.consume_shortcut(shortcut));
        let scale = if pressed(&keys::ZOOM_RESET) {
            1.0
        } else if pressed(&keys::ZOOM_IN) || pressed(&keys::ZOOM_IN_SECONDARY) {
            self.settings.scale + 0.1
        } else if pressed(&keys::ZOOM_OUT) {
            self.settings.scale - 0.1
        } else {
            return;
        };
        self.settings.scale = ((scale * 20.0).round() / 20.0).clamp(0.75, 1.75);
        self.settings.save();
        self.settings.apply(ctx);
        if let Some(Dialog::Settings(window)) = &mut self.dialog {
            window.draft.scale = self.settings.scale;
        }
    }

    fn close_editor(&mut self) {
        // Dropping the editor saves the book and ends any session.
        self.editor = None;
        self.books = book::list_books();
    }

    // ------------------------------------------------------------- joining

    fn poll_join(&mut self) {
        let Some(session) = &mut self.joining else { return };
        let mut arrived = None;
        let mut failed = None;
        for event in session.poll() {
            match event {
                NetEvent::Msg(Msg::Snapshot { book, chat }) => arrived = Some((book, chat)),
                NetEvent::Msg(Msg::Update(update)) => self.early_updates.push(update),
                NetEvent::Failed(e) => failed = Some(e),
                _ => {}
            }
        }
        if let Some(reason) = failed {
            self.joining = None;
            self.early_updates.clear();
            match &mut self.dialog {
                Some(Dialog::Join { error, .. }) => *error = Some(t(&reason).to_owned()),
                _ => self.message(t("Could not join"), t(&reason).to_owned()),
            }
        } else if let Some((snapshot, chat)) = arrived {
            if let Some(session) = self.joining.take() {
                match self.open_joined(session, &snapshot, chat) {
                    Ok(()) => self.dialog = None,
                    Err(e) => self.message(t("Could not join"), e.to_string()),
                }
            }
        }
    }

    fn open_joined(&mut self, session: Session, snapshot: &[u8], chat: Vec<ChatLine>) -> Result<()> {
        let remote = Book::from_bytes(snapshot)?;
        // If we already hold a copy of this book (we joined it before), merge
        // instead of replacing so work done while apart survives.
        let local = if Book::exists(&remote.id) { Book::load(&remote.id).ok() } else { None };
        let (mut book, had_local) = match local {
            Some(mut local) => {
                local.import(snapshot)?;
                (local, true)
            }
            None => (remote, false),
        };
        for update in std::mem::take(&mut self.early_updates) {
            let _ = book.import(&update);
        }
        book.take_outbox();
        if had_local {
            session.broadcast(Msg::Update(book.all_updates()));
        }
        book.save()?;
        self.editor = Some(Box::new(Editor::new(book, Some(session), chat)));
        Ok(())
    }

    // ------------------------------------------------------------- library

    fn library_ui(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        Panel::top("lib-title").exact_size(54.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                theme::title_band(ui);
                ui.horizontal_centered(|ui| {
                    ui.add_space(16.0);
                    let logo = include_bytes!("../packaging/icons/flyleaf-64.png");
                    if let Some(logo) = self.avatars.get(ui.ctx(), logo) {
                        let (spot, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                        egui::Image::from_texture(&logo).paint_at(ui, spot);
                        ui.add_space(4.0);
                    }
                    ui.label(RichText::new("Flyleaf").size(22.0).strong().color(p.title_text));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(t("your books"))
                            .size(13.0)
                            .color(p.title_text.gamma_multiply(0.7)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        if theme::bar_button(ui, &format!("{} {}", icons::GEAR, t("Settings"))).clicked() {
                            self.dialog = Some(Dialog::Settings(Box::new(SettingsDialog::new(&self.settings))));
                        }
                    });
                });
            },
        );
        Panel::top("lib-cmd").exact_size(40.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                theme::command_band(ui);
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    if theme::button(ui, &format!("{} {}", icons::NOTEBOOK, t("New book"))).clicked() {
                        self.dialog = Some(Dialog::Prompt {
                            title: t("New book").to_owned(),
                            label: t("Title").to_owned(),
                            text: t("Untitled book").to_owned(),
                            action: PromptAction::NewBook,
                            focus: true,
                        });
                    }
                    if theme::button(ui, &format!("{} {}", icons::FOLDER_PLUS, t("New folder"))).clicked() {
                        self.dialog = Some(Dialog::Prompt {
                            title: t("New folder").to_owned(),
                            label: t("Name").to_owned(),
                            text: String::new(),
                            action: PromptAction::NewFolder,
                            focus: true,
                        });
                    }
                    if theme::button(ui, &format!("{} {}", icons::USERS, t("Join a shared book")))
                        .on_hover_text(t("Enter an invite code somebody sent you"))
                        .clicked()
                    {
                        self.dialog = Some(Dialog::Join {
                            code: String::new(),
                            password: String::new(),
                            error: None,
                        });
                    }
                });
            },
        );

        let mut action = None;
        let frame = Frame::new().fill(p.panel).inner_margin(Margin::same(16));
        CentralPanel::default().frame(frame).show(ui, |ui| {
            if self.library.folder(&self.folder).is_none() {
                self.folder.clear();
            }
            let folders = self.library.folders_in(&self.folder);
            let here: Vec<BookInfo> =
                self.books.iter().filter(|b| self.library.place(&b.id) == self.folder).cloned().collect();

            // Where we are. Each step can be clicked, and dropped onto.
            if !self.folder.is_empty() {
                ui.horizontal(|ui| {
                    let mut steps = vec![(String::new(), t("Your books").to_owned())];
                    steps.extend(self.library.trail(&self.folder).into_iter().map(|f| (f.id, f.name)));
                    let last = steps.len() - 1;
                    for (i, (id, name)) in steps.into_iter().enumerate() {
                        if i > 0 {
                            ui.label(RichText::new(icons::CARET_RIGHT).color(p.text_weak));
                        }
                        let step = theme::button_ex(ui, &name, i == last, vec2(0.0, 24.0));
                        if let Some(item) = step.dnd_release_payload::<Item>() {
                            action = Some(CardAction::Move((*item).clone(), id));
                        } else if step.clicked() {
                            action = Some(CardAction::OpenFolder(id));
                        }
                    }
                });
                ui.add_space(10.0);
            }
            if !self.folder.is_empty() && folders.is_empty() && here.is_empty() {
                ui.label(RichText::new(t("This folder is empty. Drag books onto it, or create one here.")).color(p.text_weak));
                return;
            }
            if self.books.is_empty() && folders.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(t("No books yet. Create one with \"New book\"."))
                            .size(14.0)
                            .color(p.text_weak),
                    );
                });
                return;
            }
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                    for folder in &folders {
                        if let Some(a) = folder_card(ui, folder, &self.library, &self.books) {
                            action = Some(a);
                        }
                    }
                    for info in &here {
                        let icon = self.avatars.get(ui.ctx(), &info.icon);
                        if let Some(a) = book_card(ui, info, icon.as_ref(), &self.library) {
                            action = Some(a);
                        }
                    }
                });
            });
            // Carry the name of whatever is being dragged.
            if let (Some(item), Some(at)) =
                (egui::DragAndDrop::payload::<Item>(ui.ctx()), ui.ctx().input(|i| i.pointer.latest_pos()))
            {
                let name = match &*item {
                    Item::Book(id) => self.books.iter().find(|b| b.id == *id).map(|b| b.title.clone()),
                    Item::Folder(id) => self.library.folder(id).map(|f| f.name.clone()),
                };
                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("library-drag"));
                let painter = ui.ctx().layer_painter(layer);
                let galley = painter.layout_no_wrap(name.unwrap_or_default(), font(12.5), p.text);
                let tag = Rect::from_min_size(at + vec2(12.0, 8.0), galley.size() + vec2(16.0, 8.0));
                let line = Stroke::new(1.0, p.border);
                painter.rect(tag, 5, p.input_bg, line, egui::StrokeKind::Inside);
                painter.galley(tag.min + vec2(8.0, 4.0), galley, p.text);
            }
        });

        match action {
            Some(CardAction::Open(id)) => self.open_book(&id),
            Some(CardAction::Rename(id, title)) => {
                self.dialog = Some(Dialog::Prompt {
                    title: t("Rename book").to_owned(),
                    label: t("Title").to_owned(),
                    text: title,
                    action: PromptAction::RenameBook(id),
                    focus: true,
                });
            }
            Some(CardAction::Delete(id, title)) => {
                self.dialog = Some(Dialog::Confirm {
                    title: t("Delete book").to_owned(),
                    message: tf("Delete \"{title}\" from this computer? This cannot be undone.", &[("title", &title)]),
                    action: ConfirmAction::DeleteBook(id),
                });
            }
            Some(CardAction::ChooseIcon(id)) => match theme::pick_square_picture() {
                Some(Ok(png)) => self.set_book_icon(&id, png),
                Some(Err(e)) => self.message(t("That picture could not be used"), e.to_string()),
                None => {}
            },
            Some(CardAction::RemoveIcon(id)) => self.set_book_icon(&id, Vec::new()),
            Some(CardAction::OpenFolder(id)) => self.folder = id,
            Some(CardAction::RenameFolder(id, name)) => {
                self.dialog = Some(Dialog::Prompt {
                    title: t("Rename folder").to_owned(),
                    label: t("Name").to_owned(),
                    text: name,
                    action: PromptAction::RenameFolder(id),
                    focus: true,
                });
            }
            Some(CardAction::DeleteFolder(id, name)) => {
                self.dialog = Some(Dialog::Confirm {
                    title: t("Delete folder").to_owned(),
                    message: tf("Delete the folder \"{name}\"? The books and folders in it are kept and move out of it.", &[("name", &name)]),
                    action: ConfirmAction::DeleteFolder(id),
                });
            }
            Some(CardAction::Move(item, target)) => self.library.put(&item, &target),
            None => {}
        }
    }

    fn set_book_icon(&mut self, id: &str, png: Vec<u8>) {
        let done = Book::load(id).and_then(|mut book| {
            book.set_icon(png);
            book.save()
        });
        if let Err(e) = done {
            self.message(t("Could not change the icon"), e.to_string());
        }
        self.books = book::list_books();
    }

    // ------------------------------------------------------------- actions

    fn run_prompt(&mut self, action: &PromptAction, text: &str) {
        match action {
            PromptAction::NewBook => {
                let created = Book::create(text).and_then(|mut book| {
                    book.save()?;
                    Ok(book)
                });
                match created {
                    Ok(book) => {
                        self.library.put(&Item::Book(book.id.clone()), &self.folder);
                        self.editor = Some(Box::new(Editor::new(book, None, Vec::new())));
                    }
                    Err(e) => self.message(t("Could not create the book"), e.to_string()),
                }
            }
            PromptAction::NewFolder => self.library.add(text, &self.folder),
            PromptAction::RenameFolder(id) => self.library.rename(id, text),
            PromptAction::RenameBook(id) => {
                let renamed = Book::load(id).and_then(|mut book| {
                    book.set_title(text);
                    book.save()
                });
                if let Err(e) = renamed {
                    self.message(t("Could not rename the book"), e.to_string());
                }
                self.books = book::list_books();
            }
            PromptAction::RenameOpenBook => {
                if let Some(editor) = &mut self.editor {
                    editor.book.set_title(text);
                }
            }
            PromptAction::RenameChapter(id) => {
                if let Some(editor) = &mut self.editor {
                    editor.book.rename_chapter(id, text);
                }
            }
            PromptAction::RenamePage(id) => {
                if let Some(editor) = &mut self.editor {
                    editor.book.rename_page(id, text);
                }
            }
            PromptAction::NewChapter(parent) => {
                if let Some(editor) = &mut self.editor {
                    editor.new_chapter(parent, text);
                }
            }
            PromptAction::NewPage(chapter) => {
                if let Some(editor) = &mut self.editor {
                    editor.new_page(chapter, text);
                }
            }
        }
    }

    fn run_confirm(&mut self, action: &ConfirmAction) {
        match action {
            ConfirmAction::DeleteBook(id) => {
                book::delete_book(id);
                self.library.forget(id);
                self.books = book::list_books();
            }
            ConfirmAction::DeleteFolder(id) => self.library.remove(id),
            ConfirmAction::DeleteChapter(id) => {
                if let Some(editor) = &mut self.editor {
                    editor.book.delete_chapter(id);
                }
            }
            ConfirmAction::DeletePage(id) => {
                if let Some(editor) = &mut self.editor {
                    editor.book.delete_page(id);
                }
            }
            ConfirmAction::RestoreVersion(id) => {
                if let Some(editor) = &mut self.editor {
                    if let Err(e) = editor.book.restore_version(id) {
                        self.message(t("Could not restore that version"), e.to_string());
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------- dialogs

    fn show_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let mut close = false;
        let mut next = None;

        match &mut dialog {
            Dialog::Welcome(window) => {
                if let Some(settings) = window.show(ctx, &self.settings, &mut self.avatars) {
                    self.settings = settings;
                    self.settings.save();
                    self.settings.apply(ctx);
                    close = true;
                }
            }

            Dialog::Settings(window) => {
                let outcome = window.show(ctx, &self.settings, &mut self.avatars);
                if matches!(outcome, Outcome::Apply | Outcome::Save) {
                    if window.draft.name.trim().is_empty() {
                        window.draft.name = t("Guest").to_owned();
                    }
                    self.settings = window.draft.clone();
                    self.settings.save();
                    self.settings.apply(ctx);
                    let assistant = window.apply_assistant();
                    if matches!(outcome, Outcome::Apply) {
                        window.after_apply(assistant);
                    } else {
                        next = assistant.map(|text| Dialog::Message { title: "Claude".to_owned(), text });
                    }
                }
                close = matches!(outcome, Outcome::Save | Outcome::Discard);
            }

            Dialog::Prompt { title, label, text, action, focus } => {
                let (clicked, x) = theme::dialog(ctx, "dlg-prompt", title, 340.0, |ui| {
                    ui.label(label.as_str());
                    let field = ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY));
                    if *focus {
                        field.request_focus();
                        *focus = false;
                        // Select what is there, so typing replaces it.
                        use egui::text::{CCursor, CCursorRange};
                        let mut state = TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
                        let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), field.id);
                    }
                    let enter = field.lost_focus() && ui.ctx().input(|i| i.key_pressed(Key::Enter));
                    let clicked = theme::dialog_buttons(ui, &["OK", "Cancel"]);
                    if enter { Some(0) } else { clicked }
                });
                if clicked == Some(0) {
                    let value = text.trim().to_owned();
                    if !value.is_empty() {
                        self.run_prompt(action, &value);
                        close = true;
                    }
                } else if clicked.is_some() || x {
                    close = true;
                }
            }

            Dialog::Confirm { title, message, action } => {
                let verb = action.verb();
                let (clicked, x) = theme::dialog(ctx, "dlg-confirm", title, 360.0, |ui| {
                    ui.label(message.as_str());
                    theme::dialog_buttons(ui, &[verb, "Cancel"])
                });
                if clicked == Some(0) {
                    self.run_confirm(action);
                    close = true;
                } else if clicked.is_some() || x {
                    close = true;
                }
            }

            Dialog::Message { title, text } => {
                let (clicked, x) = theme::dialog(ctx, "dlg-message", title, 360.0, |ui| {
                    ui.label(text.as_str());
                    theme::dialog_buttons(ui, &["OK"])
                });
                close = clicked.is_some() || x;
            }

            Dialog::Share { password } => match &mut self.editor {
                None => close = true,
                Some(editor) => {
                    let (cmd, x) = theme::dialog(ctx, "dlg-share", t("Share this book"), 460.0, |ui| {
                        share_contents(ui, editor, password)
                    });
                    match cmd {
                        Some(ShareCmd::Start) => editor.start_sharing(ctx, password.clone()),
                        Some(ShareCmd::Copy(code)) => ctx.copy_text(code),
                        Some(ShareCmd::Stop) => editor.stop_sharing(),
                        Some(ShareCmd::Close) => close = true,
                        None => {}
                    }
                    close |= x;
                }
            },

            Dialog::Join { code, password, error } => {
                let busy = self.joining.is_some();
                let status = self.joining.as_ref().map(|s| s.status.clone());
                let (clicked, x) =
                    theme::dialog(ctx, "dlg-join", t("Join a shared book"), 460.0, |ui| {
                        ui.label(t("Paste the invite code you were sent:"));
                        let enter = ui.ctx().input(|i| i.key_pressed(Key::Enter));
                        let code_field = ui.add_enabled(
                            !busy,
                            TextEdit::multiline(code)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .hint_text("flyleaf:…"),
                        );
                        // Enter joins rather than adding a line: a code never
                        // contains line breaks.
                        let mut submit = enter && code_field.has_focus();
                        if code.contains(['\n', '\r']) {
                            code.retain(|c| c != '\n' && c != '\r');
                        }
                        ui.label(t("Password (leave empty if there is none)"));
                        let password_field = ui.add_enabled(
                            !busy,
                            TextEdit::singleline(password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                        submit |= enter && password_field.lost_focus();
                        if let Some(status) = &status {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(status.as_str());
                            });
                        }
                        if let Some(error) = error.as_ref() {
                            ui.label(RichText::new(error.as_str()).color(ui.visuals().error_fg_color));
                        }
                        let go = if busy { "Joining…" } else { "Join" };
                        let clicked = theme::dialog_buttons(ui, &[go, "Cancel"]);
                        if submit { Some(0) } else { clicked }
                    });
                if clicked == Some(0) {
                    if !busy && !code.trim().is_empty() {
                        *error = None;
                        self.early_updates.clear();
                        self.joining = Some(Session::join(
                            ctx,
                            code.clone(),
                            password.clone(),
                            self.settings.name.clone(),
                            self.settings.color,
                        ));
                    }
                } else if clicked.is_some() || x {
                    self.joining = None;
                    self.early_updates.clear();
                    close = true;
                }
            }

            Dialog::Claude { status, outcome, copied } => match &self.editor {
                None => close = true,
                Some(editor) => {
                    let book = editor.book.title();
                    let outline = editor.book.outline();
                    let page = editor.page.as_ref().and_then(|id| {
                        outline.iter().flat_map(|c| &c.pages).find(|page| &page.id == id)
                    });
                    let question = match page {
                        Some(page) => tf(
                            "Look at the page \"{page}\" in my Flyleaf book \"{book}\".",
                            &[("page", &page.title), ("book", &book)],
                        ),
                        None => tf("Look at my Flyleaf book \"{book}\".", &[("book", &book)]),
                    };
                    let connect = matches!(status, Status::Disconnected | Status::Stale);
                    let (clicked, x) = theme::dialog(ctx, "dlg-claude", t("Ask Claude"), 480.0, |ui| {
                        let weak = pal(ui).text_weak;
                        let hint = |ui: &mut egui::Ui, text: &str| {
                            ui.label(RichText::new(text).size(12.0).color(weak));
                        };
                        match status {
                            Status::Disconnected => {
                                ui.label(t("Connect Claude once and it can look at your books by itself. There is nothing to export."));
                                hint(ui, t("Claude will be able to look at the pages of all your books and leave comments. It cannot change your pages. Pages it looks at are sent to Claude."));
                            }
                            Status::Stale => {
                                ui.label(t("Flyleaf has moved since you connected Claude, so it needs connecting again."));
                            }
                            Status::NotInstalled => {
                                ui.label(t("Claude Desktop was not found on this computer."));
                            }
                            Status::Connected => {
                                if outcome.is_none() {
                                    ui.label(t("Claude is connected and can look at your books."));
                                }
                            }
                        }
                        if let Some(outcome) = outcome {
                            ui.label(outcome.as_str());
                        }
                        if *status != Status::Connected {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Claude Code").strong());
                            if theme::button(ui, t("Copy setup command")).clicked() {
                                ui.ctx().copy_text(assistants::claude_code_command());
                                *copied = true;
                            }
                            hint(ui, if *copied {
                                t("Copied. Paste it into a terminal and press Enter.")
                            } else {
                                t("For people who use Claude in a terminal.")
                            });
                        }
                        if !connect {
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Your question")).strong());
                            let mut shown = question.as_str();
                            ui.add(TextEdit::multiline(&mut shown).desired_rows(2).desired_width(f32::INFINITY));
                            hint(ui, t("Paste this into Claude and add what you want to know. You can also ask it to leave comments on the page."));
                        }
                        if *status == Status::Connected {
                            hint(ui, t("To disconnect Claude, go to Settings, AI assistant."));
                        }
                        let main = if connect { "Connect Claude" } else { "Copy question" };
                        theme::dialog_buttons(ui, &[main, "Close"])
                    });
                    match clicked {
                        Some(0) if connect => {
                            *outcome = Some(match assistants::connect() {
                                Ok(()) => t("Claude is connected. Restart Claude, then ask it about your Flyleaf books.").to_owned(),
                                Err(e) => tf("Claude could not be connected: {e}", &[("e", &e)]),
                            });
                            *status = assistants::status();
                        }
                        Some(0) => {
                            ctx.copy_text(question);
                            if let Some(editor) = &mut self.editor {
                                editor.notice = Some(t("The question was copied. Paste it into Claude.").to_owned());
                            }
                            close = true;
                        }
                        Some(_) => close = true,
                        None => {}
                    }
                    close |= x;
                }
            },

            Dialog::Export { scope, built, text } => match &mut self.editor {
                None => close = true,
                Some(editor) => {
                    let outline = editor.book.outline();
                    let section = editor.page.as_ref().and_then(|id| {
                        outline.iter().find(|c| c.pages.iter().any(|pg| &pg.id == id)).map(|c| c.id.clone())
                    });
                    if editor.page.is_none() || section.is_none() {
                        *scope = 2;
                    }
                    if *built != Some(*scope) {
                        let what = match (*scope, editor.page.clone(), section.clone()) {
                            (0, Some(page), _) => crate::export::Scope::Page(page),
                            (1, _, Some(section)) => crate::export::Scope::Section(section),
                            _ => crate::export::Scope::Book,
                        };
                        *text = crate::export::markdown(&editor.book, &what);
                        *built = Some(*scope);
                    }
                    let has_page = section.is_some();
                    let (clicked, x) = theme::dialog(ctx, "dlg-export", t("Save as text or picture"), 560.0, |ui| {
                        ui.label(
                            t("A Markdown description of the content, with its comments, that you \
                             can paste into an AI assistant or keep as notes."),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(has_page, |ui| {
                                theme::radio(ui, scope, 0, t("This page"));
                                theme::radio(ui, scope, 1, t("This section"));
                            });
                            theme::radio(ui, scope, 2, t("Whole book"));
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, false]).show(ui, |ui| {
                            let mut shown = text.as_str();
                            ui.add(
                                TextEdit::multiline(&mut shown)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        ui.label(
                            RichText::new(tf("{n} characters. Freehand drawing and pictures are only summarized.", &[("n", &text.chars().count())]))
                            .small(),
                        );
                        theme::dialog_buttons(ui, &["Copy to clipboard", "Save to file…", "Save picture…", "Close"])
                    });
                    match clicked {
                        Some(0) => {
                            ctx.copy_text(text.clone());
                            editor.notice = Some(t("The text was copied to the clipboard.").to_owned());
                            close = true;
                        }
                        Some(1) => {
                            let name: String = editor
                                .book
                                .title()
                                .chars()
                                .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' })
                                .collect();
                            let picked = rfd::FileDialog::new()
                                .set_file_name(format!("{}.md", name.trim()))
                                .add_filter("Markdown", &["md"])
                                .save_file();
                            if let Some(path) = picked {
                                editor.notice = Some(match std::fs::write(&path, text.as_bytes()) {
                                    Ok(()) => tf("Saved to {path}", &[("path", &path.display())]),
                                    Err(e) => tf("Could not save the file: {e}", &[("e", &e)]),
                                });
                                close = true;
                            }
                        }
                        Some(2) => match editor.page.clone() {
                            None => editor.notice = Some(t("Open a page to save its picture.").to_owned()),
                            Some(page) => {
                                let picked = rfd::FileDialog::new()
                                    .set_file_name("page.png")
                                    .add_filter(t("Picture"), &["png"])
                                    .save_file();
                                if let Some(path) = picked {
                                    let result = crate::render::png(&editor.book, &page)
                                        .and_then(|png| Ok(std::fs::write(&path, png)?));
                                    editor.notice = Some(match result {
                                        Ok(()) => tf("Picture saved to {path}", &[("path", &path.display())]),
                                        Err(e) => tf("Could not save the picture: {e}", &[("e", &e)]),
                                    });
                                    close = true;
                                }
                            }
                        },
                        Some(_) => close = true,
                        None => close |= x,
                    }
                }
            },

            Dialog::Versions { name } => match &mut self.editor {
                None => close = true,
                Some(editor) => {
                    let versions = editor.book.versions();
                    let (cmd, x) = theme::dialog(ctx, "dlg-versions", t("Versions"), 600.0, |ui| {
                        let p = pal(ui);
                        let mut cmd = None;
                        ui.label(
                            RichText::new(
                                t("A version remembers the whole book as it is now, so you can \
                                 come back to it later."),
                            )
                            .size(12.0)
                            .color(p.text_weak),
                        );
                        let row = vec2(ui.available_width(), 26.0);
                        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                            let save = format!("{} {}", icons::FLOPPY_DISK, t("Save version"));
                            if theme::button(ui, &save).clicked() {
                                cmd = Some(VersionCmd::Save);
                            }
                            ui.add(
                                TextEdit::singleline(name)
                                    .hint_text(t("Name for the current state"))
                                    .desired_width(f32::INFINITY),
                            );
                        });
                        ui.separator();
                        ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(
                            ui,
                            |ui| {
                                if versions.is_empty() {
                                    ui.label(
                                        RichText::new(t("No versions saved yet.")).color(p.text_weak),
                                    );
                                }
                                for v in &versions {
                                    // The buttons first, so that a long name is cut
                                    // short instead of running into them.
                                    let row = vec2(ui.available_width(), 40.0);
                                    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                                        let delete = format!("{} {}", icons::TRASH, t("Delete"));
                                        if theme::bar_button(ui, &delete).clicked() {
                                            cmd = Some(VersionCmd::Delete(v.id.clone()));
                                        }
                                        let copy = format!("{} {}", icons::COPY, t("Open as copy"));
                                        if theme::bar_button(ui, &copy)
                                            .on_hover_text(t("Save this version as a separate book"))
                                            .clicked()
                                        {
                                            cmd = Some(VersionCmd::Fork(v.id.clone()));
                                        }
                                        let restore =
                                            format!("{} {}", icons::CLOCK_COUNTER_CLOCKWISE, t("Restore"));
                                        if theme::bar_button(ui, &restore).clicked() {
                                            cmd = Some(VersionCmd::Restore(v.id.clone(), v.name.clone()));
                                        }
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.add_space(2.0);
                                            let title = RichText::new(v.name.as_str()).strong();
                                            ui.add(egui::Label::new(title).truncate());
                                            let who = format!("{} - {}", v.author, book::ago(v.ts));
                                            let who = RichText::new(who).size(11.5).color(p.text_weak);
                                            ui.add(egui::Label::new(who).truncate());
                                        });
                                    });
                                    ui.separator();
                                }
                            },
                        );
                        if theme::dialog_buttons(ui, &["Close"]).is_some() {
                            cmd = Some(VersionCmd::Close);
                        }
                        cmd
                    });
                    match cmd {
                        Some(VersionCmd::Save) => {
                            let label = if name.trim().is_empty() {
                                tf("Version {n}", &[("n", &(versions.len() + 1))])
                            } else {
                                name.trim().to_owned()
                            };
                            editor.book.create_version(&label, &self.settings.name);
                            name.clear();
                        }
                        Some(VersionCmd::Restore(id, label)) => {
                            next = Some(Dialog::Confirm {
                                title: t("Restore version").to_owned(),
                                message: tf("Bring the whole book back to \"{label}\"? Changes made \
                                     since then are lost unless you saved them as a version. \
                                     Everyone in the session gets the restored book.", &[("label", &label)]),
                                action: ConfirmAction::RestoreVersion(id),
                            });
                        }
                        Some(VersionCmd::Fork(id)) => {
                            let copied = editor.book.fork_version(&id);
                            if let Ok(copy) = &copied {
                                // Keep the copy next to the original.
                                let place = self.library.place(&editor.book.id).to_owned();
                                self.library.put(&Item::Book(copy.clone()), &place);
                            }
                            next = Some(match copied {
                                Ok(_) => Dialog::Message {
                                    title: t("Copy saved").to_owned(),
                                    text: t("That version is now a separate book in your library.")
                                        .to_owned(),
                                },
                                Err(e) => Dialog::Message {
                                    title: t("Could not copy that version").to_owned(),
                                    text: e.to_string(),
                                },
                            });
                        }
                        Some(VersionCmd::Delete(id)) => editor.book.delete_version(&id),
                        Some(VersionCmd::Close) => close = true,
                        None => {}
                    }
                    close |= x;
                }
            },
        }

        if let Some(next) = next {
            self.dialog = Some(next);
        } else if !close && self.dialog.is_none() {
            self.dialog = Some(dialog);
        }
    }
}

fn share_contents(ui: &mut Ui, editor: &Editor, password: &mut String) -> Option<ShareCmd> {
    let p = pal(ui);
    match &editor.session {
        None => {
            ui.label(
                t("Sharing lets other people open and edit this book with you, live. Your \
                 computer hosts the session and the others connect straight to it, so the \
                 book is only reachable while you keep it open."),
            );
            ui.add_space(4.0);
            ui.label(t("Password (optional)"));
            ui.add(TextEdit::singleline(password).password(true).desired_width(f32::INFINITY));
            match theme::dialog_buttons(ui, &["Start sharing", "Cancel"]) {
                Some(0) => Some(ShareCmd::Start),
                Some(_) => Some(ShareCmd::Close),
                None => None,
            }
        }
        Some(session) if session.is_host => {
            let mut cmd = None;
            match &session.invite {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(session.status.as_str());
                    });
                }
                Some(code) => {
                    ui.label(t("Send this invite code to the people you want to work with:"));
                    let mut shown = code.as_str();
                    ui.add(
                        TextEdit::multiline(&mut shown)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                    let n = session.peers.len();
                    let who = match n {
                        0 => t("Nobody has joined yet.").to_owned(),
                        1 => t("1 person has joined.").to_owned(),
                        n => tf("{n} people have joined.", &[("n", &n)]),
                    };
                    ui.label(RichText::new(who).size(12.0).color(p.text_weak));
                    if theme::button(ui, t("Copy invite code")).clicked() {
                        cmd = Some(ShareCmd::Copy(code.clone()));
                    }
                }
            }
            match theme::dialog_buttons(ui, &["Stop sharing", "Close"]) {
                Some(0) => Some(ShareCmd::Stop),
                Some(_) => Some(ShareCmd::Close),
                None => cmd,
            }
        }
        Some(_) => {
            ui.label(
                t("You are connected to a book somebody else is sharing. Your copy stays on \
                 this computer after you leave."),
            );
            match theme::dialog_buttons(ui, &["Leave session", "Close"]) {
                Some(0) => Some(ShareCmd::Stop),
                Some(_) => Some(ShareCmd::Close),
                None => None,
            }
        }
    }
}

/// "Move to" menu entries for a book or folder.
fn move_menu(ui: &mut Ui, item: &Item, now: &str, library: &Library) -> Option<CardAction> {
    let mut action = None;
    let folders = library.all();
    if folders.is_empty() {
        return None;
    }
    ui.menu_button(t("Move to"), |ui| {
        let top = (String::new(), t("Your books").to_owned());
        for (id, name) in std::iter::once(top).chain(folders) {
            if id != now && library.accepts(item, &id) && ui.button(name).clicked() {
                action = Some(CardAction::Move(item.clone(), id));
                ui.close();
            }
        }
    });
    action
}

fn folder_card(ui: &mut Ui, folder: &Folder, library: &Library, books: &[BookInfo]) -> Option<CardAction> {
    let p = pal(ui);
    let mut action = None;
    let item = Item::Folder(folder.id.clone());
    let (rect, response) = ui.allocate_exact_size(vec2(210.0, 120.0), Sense::click_and_drag());
    let incoming = response.dnd_hover_payload::<Item>().is_some_and(|i| library.accepts(&i, &folder.id));
    if ui.is_rect_visible(rect) {
        let (fill, line) = if incoming {
            (p.sel_bg, Stroke::new(2.0, p.accent))
        } else if response.hovered() {
            (p.hover_bg, Stroke::new(1.0, p.border))
        } else {
            (p.window, Stroke::new(1.0, p.border_soft))
        };
        ui.painter().rect(rect, 6, fill, line, egui::StrokeKind::Inside);
        ui.painter().text(
            rect.min + vec2(16.0, 14.0),
            egui::Align2::LEFT_TOP,
            icons::FOLDER,
            font(34.0),
            p.accent,
        );
        let area = Rect::from_min_max(rect.min + vec2(16.0, 58.0), rect.max - vec2(12.0, 26.0));
        let clip = ui.painter().with_clip_rect(area);
        let galley = clip.layout(folder.name.clone(), font(15.0), p.text, area.width());
        clip.galley(area.min, galley, p.text);
        let count = books.iter().filter(|b| library.place(&b.id) == folder.id).count();
        let inner = library.folders_in(&folder.id).len();
        let mut footer = if count == 1 { t("1 book").to_owned() } else { tf("{count} books", &[("count", &count)]) };
        if inner > 0 {
            footer += &if inner == 1 { t(", 1 folder").to_owned() } else { tf(", {inner} folders", &[("inner", &inner)]) };
        }
        ui.painter().text(
            egui::pos2(rect.left() + 16.0, rect.bottom() - 16.0),
            egui::Align2::LEFT_CENTER,
            footer,
            font(11.5),
            p.text_weak,
        );
    }
    response.dnd_set_drag_payload(item.clone());
    if let Some(dropped) = response.dnd_release_payload::<Item>() {
        action = Some(CardAction::Move((*dropped).clone(), folder.id.clone()));
    } else if response.clicked() {
        action = Some(CardAction::OpenFolder(folder.id.clone()));
    }
    response.context_menu(|ui| {
        if ui.button(t("Open")).clicked() {
            action = Some(CardAction::OpenFolder(folder.id.clone()));
            ui.close();
        }
        if ui.button(t("Rename…")).clicked() {
            action = Some(CardAction::RenameFolder(folder.id.clone(), folder.name.clone()));
            ui.close();
        }
        if let Some(a) = move_menu(ui, &item, &folder.parent, library) {
            action = Some(a);
        }
        ui.separator();
        if ui.button(t("Delete…")).clicked() {
            action = Some(CardAction::DeleteFolder(folder.id.clone(), folder.name.clone()));
            ui.close();
        }
    });
    action
}

fn book_card(
    ui: &mut Ui,
    info: &BookInfo,
    icon: Option<&egui::TextureHandle>,
    library: &Library,
) -> Option<CardAction> {
    let p = pal(ui);
    let mut action = None;
    let (rect, response) = ui.allocate_exact_size(vec2(210.0, 120.0), Sense::click_and_drag());
    if ui.is_rect_visible(rect) {
        let glass = if response.is_pointer_button_down_on() {
            &p.btn_down
        } else if response.hovered() {
            &p.btn_hot
        } else {
            &p.btn
        };
        theme::paint_glass(ui.painter(), rect, glass);
        let spine = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(9.0, rect.height() - 2.0));
        let round = glass.round.saturating_sub(1);
        let corners = egui::CornerRadius { nw: round, sw: round, ne: 0, se: 0 };
        ui.painter().rect_filled(spine, corners, p.accent);

        let mut text_area =
            Rect::from_min_max(rect.min + vec2(22.0, 12.0), rect.max - vec2(12.0, 30.0));
        if icon.is_some() {
            let spot = Rect::from_min_size(text_area.min, vec2(44.0, 44.0));
            theme::paint_book_icon(ui, spot, icon, p.text);
            text_area.min.x += 54.0;
        }
        let clip = ui.painter().with_clip_rect(text_area);
        let galley = clip.layout(info.title.clone(), font(15.0), p.text, text_area.width());
        clip.galley(text_area.min, galley, p.text);

        let pages = if info.pages == 1 { t("1 page").to_owned() } else { tf("{n} pages", &[("n", &info.pages)]) };
        let footer = format!("{pages} - {}", book::ago(info.modified));
        ui.painter().text(
            egui::pos2(rect.left() + 22.0, rect.bottom() - 16.0),
            egui::Align2::LEFT_CENTER,
            footer,
            font(11.5),
            p.text_weak,
        );
    }
    let item = Item::Book(info.id.clone());
    response.dnd_set_drag_payload(item.clone());
    if response.clicked() {
        action = Some(CardAction::Open(info.id.clone()));
    }
    response.context_menu(|ui| {
        if ui.button(t("Open")).clicked() {
            action = Some(CardAction::Open(info.id.clone()));
            ui.close();
        }
        if ui.button(t("Rename…")).clicked() {
            action = Some(CardAction::Rename(info.id.clone(), info.title.clone()));
            ui.close();
        }
        if ui.button(t("Choose icon…")).clicked() {
            action = Some(CardAction::ChooseIcon(info.id.clone()));
            ui.close();
        }
        if !info.icon.is_empty() && ui.button(t("Remove icon")).clicked() {
            action = Some(CardAction::RemoveIcon(info.id.clone()));
            ui.close();
        }
        if let Some(a) = move_menu(ui, &item, library.place(&info.id), library) {
            action = Some(a);
        }
        ui.separator();
        if ui.button(t("Delete…")).clicked() {
            action = Some(CardAction::Delete(info.id.clone(), info.title.clone()));
            ui.close();
        }
    });
    action
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Network traffic and autosave run here rather than in `ui` so they
        // keep going while the window is hidden or minimized.
        self.poll_join();
        if let Some(layout) = self.layout_watcher.watch(ctx, self.settings.seen_layout) {
            self.settings.seen_layout = layout;
            self.settings.save();
            // Not something the user changed, so not an unsaved change either.
            if let Some(Dialog::Settings(window)) = &mut self.dialog {
                window.draft.seen_layout = layout;
            }
        }
        if let Some(editor) = &mut self.editor {
            editor.pump(ctx, &self.settings);
        }
        // A session we had joined is over: say why and return to the books.
        let over = self.editor.as_mut().and_then(|editor| editor.session_over.take());
        if let Some(reason) = over {
            self.close_editor();
            self.message(
                t("Session ended"),
                format!("{}\n\n{}", t(&reason), t("Your copy of the book is saved in your books.")),
            );
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.scale_shortcuts(&ctx);

        let mut close = false;
        if let Some(editor) = &mut self.editor {
            editor.canvas.keys_enabled = self.dialog.is_none();
            let out = editor.ui(ui, &mut self.settings);
            if out.settings_changed {
                self.settings.save();
            }
            if let Some(dialog) = out.dialog {
                self.dialog = Some(dialog);
            }
            close = out.close;
        } else {
            self.library_ui(ui);
        }
        if close {
            self.close_editor();
        }

        self.show_dialog(&ctx);
    }
}
