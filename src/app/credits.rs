//! The names under a song's title. Each of them is a link of its own to that artist's page.

use super::*;
use crate::model::Credit;

/// Where a name leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// The artist's page at the service, by its id there.
    Service(String),
    /// What the library has by an artist of this name.
    Library(String),
}

/// Where a credited name leads: to the service's page where there is one and it can be reached,
/// and to the library's own where not. A song without a name leads nowhere.
pub(super) fn way(credit: &Credit, offline: bool) -> Option<Way> {
    let (name, id) = (credit.name.trim(), credit.id.trim());
    if !id.is_empty() && !offline {
        Some(Way::Service(id.to_owned()))
    } else if !name.is_empty() {
        // The library keeps names as they are written, so this one is not trimmed.
        Some(Way::Library(credit.name.clone()))
    } else {
        None
    }
}

/// When a link answers: on a click, or already on the press, for a list that is gone before
/// the click is done.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Answers {
    Click,
    Press,
}

fn chooses(keys: &Modifiers) -> bool {
    keys.control || keys.platform || keys.shift
}

impl PlayerApp {
    /// The names a song is credited to, in a row that ends in "…" where there is no room. They
    /// take their size and colour from where they stand, and `ink` under the pointer.
    pub(super) fn artist_links(&self, key: impl Into<SharedString>, track: &Track, ink: Hsla, cx: &mut Context<Self>) -> Div {
        self.artist_links_on(Answers::Click, key, track, ink, cx)
    }
    pub(super) fn artist_links_on(&self, answers: Answers, key: impl Into<SharedString>, track: &Track, ink: Hsla, cx: &mut Context<Self>) -> Div {
        let key = key.into();
        let mut row = div().flex().min_w_0().overflow_hidden();
        for (i, credit) in track.credited().into_iter().filter(|c| !c.name.trim().is_empty()).enumerate() {
            if i > 0 {
                row = row.child(div().flex_none().child(", "));
            }
            let link = div()
                .id(ElementId::Name(format!("artist-{key}-{i}").into()))
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .hover(move |s| s.underline().text_color(ink))
                .child(credit.name.clone());
            row = row.child(match answers {
                // The press stops here, so the row under it neither plays nor is picked up. The
                // right button is not touched: it opens the row's own menu.
                // With Ctrl or Shift a press chooses songs of a table, on a name as anywhere.
                Answers::Click => link
                    .on_mouse_down(MouseButton::Left, |event, _, cx| {
                        if !chooses(&event.modifiers) {
                            cx.stop_propagation();
                        }
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if !chooses(&event.modifiers()) {
                            this.open_credit(&credit, window, cx);
                        }
                    })),
                Answers::Press => link.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_credit(&credit, window, cx);
                    }),
                ),
            });
        }
        row
    }

    /// Opens an artist from wherever their name was pressed. The mini card, the fullscreen
    /// lyrics and a dialog have no room for a page, so they make way for it.
    pub(super) fn open_credit(&mut self, credit: &Credit, window: &mut Window, cx: &mut Context<Self>) {
        if way(credit, self.settings.offline).is_none() {
            return;
        }
        if self.mini {
            self.key_mini(window, cx);
        }
        if self.fullscreen {
            self.leave_karaoke(window);
        }
        if !matches!(self.modal, Modal::None) {
            self.close_modal(cx);
        }
        self.settings_open = false;
        self.suggestions_until = None;
        // The search field lets go, or the next key would be typed into it.
        self.key_focus.focus(window);
        self.open_artist(credit, cx);
    }

    /// The artist's page, in the window as it stands.
    pub(super) fn open_artist(&mut self, credit: &Credit, cx: &mut Context<Self>) {
        let Some(way) = way(credit, self.settings.offline) else { return };
        // Columns lists the songs of a page in its table. For what the library has by somebody
        // there is no page: it is the collection narrowed to them.
        let columns = crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns;
        self.columns.facet = Default::default();
        match way {
            Way::Service(id) => self.open_remote(id, cx),
            Way::Library(name) if columns => {
                self.columns.facet.artist = Some(name.trim().to_owned());
                self.navigate(Page::Library, cx);
            }
            Way::Library(name) => self.navigate(Page::Group { kind: "Artist", name }, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Way, way};
    use crate::model::{Credit, Track};

    fn credit(name: &str, id: &str) -> Credit {
        Credit { name: name.into(), id: id.into() }
    }

    #[test]
    fn a_name_leads_to_the_service_or_to_the_library() {
        assert_eq!(way(&credit("Kai", "UC1"), false), Some(Way::Service("UC1".into())));
        assert_eq!(way(&credit("Kai", "UC1"), true), Some(Way::Library("Kai".into())), "offline there is only the library");
        assert_eq!(way(&credit("Kai", ""), false), Some(Way::Library("Kai".into())));
        assert_eq!(way(&credit(" ", ""), false), None);
    }

    #[test]
    fn each_artist_of_a_song_has_a_way_of_their_own() {
        let mut song = Track { artist: "Kai, Zara".into(), artist_id: "UC1".into(), ..Track::default() };
        song.credits = vec![credit("Kai", "UC1"), credit("Zara", "")];
        let ways: Vec<_> = song.credited().iter().map(|c| way(c, false)).collect();
        assert_eq!(ways, [Some(Way::Service("UC1".into())), Some(Way::Library("Zara".into()))]);
        let alone = Track { artist: "Tyler, The Creator".into(), ..Track::default() };
        assert_eq!(alone.credited().iter().filter_map(|c| way(c, false)).collect::<Vec<_>>(), [Way::Library("Tyler, The Creator".into())]);
        assert!(Track::default().credited().is_empty(), "a song without an artist has no link");
    }
}
