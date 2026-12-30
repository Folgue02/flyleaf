//! The finder at the top of the window: type a few letters of a page or an
//! action, and press Enter.

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Area, Color32, Context, Frame, Key, Margin, Modifiers, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2};

use crate::fuzzy;
use crate::i18n::t;
use crate::settings::Look;
use crate::theme::{self, pal};

/// More than anybody reads through; typing another letter is quicker.
const MOST: usize = 100;

pub struct Entry<T> {
    pub icon: &'static str,
    pub name: String,
    /// Where it belongs, such as the sections a page is in. Searched as well.
    pub place: String,
    /// Its shortcut.
    pub keys: String,
    pub value: T,
}

struct Found {
    entry: usize,
    /// Matched characters of "place/name".
    letters: Vec<usize>,
}

pub struct Finder<T> {
    hint: &'static str,
    entries: Vec<Entry<T>>,
    query: String,
    found: Vec<Found>,
    chosen: usize,
    /// Something was typed or another row was chosen.
    pub touched: bool,
    /// The chosen row has to be brought into view.
    moved: bool,
}

pub enum Outcome {
    Open,
    Cancelled,
    /// Go with the chosen row.
    Chosen,
}

impl<T> Finder<T> {
    /// Without anything typed, the entries are listed in the order given.
    pub fn new(hint: &'static str, entries: Vec<Entry<T>>) -> Self {
        let mut finder =
            Self { hint, entries, query: String::new(), found: Vec::new(), chosen: 0, touched: false, moved: false };
        finder.search();
        finder
    }

    /// The value of the chosen row.
    pub fn chosen(&self) -> Option<&T> {
        self.found.get(self.chosen).map(|found| &self.entries[found.entry].value)
    }

    fn search(&mut self) {
        let mut scored: Vec<(i32, Found)> = Vec::new();
        for (entry, e) in self.entries.iter().enumerate() {
            let text = format!("{}/{}", e.place, e.name);
            let name_at = e.place.chars().count() + 1;
            if let Some((score, letters)) = fuzzy::find(&self.query, &text, name_at) {
                let score = if self.query.trim().is_empty() { 0 } else { score };
                scored.push((score, Found { entry, letters }));
            }
        }
        scored.sort_by_key(|(score, _)| -score);
        self.found = scored.into_iter().map(|(_, found)| found).take(MOST).collect();
        self.chosen = 0;
    }

    fn go(&mut self, steps: isize) {
        if steps != 0 && !self.found.is_empty() {
            self.chosen = (self.chosen as isize + steps).rem_euclid(self.found.len() as isize) as usize;
            self.touched = true;
            self.moved = true;
        }
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let p = theme::pal_ctx(ctx);
        // Before the text field sees them.
        let (steps, enter) = ctx.input_mut(|i| {
            let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
            (count(Key::ArrowDown) - count(Key::ArrowUp), count(Key::Enter) > 0)
        });

        let id = egui::Id::unique("finder");
        let screen = ctx.content_rect();
        let width = (screen.width() - 40.0).clamp(200.0, 560.0);
        let frame = Frame::new()
            .fill(p.window)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(p.window_round)
            .inner_margin(Margin::same(8))
            .shadow(egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(90) });
        let area: Area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 48.0));
        // Only a light veil: the page behind is a preview.
        let modal = egui::Modal::new(id).area(area).backdrop_color(Color32::from_black_alpha(30)).frame(frame);
        let modal = modal.show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.0;
            let field = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text(self.hint)
                    .font(theme::font(15.0))
                    .margin(Margin::symmetric(8, 6))
                    .desired_width(f32::INFINITY),
            );
            if !field.has_focus() {
                field.request_focus();
            }
            if field.changed() {
                self.search();
                self.touched = true;
                self.moved = true;
            }
            self.go(steps);
            self.list(ui, (screen.height() - 160.0).clamp(80.0, 392.0))
        });
        if modal.inner || (enter && self.chosen().is_some()) {
            Outcome::Chosen
        } else if modal.should_close() {
            Outcome::Cancelled
        } else {
            Outcome::Open
        }
    }

    /// Returns whether a row was clicked.
    fn list(&mut self, ui: &mut Ui, height: f32) -> bool {
        if self.found.is_empty() {
            ui.label(RichText::new(t("Nothing found")).color(pal(ui).text_weak));
            return false;
        }
        let moved = std::mem::take(&mut self.moved);
        let mut clicked = None;
        ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, found) in self.found.iter().enumerate() {
                let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                if i == self.chosen && moved {
                    row.scroll_to_me(None);
                }
                if ui.is_rect_visible(rect) {
                    paint_row(ui, rect, &self.entries[found.entry], &found.letters, i == self.chosen, row.hovered());
                }
                if row.clicked() {
                    clicked = Some(i);
                }
            }
        });
        if let Some(i) = clicked {
            self.chosen = i;
        }
        clicked.is_some()
    }
}

fn paint_row<T>(ui: &Ui, rect: egui::Rect, entry: &Entry<T>, letters: &[usize], chosen: bool, hovered: bool) {
    let p = pal(ui);
    let round = if p.look == Look::Classic { 2 } else { p.btn.round };
    if chosen {
        ui.painter().rect_filled(rect, round, p.sel_bg);
    } else if hovered {
        ui.painter().rect_filled(rect, round, p.hover_bg);
    }
    let y = rect.center().y;
    let painter = ui.painter();
    painter.text(egui::pos2(rect.left() + 18.0, y), Align2::CENTER_CENTER, entry.icon, theme::font(15.0), p.text_weak);
    let keys = painter.text(
        egui::pos2(rect.right() - 10.0, y),
        Align2::RIGHT_CENTER,
        &entry.keys,
        theme::font(12.0),
        p.text_weak,
    );

    // The name, then where it is, with the matched letters picked out.
    let mut job = LayoutJob::default();
    let mut write = |text: &str, first: usize, size: f32, color: Color32| {
        for (i, c) in text.chars().enumerate() {
            let hit = letters.binary_search(&(first + i)).is_ok();
            let format = TextFormat {
                font_id: theme::font(size),
                color: if hit { p.accent } else { color },
                underline: if hit { Stroke::new(1.0, p.accent) } else { Stroke::NONE },
                valign: egui::Align::Center,
                ..Default::default()
            };
            job.append(c.encode_utf8(&mut [0; 4]), 0.0, format);
        }
    };
    write(&entry.name, entry.place.chars().count() + 1, 13.5, p.text);
    if !entry.place.is_empty() {
        write("   ", usize::MAX / 2, 12.0, p.text_weak);
        write(&entry.place, 0, 12.0, p.text_weak);
    }
    let left = rect.left() + 34.0;
    job.wrap = TextWrapping::truncate_at_width((keys.left() - 10.0 - left).max(0.0));
    let galley = painter.layout_job(job);
    painter.galley(egui::pos2(left, y - galley.size().y / 2.0), galley, p.text);
}
