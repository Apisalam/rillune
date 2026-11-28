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
    Block,
    Details,
}
/// The items for a place, in the order they are listed. Riff keeps the song's own
/// state at the top and the destructive ones at the bottom, which is what this does.
pub(super) fn row_actions(place: RowPlace) -> Vec<RowAction> {
    let mut actions = vec![RowAction::Like];
    match place {
        RowPlace::Queue => actions.push(RowAction::Leave),
        RowPlace::Playlist => actions.extend([
            RowAction::Next,
            RowAction::Queue,
            RowAction::Leave,
            RowAction::Block,
        ]),
        _ => actions.extend([
            RowAction::Next,
            RowAction::Queue,
            RowAction::Playlist,
            RowAction::Block,
        ]),
    }
    actions.push(RowAction::Details);
    actions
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
        RowAction::Queue => "Add to the queue",
        RowAction::Playlist => "Add to a playlist",
        RowAction::Leave => "Remove from here",
        RowAction::Block => {
            if blocked {
                "Unblock this song"
            } else {
                "Block this song"
            }
        }
        RowAction::Details => "Track details",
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
    use super::{RowAction, RowPlace, row_actions, row_label};
    /// The menu follows the song's state and where it was right clicked, and it never
    /// offers something the app cannot do.
    #[test]
    fn the_menu_knows_where_it_was_called_from() {
        assert_eq!(
            row_actions(RowPlace::Library),
            [
                RowAction::Like,
                RowAction::Next,
                RowAction::Queue,
                RowAction::Playlist,
                RowAction::Block,
                RowAction::Details
            ],
            "a library row can go anywhere"
        );
        assert_eq!(
            row_actions(RowPlace::Playlist),
            [
                RowAction::Like,
                RowAction::Next,
                RowAction::Queue,
                RowAction::Leave,
                RowAction::Block,
                RowAction::Details
            ],
            "a playlist row leaves the playlist instead of joining one"
        );
        assert_eq!(
            row_actions(RowPlace::Queue),
            [RowAction::Like, RowAction::Leave, RowAction::Details],
            "a queue row is already queued, so it is not queued again, and blocking it
             would hide a song that is still playing"
        );
        assert_eq!(row_actions(RowPlace::Search).len(), 6);
        assert_eq!(row_actions(RowPlace::Liked).len(), 6);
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
            let actions = row_actions(place);
            assert!(actions[0] == RowAction::Like, "the song's own state leads");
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
