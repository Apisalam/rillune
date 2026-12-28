use super::*;

/// Where a row was right clicked. Riff's menu changes shape with it: a row in a
/// playlist can be taken back out of it, a row in the queue can be taken out of the
/// queue, and a search result can be neither.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RowPlace {
    Library,
    Search,
    Liked,
    Playlist,
    Queue,
}
/// What the menu offers. Everything here is something Riff's own track menu offers;
/// the items it offers that Rillune has no equivalent for — pinning, sharing,
/// renaming, changing the banner — are simply not shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum RowAction {
    Like,
    Next,
    Queue,
    Playlist,
    Leave,
    Artist,
    Album,
    Download,
    Link,
    Block,
    Details,
}
/// The items for a place, in the order they are listed, in groups with a line between
/// them: what can be done with the song, where it leads, and what takes it away.
pub(super) fn row_actions(place: RowPlace) -> Vec<Vec<RowAction>> {
    use RowAction::*;
    let leads = vec![Artist, Album, Download, Link];
    match place {
        RowPlace::Queue => vec![vec![Like, Playlist], leads, vec![Leave, Details]],
        RowPlace::Playlist => vec![vec![Next, Queue, Like, Playlist], leads, vec![Leave, Block, Details]],
        _ => vec![vec![Next, Queue, Like, Playlist], leads, vec![Block, Details]],
    }
}
/// Whether the song has what the item needs: an artist to go to, a file to save.
pub(super) fn row_offers(action: RowAction, track: &Track) -> bool {
    match action {
        RowAction::Artist => !track.artist.trim().is_empty(),
        RowAction::Album => !track.album.trim().is_empty(),
        // A song from an attached source, or from TIDAL, is played from it, and not copied.
        RowAction::Download => !track.is_local() && !rillune_core::source::tidal::is_tidal(track) && rillune_core::plugin::manager().named(&track.source).is_none(),
        RowAction::Link => track.location.starts_with("https://"),
        _ => true,
    }
}
pub(super) fn row_icon(action: RowAction, liked: bool) -> &'static str {
    match action {
        RowAction::Like if liked => "liked",
        RowAction::Like => "like",
        RowAction::Next => "play-solid",
        RowAction::Queue => "queue",
        RowAction::Playlist => "add",
        RowAction::Leave => "close",
        RowAction::Artist => "headphones",
        RowAction::Album => "albums",
        RowAction::Download => "download",
        RowAction::Link => "share",
        RowAction::Block => "volume-off",
        RowAction::Details => "more",
    }
}
/// The words on the item, which change with the song's state. Riff's own menu says
/// "Favorite"; Rillune's rows already say "Like", so the menu uses the same word as
/// the rest of the app.
pub(super) fn row_label(action: RowAction, liked: bool, blocked: bool) -> &'static str {
    match action {
        RowAction::Like => {
            if liked {
                "Unlike"
            } else {
                "Like"
            }
        }
        RowAction::Next => "Play next",
        RowAction::Queue => "Add to queue",
        RowAction::Playlist => "Add to playlist",
        RowAction::Artist => "Go to artist",
        RowAction::Album => "Go to album",
        RowAction::Download => "Download",
        RowAction::Link => "Copy link",
        RowAction::Leave => "Remove from here",
        RowAction::Block => {
            if blocked {
                "Unblock this song"
            } else {
                "Block this song"
            }
        }
        RowAction::Details => "Song details",
    }
}
impl PlayerApp {
    /// The menu's one job: do the thing the item said, using the same paths the row's
    /// own buttons use.
    pub(super) fn row_action(
        &mut self,
        action: RowAction,
        track: &Track,
        index: usize,
        place: RowPlace,
        cx: &mut Context<Self>,
    ) {
        match action {
            RowAction::Like => self.like(track.clone(), cx),
            RowAction::Next => self.add_next(track.clone(), cx),
            RowAction::Queue => {
                Arc::make_mut(&mut self.state.queue)
                    .tracks
                    .push(track.clone());
                self.status = format!("{} joins the end of the queue.", track.title);
                self.queue_change(cx);
            }
            RowAction::Playlist => {
                self.modal = Modal::AddToPlaylist(track.clone());
            }
            RowAction::Leave => match place {
                RowPlace::Queue => {
                    let active = Arc::make_mut(&mut self.state.queue).remove(index);
                    if active {
                        self.command(Command::Stop, cx);
                    }
                    self.queue_change(cx);
                }
                RowPlace::Playlist => {
                    if let Page::Playlist(list) = self.page {
                        match self.store.remove_from_playlist(list, &track.id) {
                            Ok(true) => {
                                self.status = "Taken out of the playlist".into();
                                self.refresh();
                            }
                            Ok(false) => {}
                            Err(error) => self.status = error.to_string(),
                        }
                    }
                }
                _ => {}
            },
            RowAction::Block => {
                let mut saved = track.clone();
                saved.blocked = !saved.blocked;
                match self.store.upsert(&saved) {
                    Ok(()) => {
                        self.columns_touch(&saved);
                        self.status = if saved.blocked {
                            format!(
                                "{} is hidden from searches. Unblock it from its menu.",
                                track.title
                            )
                        } else {
                            format!("{} is back in searches.", track.title)
                        };
                        self.refresh();
                    }
                    Err(error) => self.status = error.to_string(),
                }
            }
            // Columns has no artist or album page: its collection narrowed to them is one.
            RowAction::Artist | RowAction::Album if crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns => {
                self.columns.facet = if action == RowAction::Artist {
                    super::columns::Facet { artist: Some(track.artist.trim().to_string()), ..Default::default() }
                } else {
                    super::columns::Facet { album: Some(track.album.trim().to_string()), ..Default::default() }
                };
                self.navigate(Page::Library, cx);
            }
            // Where the first name under the title leads; the others are links of their own.
            RowAction::Artist => {
                if let Some(credit) = track.credited().first() {
                    self.open_artist(credit, cx);
                }
            }
            RowAction::Album => self.navigate(Page::Group { kind: "Album", name: track.album.clone() }, cx),
            RowAction::Download => self.modal = Modal::Download(track.clone()),
            RowAction::Link => {
                cx.write_to_clipboard(ClipboardItem::new_string(track.location.clone()));
                self.say("Link copied.", ToastKind::Success, cx);
            }
            RowAction::Details => self.modal = Modal::Track(track.clone()),
        }
        cx.notify();
    }
}
/// A refresh that does not need the borrow of a listener.
#[cfg(test)]
mod tests {
    // Not a glob: the parent module re-exports gpui, and gpui has a `test` attribute
    // macro of its own which would be expanded in place of the plain one.
    use super::{RowAction, RowPlace, row_actions, row_label, row_offers};
    /// The menu follows the song's state and where it was right clicked, and it never
    /// offers something the app cannot do.
    #[test]
    fn the_menu_knows_where_it_was_called_from() {
        let flat = |place| row_actions(place).concat();
        assert!(!flat(RowPlace::Library).contains(&RowAction::Leave), "a library row has nowhere to leave");
        assert!(flat(RowPlace::Playlist).contains(&RowAction::Leave));
        let queue = flat(RowPlace::Queue);
        assert!(
            !queue.contains(&RowAction::Queue) && !queue.contains(&RowAction::Block),
            "a queue row is already queued, and blocking it would hide a song still playing"
        );
        let file = crate::model::Track { source: "Local".into(), artist: "A".into(), ..Default::default() };
        assert!(row_offers(RowAction::Artist, &file) && !row_offers(RowAction::Album, &file));
        assert!(!row_offers(RowAction::Download, &file) && !row_offers(RowAction::Link, &file));
        let theirs = crate::model::Track { source: "TIDAL".into(), id: "tidal:1".into(), location: "https://tidal.com/browse/track/1".into(), ..Default::default() };
        assert!(!row_offers(RowAction::Download, &theirs) && row_offers(RowAction::Link, &theirs), "TIDAL's songs are not downloaded");
        let at = |location: &str| crate::model::Track { location: location.into(), ..Default::default() };
        assert_eq!(row_label(RowAction::Like, false, false), "Like");
        assert_eq!(row_label(RowAction::Like, true, false), "Unlike");
        assert_eq!(row_label(RowAction::Block, false, false), "Block this song");
        assert_eq!(
            row_label(RowAction::Block, false, true),
            "Unblock this song",
            "the way back is always offered"
        );
        assert_eq!(
            row_label(RowAction::Leave, false, false),
            "Remove from here",
            "the words hold for a queue and a playlist alike"
        );
        for place in [
            RowPlace::Library,
            RowPlace::Search,
            RowPlace::Liked,
            RowPlace::Playlist,
            RowPlace::Queue,
        ] {
            let actions = row_actions(place).concat();
            assert!(actions.contains(&RowAction::Like));
            assert!(
                actions[actions.len() - 1] == RowAction::Details,
                "details last"
            );
            assert!(
                actions
                    .iter()
                    .filter(|action| **action == RowAction::Leave)
                    .count()
                    <= 1,
                "leaving is offered once at most"
            );
        }
    }
}
