//! Pens on Wayland. Once an app listens to tablets, they no longer move its
//! pointer, so here they do all of it: positions, buttons and the cursor.

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use egui::{Context, CursorIcon, Event, PointerButton, Pos2, RawInput, pos2, vec2};
use rustix::event::{PollFd, PollFlags, poll};
use wayland_client::backend::{Backend, ObjectId, WaylandError};
use wayland_client::protocol::{wl_registry::{self, WlRegistry}, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2::ZwpTabletManagerV2,
    zwp_tablet_pad_group_v2::{self, ZwpTabletPadGroupV2},
    zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2,
    zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2,
    zwp_tablet_pad_v2::{self, ZwpTabletPadV2},
    zwp_tablet_seat_v2::{self, ZwpTabletSeatV2},
    zwp_tablet_tool_v2::{self, ZwpTabletToolV2},
    zwp_tablet_v2::ZwpTabletV2,
};

/// The buttons on the side of a pen, as Linux numbers them.
const LOWER_BUTTON: u32 = 0x14b;
const UPPER_BUTTON: u32 = 0x14c;

/// Something a pen did. Positions do not know of the scale of the interface.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Did {
    Move { at: Pos2, force: Option<f32> },
    Button(PointerButton, bool),
    Leave,
}

/// The pen that is over the window.
#[derive(Clone)]
struct Near {
    tool: ZwpTabletToolV2,
    shapes: Option<WpCursorShapeDeviceV1>,
    serial: u32,
}

#[derive(Default)]
struct Shared {
    did: Vec<Did>,
    near: Option<Near>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Tablets {
    conn: Connection,
    shared: Arc<Mutex<Shared>>,
    /// Closing it ends the thread.
    alive: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
    /// Which cursor the pen has, and since when it is here.
    shown: Option<(u32, CursorIcon)>,
}

impl Tablets {
    /// # Safety
    /// The display and the surface have to exist until this is dropped.
    pub unsafe fn listen(display: NonNull<c_void>, surface: NonNull<c_void>, ctx: Context) -> Option<Self> {
        // SAFETY: as promised by the caller.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (alive, ended) = UnixStream::pair().ok()?;
        let mut queue = conn.new_event_queue();
        let mut listener = Listener {
            shared: shared.clone(),
            ctx,
            surface: surface.as_ptr() as usize,
            seat: None,
            tablets: None,
            shapes: None,
            tools: HashMap::new(),
        };
        conn.display().get_registry(&queue.handle(), ());
        let on = conn.clone();
        let thread = std::thread::spawn(move || {
            let _ = follow(&on, &mut queue, &mut listener, &ended);
        });
        Some(Self { conn, shared, alive: Some(alive), thread: Some(thread), shown: None })
    }

    pub fn feed(&mut self, ctx: &Context, input: &mut RawInput) {
        let mut shared = lock(&self.shared);
        let did = std::mem::take(&mut shared.did);
        if did.is_empty() && shared.near.is_none() {
            return;
        }
        drop(shared);
        // The mouse leaves as the pen comes, which must not hide the pen.
        input.events.retain(|event| {
            !matches!(
                event,
                Event::PointerMoved(_) | Event::PointerGone | Event::PointerButton { pressed: true, .. }
            )
        });
        translate(&did, ctx.zoom_factor(), ctx.input(|i| i.modifiers), input);
    }

    pub fn show_cursor(&mut self, ctx: &Context) {
        let Some(near) = lock(&self.shared).near.clone() else {
            self.shown = None;
            return;
        };
        let icon = ctx.output(|o| o.cursor_icon);
        let wanted = Some((near.serial, icon));
        let changed = self.shown != wanted;
        self.shown = wanted;
        match (&near.shapes, shape_of(icon)) {
            (Some(shapes), Some(shape)) => {
                if changed {
                    shapes.set_shape(near.serial, shape);
                }
            }
            (_, shape) => {
                if changed {
                    near.tool.set_cursor(near.serial, None, 0, 0);
                }
                // Systems that cannot be asked for a cursor get a plain one.
                if let Some(at) = ctx.pointer_latest_pos().filter(|_| shape.is_some()) {
                    paint_cursor(ctx, at, icon);
                }
            }
        }
        if changed {
            let _ = self.conn.flush();
        }
    }
}

impl Drop for Tablets {
    fn drop(&mut self) {
        self.alive = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Turn what a pen did into input, in points.
fn translate(did: &[Did], zoom: f32, modifiers: egui::Modifiers, input: &mut RawInput) {
    let mut at = Pos2::ZERO;
    for (i, did_now) in did.iter().enumerate() {
        match *did_now {
            Did::Move { at: here, force } => {
                at = here / zoom;
                if let Some(force) = force {
                    input.events.push(super::pressed(at, force));
                }
                input.events.push(Event::PointerMoved(at));
            }
            Did::Button(button, pressed) => {
                debug_assert!(i > 0, "a position comes before each button");
                input.events.push(Event::PointerButton { pos: at, button, pressed, modifiers });
            }
            Did::Leave => input.events.push(Event::PointerGone),
        }
    }
}

fn paint_cursor(ctx: &Context, at: Pos2, icon: CursorIcon) {
    let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("pen-cursor"));
    let painter = ctx.layer_painter(layer);
    let (ink, edge) = (egui::Color32::BLACK, egui::Color32::WHITE);
    if icon == CursorIcon::Crosshair {
        for (width, color) in [(3.0, edge), (1.0, ink)] {
            painter.line_segment([at - vec2(8.0, 0.0), at + vec2(8.0, 0.0)], (width, color));
            painter.line_segment([at - vec2(0.0, 8.0), at + vec2(0.0, 8.0)], (width, color));
        }
    } else {
        let arrow = vec![at, at + vec2(0.0, 16.0), at + vec2(4.5, 12.0), at + vec2(11.5, 12.0)];
        painter.add(egui::Shape::convex_polygon(arrow, ink, (1.0, edge)));
    }
}

/// The name the system has for a cursor. `None` for no cursor at all.
fn shape_of(icon: CursorIcon) -> Option<Shape> {
    Some(match icon {
        CursorIcon::None => return None,
        CursorIcon::Default => Shape::Default,
        CursorIcon::ContextMenu => Shape::ContextMenu,
        CursorIcon::Help => Shape::Help,
        CursorIcon::PointingHand => Shape::Pointer,
        CursorIcon::Progress => Shape::Progress,
        CursorIcon::Wait => Shape::Wait,
        CursorIcon::Cell => Shape::Cell,
        CursorIcon::Crosshair => Shape::Crosshair,
        CursorIcon::Text => Shape::Text,
        CursorIcon::VerticalText => Shape::VerticalText,
        CursorIcon::Alias => Shape::Alias,
        CursorIcon::Copy => Shape::Copy,
        CursorIcon::Move => Shape::Move,
        CursorIcon::NoDrop => Shape::NoDrop,
        CursorIcon::NotAllowed => Shape::NotAllowed,
        CursorIcon::Grab => Shape::Grab,
        CursorIcon::Grabbing => Shape::Grabbing,
        CursorIcon::AllScroll => Shape::AllScroll,
        CursorIcon::ResizeHorizontal => Shape::EwResize,
        CursorIcon::ResizeNeSw => Shape::NeswResize,
        CursorIcon::ResizeNwSe => Shape::NwseResize,
        CursorIcon::ResizeVertical => Shape::NsResize,
        CursorIcon::ResizeEast => Shape::EResize,
        CursorIcon::ResizeSouthEast => Shape::SeResize,
        CursorIcon::ResizeSouth => Shape::SResize,
        CursorIcon::ResizeSouthWest => Shape::SwResize,
        CursorIcon::ResizeWest => Shape::WResize,
        CursorIcon::ResizeNorthWest => Shape::NwResize,
        CursorIcon::ResizeNorth => Shape::NResize,
        CursorIcon::ResizeNorthEast => Shape::NeResize,
        CursorIcon::ResizeColumn => Shape::ColResize,
        CursorIcon::ResizeRow => Shape::RowResize,
        CursorIcon::ZoomIn => Shape::ZoomIn,
        CursorIcon::ZoomOut => Shape::ZoomOut,
    })
}

/// Handle what tablets send until the other end of `ended` closes.
fn follow(
    conn: &Connection,
    queue: &mut EventQueue<Listener>,
    listener: &mut Listener,
    ended: &UnixStream,
) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        queue.dispatch_pending(listener)?;
        conn.flush()?;
        let Some(guard) = queue.prepare_read() else { continue };
        let (news, over) = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN), PollFd::new(ended, PollFlags::IN)];
            match poll(&mut fds, None) {
                Err(rustix::io::Errno::INTR) => continue,
                other => other?,
            };
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if over {
            return Ok(());
        }
        if news {
            match guard.read() {
                // The window got to it first.
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                other => {
                    other?;
                }
            }
        }
    }
}

/// A pen, and what it did since its last complete report.
#[derive(Default)]
struct Pen {
    shapes: Option<WpCursorShapeDeviceV1>,
    /// Whether it is over our window rather than, say, its title bar.
    here: bool,
    at: Pos2,
    /// 0..1, if it can tell.
    force: Option<f32>,
    down: bool,
    held: Vec<PointerButton>,
    // Since the last report:
    changed: bool,
    buttons: Vec<(PointerButton, bool)>,
    left: bool,
}

impl Pen {
    /// Everything before this belongs together.
    fn report(&mut self, did: &mut Vec<Did>) {
        let changed = std::mem::take(&mut self.changed);
        let buttons = std::mem::take(&mut self.buttons);
        let lifted = buttons.contains(&(PointerButton::Primary, false));
        if changed || !buttons.is_empty() {
            let force = self.force.filter(|_| self.down || lifted);
            did.push(Did::Move { at: self.at, force });
        }
        for (button, pressed) in buttons {
            self.held.retain(|held| *held != button);
            if pressed {
                self.held.push(button);
            }
            did.push(Did::Button(button, pressed));
        }
        if std::mem::take(&mut self.left) {
            if !self.held.is_empty() {
                did.push(Did::Move { at: self.at, force: None });
            }
            did.extend(self.held.drain(..).map(|button| Did::Button(button, false)));
            did.push(Did::Leave);
            self.here = false;
            self.down = false;
            self.force = None;
        }
    }
}

struct Listener {
    shared: Arc<Mutex<Shared>>,
    ctx: Context,
    /// Address of the surface of our window.
    surface: usize,
    seat: Option<WlSeat>,
    tablets: Option<ZwpTabletManagerV2>,
    shapes: Option<WpCursorShapeManagerV1>,
    tools: HashMap<ObjectId, Pen>,
}

impl Dispatch<WlRegistry, ()> for Listener {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global { name, interface, .. } = event else { return };
        if interface == WlSeat::interface().name && state.seat.is_none() {
            state.seat = Some(registry.bind(name, 1, qh, ()));
        } else if interface == ZwpTabletManagerV2::interface().name {
            state.tablets = Some(registry.bind(name, 1, qh, ()));
        } else if interface == WpCursorShapeManagerV1::interface().name {
            state.shapes = Some(registry.bind(name, 1, qh, ()));
            return;
        } else {
            return;
        }
        // They come in any order.
        if let (Some(seat), Some(tablets)) = (&state.seat, &state.tablets) {
            tablets.get_tablet_seat(seat, qh, ());
        }
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for Listener {
    fn event(
        state: &mut Self,
        tool: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event as Told;
        let pen = state.tools.entry(tool.id()).or_default();
        match event {
            Told::ProximityIn { serial, surface, .. } => {
                pen.here = surface.id().as_ptr() as usize == state.surface;
                if !pen.here {
                    return;
                }
                if pen.shapes.is_none() {
                    pen.shapes = state.shapes.as_ref().map(|shapes| shapes.get_tablet_tool_v2(tool, qh, ()));
                }
                let near = Near { tool: tool.clone(), shapes: pen.shapes.clone(), serial };
                lock(&state.shared).near = Some(near);
            }
            Told::Removed => {
                if let Some(mut pen) = state.tools.remove(&tool.id()) {
                    let mut shared = lock(&state.shared);
                    if pen.here {
                        pen.left = true;
                        pen.report(&mut shared.did);
                        shared.near = None;
                    }
                    drop(shared);
                    if let Some(shapes) = pen.shapes {
                        shapes.destroy();
                    }
                }
                tool.destroy();
                state.ctx.request_repaint();
            }
            _ if !pen.here => {}
            Told::ProximityOut => pen.left = true,
            Told::Motion { x, y } => {
                pen.at = pos2(x as f32, y as f32);
                pen.changed = true;
            }
            Told::Pressure { pressure } => {
                pen.force = Some(pressure as f32 / 65535.0);
                pen.changed = true;
            }
            Told::Down { .. } => {
                pen.down = true;
                pen.buttons.push((PointerButton::Primary, true));
            }
            Told::Up => {
                pen.down = false;
                pen.buttons.push((PointerButton::Primary, false));
            }
            Told::Button { button, state: pressed, .. } => {
                let button = match button {
                    LOWER_BUTTON => PointerButton::Secondary,
                    UPPER_BUTTON => PointerButton::Middle,
                    _ => return,
                };
                let pressed = pressed == WEnum::Value(zwp_tablet_tool_v2::ButtonState::Pressed);
                pen.buttons.push((button, pressed));
            }
            Told::Frame { .. } => {
                let mut shared = lock(&state.shared);
                let had = shared.did.len();
                let left = pen.left;
                pen.report(&mut shared.did);
                if left {
                    shared.near = None;
                }
                let news = shared.did.len() > had;
                drop(shared);
                if news {
                    state.ctx.request_repaint();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for Listener {
    fn event(
        _: &mut Self,
        _: &ZwpTabletSeatV2,
        _: zwp_tablet_seat_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Listener, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

// The buttons beside the drawing area are left to the system.
impl Dispatch<ZwpTabletPadV2, ()> for Listener {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadV2,
        _: zwp_tablet_pad_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Listener, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadGroupV2, ()> for Listener {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadGroupV2,
        _: zwp_tablet_pad_group_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Listener, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
    ]);
}

delegate_noop!(Listener: ignore WlSeat);
delegate_noop!(Listener: ignore ZwpTabletV2);
delegate_noop!(Listener: ignore ZwpTabletPadRingV2);
delegate_noop!(Listener: ignore ZwpTabletPadStripV2);
delegate_noop!(Listener: ZwpTabletManagerV2);
delegate_noop!(Listener: WpCursorShapeManagerV1);
delegate_noop!(Listener: WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_ends_as_it_was_pressed() {
        let mut pen = Pen { here: true, ..Default::default() };
        let mut did = Vec::new();
        (pen.at, pen.changed) = (pos2(20.0, 20.0), true);
        pen.report(&mut did);
        assert_eq!(did, [Did::Move { at: pos2(20.0, 20.0), force: None }]);

        did.clear();
        (pen.down, pen.force) = (true, Some(0.3));
        pen.buttons.push((PointerButton::Primary, true));
        pen.report(&mut did);
        let at = pos2(20.0, 20.0);
        assert_eq!(did, [Did::Move { at, force: Some(0.3) }, Did::Button(PointerButton::Primary, true)]);

        // Taken off the tablet in the middle of a line.
        did.clear();
        pen.left = true;
        pen.report(&mut did);
        assert_eq!(did, [Did::Move { at, force: None }, Did::Button(PointerButton::Primary, false), Did::Leave]);

        let mut input = RawInput::default();
        translate(&did, 2.0, egui::Modifiers::NONE, &mut input);
        assert_eq!(input.events[0], Event::PointerMoved(pos2(10.0, 10.0)));
    }
}
