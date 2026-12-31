//! Top level: which screen is showing (library or editor) and which dialog
//! is open on top of it.

use anyhow::Result;
use egui::{
    Align, CentralPanel, Context, Frame, Key, Layout, Margin, Panel, Rect,
    RichText, ScrollArea, Sense, TextEdit, Ui, vec2, Stroke,
};

use egui_phosphor::regular as icons;

use crate::book::{self, Book, BookInfo};
use crate::commands::{self, Command};
use crate::connections::Connections;
use crate::editor::{Editor, EditorOut};
use crate::finder::{self, Entry, Finder};
use crate::fit::{Part, Show, fit};
use crate::net::{ChatLine, Msg, NetEvent, Session};
use crate::pen::Pens;
use crate::picker::Picker;
use crate::i18n::{t, tf};
use crate::keys::LayoutWatcher;
use crate::library::{self, Folder, Item, Library};
use crate::settings::{Settings, ThemeChoice};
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

/// Ways out of a book. While it is shared, they are asked about first.
#[derive(Clone, Copy, PartialEq)]
enum Leaving {
    /// Back to the books.
    Book,
    /// By closing the window.
    App,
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
    /// Connect Claude, or a question to take to it.
    Claude(Box<Connections>),
    Message { title: String, text: String },
    Find(Box<Find>),
}

/// The finder for pages (or books), or the one for actions.
pub struct Find {
    finder: Finder<Goal>,
    actions: bool,
    /// The page that was open, to return to: moving through the list shows
    /// each page behind it.
    origin: Option<String>,
}

enum Goal {
    Page(String),
    Person(u64),
    Book(String),
    Action(Command),
}

fn new_book_dialog() -> Dialog {
    Dialog::Prompt {
        title: t("New book").to_owned(),
        label: t("Title").to_owned(),
        text: t("Untitled book").to_owned(),
        action: PromptAction::NewBook,
        focus: true,
    }
}

fn new_folder_dialog() -> Dialog {
    Dialog::Prompt {
        title: t("New folder").to_owned(),
        label: t("Name").to_owned(),
        text: String::new(),
        action: PromptAction::NewFolder,
        focus: true,
    }
}

fn join_dialog() -> Dialog {
    Dialog::Join { code: String::new(), password: String::new(), error: None }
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
    /// Asking whether to really leave a shared book. Apart from `dialog`,
    /// so that whatever is open there is still there after staying.
    leaving: Option<Leaving>,
    /// A join attempt in progress, before the book has arrived.
    joining: Option<Session>,
    /// Changes that arrived before the snapshot they build on.
    early_updates: Vec<Vec<u8>>,
    avatars: Avatars,
    layout_watcher: LayoutWatcher,
    /// Chooses the icon of the book with this id.
    icon_picker: Picker<(String, anyhow::Result<Vec<u8>>)>,
    pens: Pens,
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
        // Aside, as starting Claude Code can take a moment.
        std::thread::spawn(crate::assistants::tend_connections);
        let dialog = (!settings.welcomed).then(|| Dialog::Welcome(Box::new(Welcome::new(&settings))));
        Self {
            settings,
            books: book::list_books(),
            library: Library::load(),
            folder: String::new(),
            editor: None,
            dialog,
            leaving: None,
            joining: None,
            early_updates: Vec::new(),
            avatars: Avatars::default(),
            layout_watcher: LayoutWatcher::default(),
            icon_picker: Picker::default(),
            pens: Pens::new(cc),
        }
    }

    fn message(&mut self, title: &str, text: impl Into<String>) {
        self.dialog = Some(Dialog::Message { title: title.to_owned(), text: text.into() });
    }

    /// Remember where the open book is being left.
    fn remember_place(&mut self) {
        if let Some((editor, left)) = self.editor.as_ref().and_then(|e| Some((e, e.place()?))) {
            self.library.leave(&editor.book.id, left);
        }
    }

    fn show_editor(&mut self, mut editor: Editor) {
        self.remember_place();
        if let Some(left) = self.library.left(&editor.book.id) {
            editor.return_to(left);
        }
        self.editor = Some(Box::new(editor));
    }

    fn open_book(&mut self, id: &str) {
        match Book::load(id) {
            Ok(book) => self.show_editor(Editor::new(book, None, Vec::new())),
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

    /// Ctrl P finds a page (or a book, among the books) and Ctrl Shift P an
    /// action. The same keys close the finder again.
    fn find_shortcuts(&mut self, ctx: &Context) {
        // With Shift first: the other one would take it too.
        let pressed = |shortcut| ctx.input_mut(|i| i.consume_shortcut(shortcut));
        let actions = pressed(&commands::FIND_ACTION);
        if !actions && !pressed(&commands::FIND_PLACE) || self.leaving.is_some() {
            return;
        }
        let mut open = true;
        match &self.dialog {
            Some(Dialog::Find(find)) => {
                open = find.actions != actions;
                let origin = find.origin.clone();
                self.dialog = None;
                if let Some(editor) = &mut self.editor {
                    editor.page = origin;
                }
            }
            Some(_) => return,
            None => {}
        }
        if open {
            self.open_finder(ctx, actions);
        }
    }

    fn open_finder(&mut self, ctx: &Context, actions: bool) {
        fn goals<T>(entries: Vec<Entry<T>>, goal: impl Fn(T) -> Goal) -> Vec<Entry<Goal>> {
            let turn = |e: Entry<T>| Entry { icon: e.icon, name: e.name, place: e.place, keys: e.keys, value: goal(e.value) };
            entries.into_iter().map(turn).collect()
        }
        let (hint, entries) = match &self.editor {
            _ if actions => {
                let commands = self.editor.as_ref().map_or(Command::LIBRARY.to_vec(), |editor| editor.commands());
                let entry = |c: Command| c.entry(ctx, &self.settings, self.editor.is_some());
                (t("Find an action"), goals(commands.into_iter().map(entry).collect(), Goal::Action))
            }
            Some(editor) => {
                let mut entries = goals(editor.page_entries(), Goal::Page);
                let people = goals(editor.people_entries(), Goal::Person);
                let hint = if people.is_empty() { t("Find a page") } else { t("Find a page or a person") };
                entries.extend(people);
                (hint, entries)
            }
            None => {
                let entry = |b: &BookInfo| Entry {
                    icon: icons::NOTEBOOK,
                    name: b.title.clone(),
                    place: self.library.trail_name(self.library.place(&b.id)),
                    keys: String::new(),
                    value: Goal::Book(b.id.clone()),
                };
                (t("Find a book"), self.books.iter().map(entry).collect())
            }
        };
        let origin = self.editor.as_ref().and_then(|editor| editor.page.clone());
        self.dialog = Some(Dialog::Find(Box::new(Find { finder: Finder::new(hint, entries), actions, origin })));
    }

    fn run_command(&mut self, ctx: &Context, command: Command) {
        match command {
            Command::FindPlace => self.open_finder(ctx, false),
            Command::LightOrDark => {
                let dark = theme::pal_ctx(ctx).dark;
                self.settings.theme = if dark { ThemeChoice::Light } else { ThemeChoice::Dark };
                self.settings.save();
                self.settings.apply(ctx);
            }
            Command::Settings => {
                self.dialog = Some(Dialog::Settings(Box::new(SettingsDialog::new(&self.settings))));
            }
            Command::NewBook => self.dialog = Some(new_book_dialog()),
            Command::NewFolder => self.dialog = Some(new_folder_dialog()),
            Command::JoinBook => self.dialog = Some(join_dialog()),
            _ => {
                let Some(editor) = &mut self.editor else { return };
                let mut out = EditorOut::default();
                editor.run(ctx, command, &mut self.settings, &mut out);
                self.finish(out, ctx);
            }
        }
    }

    /// Do what the editor asked for.
    fn finish(&mut self, out: EditorOut, ctx: &Context) {
        if out.settings_changed {
            self.settings.save();
        }
        if let Some(dialog) = out.dialog {
            self.dialog = Some(dialog);
        } else if out.find {
            self.open_finder(ctx, false);
        }
        if out.close {
            if self.sharing() {
                self.leaving = Some(Leaving::Book);
            } else {
                self.close_editor();
            }
        }
    }

    /// Whether a book is open that is shared, by us or by somebody else.
    fn sharing(&self) -> bool {
        self.editor.as_ref().is_some_and(|editor| editor.session.is_some())
    }

    /// Ask before leaving a shared book.
    fn show_leaving(&mut self, ctx: &Context) {
        let Some(way) = self.leaving else { return };
        // The session may end by itself in the meantime.
        let Some(session) = self.editor.as_ref().and_then(|editor| editor.session.as_ref()) else {
            self.leaving = None;
            return;
        };
        let text = if !session.is_host {
            format!(
                "{}\n\n{}",
                t("You are working on a book somebody else is sharing. If you leave, you need the invite code to come back."),
                t("Your copy of the book is saved in the folder \"Shared books\"."),
            )
        } else if session.peers.is_empty() {
            t("You are sharing this book. If you leave, sharing stops and the invite code no longer works.").to_owned()
        } else {
            let names: Vec<&str> = session.peers.values().map(|peer| peer.name.as_str()).collect();
            tf(
                "You are sharing this book. If you leave, the session ends for everyone in it: {names}.",
                &[("names", &names.join(", "))],
            )
        };
        let (clicked, x) = theme::dialog(ctx, "dlg-leaving", t("Leave the shared book?"), 360.0, |ui| {
            ui.label(text);
            theme::dialog_buttons(ui, &["Leave", "Stay"])
        });
        if clicked == Some(0) {
            self.leaving = None;
            self.dialog = None;
            self.close_editor();
            if way == Leaving::App {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if clicked.is_some() || x {
            self.leaving = None;
        }
    }

    fn close_editor(&mut self) {
        self.remember_place();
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
        self.library.joined(&book.id);
        // Where the book is found after leaving.
        self.folder = self.library.place(&book.id).to_owned();
        self.show_editor(Editor::new(book, Some(session), chat));
        Ok(())
    }

    // ------------------------------------------------------------- library

    fn library_ui(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        self.library.translate();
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
        let mut command = None;
        Panel::top("lib-cmd").exact_size(40.0).frame(Frame::NONE).show_separator_line(false).show(
            ui,
            |ui| {
                theme::command_band(ui);
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    let buttons = [
                        (Command::NewBook, icons::NOTEBOOK, t("New book"), t("New book")),
                        (Command::NewFolder, icons::FOLDER_PLUS, t("New folder"), t("New folder")),
                        (
                            Command::JoinBook,
                            icons::USERS,
                            t("Join a shared book"),
                            t("Enter an invite code somebody sent you"),
                        ),
                    ];
                    let label = |(_, icon, name, _): &(Command, &str, &str, &str)| format!("{icon} {name}");
                    let width = |ui: &Ui, text: &str| theme::bar_button_width(ui, text).max(76.0);
                    let parts = buttons.each_ref().map(|button| Part {
                        full: width(ui, &label(button)),
                        small: width(ui, button.1),
                        menu: false,
                    });
                    let gap = ui.spacing().item_spacing.x;
                    let show = fit(&parts, &[2, 1, 0], gap, 0.0, ui.available_width() - 12.0);
                    for (button, show) in buttons.iter().zip(show) {
                        let text = if show == Show::Full { label(button) } else { button.1.to_owned() };
                        if theme::button(ui, &text).on_hover_text(button.3).clicked() {
                            command = Some(button.0);
                        }
                    }
                });
            },
        );
        if let Some(command) = command {
            self.run_command(&ui.ctx().clone(), command);
        }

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
                ui.horizontal_wrapped(|ui| {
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
                let text = if self.folder == library::SHARED {
                    t("Books that other people share with you appear here once you join them.")
                } else {
                    t("This folder is empty. Drag books onto it, or create one here.")
                };
                ui.label(RichText::new(text).color(p.text_weak));
                return;
            }
            // Only the folder for shared books, which is always there.
            if self.books.is_empty() && folders.len() == 1 {
                for folder in &folders {
                    action = folder_card(ui, folder, &self.library, &self.books);
                }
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
            Some(CardAction::ChooseIcon(id)) => {
                self.icon_picker.open_picture(ui.ctx(), move |file| (id, theme::square_picture(&file)));
            }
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
                        self.show_editor(Editor::new(book, None, Vec::new()));
                    }
                    Err(e) => self.message(t("Could not create the book"), e.to_string()),
                }
            }
            PromptAction::NewFolder => {
                self.library.add(text, &self.folder);
                if self.folder == library::SHARED {
                    // It takes no other folders: the new one is at the top.
                    self.folder.clear();
                }
            }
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
                    if matches!(outcome, Outcome::Apply) {
                        window.after_apply();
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

            Dialog::Find(find) => {
                let outcome = find.finder.show(ctx);
                // The chosen page shows behind the list; otherwise the page
                // that was open does.
                let shown = match find.finder.chosen() {
                    Some(Goal::Page(id)) if find.finder.touched && !matches!(outcome, finder::Outcome::Cancelled) => {
                        Some(id.clone())
                    }
                    _ => find.origin.clone(),
                };
                if let Some(editor) = &mut self.editor
                    && editor.page != shown
                {
                    editor.page = shown;
                    ctx.request_repaint();
                }
                close = !matches!(outcome, finder::Outcome::Open);
                if matches!(outcome, finder::Outcome::Chosen) {
                    match find.finder.chosen() {
                        Some(Goal::Page(id)) => {
                            if let Some(editor) = &mut self.editor {
                                editor.go_to(id);
                            }
                        }
                        Some(Goal::Person(id)) => {
                            if let Some(editor) = &mut self.editor {
                                editor.go_to_person(*id);
                            }
                        }
                        Some(Goal::Book(id)) => self.open_book(id),
                        Some(Goal::Action(command)) => self.run_command(ctx, *command),
                        None => {}
                    }
                    ctx.request_repaint();
                }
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

            Dialog::Claude(connections) => match &self.editor {
                None => close = true,
                Some(editor) => {
                    let book = editor.book.title();
                    let outline = editor.book.outline();
                    let page = editor.page.as_ref().and_then(|id| {
                        outline.iter().flat_map(|c| &c.pages).find(|page| &page.id == id)
                    });
                    // With the names the user has in front of them.
                    let names = [("book", &book as &dyn std::fmt::Display)];
                    let mut examples = vec![tf("Summarize my Flyleaf book \"{book}\".", &names)];
                    if let Some(page) = page {
                        let names = [names[0], ("page", &page.title)];
                        examples.insert(0, tf("What do you think of the page \"{page}\" in my Flyleaf book \"{book}\"?", &names));
                        examples.push(tf("What is missing on the page \"{page}\"? Leave comments on it.", &names));
                    }
                    let ready = connections.any_connected();
                    let (clicked, x) = theme::dialog(ctx, "dlg-claude", t("Ask Claude"), 480.0, |ui| {
                        let weak = pal(ui).text_weak;
                        let hint = |ui: &mut egui::Ui, text: &str| {
                            ui.label(RichText::new(text).size(12.0).color(weak));
                        };
                        if !ready {
                            ui.label(t("Connect Claude once and it can look at your books by itself. There is nothing to export."));
                            hint(ui, t("Claude will be able to look at the pages of all your books and leave comments. It cannot change your pages. Pages it looks at are sent to Claude."));
                            ui.add_space(4.0);
                        }
                        connections.show(ui);
                        if ready {
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("How to use it")).strong());
                            ui.label(t("Open Claude and ask about your books in your own words. For example:"));
                            for example in &examples {
                                example_line(ui, example);
                            }
                            hint(ui, t("Claude finds the book and the page by their names. Its comments appear under Comments."));
                        }
                        theme::dialog_buttons(ui, &["Close"])
                    });
                    close |= clicked.is_some();
                    close |= x;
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
                        let height = (ctx.content_rect().height() - 220.0).clamp(80.0, 300.0);
                        ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(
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
                                        // Only icons when there is little room.
                                        let small = ui.available_width() < 460.0;
                                        let button = |ui: &mut Ui, icon: &str, name: &str, tip: &str| {
                                            let label = if small { icon.to_owned() } else { format!("{icon} {name}") };
                                            theme::bar_button(ui, &label).on_hover_text(tip).clicked()
                                        };
                                        if button(ui, icons::TRASH, t("Delete"), t("Delete")) {
                                            cmd = Some(VersionCmd::Delete(v.id.clone()));
                                        }
                                        let tip = t("Save this version as a separate book");
                                        if button(ui, icons::COPY, t("Open as copy"), tip) {
                                            cmd = Some(VersionCmd::Fork(v.id.clone()));
                                        }
                                        let icon = icons::CLOCK_COUNTER_CLOCKWISE;
                                        if button(ui, icon, t("Restore"), t("Restore")) {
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

/// Something one could say to Claude: set off like a quotation, so that it
/// does not look like a field to fill in.
fn example_line(ui: &mut Ui, text: &str) {
    let p = pal(ui);
    let row = ui.horizontal(|ui| {
        ui.add_space(14.0);
        let text = RichText::new(text).italics().color(p.text_weak);
        ui.add(egui::Label::new(text).wrap());
    });
    let rect = row.response.rect;
    ui.painter().vline(rect.left() + 5.0, rect.y_range(), Stroke::new(2.0, p.border));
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
    let mut targets = vec![(String::new(), t("Your books").to_owned())];
    targets.extend(library.all());
    targets.retain(|(id, _)| id != now && library.accepts(item, id));
    if targets.is_empty() {
        return None;
    }
    ui.menu_button(t("Move to"), |ui| {
        for (id, name) in targets {
            if ui.button(name).clicked() {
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
    let fixed = folder.id == library::SHARED;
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
            if fixed { icons::USERS_THREE } else { icons::FOLDER },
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
    if !fixed {
        response.dnd_set_drag_payload(item.clone());
    }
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
        if fixed {
            return;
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

impl Drop for App {
    fn drop(&mut self) {
        self.remember_place();
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw_input: &mut egui::RawInput) {
        self.pens.feed(ctx, raw_input);
        crate::clip::prefer_pictures(raw_input);
    }

    fn on_exit(&mut self) {
        self.pens.stop();
    }

    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Network traffic and autosave run here rather than in `ui` so they
        // keep going while the window is hidden or minimized.
        self.poll_join();
        if ctx.input(|i| i.viewport().close_requested()) && self.sharing() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leaving = Some(Leaving::App);
        }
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
                format!("{}\n\n{}", t(&reason), t("Your copy of the book is saved in the folder \"Shared books\".")),
            );
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.scale_shortcuts(&ctx);
        self.find_shortcuts(&ctx);

        if let Some(editor) = &mut self.editor {
            editor.canvas.keys_enabled = self.dialog.is_none() && self.leaving.is_none();
            let out = editor.ui(ui, &mut self.settings);
            self.finish(out, &ctx);
        } else {
            // Only here, so that it never changes a book that is open.
            match self.icon_picker.take() {
                Some((id, Ok(png))) => self.set_book_icon(&id, png),
                Some((_, Err(e))) => self.message(t("That picture could not be used"), e.to_string()),
                None => {}
            }
            self.library_ui(ui);
        }

        self.show_dialog(&ctx);
        self.show_leaving(&ctx);
        self.pens.show_cursor(&ctx);
    }
}
