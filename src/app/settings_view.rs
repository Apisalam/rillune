use super::*;
use crate::audio::output_name;

/// Riff's settings nav is a fixed column of categories. These are the ones
/// Rillune can actually fill, in the order they appear.
const TABS: [&str; 5] = ["Look", "Sound", "Music and services", "Shortcuts", "About"];
// The stacked nav row is measured against the number of categories, so the list
// and the measurement may never drift apart.
const _: () = assert!(TABS.len() == crate::theme::SETTINGS_TABS);
/// What the search finds each page by, besides its name.
const TAB_WORDS: [&str; 5] = [
    "accent colour color palette theme brightness dark light corners text size rows layout sidebar play bar lyrics typeface visualizer motion window arrangement cover",
    "automix mix dj crossfade transition output device exclusive offline autoplay similar songs loudness normalize recommendations lyrics translate deepl phone",
    "computer folder search source quality streaming import playlist discord last.fm scrobble downloads browser sign-in tools server account",
    "keyboard keys hotkeys media any app",
    "updates version tray",
];
/// Whether a page has what is searched for: every word typed begins one of its words.
fn tab_has(tab: usize, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    let label = TABS[tab].to_lowercase();
    label.contains(&filter)
        || filter.split_whitespace().all(|typed| label.split_whitespace().chain(TAB_WORDS[tab].split_whitespace()).any(|word| word.starts_with(typed)))
}
/// The page on show: the one chosen, or the first that has what is searched for.
fn tab_shown(chosen: usize, filter: &str) -> usize {
    let chosen = chosen.min(TABS.len() - 1);
    if tab_has(chosen, filter) { chosen } else { (0..TABS.len()).find(|tab| tab_has(*tab, filter)).unwrap_or(chosen) }
}
const NAV_GLYPHS: [&str; 5] = [
    "palette",
    "headphones",
    "link",
    "keyboard",
    "info",
];

impl PlayerApp {
    /// Riff opens Settings over a wash: `#view-settings` is a fixed 52% black
    /// scrim padded 28, holding a `min(1060px, 94vw)` by `min(750px, 88vh)`
    /// card at the extra-large radius on `surface-container-low`.
    pub(super) fn settings_scrim(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("settings-scrim")
            .absolute()
            .inset_0()
            .bg(black().opacity(crate::theme::SETTINGS_SCRIM))
            .p(px(crate::theme::SETTINGS_SCRIM_PADDING))
            .flex()
            .items_center()
            .justify_center()
            // Riff closes Settings when the wash itself is clicked
            // (`e.target === view-settings`), so the scrim is clickable and the
            // card keeps its own clicks to itself.
            .cursor_pointer()
            // The press that closes Settings stops here rather than also reaching the
            // gear underneath, which would open it again.
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_open = false;
                cx.notify();
            }))
            .child(self.enter(
                "settings-card",
                div()
                    .relative()
                    .w(px(1240.))
                    .max_w(relative(crate::theme::SETTINGS_WIDTH_VIEWPORT))
                    .h(px(900.))
                    .max_h(relative(0.94))
                    .child(self.settings_card(cx)),
                16.,
            ))
            .into_any_element()
    }
    /// The card: a 256 pixel nav on `surface-container-lowest`, the pane beside
    /// it, and a close control 20 pixels in from the corner.
    fn settings_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("settings-card")
            .relative()
            .size_full()
            .on_click(|_, _, cx| cx.stop_propagation())
            .flex()
            .when(
                crate::theme::settings_stacked(self.viewport_width),
                |card| card.flex_col(),
            )
            .when(
                !crate::theme::settings_stacked(self.viewport_width),
                |card| card.flex_row(),
            )
            .overflow_hidden()
            .rounded(px(crate::theme::SETTINGS_RADIUS))
            .bg(self.low())
            .child(self.settings_nav(cx))
            .child(self.settings_pane(cx))
            .child(
                div()
                    .absolute()
                    .top(px(crate::theme::SETTINGS_CLOSE))
                    .right(px(crate::theme::SETTINGS_CLOSE))
                    .child(
                        glyph_button("settings-close", "Close settings", "close", self.muted())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
    /// `.settings-nav` is 256 pixels padded `18px 12px` with a 4 pixel gap: the
    /// 42 pixel search pill on `surface-container-high`, then 48 pixel pills with
    /// a 20 pixel icon, a 14 pixel gap and `14.5 × 1.1875` type. The chosen one
    /// is `primary`.
    fn settings_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let stacked = crate::theme::settings_stacked(self.viewport_width);
        let mut nav = div()
            .id("settings-nav")
            .when(!stacked, |nav| {
                nav.w(px(crate::theme::SETTINGS_NAV))
                    .flex_none()
                    .h_full()
                    .flex_col()
            })
            .when(stacked, |nav| {
                nav.w_full().flex_none().flex_row().overflow_x_scroll()
            })
            .flex()
            .gap(px(crate::theme::SETTINGS_NAV_GAP))
            .py(px(crate::theme::SETTINGS_NAV_PADDING_Y))
            .px(px(crate::theme::SETTINGS_NAV_PADDING_X))
            .bg(self.lowest())
            .when(!stacked, |nav| {
                nav.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .pb(px(14.))
                        .child(div().text_size(desktop::fs(26.)).font_weight(FontWeight::BOLD).child("Settings")),
                )
            })
            .child(
                div()
                    .h(px(crate::theme::SETTINGS_SEARCH_HEIGHT))
                    .when(stacked, |field| {
                        field.mb_0().mr(px(8.)).w(px(220.)).flex_none()
                    })
                    .when(!stacked, |field| field.mb(px(8.)).w_full())
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(16.))
                    .rounded_full()
                    .bg(self.raised())
                    .child(icon("search").size(px(18.)).text_color(self.muted()))
                    .child(Input::new(&self.settings_filter).flex_1().min_w_0()),
            );
        let filter = self.settings_filter.read(cx).value().to_string();
        let tab = tab_shown(self.settings_tab, &filter);
        for (index, label) in TABS.into_iter().enumerate().filter(|(index, _)| tab_has(*index, &filter)) {
            let selected = index == tab;
            nav = nav.child(
                div()
                    .id(("settings-tab", index))
                    .h(px(crate::theme::SETTINGS_NAV_ITEM))
                    .when(!stacked, |line| {
                        line.w_full().px(px(crate::theme::SETTINGS_NAV_PADDING))
                    })
                    .when(stacked, |line| {
                        line.flex_none()
                            .px(px(crate::theme::SETTINGS_NAV_STACK_PADDING))
                    })
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .when(stacked, |item| item.rounded_full())
                    .when(!stacked, |item| item.rounded(px(self.radius(14.))))
                    .cursor_pointer()
                    .text_size(desktop::fs(crate::theme::SETTINGS_NAV_TYPE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.muted())
                    .when(selected, |item| {
                        item.bg(self.accent_container()).text_color(self.on_accent_container())
                    })
                    .when(!selected, |item| {
                        item.hover(|state| {
                            state
                                .bg(self.foreground().opacity(crate::theme::HOVER_STATE))
                                .text_color(self.foreground())
                        })
                    })
                    .child(icon(NAV_GLYPHS[index]).size(px(crate::theme::SETTINGS_NAV_ICON)).text_color(
                        if selected { self.on_accent_container() } else { self.muted() },
                    ))
                    // Riff hides the words in the stacked row and leaves a label
                    // only on the chosen pill: `.settings-nav-btn span { display:
                    // none }` and `.active span { display: inline }`.
                    .when(stacked && selected, |line| line.child(label.to_owned()))
                    .when(!stacked, |line| line.child(div().truncate().child(label.to_owned())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_tab = index;
                        this.settings_more = false;
                        this.scroll_settings.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    })),
            );
        }
        nav.into_any_element()
    }
    /// `.settings-pane` scrolls, padded `28px 68px 40px 32px`, and holds the
    /// sections 24 pixels apart.
    fn settings_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let pane = div()
            .id("settings-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_settings)
            .pt(px(crate::theme::SETTINGS_PANE_PADDING_TOP))
            .pr(px(crate::theme::SETTINGS_PANE_PADDING_RIGHT))
            .pb(px(crate::theme::SETTINGS_PANE_PADDING_BOTTOM))
            .pl(px(crate::theme::SETTINGS_PANE_PADDING_LEFT))
            .flex()
            .flex_col()
            .gap(px(crate::theme::SETTINGS_SECTIONS_GAP));
        // What was searched for is shown at once, whichever page it is on.
        let tab = tab_shown(self.settings_tab, &self.settings_filter.read(cx).value());
        let body = match tab {
            0 => self.appearance(pane, cx),
            1 => self.playback(pane, cx),
            2 => self.connections(pane, cx),
            3 => self.keyboard(pane, cx),
            _ => self.about(pane, cx),
        };
        // Switching tabs lifts the new page into place, like any other page.
        if self.motion() {
            self.enter(&format!("settings-tab-{tab}"), body, 10.).into_any_element()
        } else {
            body.into_any_element()
        }
    }
    /// A group: its name, when it has one, over one card whose rows are parted by a
    /// hairline.
    pub(super) fn section(&self, pane: Stateful<Div>, title: &str, rows: Vec<AnyElement>) -> Stateful<Div> {
        let line = self.hairline().opacity(0.5);
        let card = div()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(self.radius(crate::theme::SETTING_ITEM_RADIUS)))
            .bg(self.panel())
            .children(rows.into_iter().enumerate().map(|(i, row)| {
                div().w_full().when(i > 0, |r| r.border_t_1().border_color(line)).child(row)
            }));
        self.bare_section(pane, title, card.into_any_element())
    }
    /// A group whose contents are not rows.
    fn bare_section(&self, pane: Stateful<Div>, title: &str, body: AnyElement) -> Stateful<Div> {
        pane.child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(12.))
                .when(!title.is_empty(), |s| {
                    s.child(div().text_size(desktop::fs(17.)).font_weight(FontWeight::BOLD).child(title.to_owned()))
                })
                .child(body),
        )
    }
    /// What a listener seldom needs waits at the end of a page behind one button.
    fn more_button(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        pane.child(
            div().flex().flex_none().child(
                Button::new("settings-more")
                    .ghost()
                    .icon(icon(if self.settings_more { "chevron-up" } else { "chevron-down" }))
                    .label(if self.settings_more { "Fewer options" } else { "More options" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_more = !this.settings_more;
                        cx.notify();
                    })),
            ),
        )
    }
    /// One setting: its name, a line about it when the name is not enough, and the
    /// control at the row's end, under them when the row is too narrow for both.
    pub(super) fn item(&self, label: &str, hint: Option<String>, control: AnyElement) -> AnyElement {
        div()
            .w_full()
            .min_h(px(60.))
            .py(px(10.))
            .px(px(20.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .truncate()
                            .text_size(desktop::fs(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label.to_owned()),
                    )
                    .when_some(hint, |item, hint| {
                        item.child(div().text_size(desktop::fs(13.)).text_color(self.muted().opacity(0.85)).child(hint))
                    }),
            )
            .child(div().max_w_full().min_w_0().child(control))
            .into_any_element()
    }
    /// The three designs, each drawn small.
    fn design_cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let (dark, raised, accent) = (self.lowest(), self.raised(), self.accent());
        let block = |c: Hsla| div().bg(c).rounded(px(5.));
        let modern = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .gap(px(5.))
                    .child(block(raised).w(px(44.)))
                    .child(block(self.accent_container()).flex_1())
                    .child(block(self.highest()).w(px(50.))),
            )
            .child(block(raised).h(px(16.)).flex().items_center().justify_center().child(div().size(px(9.)).rounded_full().bg(accent)));
        let rows = |picked: usize| {
            div().flex().flex_col().gap(px(4.)).p(px(6.)).children((0..8).map(move |i| {
                div().h(px(5.)).rounded(px(1.)).bg(if i == picked { accent } else { raised })
            }))
        };
        let columns = div()
            .size_full()
            .flex()
            .gap(px(3.))
            .child(rows(3).w(px(56.)))
            .child(rows(3).flex_1())
            .child(block(self.accent_container()).w(px(42.)).rounded_none());
        let bars = [40., 70., 90., 62., 80., 50., 34., 58., 44., 22.];
        let classic = div()
            .size_full()
            .px(px(28.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                block(hsla(0., 0., 0.03, 1.))
                    .flex_1()
                    .p(px(6.))
                    .flex()
                    .items_end()
                    .gap(px(2.))
                    .children(bars.into_iter().map(|h: f32| div().flex_1().h(relative(h / 100.)).bg(rgb(0x6DD58C)))),
            )
            .child(block(raised).h(px(15.)))
            .child(block(raised).h(px(20.)));
        let chosen = crate::theme::look(&self.settings.theme).name;
        let mut row = div().flex().flex_wrap().gap(px(20.));
        for (i, (name, label, note, art)) in [
            ("Rillune", "Rillune", "The main window", modern),
            ("Columns", "Columns", "Your own layout", columns),
            ("Amp", "Classic", "A small window", classic),
        ]
        .into_iter()
        .enumerate()
        {
            let on = chosen == name;
            row = row.child(
                div()
                    .id(("design", i))
                    .flex_1()
                    .min_w(px(180.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .cursor_pointer()
                    .child(
                        div()
                            .h(px(138.))
                            .p(px(10.))
                            .rounded(px(self.radius(16.)))
                            .bg(dark)
                            .border_2()
                            .border_color(if on { accent } else { dark })
                            .hover(|c| c.border_color(if on { accent } else { self.hairline() }))
                            .child(art),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .child(div().text_size(desktop::fs(15.)).font_weight(FontWeight::BOLD).child(label))
                            .child(div().text_size(desktop::fs(13.)).text_color(self.muted()).child(note)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_setting("theme", name, window, cx))),
            );
        }
        row.into_any_element()
    }
    /// `.theme-mode-toggle` is a full radius pill padded 4 with a 4 pixel gap,
    /// its buttons `6px 16px` in `12 × 1.1875`; the chosen one is
    /// `secondary-container` at weight 700.
    /// Two short settings share one row and drop below one another when the card is
    /// narrower than they need. Without this the page turns into a long stack of rows with
    /// a control at one end and nothing at the other.
    fn pair(&self, first: AnyElement, second: AnyElement) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(crate::theme::SETTING_PAIR_GAP))
            .child(div().flex_1().min_w(px(260.)).child(first))
            .child(div().flex_1().min_w(px(260.)).child(second))
            .into_any_element()
    }

    fn segmented(
        &self,
        group: &'static str,
        options: &'static [(&'static str, &'static str)],
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_none()
            .flex()
            .items_center()
            .p(px(crate::theme::SEGMENT_PADDING))
            .gap(px(crate::theme::SEGMENT_GAP))
            .rounded_full()
            .bg(self.panel())
            .children(options.iter().enumerate().map(|(index, (label, option))| {
                let chosen = *option == current;
                div()
                    .id((group, index))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .py(px(crate::theme::SEGMENT_BUTTON_PADDING_Y))
                    .px(px(crate::theme::SEGMENT_BUTTON_PADDING_X))
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(desktop::fs(crate::theme::SEGMENT_TYPE))
                    .font_weight(if chosen {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(self.muted())
                    .when(chosen, |piece| {
                        piece
                            .bg(self.secondary_container())
                            .text_color(self.on_secondary_container())
                    })
                    .when(!chosen, |piece| {
                        piece.hover(|state| state.bg(self.raised()).text_color(self.foreground()))
                    })
                    .child(label.to_owned())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_setting(group, option, window, cx);
                    }))
            }))
            .into_any_element()
    }
    fn toggle(&self, id: &'static str, on: bool, cx: &mut Context<Self>) -> AnyElement {
        Switch::new(id)
            .checked(on)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                this.set_toggle(id, *on, cx);
                cx.notify();
            }))
            .into_any_element()
    }
    pub(super) fn choose_setting(
        &mut self,
        group: &'static str,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match group {
            "theme" => {
                self.settings.theme = value.into();
                if value == "Rillune" {
                    // The main window is a program of its own; this one only draws Columns.
                    self.step_aside("--slim");
                }
                // The classic skin is its own lightweight window: save, start it
                // and step aside. It plays on from here.
                if crate::theme::skin(value) == crate::theme::Skin::Amp {
                    self.step_aside("--lite");
                }
                // The dense look is the light palette; Rillune follows its colour mode.
                self.apply_component_theme(window, cx);
                self.save();
                self.catch_up(cx);
            }
            "colormode" => {
                self.settings.color_mode = value.into();
                self.apply_component_theme(window, cx);
                self.save();
            }
            "corners" => {
                self.settings.corner_style = value.into();
                self.save();
            }
            "density" => {
                self.settings.density = value.into();
                self.save();
            }
            "palette" => {
                self.settings.palette_style = value.into();
                self.save();
            }
            "vizstyle" => {
                self.settings.viz_style = value.into();
                self.save();
            }
            "panel" => {
                // The control offers words, and the panel keeps a width. A settings file
                // left by an older version may still hold a number, which is honoured and
                // clamped the way dragging the panel is.
                let asked = match value {
                    "Comfortable" => crate::theme::RIGHT_PANEL_COMFORTABLE,
                    "Roomy" => crate::theme::RIGHT_PANEL_ROOMY,
                    "Wide" => crate::theme::RIGHT_PANEL_WIDE,
                    other => other.parse().unwrap_or(crate::theme::RIGHT_PANEL),
                };
                self.settings.right_panel_width =
                    asked.clamp(crate::theme::RIGHT_PANEL_MIN, crate::theme::RIGHT_PANEL_MAX);
                self.save();
            }
            "source" => {
                self.settings.music_source = value.into();
                self.source = value.into();
                self.save();
            }
            "cookies" => {
                self.settings.cookies = if value == "None" {
                    String::new()
                } else {
                    value.into()
                };
                self.apply_audio(cx);
            }
            "quality" => {
                self.settings.quality = value.into();
                self.save();
                self.apply_audio(cx);
            }
            "mode" => self.modal = Modal::Mode(value.into()),
            "cache" => {
                self.settings.cache_mib = value.parse().unwrap_or(512);
                self.save();
                self.apply_audio(cx);
            }
            "recommendation" => {
                self.settings.recommendation = value.into();
                self.save();
                self.load_home(cx);
            }
            "sleep" => self.set_sleep(value, cx),
            "lyricssource" => {
                self.settings.lyrics_source = value.into();
                self.save();
                self.reload_lyrics();
            }
            "fontsize" => {
                self.desktop.font_size = value.into();
                super::desktop::set_scale(self.desktop.scale());
                self.save_desktop();
            }
            "sidebarside" => {
                self.desktop.sidebar_side = value.into();
                self.save_desktop();
            }
            "playbar" => {
                self.desktop.playbar = value.into();
                self.save_desktop();
            }
            "lyricsfont" => {
                self.desktop.lyrics_font = value.into();
                self.save_desktop();
            }
            "lyricssize" => {
                self.desktop.lyrics_size = value.into();
                self.save_desktop();
            }
            "lyricsalign" => {
                self.desktop.lyrics_align = value.into();
                self.save_desktop();
            }
            "translateto" => {
                self.settings.translate_to = value.into();
                self.save();
                if self.translation_shown {
                    self.request_translation();
                } else {
                    self.translation = None;
                }
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn set_toggle(&mut self, id: &'static str, on: bool, cx: &mut Context<Self>) {
        match id {
            "motion" => self.settings.reduced_motion = on,
            "tint" => self.settings.tint_background = on,
            "sidebar" => self.settings.sidebar_expanded = on,
            "autoplay" => self.settings.autoplay = on,
            "automix" => {
                self.settings.automix = on;
                self.apply_audio(cx);
            }
            "normalize" => {
                self.settings.normalize = on;
                self.apply_audio(cx);
            }
            "remote_host" => {
                self.settings.remote_host = on;
                self.apply_steer(cx);
            }
            // The engine reopens the device and carries on from the same place.
            "exclusive" => {
                self.settings.exclusive = on;
                self.status = (if on {
                    "Exclusive mode: Rillune holds the device, at each song's own rate."
                } else {
                    "Shared mode: other apps can play again."
                })
                .into();
                self.apply_audio(cx);
            }
            "autotranslate" => {
                self.settings.auto_translate = on;
                if on && self.translation.is_none() && !self.translating {
                    self.translation_shown = true;
                    self.request_translation();
                }
            }
            "devices" => self.devices_open = on,
            "offline" => {
                self.settings.offline = on;
                if on {
                    self.forget_search();
                    self.home_worker.cancel();
                    self.radio_worker.cancel();
                    self.searching = false;
                    self.home_loading = false;
                    self.radio_loading = false;
                }
                self.apply_audio(cx);
            }
            "discord" => {
                self.settings.discord_presence = on;
                self.apply_discord();
            }
            "discordartist" => {
                self.settings.discord_show_artist = on;
                self.apply_discord();
            }
            "covaccent" => {
                self.desktop.accent_from_cover = on;
                self.save_desktop();
            }
            "shelfjump" => self.show_shelf("jump", on),
            "shelfmade" => self.show_shelf("made", on),
            "shelfservice" => self.show_shelf("service", on),
            "scrobble" => self.settings.lastfm_scrobble = on,
            "bestcopy" => {
                self.settings.best_copy = on;
                self.apply_audio(cx);
            }
            "tray" => self.settings.keep_in_tray = on,
            "autoupdate" => self.settings.auto_update = on,
            "hotkeys" => {
                self.settings.global_shortcuts = on;
                self.apply_hotkeys();
            }
            _ => {}
        }
        self.save();
    }
    /// Riff writes the number of these two sliders with a percent sign.
    fn percent(&self, value: i32) -> String {
        format!("{value}%")
    }
    /// A 0 to 100 slider with Riff's three hint words under it.
    fn range(
        &self,
        slider: &Entity<SliderState>,
        hints: [&'static str; 3],
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .w(px(220.))
            .child(Slider::new(slider).flex_1())
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(desktop::fs(crate::theme::scaled(12.)))
                    .text_color(self.muted())
                    .children(hints),
            )
            .into_any_element()
    }

    fn appearance(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut swatches = div().flex().items_center().flex_wrap().gap(px(6.));
        for (index, (name, value)) in crate::theme::ACCENTS.into_iter().enumerate() {
            let hex = format!("#{value:06X}");
            let chosen = crate::theme::accent(&self.settings.accent) == value;
            let dot = div()
                .id(("swatch", index))
                .size(px(28.))
                .flex_none()
                .rounded_full()
                .bg(rgb(value))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings.accent = hex.clone();
                    this.status = format!("Accent set to {name}.");
                    this.save();
                    cx.notify();
                }));
            swatches = swatches.child(if chosen {
                dot.child(div().size(px(12.)).rounded_full().bg(self.on_accent()))
                    .into_any_element()
            } else {
                dot.into_any_element()
            });
        }
        let mut colour_rows = vec![
                self.item("Accent", None, swatches.into_any_element()),
                self.item(
                    "Custom accent",
                    None,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().w(px(140.)).child(Input::new(&self.accent_input)))
                        .child(
                            Button::new("apply-accent")
                                .ghost()
                                .small()
                                .label("Apply")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let value = this.accent_input.read(cx).value().to_string();
                                    if value.len() == 7
                                        && value.starts_with('#')
                                        && u32::from_str_radix(&value[1..], 16).is_ok()
                                    {
                                        this.settings.accent = value;
                                        this.save();
                                    } else {
                                        this.status = "Use a color such as #5247D1".into();
                                    }
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ),
                self.item(
                    "Palette style",
                    Some("How far the tones drift from the accent you picked.".into()),
                    self.segmented(
                        "palette",
                        &[
                            ("Classic", "classic"),
                            ("Tonal spot", "tonal-spot"),
                            ("Expressive", "expressive"),
                            ("Vibrant", "vibrant"),
                            ("Neutral", "neutral"),
                        ],
                        // The segmented control compares stored values, not labels.
                        crate::palette::Style::parse(&self.settings.palette_style).key(),
                        cx,
                    ),
                ),
                self.item(
                    "Intensity",
                    Some(self.percent(self.settings.theme_intensity)),
                    self.range(&self.intensity_slider, ["Gray", "Soft", "Vivid"], cx),
                ),
                self.item(
                    "Brightness",
                    Some(self.percent(self.settings.theme_brightness)),
                    self.range(&self.brightness_slider, ["Dark", "Default", "Bright"], cx),
                ),
            ];
        // The other two designs wear their own colours, so what builds a palette would
        // change nothing there and is not shown.
        let rillune = crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Rillune;
        let pane = self.bare_section(pane, "Design", self.design_cards(cx));
        if !rillune {
            return self.look_more(pane, Vec::new(), cx);
        }
        let palette_rows = colour_rows.split_off(1);
        let pane = self.bare_section(pane, "Theme", self.theme_gallery(cx));
        let mut rows = vec![self.item(
            "Colour mode",
            None,
            self.segmented(
                "colormode",
                &[("Light", "Light"), ("Dark", "Dark"), ("System", "System")],
                match self.settings.color_mode.as_str() {
                    "Light" | "System" => self.settings.color_mode.as_str(),
                    _ => "Dark",
                },
                cx,
            ),
        )];
        rows.append(&mut colour_rows);
        rows.push(self.item(
            "Corners",
            None,
            self.segmented(
                "corners",
                &[("Sharp", "Sharp"), ("Soft", "Soft"), ("Round", "Round")],
                match self.settings.corner_style.as_str() {
                    "Sharp" | "Round" => self.settings.corner_style.as_str(),
                    _ => "Soft",
                },
                cx,
            ),
        ));
        rows.push(self.item(
            "Text size",
            None,
            self.segmented(
                "fontsize",
                &[("Small", "Small"), ("Default", "Default"), ("Large", "Large"), ("Larger", "Larger")],
                &self.desktop.font_size,
                cx,
            ),
        ));
        rows.push(self.item(
            "Rows",
            None,
            self.segmented(
                "density",
                &[("Compact", "Compact"), ("Comfortable", "Comfortable"), ("Spacious", "Spacious")],
                match self.settings.density.as_str() {
                    "Compact" | "Spacious" => self.settings.density.as_str(),
                    _ => "Comfortable",
                },
                cx,
            ),
        ));
        let pane = self.section(pane, "", rows);
        self.look_more(pane, palette_rows, cx)
    }
    /// The rest of Look: closed until asked for.
    fn look_more(&self, pane: Stateful<Div>, palette: Vec<AnyElement>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.section(pane, "On Home", self.shelf_rows(cx));
        let pane = self.more_button(pane, cx);
        if !self.settings_more {
            return pane;
        }
        let pane = if palette.is_empty() {
            pane
        } else {
            let pane = self.section(pane, "Palette", palette);
            let pane = self.section(pane, "Your themes", vec![self.saved_theme_row(cx)]);
            self.section(pane, "Your own colours", self.custom_colour_rows(cx))
        };
        self.visual_sections(self.interface(pane, cx), cx)
    }
    /// Type size, the cover's colour, where the sidebar sits and the play bar's size.
    fn layout_sections(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.section(
            pane,
            "Layout",
            vec![
                self.item(
                    "Accent from the cover",
                    Some("The accent follows the colour of the cover that is playing.".into()),
                    self.toggle("covaccent", self.desktop.accent_from_cover, cx),
                ),
                self.pair(
                    self.item(
                        "Sidebar side",
                        None,
                        self.segmented(
                            "sidebarside",
                            &[("Left", "Left"), ("Right", "Right")],
                            &self.desktop.sidebar_side,
                            cx,
                        ),
                    ),
                    self.item(
                        "Play bar",
                        None,
                        self.segmented(
                            "playbar",
                            &[("Large", "Large"), ("Compact", "Compact")],
                            &self.desktop.playbar,
                            cx,
                        ),
                    ),
                ),
            ],
        );
        self.section(
            pane,
            "Lyrics",
            vec![
                self.item(
                    "Typeface",
                    Some("The lyrics panel's own type.".into()),
                    self.segmented(
                        "lyricsfont",
                        &[("Sans", "Sans"), ("Serif", "Serif"), ("Mono", "Mono")],
                        &self.desktop.lyrics_font,
                        cx,
                    ),
                ),
                self.item(
                        "Size",
                        None,
                        self.segmented(
                            "lyricssize",
                            &[("Small", "Small"), ("Medium", "Medium"), ("Large", "Large")],
                            &self.desktop.lyrics_size,
                            cx,
                        ),
                    ),
                self.item(
                        "Alignment",
                        None,
                        self.segmented(
                            "lyricsalign",
                            &[("Left", "Left"), ("Center", "Center"), ("Right", "Right")],
                            &self.desktop.lyrics_align,
                            cx,
                        ),
                    ),
            ],
        )
    }
    fn show_shelf(&mut self, key: &str, on: bool) {
        if let Some(entry) = self.desktop.home_shelves.iter_mut().find(|(k, _)| k == key) {
            entry.1 = on;
        }
        self.save_desktop();
    }
    /// One row for each Home shelf: shown or not, and moved up or down.
    fn shelf_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = self.desktop.home_shelves.len();
        self.desktop
            .home_shelves
            .iter()
            .enumerate()
            .map(|(at, (key, shown))| {
                let name = super::desktop::SHELVES
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, name)| *name)
                    .unwrap_or("Shelf");
                // Each switch is written out so the settings check can see its name.
                let switch = match key.as_str() {
                    "jump" => self.toggle("shelfjump", *shown, cx),
                    "made" => self.toggle("shelfmade", *shown, cx),
                    _ => self.toggle("shelfservice", *shown, cx),
                };
                let up_key = key.clone();
                let down_key = key.clone();
                let control = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        glyph_button(("shelf-up", at), "Move up", "chevron-up", self.muted())
                            .disabled(at == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.desktop.move_shelf(&up_key, -1);
                                this.save_desktop();
                                cx.notify();
                            })),
                    )
                    .child(
                        glyph_button(("shelf-down", at), "Move down", "chevron-down", self.muted())
                            .disabled(at + 1 == count)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.desktop.move_shelf(&down_key, 1);
                                this.save_desktop();
                                cx.notify();
                            })),
                    )
                    .child(div().w(px(8.)))
                    .child(switch)
                    .into_any_element();
                self.item(name, None, control)
            })
            .collect()
    }
    /// The visualiser and the rest of Appearance, shared by every skin.
    fn visual_sections(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.layout_sections(pane, cx);
        let pane = self.section(
            pane,
            "Visualizer",
            vec![
                self.item(
                    "Shape",
                    None,
                    self.segmented(
                        "vizstyle",
                        &[("Bars", "bars"), ("Wave", "wave")],
                        crate::theme::viz_style_label(&self.settings.viz_style),
                        cx,
                    ),
                ),
                // Riff's three panel-visualizer sliders, with its own labels,
                // ranges and starting values.
                self.item(
                    "Opacity",
                    Some(self.percent(self.settings.panel_viz_opacity)),
                    self.range(
                        &self.viz_opacity_slider,
                        ["Barely", "Default", "Strong"],
                        cx,
                    ),
                ),
                self.item(
                    "Sensitivity",
                    Some(self.percent(self.settings.panel_viz_sens)),
                    self.range(&self.viz_sens_slider, ["Calm", "Default", "Jumpy"], cx),
                ),
                self.item(
                    "Smoothness",
                    Some(self.percent(self.settings.panel_viz_smooth)),
                    self.range(&self.viz_smooth_slider, ["Lively", "Default", "Glassy"], cx),
                ),
            ],
        );
        self.section(
            pane,
            "Window and motion",
            vec![
                self.item(
                    "Apply intensity to background",
                    Some(
                        "Tint the surfaces with the accent at the strength Intensity asks for."
                            .into(),
                    ),
                    self.toggle("tint", self.settings.tint_background, cx),
                ),
                self.item(
                    "Reduced motion",
                    Some("Stops the fades and lifts. Hover and press states stay.".into()),
                    self.toggle("motion", self.settings.reduced_motion, cx),
                ),
            ],
        )
    }
    fn interface(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.section(
            pane,
            "Window",
            vec![self.item(
                "Arrangement",
                None,
                self.segmented(
                    "mode",
                    &[
                        ("Modern", "Modern"),
                        ("Classic", "Classic"),
                        ("Studio", "Studio"),
                    ],
                    &self.settings.mode,
                    cx,
                ),
            ),
            self.item(
                "Now playing panel",
                None,
                self.segmented(
                    "panel",
                    &[
                        ("Comfortable", "340"),
                        ("Roomy", "420"),
                        ("Wide", "520"),
                    ],
                    &(self.settings.right_panel_width.round() as i32).to_string(),
                    cx,
                ),
            ),
            self.item(
                    "Expanded sidebar",
                    None,
                    self.toggle("sidebar", self.settings.sidebar_expanded, cx),
                ),
],
        );
        pane
    }
    fn playback(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        // The card used to carry every output as a chip of its own, which on a machine with
        // four sound cards is four rows of noise in the middle of the page. The box says
        // where sound is going and how many outputs there are; the list appears when it is
        // pressed and goes away the same way, or with Escape.
        let open = self.devices_open;
        let (title, from) = if self.settings.device.is_empty() {
            let (title, from) = output_name(&self.state.device);
            ("System default".to_owned(), if from.is_empty() { title } else { format!("{title}, {from}") })
        } else {
            output_name(&self.settings.device)
        };
        let control = div()
            .id("toggle-devices")
            .w(px(300.))
            .max_w_full()
            .h(px(44.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(self.radius(12.)))
            .bg(self.raised())
            .cursor_pointer()
            .hover(|d| d.bg(self.highest()))
            .child(icon("volume").size(px(18.)).text_color(self.muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(desktop::fs(13.5)).font_weight(FontWeight::MEDIUM).child(title))
                    .when(!from.is_empty(), |d| {
                        d.child(div().truncate().text_size(desktop::fs(11.5)).text_color(self.muted()).child(from))
                    }),
            )
            .child(icon(if open { "chevron-up" } else { "chevron-down" }).size(px(16.)).text_color(self.muted()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.devices_open = !this.devices_open;
                if this.devices_open {
                    this.devices = crate::audio::devices();
                }
                cx.notify();
            }));
        // Opened, the outputs are rows of their own under the setting: a tick at the one
        // in use, and those of one interface together.
        let mut outputs: Vec<(String, String, String)> = vec![(String::new(), "System default".into(), "Follows what the system uses".into())];
        let mut found: Vec<(String, String, String)> = self
            .devices
            .iter()
            .map(|name| {
                let (title, from) = output_name(name);
                (name.clone(), title, from)
            })
            .collect();
        found.sort_by(|a, b| a.2.to_lowercase().cmp(&b.2.to_lowercase()).then_with(|| a.1.cmp(&b.1)));
        outputs.extend(found);
        let list = open.then(|| {
            let rows = outputs.into_iter().enumerate().map(|(i, (name, title, from))| {
                let on = self.settings.device == name;
                div()
                    .id(("output", i))
                    .w_full()
                    .h(px(46.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(self.radius(10.)))
                    .cursor_pointer()
                    .bg(if on { self.accent_container() } else { gpui::transparent_black() })
                    .text_color(if on { self.on_accent_container() } else { self.foreground() })
                    .when(!on, |d| d.hover(|d| d.bg(self.raised())))
                    .child(div().w(px(18.)).flex_none().when(on, |d| d.child(icon("check").size(px(18.)))))
                    .child(div().flex_1().min_w_0().truncate().text_size(desktop::fs(13.5)).font_weight(FontWeight::MEDIUM).child(title))
                    .child(
                        div()
                            .max_w(relative(0.5))
                            .truncate()
                            .text_size(desktop::fs(12.5))
                            .when(!on, |d| d.text_color(self.muted()))
                            .child(from),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.device = name.clone();
                        this.devices_open = false;
                        this.apply_audio(cx);
                    }))
            });
            div().w_full().px(px(12.)).pb(px(12.)).flex().flex_col().gap(px(2.)).children(rows).into_any_element()
        });
        let pane = self.section(
            pane,
            "Playing",
            {
                let mut rows = vec![self.item("Output device", Some("Where the sound comes out.".into()), control.into_any_element())];
                rows.extend(list);
                rows.extend([
                self.item(
                    "Exclusive mode",
                    Some(if cfg!(windows) {
                        "Bit-perfect. Other apps go quiet meanwhile.".into()
                    } else {
                        "Windows only. On Linux, choose an ALSA hw: device instead.".into()
                    }),
                    self.toggle("exclusive", self.settings.exclusive, cx),
                ),
                self.item(
                    "Your phone may steer this computer",
                    Some(match self.steer_host.as_ref().and_then(|(h, _)| rillune_core::remote::address(h.port)) {
                        Some(at) => format!("Rillune on a phone on the same Wi-Fi plays and picks songs here, after you allow it once with a code. An iPhone reaches it at {at}.").into(),
                        None => "Rillune on a phone on the same Wi-Fi plays and picks songs here, after you allow it once with a code.".into(),
                    }),
                    self.toggle("remote_host", self.settings.remote_host, cx),
                ),
                ]);
                rows
            },
        );
        let pane = self.section(
            pane,
            "What comes next",
            vec![
                    self.item(
                        "Automix",
                        Some(super::automix::ABOUT.into()),
                        self.toggle("automix", self.settings.automix, cx),
                    ),
                    self.item(
                        "Work offline",
                        None,
                        self.toggle("offline", self.settings.offline, cx),
                    ),
                    self.item(
                        "Keep playing similar songs",
                        None,
                        self.toggle("autoplay", self.settings.autoplay, cx),
                    ),
                self.item(
                    "Even loudness",
                    None,
                    self.toggle("normalize", self.settings.normalize, cx),
                ),
                self.item(
                    "Recommendations",
                    None,
                    self.segmented(
                        "recommendation",
                        &[
                            ("Familiar", "Familiar"),
                            ("Balanced", "Balanced"),
                            ("Discovery", "Discovery"),
                        ],
                        &self.settings.recommendation,
                        cx,
                    ),
                ),
            ],
        );
        let source = crate::lyrics::Provider::from_key(&self.settings.lyrics_source)
            .map_or(crate::lyrics::AUTO, crate::lyrics::Provider::key);
        let translator = if self.settings.deepl_key.trim().is_empty() {
            "Without a key, Google Translate does the translating. A DeepL key is used instead when one is saved here."
        } else {
            "DeepL translates with the saved key, and Google Translate steps in if DeepL refuses it."
        };
        self.section(
            pane,
            "Lyrics",
            vec![
                self.item(
                    "Lyrics source",
                    None,
                    self.segmented("lyricssource", &crate::lyrics::SOURCES, source, cx),
                ),
                self.item(
                    "Translate automatically",
                    None,
                    self.toggle("autotranslate", self.settings.auto_translate, cx),
                ),
                self.item(
                    "Translate into",
                    None,
                    self.segmented(
                        "translateto",
                        &crate::lyrics::translate::LANGUAGES,
                        &self.settings.translate_to,
                        cx,
                    ),
                ),
                self.item(
                    "DeepL key",
                    Some(translator.into()),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().w(px(220.)).child(Input::new(&self.deepl_input)))
                        .child(
                            Button::new("save-deepl")
                                .ghost()
                                .small()
                                .label("Save")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let key = this.deepl_input.read(cx).value().trim().to_string();
                                    this.status = if key.is_empty() {
                                        "Google Translate will translate lyrics.".into()
                                    } else {
                                        "DeepL will translate lyrics.".into()
                                    };
                                    this.settings.deepl_key = key;
                                    this.translation = None;
                                    this.save();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ),
            ],
        )
    }

    fn connections(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let tools = self.tool_status_text();
        let folder = rillune_core::download::folder_words(&self.download_folder());
        let signed_in = if self.settings.cookies.is_empty() {
            "None".to_string()
        } else {
            self.settings.cookies.clone()
        };
        const M: (&str, &str) = (crate::provider::MUSIC, crate::provider::MUSIC);
        const S: (&str, &str) = (crate::source::subsonic::SOURCE, crate::source::subsonic::SOURCE);
        const A: (&str, &str) = (crate::source::archive::SOURCE, crate::source::archive::SOURCE);
        const C: (&str, &str) = ("SoundCloud", "SoundCloud");
        let sources: &'static [(&'static str, &'static str)] =
            if crate::source::subsonic::signed_in() { &[M, S, A, C] } else { &[M, A, C] };
        let field = |input: &Entity<InputState>| {
            div()
                .w(px(240.))
                .child(Input::new(input))
                .into_any_element()
        };
        let account = if self.system.lastfm_user.is_some() {
            Button::new("lastfm-disconnect")
                .ghost()
                .small()
                .label("Disconnect")
                .on_click(cx.listener(|this, _, _, cx| this.lastfm_disconnect(cx)))
        } else if self.system.lastfm_waiting {
            Button::new("lastfm-cancel")
                .ghost()
                .small()
                .label("Cancel")
                .on_click(cx.listener(|this, _, _, cx| this.lastfm_cancel(cx)))
        } else {
            Button::new("lastfm-connect")
                .ghost()
                .small()
                .label("Connect")
                .on_click(cx.listener(|this, _, _, cx| this.lastfm_connect(cx)))
        };
        let pane = self.section(
            pane,
            "Where your music is",
            vec![
                self.item(
                    "This computer",
                    Some(match self.settings.watched.len() {
                        0 => "Songs and folders, in any format. New songs in a folder you add come in by themselves.".into(),
                        1 => format!("Watching {} for new songs.", self.settings.watched[0]),
                        n => format!("Watching {n} folders for new songs."),
                    }),
                    div()
                        .flex()
                        .gap(px(8.))
                        .when(!self.settings.watched.is_empty(), |row| {
                            row.child(Button::new("settings-unwatch").ghost().small().label("Stop watching").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.settings.watched.clear();
                                    this.save();
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(Button::new("settings-add-folder").ghost().small().label("Add a folder").on_click(
                            cx.listener(|this, _, _, cx| this.ask_folder(cx, |this, p, cx| this.import_paths(vec![p], cx))),
                        ))
                        .into_any_element(),
                ),
                self.server_item(cx),
                self.item(
                    "Search first on",
                    None,
                    self.segmented("source", sources, &self.settings.music_source, cx),
                ),
                self.item(
                    "Play the best copy",
                    Some("A song from a service plays from your own files or your server when the same recording is there.".into()),
                    self.toggle("bestcopy", self.settings.best_copy, cx),
                ),
                self.item(
                    "Streaming quality",
                    Some("For YouTube Music. Higher needs more of your connection.".into()),
                    self.segmented(
                        "quality",
                        &[
                            ("Low", "Low"),
                            ("Medium", "Medium"),
                            ("High", "High"),
                            ("Max", "Max"),
                        ],
                        match self.settings.quality.as_str() {
                            "Low" | "High" | "Max" => self.settings.quality.as_str(),
                            _ => "Medium",
                        },
                        cx,
                    ),
                ),
            ]
            .into_iter()
            .chain(cfg!(windows).then(|| {
                self.item("Exclusive mode", Some("Bit-perfect. Other apps go quiet meanwhile.".into()), self.toggle("exclusive", self.settings.exclusive, cx))
            }))
            .collect(),
        );
        let pane = self.sources_section(pane, cx);
        let pane = self.section(
            pane,
            "Bring things over",
            vec![
                self.item(
                    "Import a playlist",
                    Some("A link, a file, or another app.".into()),
                    Button::new("settings-import")
                        .primary()
                        .small()
                        .label("Import")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal = Modal::Import;
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ],
        );
        let pane = self.section(
            pane,
            "Share what plays",
            vec![
                self.item(
                    "Discord",
                    Some(self.discord_hint()),
                    self.toggle("discord", self.settings.discord_presence, cx),
                ),
                self.item("Last.fm", Some(self.lastfm_hint()), account.into_any_element()),
            ],
        );
        let pane = self.storage_section(pane, cx);
        let pane = self.more_button(pane, cx);
        if !self.settings_more {
            return pane;
        }
        let pane = self.section(
            pane,
            "Downloads and tools",
            vec![
                self.item(
                    "Browser sign-in",
                    Some("For songs a service only plays to someone signed in.".into()),
                    self.segmented(
                        "cookies",
                        &[
                            ("None", "None"),
                            ("Chrome", "chrome"),
                            ("Firefox", "firefox"),
                            ("Edge", "edge"),
                            ("Brave", "brave"),
                            ("Safari", "safari"),
                        ],
                        &signed_in,
                        cx,
                    ),
                ),
                self.item(
                    "Required tools",
                    Some(tools),
                    Button::new("install-tools")
                        .ghost()
                        .small()
                        .label("Download")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal = Modal::Tools;
                            if !this.tools_ready {
                                this.start_tools(cx);
                            }
                        }))
                        .into_any_element(),
                ),
                self.item(
                    "Tool locations",
                    Some(format!(
                        "yt-dlp: {}  |  FFmpeg: {}",
                        self.tools().yt_dlp.display(),
                        self.tools().ffmpeg.display()
                    )),
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            Button::new("select-ytdlp")
                                .ghost()
                                .small()
                                .label("Choose yt-dlp")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ask_file(rfd::AsyncFileDialog::new(), cx, |this, p, cx| {
                                        this.settings.yt_dlp = p.to_string_lossy().into_owned();
                                        this.apply_audio(cx);
                                        this.status = "yt-dlp location saved.".into();
                                    });
                                })),
                        )
                        .child(
                            Button::new("select-ffmpeg")
                                .ghost()
                                .small()
                                .label("Choose FFmpeg")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ask_file(rfd::AsyncFileDialog::new(), cx, |this, p, cx| {
                                        this.settings.ffmpeg = p.to_string_lossy().into_owned();
                                        this.apply_audio(cx);
                                        this.status = "FFmpeg location saved.".into();
                                    });
                                })),
                        )
                        .into_any_element(),
                ),
                self.item(
                    "Downloads",
                    Some(folder),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(desktop::fs(crate::theme::SETTING_HINT))
                                .text_color(self.outline())
                                .child(self.download_text()),
                        )
                        .child(
                            Button::new("choose-downloads")
                                .ghost()
                                .small()
                                .label("Choose folder")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ask_folder(cx, |this, chosen, _| {
                                        this.settings.downloads =
                                            chosen.to_string_lossy().into_owned();
                                        this.save();
                                        this.status = format!(
                                            "Downloads now go to {}.",
                                            rillune_core::download::folder_words(&this.download_folder())
                                        );
                                    });
                                })),
                        )
                        .into_any_element(),
                ),
                self.item(
                    "Keep at most",
                    Some("How much of the music you stream is kept on the disk.".into()),
                    self.segmented(
                        "cache",
                        &[
                            ("128", "128 MB"),
                            ("256", "256 MB"),
                            ("512", "512 MB"),
                            ("1024", "1 GB"),
                        ],
                        &self.settings.cache_mib.to_string(),
                        cx,
                    ),
                ),
            ],
        );
        self.section(
            pane,
            "Accounts",
            vec![
                self.item(
                    "Show the artist on Discord",
                    None,
                    self.toggle("discordartist", self.settings.discord_show_artist, cx),
                ),
                self.item(
                    "Last.fm API key",
                    Some("From last.fm/api/account/create.".into()),
                    field(&self.system.lastfm_key),
                ),
                self.item("Last.fm shared secret", None, field(&self.system.lastfm_secret)),
                self.item(
                    "Scrobble to Last.fm",
                    None,
                    self.toggle("scrobble", self.settings.lastfm_scrobble, cx),
                ),
            ],
        )
    }
    /// The listener's own music server: where it is and who they are there.
    fn server_item(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::source::subsonic;
        if let Some(account) = subsonic::account() {
            return self.item(
                "Your music server",
                Some(format!("{} on {}", account.user, account.server)),
                div()
                    .flex()
                    .gap(px(8.))
                    .child(Button::new("server-sign-out").ghost().small().label("Disconnect").on_click(cx.listener(
                        |this, _, _, cx| {
                            subsonic::sign_out();
                            if this.source == subsonic::SOURCE {
                                this.source = crate::provider::MUSIC.into();
                                this.settings.music_source = this.source.clone();
                                this.save();
                            }
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            );
        }
        let field = |input: &Entity<InputState>, wide: f32| div().w(px(wide)).child(Input::new(input));
        self.item(
            "Your music server",
            Some(if self.system.server_note.is_empty() {
                "From Navidrome, Jellyfin or any Subsonic server.".into()
            } else {
                self.system.server_note.clone()
            }),
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(field(&self.system.server_url, 190.))
                .child(field(&self.system.server_user, 110.))
                .child(field(&self.system.server_password, 120.))
                .child(
                    Button::new("server-connect")
                        .primary()
                        .small()
                        .label(if self.system.server_busy { "Connecting" } else { "Connect" })
                        .disabled(self.system.server_busy)
                        .on_click(cx.listener(|this, _, window, cx| this.server_connect(window, cx))),
                )
                .into_any_element(),
        )
    }
    fn server_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = |input: &Entity<InputState>, cx: &Context<Self>| input.read(cx).value().to_string();
        let (url, user, password) = (
            read(&self.system.server_url, cx),
            read(&self.system.server_user, cx),
            read(&self.system.server_password, cx),
        );
        self.system.server_busy = true;
        self.system.server_note.clear();
        let asked = cx
            .background_executor()
            .spawn(async move { crate::source::subsonic::sign_in(&url, &user, &password).map_err(|e| e.to_string()) });
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.system.server_busy = false;
                match answer {
                    Ok(_) => {
                        // The password has done its work and is not kept, here either.
                        this.system.server_password.update(cx, |i, cx| i.set_value("", window, cx));
                        this.status = "Your music server is connected.".into();
                    }
                    Err(e) => this.system.server_note = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn keyboard(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let caps = keys::SHORTCUTS.into_iter().map(|(key, what)| {
            div()
                .w(relative(0.5))
                .min_w(px(260.))
                .h(px(48.))
                .px(px(20.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().truncate().text_size(desktop::fs(15.)).child(what.to_owned()))
                .child(
                    div()
                        .flex_none()
                        .h(px(28.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(self.radius(8.)))
                        .bg(self.highest())
                        .text_size(desktop::fs(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(key.to_owned()),
                )
        });
        let list = div()
            .w_full()
            .py(px(8.))
            .flex()
            .flex_wrap()
            .rounded(px(self.radius(crate::theme::SETTING_ITEM_RADIUS)))
            .bg(self.panel())
            .children(caps)
            .into_any_element();
        // Wayland has no global hotkeys, so the switch is shown off and cannot be moved.
        let switch = if crate::integrations::hotkeys::wayland() {
            Switch::new("hotkeys-wayland")
                .checked(false)
                .disabled(true)
                .into_any_element()
        } else {
            self.toggle("hotkeys", self.settings.global_shortcuts, cx)
        };
        let pane = self.section(pane, "", vec![self.item("From any app", Some(self.hotkey_hint()), switch)]);
        self.bare_section(pane, "In Rillune", list)
    }
    /// What is kept on the disk and can go, each with its size and a button.
    fn storage_section(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        use rillune_core::storage::{self, Kind};
        let used = {
            let mut held = self.storage.borrow_mut();
            if held.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(10)) {
                *held = Some((Instant::now(), storage::used(&self.data)));
            }
            held.as_ref().map(|(_, u)| u.clone()).unwrap_or_default()
        };
        let whole: u64 = used.iter().map(|(_, n)| n).sum();
        let row = |name: &'static str, n: u64, kind: Option<Kind>| {
            let button = Button::new(name).small().label(if kind.is_some() { "Clear" } else { "Clear all" }).disabled(n == 0);
            let button = if kind.is_some() { button.ghost() } else { button.primary() };
            self.item(
                name,
                Some(if kind.is_some() { storage::size(n) } else { format!("{}. {}", storage::size(n), storage::limits(self.settings.cache_mib)) }),
                button
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The song that plays and the two after it stay.
                        let q = &this.state.queue;
                        let keep: Vec<String> = q.tracks.iter().skip(q.current.unwrap_or(0)).take(3).map(|t| t.id.clone()).collect();
                        let freed = storage::clear(&this.data, kind, &keep);
                        *this.storage.borrow_mut() = None;
                        this.say(format!("{} cleared.", storage::size(freed)), ToastKind::Success, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        };
        let mut rows = vec![row("Everything that can be cleared", whole, None)];
        rows.extend(used.into_iter().map(|(k, n)| row(k.name(), n, Some(k))));
        self.section(pane, "Storage", rows)
    }
    /// Save, start one of the lighter windows, and end: it plays on from here.
    fn step_aside(&mut self, edition: &str) {
        let playing = self.state.playing;
        self.handing_over = Some(playing);
        self.state = self.engine.flush();
        Arc::make_mut(&mut self.state.queue).resume_playing = playing;
        self.save();
        let _ = self.engine.send(Command::Stop);
        if crate::hand_over(Some(edition)).is_ok() {
            std::process::exit(0);
        }
        self.handing_over = None;
    }
    fn about(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        self.section(
            pane,
            "",
            vec![
                self.item(
                    &format!("Rillune {}", env!("CARGO_PKG_VERSION")),
                    Some("A music player by apisalam.".into()),
                    Button::new("about")
                        .ghost()
                        .small()
                        .label("Credits and licenses")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal = Modal::About;
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
                self.item("Updates", Some(self.update_hint()), self.update_controls(cx)),
                self.item(
                    "Update by itself",
                    None,
                    self.toggle("autoupdate", self.settings.auto_update, cx),
                ),
                self.item(
                    "Rillune",
                    Some("The main window. This one only draws Columns.".into()),
                    Button::new("open-slim")
                        .ghost()
                        .small()
                        .label("Switch")
                        .on_click(cx.listener(|this, _, _, _| {
                            this.settings.theme = "Rillune".into();
                            this.step_aside("--slim")
                        }))
                        .into_any_element(),
                ),
                self.item(
                    "Keep playing in the tray",
                    Some(self.tray_hint()),
                    self.toggle("tray", self.settings.keep_in_tray, cx),
                ),
            ],
        )
    }
}

/// Themes: the gallery, the listener's own, and their colours.
impl PlayerApp {
    /// Put a whole theme in place: settings, the colour fields, the widget kit.
    fn use_theme(&mut self, theme: &crate::model::SavedTheme, window: &mut Window, cx: &mut Context<Self>) {
        theme.apply(&mut self.settings);
        let values = [
            self.settings.custom_background.clone(),
            self.settings.custom_surface.clone(),
            self.settings.custom_text.clone(),
        ];
        for (input, value) in self.colour_inputs.clone().iter().zip(values) {
            input.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        let accent = self.settings.accent.clone();
        self.accent_input.update(cx, |field, cx| field.set_value(accent, window, cx));
        let (intensity, brightness) = (self.settings.theme_intensity as f32, self.settings.theme_brightness as f32);
        self.intensity_slider.update(cx, |s, cx| s.set_value(intensity, window, cx));
        self.brightness_slider.update(cx, |s, cx| s.set_value(brightness, window, cx));
        self.apply_component_theme(window, cx);
        self.status = format!("Theme: {}.", theme.name);
        self.save();
        cx.notify();
    }

    /// A small card showing a theme's colours: its background, a raised surface and
    /// its accent, with its name.
    fn theme_card(&self, id: ElementId, theme: &crate::model::SavedTheme, chosen: bool) -> Stateful<Div> {
        let light = theme.color_mode == "Light";
        let base = crate::theme::live(
            if light { "Light" } else { "Rillune" },
            &theme.accent,
            &theme.palette_style,
            theme.intensity,
            theme.brightness,
            theme.tint_background,
        );
        let p = crate::theme::customise(base, &theme.background, &theme.surface, &theme.text);
        div()
            .id(id)
            .w(px(112.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(self.radius(12.)))
            .bg(rgb(p.background))
            .border_2()
            .border_color(if chosen { self.accent() } else { rgb(p.border).into() })
            .cursor_pointer()
            .child(
                div()
                    .h(px(34.))
                    .rounded(px(self.radius(8.)))
                    .bg(rgb(p.panel))
                    .flex()
                    .items_end()
                    .gap(px(4.))
                    .p(px(6.))
                    .child(div().w(px(26.)).h(px(6.)).rounded_full().bg(rgb(p.accent)))
                    .child(div().w(px(14.)).h(px(6.)).rounded_full().bg(rgb(p.muted))),
            )
            .child(
                div()
                    .text_size(desktop::fs(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.foreground))
                    .truncate()
                    .child(theme.name.clone()),
            )
    }

    pub(super) fn theme_gallery(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = crate::model::SavedTheme::from_settings("", &self.settings);
        let mut row = div().flex().flex_wrap().gap(px(8.));
        for (i, theme) in crate::model::built_in_themes().into_iter().enumerate() {
            let chosen = crate::model::SavedTheme { name: String::new(), ..theme.clone() } == current;
            row = row.child(
                self.theme_card(ElementId::Name(format!("theme-built-{i}").into()), &theme, chosen)
                    .on_click(cx.listener(move |this, _, window, cx| this.use_theme(&theme, window, cx))),
            );
        }
        row.into_any_element()
    }

    pub(super) fn saved_theme_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = crate::model::SavedTheme::from_settings("", &self.settings);
        let mut row = div().flex().flex_wrap().items_start().gap(px(8.));
        for (i, theme) in self.settings.saved_themes.iter().cloned().enumerate() {
            let chosen = crate::model::SavedTheme { name: String::new(), ..theme.clone() } == current;
            let applied = theme.clone();
            row = row.child(
                div()
                    .relative()
                    .child(
                        self.theme_card(ElementId::Name(format!("theme-own-{i}").into()), &theme, chosen)
                            .on_click(cx.listener(move |this, _, window, cx| this.use_theme(&applied, window, cx))),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("theme-own-remove-{i}").into()))
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .size(px(20.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(self.raised())
                            .cursor_pointer()
                            .child(icon("close").size(px(11.)).text_color(self.foreground()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i < this.settings.saved_themes.len() {
                                    let gone = this.settings.saved_themes.remove(i);
                                    this.status = format!("Removed {}.", gone.name);
                                    this.save();
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                Button::new("theme-save")
                    .primary()
                    .small()
                    .label("Save current")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let n = this.settings.saved_themes.len() + 1;
                        let theme = crate::model::SavedTheme::from_settings(&format!("My theme {n}"), &this.settings);
                        this.settings.saved_themes.push(theme);
                        this.status = format!("Saved as My theme {n}.");
                        this.save();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("theme-import")
                    .ghost()
                    .small()
                    .label("Import…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let _ = this;
                        let dialog = rfd::AsyncFileDialog::new().add_filter("Rillune theme", &["json"]);
                        // The theme's colours go into fields of the window, so this one
                        // comes back with the window in hand.
                        cx.spawn_in(window, async move |this, cx| {
                            let Some(file) = dialog.pick_file().await else { return };
                            let path = file.path().to_path_buf();
                            let _ = this.update_in(cx, |this, window, cx| {
                                match std::fs::read(&path)
                                    .map_err(|e| e.to_string())
                                    .and_then(|b| serde_json::from_slice::<crate::model::SavedTheme>(&b).map_err(|e| e.to_string()))
                                {
                                    Ok(theme) => {
                                        this.settings.saved_themes.push(theme.clone());
                                        this.use_theme(&theme, window, cx);
                                    }
                                    Err(e) => {
                                        this.status = format!("That file is not a Rillune theme: {e}");
                                        cx.notify();
                                    }
                                }
                            });
                        })
                        .detach();
                    })),
            )
            .child(
                Button::new("theme-export")
                    .ghost()
                    .small()
                    .label("Export…")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let theme = crate::model::SavedTheme::from_settings("My Rillune theme", &this.settings);
                        let dialog = rfd::AsyncFileDialog::new()
                            .add_filter("Rillune theme", &["json"])
                            .set_file_name("rillune-theme.json");
                        this.ask(async move { dialog.save_file().await }, cx, move |this, file, _| {
                            let path = file.path().to_path_buf();
                            this.status = match serde_json::to_vec_pretty(&theme)
                                .map_err(|e| e.to_string())
                                .and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string()))
                            {
                                Ok(()) => "Theme exported.".into(),
                                Err(e) => format!("The theme could not be saved: {e}"),
                            };
                        });
                    })),
            );
        self.item(
            "Your themes",
            Some(if self.settings.saved_themes.is_empty() {
                "Save the look you have built, or bring one in from a file.".into()
            } else {
                "Press one to wear it; the cross removes it.".into()
            }),
            div().flex().flex_col().gap(px(10.)).child(row).child(buttons).into_any_element(),
        )
    }

    pub(super) fn custom_colour_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = [
            self.settings.custom_background.clone(),
            self.settings.custom_surface.clone(),
            self.settings.custom_text.clone(),
        ];
        let shown = self.tint();
        let now = [shown.background, shown.panel, shown.foreground];
        let names = ["Background", "Surface", "Text"];
        let hints = [
            "Behind everything. Empty follows the palette.",
            "Cards, the sidebar and the panel.",
            "Words and icons.",
        ];
        let mut rows = Vec::new();
        for k in 0..3 {
            let input = self.colour_inputs[k].clone();
            let set = !current[k].is_empty();
            rows.push(self.item(
                names[k],
                Some(hints[k].into()),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(26.))
                            .flex_none()
                            .rounded(px(self.radius(7.)))
                            .border_1()
                            .border_color(self.hairline())
                            .bg(rgb(now[k])),
                    )
                    .child(div().w(px(120.)).child(Input::new(&input)))
                    .child(
                        Button::new(ElementId::Name(format!("colour-apply-{k}").into()))
                            .ghost()
                            .small()
                            .label("Apply")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let value = this.colour_inputs[k].read(cx).value().trim().to_string();
                                if !value.is_empty() && crate::theme::hex(&value).is_none() {
                                    this.status = "Use a colour such as #1E1B2E, or leave it empty.".into();
                                } else {
                                    let value = value.to_uppercase();
                                    match k {
                                        0 => this.settings.custom_background = value,
                                        1 => this.settings.custom_surface = value,
                                        _ => this.settings.custom_text = value,
                                    }
                                    this.save();
                                }
                                cx.notify();
                            })),
                    )
                    .when(set, |d| {
                        d.child(
                            Button::new(ElementId::Name(format!("colour-reset-{k}").into()))
                                .ghost()
                                .small()
                                .label("Auto")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    match k {
                                        0 => this.settings.custom_background.clear(),
                                        1 => this.settings.custom_surface.clear(),
                                        _ => this.settings.custom_text.clear(),
                                    }
                                    let input = this.colour_inputs[k].clone();
                                    input.update(cx, |f, cx| f.set_value("", window, cx));
                                    this.save();
                                    cx.notify();
                                })),
                        )
                    })
                    .into_any_element(),
            ));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::{TABS, tab_has, tab_shown};

    #[test]
    fn automix_is_found_by_every_word_for_it() {
        for typed in ["automix", "Mix", "dj", "crossfade", "transition", "auto", " mix "] {
            assert_eq!(TABS[tab_shown(0, typed)], "Sound", "{typed}");
        }
    }

    #[test]
    fn the_page_chosen_stays_while_it_has_what_is_typed() {
        assert_eq!(tab_shown(3, ""), 3);
        assert_eq!(tab_shown(0, "lyrics"), 0);
        assert_eq!(tab_shown(1, "lyrics"), 1);
        assert_eq!(TABS[tab_shown(0, "about")], "About");
        // Nothing found leaves the page as it is, and the list of pages empty.
        assert_eq!(tab_shown(2, "zzz"), 2);
        assert!((0..TABS.len()).all(|tab| !tab_has(tab, "zzz")));
    }
}
