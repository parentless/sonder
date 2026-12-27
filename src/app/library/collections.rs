//! The saved albums and followed artists that Apple's library lists. Nothing
//! here asks Spotify until the listener opens that list; then pages come in as
//! the list is scrolled, and are kept until sign-out.

use super::*;

/// The most albums or artists kept.
const MOST: usize = 1000;
/// Opening a list again after this long asks Spotify afresh.
const STALE_AFTER: Duration = Duration::from_secs(10 * 60);

/// One paged list. `C` says where its next page starts.
pub(in crate::app) struct Collection<T, C> {
    items: Arc<[T]>,
    next: Option<C>,
    /// Dropped with the list at sign-out, so a late answer for the last
    /// account is never taken.
    request: Option<gpui_kit::Task<()>>,
    error: Option<SharedString>,
    permission_missing: bool,
    loaded: bool,
    fetched_at: Option<SystemTime>,
}

impl<T, C> Default for Collection<T, C> {
    fn default() -> Self {
        Self {
            items: Arc::from([]),
            next: None,
            request: None,
            error: None,
            permission_missing: false,
            loaded: false,
            fetched_at: None,
        }
    }
}

/// What one page brought.
pub(in crate::app) struct Page<T, C> {
    pub(in crate::app) items: Vec<T>,
    pub(in crate::app) next: Option<C>,
    pub(in crate::app) permission_missing: bool,
}

impl<T: Clone, C: Clone> Collection<T, C> {
    pub(in crate::app) fn items(&self) -> &Arc<[T]> {
        &self.items
    }

    pub(in crate::app) fn loading(&self) -> bool {
        self.request.is_some()
    }

    pub(in crate::app) fn loaded(&self) -> bool {
        self.loaded
    }

    pub(in crate::app) fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub(in crate::app) fn permission_missing(&self) -> bool {
        self.permission_missing
    }

    /// Where the page to ask for on opening the list starts: `None` when
    /// nothing is owed. `Some(None)` is the first page.
    fn owed_on_open(&self, now: SystemTime) -> Option<Option<C>> {
        if self.request.is_some() {
            return None;
        }
        let stale = self.fetched_at.is_none_or(|at| {
            now.duration_since(at)
                .map_or(true, |age| age >= STALE_AFTER)
        });
        stale.then_some(None)
    }

    /// The next page to ask for as the list nears its end.
    fn owed_on_scroll(&self) -> Option<Option<C>> {
        // A failed page waits for "Try again" instead of asking on every frame.
        if self.request.is_some() || self.error.is_some() || self.items.len() >= MOST {
            return None;
        }
        self.next.clone().map(Some)
    }

    /// Takes a page that answered the request for `after`.
    pub(in crate::app) fn take(
        &mut self,
        after: Option<&C>,
        result: Result<Page<T, C>, SharedString>,
        now: SystemTime,
    ) {
        self.request = None;
        match result {
            Ok(page) => {
                self.error = None;
                self.permission_missing = page.permission_missing;
                let mut items = if after.is_some() {
                    self.items.to_vec()
                } else {
                    Vec::new()
                };
                items.extend(page.items);
                items.truncate(MOST);
                self.items = items.into();
                self.next = page.next;
                self.loaded = true;
                if after.is_none() {
                    self.fetched_at = Some(now);
                }
            }
            Err(error) => self.error = Some(error),
        }
    }
}

pub(in crate::app) type SavedAlbums = Collection<model::Album, u32>;
pub(in crate::app) type FollowedArtists = Collection<model::Artist, String>;

impl Library {
    pub(in crate::app) fn saved_albums(&self) -> &SavedAlbums {
        &self.saved_albums
    }

    pub(in crate::app) fn followed_artists(&self) -> &FollowedArtists {
        &self.followed_artists
    }

    /// The Albums list was opened.
    pub(in crate::app) fn open_saved_albums(&mut self, cx: &mut Context<Self>) {
        if let Some(offset) = self.saved_albums.owed_on_open(SystemTime::now()) {
            self.load_saved_albums(offset, cx);
        }
    }

    pub(in crate::app) fn open_followed_artists(&mut self, cx: &mut Context<Self>) {
        if let Some(after) = self.followed_artists.owed_on_open(SystemTime::now()) {
            self.load_followed_artists(after, cx);
        }
    }

    pub(in crate::app) fn more_saved_albums(&mut self, cx: &mut Context<Self>) {
        if let Some(offset) = self.saved_albums.owed_on_scroll() {
            self.load_saved_albums(offset, cx);
        }
    }

    pub(in crate::app) fn more_followed_artists(&mut self, cx: &mut Context<Self>) {
        if let Some(after) = self.followed_artists.owed_on_scroll() {
            self.load_followed_artists(after, cx);
        }
    }

    /// Lists as Spotify would answer them, for the screenshots.
    #[cfg(test)]
    pub(in crate::app) fn fixture_collections(
        &mut self,
        albums: Vec<model::Album>,
        artists: Vec<model::Artist>,
        cx: &mut Context<Self>,
    ) {
        let now = SystemTime::now();
        let page = Page {
            items: albums,
            next: None,
            permission_missing: false,
        };
        self.saved_albums.take(None, Ok(page), now);
        let page = Page {
            items: artists,
            next: None,
            permission_missing: false,
        };
        self.followed_artists.take(None, Ok(page), now);
        cx.notify();
    }

    /// "Try again": the page that failed.
    pub(in crate::app) fn retry_saved_albums(&mut self, cx: &mut Context<Self>) {
        let offset = self.saved_albums.next.filter(|_| self.saved_albums.loaded);
        self.load_saved_albums(offset, cx);
    }

    pub(in crate::app) fn retry_followed_artists(&mut self, cx: &mut Context<Self>) {
        let after = self
            .followed_artists
            .next
            .clone()
            .filter(|_| self.followed_artists.loaded);
        self.load_followed_artists(after, cx);
    }

    fn load_saved_albums(&mut self, offset: Option<u32>, cx: &mut Context<Self>) {
        let first = offset.unwrap_or(0);
        let reply = catalog::request(&self.backend, move |respond| {
            BackendCommand::LoadSavedAlbums {
                offset: first,
                respond,
            }
        });
        self.saved_albums.error = None;
        self.saved_albums.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await.map(|page| Page {
                items: page.albums,
                next: page.next_offset,
                permission_missing: page.permission_missing,
            });
            let _ = this.update(cx, |library, cx| {
                library
                    .saved_albums
                    .take(offset.as_ref(), result, SystemTime::now());
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_followed_artists(&mut self, after: Option<String>, cx: &mut Context<Self>) {
        let cursor = after.clone();
        let reply = catalog::request(&self.backend, |respond| {
            BackendCommand::LoadFollowedArtists {
                after: cursor,
                respond,
            }
        });
        self.followed_artists.error = None;
        self.followed_artists.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await.map(|page| Page {
                items: page.artists,
                next: page.next_after,
                permission_missing: page.permission_missing,
            });
            let _ = this.update(cx, |library, cx| {
                library
                    .followed_artists
                    .take(after.as_ref(), result, SystemTime::now());
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(items: std::ops::Range<u32>, next: Option<u32>) -> Page<u32, u32> {
        Page {
            items: items.collect(),
            next,
            permission_missing: false,
        }
    }

    #[test]
    fn pages_add_up_until_spotify_has_no_more_or_a_thousand_are_in() {
        let now = SystemTime::now();
        let mut list = Collection::<u32, u32>::default();
        assert_eq!(list.owed_on_open(now), Some(None));
        assert_eq!(list.owed_on_scroll(), None);
        list.take(None, Ok(page(0..50, Some(50))), now);
        assert_eq!(list.owed_on_scroll(), Some(Some(50)));
        list.take(Some(&50), Ok(page(50..990, Some(990))), now);
        list.take(Some(&990), Ok(page(990..1040, Some(1040))), now);
        assert_eq!(list.items().len(), MOST);
        assert_eq!(list.owed_on_scroll(), None);
    }

    #[test]
    fn a_list_is_asked_for_again_only_once_it_is_old() {
        let now = SystemTime::now();
        let mut list = Collection::<u32, u32>::default();
        list.take(None, Ok(page(0..3, None)), now);
        assert_eq!(list.owed_on_open(now + Duration::from_secs(60)), None);
        assert_eq!(list.owed_on_open(now + STALE_AFTER), Some(None));
        // A fresh first page replaces what was there.
        list.take(None, Ok(page(7..9, None)), now + STALE_AFTER);
        assert_eq!(list.items().as_ref(), [7, 8]);
    }

    #[test]
    fn a_failure_keeps_what_is_listed_and_waits_to_be_retried() {
        let now = SystemTime::now();
        let mut list = Collection::<u32, u32>::default();
        list.take(None, Ok(page(0..50, Some(50))), now);
        list.take(Some(&50), Err("Spotify is busy".into()), now);
        assert_eq!(list.items().len(), 50);
        assert!(list.error().is_some());
        assert_eq!(list.owed_on_scroll(), None);
    }
}
