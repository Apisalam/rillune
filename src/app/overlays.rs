use super::*;
use crate::download;

impl PlayerApp {
    pub(super) fn search_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut popup = div()
            .absolute()
            // Nothing behind the list hears the mouse while it is over it.
            .occlude()
            .top(px(46.))
            .left_0()
            .w_full()
            .max_h(px(510.))
            .p_3()
            .bg(self.highest())
            .rounded_xl()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(desktop::fs(14.))
                            .text_color(self.muted())
                            .child(if self.searching {
                                "Searching…"
                            } else {
                                "Songs"
                            }),
                    ),
            );
        for (i, track) in self.results.iter().take(6).enumerate() {
            popup = popup.child(
                div()
                    .id(("suggestion", i))
                    .p_2()
                    .rounded_lg()
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(self.accent().opacity(0.10)))
                    // On the press, anywhere on the row: the press also takes the caret
                    // out of the field, which closes the list before a click is done.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.play_search(i, cx);
                            this.suggestions = false;
                            this.suggestions_until = None;
                            cx.notify();
                        }),
                    )
                    .child(self.cover(track, 42.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(desktop::fs(14.)).truncate().child(track.title.clone()))
                            .child(
                                div()
                                    .text_size(desktop::fs(12.))
                                    .text_color(self.muted())
                                    .truncate()
                                    .child(track.artist.clone()),
                            ),
                    )
                    .child(icon("play").size(px(16.))),
            );
        }
        let popup = popup.child(
            div()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.navigate(Page::Search, cx);
                        this.suggestions = false;
                        this.suggestions_until = None;
                        cx.notify();
                    }),
                )
                .child(Button::new("all-search").ghost().label("View all results").w_full()),
        );
        // The list drops into place under the field rather than appearing at once.
        if self.motion() {
            popup
                .with_animation(
                    "search-popup-in",
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |p, t| p.opacity(t).top(px(38. + 8. * t)),
                )
                .into_any_element()
        } else {
            popup.into_any_element()
        }
    }
    /// Riff's keycap: a tile 40 high and at least 40 wide, 72 wide for Space,
    /// Ctrl, Shift and Escape, with a face inset 2 on the sides and top and 6 at
    /// the bottom, a hairline along the top of that face, and the label at a flat
    /// 13px in weight 600. Riff builds the key out of two stacked colours; this
    /// is the same two layers, without the gradient it puts on the face.
    fn keycap(&self, label: &str, wide: bool) -> AnyElement {
        div()
            .relative()
            .flex_none()
            .min_w(px(if wide {
                crate::theme::KEYCAP_WIDE_MIN
            } else {
                crate::theme::KEYCAP_MIN
            }))
            .h(px(crate::theme::KEYCAP_HEIGHT))
            .rounded(px(crate::theme::KEYCAP_RADIUS))
            .bg(self.lowest())
            .child(
                // Riff washes the tile itself with on-surface at 6%.
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(crate::theme::KEYCAP_RADIUS))
                    .bg(self.foreground().opacity(crate::theme::KEYCAP_BASE_ALPHA)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(crate::theme::KEYCAP_INSET_TOP))
                    .bottom(px(crate::theme::KEYCAP_INSET_BOTTOM))
                    .left(px(crate::theme::KEYCAP_INSET_X))
                    .right(px(crate::theme::KEYCAP_INSET_X))
                    .rounded(px(crate::theme::KEYCAP_FACE_RADIUS))
                    .bg(self.raised())
                    .border_t_1()
                    .border_color(self.foreground().opacity(crate::theme::KEYCAP_TOP_LINE))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(crate::theme::KEYCAP_FACE_RADIUS))
                            .bg(self.foreground().opacity(crate::theme::KEYCAP_FACE_ALPHA)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(desktop::fs(crate::theme::KEYCAP_TYPE))
                    .font_weight(FontWeight(crate::theme::KEYCAP_TYPE_WEIGHT))
                    .text_color(self.foreground())
                    .child(label.to_owned()),
            )
            .into_any_element()
    }

    /// `.playlist-pick-list`: every playlist with how many songs it holds, and a
    /// mark on the ones that already carry this song. Riff leaves that mark wired to
    /// `false`; Rillune fills it in, because offering the same song twice is a
    /// mistake waiting to happen.
    fn picker(&self, song: &Track, cx: &mut Context<Self>) -> AnyElement {
        let picks = self.store.playlist_picks().unwrap_or_default();
        let mut list = div()
            .id("pick-scroll")
            .flex()
            .flex_col()
            .gap(px(crate::theme::PICK_LIST_GAP))
            .max_h(px(crate::theme::PICK_LIST_MAX_HEIGHT))
            .overflow_y_scroll();
        if picks.is_empty() {
            return list
                .child(
                    div()
                        .py_6()
                        .w_full()
                        .flex()
                        .justify_center()
                        .text_size(desktop::fs(crate::theme::ROW_ARTIST))
                        .text_color(self.outline())
                        .child("No playlists yet. Create one first."),
                )
                .into_any_element();
        }
        for (id, name, count) in picks {
            let inside = self.store.playlist_holds(id, &song.id).unwrap_or(false);
            let chosen = id;
            let label = name.clone();
            let track = song.clone();
            list = list.child(
                div()
                    .id(("pick-playlist", id as usize))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(crate::theme::PICK_ITEM_GAP))
                    .h(px(crate::theme::PICK_ITEM_HEIGHT))
                    .py(px(crate::theme::PICK_ITEM_PADDING_Y))
                    .px(px(crate::theme::PICK_ITEM_PADDING_X))
                    .rounded(px(crate::theme::PICK_ITEM_RADIUS))
                    .cursor_pointer()
                    .when(inside, |row| row.opacity(crate::theme::PICK_ADDED_ALPHA))
                    .when(!inside && self.motion(), |row| {
                        row.hover(|state| state.bg(self.raised()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let report = match this.store.add_to_playlist(chosen, &track) {
                            Ok(true) => format!("Added to {label}"),
                            Ok(false) => format!("{label} already has it"),
                            Err(error) => error.to_string(),
                        };
                        this.status = report;
                        this.close_modal(cx);
                    }))
                    .child(
                        div()
                            .size(px(crate::theme::PICK_ITEM_THUMB))
                            .flex_shrink_0()
                            .rounded(px(crate::theme::PICK_ITEM_THUMB_RADIUS))
                            .bg(self.raised())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("playlists").size(px(20.)).text_color(self.muted())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(desktop::fs(crate::theme::TRACK_TITLE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(desktop::fs(crate::theme::ROW_ARTIST))
                                    .text_color(self.muted())
                                    .child(format!(
                                        "{count} track{}",
                                        if count == 1 { "" } else { "s" }
                                    )),
                            ),
                    )
                    .child(if inside {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(desktop::fs(crate::theme::ROW_ARTIST))
                            .text_color(self.muted())
                            .child(icon("check").size(px(12.)))
                            .child("Already added")
                            .into_any_element()
                    } else {
                        icon("add")
                            .size(px(16.))
                            .text_color(self.muted())
                            .into_any_element()
                    }),
            );
        }
        list.into_any_element()
    }

    pub(super) fn overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        if matches!(self.modal, Modal::None) {
            return div().into_any_element();
        }
        let sound = matches!(self.modal, Modal::Sound);
        let tools = matches!(self.modal, Modal::Tools);
        let keys = matches!(self.modal, Modal::Keys);
        let picking = matches!(self.modal, Modal::AddToPlaylist(_));
        let importing = matches!(self.modal, Modal::Import);
        let blocked = tools && !self.tools_ready;
        let mut content = div()
            .w(px(if keys {
                crate::theme::DIALOG_KEYS_WIDTH
            } else if sound {
                420.
            } else if importing {
                1040f32.min(self.viewport_width - 48.)
            } else if tools {
                420.
            } else if picking {
                // `.dialog-card`: `min(440px, calc(100vw - 32px))`.
                crate::theme::PICK_WIDTH
                    .min(self.viewport_width - crate::theme::PICK_VIEWPORT_INSET)
            } else {
                480.
            }))
            .when(picking, |card| card.gap(px(crate::theme::PICK_GAP)))
            .max_h(relative(0.75))
            .id("dialog-scroll")
            .on_click(|_, _, cx| cx.stop_propagation())
            .overflow_y_scroll()
            .rounded_2xl()
            .shadow_lg()
            .bg(self.panel())
            .p_6()
            .relative()
            .flex()
            .flex_col()
            .gap_4()
            // The close button sits in the corner, over the card, so the title starts
            // at the top rather than under a row that holds only a cross.
            .when(!blocked, |card| {
                card.child(
                    div().absolute().top(px(14.)).right(px(14.)).child(
                        button("close-dialog", "Close", IconName::Close)
                            .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                    ),
                )
            });
        match self.modal.clone() {
            Modal::Keys => {
                content = content.child(section(
                    "Keyboard shortcuts",
                    "Riff's own map, so the player answers without the mouse.",
                ));
                for (keys, what) in keys::SHORTCUTS {
                    content = content.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .min_w_0()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(desktop::fs(crate::theme::KEYCAP_ROWS_TEXT))
                                    .child(what.to_owned()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(crate::theme::KEYCAP_GAP))
                                    .children(keys::chips(keys).into_iter().map(|chip| {
                                        match chip {
                                            keys::Chip::Mark(mark) => div()
                                                .text_size(desktop::fs(crate::theme::KEYCAP_TYPE))
                                                .text_color(self.muted())
                                                .child(mark.to_owned())
                                                .into_any_element(),
                                            keys::Chip::Key(label, wide) => {
                                                self.keycap(&label, wide)
                                            }
                                        }
                                    })),
                            ),
                    );
                }
            }
            Modal::Sound => {
                content = content.gap(px(14.)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .pr(px(28.))
                        .child(div().flex_1().text_size(desktop::fs(17.)).font_weight(FontWeight::BOLD).child("Sound"))
                        .child(Button::new("reset-fx").ghost().small().label("Reset").on_click(cx.listener(|this, _, w, cx| {
                            this.settings.speed = 1.;
                            this.settings.pitch = 0.;
                            this.settings.link_pitch = false;
                            this.settings.reverb = 0.;
                            this.settings.echo = 0.;
                            this.settings.distortion = 0.;
                            this.settings.crossfade = 0.;
                            this.settings.eq = [0.; 10];
                            for (i, slider) in this.effects.iter().enumerate() {
                                slider.update(cx, |s, cx| s.set_value(if i == 0 { 1. } else { 0. }, w, cx));
                            }
                            this.apply_audio(cx);
                        }))),
                );
                let mut presets = div().flex().flex_wrap().gap(px(6.));
                let builtin = crate::model::built_in_presets();
                let count = builtin.len();
                let now = &self.settings;
                for (i, preset) in builtin.into_iter().chain(now.presets.clone()).enumerate() {
                    let on = preset.speed == now.speed
                        && preset.reverb == now.reverb
                        && preset.echo == now.echo
                        && preset.distortion == now.distortion
                        && preset.eq == now.eq
                        && (preset.pitch == now.pitch || now.link_pitch);
                    let (chosen, name) = (preset.clone(), preset.name.clone());
                    presets = presets.child(
                        div()
                            .id(("preset", i))
                            .h(px(32.))
                            .px(px(14.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded_full()
                            .bg(if on { self.accent_container() } else { self.raised() })
                            .text_color(if on { self.on_accent_container() } else { self.foreground() })
                            .text_size(desktop::fs(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .when(!on, |p| p.hover(|p| p.bg(self.highest())))
                            .child(preset.name.clone())
                            .on_click(cx.listener(move |this, _, window, cx| this.apply_preset(chosen.clone(), window, cx)))
                            .when(i >= count, |p| {
                                p.child(
                                    div()
                                        .id(("preset-remove", i))
                                        .text_color(self.muted())
                                        .child("\u{00D7}")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.settings.presets.retain(|p| p.name != name);
                                            this.save();
                                            cx.notify();
                                        })),
                                )
                            }),
                    );
                }
                presets = presets.child(
                    div()
                        .id("save-preset")
                        .size(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(self.raised())
                        .cursor_pointer()
                        .hover(|p| p.bg(self.highest()))
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Save as a preset").build(window, cx))
                        .child(icon("add").size(px(16.)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let mut n = this.settings.presets.len() + 1;
                            while this.settings.presets.iter().any(|p| p.name == format!("My preset {n}")) {
                                n += 1;
                            }
                            let preset = crate::model::Preset {
                                name: format!("My preset {n}"),
                                speed: this.settings.speed,
                                pitch: this.settings.pitch,
                                reverb: this.settings.reverb,
                                echo: this.settings.echo,
                                distortion: this.settings.distortion,
                                eq: this.settings.eq,
                            };
                            this.say(format!("Saved {}.", preset.name), ToastKind::Success, cx);
                            this.settings.presets.push(preset);
                            this.save();
                            cx.notify();
                        })),
                );
                content = content.child(presets);
                let mut eq = div().flex().min_w_0().gap(px(4.)).h(px(crate::theme::EQ_STAGE));
                for (i, label) in ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"].into_iter().enumerate() {
                    eq = eq.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(Slider::new(&self.effects[i + 6]).vertical().flex_1())
                            .child(div().text_size(desktop::fs(11.)).text_color(self.muted()).child(label)),
                    );
                }
                content = content.child(eq);
                let percent = |v: f32| if v < 0.005 { "Off".to_owned() } else { format!("{:.0}%", v * 100.) };
                let mut rows = div().flex().flex_col();
                for (i, label) in ["Speed", "Pitch", "Reverb", "Echo", "Distortion", "Crossfade"].into_iter().enumerate() {
                    let value = self.effects[i].read(cx).value().start();
                    let shown = match i {
                        0 => format!("{value:.2}\u{00D7}"),
                        1 => format!("{value:.1} st"),
                        5 => format!("{value:.0} s"),
                        _ => percent(value),
                    };
                    rows = rows.child(
                        div()
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .text_size(desktop::fs(14.))
                            .child(div().w(px(76.)).flex_none().child(label))
                            .child(div().flex_1().min_w_0().child(Slider::new(&self.effects[i]).w_full()))
                            .child(
                                div()
                                    .w(px(56.))
                                    .flex_none()
                                    .text_align(TextAlign::Right)
                                    .text_size(desktop::fs(13.))
                                    .text_color(self.muted())
                                    .child(shown),
                            ),
                    );
                    // Riff's own way: speed and pitch as one control, like a turntable's.
                    if i == 1 {
                        rows = rows.child(
                            div()
                                .h(px(38.))
                                .flex()
                                .items_center()
                                .text_size(desktop::fs(14.))
                                .text_color(self.muted())
                                .child(div().flex_1().child("Keep speed and pitch together"))
                                .child(gpui_component::switch::Switch::new("link-pitch").checked(self.settings.link_pitch).on_click(
                                    cx.listener(|this, on: &bool, window, cx| {
                                        this.settings.link_pitch = *on;
                                        this.settings.pitch = if *on { 12. * this.settings.speed.log2() } else { 0. };
                                        let pitch = this.settings.pitch;
                                        this.effects[1].update(cx, |s, cx| s.set_value(pitch, window, cx));
                                        this.apply_audio(cx);
                                    }),
                                )),
                        );
                    }
                }
                content = content.child(rows);
            }
            Modal::AddToPlaylist(song) => {
                let cover = self.cover_at(
                    &song,
                    crate::theme::PICK_PREVIEW_THUMB,
                    crate::theme::RADIUS_MEDIUM,
                    self.raised(),
                    crate::theme::ROW_THUMB_GLYPH,
                );
                content = content
                    .child(section(
                        "Add to playlist",
                        "Put this song in a playlist, or start a new one.",
                    ))
                    // `.add-playlist-track-preview`: the song that is being filed,
                    // so the dialog says what it is about.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(crate::theme::PICK_PREVIEW_GAP))
                            .py(px(crate::theme::PICK_PREVIEW_PADDING_Y))
                            .px(px(crate::theme::PICK_PREVIEW_PADDING_X))
                            .rounded(px(crate::theme::RADIUS_MEDIUM))
                            .border_1()
                            .border_color(self.outline().opacity(0.35))
                            .bg(self.raised())
                            .child(cover)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(desktop::fs(crate::theme::PICK_PREVIEW_TYPE))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(song.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(desktop::fs(crate::theme::PICK_PREVIEW_HINT))
                                            .text_color(self.outline())
                                            .truncate()
                                            .child(if song.artist.is_empty() {
                                                song.source.clone()
                                            } else {
                                                song.artist.clone()
                                            }),
                                    ),
                            ),
                    )
                    .child(self.picker(&song, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .mt(px(4.))
                            .child(
                                Button::new("pick-new-playlist")
                                    .ghost()
                                    .label("New playlist")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        // Riff closes the picker and opens the
                                        // create dialog with an empty name, losing
                                        // the song on the way. Rillune keeps it, so
                                        // "New playlist" ends with the song inside.
                                        this.pick_pending = Some(song.clone());
                                        this.open_playlist_modal(None, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("pick-cancel")
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                            ),
                    );
            }
            Modal::Playlist(id) => {
                content = content
                    .child(section(
                        if id.is_some() {
                            "Rename playlist"
                        } else {
                            "Save playlist"
                        },
                        if id.is_some() { "" } else { "The queue is saved under this name." },
                    ))
                    .child(Input::new(&self.name))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("save-playlist")
                                    .primary()
                                    .label("Save")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let tracks = if let Some(id) = id {
                                            this.store.playlist(id).unwrap_or_default()
                                        } else {
                                            this.state.queue.tracks.clone()
                                        };
                                        let name = this.name.read(cx).value().to_string();
                                        match this.store.save_playlist(id, &name, &tracks) {
                                            Ok(created) => {
                                                if let Some(filed) = this.pick_pending.take() {
                                                    match this
                                                        .store
                                                        .add_to_playlist(created, &filed)
                                                    {
                                                        Ok(true) => {
                                                            this.status =
                                                                format!("Added to {name}");
                                                        }
                                                        Ok(false) => {
                                                            this.status =
                                                                format!("{name} already has it");
                                                        }
                                                        Err(error) => {
                                                            this.status = error.to_string();
                                                        }
                                                    }
                                                }
                                                this.modal = Modal::None;
                                                this.refresh();
                                            }
                                            Err(e) => this.status = e.to_string(),
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("import-playlist-modal")
                                    .ghost()
                                    .label("Import playlist")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.modal = Modal::Import;
                                        cx.notify();
                                    })),
                            ),
                    );
            }
            Modal::Import => {
                content = content.p_0().gap_0().max_h(relative(0.95)).child(self.import_window(cx));
            }
            Modal::Mode(mode) => {
                content = content
                    .child(section(
                        "Restart to change interface",
                        &format!("Switch to {mode} after restarting Rillune?"),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("restart-mode")
                                    .primary()
                                    .label("Restart now")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.mode = mode.clone();
                                        this.save();
                                        match std::env::current_exe()
                                            .and_then(|exe| std::process::Command::new(exe).spawn())
                                        {
                                            Ok(_) => cx.quit(),
                                            Err(e) => {
                                                this.status = e.to_string();
                                                cx.notify();
                                            }
                                        }
                                    })),
                            )
                            .child(
                                Button::new("cancel-restart")
                                    .ghost()
                                    .label("Go back")
                                    .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                            ),
                    );
            }
            Modal::Welcome => {
                content=content.child(section("Welcome to Rillune","Your music, with room to breathe."))
                    .child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child("Choose your look in Settings, search YouTube Music right away, or add music from your PC."))
                    .child(Button::new("welcome-start").primary().label("Start listening").on_click(cx.listener(|this,_,_,cx|{
                        this.settings.first_run=false;this.save();this.modal=Modal::None;cx.notify();
                    })))
                    .child(Button::new("welcome-customize").ghost().label("Customize first").on_click(cx.listener(|this,_,_,cx|{
                        this.settings.first_run=false;this.save();this.modal=Modal::None;this.settings_open=true;cx.notify();
                    })));
            }
            Modal::Tidal => {
                let busy = self.tidal_busy;
                let code = self.tidal_code.clone();
                content = content
                    .child(section(
                        "Sign in to TIDAL",
                        "Your TIDAL library and lossless streams, with your own subscription.",
                    ))
                    .child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child(
                        "TIDAL's device sign-in needs a client ID, and some clients a secret too. Rillune does not ship one: paste the values of a client you are allowed to use.",
                    ))
                    .child(Input::new(&self.tidal_id))
                    .child(Input::new(&self.tidal_secret))
                    .when_some(code, |content, code| {
                        let link = code.link.clone();
                        content.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .p_4()
                                .rounded_lg()
                                .bg(self.panel())
                                .child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child("Your code"))
                                .child(
                                    div()
                                        .text_size(desktop::fs(30.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(self.accent())
                                        .child(code.user_code.clone()),
                                )
                                .child(
                                    Button::new("tidal-open-link")
                                        .ghost()
                                        .label("Open link.tidal.com again")
                                        .on_click(move |_, _, cx| cx.open_url(&link)),
                                ),
                        )
                    })
                    .when(!self.tidal_message.is_empty(), |content| {
                        content.child(
                            div()
                                .text_size(desktop::fs(14.))
                                .text_color(self.muted())
                                .child(self.tidal_message.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("tidal-start")
                                    .primary()
                                    .label(if busy { "Waiting for TIDAL…" } else { "Get a sign-in code" })
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let id = this.tidal_id.read(cx).value().trim().to_string();
                                        let secret = this.tidal_secret.read(cx).value().trim().to_string();
                                        this.settings.tidal_client = id.clone();
                                        this.settings.tidal_secret = secret;
                                        this.save();
                                        this.tidal_busy = true;
                                        this.tidal_code = None;
                                        this.tidal_message = "Asking TIDAL for a code…".into();
                                        this.tidal_version = this.tidal_worker.submit(TidalJob::Start(id));
                                        this.wake(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("tidal-cancel")
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                            ),
                    );
            }
            Modal::Track(track) => {
                let format = match (track.codec.as_str(), track.bit_depth, track.sample_rate) {
                    ("", ..) => "Known once it plays".to_owned(),
                    (codec, bits, rate) if bits > 0 && rate > 0 => format!("{codec}, {bits}-bit {} kHz", rate as f32 / 1000.),
                    (codec, ..) if track.bitrate > 0 => format!("{codec}, {} kbps", columns::kbps(track.bitrate)),
                    (codec, ..) => codec.to_owned(),
                };
                let plays = self.store.get(&track.id).ok().flatten().map_or(track.plays, |t| t.plays);
                let facts = [
                    ("Format", format),
                    ("From", if track.is_local() { "This computer".into() } else { track.source.clone() }),
                    ("Length", clock(track.duration)),
                    ("Played", match plays {
                        0 => "Not yet".into(),
                        1 => "Once".into(),
                        n => format!("{n} times"),
                    }),
                ];
                let (quiet, blocked) = (track.clone(), track.clone());
                content = content
                    .child(
                        div()
                            .flex()
                            .gap(px(16.))
                            .pr(px(28.))
                            .child(self.cover(&track, 84.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .gap(px(2.))
                                    .child(div().truncate().text_size(desktop::fs(18.)).font_weight(FontWeight::BOLD).child(track.title.clone()))
                                    .child(div().truncate().text_color(self.muted()).child(track.artist.clone()))
                                    .when(!track.album.is_empty(), |d| {
                                        d.child(div().truncate().text_size(desktop::fs(13.)).text_color(self.muted().opacity(0.8)).child(track.album.clone()))
                                    }),
                            ),
                    )
                    .child(div().flex().flex_wrap().gap_y(px(12.)).children(facts.into_iter().map(|(name, value)| {
                        div()
                            .w(relative(0.5))
                            .pr(px(10.))
                            .child(div().text_size(desktop::fs(12.)).text_color(self.muted()).child(name))
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(value))
                    })))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(Button::new("dislike").ghost().small().label("Play less like this").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let mut t = quiet.clone();
                                    t.blocked = true;
                                    if let Err(e) = this.store.upsert(&t) {
                                        this.status = e.to_string()
                                    }
                                    this.close_modal(cx);
                                },
                            )))
                            .child(Button::new("block-artist").ghost().small().label("Block the artist").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if !blocked.artist.is_empty() && !this.settings.blocked_artists.contains(&blocked.artist) {
                                        this.settings.blocked_artists.push(blocked.artist.clone());
                                        this.save();
                                    }
                                    this.close_modal(cx);
                                },
                            ))),
                    );
            }
            Modal::Download(track) => {
                let request =
                    download::request_for(&track, &self.download_format, &self.download_quality);
                let key = request.map(|r| r.key()).unwrap_or_default();
                let running = self.download_keys.contains(&key);
                content = content.child(section(&track.title, &track.artist));
                content = content.child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child(format!(
                    "Files land in {}.",
                    self.download_folder().display()
                )));
                let mut formats = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(150.)).child("Format"));
                for (i, name) in download::FORMATS.into_iter().enumerate() {
                    formats = formats.child(
                        Button::new(("download-format", i))
                            .ghost()
                            .label(name)
                            .selected(self.download_format == name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download_format = name.into();
                                cx.notify();
                            })),
                    );
                }
                content = content.child(formats);
                let mut qualities = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(150.)).child("Quality"));
                for (i, (code, label)) in download::QUALITIES.into_iter().enumerate() {
                    qualities = qualities.child(
                        Button::new(("download-quality", i))
                            .ghost()
                            .label(label)
                            .selected(self.download_quality == code)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download_quality = code.into();
                                cx.notify();
                            })),
                    );
                }
                content = content.child(qualities);
                content =
                    content.child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child(if running {
                        self.download_text()
                    } else {
                        "One file per track, with its artwork and tags.".into()
                    }));
                content = content.child(
                    Button::new("start-download")
                        .primary()
                        .label(if running {
                            "Downloading…"
                        } else {
                            "Download"
                        })
                        .on_click(cx.listener({
                            let track = track.clone();
                            move |this, _, _, cx| {
                                let wanted = track.clone();
                                this.modal = Modal::None;
                                this.start_download(wanted, cx);
                            }
                        })),
                );
                if running {
                    content = content.child(
                        Button::new("cancel-download")
                            .ghost()
                            .label("Cancel download")
                            .on_click(cx.listener({
                                let track = track.clone();
                                move |this, _, _, cx| {
                                    let wanted = track.clone();
                                    this.cancel_download(&wanted, cx);
                                }
                            })),
                    );
                }
            }
            Modal::About => {
                content=content.child(section("Rillune","Native Rust music player by apisalam."))
                    .child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child("Riff by rootscripts is the feature and layout reference. Its MIT attribution is retained. GPUI is provided by Zed Industries, with GPUI Component by Longbridge."))
                    .child(Button::new("upstream").ghost().label("Riff source").on_click(|_,_,cx|cx.open_url("https://github.com/rootscripts/riff")));
            }
            Modal::Tools => {
                let setup = self
                    .tools_setup
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                content = content
                    .child(section(
                        "Required tools",
                        "Rillune needs yt-dlp and ffmpeg to play and save tracks (~400 MB).",
                    ))
                    .child(self.tool_row("yt-dlp", &setup))
                    .child(self.tool_row("ffmpeg", &setup));
                if !setup.error.is_empty() {
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_lg()
                            .bg(self.danger().opacity(0.12))
                            .text_size(desktop::fs(12.))
                            .text_color(self.danger())
                            .child(setup.error.clone()),
                    );
                }
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(setup.status == crate::tools::Status::Error, |row| {
                            row.child(
                                Button::new("retry-tools")
                                    .primary()
                                    .label("Retry download")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_tools(cx);
                                    })),
                            )
                        })
                        .when(setup.status != crate::tools::Status::Error, |row| {
                            row.child(div().text_size(desktop::fs(14.)).text_color(self.muted()).child(
                                if setup.status == crate::tools::Status::Downloading {
                                    "Downloading. This happens once."
                                } else {
                                    "Rillune checks for tool updates once a day."
                                },
                            ))
                        }),
                );
            }
            Modal::ConfirmDelete(id, name) => {
                content = content
                    .child(section(
                        &format!("Delete {name}?"),
                        "The songs stay in your library.",
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("confirm-cancel")
                                    .ghost()
                                    .label("Keep it")
                                    .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                            )
                            .child(
                                Button::new("confirm-delete")
                                    .danger()
                                    .label("Delete")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.modal = Modal::None;
                                        this.delete_playlist(id, cx);
                                    })),
                            ),
                    );
            }
            Modal::None => {}
        }
        let key = format!("dialog-{:?}", self.modal);
        let panel = if self.motion() {
            self.enter(&key, content, 18.).into_any_element()
        } else {
            content.into_any_element()
        };
        let overlay = div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(if sound { 0x00000000 } else { 0x00000088 }))
            .flex()
            // The press that closes the dialog stops here, so it does not also land
            // on the button underneath and open the dialog straight back up.
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))
            .when(sound, |d| d.items_end().justify_end().pr_4().pb(px(112.)))
            .when(!sound, |d| d.items_center().justify_center())
            .child(panel);
        if self.settings.reduced_motion {
            overlay.into_any_element()
        } else {
            overlay
                .with_animation(
                    SharedString::from(format!("scrim-{key}")),
                    Animation::new(Duration::from_millis(200)),
                    |item: Stateful<Div>, t| item.opacity(t),
                )
                .into_any_element()
        }
    }
    /// One tool line in the required-tools dialog: name, live status text and a
    /// progress bar, matching Riff's `tools-row-ytdlp` / `tools-row-ffmpeg`.
    fn tool_row(&self, name: &str, setup: &crate::tools::Setup) -> AnyElement {
        use crate::tools::ToolState::*;
        let state = setup.state_for(name);
        let label = match state {
            Ready => "Ready".to_owned(),
            Failed => "Failed".to_owned(),
            Downloading => format!("{}%", setup.percent),
            Pending => "Waiting".to_owned(),
        };
        let filled = match state {
            Ready => 1.,
            Downloading => setup.percent as f32 / 100.,
            _ => 0.,
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(desktop::fs(12.))
                            .text_color(if state == Failed {
                                self.danger()
                            } else {
                                self.muted()
                            })
                            .child(label),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .rounded_full()
                    .bg(self.muted().opacity(0.25))
                    .child(div().h_full().rounded_full().w(relative(filled)).bg(
                        if state == Failed {
                            self.danger()
                        } else {
                            self.accent()
                        },
                    )),
            )
            .into_any_element()
    }
}
