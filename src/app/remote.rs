//! Pages and shelves that come from a music service rather than the library: an
//! artist, a record, a playlist, and the rows of cards Home and search show.

use super::*;
use crate::source::{Card, Kind, Shelf};

impl PlayerApp {
    /// A card's picture, from the cover cache once it has been fetched.
    pub(super) fn card_image(&self, card: &Card, size: f32, radius: f32) -> AnyElement {
        let path = self
            .card_art
            .get(&card.id)
            .cloned()
            .or_else(|| {
                // A song card can use the cover its song already has.
                card.track.as_ref().and_then(|t| t.cover.clone().or_else(|| self.stored_cover(&t.id)))
            })
            .map(|cover| self.cover_file(cover, size));
        let glyph = match card.kind {
            Kind::Artist => "headphones",
            Kind::Playlist => "playlists",
            _ => "play-circle",
        };
        match path.filter(|p| p.is_file()) {
            Some(path) => div()
                .size(px(size))
                .flex_shrink_0()
                .rounded(px(radius))
                .overflow_hidden()
                .bg(self.panel())
                // GPUI clips children to a rectangle, not to rounded corners, so
                // the picture carries the rounding itself.
                .child(
                    img(path)
                        .size_full()
                        .rounded(px(radius))
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None => div()
                .size(px(size))
                .flex_shrink_0()
                .rounded(px(radius))
                .bg(self.panel())
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph).size(px((size * 0.28).clamp(16., 48.))).text_color(self.muted()))
                .into_any_element(),
        }
    }

    /// A tile on a shelf: the picture, the name and the line under it. An artist is
    /// round, everything else square, as Riff draws them.
    pub(super) fn card_tile(
        &self,
        key: &str,
        index: usize,
        card: &Card,
        queue: Option<std::rc::Rc<Vec<Track>>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = crate::theme::SEARCH_COVER;
        let round = card.kind == Kind::Artist;
        let opened = card.clone();
        div()
            .id(ElementId::Name(SharedString::from(format!("{key}-{index}"))))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(crate::theme::SEARCH_CARD))
            .gap(px(crate::theme::SEARCH_CARD_GAP))
            .p(px(6.))
            .rounded(px(self.radius(12.)))
            .cursor_pointer()
            .hover(|tile| tile.bg(self.raised()))
            .child(self.card_image(
                card,
                size,
                if round { size / 2. } else { self.radius(crate::theme::SEARCH_COVER_RADIUS) },
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(desktop::fs(crate::theme::SEARCH_CARD_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.foreground())
                    .when(round, |t| t.text_center())
                    .truncate()
                    .child(card.title.clone()),
            )
            .child(match card.track.as_ref().filter(|t| card.kind.plays() && !t.artist.trim().is_empty()) {
                // Under a song stands who made it, and each of them is a link.
                Some(track) => self
                    .artist_links(format!("{key}-{index}"), track, self.foreground(), cx)
                    .w_full()
                    .text_size(desktop::fs(crate::theme::SEARCH_CARD_SUB))
                    .text_color(self.muted()),
                None => div()
                    .w_full()
                    .min_w_0()
                    .text_size(desktop::fs(crate::theme::SEARCH_CARD_SUB))
                    .text_color(self.muted())
                    .when(round, |t| t.text_center())
                    .truncate()
                    .child(if card.subtitle.is_empty() {
                        card.kind.label().to_string()
                    } else {
                        card.subtitle.clone()
                    }),
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                // A row of songs plays as a list from the one pressed, so the next
                // song is the next card rather than a guess.
                match (&queue, opened.track.as_ref()) {
                    (Some(list), Some(track)) => {
                        let at = list.iter().position(|t| t.id == track.id).unwrap_or(0);
                        this.command(Command::Choose(list.as_ref().clone(), at), cx);
                    }
                    _ => this.open_card(opened.clone(), cx),
                }
            }))
            .into_any_element()
    }

    /// The width the page column has, worked out from the window and the panels
    /// beside it, so a shelf knows how many cards fit.
    fn page_width(&self) -> f32 {
        let sidebar = self.sidebar_width();
        let panel = if crate::theme::panel_shown(self.viewport_width, self.right_panel, self.settings.mode == "Classic") {
            crate::theme::panel_width(self.settings.right_panel_width, self.viewport_width)
        } else {
            0.
        };
        (self.viewport_width - sidebar - panel - 2. * crate::theme::LAYOUT_PADDING - 2. * crate::theme::LAYOUT_GAP - 2. * crate::theme::MAIN_PADDING_X - 8.)
            .max(200.)
    }
    /// How many cards of a shelf are on show at once.
    fn shelf_fits(&self) -> usize {
        let card = crate::theme::SEARCH_CARD + 12. + crate::theme::SEARCH_SHELF_GAP / 2.;
        ((self.page_width() + crate::theme::SEARCH_SHELF_GAP / 2.) / card).floor().max(1.) as usize
    }
    /// An arrow over one end of a shelf, there while the pointer is over the shelf and
    /// that end has more.
    fn shelf_arrow(&self, id: String, glyph: &'static str, key: String, step: isize, total: usize, cx: &mut Context<Self>) -> AnyElement {
        let group = SharedString::from(format!("shelf-{key}"));
        let middle = crate::theme::SEARCH_COVER / 2. + 6. - 20.;
        div()
            .id(ElementId::Name(id.into()))
            .absolute()
            .top(px(middle))
            .map(|b| if step < 0 { b.left(px(4.)) } else { b.right(px(4.)) })
            .size(px(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(self.highest())
            .shadow_md()
            .invisible()
            .group_hover(group, |b| b.visible())
            // Not occluding: the row behind must go on feeling the pointer, or the arrow
            // would hide itself. A press on it stops here instead.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .cursor_pointer()
            .child(icon(glyph).size(px(18.)).text_color(self.foreground()))
            .on_click(cx.listener(move |this, _, _, cx| {
                let fits = this.shelf_fits() as isize;
                let now = *this.shelf_offset.get(&key).unwrap_or(&0) as isize;
                let last = (total as isize - fits).max(0);
                let next = (now + step * (fits - 1).max(1)).clamp(0, last) as usize;
                this.shelf_offset.insert(key.clone(), next);
                cx.notify();
            }))
            .into_any_element()
    }

    /// A titled shelf: the cards that fit, the edge of the next one, and an arrow at
    /// each end that has more while the pointer is over it. "Show all" opens the shelf
    /// out into a grid, with what the service has beyond it fetched and added, or goes to
    /// the page the shelf stands for. Only the cards on show are built, which keeps a Home of
    /// many shelves cheap to draw, and a wheel scrolling the page is never caught by a shelf.
    pub(super) fn shelf_row(&self, key: &str, shelf: &Shelf, cx: &mut Context<Self>) -> AnyElement {
        let fits = self.shelf_fits();
        let open = self.shelf_open.contains(key);
        let whole = self.wholes.get(key).filter(|_| open);
        let mut all = std::borrow::Cow::Borrowed(&shelf.cards);
        if let Some(whole) = whole.filter(|w| !w.cards.is_empty()) {
            all.to_mut().extend(whole.cards.iter().cloned());
        }
        let total = if open { all.len() } else { all.len().min(60) };
        let offset = if open { 0 } else { (*self.shelf_offset.get(key).unwrap_or(&0)).min(total.saturating_sub(fits)) };
        let songs: Vec<Track> = all.iter().filter_map(|c| c.track.clone()).collect();
        let queue = (songs.len() == all.len() && !songs.is_empty()).then(|| std::rc::Rc::new(songs));
        let goes = super::more::all_of(shelf, key.starts_with("remote-"));
        let paged = open || total > fits || !shelf.rest.is_empty();
        let shown = if open { total } else { fits + 1 };
        let mut row = div()
            .flex()
            .items_start()
            .w_full()
            .min_w_0()
            .when(open, |r| r.flex_wrap())
            .when(!open, |r| r.overflow_hidden())
            .gap(px(crate::theme::SEARCH_SHELF_GAP / 2.))
            .pb(px(6.));
        for (i, card) in all.iter().enumerate().take(total).skip(offset).take(shown) {
            row = row.child(self.card_tile(key, i, card, queue.clone(), cx));
        }
        let group = SharedString::from(format!("shelf-{key}"));
        let (toggle, whole_shelf) = (key.to_owned(), if paged { shelf.clone() } else { Shelf::default() });
        let foot = whole.and_then(|w| self.shelf_foot(key, w, cx));
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(desktop::fs(crate::theme::SEARCH_SECTION_TITLE))
                            .font_weight(FontWeight::BOLD)
                            .text_color(self.foreground())
                            .truncate()
                            .child(shelf.title.clone()),
                    )
                    .when(paged, |h| {
                        h.child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!("{key}-all"))))
                                .flex_none()
                                .text_size(desktop::fs(crate::theme::SEARCH_CARD_SUB))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(self.muted())
                                .cursor_pointer()
                                .hover(|t| t.text_color(self.foreground()).underline())
                                .child(if open { "Show less" } else { "Show all" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let super::more::All::Page(id) = &goes {
                                        return this.open_remote(id.clone(), cx);
                                    }
                                    this.toggle_shelf(&toggle, &whole_shelf, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .group(group)
                    .w_full()
                    .min_w_0()
                    .child(row)
                    .when(!open && offset > 0, |r| r.child(self.shelf_arrow(format!("{key}-prev"), "back", key.to_owned(), -1, total, cx)))
                    .when(!open && offset + fits < total, |r| r.child(self.shelf_arrow(format!("{key}-next"), "forward", key.to_owned(), 1, total, cx))),
            )
            .children(foot)
            .into_any_element()
    }
    /// Under a shelf that is opened out: that the rest is on its way, why it did not come,
    /// or a button for what is still missing.
    fn shelf_foot(&self, key: &str, whole: &super::more::Whole, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = if whole.busy {
            "Loading\u{2026}"
        } else if !whole.error.is_empty() {
            "Try again"
        } else if !whole.more.is_empty() {
            "Show more"
        } else {
            return None;
        };
        let owned = key.to_owned();
        Some(self.more_row(&whole.error).child(
            Button::new(SharedString::from(format!("{key}-more")))
                .outline()
                .label(label)
                .disabled(whole.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.more_of_shelf(&owned, cx))),
        ).into_any_element())
    }

    /// What pressing a card does: a song plays (and the radio carries on from it),
    /// anything else opens as a page.
    pub(super) fn open_card(&mut self, card: Card, cx: &mut Context<Self>) {
        if card.kind.plays() {
            if let Some(track) = card.track {
                self.command(Command::Choose(vec![track], 0), cx);
            }
            return;
        }
        self.open_remote(card.id, cx);
    }

    /// Opens a service page and asks for its contents.
    pub(super) fn open_remote(&mut self, id: String, cx: &mut Context<Self>) {
        // A page that failed is asked for again when it is opened again, and only then.
        if !self.remote_error.is_empty() {
            self.remote_for.clear();
        }
        self.navigate(Page::Remote(id), cx);
        self.wake(cx);
    }

    /// Asks for the page on show if it is not the one already loaded.
    pub(super) fn request_remote(&mut self) {
        let Page::Remote(id) = &self.page else { return };
        if self.remote.as_ref().is_some_and(|p| &p.id == id) || self.remote_for == *id {
            return;
        }
        if self.settings.offline {
            // Nor is the page before it shown in its place.
            self.remote = None;
            self.remote_for.clear();
            self.remote_loading = false;
            self.browse.cancel();
            self.remote_error = "Rillune is offline, so service pages cannot be opened.".into();
            return;
        }
        let id = id.clone();
        self.remote_for = id.clone();
        self.remote = None;
        self.remote_error.clear();
        self.remote_loading = true;
        self.forget_rest();
        let data = self.data.clone();
        self.browse.ask("rillune-browse", move |ticket| {
            let page = if id.starts_with("tidal:") {
                rillune_core::source::tidal::catalogue().page(&data, &id)
            } else {
                crate::source::ytm::page(&id, ticket)
            };
            // The service may call the page something else than it was asked for by.
            page.map(|page| crate::source::Page { id, ..page }).map_err(|e| e.to_string())
        });
    }

    /// The pictures a set of cards needs, fetched once each.
    pub(super) fn request_card_art(&mut self, cards: &[Card]) {
        if self.settings.offline {
            return;
        }
        for card in cards.iter().take(80) {
            if card.thumbnail.is_empty()
                || self.card_art.contains_key(&card.id)
                || self.card_art_pending.contains(&card.id)
            {
                continue;
            }
            if self
                .card_art_asked
                .send((card.id.clone(), card.thumbnail.clone()))
                .is_ok()
            {
                self.card_art_pending.insert(card.id.clone());
            }
        }
    }

    /// Asks once more for a page that did not open.
    pub(super) fn remote_retry(&self, cx: &mut Context<Self>) -> Button {
        Button::new("remote-retry").ghost().label("Try again").on_click(cx.listener(|this, _, _, cx| {
            this.remote_for.clear();
            this.request_remote();
            this.wake(cx);
            cx.notify();
        }))
    }

    /// An artist, a record or a playlist from a service.
    pub(super) fn remote_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut view = div()
            .id("remote-scroll")
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_home)
            .p_5()
            .gap(px(22.));
        let Some(page) = self.remote.as_ref() else {
            if !self.remote_error.is_empty() {
                return view
                    .child(div().text_size(desktop::fs(20.)).font_weight(FontWeight::BOLD).child("This page could not be opened"))
                    .child(div().text_color(self.muted()).child(self.remote_error.clone()))
                    .child(self.remote_retry(cx))
                    .into_any_element();
            }
            return view
                .child(
                    div()
                        .flex()
                        .gap(px(24.))
                        .child(self.skeleton("remote-cover", 200., 200.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .justify_end()
                                .child(self.skeleton("remote-title", 320., 36.))
                                .child(self.skeleton("remote-sub", 200., 18.)),
                        ),
                )
                .child(self.skeleton("remote-rows", 600., 240.))
                .into_any_element();
        };
        let round = page.kind == Kind::Artist;
        let header_card = Card {
            kind: page.kind,
            id: page.id.clone(),
            title: page.title.clone(),
            subtitle: page.subtitle.clone(),
            thumbnail: page.thumbnail.clone(),
            track: None,
        };
        let tracks = page.tracks.clone();
        let shuffled = page.tracks.clone();
        let radio_seed = page.tracks.first().cloned();
        let liked_all = page.tracks.clone();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                Button::new("remote-play")
                    .primary()
                    .icon(icon("play"))
                    .label("Play")
                    .disabled(tracks.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !tracks.is_empty() {
                            this.command(Command::Choose(tracks.clone(), 0), cx);
                        }
                    })),
            )
            .child(
                Button::new("remote-shuffle")
                    .ghost()
                    .icon(icon("shuffle"))
                    .label("Shuffle")
                    .disabled(shuffled.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if shuffled.is_empty() {
                            return;
                        }
                        let mut list = shuffled.clone();
                        let mut rng = fastrand::Rng::new();
                        rng.shuffle(&mut list);
                        crate::model::spread(&mut list, &mut rng);
                        this.command(Command::Choose(list, 0), cx);
                    })),
            );
        if page.kind == Kind::Artist {
            actions = actions.child(
                Button::new("remote-radio")
                    .ghost()
                    .icon(icon("plays"))
                    .label("Radio")
                    .disabled(radio_seed.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(seed) = radio_seed.clone() {
                            this.command(Command::Choose(vec![seed.clone()], 0), cx);
                            this.start_radio(seed);
                            this.wake(cx);
                        }
                    })),
            );
        }
        if matches!(page.kind, Kind::Album | Kind::Single | Kind::Playlist) {
            actions = actions.child(
                Button::new("remote-like-all")
                    .ghost()
                    .icon(icon("like"))
                    .label("Like all")
                    .disabled(liked_all.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut count = 0;
                        for t in &liked_all {
                            let mut t = t.clone();
                            t.liked = true;
                            if this.store.upsert(&t).is_ok() {
                                count += 1;
                            }
                        }
                        this.say(format!("Liked {count} songs."), ToastKind::Success, cx);
                        this.refresh();
                        cx.notify();
                    })),
            );
        }
        let header = div()
            .flex()
            .items_end()
            .gap(px(24.))
            .min_w_0()
            .child(self.card_image(&header_card, 200., if round { 100. } else { self.radius(16.) }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(desktop::fs(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.muted())
                            .child(page.kind.label().to_uppercase()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(desktop::fs(30.))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(page.title.clone()),
                    )
                    .when(!page.subtitle.is_empty(), |c| {
                        let artist_id = page.tracks.first().map(|t| t.artist_id.clone()).unwrap_or_default();
                        let clickable = !artist_id.is_empty() && page.kind != Kind::Artist;
                        c.child(
                            div()
                                .id("remote-subtitle")
                                .w_full()
                                .min_w_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .when(clickable, |d| d.cursor_pointer().hover(|d| d.underline()))
                                .truncate()
                                .child(page.subtitle.clone())
                                .when(clickable, |d| {
                                    d.on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_remote(artist_id.clone(), cx)
                                    }))
                                }),
                        )
                    })
                    .when(!page.detail.is_empty(), |c| {
                        c.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(desktop::fs(14.))
                                .text_color(self.muted())
                                .truncate()
                                .child(page.detail.clone()),
                        )
                    })
                    .child(actions),
            );
        view = view.child(header);
        if !page.description.is_empty() {
            view = view.child(
                div()
                    .text_size(desktop::fs(14.))
                    .text_color(self.muted())
                    .line_clamp(4)
                    .child(page.description.chars().take(900).collect::<String>()),
            );
        }
        if !self.rows.is_empty() {
            let mut songs = div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(crate::theme::ROW_LIST_GAP));
            if page.kind == Kind::Artist {
                songs = songs.child(
                    div()
                        .text_size(desktop::fs(crate::theme::SEARCH_SECTION_TITLE))
                        .font_weight(FontWeight::BOLD)
                        .child("Popular songs"),
                );
            }
            for (i, track) in self.rows.iter().enumerate().take(self.remote_songs.shown) {
                songs = songs.child(self.row(i, track.clone(), false, cx));
            }
            view = view.child(songs.children(self.songs_foot(page, cx)));
        }
        for (i, shelf) in page.shelves.iter().enumerate() {
            view = view.child(self.shelf_row(&format!("remote-{i}"), shelf, cx));
        }
        view.into_any_element()
    }

    /// Under the songs: fifty more, or as few as at the start.
    pub(super) fn songs_foot(&self, page: &crate::source::Page, cx: &mut Context<Self>) -> Option<AnyElement> {
        let songs = &self.remote_songs;
        let more = songs.button(page.tracks.len(), &page.rest);
        let less = songs.shown.min(page.tracks.len()) > super::more::least(page.kind);
        if more.is_none() && !less {
            return None;
        }
        Some(
            self.more_row(&songs.error)
                .when_some(more, |row, label| {
                    row.child(
                        Button::new("remote-more-songs")
                            .outline()
                            .label(label)
                            .disabled(songs.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.more_songs(cx))),
                    )
                })
                .when(less, |row| {
                    row.child(
                        Button::new("remote-fewer-songs")
                            .ghost()
                            .label("Show less")
                            .on_click(cx.listener(|this, _, _, cx| this.fewer_songs(cx))),
                    )
                })
                .into_any_element(),
        )
    }
    /// The line such buttons stand in, with what went wrong before them.
    fn more_row(&self, error: &str) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .pt(px(8.))
            .when(!error.is_empty(), |row| row.child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child(error.to_owned())))
    }
}
