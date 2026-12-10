//! Updates in the desktop app: a look at GitHub Releases a few seconds after start
//! (twice a day at most), a toast when a newer Rillune is out, and Settings → About
//! to install it, skip it or look again.

use super::*;
use rillune_core::{update::{self, Release}, updater};
use std::sync::{Arc, Mutex};

/// Where the update stands, for Settings → About to say.
#[derive(Clone, Debug, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Bytes so far and the total.
    Downloading(Arc<Mutex<(u64, u64)>>, String),
    Installing,
    Failed(String),
}

impl PlayerApp {
    /// The look a few seconds after start, when it is on and due, and the app is
    /// not offline.
    pub(super) fn check_updates_soon(&mut self, cx: &mut Context<Self>) {
        let headless = std::env::var_os("RILLUNE_PROBE_FRAME").is_some()
            || std::env::var_os("RILLUNE_NO_SYSTEM").is_some();
        if headless || !self.settings.auto_update || self.settings.offline {
            return;
        }
        // At the start, and asked again every ten minutes: the clock decides, so a computer
        // that slept over the time looks as soon as it wakes.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let mut starting = true;
            loop {
                let going = this.update(cx, |app, cx| {
                    if app.settings.auto_update && !app.settings.offline && app.settings.update_due(crate::integrations::unix_now(), starting) {
                        app.check_updates(false, cx);
                    }
                });
                if going.is_err() {
                    return;
                }
                starting = false;
                cx.background_executor().timer(Duration::from_secs(600)).await;
            }
        })
        .detach();
    }

    /// Look for a release now. `asked` is a press of "Check now": it says when
    /// Rillune is up to date and offers a skipped version again.
    pub(super) fn check_updates(&mut self, asked: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update,
            UpdateState::Checking | UpdateState::Downloading(..) | UpdateState::Installing
        ) {
            return;
        }
        self.update = UpdateState::Checking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { update::latest() }).await;
            let _ = this.update(cx, |app, cx| {
                app.settings.update_looked(found.is_ok(), crate::integrations::unix_now());
                app.update = match found {
                    Ok(Some(release)) if !release.here() => {
                        if asked {
                            app.say(format!("Rillune {} is out. Its package for this computer is still being made.", release.version), ToastKind::Info, cx);
                        }
                        UpdateState::UpToDate
                    }
                    Ok(Some(release)) if asked || release.version != app.settings.update_skipped => {
                        app.say(
                            format!("Rillune {} is out. Settings → About installs it.", release.version),
                            ToastKind::Info,
                            cx,
                        );
                        UpdateState::Available(release)
                    }
                    Ok(_) => {
                        if asked {
                            app.say("Rillune is up to date.", ToastKind::Success, cx);
                        }
                        UpdateState::UpToDate
                    }
                    Err(e) => {
                        if asked {
                            app.say(format!("Could not look for updates: {e}"), ToastKind::Error, cx);
                        }
                        UpdateState::Failed(e.to_string())
                    }
                };
                app.save();
                cx.notify();
            });
        })
        .detach();
    }

    /// Download the release, check it, put it in the place of this one and open it.
    pub(super) fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(release) = self.update.clone() else { return };
        let progress = Arc::new(Mutex::new((0u64, release.installer.as_ref().map_or(0, |i| i.size))));
        self.update = UpdateState::Downloading(progress.clone(), release.version.clone());
        cx.notify();
        // The bar moves four times a second while the download runs.
        let ticker = progress.clone();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let going = this
                .update(cx, |app, cx| {
                    let going = matches!(app.update, UpdateState::Downloading(..));
                    if going {
                        cx.notify();
                    }
                    going
                })
                .unwrap_or(false);
            if !going || Arc::strong_count(&ticker) < 2 {
                break;
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    update::download(&release, &update::download_dir(), |done, total| {
                        if let Ok(mut p) = progress.lock() {
                            *p = (done, total);
                        }
                        true
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.update = UpdateState::Installing;
                cx.notify();
            });
            let placed = cx.background_executor().spawn(async move { fetched.and_then(|file| updater::install(&file, &updater::way())) }).await;
            let _ = this.update(cx, |app, cx| match placed.and_then(|restart| {
                app.save();
                restart.go()
            }) {
                Ok(()) => {
                    app.update = UpdateState::Installing;
                    app.save();
                    cx.notify();
                    cx.quit();
                }
                Err(e) => {
                    app.say(format!("The update did not install: {e}"), ToastKind::Error, cx);
                    app.update = UpdateState::Failed(e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Do not offer this version again; a later one is still offered.
    pub(super) fn skip_update(&mut self, cx: &mut Context<Self>) {
        if let UpdateState::Available(release) = &self.update {
            self.settings.update_skipped = release.version.clone();
            self.update = UpdateState::UpToDate;
            self.save();
            cx.notify();
        }
    }

    /// The line under "Updates" in Settings → About.
    pub(super) fn update_hint(&self) -> String {
        match &self.update {
            UpdateState::Idle if self.settings.auto_update => {
                "Looks for a new version twice a day.".into()
            }
            UpdateState::Idle => "Automatic checks are off.".into(),
            UpdateState::Checking => "Looking for a new release…".into(),
            UpdateState::UpToDate => format!("Rillune {} is the latest version.", update::current()),
            UpdateState::Available(release) => {
                let first = release.notes.lines().map(str::trim).find(|l| !l.is_empty());
                match first {
                    Some(line) => format!("Rillune {} is out: {}", release.version, line.trim_start_matches(['#', '-', '*', ' '])),
                    None => format!("Rillune {} is out.", release.version),
                }
            }
            UpdateState::Downloading(progress, version) => {
                let (done, total) = progress.lock().map(|p| *p).unwrap_or_default();
                let mb = |b: u64| b as f64 / 1_048_576.;
                if total > 0 {
                    format!("Downloading Rillune {version}: {:.1} of {:.1} MB", mb(done), mb(total))
                } else {
                    format!("Downloading Rillune {version}: {:.1} MB", mb(done))
                }
            }
            UpdateState::Installing => "Installing; Rillune opens again in a moment.".into(),
            UpdateState::Failed(reason) => format!("The last look did not work: {reason}"),
        }
    }

    /// The buttons beside the hint.
    pub(super) fn update_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = div().flex().items_center().gap_2();
        match &self.update {
            UpdateState::Available(release) => row
                .child(
                    Button::new("update-skip")
                        .ghost()
                        .small()
                        .label("Skip this version")
                        .on_click(cx.listener(|this, _, _, cx| this.skip_update(cx))),
                )
                .child(
                    Button::new("update-install")
                        .primary()
                        .small()
                        .label(format!("Update to {}", release.version))
                        .on_click(cx.listener(|this, _, _, cx| this.install_update(cx))),
                )
                .into_any_element(),
            UpdateState::Checking | UpdateState::Downloading(..) | UpdateState::Installing => row
                .child(Button::new("update-busy").ghost().small().label("Working…").disabled(true))
                .into_any_element(),
            _ => row
                .child(
                    Button::new("update-check")
                        .ghost()
                        .small()
                        .label("Check now")
                        .on_click(cx.listener(|this, _, _, cx| this.check_updates(true, cx))),
                )
                .into_any_element(),
        }
    }
}
