//! Pens of graphics tablets.
//!
//! What a pen does arrives as ordinary pointer input, and right before each
//! position comes an [`egui::Event::Touch`] that tells how hard the pen is
//! pressed. Windows and macOS builds get those from the window library. It
//! knows nothing of tablets on Linux, so there they are added here: by
//! listening to the tablet ourselves on Wayland, and next to the pointer that
//! X11 moves by itself.

use egui::{Context, RawInput};

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;

#[derive(Default)]
pub struct Pens {
    #[cfg(target_os = "linux")]
    source: Option<Source>,
}

#[cfg(target_os = "linux")]
enum Source {
    Wayland(wayland::Tablets),
    X11(x11::Tablets),
}

#[cfg(target_os = "linux")]
impl Pens {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
        let (Ok(window), Ok(display)) = (cc.window_handle(), cc.display_handle()) else {
            return Self::default();
        };
        let source = match (window.as_raw(), display.as_raw()) {
            (RawWindowHandle::Wayland(window), RawDisplayHandle::Wayland(display)) => {
                // SAFETY: the window and its connection outlive the app, which
                // stops listening in `on_exit`.
                unsafe { wayland::Tablets::listen(display.display, window.surface, cc.egui_ctx.clone()) }
                    .map(Source::Wayland)
            }
            (RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_), _) => Some(Source::X11(x11::Tablets::listen())),
            _ => None,
        };
        Self { source }
    }

    /// Add what pens did since the last frame.
    pub fn feed(&mut self, ctx: &Context, input: &mut RawInput) {
        match &mut self.source {
            Some(Source::Wayland(tablets)) => tablets.feed(ctx, input),
            Some(Source::X11(tablets)) => tablets.feed(input),
            None => {}
        }
    }

    /// Give the pen the cursor that this frame asked for.
    pub fn show_cursor(&mut self, ctx: &Context) {
        if let Some(Source::Wayland(tablets)) = &mut self.source {
            tablets.show_cursor(ctx);
        }
    }

    /// Has to happen before the window is gone.
    pub fn stop(&mut self) {
        self.source = None;
    }
}

#[cfg(not(target_os = "linux"))]
impl Pens {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self::default()
    }

    pub fn feed(&mut self, _ctx: &Context, _input: &mut RawInput) {}

    pub fn show_cursor(&mut self, _ctx: &Context) {}

    pub fn stop(&mut self) {}
}

/// Tells how hard the pen is pressed at the position that comes next. It never
/// says that a touch starts, so nothing takes it for a finger.
#[cfg(target_os = "linux")]
fn pressed(pos: egui::Pos2, force: f32) -> egui::Event {
    egui::Event::Touch {
        device_id: egui::TouchDeviceId(u64::MAX),
        id: egui::TouchId(0),
        phase: egui::TouchPhase::Move,
        pos,
        force: Some(force),
    }
}
