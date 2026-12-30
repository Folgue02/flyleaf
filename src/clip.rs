//! What was copied from a page, for pasting on any page of any book, also in
//! another Flyleaf window.
//!
//! The system's clipboard only gets the text of what was copied, so that
//! pasting in other apps gives something sensible. The things themselves wait
//! in a file, and are what is pasted for as long as the clipboard still holds
//! that same text.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::book::{Book, Element, ElementWire};
use crate::i18n::tf;

#[derive(Serialize, Deserialize)]
pub struct Clip {
    text: String,
    /// From the bottom to the top.
    elements: Vec<ElementWire>,
    /// The pictures among them, by the name they have in the elements.
    pictures: HashMap<String, String>,
}

fn file() -> PathBuf {
    crate::settings::books_dir().with_file_name("clipboard.json")
}

/// Keep these for pasting. Returns the text for the system's clipboard.
pub fn keep(book: &Book, elements: &[Element]) -> Result<String> {
    let texts: Vec<&str> = elements.iter().map(|el| el.text.trim()).filter(|text| !text.is_empty()).collect();
    let text = if texts.is_empty() {
        // Nothing can be pasted from an empty clipboard.
        tf("Copied from Flyleaf: {n}", &[("n", &elements.len())])
    } else {
        texts.join("\n").replace("\r\n", "\n")
    };
    let picture = |el: &Element| Some((el.blob.clone(), STANDARD.encode(book.blob(&el.blob)?)));
    let clip = Clip {
        text: text.clone(),
        elements: elements.iter().map(ElementWire::from).collect(),
        pictures: elements.iter().filter(|el| !el.blob.is_empty()).filter_map(picture).collect(),
    };
    let tmp = file().with_extension("json-tmp");
    std::fs::write(&tmp, serde_json::to_vec(&clip)?)?;
    std::fs::rename(&tmp, file())?;
    Ok(text)
}

/// What was copied, if this text from the clipboard stands for it.
pub fn recall(text: &str) -> Option<Clip> {
    let clip: Clip = serde_json::from_slice(&std::fs::read(file()).ok()?).ok()?;
    (clip.text.trim() == text.trim()).then_some(clip)
}

impl Clip {
    /// The things themselves, with their pictures added to `book`.
    pub fn unpack(&self, book: &mut Book) -> Vec<Element> {
        let mut names = HashMap::new();
        for (name, picture) in &self.pictures {
            if let Ok(bytes) = STANDARD.decode(picture) {
                names.insert(name, book.add_blob(bytes));
            }
        }
        let mut elements: Vec<Element> = self.elements.iter().filter_map(ElementWire::to_element).collect();
        for el in &mut elements {
            if let Some(name) = names.get(&el.blob) {
                el.blob = name.clone();
            }
        }
        elements
    }
}
