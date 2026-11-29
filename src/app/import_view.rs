//! The import window: a link, an account, this computer or a playlist file on the
//! left; on the right what was found, under the name it will be saved with. Nothing is
//! saved before the listener has seen it.

use super::*;
use crate::work::Ticket;

/// A playlist read from somewhere, waiting to be saved.
#[derive(Clone)]
pub(super) struct Found {
    pub from: String,
    pub tracks: Vec<Track>,
}

/// A playlist an account has, before its songs are read.
#[derive(Clone)]
pub(super) struct Listed {
    service: &'static str,
    id: String,
    name: String,
    note: String,
}

#[derive(Default)]
pub(super) struct ImportState {
    way: usize,
    busy: bool,
    note: String,
    pub found: Option<Found>,
    lists: Vec<Listed>,
    /// Counts what was asked for, so an answer to an earlier question is dropped.
    asked: usize,
}

const WAYS: [(&str, &str, &str); 4] = [
    ("link", "Paste a link", "Spotify, YouTube, SoundCloud, Apple Music, Deezer, TIDAL"),
    ("headphones", "From an account", "Spotify, TIDAL or your music server"),
    ("files", "From this computer", "Songs, or a folder with everything in it"),
    ("playlists", "A playlist file", "M3U, PLS, XSPF, CSV or JSON"),
];

/// Every playlist the signed-in accounts hold. One that does not answer is left out,
/// with the reason said.
fn account_lists() -> (Vec<Listed>, String) {
    use crate::source::{spotify, subsonic, tidal};
    let ticket = Ticket::detached();
    let mut lists = Vec::new();
    let mut notes = Vec::new();
    if spotify::signed_in() {
        lists.push(Listed { service: "Spotify", id: "liked".into(), name: "Liked Songs".into(), note: "Spotify".into() });
        match spotify::playlists(&ticket) {
            Ok(cards) => lists.extend(cards.into_iter().map(|c| Listed { service: "Spotify", id: c.id, name: c.title, note: "Spotify".into() })),
            Err(e) => notes.push(format!("Spotify: {e}")),
        }
    }
    if tidal::signed_in() {
        lists.push(Listed { service: "TIDAL", id: "liked".into(), name: "My Collection".into(), note: "TIDAL".into() });
        match tidal::playlists(&ticket) {
            Ok(cards) => lists.extend(cards.into_iter().map(|c| Listed { service: "TIDAL", id: c.id, name: c.title, note: "TIDAL".into() })),
            Err(e) => notes.push(format!("TIDAL: {e}")),
        }
    }
    if subsonic::signed_in() {
        match subsonic::playlists() {
            Ok(all) => lists.extend(all.into_iter().map(|(id, name, count)| Listed {
                service: subsonic::SOURCE,
                id,
                name,
                note: format!("{count} songs on your music server"),
            })),
            Err(e) => notes.push(format!("Music server: {e}")),
        }
    }
    if lists.is_empty() && notes.is_empty() {
        notes.push("Sign in to Spotify, TIDAL or your music server in Settings, and its playlists are here.".into());
    }
    (lists, notes.join("  "))
}

fn account_list(list: &Listed) -> anyhow::Result<Vec<Track>> {
    use crate::source::{spotify, subsonic, tidal};
    let ticket = Ticket::detached();
    match (list.service, list.id.as_str()) {
        ("Spotify", "liked") => spotify::liked(&ticket),
        ("Spotify", id) => spotify::page(id, &ticket).map(|p| p.tracks),
        ("TIDAL", "liked") => tidal::favorites(&ticket),
        ("TIDAL", id) => tidal::page(id, &ticket).map(|p| p.tracks),
        (_, id) => subsonic::playlist(id),
    }
}

impl PlayerApp {
    /// Read a playlist off the window's thread and show what it holds.
    fn import_read(
        &mut self,
        from: String,
        name: String,
        read: impl FnOnce() -> anyhow::Result<(String, Vec<Track>)> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.import.busy = true;
        self.import.note.clear();
        self.import.found = None;
        self.import.asked += 1;
        let asked = self.import.asked;
        let job = cx.background_executor().spawn(async move { read().map_err(|e| e.to_string()) });
        cx.spawn_in(window, async move |this, cx| {
            let answer = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.import.asked != asked {
                    return;
                }
                this.import.busy = false;
                match answer {
                    Ok((_, tracks)) if tracks.is_empty() => this.import.note = "There are no songs in it.".into(),
                    Ok((own, tracks)) => {
                        let name = if own.is_empty() { name } else { own };
                        this.name.update(cx, |i, cx| i.set_value(name, window, cx));
                        this.import.found = Some(Found { from, tracks });
                    }
                    Err(e) => this.import.note = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn import_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.link.read(cx).value().trim().to_string();
        let tools = self.tools();
        let host = url::Url::parse(&link).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
        self.import_read(
            host.trim_start_matches("www.").trim_start_matches("open.").to_owned(),
            "Imported playlist".into(),
            move || crate::provider::playlist(&tools, &link, &Ticket::detached()).map(|t| (String::new(), t)),
            window,
            cx,
        );
    }

    fn import_way(&mut self, way: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.import.way = way;
        self.import.found = None;
        self.import.note.clear();
        self.import.busy = way == 1;
        self.import.asked += 1;
        if way == 1 {
            let asked = self.import.asked;
            let job = cx.background_executor().spawn(async { account_lists() });
            cx.spawn_in(window, async move |this, cx| {
                let (lists, note) = job.await;
                let _ = this.update(cx, |this, cx| {
                    if this.import.asked == asked {
                        this.import.busy = false;
                        this.import.lists = lists;
                        this.import.note = note;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// A playlist file, chosen or dropped on the window, opened in the import window.
    pub(super) fn read_playlist_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match crate::imports::playlist_file(&path) {
            Ok((name, tracks)) => {
                self.modal = Modal::Import;
                self.import.way = 3;
                self.import.note.clear();
                self.import.found =
                    Some(Found { from: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), tracks });
                self.import_name = Some(name);
            }
            Err(e) => {
                self.import.note = e.to_string();
                self.say(e.to_string(), ToastKind::Error, cx);
            }
        }
        cx.notify();
    }

    fn import_save(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.import.found.take() else { return };
        let typed = self.name.read(cx).value().trim().to_string();
        let base = if typed.is_empty() { "Imported playlist".to_owned() } else { typed };
        let mut name = base.clone();
        let mut n = 2;
        while self.playlists.iter().any(|(_, existing)| existing.eq_ignore_ascii_case(&name)) {
            name = format!("{base} ({n})");
            n += 1;
        }
        match self.store.save_playlist(None, &name, &found.tracks) {
            Ok(id) => {
                self.modal = Modal::None;
                self.say(format!("Imported {name}: {} songs.", found.tracks.len()), ToastKind::Success, cx);
                self.refresh();
                self.navigate(Page::Playlist(id), cx);
            }
            Err(e) => {
                self.import.note = e.to_string();
                self.import.found = Some(found);
            }
        }
        cx.notify();
    }

    fn import_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut nav = div()
            .w(px(300.))
            .flex_none()
            .h_full()
            .bg(self.lowest())
            .py(px(28.))
            .px(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().px(px(14.)).pb(px(14.)).text_size(desktop::fs(24.)).font_weight(FontWeight::BOLD).child("Import"));
        for (i, (glyph, name, note)) in WAYS.into_iter().enumerate() {
            let on = self.import.way == i;
            let ink = if on { self.on_accent_container() } else { self.foreground() };
            nav = nav.child(
                div()
                    .id(("import-way", i))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(14.))
                    .rounded(px(self.radius(14.)))
                    .cursor_pointer()
                    .when(on, |b| b.bg(self.accent_container()))
                    .when(!on, |b| b.hover(|b| b.bg(self.raised())))
                    .child(icon(glyph).size(px(21.)).text_color(if on { ink } else { self.muted() }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(desktop::fs(15.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(name))
                            .child(
                                div()
                                    .text_size(desktop::fs(12.5))
                                    .text_color(if on { ink.opacity(0.8) } else { self.muted().opacity(0.85) })
                                    .child(note),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.import_way(i, window, cx))),
            );
        }
        nav.into_any_element()
    }

    /// What the chosen way asks for before there is anything to show.
    fn import_ask(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.import.way {
            0 => div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(Input::new(&self.link).large()))
                .child(
                    Button::new("import-look")
                        .primary()
                        .label(if self.import.busy { "Looking" } else { "Look" })
                        .disabled(self.import.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.import_link(window, cx))),
                )
                .into_any_element(),
            1 => {
                let mut list = div().id("import-lists").w_full().flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.));
                for (i, entry) in self.import.lists.iter().enumerate() {
                    let chosen = entry.clone();
                    list = list.child(
                        div()
                            .id(("import-list", i))
                            .h(px(56.))
                            .flex_none()
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .rounded(px(self.radius(10.)))
                            .cursor_pointer()
                            .hover(|r| r.bg(self.raised()))
                            .child(icon("playlists").size(px(20.)).text_color(self.muted()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().text_size(desktop::fs(15.)).font_weight(FontWeight::MEDIUM).child(entry.name.clone()))
                                    .child(div().truncate().text_size(desktop::fs(12.5)).text_color(self.muted()).child(entry.note.clone())),
                            )
                            .child(icon("forward").size(px(16.)).text_color(self.muted()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let list = chosen.clone();
                                this.import_read(
                                    list.service.into(),
                                    list.name.clone(),
                                    move || account_list(&list).map(|t| (list.name.clone(), t)),
                                    window,
                                    cx,
                                );
                            })),
                    );
                }
                list.into_any_element()
            }
            2 => div()
                .flex()
                .gap(px(10.))
                .child(Button::new("import-folder").primary().label("Choose a folder").on_click(cx.listener(|this, _, _, cx| {
                    this.modal = Modal::None;
                    this.pick_folder(cx);
                })))
                .child(Button::new("import-files").label("Choose songs").on_click(cx.listener(|this, _, _, cx| {
                    this.modal = Modal::None;
                    this.pick_files(cx);
                })))
                .into_any_element(),
            _ => div()
                .flex()
                .child(Button::new("import-file").primary().label("Choose a file").on_click(cx.listener(|this, _, _, cx| {
                    let dialog = rfd::AsyncFileDialog::new().add_filter("Playlists", &["m3u", "m3u8", "pls", "xspf", "csv", "json"]);
                    this.ask_file(dialog, cx, |app, path, cx| app.read_playlist_file(path, cx));
                })))
                .into_any_element(),
        }
    }

    /// What was found: the name it will have and every song in it.
    fn import_found(&self, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let count = found.tracks.len();
        let mut list = div()
            .id("import-songs")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(self.radius(14.)))
            .bg(self.lowest())
            .flex()
            .flex_col();
        for track in found.tracks.iter().take(200) {
            let (from, ink) = if track.is_local() {
                ("This computer".to_owned(), self.foreground())
            } else if crate::imports::imported(&track.source) {
                ("Found when it plays".to_owned(), self.muted())
            } else {
                (track.source.clone(), self.muted())
            };
            list = list.child(
                div()
                    .h(px(52.))
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(desktop::fs(14.)).font_weight(FontWeight::MEDIUM).child(track.title.clone()))
                            .child(div().truncate().text_size(desktop::fs(12.5)).text_color(self.muted()).child(track.artist.clone())),
                    )
                    .child(div().flex_none().text_size(desktop::fs(12.5)).text_color(ink).child(from)),
            );
        }
        if count > 200 {
            list = list.child(div().p(px(12.)).text_color(self.muted()).child(format!("and {} more", count - 200)));
        }
        div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Input::new(&self.name).large())
            .child(
                div()
                    .text_size(desktop::fs(13.))
                    .text_color(self.muted())
                    .child(format!("{count} song{} from {}", if count == 1 { "" } else { "s" }, found.from)),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(desktop::fs(13.))
                            .text_color(self.muted())
                            .child("Saved as a playlist. Nothing is downloaded."),
                    )
                    .child(Button::new("import-again").ghost().label("Back").on_click(cx.listener(|this, _, _, cx| {
                        this.import.found = None;
                        cx.notify();
                    })))
                    .child(
                        Button::new("import-save")
                            .primary()
                            .label(format!("Import {count} song{}", if count == 1 { "" } else { "s" }))
                            .on_click(cx.listener(|this, _, _, cx| this.import_save(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn import_window(&self, cx: &mut Context<Self>) -> AnyElement {
        let body = match &self.import.found {
            Some(found) => self.import_found(found, cx),
            None => self.import_ask(cx),
        };
        let note = if self.import.busy { "Reading the songs.".to_owned() } else { self.import.note.clone() };
        div()
            .w_full()
            .h(px(640.))
            .max_h(px((self.viewport_height - 80.).max(320.)))
            .flex()
            .overflow_hidden()
            .rounded_2xl()
            .child(self.import_nav(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pt(px(64.))
                    .px(px(32.))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(body)
                    .when(!note.is_empty(), |b| {
                        b.child(div().text_size(desktop::fs(13.)).text_color(self.muted()).child(note))
                    }),
            )
            .into_any_element()
    }
}
