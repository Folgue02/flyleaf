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

/// Web browsers put a bit of HTML next to a picture that is copied. On
/// Wayland the window library takes that for text and never gets to the
/// picture, so pasting it is put right here.
#[cfg(target_os = "linux")]
pub fn prefer_pictures(input: &mut egui::RawInput) {
    for event in &mut input.events {
        if matches!(event, egui::Event::Paste(_))
            && let Some(picture) = picture_beside_markup()
        {
            *event = egui::Event::PasteImage(std::sync::Arc::new(picture));
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn prefer_pictures(_input: &mut egui::RawInput) {}

/// The picture on Wayland's clipboard, unless there is real text as well.
#[cfg(target_os = "linux")]
fn picture_beside_markup() -> Option<egui::ColorImage> {
    use std::io::Read;
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};

    // Fails on X11, where only real text counts as text anyway.
    let offered = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    let kind = picture_kind(|kind| offered.contains(kind))?;
    let (mut pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(kind)).ok()?;
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw()))
}

/// Which kind of picture to ask for, or none if the clipboard holds text or
/// files.
#[cfg(target_os = "linux")]
fn picture_kind(offers: impl Fn(&str) -> bool) -> Option<&'static str> {
    let text = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT", "text/uri-list"];
    if text.into_iter().any(&offers) {
        return None;
    }
    ["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"].into_iter().find(|kind| offers(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn pictures_win_over_markup_but_not_over_text() {
        let kind = |offered: &[&str]| picture_kind(|kind| offered.contains(&kind));
        assert_eq!(kind(&["text/html", "text/_moz_htmlinfo", "image/bmp", "image/png"]), Some("image/png"));
        assert_eq!(kind(&["text/html", "image/jpeg"]), Some("image/jpeg"));
        assert_eq!(kind(&["text/html", "text/plain", "image/png"]), None);
        assert_eq!(kind(&["text/uri-list", "image/png"]), None);
        assert_eq!(kind(&["text/html"]), None);
    }
}
