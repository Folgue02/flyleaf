//! How the books on this computer are organized into folders. This is kept
//! apart from the books themselves: sharing a book never shares, or changes,
//! where somebody keeps it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::book::new_id;
use crate::settings::books_dir;

/// Something that can be put in a folder.
#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Book(String),
    Folder(String),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// Id of the folder this one is in; empty at the top.
    #[serde(default)]
    pub parent: String,
}

/// Folder ids are used throughout; the empty id is the top of the library.
#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Library {
    folders: Vec<Folder>,
    /// Book id to folder id. Books that are absent are at the top.
    places: BTreeMap<String, String>,
}

fn path() -> PathBuf {
    books_dir().join("library.json")
}

impl Library {
    pub fn load() -> Self {
        let Ok(bytes) = std::fs::read(path()) else { return Self::default() };
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // Keep an unreadable file for rescue instead of overwriting it.
            let _ = std::fs::rename(path(), path().with_extension("json.broken"));
            Self::default()
        })
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let tmp = path().with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, path());
            }
        }
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The folders directly inside another, by name.
    pub fn folders_in(&self, parent: &str) -> Vec<Folder> {
        let mut out: Vec<Folder> =
            self.folders.iter().filter(|f| self.parent_of(f) == parent).cloned().collect();
        out.sort_by_key(|f| f.name.to_lowercase());
        out
    }

    fn parent_of<'a>(&self, folder: &'a Folder) -> &'a str {
        if self.folder(&folder.parent).is_some() { &folder.parent } else { "" }
    }

    /// The folder a book is in.
    pub fn place(&self, book: &str) -> &str {
        self.places.get(book).map(String::as_str).filter(|id| self.folder(id).is_some()).unwrap_or("")
    }

    /// The folders leading to `id`, outermost first, ending with itself.
    pub fn trail(&self, id: &str) -> Vec<Folder> {
        let mut out: Vec<Folder> = Vec::new();
        let mut at = id;
        while let Some(folder) = self.folder(at) {
            if out.iter().any(|f| f.id == folder.id) {
                break;
            }
            out.push(folder.clone());
            at = &folder.parent;
        }
        out.reverse();
        out
    }

    /// The trail as text, such as "School / Maths".
    pub fn trail_name(&self, id: &str) -> String {
        self.trail(id).iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(" / ")
    }

    /// Every folder with its full name, sorted.
    pub fn all(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> =
            self.folders.iter().map(|f| (f.id.clone(), self.trail_name(&f.id))).collect();
        out.sort_by_key(|(_, name)| name.to_lowercase());
        out
    }

    pub fn add(&mut self, name: &str, parent: &str) {
        self.folders.push(Folder { id: new_id(), name: name.to_owned(), parent: parent.to_owned() });
        self.save();
    }

    pub fn rename(&mut self, id: &str, name: &str) {
        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == id) {
            folder.name = name.to_owned();
        }
        self.save();
    }

    /// Whether an item may be put in a folder: not inside itself.
    pub fn accepts(&self, item: &Item, target: &str) -> bool {
        match item {
            Item::Book(_) => true,
            Item::Folder(id) => !self.trail(target).iter().any(|f| f.id == *id),
        }
    }

    pub fn put(&mut self, item: &Item, target: &str) {
        if !self.accepts(item, target) {
            return;
        }
        match item {
            Item::Book(id) if target.is_empty() => {
                self.places.remove(id);
            }
            Item::Book(id) => {
                self.places.insert(id.clone(), target.to_owned());
            }
            Item::Folder(id) => {
                if let Some(folder) = self.folders.iter_mut().find(|f| f.id == *id) {
                    folder.parent = target.to_owned();
                }
            }
        }
        self.save();
    }

    /// Remove a folder. What was in it moves to the folder around it; books
    /// are never deleted this way.
    pub fn remove(&mut self, id: &str) {
        let parent = self.folder(id).map(|f| self.parent_of(f).to_owned()).unwrap_or_default();
        self.folders.retain(|f| f.id != id);
        for folder in &mut self.folders {
            if folder.parent == id {
                folder.parent = parent.clone();
            }
        }
        for place in self.places.values_mut() {
            if place == id {
                *place = parent.clone();
            }
        }
        self.places.retain(|_, place| !place.is_empty());
        self.save();
    }

    /// Forget a book that was deleted.
    pub fn forget(&mut self, book: &str) {
        if self.places.remove(book).is_some() {
            self.save();
        }
    }
}
