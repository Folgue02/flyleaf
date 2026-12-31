//! User preferences and on-disk locations.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::i18n::{Language, t};
use crate::keys::{Action, Keymap, Layout};
use crate::canvas::Tool;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

/// Which system the interface is styled after.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// The app's own, with a touch of Windows 7.
    Classic,
    Windows,
    Gtk,
    Mac,
}

impl Look {
    /// The one that belongs to the system the app is running on.
    pub const NATIVE: Look = if cfg!(target_os = "windows") {
        Look::Windows
    } else if cfg!(target_os = "macos") {
        Look::Mac
    } else {
        Look::Gtk
    };

    pub const ALL: [Look; 4] = [Look::Classic, Look::Windows, Look::Gtk, Look::Mac];

    pub fn name(self) -> &'static str {
        match self {
            Look::Classic => t("Classic"),
            Look::Windows => "Windows",
            Look::Gtk => "GTK (Linux)",
            Look::Mac => "macOS",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    /// Name shown to collaborators.
    pub name: String,
    /// Cursor / avatar colour shown to collaborators.
    pub color: [u8; 3],
    pub theme: ThemeChoice,
    pub look: Look,
    /// Has been through (or skipped) the setup at the first start.
    pub welcomed: bool,
    /// Language chosen by the user; `None` goes by the computer's.
    pub language: Option<Language>,
    pub show_grid: bool,
    pub chat_open: bool,
    /// The outline beside the page.
    pub show_outline: bool,
    pub show_minimap: bool,
    /// The widget palette beside the page.
    pub show_widgets: bool,
    /// Play a soft sound for chat messages that arrive while the window is
    /// not focused.
    pub message_sound: bool,
    /// Loudness of that sound; 1.0 is the designed level.
    pub sound_volume: f32,
    /// Scale of the whole interface.
    pub scale: f32,
    /// Size of newly written text on a page.
    pub text_size: f32,
    pub double_click_text: bool,
    /// The mouse wheel zooms the page instead of moving it.
    pub wheel_zooms: bool,
    /// Lines get thicker when the pen of a tablet is pressed harder.
    pub pen_pressure: bool,
    pub show_cursors: bool,
    /// Show what others are drawing before they let go of the mouse.
    pub show_drafts: bool,
    /// Colours mixed by the user, newest first.
    pub recent_colors: Vec<[u8; 3]>,
    pub keymap: Keymap,
    /// Which new shortcuts these settings have been given already.
    pub keymap_revision: u32,
    /// Keyboard layout chosen by the user; `None` goes by `seen_layout`.
    pub layout: Option<Layout>,
    /// Layout worked out from typing.
    pub seen_layout: Layout,
    /// Small PNG profile picture, kept in its own file. Empty means none.
    #[serde(skip)]
    pub avatar: Vec<u8>,
}

impl Default for Settings {
    fn default() -> Self {
        const COLORS: [[u8; 3]; 6] = [
            [0x2f, 0x7e, 0xd8],
            [0xd8, 0x4a, 0x38],
            [0x2e, 0x9e, 0x5b],
            [0x9b, 0x59, 0xb6],
            [0xe0, 0x8a, 0x1e],
            [0x1a, 0xa3, 0xa3],
        ];
        let pick = (rand::random::<u32>() as usize) % COLORS.len();
        Self {
            name: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "Guest".to_owned()),
            color: COLORS[pick],
            theme: ThemeChoice::System,
            look: Look::NATIVE,
            welcomed: false,
            language: None,
            show_grid: false,
            chat_open: true,
            show_outline: true,
            show_minimap: true,
            show_widgets: true,
            message_sound: true,
            sound_volume: 1.0,
            scale: 1.0,
            text_size: 16.0,
            double_click_text: true,
            wheel_zooms: false,
            pen_pressure: true,
            show_cursors: true,
            show_drafts: true,
            recent_colors: Vec::new(),
            keymap: Keymap::default(),
            keymap_revision: 4,
            layout: None,
            seen_layout: Layout::English,
            avatar: Vec::new(),
        }
    }
}

fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("dev", "flyleaf", "Flyleaf")
}

/// Where books live. Created on demand.
pub fn books_dir() -> PathBuf {
    let dir = project_dirs()
        .map(|d| d.data_dir().join("books"))
        .unwrap_or_else(|| PathBuf::from("flyleaf-books"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn settings_path() -> PathBuf {
    let dir = project_dirs()
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("settings.json")
}

fn avatar_path() -> PathBuf {
    settings_path().with_file_name("avatar.png")
}

impl Settings {
    pub fn load() -> Self {
        let saved: Option<serde_json::Value> =
            std::fs::read(settings_path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let revision = |v: &serde_json::Value| v.get("keymap_revision").and_then(|n| n.as_u64()).unwrap_or(0);
        let revision = saved.as_ref().map_or(u64::MAX, revision);
        // Settings from before there was a setup: not a first start.
        let older = saved.as_ref().is_some_and(|v| v.get("welcomed").is_none());
        let mut settings: Settings =
            saved.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        settings.welcomed |= older;
        if revision < 1 {
            settings.keymap.introduce(Action::Tool(Tool::Fill));
        }
        if revision < 2 {
            settings.keymap.introduce(Action::Tool(Tool::Doc));
        }
        if revision < 3 {
            settings.keymap.inherit("Note", Action::Tool(Tool::Doc));
        }
        if revision < 4 {
            settings.keymap.introduce(Action::Tool(Tool::Grid));
        }
        settings.keymap_revision = 4;
        settings.avatar = std::fs::read(avatar_path()).unwrap_or_default();
        settings
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(settings_path(), json);
        }
        if self.avatar.is_empty() {
            let _ = std::fs::remove_file(avatar_path());
        } else {
            let _ = std::fs::write(avatar_path(), &self.avatar);
        }
    }

    /// Make the interface look the way these settings say.
    pub fn apply(&self, ctx: &egui::Context) {
        crate::i18n::set(self.language.unwrap_or_else(Language::of_computer));
        crate::theme::apply(ctx, self.theme, self.look);
        // The app handles Ctrl +/- itself, so that the size is remembered.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.set_zoom_factor(self.scale.clamp(0.75, 1.75));
    }

    pub fn keyboard_layout(&self) -> Layout {
        self.layout.unwrap_or(self.seen_layout)
    }

    /// The label of the key that triggers an action, if it has one.
    pub fn key_label(&self, action: Action) -> Option<String> {
        self.keymap.key_of(action).map(|key| self.keyboard_layout().label(key))
    }

    pub fn color32(&self) -> egui::Color32 {
        egui::Color32::from_rgb(self.color[0], self.color[1], self.color[2])
    }
}
