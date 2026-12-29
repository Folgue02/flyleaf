//! User preferences and on-disk locations.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::keys::{Action, Keymap, Layout};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

/// Which system the interface is styled after.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Look {
    /// The app's own, with a touch of Windows 7.
    #[default]
    Classic,
    Windows,
    Gtk,
    Mac,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Classic, Look::Windows, Look::Gtk, Look::Mac];

    pub fn name(self) -> &'static str {
        match self {
            Look::Classic => "Classic",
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
    pub show_grid: bool,
    pub chat_open: bool,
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
    pub show_cursors: bool,
    /// Show what others are drawing before they let go of the mouse.
    pub show_drafts: bool,
    pub keymap: Keymap,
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
            look: Look::Classic,
            show_grid: false,
            chat_open: true,
            show_minimap: true,
            show_widgets: true,
            message_sound: true,
            sound_volume: 1.0,
            scale: 1.0,
            text_size: 16.0,
            double_click_text: true,
            wheel_zooms: false,
            show_cursors: true,
            show_drafts: true,
            keymap: Keymap::default(),
            layout: None,
            seen_layout: Layout::English,
            avatar: Vec::new(),
        }
    }
}

fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("dev", "flyleaf", "Flyleaf")
}

/// The app used to be called Quire. Bring books and settings over from there,
/// once: nothing is touched when there is already something under this name.
pub fn adopt_old_data() {
    let (Some(old), Some(new)) =
        (directories::ProjectDirs::from("dev", "quire", "Quire"), project_dirs())
    else {
        return;
    };
    for (from, to) in [(old.data_dir(), new.data_dir()), (old.config_dir(), new.config_dir())] {
        if from.is_dir() && !to.exists() {
            if let Some(parent) = to.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::rename(from, to);
        }
    }
    // Book files were named after the app as well.
    for entry in std::fs::read_dir(new.data_dir().join("books")).into_iter().flatten().flatten() {
        let path = entry.path();
        let renamed = path.with_extension("flyleaf");
        if path.extension().is_some_and(|e| e == "quire") && !renamed.exists() {
            let _ = std::fs::rename(&path, renamed);
        }
    }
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
        let mut settings: Settings = std::fs::read(settings_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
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
