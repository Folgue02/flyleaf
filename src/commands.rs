//! Everything the action finder (Ctrl+Shift+P) offers.

use egui::{Context, Key, KeyboardShortcut, Modifiers};
use egui_phosphor::regular as icons;

use crate::finder::Entry;
use crate::i18n::t;
use crate::keys::Action;
use crate::settings::Settings;

pub const COPY_PICTURE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::C);
pub const FIND_PLACE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
pub const FIND_ACTION: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::P);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    // Anywhere.
    FindPlace,
    LightOrDark,
    Settings,
    // Among the books.
    NewBook,
    NewFolder,
    JoinBook,
    // In a book.
    NewPage,
    RenamePage,
    MovePageUp,
    MovePageDown,
    DeletePage,
    NewSection,
    NewSubsection,
    RenameSection,
    DeleteSection,
    RenameBook,
    BookIcon,
    InsertPicture,
    Undo,
    Redo,
    SelectAll,
    CopySelection,
    CopyPicture,
    CutSelection,
    Paste,
    Duplicate,
    DeleteSelection,
    ZoomIn,
    ZoomOut,
    ResetView,
    Outline,
    Widgets,
    Grid,
    Minimap,
    Comments,
    Chat,
    Share,
    AskClaude,
    Versions,
    CloseBook,
    /// A tool, or anything else that can have its own key.
    Key(Action),
}

impl Command {
    /// Those that only need the app, not an open book.
    pub const LIBRARY: [Command; 6] = [
        Command::FindPlace,
        Command::NewBook,
        Command::NewFolder,
        Command::JoinBook,
        Command::LightOrDark,
        Command::Settings,
    ];

    pub fn entry(self, ctx: &Context, settings: &Settings, in_book: bool) -> Entry<Command> {
        use Command::*;
        let (icon, name) = match self {
            FindPlace if in_book => (icons::MAGNIFYING_GLASS, t("Go to page")),
            FindPlace => (icons::MAGNIFYING_GLASS, t("Go to book")),
            LightOrDark => (icons::MOON, t("Switch between light and dark")),
            Settings => (icons::GEAR, t("Settings")),
            NewBook => (icons::NOTEBOOK, t("New book")),
            NewFolder => (icons::FOLDER_PLUS, t("New folder")),
            JoinBook => (icons::USERS, t("Join a shared book")),
            NewPage => (icons::FILE, t("New page")),
            RenamePage => (icons::FILE, t("Rename page")),
            MovePageUp => (icons::FILE, t("Move page up")),
            MovePageDown => (icons::FILE, t("Move page down")),
            DeletePage => (icons::TRASH, t("Delete page")),
            NewSection => (icons::FOLDER_SIMPLE, t("New section")),
            NewSubsection => (icons::FOLDER_SIMPLE, t("New subsection")),
            RenameSection => (icons::FOLDER_SIMPLE, t("Rename section")),
            DeleteSection => (icons::TRASH, t("Delete section")),
            RenameBook => (icons::NOTEBOOK, t("Rename book")),
            BookIcon => (icons::NOTEBOOK, t("Choose an icon for this book")),
            InsertPicture => (icons::IMAGE, t("Insert a picture")),
            Undo => (icons::ARROW_U_UP_LEFT, t("Undo")),
            Redo => (icons::ARROW_U_UP_RIGHT, t("Redo")),
            SelectAll => (icons::SELECTION_ALL, t("Select all")),
            CopySelection => (icons::COPY, t("Copy")),
            CopyPicture => (icons::CAMERA, t("Copy as picture")),
            CutSelection => (icons::SCISSORS, t("Cut")),
            Paste => (icons::CLIPBOARD, t("Paste")),
            Duplicate => (icons::COPY, t("Duplicate")),
            DeleteSelection => (icons::TRASH, t("Delete selection")),
            ZoomIn => (icons::MAGNIFYING_GLASS_PLUS, t("Zoom in")),
            ZoomOut => (icons::MAGNIFYING_GLASS_MINUS, t("Zoom out")),
            ResetView => (icons::MAGNIFYING_GLASS, t("Reset the view")),
            Outline => (icons::SIDEBAR_SIMPLE, t("Show or hide the contents")),
            Widgets => (icons::SQUARES_FOUR, t("Show or hide the palette of interface widgets")),
            Grid => (icons::GRID_FOUR, t("Show or hide the page grid")),
            Minimap => (icons::MAP_TRIFOLD, t("Show or hide the minimap")),
            Comments => (icons::NOTE_PENCIL, t("Comments")),
            Chat => (icons::CHAT_CIRCLE_TEXT, t("Chat")),
            Share => (icons::SHARE_NETWORK, t("Share this book")),
            AskClaude => (icons::SPARKLE, t("Ask Claude")),
            Versions => (icons::CLOCK_COUNTER_CLOCKWISE, t("Versions")),
            CloseBook => (icons::CARET_LEFT, t("Back to your books")),
            Key(action) => (action.icon(), action.name()),
        };
        let command = |key| Some(KeyboardShortcut::new(Modifiers::COMMAND, key));
        let shortcut = match self {
            FindPlace => Some(FIND_PLACE),
            Undo => command(egui::Key::Z),
            Redo => command(egui::Key::Y),
            SelectAll => command(egui::Key::A),
            CopySelection => command(egui::Key::C),
            CopyPicture => Some(COPY_PICTURE),
            CutSelection => command(egui::Key::X),
            Paste => command(egui::Key::V),
            Duplicate => command(egui::Key::D),
            _ => None,
        };
        let keys = match self {
            Key(action) => settings.key_label(action),
            DeleteSelection => settings.key_label(Action::Delete),
            _ => shortcut.map(|shortcut| ctx.format_shortcut(&shortcut)),
        };
        let place = if let Key(action) = self { action.group().name() } else { "" };
        Entry { icon, name: name.to_owned(), place: place.to_owned(), keys: keys.unwrap_or_default(), value: self }
    }
}
