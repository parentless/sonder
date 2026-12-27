//! What Apple's library lists and in which order. No views here: the sidebar
//! draws what [`arrange`] returns.

use super::super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum Chip {
    #[default]
    Playlists,
    Albums,
    Artists,
}

impl Chip {
    pub(in crate::app) const ALL: [Self; 3] = [Self::Playlists, Self::Albums, Self::Artists];

    pub(in crate::app) fn name(self) -> &'static str {
        match self {
            Self::Playlists => "Playlists",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
        }
    }
}

/// How the library was left, kept across restarts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) struct Choices {
    pub(in crate::app) chip: Chip,
    /// Spotify's own order, not by name.
    pub(in crate::app) recent: bool,
    pub(in crate::app) by_you: bool,
    pub(in crate::app) list: bool,
}

impl Choices {
    /// The saved form: the chip, then each switch that is on.
    pub(in crate::app) fn saved(self) -> String {
        let mut saved = self.chip.name().to_lowercase();
        for (on, word) in [
            (self.recent, "recent"),
            (self.by_you, "by-you"),
            (self.list, "list"),
        ] {
            if on {
                saved.push(',');
                saved.push_str(word);
            }
        }
        saved
    }

    /// Reads [`Self::saved`]; anything unknown is left at its default.
    pub(in crate::app) fn read(saved: &str) -> Self {
        let mut choices = Self::default();
        for word in saved.split(',') {
            match word {
                "albums" => choices.chip = Chip::Albums,
                "artists" => choices.chip = Chip::Artists,
                "recent" => choices.recent = true,
                "by-you" => choices.by_you = true,
                "list" => choices.list = true,
                _ => {}
            }
        }
        choices
    }
}

/// `text` as it is searched and sorted: lower case, without accents.
pub(in crate::app) fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        let plain = match letter {
            // Accents written as marks of their own.
            '\u{300}'..='\u{36f}' => continue,
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ĥ' | 'ħ' => "h",
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ĵ' => "j",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ŵ' => "w",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'æ' => "ae",
            'œ' => "oe",
            'ß' => "ss",
            other => {
                folded.push(other);
                continue;
            }
        };
        folded.push_str(plain);
    }
    folded
}

/// One of the collections Sonder keeps itself, listed as a coloured tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Tile {
    Liked,
    Recent,
    LocalFiles,
}

impl Tile {
    pub(in crate::app) fn name(self) -> &'static str {
        match self {
            Self::Liked => "Liked Songs",
            Self::Recent => "Recently played",
            Self::LocalFiles => "Local Files",
        }
    }

    pub(in crate::app) fn route(self) -> Route {
        match self {
            Self::Liked => Route::LikedSongs,
            Self::Recent => Route::Recent,
            Self::LocalFiles => Route::LocalFiles,
        }
    }
}

/// One thing in the library.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Item {
    Tile(Tile),
    Playlist(model::Playlist),
    Album(model::Album),
    Artist(model::Artist),
}

impl Item {
    pub(in crate::app) fn name(&self) -> SharedString {
        match self {
            Self::Tile(tile) => SharedString::new_static(tile.name()),
            Self::Playlist(playlist) => playlist.name.clone(),
            Self::Album(album) => album.name.clone(),
            Self::Artist(artist) => artist.name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Entry {
    pub(in crate::app) item: Item,
    pub(in crate::app) pinned: bool,
}

/// What the library is made from.
pub(in crate::app) struct Sources<'a> {
    pub(in crate::app) playlists: &'a [model::Playlist],
    pub(in crate::app) pinned_playlists: &'a [model::Playlist],
    pub(in crate::app) saved_albums: &'a [model::Album],
    pub(in crate::app) pinned_albums: &'a [model::Album],
    pub(in crate::app) artists: &'a [model::Artist],
    /// The listener's name, for "By You".
    pub(in crate::app) me: Option<&'a str>,
    pub(in crate::app) local_files: bool,
}

/// The chosen chip's entries: pinned first in the order they are stored, then
/// Sonder's own collections, then the rest by name or in Spotify's order,
/// narrowed to the names holding `query`.
pub(in crate::app) fn arrange(sources: &Sources, choices: Choices, query: &str) -> Vec<Entry> {
    let pinned = |item| Entry { item, pinned: true };
    let plain = |item| Entry {
        item,
        pinned: false,
    };
    let mut first = Vec::new();
    let mut rest = Vec::new();
    match choices.chip {
        Chip::Playlists => {
            let mine = |playlist: &model::Playlist| {
                !choices.by_you
                    || playlist.owner == "You"
                    || sources.me.is_some_and(|me| playlist.owner == me)
            };
            let kept: HashSet<&str> = sources
                .pinned_playlists
                .iter()
                .map(|playlist| playlist.source_id.as_str())
                .collect();
            first.extend(
                sources
                    .pinned_playlists
                    .iter()
                    .map(|saved| {
                        // Spotify's latest word on it, when it still lists it.
                        sources
                            .playlists
                            .iter()
                            .find(|playlist| playlist.source_id == saved.source_id)
                            .unwrap_or(saved)
                    })
                    .filter(|playlist| mine(playlist))
                    .map(|playlist| pinned(Item::Playlist(playlist.clone()))),
            );
            if !choices.by_you {
                first.push(plain(Item::Tile(Tile::Liked)));
                first.push(plain(Item::Tile(Tile::Recent)));
                if sources.local_files {
                    first.push(plain(Item::Tile(Tile::LocalFiles)));
                }
            }
            rest.extend(
                sources
                    .playlists
                    .iter()
                    .filter(|playlist| !kept.contains(playlist.source_id.as_str()))
                    .filter(|playlist| mine(playlist))
                    .map(|playlist| plain(Item::Playlist(playlist.clone()))),
            );
        }
        Chip::Albums => {
            let kept: HashSet<&str> = sources
                .pinned_albums
                .iter()
                .map(|album| album.source_id.as_str())
                .collect();
            first.extend(
                sources
                    .pinned_albums
                    .iter()
                    .map(|album| pinned(Item::Album(album.clone()))),
            );
            rest.extend(
                sources
                    .saved_albums
                    .iter()
                    .filter(|album| !kept.contains(album.source_id.as_str()))
                    .map(|album| plain(Item::Album(album.clone()))),
            );
        }
        Chip::Artists => rest.extend(
            sources
                .artists
                .iter()
                .map(|artist| plain(Item::Artist(artist.clone()))),
        ),
    }
    if !choices.recent {
        rest.sort_by_cached_key(|entry| fold(&entry.item.name()));
    }
    first.append(&mut rest);
    let query = fold(query.trim());
    if !query.is_empty() {
        first.retain(|entry| fold(&entry.item.name()).contains(&query));
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(id: &str, name: &str, owner: &str) -> model::Playlist {
        model::Playlist {
            provider: model::Provider::Spotify,
            source_id: id.into(),
            name: name.to_owned().into(),
            owner: owner.to_owned().into(),
            track_count: 3,
            artwork_url: None,
        }
    }

    fn names(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| entry.item.name().to_string())
            .collect()
    }

    fn sources<'a>(playlists: &'a [model::Playlist], pinned: &'a [model::Playlist]) -> Sources<'a> {
        Sources {
            playlists,
            pinned_playlists: pinned,
            saved_albums: &[],
            pinned_albums: &[],
            artists: &[],
            me: Some("Sam"),
            local_files: true,
        }
    }

    #[test]
    fn pins_lead_then_the_tiles_then_the_rest_by_name_or_as_spotify_has_them() {
        let playlists = [
            playlist("1", "zebra", "Sam"),
            playlist("2", "Ábaco", "Ann"),
            playlist("3", "mango", "Ann"),
            playlist("4", "Pinned", "Sam"),
        ];
        let pinned = [playlists[3].clone()];
        let by_name = arrange(&sources(&playlists, &pinned), Choices::default(), "");
        assert_eq!(
            names(&by_name),
            [
                "Pinned",
                "Liked Songs",
                "Recently played",
                "Local Files",
                "Ábaco",
                "mango",
                "zebra"
            ]
        );
        assert!(by_name[0].pinned && !by_name[1].pinned);
        let recent = Choices {
            recent: true,
            ..Choices::default()
        };
        assert_eq!(
            names(&arrange(&sources(&playlists, &pinned), recent, ""))[4..],
            ["zebra", "Ábaco", "mango"]
        );
        let mine = Choices {
            by_you: true,
            ..Choices::default()
        };
        assert_eq!(
            names(&arrange(&sources(&playlists, &pinned), mine, "")),
            ["Pinned", "zebra"]
        );
    }

    #[test]
    fn the_field_ignores_case_and_accents() {
        let playlists = [playlist("1", "Café Ölé", "Sam")];
        let found = arrange(&sources(&playlists, &[]), Choices::default(), " cafe ole ");
        assert_eq!(names(&found), ["Café Ölé"]);
        assert!(arrange(&sources(&playlists, &[]), Choices::default(), "tea").is_empty());
        assert_eq!(fold("E\u{301}t\u{e9}"), "ete");
    }

    #[test]
    fn saved_choices_read_back_and_nonsense_is_the_default() {
        for chip in Chip::ALL {
            for bits in 0..8 {
                let choices = Choices {
                    chip,
                    recent: bits & 1 != 0,
                    by_you: bits & 2 != 0,
                    list: bits & 4 != 0,
                };
                assert_eq!(Choices::read(&choices.saved()), choices);
            }
        }
        assert_eq!(Choices::read(""), Choices::default());
        assert_eq!(Choices::read("vinyl,sideways"), Choices::default());
    }
}
