//! File dialogs. A system dialog runs a message loop of its own, and Windows asks the
//! window behind it to repaint from inside that loop. Opened during an update, that
//! repaint found the player already borrowed and took the whole app down, so every
//! dialog is opened apart from any update and its answer is brought back in a new one.

use super::*;
use std::future::Future;

impl PlayerApp {
    /// Wait for a dialog and hand its answer on. Nothing happens on Cancel.
    pub(super) fn ask<T: 'static>(
        &self,
        dialog: impl Future<Output = Option<T>> + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            if let Some(answer) = dialog.await {
                let _ = this.update(cx, |app, cx| {
                    then(app, answer, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// One file, as a path.
    pub(super) fn ask_file(
        &self,
        dialog: rfd::AsyncFileDialog,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        self.ask(async move { dialog.pick_file().await.map(|f| f.path().to_path_buf()) }, cx, then);
    }

    /// One folder, as a path.
    pub(super) fn ask_folder(
        &self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let dialog = rfd::AsyncFileDialog::new();
        self.ask(async move { dialog.pick_folder().await.map(|f| f.path().to_path_buf()) }, cx, then);
    }
}
