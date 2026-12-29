//! File pickers that do not hold up the window: while one is open the app
//! keeps drawing and answering, so the desktop does not take it for frozen.

use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Context;
use rfd::{AsyncFileDialog, FileHandle};

use crate::i18n::t;

/// Only one picker is open at a time, whichever button it came from.
static OPEN: AtomicBool = AtomicBool::new(false);

/// Waits for a picker and holds what was made of the chosen file.
pub struct Picker<T>(Option<Receiver<T>>);

impl<T> Default for Picker<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Send + 'static> Picker<T> {
    /// Ask for a picture file. `job` turns it into the result, also off the
    /// interface's thread.
    pub fn open_picture(&mut self, ctx: &Context, job: impl FnOnce(PathBuf) -> T + Send + 'static) {
        self.start(ctx, job, || {
            AsyncFileDialog::new()
                .add_filter(t("Pictures"), &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                .pick_file()
        });
    }

    /// Ask where to save a file.
    pub fn save(
        &mut self,
        ctx: &Context,
        name: &str,
        kind: (&str, &str),
        job: impl FnOnce(PathBuf) -> T + Send + 'static,
    ) {
        self.start(ctx, job, || {
            AsyncFileDialog::new().set_file_name(name).add_filter(kind.0, &[kind.1]).save_file()
        });
    }

    fn start<F>(&mut self, ctx: &Context, job: impl FnOnce(PathBuf) -> T + Send + 'static, dialog: impl FnOnce() -> F)
    where
        F: Future<Output = Option<FileHandle>> + Send + 'static,
    {
        if OPEN.swap(true, Ordering::AcqRel) {
            return;
        }
        // macOS wants the picker opened from here; only the waiting moves.
        let chosen = dialog();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().build();
            let file = runtime.ok().and_then(|runtime| runtime.block_on(chosen));
            OPEN.store(false, Ordering::Release);
            if let Some(file) = file {
                let _ = tx.send(job(file.path().to_owned()));
                ctx.request_repaint();
            }
        });
        self.0 = Some(rx);
    }

    /// The result, once, after a file was chosen.
    pub fn take(&mut self) -> Option<T> {
        match self.0.as_ref()?.try_recv() {
            Ok(result) => {
                self.0 = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            // Cancelled.
            Err(TryRecvError::Disconnected) => {
                self.0 = None;
                None
            }
        }
    }
}
