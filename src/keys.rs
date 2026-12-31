//! Tool shortcuts and keyboard layouts.
//!
//! Shortcuts belong to a key's position, not to the letter printed on it, so
//! the default row of tools stays under the left hand on every keyboard. The
//! layout only decides which letter is shown for a position.

use std::collections::BTreeMap;

use egui::{Event, Key};
use egui_phosphor::regular as icons;
use serde::{Deserialize, Serialize};

use crate::canvas::Tool;
use crate::i18n::t;

/// Something a key can do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Tool(Tool),
    Delete,
}

impl Action {
    pub fn all() -> impl Iterator<Item = Action> {
        Tool::ALL
            .into_iter()
            .map(Action::Tool)
            .chain([Action::Delete])
            .chain(Tool::WIDGETS.into_iter().map(Action::Tool))
    }

    /// The heading this action is listed under in the settings.
    pub fn group(self) -> Group {
        match self {
            Action::Delete | Action::Tool(Tool::Select | Tool::Pan) => Group::Moving,
            Action::Tool(Tool::Pen | Tool::Eraser | Tool::Fill) => Group::Drawing,
            Action::Tool(Tool::Rect | Tool::Ellipse | Tool::Diamond | Tool::Line | Tool::Arrow | Tool::Grid) => Group::Shapes,
            Action::Tool(Tool::Text | Tool::Doc) => Group::Writing,
            Action::Tool(_) => Group::Widgets,
        }
    }

    /// Stable name used in the settings file.
    fn id(self) -> String {
        match self {
            Action::Tool(tool) => format!("{tool:?}"),
            Action::Delete => "Delete".to_owned(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Action::Tool(Tool::Pan) => t("Pan"),
            Action::Tool(Tool::Select) => t("Select"),
            Action::Tool(tool) => tool.name(),
            Action::Delete => t("Delete selection"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Action::Tool(tool) => tool.icon(),
            Action::Delete => icons::TRASH,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Moving,
    Drawing,
    Shapes,
    Writing,
    Widgets,
}

impl Group {
    pub const ALL: [Group; 5] =
        [Group::Moving, Group::Drawing, Group::Shapes, Group::Writing, Group::Widgets];

    pub fn name(self) -> &'static str {
        match self {
            Group::Moving => t("Moving and selecting"),
            Group::Drawing => t("Drawing"),
            Group::Shapes => t("Shapes and lines"),
            Group::Writing => t("Writing"),
            Group::Widgets => t("Interface widgets"),
        }
    }
}

/// Which position triggers which action. Actions that are absent have no
/// shortcut.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(transparent)]
pub struct Keymap(BTreeMap<String, String>);

impl Default for Keymap {
    /// The toolbar, in order: 1-5, then the five keys below, then A, S and G.
    fn default() -> Self {
        const KEYS: [Key; 13] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Q,
            Key::W,
            Key::E,
            Key::R,
            Key::T,
            Key::A,
            Key::S,
            Key::G,
        ];
        let mut map = Keymap(BTreeMap::new());
        for (tool, key) in Tool::ALL.into_iter().zip(KEYS) {
            map.bind(Action::Tool(tool), key);
        }
        map.bind(Action::Delete, Key::X);
        map
    }
}

impl Keymap {
    pub fn key_of(&self, action: Action) -> Option<Key> {
        self.0.get(&action.id()).and_then(|name| Key::from_name(name))
    }

    pub fn action_at(&self, key: Key) -> Option<Action> {
        Action::all().find(|a| self.key_of(*a) == Some(key))
    }

    /// Put an action on a key. If the key was taken, the two trade places.
    pub fn bind(&mut self, action: Action, key: Key) {
        let before = self.key_of(action);
        if let Some(other) = self.action_at(key).filter(|other| *other != action) {
            match before {
                Some(before) => self.0.insert(other.id(), before.name().to_owned()),
                None => self.0.remove(&other.id()),
            };
        }
        self.0.insert(action.id(), key.name().to_owned());
    }

    /// Give an action that is new in this version its default key, unless the
    /// user has something else there.
    pub fn introduce(&mut self, action: Action) {
        if let Some(key) = Keymap::default().key_of(action) {
            if self.key_of(action).is_none() && self.action_at(key).is_none() {
                self.bind(action, key);
            }
        }
    }

    /// Hand the key of an action that no longer exists to the one that took
    /// its place.
    pub fn inherit(&mut self, gone: &str, action: Action) {
        if let Some(key) = self.0.remove(gone) {
            self.0.insert(action.id(), key);
        }
    }

    pub fn unbind(&mut self, action: Action) {
        self.0.remove(&action.id());
    }

    /// The actions whose keys were pressed this frame.
    pub fn pressed(&self, ctx: &egui::Context) -> Vec<Action> {
        ctx.input(|i| i.events.iter().filter_map(pressed_position).collect::<Vec<_>>())
            .into_iter()
            .filter_map(|key| self.action_at(key))
            .collect()
    }
}

/// The position of a key that was just pressed on its own.
pub fn pressed_position(event: &Event) -> Option<Key> {
    match event {
        Event::Key { key, physical_key, pressed: true, repeat: false, modifiers }
            if !modifiers.command && !modifiers.ctrl && !modifiers.alt =>
        {
            Some(physical_key.unwrap_or(*key))
        }
        _ => None,
    }
}

/// The positions that can hold a shortcut, named after a US keyboard.
pub const ROWS: [&[Key]; 4] = [
    &[
        Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8,
        Key::Num9, Key::Num0, Key::Minus, Key::Equals,
    ],
    &[
        Key::Q, Key::W, Key::E, Key::R, Key::T, Key::Y, Key::U, Key::I, Key::O, Key::P,
        Key::OpenBracket, Key::CloseBracket,
    ],
    &[
        Key::A, Key::S, Key::D, Key::F, Key::G, Key::H, Key::J, Key::K, Key::L, Key::Semicolon,
        Key::Quote,
    ],
    &[
        Key::Z, Key::X, Key::C, Key::V, Key::B, Key::N, Key::M, Key::Comma, Key::Period,
        Key::Slash,
    ],
];

pub fn bindable(key: Key) -> bool {
    ROWS.iter().any(|row| row.contains(&key))
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Layout {
    English,
    German,
    French,
    Spanish,
    Dvorak,
    Colemak,
}

impl Layout {
    pub const ALL: [Layout; 6] = [
        Layout::English,
        Layout::German,
        Layout::French,
        Layout::Spanish,
        Layout::Dvorak,
        Layout::Colemak,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Layout::English => t("English (QWERTY)"),
            Layout::German => t("German (QWERTZ)"),
            Layout::French => t("French (AZERTY)"),
            Layout::Spanish => t("Spanish (QWERTY)"),
            Layout::Dvorak => "Dvorak",
            Layout::Colemak => "Colemak",
        }
    }

    /// What is printed on each position of `ROWS`.
    fn rows(self) -> [&'static str; 4] {
        match self {
            Layout::English => ["1234567890-=", "QWERTYUIOP[]", "ASDFGHJKL;'", "ZXCVBNM,./"],
            Layout::German => ["1234567890ß´", "QWERTZUIOPÜ+", "ASDFGHJKLÖÄ", "YXCVBNM,.-"],
            Layout::French => ["1234567890)=", "AZERTYUIOP^$", "QSDFGHJKLMÙ", "WXCVBN,;:!"],
            Layout::Spanish => ["1234567890'¡", "QWERTYUIOP`+", "ASDFGHJKLÑ´", "ZXCVBNM,.-"],
            Layout::Dvorak => ["1234567890[]", "',.PYFGCRL/=", "AOEUIDHTNS-", ";QJKXBMWVZ"],
            Layout::Colemak => ["1234567890-=", "QWFPGJLUY;[]", "ARSTDHNEIO'", "ZXCVBKM,./"],
        }
    }

    /// The character printed on a position.
    pub fn label(self, key: Key) -> String {
        for (keys, printed) in ROWS.iter().zip(self.rows()) {
            if let Some(i) = keys.iter().position(|k| *k == key) {
                return printed.chars().nth(i).map(String::from).unwrap_or_default();
            }
        }
        key.symbol_or_name().to_owned()
    }

    fn agrees(self, seen: &BTreeMap<Key, String>) -> bool {
        seen.iter().all(|(key, typed)| self.label(*key) == *typed)
    }
}

/// Works out the keyboard layout from what gets typed, since no operating
/// system reports it in a common way: each key press says both where the key
/// is and which character came out.
#[derive(Default)]
pub struct LayoutWatcher {
    seen: BTreeMap<Key, String>,
}

impl LayoutWatcher {
    /// Returns the new layout when the typing no longer fits `current`.
    pub fn watch(&mut self, ctx: &egui::Context, current: Layout) -> Option<Layout> {
        let typed: Vec<(Key, String)> = ctx.input(|i| {
            i.events
                .windows(2)
                .filter_map(|pair| match pair {
                    [
                        Event::Key { physical_key: Some(key), pressed: true, modifiers, .. },
                        Event::Text(text),
                    ] if modifiers.is_none() && text.chars().count() == 1 => {
                        Some((*key, text.to_uppercase()))
                    }
                    _ => None,
                })
                .collect()
        });
        let mut found = None;
        for (key, text) in typed {
            // The number row types symbols on some layouts, and the number pad
            // shares its punctuation keys, so neither says anything reliable.
            let telling = ROWS[1..].iter().any(|row| row.contains(&key))
                && !matches!(key, Key::Comma | Key::Period | Key::Slash);
            if !telling {
                continue;
            }
            self.seen.insert(key, text.clone());
            let now = found.unwrap_or(current);
            if now.agrees(&self.seen) {
                continue;
            }
            match Layout::ALL.into_iter().find(|l| l.agrees(&self.seen)) {
                Some(layout) => found = Some(layout),
                None => {
                    // The layout was probably switched: start again from here.
                    self.seen.clear();
                    self.seen.insert(key, text);
                    found = Layout::ALL.into_iter().find(|l| l.agrees(&self.seen)).or(found);
                }
            }
        }
        found.filter(|layout| *layout != current)
    }
}
