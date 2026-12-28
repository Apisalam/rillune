//! The head of a list page, the way Spotify heads its own: a large cover, what kind
//! of list it is, its name in display type, how many songs and how long, and under
//! it the round Play button with the page's own actions beside it.

use super::catalog::{Item, Kind};
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};

impl PlayerApp {
    /// Whether the page on show is a list of songs that gets the large head.
    pub(super) fn has_hero(&self) -> bool {
        matches!(
            self.page,
            Page::Library
                | Page::Liked
                | Page::Playlist(_)
                | Page::Group { .. }
                | Page::History
                | Page::Queue
        )
    }

    /// The library item the page stands for, when there is one.
    fn page_item(&self) -> Option<&Item> {
        self.library.items.iter().find(|item| match (&item.kind, &self.page) {
            (Kind::Liked, Page::Liked) => true,
            (Kind::Songs, Page::Library) => true,
            (Kind::Playlist(a), Page::Playlist(b)) => a == b,
            (Kind::Artist, Page::Group { kind, name }) => *kind == "Artist" && item.name == *name,
            (Kind::Album, Page::Group { kind, name }) => *kind == "Album" && item.name == *name,
            _ => false,
        })
    }

    /// "12 songs, 48 min" — the length only when every song of the list is loaded
    /// and the service said how long they are.
    fn hero_meta(&self) -> String {
        let total = if self.page == Page::Queue {
            self.state.queue.tracks.len()
        } else {
            self.total.max(self.rows.len())
        };
        let mut words = if total == 1 {
            "1 song".to_string()
        } else {
            format!("{total} songs")
        };
        let rows: &[Track] = if self.page == Page::Queue {
            &self.state.queue.tracks
        } else {
            &self.rows
        };
        if rows.len() == total && total > 0 && rows.iter().all(|t| t.duration > 0.) {
            let seconds: f64 = rows.iter().map(|t| t.duration).sum();
            words.push_str(", ");
            words.push_str(&length(seconds));
        }
        words
    }

    pub(super) fn page_hero(&self, title: &str, cx: &mut Context<Self>) -> AnyElement {
        // The queue and the history are lists to work in rather than to admire, so
        // their head is small; a short window gets a smaller head everywhere.
        let working = matches!(self.page, Page::Queue | Page::History);
        let short = working || self.viewport_height < 760.;
        let size = if working {
            88.
        } else if short {
            128.
        } else {
            184.
        };
        let (kind, glyph) = match &self.page {
            Page::Library => ("On this computer", "library"),
            Page::Liked => ("Playlist", "liked"),
            Page::Playlist(_) => ("Playlist", "playlists"),
            Page::Group { kind, .. } if *kind == "Artist" => ("Artist", "artist"),
            Page::Group { .. } => ("Album", "albums"),
            Page::History => ("Your listening", "history"),
            Page::Queue => ("Up next", "queue"),
            _ => ("", "note"),
        };
        let round = matches!(&self.page, Page::Group { kind, .. } if *kind == "Artist");
        let radius = if round { size / 2. } else { self.radius(8.) };
        let cover: AnyElement = if let Some(item) = self.page_item() {
            self.item_cover(item, size, radius)
        } else if let Some(first) = self
            .rows
            .iter()
            .find(|t| t.cover.as_ref().is_some_and(|c| c.is_file()))
            .filter(|_| matches!(self.page, Page::Group { .. } | Page::Queue))
        {
            self.cover_at(first, size, radius, self.highest(), size * 0.3)
        } else {
            div()
                .size(px(size))
                .flex_none()
                .rounded(px(radius))
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(self.accent_container(), 0.),
                    linear_color_stop(self.highest(), 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph).size(px(size * 0.36)).text_color(self.on_accent_container()))
                .into_any_element()
        };
        let display = if working {
            30.
        } else if short {
            34.
        } else {
            crate::theme::scaled(40.)
        };
        div()
            .w_full()
            .flex()
            .items_end()
            .gap(px(24.))
            .child(div().shadow_lg().rounded(px(radius)).child(cover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(desktop::fs(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.foreground().opacity(0.85))
                            .child(kind),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_size(desktop::fs(display))
                            .line_height(desktop::fs(display * 1.15))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(desktop::fs(14.))
                            .text_color(self.muted())
                            .when_some(self.hero_owner(), |line, owner| {
                                line.child(
                                    match self.rows.first().filter(|_| matches!(self.page, Page::Group { .. })) {
                                        Some(first) => self.artist_links("hero", first, self.foreground(), cx),
                                        None => div().child(owner),
                                    }
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.foreground()),
                                )
                                .child("·")
                            })
                            .child(self.hero_meta()),
                    ),
            )
            .into_any_element()
    }

    /// The name a list belongs to, set bold before the count the way Spotify sets the
    /// owner: the listener for their own lists, the artist for a record.
    fn hero_owner(&self) -> Option<String> {
        match &self.page {
            Page::Playlist(_) | Page::Liked => Some("You".into()),
            Page::Group { kind, .. } if *kind == "Album" => self
                .rows
                .first()
                .map(|t| t.artist.clone())
                .filter(|a| !a.is_empty()),
            _ => None,
        }
    }

    /// The row under the head: Play, Shuffle, and what the page itself can do.
    pub(super) fn hero_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.foreground();
        let playing_here = self.state.playing && self.page_is_playing();
        let empty = if self.page == Page::Queue {
            self.state.queue.tracks.is_empty()
        } else {
            self.rows.is_empty()
        };
        let play = div()
            .id("play-all")
            .size(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(self.accent())
            .text_color(self.on_accent())
            .shadow_md()
            .when(empty, |b| b.opacity(0.4))
            .hover(|style| style.bg(self.accent().blend(white().opacity(0.12))))
            .active(|style| style.bg(self.accent().blend(black().opacity(0.12))))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(if playing_here { "Pause" } else { "Play" })
                    .build(window, cx)
            })
            .child(icon(if playing_here { "pause" } else { "play" }).size(px(24.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if playing_here {
                    this.command(Command::Pause, cx);
                } else if this.page == Page::Queue {
                    this.command(Command::Play, cx);
                } else if !this.rows.is_empty() {
                    this.play(0, cx);
                }
            }));
        let shuffle_on = self.state.queue.shuffle;
        let shuffle = div()
            .id("shuffle-play")
            .size(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(if shuffle_on { self.accent() } else { self.muted() })
            .hover(|style| style.text_color(state).bg(state.opacity(crate::theme::HOVER_STATE)))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new("Shuffle play").build(window, cx)
            })
            .child(icon("shuffle").size(px(26.)))
            .on_click(cx.listener(|this, _, _, cx| {
                // Shuffle play turns shuffle on and starts anywhere in the list; the
                // queue mixes the rest so no artist bunches up.
                let tracks = this.page_songs();
                if !tracks.is_empty() {
                    let start = fastrand::usize(..tracks.len());
                    if !this.state.queue.shuffle {
                        Arc::make_mut(&mut this.state.queue).shuffle = true;
                        this.queue_change(cx);
                    }
                    this.command(Command::Choose(tracks, start), cx)
                }
            }));
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .child(play)
            .when(self.page != Page::Queue, |row| row.child(shuffle));
        row = match self.page.clone() {
            Page::Queue => row.child(self.queue_actions(cx)),
            Page::Playlist(id) => row.child(self.playlist_menu(id, cx)),
            _ => row,
        };
        if super::automix::mixes(&self.page) {
            row = row.child(self.automix_over_list(cx));
        }
        // An artist, of the library by name or of the service by its id, can be followed.
        let artist = match &self.page {
            Page::Group { kind, name } if *kind == "Artist" => Some((String::new(), name.clone())),
            Page::Remote(id) if id.starts_with("UC") => Some((id.clone(), self.remote.as_ref().map(|p| p.title.clone()).unwrap_or_default())),
            _ => None,
        };
        if let Some((id, name)) = artist {
            let on = rillune_core::mixes::Kept::follows_in(&self.followed, &id, &name);
            row = row.child(
                Button::new("follow")
                    .small()
                    .when(on, |b| b.primary())
                    .when(!on, |b| b.outline())
                    .when(on, |b| b.icon(icon("check")))
                    .label(if on { "Following" } else { "Follow" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut kept = rillune_core::mixes::Kept::load(&this.data);
                        let artist = rillune_core::mixes::Followed { id: id.clone(), name: name.clone(), since: crate::integrations::unix_now(), ..Default::default() };
                        let now = kept.follow(artist, !on);
                        kept.save(&this.data);
                        this.followed = kept.followed;
                        this.say(if now { format!("Following {name}. Their new songs come first.") } else { format!("No longer following {name}.") }, ToastKind::Info, cx);
                        cx.notify();
                    })),
            );
        }
        row = row.child(div().flex_1());
        if matches!(self.page, Page::Library | Page::Liked | Page::Group { .. }) {
            row = row.child(self.sort_menu(cx));
        }
        if self.page == Page::Library {
            row = row.child(self.collection_tabs(cx));
        }
        row.into_any_element()
    }

    /// Whether what is playing came from the page on show.
    fn page_is_playing(&self) -> bool {
        let Some(current) = self.state.queue.current() else {
            return false;
        };
        match &self.page {
            Page::Queue => true,
            Page::Group { kind, name } if *kind == "Artist" => current.artist == *name,
            Page::Group { name, .. } => current.album == *name,
            _ => self.rows.iter().any(|t| t.id == current.id),
        }
    }

    /// The order a list is read in, from a menu rather than a button that cycles.
    pub(super) fn sort_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let sort = self.sort.clone();
        Button::new("sort")
            .ghost()
            .small()
            .icon(icon("sort"))
            .label(crate::theme::sort_label(&self.sort, self.viewport_width >= 1040.).to_string())
            .tooltip("Sort")
            .dropdown_menu_with_anchor(Corner::TopRight, move |menu: PopupMenu, _, _| {
                let mut menu = menu.label("Sort by");
                for order in crate::theme::SORTS {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(order).checked(sort == order).on_click(
                        move |_, _, cx| {
                            owner.update(cx, |this, cx| {
                                this.sort = order.into();
                                this.settings.sort = this.sort.clone();
                                this.save();
                                this.offset = 0;
                                this.refresh();
                                cx.notify();
                            })
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    /// Songs, Artists and Albums: the three ways to read the collection.
    pub(super) fn collection_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut tabs = div()
            .flex()
            .items_center()
            .p(px(3.))
            .gap(px(2.))
            .rounded_full()
            .bg(self.foreground().opacity(0.06));
        for (i, label) in ["Songs", "Artists", "Albums"].into_iter().enumerate() {
            let target = match i {
                1 => Page::Artists,
                2 => Page::Albums,
                _ => Page::Library,
            };
            let on = self.page == target;
            tabs = tabs.child(
                div()
                    .id(("library-filter", i))
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(desktop::fs(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(on, |tab| tab.bg(self.accent_container()).text_color(self.on_accent_container()))
                    .when(!on, |tab| {
                        tab.text_color(self.muted())
                            .hover(|style| style.text_color(self.foreground()))
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(target.clone(), cx))),
            );
        }
        tabs.into_any_element()
    }

    /// Everything a playlist of the listener's own can do, behind one button.
    fn playlist_menu(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let pinned = self.desktop.pinned.contains(&id);
        Button::new("playlist-more")
            .ghost()
            .icon(icon("more"))
            .tooltip("More options")
            .dropdown_menu_with_anchor(Corner::TopLeft, move |menu: PopupMenu, _, _| {
                let item = |menu: PopupMenu, label: &'static str, run: fn(&mut PlayerApp, i64, &mut Window, &mut Context<PlayerApp>)| {
                    let owner = owner.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        owner.update(cx, |this, cx| run(this, id, window, cx));
                    }))
                };
                let menu = item(menu, "Rename", |this, id, window, cx| {
                    this.open_playlist_modal(Some(id), window, cx)
                });
                let menu = item(menu, "Choose cover image…", |this, id, _, cx| {
                    this.choose_playlist_cover(id, cx)
                });
                let menu = item(
                    menu,
                    if pinned { "Unpin from Your Library" } else { "Pin to Your Library" },
                    |this, id, _, cx| {
                        this.desktop.toggle_pin(id);
                        this.save_desktop();
                        cx.notify();
                    },
                );
                let menu = item(menu, "Export…", |this, id, _, cx| this.export_playlist(id, cx));
                let menu = menu.separator();
                item(menu, "Delete playlist", |this, id, _, cx| this.ask_delete_playlist(id, cx))
            })
            .into_any_element()
    }

    /// The queue's own controls: autoplay, keeping it as a playlist, clearing it.
    fn queue_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let autoplay = self.settings.autoplay;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                // Riff keeps the autoplay switch on the queue itself, where the songs it
                // adds turn up.
                Button::new("queue-autoplay")
                    .ghost()
                    .selected(autoplay)
                    .icon(icon("plays"))
                    .label(if autoplay { "Autoplay on" } else { "Autoplay off" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.autoplay = !this.settings.autoplay;
                        // Turning it on near the end of the list asks for more straight
                        // away rather than at the next song.
                        this.radio_for.clear();
                        this.save();
                        this.wake(cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("save-queue")
                    .ghost()
                    .icon(icon("new-playlist"))
                    .label("Save as playlist")
                    .on_click(cx.listener(|this, _, window, cx| this.open_playlist_modal(None, window, cx))),
            )
            .child(
                Button::new("clear-queue")
                    .ghost()
                    .icon(icon("trash"))
                    .label("Clear")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.command(Command::Stop, cx);
                        Arc::make_mut(&mut this.state.queue).clear();
                        this.status = "Queue cleared.".into();
                        this.queue_change(cx);
                    })),
            )
            .into_any_element()
    }

    /// Deleting a playlist cannot be undone, so it is asked first.
    pub(super) fn ask_delete_playlist(&mut self, id: i64, cx: &mut Context<Self>) {
        let name = self
            .playlists
            .iter()
            .find(|(stored, _)| *stored == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| "this playlist".into());
        self.modal = Modal::ConfirmDelete(id, name);
        cx.notify();
    }
}

/// "3 hr 12 min", "48 min", "52 sec": how Spotify writes a list's length.
pub(super) fn length(seconds: f64) -> String {
    let total = seconds.max(0.).round() as u64;
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    match (hours, minutes) {
        (0, 0) => format!("{secs} sec"),
        (0, m) => format!("{m} min {secs} sec"),
        (h, m) => format!("{h} hr {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::length;

    #[test]
    fn a_length_reads_the_way_a_listener_says_it() {
        assert_eq!(length(52.4), "52 sec");
        assert_eq!(length(48. * 60. + 5.), "48 min 5 sec");
        assert_eq!(length(3. * 3600. + 12. * 60. + 40.), "3 hr 12 min");
        assert_eq!(length(-3.), "0 sec");
    }
}
