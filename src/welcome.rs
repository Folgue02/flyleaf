//! The short setup shown the first time the app starts: language, who you
//! are, and how the app looks. It uses the same pages as the settings window,
//! but shows each choice straight away.

use egui::{Align, Context, Layout, RichText, ScrollArea, Ui, vec2};

use crate::i18n::{Language, t, tf};
use crate::settings::Settings;
use crate::settings_dialog::SettingsDialog;
use crate::theme::{self, Avatars};

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Language,
    Profile,
    Look,
}

impl Step {
    const ALL: [Step; 3] = [Step::Language, Step::Profile, Step::Look];

    fn title(self) -> &'static str {
        match self {
            Step::Language => t("Choose your language"),
            Step::Profile => t("Who are you?"),
            Step::Look => t("Choose how Flyleaf looks"),
        }
    }
}

pub struct Welcome {
    pages: SettingsDialog,
    step: usize,
}

impl Welcome {
    pub fn new(settings: &Settings) -> Self {
        Self { pages: SettingsDialog::new(settings), step: 0 }
    }

    /// Returns the settings once the user is done. `current` holds what may
    /// change outside of this window.
    pub fn show(&mut self, ctx: &Context, current: &Settings, avatars: &mut Avatars) -> Option<Settings> {
        self.pages.take_picture();
        let draft = &mut self.pages.draft;
        draft.scale = current.scale;
        draft.seen_layout = current.seen_layout;
        let before = (draft.language, draft.theme, draft.look);

        let screen = ctx.content_rect();
        let width = (screen.width() - 60.0).clamp(300.0, 540.0);
        let height = (screen.height() - 190.0).clamp(100.0, 270.0);
        let step = Step::ALL[self.step];
        let mut done = false;

        theme::fixed_dialog(ctx, "dlg-welcome", t("Welcome to Flyleaf"), width, |ui| {
            ui.horizontal(|ui| {
                let logo = include_bytes!("../packaging/icons/flyleaf-128.png");
                if let Some(logo) = avatars.get(ui.ctx(), logo) {
                    let (spot, _) = ui.allocate_exact_size(vec2(48.0, 48.0), egui::Sense::hover());
                    egui::Image::from_texture(&logo).paint_at(ui, spot);
                    ui.add_space(4.0);
                }
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(step.title()).size(18.0).strong());
                    let later = t("You can change all of this later in the settings.");
                    ui.label(RichText::new(later).size(11.5).weak());
                });
            });
            ui.add_space(8.0);

            // A fixed block, so that the window keeps its size between steps.
            let (body, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
            let mut inside = ui.new_child(egui::UiBuilder::new().id_salt("welcome-step").max_rect(body));
            inside.shrink_clip_rect(body);
            ScrollArea::vertical().id_salt(("welcome", self.step)).auto_shrink([false, false]).show(
                &mut inside,
                |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    match step {
                        Step::Language => self.languages(ui),
                        Step::Profile => self.pages.profile(ui, avatars),
                        Step::Look => self.pages.look(ui),
                    }
                },
            );
            done = self.buttons(ui);
        });

        let draft = &mut self.pages.draft;
        if before != (draft.language, draft.theme, draft.look) {
            draft.apply(ctx);
            ctx.request_repaint();
        }
        done.then(|| {
            if draft.name.trim().is_empty() {
                draft.name = t("Guest").to_owned();
            }
            draft.welcomed = true;
            draft.clone()
        })
    }

    fn languages(&mut self, ui: &mut Ui) {
        let chosen = &mut self.pages.draft.language;
        let automatic = tf("Automatic · {name}", &[("name", &Language::of_computer().name())]);
        theme::radio(ui, chosen, None, &automatic);
        for language in Language::ALL {
            theme::radio(ui, chosen, Some(language), language.name());
        }
    }

    /// Skip at the left, the steps in the middle, Back and Next at the right.
    /// Returns whether the user is done.
    fn buttons(&mut self, ui: &mut Ui) -> bool {
        let p = theme::pal(ui);
        let last = self.step + 1 == Step::ALL.len();
        let mut done = false;
        ui.add_space(6.0);
        let row = vec2(ui.available_width(), p.row_height);
        let (area, _) = ui.allocate_exact_size(row, egui::Sense::hover());
        let place = |layout| egui::UiBuilder::new().max_rect(area).layout(layout);

        if !last {
            let mut left = ui.new_child(place(Layout::left_to_right(Align::Center)).id_salt("welcome-left"));
            done |= theme::button(&mut left, t("Skip")).clicked();
        }
        for i in 0..Step::ALL.len() {
            let x = area.center().x + (i as f32 - 1.0) * 14.0;
            let color = if i == self.step { p.accent } else { p.border };
            ui.painter().circle_filled(egui::pos2(x, area.center().y), 3.5, color);
        }
        let mut right = ui.new_child(place(Layout::right_to_left(Align::Center)).id_salt("welcome-right"));
        if theme::main_button(&mut right, if last { t("Start") } else { t("Next") }).clicked() {
            if last {
                done = true;
            } else {
                self.step += 1;
            }
        }
        if self.step > 0 && theme::button(&mut right, t("Back")).clicked() {
            self.step -= 1;
        }
        done
    }
}
