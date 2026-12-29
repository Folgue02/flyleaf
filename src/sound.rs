//! Notification sounds, synthesized at run time so no audio files ship with
//! the app.

use std::f32::consts::TAU;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const RATE: u32 = 44_100;

/// One soft "bloop": a sine whose pitch glides up, with a quick fade-in and a
/// smooth fade-out. Kept low (well under 1 kHz) and quiet.
fn bloop(out: &mut Vec<f32>, from_hz: f32, to_hz: f32, secs: f32, gain: f32) {
    let n = (secs * RATE as f32) as usize;
    let mut phase = 0.0_f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        // Glide quickly at first, then settle: that is what reads as a bubble.
        let hz = from_hz + (to_hz - from_hz) * (1.0 - (1.0 - t).powi(3));
        phase += TAU * hz / RATE as f32;
        let attack = (t / 0.06).min(1.0);
        let release = (1.0 - t).powi(2);
        out.push(phase.sin() * attack * release * gain);
    }
}

fn bubble_samples() -> Vec<f32> {
    let mut out = Vec::new();
    bloop(&mut out, 360.0, 560.0, 0.11, 0.16);
    out.extend(std::iter::repeat_n(0.0, (0.035 * RATE as f32) as usize));
    bloop(&mut out, 470.0, 720.0, 0.13, 0.13);
    // A little silence so the device does not cut the tail off.
    out.extend(std::iter::repeat_n(0.0, (0.08 * RATE as f32) as usize));
    out
}

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Play the message sound. Returns immediately; a burst of messages makes one
/// sound, not a drum roll. Fails silently when there is no audio device.
pub fn bubble(volume: f32) {
    if let Ok(mut last) = LAST.lock() {
        if last.is_some_and(|at| at.elapsed() < Duration::from_millis(1200)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let _ = std::thread::Builder::new().name("flyleaf-sound".to_owned()).spawn(move || {
        let Ok((_stream, handle)) = rodio::OutputStream::try_default() else { return };
        let Ok(sink) = rodio::Sink::try_new(&handle) else { return };
        sink.set_volume(volume.clamp(0.0, 2.0));
        sink.append(rodio::buffer::SamplesBuffer::new(1, RATE, bubble_samples()));
        sink.sleep_until_end();
    });
}
