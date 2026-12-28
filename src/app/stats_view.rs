//! The Stats page: what the listener played most over four weeks, six months or
//! all time, from the library's own history.

use super::*;

impl PlayerApp {
    /// Read the report for the range the page is set to.
    pub(super) fn refresh_stats(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.stats_report = Some(stats::report(&self.data, &self.desktop.stats_range, now));
    }

    pub(super) fn stats_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let report = self.stats_report.clone().unwrap_or_default();
        let mut ranges = div()
            .flex()
            .items_center()
            .gap(px(8.));
        for (i, (name, _)) in stats::RANGES.iter().enumerate() {
            let on = self.desktop.stats_range == *name;
            let wash = self.foreground();
            ranges = ranges.child(
                div()
                    .id(("stats-range", i))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(desktop::fs(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .when(on, |pill| pill.bg(self.accent_container()).text_color(self.on_accent_container()))
                    .when(!on, |pill| {
                        pill.bg(wash.opacity(0.08))
                            .text_color(self.foreground())
                            .hover(|s| s.bg(wash.opacity(0.14)))
                    })
                    .child(*name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.desktop.stats_range = (*name).into();
                        this.save_desktop();
                        this.refresh_stats();
                        cx.notify();
                    })),
            );
        }
        let tile = |label: &'static str, value: String| {
            div()
                .flex_1()
                .min_w(px(140.))
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .rounded(px(self.radius(crate::theme::RADIUS_MEDIUM)))
                .bg(self.raised().opacity(0.7))
                .child(
                    div()
                        .text_size(desktop::fs(26.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .child(value),
                )
                .child(div().text_size(desktop::fs(13.)).text_color(self.muted()).child(label))
        };
        let hours = report.seconds / 3600.;
        let listening = if hours >= 1. {
            format!("{hours:.1} h")
        } else {
            format!("{} min", (report.seconds / 60.).round() as u64)
        };
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(tile("plays", report.plays.to_string()))
            .child(tile("listening", listening))
            .child(tile("different songs", report.distinct_songs.to_string()))
            .child(tile("artists", report.distinct_artists.to_string()));
        let note = match report.logged_from {
            Some(from) if report.range != "All time" => format!(
                "Each play is counted with its time since {}. Before then, a song counts in this range if it was last played inside it.",
                super::columns::date(from as u64)
            ),
            None if report.range != "All time" => {
                "Rillune counts each play with its time from now on. Until then, a song counts in this range if it was last played inside it.".to_string()
            }
            _ => "Every play the library has counted.".to_string(),
        };
        let empty = report.songs.is_empty();
        let mut page = div()
            .id("stats-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_home)
            .flex()
            .flex_col()
            .gap(px(24.))
            .p_5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().text_size(desktop::fs(13.)).font_weight(FontWeight::SEMIBOLD).text_color(self.muted()).child("Your listening"))
                            .child(div().text_size(desktop::fs(crate::theme::scaled(36.))).font_weight(FontWeight::EXTRA_BOLD).child("Stats")),
                    )
                    .child(div().flex_1())
                    .child(ranges),
            )
            .child(tiles)
            .child(div().text_size(desktop::fs(12.5)).text_color(self.muted()).child(note));
        if empty {
            page = page.child(
                div()
                    .py(px(40.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(64.))
                            .rounded_full()
                            .bg(self.raised())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("stats").size(px(28.)).text_color(self.accent())),
                    )
                    .child(div().text_size(desktop::fs(18.)).font_weight(FontWeight::BOLD).child("Nothing played in this range yet"))
                    .child(
                        div()
                            .text_size(desktop::fs(14.))
                            .text_color(self.muted())
                            .child("Play some music and your top songs and artists show up here."),
                    ),
            );
            return self.scrolled(page, &self.scroll_home);
        }
        let top_plays = report.songs.first().map_or(1, |(_, n)| *n).max(1);
        let songs: Vec<Track> = report.songs.iter().map(|(t, _)| t.clone()).collect();
        let mut song_list = div().flex().flex_col().gap(px(2.));
        for (rank, (track, plays)) in report.songs.iter().take(20).enumerate() {
            let queue = songs.clone();
            let share = *plays as f32 / top_plays as f32;
            song_list = song_list.child(
                div()
                    .id(("stats-song", rank))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(self.radius(8.)))
                    .cursor_pointer()
                    .hover(|s| s.bg(self.panel()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.command(Command::Choose(queue.clone(), rank), cx)
                    }))
                    .child(
                        div()
                            .w(px(24.))
                            .flex_none()
                            .text_align(TextAlign::Right)
                            .text_size(desktop::fs(15.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if rank < 3 { self.accent() } else { self.muted() })
                            .child((rank + 1).to_string()),
                    )
                    .child(self.cover_at(track, 44., self.radius(4.), self.raised(), 16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().truncate().text_size(desktop::fs(15.)).font_weight(FontWeight::MEDIUM).child(track.title.clone()))
                            .child(
                                self.artist_links(format!("stats-{rank}"), track, self.foreground(), cx)
                                    .text_size(desktop::fs(13.))
                                    .text_color(self.muted()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(4.))
                            .child(div().text_size(desktop::fs(12.5)).text_color(self.muted()).child(if *plays == 1 {
                                "1 play".to_string()
                            } else {
                                format!("{plays} plays")
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(self.foreground().opacity(0.08))
                                    .child(div().h_full().w(relative(share)).rounded_full().bg(self.accent())),
                            ),
                    ),
            );
        }
        let mut artist_grid = div().flex().flex_wrap().gap(px(8.));
        for (rank, (name, plays, cover)) in report.artists.iter().take(12).enumerate() {
            let opening = name.clone();
            let size = 120.;
            let picture: AnyElement = match cover.clone().or_else(|| self.group_picture("Artist", name)) {
                // A cover that is not square is cut to fit, which needs a box that clips.
                Some(path) => div()
                    .size(px(size))
                    .flex_none()
                    .overflow_hidden()
                    .rounded_full()
                    .child(
                        img(self.cover_file(path, size))
                            .size_full()
                            .rounded(px(size / 2.))
                            .object_fit(ObjectFit::Cover),
                    )
                    .into_any_element(),
                None => div()
                    .size(px(size))
                    .rounded_full()
                    .bg(self.highest())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("artist").size(px(40.)).text_color(self.muted()))
                    .into_any_element(),
            };
            artist_grid = artist_grid.child(
                div()
                    .id(("stats-artist", rank))
                    .w(px(size + 24.))
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(self.radius(8.)))
                    .cursor_pointer()
                    .hover(|s| s.bg(self.panel()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(Page::Group { kind: "Artist", name: opening.clone() }, cx)
                    }))
                    .child(picture)
                    .child(
                        div()
                            .w_full()
                            .text_align(TextAlign::Center)
                            .truncate()
                            .text_size(desktop::fs(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{}. {}", rank + 1, name)),
                    )
                    .child(div().text_size(desktop::fs(12.5)).text_color(self.muted()).child(if *plays == 1 {
                        "1 play".to_string()
                    } else {
                        format!("{plays} plays")
                    })),
            );
        }
        page = page
            .child(self.shelf("Top artists", None))
            .child(artist_grid)
            .child(
                self.shelf(
                    "Top songs",
                    Some(
                        Button::new("stats-play-top")
                            .ghost()
                            .small()
                            .icon(icon("play"))
                            .label("Play them")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !songs.is_empty() {
                                    this.command(Command::Choose(songs.clone(), 0), cx)
                                }
                            })),
                    ),
                ),
            )
            .child(song_list);
        self.scrolled(page, &self.scroll_home)
    }
}
