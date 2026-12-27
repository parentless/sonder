use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Spotify,
    Tidal,
    /// A music file on this computer, from a folder the listener added.
    Local,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Spotify => "spotify",
            Self::Tidal => "tidal",
            Self::Local => "local",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "spotify" => Some(Self::Spotify),
            "tidal" => Some(Self::Tidal),
            "local" => Some(Self::Local),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ArtistRef {
    pub name: SharedString,
    pub source_id: Option<String>,
    pub spotify_uri: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AlbumRef {
    pub name: SharedString,
    pub source_id: Option<String>,
    pub spotify_uri: Option<String>,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Track {
    pub provider: Provider,
    pub source_id: String,
    pub spotify_uri: Option<String>,
    pub isrc: Option<String>,
    pub title: SharedString,
    pub artist: SharedString,
    #[serde(default)]
    pub artists: Vec<ArtistRef>,
    pub album: SharedString,
    #[serde(default)]
    pub album_ref: Option<AlbumRef>,
    pub duration_ms: u32,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Artist {
    pub provider: Provider,
    pub source_id: String,
    pub spotify_uri: Option<String>,
    pub name: SharedString,
    pub artwork_url: Option<String>,
    /// The largest picture Spotify gives, for the head of the artist's own
    /// page. Only that page asks for it.
    #[serde(default)]
    pub picture_url: Option<String>,
    /// Spotify's genre tags, when it still sends them. Often empty.
    #[serde(default)]
    pub genres: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Album {
    pub provider: Provider,
    pub source_id: String,
    pub spotify_uri: Option<String>,
    pub name: SharedString,
    pub artists: Vec<ArtistRef>,
    pub release_date: Option<String>,
    pub artwork_url: Option<String>,
    pub track_count: Option<u32>,
}

impl Track {
    /// A file from Local Files rather than something streamed from Spotify.
    pub fn is_local(&self) -> bool {
        self.provider == Provider::Local
    }

    pub fn is_displayable(&self) -> bool {
        !self.title.trim().is_empty() && !self.artist.trim().is_empty() && self.duration_ms > 0
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Playlist {
    pub provider: Provider,
    pub source_id: String,
    pub name: SharedString,
    pub owner: SharedString,
    pub track_count: u32,
    pub artwork_url: Option<String>,
}

/// One of Spotify's made-for-you playlists, with the line it shows beneath.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HomeMix {
    pub playlist: Playlist,
    pub description: Option<String>,
}

/// Home's two personalized shelves, in Spotify's order.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct HomeMixes {
    pub made_for_you: Vec<HomeMix>,
    pub top_mixes: Vec<HomeMix>,
}

/// What a cheap reload compares before committing to a full walk: the first
/// pages and Spotify's totals for both collections. The totals catch
/// removals past the first page; the heads catch additions and renames; the
/// snapshot ids catch edits inside a playlist, which move neither list.
/// Persisted beside the cache so the first probe after launch can answer too.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LibraryFingerprint {
    pub liked_head: Vec<String>,
    pub liked_total: u32,
    pub playlist_head: Vec<(String, String, String)>,
    pub playlist_total: u32,
}

/// The library as it was last persisted, painted before Spotify answers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CachedLibrary {
    pub liked_tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub fingerprint: Option<LibraryFingerprint>,
}

impl CachedLibrary {
    pub fn is_empty(&self) -> bool {
        self.liked_tracks.is_empty() && self.playlists.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct UserProfile {
    pub display_name: SharedString,
    pub artwork_url: Option<String>,
    /// Spotify's user id, which is the profile's address.
    #[serde(default)]
    pub id: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueueItem {
    pub id: i64,
    pub track: Track,
}

#[cfg(test)]
mod tests {
    use super::Track;

    #[test]
    fn persisted_tracks_without_artist_references_still_load() {
        let track: Track = serde_json::from_str(
            r#"{
                "provider":"spotify",
                "source_id":"track",
                "spotify_uri":"spotify:track:track",
                "isrc":null,
                "title":"Title",
                "artist":"Artist",
                "album":"Album",
                "duration_ms":1000,
                "artwork_url":null
            }"#,
        )
        .unwrap();

        assert!(track.artists.is_empty());
        assert!(track.album_ref.is_none());
    }
}

/// `next_offset` counts Spotify entries, including unavailable/local items we omit.
/// Advancing by displayed rows would repeat entries on mixed playlists.
#[derive(Clone, Debug)]
pub struct PlaylistTrackPage {
    pub source_offsets: Vec<u32>,
    pub tracks: Vec<Track>,
    pub next_offset: Option<u32>,
    pub total: u32,
}

/// One page of the albums in the listener's library.
#[derive(Clone, Debug, Default)]
pub struct SavedAlbumPage {
    pub albums: Vec<Album>,
    /// Where the next page starts, when there is one.
    pub next_offset: Option<u32>,
    /// The saved sign-in predates the permission to read the saved albums.
    pub permission_missing: bool,
}

/// One page of the artists the listener follows.
#[derive(Clone, Debug, Default)]
pub struct FollowedArtistPage {
    pub artists: Vec<Artist>,
    /// The artist the next page starts after, when there is one.
    pub next_after: Option<String>,
    /// The saved sign-in predates the permission to read who is followed.
    pub permission_missing: bool,
}

/// One artist-discography page. Offsets count raw Spotify entries, including
/// entries without a usable album ID that are omitted from `albums`.
#[derive(Clone, Debug, Default)]
pub struct ArtistAlbumPage {
    pub albums: Vec<Album>,
    pub next_offset: Option<u32>,
    pub total: u32,
}

#[cfg(test)]
impl From<Vec<Album>> for ArtistAlbumPage {
    fn from(albums: Vec<Album>) -> Self {
        Self {
            total: u32::try_from(albums.len()).unwrap(),
            albums,
            next_offset: None,
        }
    }
}

pub const SEARCH_ARTIST_LIMIT: usize = 3;
/// Home shows two rows of five artists.
pub const HOME_ARTIST_LIMIT: usize = 10;
pub const SEARCH_ALBUM_LIMIT: usize = 4;
pub const SEARCH_TRACK_LIMIT: usize = 5;

/// New releases come from this many of the listener's top artists.
pub const NEW_RELEASE_ARTISTS: usize = 10;
/// Followed artists scanned for releases beyond the top ones.
pub const NEW_RELEASE_FOLLOWED: usize = 8;
/// A release counts as new for this many days.
pub const NEW_RELEASE_DAYS: u64 = 90;
/// Home shows at most this many new releases.
pub const NEW_RELEASE_LIMIT: usize = 20;
/// "Coming soon" looks up this many top artists, one polite request at a time.
pub const UPCOMING_ARTISTS: usize = 10;
/// Home shows at most this many announced releases.
pub const UPCOMING_LIMIT: usize = 8;

/// Discovery starts from this many of the listener's top artists.
pub const DISCOVER_SEEDS: usize = 3;
/// Home offers at most this many artists to try.
pub const DISCOVER_LIMIT: usize = 8;

/// An artist the listener does not play yet, found because they sound like
/// ones they do.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ArtistSuggestion {
    pub artist: Artist,
    /// 1 to 100: how close they are to the artist that led to them.
    pub match_percent: u8,
    /// The top artists they sound like.
    pub because: Vec<String>,
}

/// A release that is announced but not out yet.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct UpcomingRelease {
    pub artist: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Album, EP or Single.
    pub kind: String,
}

/// How far back Home looks. Spotify names these short, medium and long term.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum HomeRange {
    /// About the last four weeks.
    Weeks,
    /// About the last six months.
    #[default]
    Months,
    /// Everything Spotify has on record.
    AllTime,
}

impl HomeRange {
    pub const ALL: [Self; 3] = [Self::Weeks, Self::Months, Self::AllTime];

    pub fn label(self) -> &'static str {
        match self {
            Self::Weeks => "Last 4 weeks",
            Self::Months => "Last 6 months",
            Self::AllTime => "All time",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Weeks => 0,
            Self::Months => 1,
            Self::AllTime => 2,
        }
    }

    /// The short name used where space is tight.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Weeks => "4 weeks",
            Self::Months => "6 months",
            Self::AllTime => "all time",
        }
    }
}

/// What the Home page shows: the listener's most played artists and tracks.
#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
pub struct HomeData {
    pub artists: Vec<Artist>,
}

/// The slow-moving part of the Profile page: top artists over three ranges
/// and how many artists the listener follows. Kept on disk for hours.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProfileTop {
    /// Four weeks, six months and about a year, in that order.
    pub ranges: [Vec<Artist>; 3],
    pub followed: Option<u32>,
}

/// What the Profile page reads from Spotify.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileData {
    pub top: ProfileTop,
    /// The local hour (0 to 23) of each of the last plays, newest first.
    /// `None` when the saved sign-in lacks the permission to read them.
    pub recent_hours: Option<Vec<u8>>,
}

/// The saved sign-in predates the permission to read top artists and tracks.
#[derive(Debug)]
pub struct HomePermissionMissing;

impl std::fmt::Display for HomePermissionMissing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sign in again to let Sonder read your top artists and tracks")
    }
}

impl std::error::Error for HomePermissionMissing {}

/// The one result Spotify features above the rest, by its Spotify id. It
/// leads its own list, so it can be found there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SearchTop {
    Artist(String),
    Album(String),
    Track(String),
}

/// Bounded catalog results from one combined Spotify search request.
#[derive(Clone, Debug, Default)]
pub struct CatalogSearchResults {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub tracks: Vec<Track>,
    /// Spotify's own pick for this listener, when it names one.
    pub top: Option<SearchTop>,
    /// Ids of songs Spotify found because their lyrics matched the words, not
    /// their title or artist.
    pub lyric_matches: std::collections::HashSet<String>,
}

/// What happens when the queue or a song reaches its end.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Repeat {
    #[default]
    Off,
    /// The whole list starts again once its last song has played.
    All,
    /// The current song plays again, until the listener moves on.
    One,
}

impl Repeat {
    /// The mode one press of the repeat button moves to.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }

    pub fn from_saved(value: Option<&str>) -> Self {
        match value {
            Some("all") => Self::All,
            Some("one") => Self::One,
            _ => Self::Off,
        }
    }
}

/// Play counts by song id.
pub type TrackPlays = std::sync::Arc<std::collections::HashMap<String, u64>>;

/// What an artist's page shows beyond the Web API: monthly listeners, the
/// plays of the popular songs, and the releases as Spotify groups them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtistOverview {
    pub monthly_listeners: Option<u64>,
    /// Spotify's wide picture for the head of the page, when the artist has one.
    pub banner_url: Option<String>,
    pub plays: TrackPlays,
    pub releases: Option<ArtistReleases>,
}

/// How Spotify files a release.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReleaseKind {
    #[default]
    Album,
    Single,
    Compilation,
}

/// One release on an artist's page: the album, how it is filed, and a small
/// cover for list rows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub album: Album,
    pub kind: ReleaseKind,
    pub thumb_url: Option<String>,
}

impl Release {
    /// "Album", "Single", "EP" or "Compilation". Spotify files an EP as a
    /// single; it is told apart by having four to six songs.
    pub fn label(&self) -> &'static str {
        match (self.kind, self.album.track_count) {
            (ReleaseKind::Album, _) => "Album",
            (ReleaseKind::Compilation, _) => "Compilation",
            (ReleaseKind::Single, Some(4..=6)) => "EP",
            (ReleaseKind::Single, _) => "Single",
        }
    }
}

/// The shelves of an artist's page, each the first few of what Spotify has.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ArtistReleases {
    pub popular: Vec<Release>,
    pub albums: Vec<Release>,
    pub singles: Vec<Release>,
    pub compilations: Vec<Release>,
    pub total_albums: u32,
    pub total_singles: u32,
    pub total_compilations: u32,
}

/// One page of every release, newest first.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReleasePage {
    pub releases: Vec<Release>,
    pub next_offset: Option<u32>,
    pub total: u32,
}
