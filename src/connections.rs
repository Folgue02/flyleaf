//! The list of Claude apps on this computer, each with a button that connects
//! it to Flyleaf or disconnects it again. Shown in "Ask Claude" and in the
//! settings.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align, Layout, RichText, Ui, vec2};
use egui_phosphor::regular as icons;

use crate::assistants::{App, Status};
use crate::i18n::{t, tf};
use crate::theme::{self, pal};

pub struct Connections {
    apps: [(App, Status); 2],
    /// A change being made: to which app, whether it connects, and the
    /// outcome once there is one.
    busy: Option<(App, bool, Receiver<Result<(), String>>)>,
    /// What came of the last change, and whether it worked.
    outcome: Option<(String, bool)>,
}

impl Connections {
    pub fn new() -> Self {
        Self { apps: App::ALL.map(|app| (app, app.status())), busy: None, outcome: None }
    }

    pub fn any_connected(&self) -> bool {
        self.apps.iter().any(|(_, status)| *status == Status::Connected)
    }

    /// Off the interface's thread: starting Claude Code can take a moment.
    fn change(&mut self, ui: &Ui, app: App, connect: bool) {
        let (tx, rx) = channel();
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let result = if connect { app.connect() } else { app.disconnect() };
            let _ = tx.send(result.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
        self.busy = Some((app, connect, rx));
        self.outcome = None;
    }

    fn check(&mut self) {
        let Some((app, connect, rx)) = &self.busy else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("?".to_owned()),
        };
        self.outcome = Some(match result {
            Ok(()) => {
                let text = match (app, connect) {
                    (App::Desktop, true) => t("Connected. Restart Claude Desktop to finish."),
                    (App::Desktop, false) => t("Disconnected. Restart Claude Desktop to finish."),
                    (App::Code, true) => t("Connected. Claude Code can see your books in every new session."),
                    (App::Code, false) => t("Disconnected. New Claude Code sessions no longer see your books."),
                };
                (text.to_owned(), true)
            }
            Err(e) if *connect => (tf("Claude could not be connected: {e}", &[("e", &e)]), false),
            Err(e) => (tf("Claude could not be disconnected: {e}", &[("e", &e)]), false),
        });
        self.busy = None;
        self.apps = App::ALL.map(|app| (app, app.status()));
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.check();
        let p = pal(ui);
        let mut change = None;
        for (app, status) in self.apps {
            let busy = self.busy.as_ref().filter(|(which, ..)| *which == app).map(|(_, connect, _)| *connect);
            let row = vec2(ui.available_width(), 40.0);
            // The buttons first, so that the text takes what is left.
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    if matches!(status, Status::Connected | Status::Stale) {
                        let label = format!("{} {}", icons::PLUGS, t("Disconnect"));
                        if theme::button(ui, &label).clicked() {
                            change = Some((app, false));
                        }
                    }
                    if matches!(status, Status::Disconnected | Status::Stale) {
                        let text = if status == Status::Stale { t("Connect again") } else { t("Connect") };
                        if theme::button(ui, &format!("{} {text}", icons::PLUGS_CONNECTED)).clicked() {
                            change = Some((app, true));
                        }
                    }
                });
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_space(2.0);
                    ui.label(RichText::new(app.name()).strong());
                    let state = match (busy, status) {
                        (Some(true), _) => t("Connecting…"),
                        (Some(false), _) => t("Disconnecting…"),
                        (None, Status::NotInstalled) => t("Not found on this computer"),
                        (None, Status::Disconnected) => t("Not connected"),
                        (None, Status::Connected) => t("Connected: it can see your books"),
                        (None, Status::Stale) => t("Flyleaf has moved, so it needs connecting again"),
                    };
                    let color = if status == Status::Connected { p.accent } else { p.text_weak };
                    let state = RichText::new(state).size(11.5).color(color);
                    ui.add(egui::Label::new(state).truncate());
                });
            });
        }
        if let Some((text, worked)) = &self.outcome {
            let color = if *worked { p.text } else { ui.visuals().error_fg_color };
            ui.label(RichText::new(text.as_str()).color(color));
        }
        if let Some((app, connect)) = change {
            self.change(ui, app, connect);
        }
    }
}
