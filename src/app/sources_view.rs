//! The sources attached to this build, in Settings: started, signed in to and out of
//! here, and never anywhere else.

use super::*;
use rillune_core::plugin::{self, LoginHost, State};
use std::sync::atomic::AtomicU64;

/// What is asked of a source.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum SourceJob {
    /// The listener picked it.
    Start,
    Login,
    Logout,
}

/// What a source says while it works.
enum Said {
    Open(String),
    Line(String),
    Done(Result<State, String>),
}
struct Speaker(async_channel::Sender<Said>);
impl LoginHost for Speaker {
    fn open(&self, url: &str) {
        // Only a page: nothing a provider says may start a program.
        if url.starts_with("https://") || url.starts_with("http://") {
            let _ = self.0.send_blocking(Said::Open(url.into()));
        }
    }
    fn say(&self, text: &str) {
        let _ = self.0.send_blocking(Said::Line(text.chars().take(200).collect()));
    }
}

impl PlayerApp {
    /// Ask something of a source, on a thread of its own.
    pub(super) fn source_job(&mut self, id: &'static str, job: SourceJob, cx: &mut Context<Self>) {
        let flag = Arc::new(AtomicU64::new(0));
        self.source_waits.insert(id, flag.clone());
        let (send, receive) = async_channel::unbounded();
        let started = std::thread::Builder::new().name("rillune-source".into()).spawn(move || {
            let sources = plugin::manager();
            let ticket = crate::work::Ticket::from_flag(flag, 0);
            let speaker = Speaker(send);
            let done = match job {
                SourceJob::Start => sources.select(id),
                SourceJob::Login => sources.login(id, &speaker, &ticket),
                SourceJob::Logout => sources.logout(id),
            };
            let _ = speaker.0.send_blocking(Said::Done(done.map_err(|e| e.to_string())));
        });
        if started.is_err() {
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(said) = receive.recv().await {
                let open = this.update(cx, |app, cx| {
                    match said {
                        Said::Open(url) => cx.open_url(&url),
                        Said::Line(text) => {
                            app.source_said.insert(id, text);
                        }
                        Said::Done(done) => {
                            app.source_said.remove(id);
                            app.source_waits.remove(id);
                            if let Err(e) = done {
                                app.say(e, ToastKind::Error, cx);
                            }
                            // A search that was waiting for it goes now.
                            if plugin::manager().sources().iter().any(|i| i.id == id && i.name == app.source) {
                                app.search_deadline = Some(Instant::now());
                                app.wake(cx);
                            }
                        }
                    }
                    cx.notify();
                });
                if open.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The attached sources, one row each. Nothing at all when there are none.
    pub(super) fn sources_section(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let rows: Vec<AnyElement> = plugin::manager()
            .sources()
            .into_iter()
            .filter(|i| i.id != "local")
            .map(|info| {
                let (hint, label, job) = match &info.state {
                    State::NotStarted => ("Not started".to_owned(), "Start", SourceJob::Start),
                    State::SignedOut => ("Signed out".to_owned(), "Sign in", SourceJob::Login),
                    State::SigningIn => (
                        self.source_said.get(info.id).cloned().unwrap_or_else(|| "Finish signing in on the page that opened.".into()),
                        "Cancel",
                        SourceJob::Login,
                    ),
                    State::Ready => ("Ready to search and play".to_owned(), "Sign out", SourceJob::Logout),
                    State::Failed(why) => (why.clone(), "Try again", SourceJob::Login),
                };
                let (id, signing) = (info.id, info.state == State::SigningIn);
                let button = Button::new(SharedString::from(format!("source-{id}"))).small().label(label);
                let button = if matches!(info.state, State::SignedOut) { button.primary() } else { button.ghost() };
                self.item(
                    info.name,
                    Some(hint),
                    button
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if signing {
                                if let Some(flag) = this.source_waits.get(id) {
                                    flag.store(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            } else {
                                this.source_job(id, job, cx);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect();
        if rows.is_empty() { pane } else { self.section(pane, "Sources you attached", rows) }
    }
}
