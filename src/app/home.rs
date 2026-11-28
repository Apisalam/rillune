use super::*;

impl PlayerApp {
    /// Home is Riff's `.sp-home`: a 28 pixel column of sections, each headed by
    /// a 22 pixel title with 14 pixels below it. The greeting row is
    /// `.sp-quick` — three 64 pixel tiles 8 pixels apart, each with a flush 64
    /// pixel cover, a 14.5 pixel title and a 12.5 pixel subtitle. The shelves
    /// are `.sp-row`: 180 pixel columns 16 pixels apart, covers at a 14 pixel
    /// corner, titles 10 pixels under the cover.
    pub(super) fn home_content(&self, cx: &mut Context<Self>) -> AnyElement {
        // Each section shows something the others do not: the tiles are where the
        // listener has been, Made for you is where they might go next.
        let mut seen = std::collections::HashSet::new();
        let history: Vec<Track> = self
            .recent
            .iter()
            .filter(|t| !t.blocked && seen.insert(t.id.clone()))
            .take(6)
            .cloned()
            .collect();
        let tracks: Vec<Track> = self
            .home
            .iter()
            .filter(|t| !t.blocked && !seen.contains(&t.id))
            .cloned()
            .collect();
        let tracks = &tracks;
        let mut content = div()
            .id("home-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_home)
            .flex()
            .flex_col()
            .gap(px(crate::theme::HOME_GAP))
            .px(px(4.))
            .pb(px(crate::theme::HOME_PADDING_BOTTOM))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(desktop::fs(crate::theme::DISPLAY))
                            .font_weight(FontWeight::BOLD)
                            .child("Music for your day"),
                    )
                    .child(
                        div()
                            .text_size(desktop::fs(crate::theme::META))
                            .text_color(self.muted())
                            .child(if self.recent.is_empty() {
                                "Find something you love. Your Home learns from what you play."
                            } else {
                                "Inspired by your listening"
                            }),
                    ),
            );
        let mut jump: Vec<AnyElement> = Vec::new();
        let mut made: Vec<AnyElement> = Vec::new();
        let mut service: Vec<AnyElement> = Vec::new();
        if !history.is_empty() {
            jump.push(div().flex().flex_col().gap(px(crate::theme::HOME_GAP)).child(
                self.shelf(
                    "Jump back in",
                    Some(
                        Button::new("view-history")
                            .ghost()
                            .small()
                            .label("See all")
                            .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::History, cx))),
                    ),
                ),
            ).into_any_element());
            let tracks = &history;
            // `.sp-quick` — the jump straight back in row. Riff's grid is three
            // columns and drops to two below 900, so at a narrow width the third
            // tile moves onto a row of its own at half the width rather than
            // being squeezed into a third of one.
            let columns = crate::theme::quick_tile_columns(self.viewport_width);
            let picks: Vec<(usize, Track)> = tracks.iter().cloned().enumerate().collect();
            let chosen = tracks.clone();
            jump.push(div().flex().flex_col().gap(px(crate::theme::HOME_GAP)).child(div().flex().flex_col().gap(px(8.)).children(
                picks.chunks(columns).map(|row| {
                    div()
                        .flex()
                        .gap(px(8.))
                        .children(row.iter().map(|(index, track)| {
                            let index = *index;
                            let track = track.clone();
                            let chosen = chosen.clone();
                            div()
                                .id(("home-tile", index))
                                .flex_1()
                                .min_w_0()
                                .h(px(crate::theme::HOME_TILE_HEIGHT))
                                .flex()
                                .items_center()
                                .gap(px(crate::theme::HOME_TILE_GAP))
                                .pr(px(crate::theme::HOME_TILE_GAP))
                                .rounded(px(crate::theme::HOME_TILE_RADIUS))
                                .overflow_hidden()
                                .bg(self.raised().opacity(0.7))
                                .cursor_pointer()
                                .hover(|state| state.bg(self.highest()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.command(Command::Choose(chosen.clone(), index), cx)
                                }))
                                .child(self.cover_at(
                                    &track,
                                    crate::theme::HOME_TILE_COVER,
                                    0.,
                                    self.highest(),
                                    26.,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(crate::theme::CARD_SUB_GAP))
                                        .child(
                                            div()
                                                .text_size(desktop::fs(crate::theme::CARD_TITLE))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate()
                                                .child(track.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(desktop::fs(crate::theme::CARD_SUB))
                                                .text_color(self.muted())
                                                .truncate()
                                                .child(track.artist.clone()),
                                        ),
                                )
                        }))
                        // An empty grid track still holds its width, so a
                        // lone tile stays half as wide as the row.
                        .when(row.len() < columns, |line| {
                            line.child(div().flex_1().min_w_0())
                        })
                }),
            )).into_any_element());
        }
        if self.home_loading && tracks.is_empty() {
            made.push(div().flex().flex_col().gap(px(crate::theme::HOME_GAP))
                .child(self.shelf("Made for you", None))
                .child(self.loading_cards()).into_any_element());
        } else if !tracks.is_empty() {
            let shelf = crate::source::Shelf {
                title: "Made for you".into(),
                cards: tracks
                    .iter()
                    .take(40)
                    .map(|t| crate::source::Card {
                        kind: crate::source::Kind::Song,
                        id: t.id.clone(),
                        title: t.title.clone(),
                        subtitle: t.artist.clone(),
                        thumbnail: t.thumbnail.clone(),
                        track: Some(t.clone()),
                    })
                    .collect(),
                more: String::new(),
            };
            made.push(div().flex().flex_col().gap(px(crate::theme::HOME_GAP)).child(self.shelf_row("home-made", &shelf, cx)).into_any_element());
        }
        // The service's own Home: new releases, charts and mixes, each a shelf of
        // records and playlists that open as their own pages.
        for (i, shelf) in self.home_shelves.iter().take(8).enumerate() {
            service.push(div().flex().flex_col().gap(px(crate::theme::HOME_GAP)).child(self.shelf_row(&format!("home-{i}"), shelf, cx)).into_any_element());
        }
        // The shelves, in the order and with the ones the listener chose in Settings.
        for (key, shown) in &self.desktop.home_shelves {
            if !*shown {
                continue;
            }
            let pieces = match key.as_str() {
                "jump" => std::mem::take(&mut jump),
                "made" => std::mem::take(&mut made),
                "service" => std::mem::take(&mut service),
                _ => Vec::new(),
            };
            content = content.children(pieces);
        }
        if history.is_empty() && tracks.is_empty() && self.home_shelves.is_empty() && !self.home_loading {
            content = content.child(
                div()
                    .py(px(20.))
                    .text_size(desktop::fs(crate::theme::META))
                    .text_color(self.muted())
                    .child("Search for something you love, or add music from your computer. Home learns from what you play."),
            );
        }
        self.scrolled(content, &self.scroll_home)
    }
    /// `.sp-section h2` is 22 pixels at weight 700, 14 pixels above its shelf.
    /// A section may carry a trailing action, which sits 10 pixels from the
    /// title.
    pub(super) fn shelf(&self, title: &str, action: Option<Button>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            // The page's column already spaces sections apart; a heading sits close
            // above its own shelf rather than halfway between two.
            .mb(px(10. - crate::theme::HOME_GAP))
            .child(
                div()
                    .text_size(desktop::fs(crate::theme::HOME_SECTION_TITLE))
                    .font_weight(FontWeight::BOLD)
                    .child(title.to_owned()),
            )
            .when_some(action, |head, button| {
                head.child(div().flex_1()).child(button)
            })
            .into_any_element()
    }
    pub(super) fn loading_cards(&self) -> AnyElement {
        div()
            .flex()
            .gap(px(crate::theme::HOME_CARD_GAP))
            .children((0..4).map(|index| {
                div()
                    .flex_none()
                    .w(px(crate::theme::HOME_CARD))
                    .child(self.skeleton(
                        &format!("card-{index}"),
                        crate::theme::HOME_CARD,
                        crate::theme::HOME_CARD + crate::theme::CARD_TITLE_GAP + 34.,
                    ))
            }))
            .into_any_element()
    }
}
