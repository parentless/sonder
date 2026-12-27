//! Where the listener has been, for Apple's back and forward arrows. The
//! router only remembers who opened each detail page; this keeps the order of
//! visits and what each detail page was showing, so going back reopens the
//! right playlist, album or artist and not merely the page that held it.

use super::super::*;

/// The most places kept; the oldest goes first.
const KEPT: usize = 50;

/// What a page was showing, for the routes that show different things.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Shown {
    Nothing,
    Playlist(model::Playlist),
    Artist(model::ArtistRef),
    Album(model::AlbumRef),
}

#[derive(Clone, Debug)]
pub(in crate::app) struct Visit {
    pub(in crate::app) route: Route,
    pub(in crate::app) shown: Shown,
}

impl Visit {
    /// The same place, however fresh the details held about it are.
    fn same_place(&self, other: &Self) -> bool {
        self.route == other.route
            && match (&self.shown, &other.shown) {
                (Shown::Nothing, Shown::Nothing) => true,
                (Shown::Playlist(a), Shown::Playlist(b)) => a.source_id == b.source_id,
                (Shown::Artist(a), Shown::Artist(b)) => a.source_id == b.source_id,
                (Shown::Album(a), Shown::Album(b)) => a.source_id == b.source_id,
                _ => false,
            }
    }
}

#[derive(Default)]
pub(in crate::app) struct History {
    visits: Vec<Visit>,
    /// The place on screen.
    at: usize,
}

impl History {
    /// Records where the listener has arrived. Arriving where they already are
    /// adds nothing; anywhere else drops what lay ahead.
    pub(in crate::app) fn visit(&mut self, visit: Visit) {
        if let Some(current) = self.visits.get_mut(self.at)
            && current.same_place(&visit)
        {
            *current = visit;
            return;
        }
        self.visits.truncate(if self.visits.is_empty() {
            0
        } else {
            self.at + 1
        });
        self.visits.push(visit);
        if self.visits.len() > KEPT {
            self.visits.remove(0);
        }
        self.at = self.visits.len() - 1;
    }

    pub(in crate::app) fn can_go_back(&self) -> bool {
        self.at > 0
    }

    pub(in crate::app) fn can_go_forward(&self) -> bool {
        self.at + 1 < self.visits.len()
    }

    pub(in crate::app) fn back(&mut self) -> Option<Visit> {
        if !self.can_go_back() {
            return None;
        }
        self.at -= 1;
        self.visits.get(self.at).cloned()
    }

    pub(in crate::app) fn forward(&mut self) -> Option<Visit> {
        if !self.can_go_forward() {
            return None;
        }
        self.at += 1;
        self.visits.get(self.at).cloned()
    }

    /// Takes a deleted playlist out of the trail, both ways.
    pub(in crate::app) fn forget_playlist(&mut self, source_id: &str) {
        let gone = |visit: &Visit| matches!(&visit.shown, Shown::Playlist(playlist) if playlist.source_id == source_id);
        let before = self.visits[..self.at.min(self.visits.len())]
            .iter()
            .filter(|visit| gone(visit))
            .count();
        let current_gone = self.visits.get(self.at).is_some_and(gone);
        self.visits.retain(|visit| !gone(visit));
        // Removing the current place leaves the one before it current.
        self.at = self
            .at
            .saturating_sub(before + usize::from(current_gone))
            .min(self.visits.len().saturating_sub(1));
        // Two visits to one place may now be neighbours.
        let mut index = 1;
        while index < self.visits.len() {
            if self.visits[index].same_place(&self.visits[index - 1]) {
                self.visits.remove(index);
                if self.at >= index {
                    self.at -= 1;
                }
            } else {
                index += 1;
            }
        }
    }

    pub(in crate::app) fn clear(&mut self) {
        self.visits.clear();
        self.at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(route: Route) -> Visit {
        Visit {
            route,
            shown: Shown::Nothing,
        }
    }

    fn playlist(id: &str) -> Visit {
        Visit {
            route: Route::Playlist,
            shown: Shown::Playlist(model::Playlist {
                provider: model::Provider::Spotify,
                source_id: id.into(),
                name: id.to_owned().into(),
                owner: "You".into(),
                track_count: 0,
                artwork_url: None,
            }),
        }
    }

    fn here(history: &History) -> &Visit {
        &history.visits[history.at]
    }

    #[test]
    fn back_and_forward_reopen_the_right_playlist() {
        let mut history = History::default();
        history.visit(page(Route::Home));
        history.visit(playlist("a"));
        history.visit(playlist("b"));
        assert!(history.back().is_some_and(|v| v.same_place(&playlist("a"))));
        assert!(
            history
                .back()
                .is_some_and(|v| v.same_place(&page(Route::Home)))
        );
        assert!(history.back().is_none());
        assert!(
            history
                .forward()
                .is_some_and(|v| v.same_place(&playlist("a")))
        );
        assert!(history.can_go_forward());
    }

    #[test]
    fn a_new_visit_drops_what_lay_ahead_and_the_same_place_adds_nothing() {
        let mut history = History::default();
        history.visit(page(Route::Home));
        history.visit(page(Route::Settings));
        history.back();
        history.visit(page(Route::WhatsNew));
        assert!(!history.can_go_forward());
        history.visit(page(Route::WhatsNew));
        assert_eq!(history.visits.len(), 2);
    }

    #[test]
    fn only_the_latest_fifty_places_are_kept() {
        let mut history = History::default();
        for index in 0..80 {
            history.visit(playlist(&index.to_string()));
        }
        assert_eq!(history.visits.len(), KEPT);
        assert!(here(&history).same_place(&playlist("79")));
        while history.back().is_some() {}
        assert!(here(&history).same_place(&playlist("30")));
    }

    #[test]
    fn a_deleted_playlist_is_stepped_over() {
        let mut history = History::default();
        history.visit(page(Route::Home));
        history.visit(playlist("a"));
        history.visit(page(Route::Home));
        history.visit(playlist("b"));
        history.forget_playlist("a");
        assert_eq!(history.visits.len(), 2);
        assert!(here(&history).same_place(&playlist("b")));
        assert!(
            history
                .back()
                .is_some_and(|v| v.same_place(&page(Route::Home)))
        );
        assert!(!history.can_go_back());
    }

    #[test]
    fn signing_out_forgets_everything() {
        let mut history = History::default();
        history.visit(page(Route::Home));
        history.visit(page(Route::Search));
        history.clear();
        assert!(!history.can_go_back() && !history.can_go_forward());
    }
}
