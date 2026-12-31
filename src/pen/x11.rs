//! Pens on X11. They move the pointer by themselves; only how hard they are
//! pressed is missing. A connection of our own hears that from every tablet,
//! and it is put next to the positions the window gets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Event, RawInput};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xinput::{
    self, ConnectionExt as _, Device, DeviceClassData, EventMask, Fp3232, RawButtonPressEvent, XIEventMask,
};
use x11rb::protocol::xproto::ConnectionExt as _;

#[derive(Default)]
struct Felt {
    /// Since the last frame, in order.
    fresh: Vec<f32>,
    /// The latest, or `None` while something else moves the pointer.
    last: Option<f32>,
}

pub struct Tablets {
    felt: Arc<Mutex<Felt>>,
}

impl Tablets {
    pub fn listen() -> Self {
        let felt = Arc::new(Mutex::new(Felt::default()));
        let told = Arc::downgrade(&felt);
        // It waits on a connection of its own, so it needs no stopping.
        std::thread::spawn(move || {
            let _ = listen(|felt| {
                let Some(shared) = told.upgrade() else { return false };
                let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
                shared.last = felt;
                match felt {
                    // Nobody collects them while the window is hidden.
                    Some(_) if shared.fresh.len() > 2000 => shared.fresh.clear(),
                    Some(force) => shared.fresh.push(force),
                    None => shared.fresh.clear(),
                }
                true
            });
        });
        Self { felt }
    }

    pub fn feed(&mut self, input: &mut RawInput) {
        let mut felt = self.felt.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = std::mem::take(&mut felt.fresh);
        let Some(last) = felt.last else { return };
        drop(felt);
        let moves = input.events.iter().filter(|e| matches!(e, Event::PointerMoved(_))).count();
        if moves == 0 {
            return;
        }
        let mut seen = 0;
        let mut events = Vec::with_capacity(input.events.len() + moves);
        for event in input.events.drain(..) {
            if let Event::PointerMoved(pos) = event {
                seen += 1;
                // Both lists cover the same time, so go through them alike.
                let force = (seen * fresh.len()).div_ceil(moves).checked_sub(1).map_or(last, |i| fresh[i]);
                if force > 0.0 {
                    events.push(super::pressed(pos, force));
                }
            }
            events.push(event);
        }
        input.events = events;
    }
}

/// Where a tablet tells how hard its pen is pressed.
struct Axis {
    number: u16,
    min: f64,
    max: f64,
    last: f32,
}

fn number(value: Fp3232) -> f64 {
    value.integral as f64 + value.frac as f64 / 4_294_967_296.0
}

/// Tell how hard pens are pressed until `tell` says to stop.
fn listen(tell: impl Fn(Option<f32>) -> bool) -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    if conn.extension_information(xinput::X11_EXTENSION_NAME)?.is_none() {
        return Ok(());
    }
    // Older versions keep raw events from us while a button is held.
    let version = conn.xinput_xi_query_version(2, 2)?.reply()?;
    if (version.major_version, version.minor_version) < (2, 1) {
        return Ok(());
    }
    let changes = EventMask { deviceid: Device::ALL.into(), mask: vec![XIEventMask::HIERARCHY] };
    conn.xinput_xi_select_events(root, &[changes])?.check()?;
    let pressure = conn.intern_atom(false, b"Abs Pressure")?.reply()?.atom;
    loop {
        let mut axes: HashMap<u16, Axis> = HashMap::new();
        for device in conn.xinput_xi_query_device(Device::ALL)?.reply()?.infos {
            // The pointer itself takes after whichever device moved it last.
            if matches!(device.type_, xinput::DeviceType::MASTER_POINTER | xinput::DeviceType::MASTER_KEYBOARD) {
                continue;
            }
            for class in &device.classes {
                if let DeviceClassData::Valuator(axis) = &class.data {
                    let (min, max) = (number(axis.min), number(axis.max));
                    if axis.label == pressure && max > min {
                        axes.insert(device.deviceid, Axis { number: axis.number, min, max, last: 0.0 });
                    }
                }
            }
        }
        // Not woken by every move of the mouse where there is no tablet.
        let raw = XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE;
        let mask = if axes.is_empty() { XIEventMask::from(0_u32) } else { raw };
        conn.xinput_xi_select_events(root, &[EventMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] }])?
            .check()?;
        let mut had_pen = true;
        loop {
            // Motion and buttons look the same.
            let raw: RawButtonPressEvent = match conn.wait_for_event()? {
                XEvent::XinputRawMotion(raw) => raw,
                XEvent::XinputRawButtonPress(raw) | XEvent::XinputRawButtonRelease(raw) => raw,
                XEvent::XinputHierarchy(_) => break,
                _ => continue,
            };
            let felt = axes.get_mut(&raw.sourceid).map(|axis| {
                if let Some(value) = value_of(&raw.valuator_mask, &raw.axisvalues_raw, axis.number) {
                    axis.last = ((value - axis.min) / (axis.max - axis.min)).clamp(0.0, 1.0) as f32;
                }
                axis.last
            });
            let has_pen = felt.is_some();
            if (has_pen || had_pen) && !tell(felt) {
                return Ok(());
            }
            had_pen = has_pen;
        }
    }
}

/// The value of one axis; an event only has those that changed.
fn value_of(mask: &[u32], values: &[Fp3232], axis: u16) -> Option<f64> {
    let has = |n: u16| mask.get(n as usize / 32).is_some_and(|bits| bits >> (n % 32) & 1 == 1);
    let before = (0..axis).filter(|n| has(*n)).count();
    has(axis).then(|| values.get(before).copied().map(number)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_axis() {
        let values = [3, 7, 9].map(|integral| Fp3232 { integral, frac: 0 });
        assert_eq!(value_of(&[0b1101], &values, 2), Some(7.0));
        assert_eq!(value_of(&[0b1101], &values, 1), None);
        assert_eq!(value_of(&[], &values, 0), None);
    }

    #[test]
    fn positions_get_what_was_felt() {
        let felt = Felt { fresh: vec![0.1, 0.2, 0.3, 0.4], last: Some(0.4) };
        let mut tablets = Tablets { felt: Arc::new(Mutex::new(felt)) };
        let at = |x: f32| Event::PointerMoved(egui::pos2(x, 0.0));
        let mut input = RawInput { events: vec![at(1.0), at(2.0)], ..Default::default() };
        tablets.feed(&mut input);
        let forces: Vec<f32> = input
            .events
            .iter()
            .filter_map(|e| if let Event::Touch { force, .. } = e { *force } else { None })
            .collect();
        assert_eq!(forces, [0.2, 0.4]);
        assert_eq!(input.events.len(), 4);
    }
}
