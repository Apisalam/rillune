use super::*;

/// Riff's settings nav is a fixed column of categories. These are the ones
/// Rillune can actually fill, in the order they appear.
/// One line under each tab's name: what lives there.
const TAB_NOTES: [&str; 6] = [
    "Skin, colour and the bars",
    "Layout, motion and the sidebar",
    "Output, sound, sleep and lyrics",
    "Services, sign-ins and tools",
    "Every key the player answers",
    "Version, licence and tools",
];
const TABS: [&str; 6] = [
    "Appearance",
    "Interface",
    "Playback",
    "Connections",
    "Keyboard",
    "About",
];
// The stacked nav row is measured against the number of categories, so the list
// and the measurement may never drift apart.
const _: () = assert!(TABS.len() == crate::theme::SETTINGS_TABS);
const NAV_GLYPHS: [&str; 6] = [
    "palette",
    "layout",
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
                    .w(px(crate::theme::SETTINGS_WIDTH))
                    .max_w(relative(crate::theme::SETTINGS_WIDTH_VIEWPORT))
                    .h(px(crate::theme::SETTINGS_HEIGHT))
                    .max_h(relative(crate::theme::SETTINGS_HEIGHT_VIEWPORT))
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
                        .child(
                            div()
                                .size(px(34.))
                                .rounded(px(10.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(self.accent())
                                .child(icon("settings").size(px(18.)).text_color(self.on_accent())),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(desktop::fs(17.)).font_weight(FontWeight::BOLD).child("Settings"))
                                .child(
                                    div()
                                        .text_size(desktop::fs(11.5))
                                        .text_color(self.muted())
                                        .child("Make Rillune yours"),
                                ),
                        ),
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
        let filter = self.settings_filter.read(cx).value().to_lowercase();
        let shown = TABS
            .into_iter()
            .enumerate()
            .filter(|(_, label)| filter.is_empty() || label.to_lowercase().contains(&filter))
            .collect::<Vec<_>>();
        let tab = shown
            .iter()
            .find(|(_, label)| TABS[self.settings_tab] == *label)
            .map_or(0, |(index, _)| *index);
        for (index, label) in shown {
            let selected = index == tab;
            let note = TAB_NOTES[index];
            nav = nav.child(
                div()
                    .id(("settings-tab", index))
                    .h(px(if stacked { crate::theme::SETTINGS_NAV_ITEM } else { 54. }))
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
                    .child(
                        div()
                            .size(px(30.))
                            .flex_none()
                            .rounded(px(9.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |b| b.bg(self.accent()))
                            .child(icon(NAV_GLYPHS[index]).size(px(crate::theme::SETTINGS_NAV_ICON)).text_color(
                                if selected { self.on_accent() } else { self.muted() },
                            )),
                    )
                    // Riff hides the words in the stacked row and leaves a label
                    // only on the chosen pill: `.settings-nav-btn span { display:
                    // none }` and `.active span { display: inline }`.
                    .when(stacked && selected, |line| line.child(label.to_owned()))
                    .when(!stacked, |line| {
                        line.child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(label.to_owned()))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(desktop::fs(11.5))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(if selected { self.on_accent_container().opacity(0.75) } else { self.muted().opacity(0.8) })
                                        .child(note),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_tab = index;
                        cx.notify();
                    })),
            );
        }
        if !stacked {
            nav = nav.child(div().flex_1()).child(
                div()
                    .px(px(10.))
                    .text_size(desktop::fs(11.))
                    .text_color(self.muted().opacity(0.7))
                    .child(format!("Rillune {} · by apisalam", env!("CARGO_PKG_VERSION"))),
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
        let tab = self.settings_tab.min(TABS.len() - 1);
        // Each tab opens with its own name and what it holds.
        let pane = pane.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pb(px(4.))
                .child(div().text_size(desktop::fs(26.)).font_weight(FontWeight::BOLD).child(TABS[tab]))
                .child(div().text_size(desktop::fs(13.5)).text_color(self.muted()).child(TAB_NOTES[tab])),
        );
        let body = match self.settings_tab {
            0 => self.appearance(pane, cx),
            1 => self.interface(pane, cx),
            2 => self.playback(pane, cx),
            3 => self.connections(pane, cx),
            4 => self.keyboard(pane, cx),
            _ => self.about(pane, cx),
        };
        // Switching tabs lifts the new page into place, like any other page.
        if self.motion() {
            self.enter(&format!("settings-tab-{tab}"), body, 10.).into_any_element()
        } else {
            body.into_any_element()
        }
    }
    /// `.settings-section` is a 12 pixel column under a 13.6 pixel label in
    /// `on-surface-variant` at 70%.
    fn section(&self, pane: Stateful<Div>, title: &str, rows: Vec<AnyElement>) -> Stateful<Div> {
        pane.child(
            div()
                .flex()
                .flex_col()
                .gap(px(crate::theme::SETTINGS_SECTION_GAP))
                .child(
                    div()
                        .pt(px(6.))
                        .text_size(desktop::fs(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(self.accent())
                        .child(title.to_uppercase()),
                )
                .children(rows),
        )
    }
    /// `.setting-item` is a `surface-container` card at a 16 pixel corner — 48
    /// pixels tall padded `10px 16px` on one line, taller with `14px 18px` once
    /// it carries a hint. Label and control share a row 14 pixels apart; the
    /// hint is `12 × 1.1875` in `outline` at 78%.
    fn item(&self, label: &str, hint: Option<String>, control: AnyElement) -> AnyElement {
        let tall = hint.is_some();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::theme::SETTING_ITEM_GAP))
            .rounded(px(self.radius(crate::theme::SETTING_ITEM_RADIUS)))
            .bg(self.panel())
            .border_1()
            .border_color(self.hairline().opacity(0.35))
            .hover(|item| item.bg(self.raised()).border_color(self.hairline().opacity(0.7)))
            .when(!tall, |item| {
                item.min_h(px(crate::theme::SETTING_ITEM_MIN))
                    .py(px(crate::theme::SETTING_ITEM_PADDING_Y))
                    .px(px(crate::theme::SETTING_ITEM_PADDING_X))
            })
            .when(tall, |item| {
                item.py(px(crate::theme::SETTING_ITEM_TALL_PADDING_Y))
                    .px(px(crate::theme::SETTING_ITEM_TALL_PADDING_X))
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(14.))
                    .child(
                        // A short row has a fixed height, so a label that decided to
                        // wrap would have its second line cut off. It gets one line and
                        // an ellipsis instead.
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(desktop::fs(crate::theme::SETTING_LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label.to_owned()),
                    )
                    .child(control),
            )
            .when_some(hint, |item, hint| {
                item.child(
                    div()
                        .min_w_0()
                        .text_size(desktop::fs(crate::theme::SETTING_HINT))
                        .line_height(desktop::fs(crate::theme::SETTING_HINT * 1.35))
                        .text_color(self.outline().opacity(crate::theme::SETTING_HINT_ALPHA))
                        .child(hint),
                )
            })
            .into_any_element()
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
                // The classic skin is its own lightweight window: save, start it
                // and step aside. It plays on from here.
                if crate::theme::skin(value) == crate::theme::Skin::Amp {
                    let playing = self.state.playing;
                    self.handing_over = Some(playing);
                    self.state = self.engine.flush();
                    Arc::make_mut(&mut self.state.queue).resume_playing = playing;
                    self.save();
                    let _ = self.engine.send(Command::Stop);
                    if crate::hand_over(true).is_ok() {
                        // Saved above; the classic window takes it from here.
                        std::process::exit(0);
                    }
                    self.handing_over = None;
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
            "tidalquality" => {
                self.settings.tidal_quality = value.into();
                crate::source::tidal::set_quality(value);
                self.save();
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
            "normalize" => {
                self.settings.normalize = on;
                self.apply_audio(cx);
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
                    self.searcher.cancel();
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
        let accent_name = crate::theme::accent_name(&self.settings.accent)
            .unwrap_or("Custom")
            .to_owned();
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
                self.item(
                    "Theme",
                    Some(
                        "Three designs, each with its own layout: Rillune, a compact classic \
                         player with an LCD and a playlist editor, and a dense catalogue of columns."
                            .into(),
                    ),
                    self.segmented(
                        "theme",
                        &[
                            ("Rillune", "Rillune"),
                            ("Classic", "Amp"),
                            ("Columns", "Columns"),
                        ],
                        crate::theme::look(&self.settings.theme).name,
                        cx,
                    ),
                ),
                self.item("Accent", Some(accent_name), swatches.into_any_element()),
                self.item(
                    "Custom accent",
                    Some("Any hex colour, and the whole palette is rebuilt around it.".into()),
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
        // The classic and column skins wear their own fixed colours, so the controls
        // that build a palette would change nothing there; they are not shown.
        if crate::theme::skin(&self.settings.theme) != crate::theme::Skin::Rillune {
            colour_rows.truncate(1);
            colour_rows.push(self.item(
                "Colours",
                Some(
                    "This skin keeps its own colours. Accent, palette, intensity and brightness shape the Rillune skin."
                        .into(),
                ),
                div().into_any_element(),
            ));
        }
        let rillune = crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Rillune;
        if rillune {
            colour_rows.insert(
                1,
                self.item(
                    "Mode",
                    Some("Dark, light, or whatever the desktop is using.".into()),
                    self.segmented(
                        "colormode",
                        &[("Dark", "Dark"), ("Light", "Light"), ("System", "System")],
                        match self.settings.color_mode.as_str() {
                            "Light" | "System" => self.settings.color_mode.as_str(),
                            _ => "Dark",
                        },
                        cx,
                    ),
                ),
            );
            // Six rows to a group: the generated-palette knobs move to their own.
            let palette_rows = colour_rows.split_off(4);
            let pane = self.section(pane, "Colour", colour_rows);
            let pane = self.section(pane, "Palette", palette_rows);
            let pane = self.section(pane, "Themes", vec![self.theme_gallery(cx), self.saved_theme_row(cx)]);
            let pane = self.section(pane, "Your own colours", self.custom_colour_rows(cx));
            let pane = self.section(
                pane,
                "Shape",
                vec![
                    self.item(
                        "Corners",
                        Some("How round cards, covers and buttons are.".into()),
                        self.segmented(
                            "corners",
                            &[("Sharp", "Sharp"), ("Soft", "Soft"), ("Round", "Round")],
                            match self.settings.corner_style.as_str() {
                                "Sharp" | "Round" => self.settings.corner_style.as_str(),
                                _ => "Soft",
                            },
                            cx,
                        ),
                    ),
                    self.item(
                        "Density",
                        Some("How much room each song in a list gets.".into()),
                        self.segmented(
                            "density",
                            &[("Compact", "Compact"), ("Comfortable", "Comfortable"), ("Spacious", "Spacious")],
                            match self.settings.density.as_str() {
                                "Compact" | "Spacious" => self.settings.density.as_str(),
                                _ => "Comfortable",
                            },
                            cx,
                        ),
                    ),
                ],
            );
            return self.visual_sections(pane, cx);
        }
        let pane = self.section(pane, "Colour", colour_rows);
        self.visual_sections(pane, cx)
    }
    /// Type size, the cover's colour, where the sidebar sits and the play bar's size.
    fn layout_sections(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.section(
            pane,
            "Type and layout",
            vec![
                self.item(
                    "Text size",
                    Some("Every label, list and heading, from small to larger.".into()),
                    self.segmented(
                        "fontsize",
                        &[
                            ("Small", "Small"),
                            ("Default", "Default"),
                            ("Large", "Large"),
                            ("Larger", "Larger"),
                        ],
                        &self.desktop.font_size,
                        cx,
                    ),
                ),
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
        let pane = self.section(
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
        );
        self.section(pane, "Home shelves", self.shelf_rows(cx))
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
            "The sound you can see",
            vec![
                self.item(
                    "Visualizer",
                    Some(
                        "Bars stand apart, the way Riff starts. Wave runs them together into one shape."
                            .into(),
                    ),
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
                    "Playbar visualizer opacity",
                    Some(self.percent(self.settings.panel_viz_opacity)),
                    self.range(
                        &self.viz_opacity_slider,
                        ["Barely", "Default", "Strong"],
                        cx,
                    ),
                ),
                self.item(
                    "Playbar visualizer sensitivity",
                    Some(self.percent(self.settings.panel_viz_sens)),
                    self.range(&self.viz_sens_slider, ["Calm", "Default", "Jumpy"], cx),
                ),
                self.item(
                    "Playbar visualizer smoothness",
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
            "Layout",
            vec![self.item(
                "Window",
                Some("Studio keeps the now playing panel open beside the library.".into()),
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
                Some("Riff clamps this column between 260 and 720 pixels and never lets the rest of the page keep less than 300.".into()),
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
                    Some("Your Library as a list with filters, search and sort. Off, it is a narrow rail of covers; the library mark switches it too.".into()),
                    self.toggle("sidebar", self.settings.sidebar_expanded, cx),
                ),
],
        );
        self.section(
            pane,
            "System",
            vec![self.item(
                "Minimize to tray on close",
                Some(self.tray_hint()),
                self.toggle("tray", self.settings.keep_in_tray, cx),
            )],
        )
    }
    fn playback(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        // The card used to carry every output as a chip of its own, which on a machine with
        // four sound cards is four rows of noise in the middle of the page. The box says
        // where sound is going and how many outputs there are; the list appears when it is
        // pressed and goes away the same way, or with Escape.
        let chosen = if self.settings.device.is_empty() {
            "System default".to_string()
        } else {
            self.settings.device.clone()
        };
        let total = self.devices.len() + 1;
        let mut control = div().w_full().flex().flex_col().gap(px(6.)).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .h(px(44.))
                .rounded(px(crate::theme::RADIUS_MEDIUM))
                .bg(self.raised())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(desktop::fs(crate::theme::TRACK_TITLE))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(self.foreground())
                                .child(chosen),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(desktop::fs(crate::theme::META))
                                .text_color(self.muted())
                                .child(format!(
                                    "{} output{} — press {} to change it",
                                    total,
                                    if total == 1 { "" } else { "s" },
                                    if self.devices_open {
                                        "one below"
                                    } else {
                                        "All outputs"
                                    },
                                )),
                        ),
                )
                .child(
                    Button::new("toggle-devices")
                        .ghost()
                        .small()
                        .label(if self.devices_open {
                            "Fewer outputs"
                        } else {
                            "All outputs"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.devices_open = !this.devices_open;
                            cx.notify();
                        })),
                ),
        );
        if self.devices_open {
            let mut list = div().w_full().flex().flex_col().gap(px(2.));
            list = list.child(
                Button::new("default-device")
                    .ghost()
                    .small()
                    .label("System default")
                    .selected(self.settings.device.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.device.clear();
                        this.apply_audio(cx);
                    })),
            );
            for (index, name) in self.devices.iter().enumerate() {
                let name = name.clone();
                list = list.child(
                    Button::new(("device", index))
                        .ghost()
                        .small()
                        .label(name.clone())
                        .selected(self.settings.device == name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.device = name.clone();
                            this.devices_open = false;
                            this.apply_audio(cx);
                        })),
                );
            }
            list = list.child(
                Button::new("refresh-devices")
                    .ghost()
                    .small()
                    .label("Refresh devices")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.devices = crate::audio::devices();
                        cx.notify();
                    })),
            );
            control = control.child(list);
        }
        let pane = self.section(
            pane,
            "Output",
            vec![
                self.item(
                    "Output device",
                    Some(if self.state.device.is_empty() {
                        "Where the sound comes out.".into()
                    } else {
                        format!("Where the sound comes out. Now: {}.", self.state.device)
                    }),
                    control.into_any_element(),
                ),
                self.item(
                    "Exclusive mode",
                    Some(if cfg!(windows) {
                        "Bit-perfect: Rillune holds the device alone, at each song's own sample rate, with nothing mixed in. Other apps are silent on it meanwhile.".into()
                    } else {
                        "Windows only. On Linux, choose an ALSA hw: device instead.".into()
                    }),
                    self.toggle("exclusive", self.settings.exclusive, cx),
                ),
            ],
        );
        let pane = self.section(
            pane,
            "Playback",
            vec![
                self.pair(
                    self.item(
                        "Offline mode",
                        Some("Nothing is fetched.".into()),
                        self.toggle("offline", self.settings.offline, cx),
                    ),
                    self.item(
                        "Keep playing",
                        Some("Carries on past the queue.".into()),
                        self.toggle("autoplay", self.settings.autoplay, cx),
                    ),
                ),
                self.item(
                    "Normalize volume",
                    Some("Quiet and loud songs play at an even level, within 9 dB.".into()),
                    self.toggle("normalize", self.settings.normalize, cx),
                ),
                self.item(
                    "Recommendations",
                    Some("How far it reaches: Familiar stays close, Discovery looks wider.".into()),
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
        let pane = self.section(
            pane,
            "Sleep timer",
            vec![
                self.item(
                    "Stop playing after",
                    Some(format!(
                        "{}. The sound fades over the last ten seconds, then pauses.",
                        self.sleep_label()
                    )),
                    self.segmented(
                        "sleep",
                        &[
                            ("Off", "off"),
                            ("15", "15"),
                            ("30", "30"),
                            ("45", "45"),
                            ("60", "60"),
                            ("End of track", "end"),
                        ],
                        &self.sleep_choice(),
                        cx,
                    ),
                ),
                self.item(
                    "A little longer",
                    Some("Five more minutes, or a five minute timer when none is set.".into()),
                    Button::new("sleep-plus")
                        .ghost()
                        .small()
                        .label("+5 minutes")
                        .on_click(cx.listener(|this, _, _, cx| this.set_sleep("plus", cx)))
                        .into_any_element(),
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
                    Some(
                        "Auto asks LRCLIB, the service the song plays from, NetEase, Kugou and Musixmatch in turn, and stops at the first with timed lines."
                            .into(),
                    ),
                    self.segmented("lyricssource", &crate::lyrics::SOURCES, source, cx),
                ),
                self.item(
                    "Translate automatically",
                    Some(
                        "Every song's lyrics are translated as they arrive. The Translate button in the lyrics panel does one song."
                            .into(),
                    ),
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

    /// Spotify in Services: the listener's own client ID and a sign-in, or, signed
    /// in, their library and a sign-out. Songs play from TIDAL or YouTube Music.
    fn spotify_item(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::source::spotify;
        match spotify::account() {
            Some(account) => self.item(
                "Spotify",
                Some(format!(
                    "Signed in{}. Your liked songs, playlists and followed artists, and Spotify search; each song plays from {}.",
                    if account.name.is_empty() { String::new() } else { format!(" as {}", account.name) },
                    if crate::source::tidal::signed_in() { "TIDAL when it has it, otherwise YouTube Music" } else { "YouTube Music" },
                )),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new("spotify-library")
                            .ghost()
                            .small()
                            .label("Open library")
                            .on_click(cx.listener(|this, _, _, cx| this.open_remote("spotify-library".into(), cx))),
                    )
                    .child(
                        Button::new("spotify-sign-out")
                            .ghost()
                            .small()
                            .label("Sign out")
                            .on_click(cx.listener(|this, _, _, cx| {
                                match spotify::sign_out() {
                                    Ok(()) => this.status = "Signed out of Spotify.".into(),
                                    Err(e) => this.status = e.to_string(),
                                }
                                if this.source == spotify::SOURCE {
                                    this.source = crate::provider::MUSIC.into();
                                    this.settings.music_source = this.source.clone();
                                    this.save();
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            ),
            None => self.item(
                "Spotify",
                Some(format!(
                    "Your library and search from Spotify. Create an app at developer.spotify.com, add {} as its redirect URI and enter its client ID here; Rillune ships none. Spotify's own audio is never played: songs play from TIDAL or YouTube Music.",
                    spotify::REDIRECT
                )),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(220.)).child(Input::new(&self.spotify_input)))
                    .child(
                        Button::new("spotify-sign-in")
                            .ghost()
                            .small()
                            .label(if self.spotify_busy { "Waiting for the browser" } else { "Sign in" })
                            .disabled(self.spotify_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let id = this.spotify_input.read(cx).value().trim().to_string();
                                this.settings.spotify_client = id.clone();
                                this.save();
                                match spotify::begin(&id) {
                                    Ok(login) => {
                                        cx.open_url(&login.url);
                                        this.spotify_busy = true;
                                        this.spotify_version = this.spotify_worker.submit(login);
                                        this.status = "Finish signing in to Spotify in your browser.".into();
                                        this.wake(cx);
                                    }
                                    Err(e) => this.say(e.to_string(), ToastKind::Error, cx),
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            ),
        }
    }
    fn connections(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let tools = self.tool_status_text();
        let folder = self.download_folder().display().to_string();
        let signed_in = if self.settings.cookies.is_empty() {
            "None".to_string()
        } else {
            self.settings.cookies.clone()
        };
        let tidal = crate::source::tidal::account();
        let tidal_hint = match &tidal {
            Some(a) => format!(
                "Signed in{}{}. Search, your favourites and lossless streams come from your account.",
                if a.name.is_empty() { String::new() } else { format!(" as {}", a.name) },
                if a.country.is_empty() { String::new() } else { format!(" ({})", a.country) },
            ),
            None => "Not signed in. Lossless and Hi-Res streams with your own subscription.".into(),
        };
        let pane = self.section(
            pane,
            "Services",
            vec![
                self.item(
                    "TIDAL",
                    Some(tidal_hint),
                    if tidal.is_some() {
                        Button::new("tidal-sign-out")
                            .ghost()
                            .small()
                            .label("Sign out")
                            .on_click(cx.listener(|this, _, _, cx| {
                                match crate::source::tidal::sign_out() {
                                    Ok(()) => this.status = "Signed out of TIDAL.".into(),
                                    Err(e) => this.status = e.to_string(),
                                }
                                if this.source == crate::source::tidal::SOURCE {
                                    this.source = crate::provider::MUSIC.into();
                                    this.settings.music_source = this.source.clone();
                                    this.save();
                                }
                                cx.notify();
                            }))
                            .into_any_element()
                    } else {
                        Button::new("tidal-sign-in-settings")
                            .ghost()
                            .small()
                            .label("Sign in")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.modal = Modal::Tidal;
                                cx.notify();
                            }))
                            .into_any_element()
                    },
                ),
                self.spotify_item(cx),
                self.item(
                    "TIDAL quality",
                    Some("Max streams up to 24-bit FLAC where TIDAL has it, and uses the most data.".into()),
                    self.segmented(
                        "tidalquality",
                        &[
                            ("High", "HIGH"),
                            ("Lossless", "LOSSLESS"),
                            ("Max", "HI_RES_LOSSLESS"),
                        ],
                        &crate::source::tidal::quality(),
                        cx,
                    ),
                ),
                self.item(
                    "Streaming quality",
                    Some("YouTube Music. Medium is AAC, the lightest to play; High and Max are Opus and need FFmpeg.".into()),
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
            ],
        );
        const PLAIN: [(&str, &str); 2] = [
            (crate::provider::MUSIC, crate::provider::MUSIC),
            ("SoundCloud", "SoundCloud"),
        ];
        const WITH_TIDAL: [(&str, &str); 3] = [
            (crate::provider::MUSIC, crate::provider::MUSIC),
            ("SoundCloud", "SoundCloud"),
            (crate::source::tidal::SOURCE, crate::source::tidal::SOURCE),
        ];
        let sources: &'static [(&'static str, &'static str)] =
            if tidal.is_some() { &WITH_TIDAL } else { &PLAIN };
        let pane = self.section(
            pane,
            "Connections",
            vec![
                self.item(
                    "Music source",
                    Some("Where a search looks first. Plain YouTube waits behind it.".into()),
                    self.segmented("source", sources, &self.settings.music_source, cx),
                ),
                self.item(
                    "Browser sign-in",
                    Some(
                        "Some services refuse a listener they cannot see signed in. Rillune can borrow the sign-in a browser already has."
                            .into(),
                    ),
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
                                            this.download_folder().display()
                                        );
                                    });
                                })),
                        )
                        .into_any_element(),
                ),
                self.item(
                    "Offline cache",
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
        let field = |input: &Entity<InputState>| {
            div()
                .w(px(240.))
                .child(Input::new(input))
                .into_any_element()
        };
        let pane = self.section(
            pane,
            "Discord",
            vec![
                self.item(
                    "Rich Presence",
                    Some("Shows what is playing on your Discord profile, with a Listen button.".into()),
                    self.toggle("discord", self.settings.discord_presence, cx),
                ),
                self.item(
                    "Application ID",
                    Some(self.discord_hint()),
                    field(&self.system.discord_id),
                ),
                self.item(
                    "Show artist in status",
                    Some("Listening to the artist, rather than Listening to Rillune.".into()),
                    self.toggle("discordartist", self.settings.discord_show_artist, cx),
                ),
            ],
        );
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
        self.section(
            pane,
            "Last.fm",
            vec![
                self.item(
                    "API key",
                    Some("From last.fm/api/account/create. Rillune ships no key of its own.".into()),
                    field(&self.system.lastfm_key),
                ),
                self.item("Shared secret", None, field(&self.system.lastfm_secret)),
                self.item("Account", Some(self.lastfm_hint()), account.into_any_element()),
                self.item(
                    "Scrobble",
                    Some("Half the song or four minutes, whichever is sooner. Songs under 25 seconds are left out.".into()),
                    self.toggle("scrobble", self.settings.lastfm_scrobble, cx),
                ),
            ],
        )
    }
    fn keyboard(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = self.section(
            pane,
            "Shortcuts",
            vec![
                self.item(
                    "Keys",
                    Some("Riff's own map, so the player answers without the mouse.".into()),
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .children(keys::SHORTCUTS.into_iter().map(|(key, what)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.))
                                .child(
                                    div()
                                        .w(px(120.))
                                        .flex_none()
                                        .text_size(desktop::fs(crate::theme::SETTING_LABEL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(key.to_owned()),
                                )
                                .child(
                                    div()
                                        .text_size(desktop::fs(crate::theme::SETTING_HINT))
                                        .text_color(self.muted())
                                        .child(what.to_owned()),
                                )
                        }))
                        .into_any_element(),
                ),
                self.item(
                    "Keyboard shortcuts",
                    Some("The same map, drawn on keycaps.".into()),
                    Button::new("open-shortcuts")
                        .ghost()
                        .small()
                        .label("Keyboard shortcuts")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.modal = Modal::Keys;
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
            ],
        );
        // Wayland has no global hotkeys, so the switch is shown off and cannot be moved.
        let switch = if crate::integrations::hotkeys::wayland() {
            Switch::new("hotkeys-wayland")
                .checked(false)
                .disabled(true)
                .into_any_element()
        } else {
            self.toggle("hotkeys", self.settings.global_shortcuts, cx)
        };
        self.section(
            pane,
            "Global shortcuts",
            vec![self.item("Media keys everywhere", Some(self.hotkey_hint()), switch)],
        )
    }
    fn about(&self, pane: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        self.section(
            pane,
            "About",
            vec![
                self.item(
                    &format!("Rillune {}", env!("CARGO_PKG_VERSION")),
                    Some("By apisalam. Built on Riff by rootscripts.".into()),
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
                    "Look for updates automatically",
                    Some("Asks GitHub for the latest release, and nothing else.".into()),
                    self.toggle("autoupdate", self.settings.auto_update, cx),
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
        self.item(
            "Gallery",
            Some("Ready-made looks, dark and light. Press one to wear it.".into()),
            row.into_any_element(),
        )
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
