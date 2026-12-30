//! The list of Claude apps on this computer, each with a button that connects
//! it to Flyleaf or disconnects it again. Shown in "Ask Claude" and in the
//! settings.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Align, Layout, RichText, Ui, vec2};
use egui_phosphor::regular as icons;

use crate::assistants::{App, Status};
use crate::i18n::{t, tf};
use crate::theme::{self, pal};

const DOWNLOAD: &str = "https://claude.ai/download";

pub struct Connections {
    apps: [(App, Status); 2],
    /// A closer look at the connections, which also puts them right.
    looking: Option<Receiver<[(App, Status); 2]>>,
    looked: Instant,
    /// A change being made: to which app, whether it connects, and the
    /// outcome once there is one.
    busy: Option<(App, bool, Receiver<Result<(), String>>)>,
    /// What came of the last change, and whether it worked.
    outcome: Option<(String, bool)>,
}

impl Connections {
    pub fn new() -> Self {
        let apps = App::ALL.map(|app| (app, app.status()));
        Self { apps, looking: Some(look()), looked: Instant::now(), busy: None, outcome: None }
    }

    pub fn any_connected(&self) -> bool {
        self.apps.iter().any(|(_, status)| matches!(status, Status::Connected | Status::Waiting))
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

    fn check(&mut self, ui: &Ui) {
        if let Some(rx) = &self.looking {
            match rx.try_recv() {
                Ok(apps) => {
                    self.apps = apps;
                    self.looking = None;
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => self.looking = None,
            }
            return;
        }
        // Notice by ourselves when Claude was installed or reopened.
        let (_, desktop) = self.apps[0];
        if self.busy.is_none() && matches!(desktop, Status::Waiting | Status::NotInstalled) {
            if self.looked.elapsed() > Duration::from_secs(2) {
                self.looked = Instant::now();
                if App::Desktop.has_moved_on(desktop) {
                    self.looking = Some(look());
                }
            }
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }

        let Some((app, connect, rx)) = &self.busy else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("?".to_owned()),
        };
        self.outcome = match result {
            // What is left to do is said beside the app.
            Ok(()) if *connect => None,
            Ok(()) => {
                let text = match app {
                    App::Desktop => t("Disconnected. If Claude is open, it forgets your books once you quit it."),
                    App::Code => t("Disconnected. New Claude Code sessions no longer see your books."),
                };
                Some((text.to_owned(), true))
            }
            Err(e) if *connect => Some((tf("Claude could not be connected: {e}", &[("e", &e)]), false)),
            Err(e) => Some((tf("Claude could not be disconnected: {e}", &[("e", &e)]), false)),
        };
        self.busy = None;
        self.apps = App::ALL.map(|app| (app, app.status()));
        self.looking = Some(look());
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.check(ui);
        let p = pal(ui);
        let mut change = None;
        for (app, status) in self.apps {
            // Those who use it know; to others it would only be a riddle.
            if app == App::Code && status == Status::NotInstalled {
                continue;
            }
            // Said only once it is certain.
            let checking = status == Status::Stale && self.looking.is_some();
            let busy = self.busy.as_ref().filter(|(which, ..)| *which == app).map(|(_, connect, _)| *connect);
            let row = vec2(ui.available_width(), 40.0);
            // The buttons first, so that the text takes what is left.
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.busy.is_none() && !checking, |ui| match status {
                    Status::NotInstalled => {
                        let label = format!("{} {}", icons::DOWNLOAD_SIMPLE, t("Get Claude"));
                        if theme::button(ui, &label).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(DOWNLOAD));
                        }
                    }
                    Status::Disconnected | Status::Stale => {
                        let text = if status == Status::Stale { t("Update") } else { t("Connect") };
                        if theme::button(ui, &format!("{} {text}", icons::PLUGS_CONNECTED)).clicked() {
                            change = Some((app, true));
                        }
                    }
                    Status::Waiting | Status::Connected => {
                        let label = format!("{} {}", icons::PLUGS, t("Disconnect"));
                        if theme::button(ui, &label).clicked() {
                            change = Some((app, false));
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
                        _ if checking => t("Checking…"),
                        (None, Status::NotInstalled) => t("Not on this computer yet"),
                        (None, Status::Disconnected) => t("Not connected"),
                        (None, Status::Waiting) => t("Almost done"),
                        (None, Status::Connected) => t("Connected: it can see your books"),
                        (None, Status::Stale) => t("Connected to another Flyleaf"),
                    };
                    let color = if status == Status::Connected { p.accent } else { p.text_weak };
                    let state = RichText::new(state).size(11.5).color(color);
                    ui.add(egui::Label::new(state).truncate());
                });
            });
            if status == Status::Waiting && busy.is_none() {
                ui.label(t("If Claude is open, quit it completely and open it again. Closing its window may not be enough."));
            }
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

fn look() -> Receiver<[(App, Status); 2]> {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(App::ALL.map(|app| (app, app.tend()))));
    rx
}
