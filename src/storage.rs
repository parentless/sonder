use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result};
use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::{
    local_files::IndexEntry,
    model::{Album, CachedLibrary, LibraryFingerprint, Playlist, QueueItem, Track},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Which look Sonder wears. Separate from [`ThemePreference`]: each look has a
/// light and a dark palette.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeStyle {
    #[default]
    Classic,
    Y2k,
    /// A dark frame round a rounded page card, with soft gradient buttons.
    New,
    /// A bright window with the library down its side.
    Apple,
    /// New without its frame: one colour, from the music, fills the window.
    NoFrame,
}

/// Spotify's three streaming bitrates. Very high is the default.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StreamingQuality {
    /// 96 kbps.
    Normal,
    /// 160 kbps.
    High,
    /// 320 kbps.
    #[default]
    VeryHigh,
}

impl StreamingQuality {
    pub const ALL: [Self; 3] = [Self::Normal, Self::High, Self::VeryHigh];

    pub fn kbps(self) -> u16 {
        match self {
            Self::Normal => 96,
            Self::High => 160,
            Self::VeryHigh => 320,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::High => "High",
            Self::VeryHigh => "Very high",
        }
    }

    pub fn from_kbps(kbps: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|quality| quality.kbps() == kbps)
    }
}

/// Selection colors use muted fills so track text stays readable in both themes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SelectionColor {
    #[default]
    Graphite,
    Blue,
    Green,
    Purple,
    Rose,
}

impl SelectionColor {
    pub const ALL: [Self; 5] = [
        Self::Graphite,
        Self::Blue,
        Self::Green,
        Self::Purple,
        Self::Rose,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::Blue => "Blue",
            Self::Green => "Green",
            Self::Purple => "Purple",
            Self::Rose => "Rose",
        }
    }

    pub fn fill(self, dark: bool) -> u32 {
        match (self, dark) {
            (Self::Graphite, true) => 0x39393D,
            (Self::Graphite, false) => 0xD8D8DD,
            (Self::Blue, true) => 0x183B56,
            (Self::Blue, false) => 0xD8ECFC,
            (Self::Green, true) => 0x253F34,
            (Self::Green, false) => 0xD5EBDD,
            (Self::Purple, true) => 0x3D3050,
            (Self::Purple, false) => 0xE8DDF3,
            (Self::Rose, true) => 0x4D3039,
            (Self::Rose, false) => 0xF2DDE3,
        }
    }
}

/// Discrete zoom levels keep the entire rem-based UI within supported layouts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiZoom(u16);

impl Default for UiZoom {
    fn default() -> Self {
        Self(100)
    }
}

impl UiZoom {
    /// Seven steps of ten, from dense to spacious.
    pub const ALL: [Self; 7] = [
        Self(70),
        Self(80),
        Self(90),
        Self(100),
        Self(110),
        Self(120),
        Self(130),
    ];
    pub fn percent(self) -> u16 {
        self.0
    }
    pub fn from_percent(percent: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|zoom| zoom.0 == percent)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppPreferences {
    pub sidebar_collapsed: bool,
    pub theme: ThemePreference,
    pub theme_style: ThemeStyle,
    pub selection_color: SelectionColor,
    pub ui_zoom: UiZoom,
    pub autoplay: bool,
    /// Shuffle stays as the listener left it when Sonder closes.
    pub shuffle: bool,
    pub repeat: crate::model::Repeat,
    /// Player volume, 0 to 100, as the listener left it.
    pub volume_percent: u8,
    /// Evens out loudness between songs. Off unless the listener turns it on.
    pub normalise_volume: bool,
    /// Tells Spotify what plays here, which is what lets Discord's Spotify
    /// connection and Spotify's own apps see it. On unless turned off.
    pub share_with_spotify: bool,
    /// Also tells Spotify about songs from Local Files. Off unless turned on,
    /// because it sends their artist, album and title to Spotify.
    pub share_local_with_spotify: bool,
    /// Closing the window keeps Sonder running from the tray (Windows).
    pub keep_in_tray: bool,
    /// Album and playlist pages wash their top in the cover's colour.
    pub cover_gradient: bool,
    /// Every other song row sits on a faint band. On unless turned off.
    pub striped_rows: bool,
    /// Whether Liked Songs, playlists and local files are striped too. Off
    /// unless turned on, and only matters while `striped_rows` is on.
    pub striped_lists: bool,
    /// Starts Sonder when the listener signs in to Windows.
    pub launch_at_login: bool,
    pub streaming_quality: StreamingQuality,
    /// Which player makes the sound. Spotify's own is for accounts Spotify
    /// won't unlock songs for in the built-in one.
    pub player: crate::playback::Engine,
    /// Shows the lyrics button in the player. Off until the listener turns it
    /// on, because lyrics come from a third-party service.
    pub lyrics_view: LyricsView,
    /// Off until the listener turns it on, so the sound is untouched.
    pub equalizer: crate::equalizer::Settings,
}

/// Where lyrics are shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LyricsView {
    /// A panel beside the page, like the queue.
    #[default]
    Panel,
    /// The whole page area.
    Page,
    /// One line above the player.
    Strip,
}

impl LyricsView {
    pub const ALL: [Self; 3] = [Self::Panel, Self::Page, Self::Strip];

    pub fn label(self) -> &'static str {
        match self {
            Self::Panel => "Side panel",
            Self::Page => "Full page",
            Self::Strip => "Subtitle strip",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Page => "page",
            Self::Strip => "strip",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.key() == key)
    }
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            sidebar_collapsed: false,
            theme: ThemePreference::default(),
            theme_style: ThemeStyle::default(),
            selection_color: SelectionColor::default(),
            ui_zoom: UiZoom::default(),
            // Autoplay is on unless the listener turned it off.
            autoplay: true,
            shuffle: false,
            repeat: crate::model::Repeat::Off,
            volume_percent: 72,
            normalise_volume: false,
            share_with_spotify: true,
            share_local_with_spotify: false,
            keep_in_tray: false,
            cover_gradient: true,
            striped_rows: true,
            striped_lists: false,
            launch_at_login: false,
            streaming_quality: StreamingQuality::default(),
            player: crate::playback::Engine::default(),
            lyrics_view: LyricsView::default(),
            equalizer: crate::equalizer::Settings::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaybackSnapshot {
    pub tracks: Vec<Track>,
    pub index: usize,
    pub position_ms: u32,
}

/// Album ids the release watch has seen. Both lists are capped by the watcher.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ReleaseWatchState {
    pub seen: Vec<String>,
    pub new: Vec<String>,
}

/// Per-track ratings (1-5, 0 for not yet rated) and comments for one album
/// review. Kept small: one JSON preference per reviewed album.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct AlbumReview {
    pub ratings: Vec<u8>,
    pub comments: Vec<String>,
}

pub struct Store {
    connection: Connection,
}

impl Store {
    pub fn open_default() -> Result<Self> {
        let project = ProjectDirs::from("dev", "twoducks", "cadence")
            .context("could not resolve the Sonder data directory")?;
        std::fs::create_dir_all(project.data_dir())
            .context("could not create the Sonder data directory")?;
        Self::open(project.data_dir().join("cadence.sqlite3"))
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open(path).context("could not open the Sonder database")?;
        connection.busy_timeout(Duration::from_secs(2))?;
        let store = Self { connection };
        store.migrate()?;
        Ok(store)
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self> {
        let connection = Connection::open_in_memory()?;
        let store = Self { connection };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        self.connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -2048;
             PRAGMA temp_store = MEMORY;",
        )?;
        let version: u32 = self
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > 9 {
            anyhow::bail!("database schema version {version} is newer than this Sonder build");
        }
        if version < 4 {
            self.migrate_to_4(version)?;
        }
        if version < 5 {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE playlists_cache (
                     position INTEGER PRIMARY KEY,
                     playlist_json TEXT NOT NULL
                 );
                 PRAGMA user_version = 5;
                 COMMIT;",
            )?;
        }
        if version == 6 {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 DROP TABLE playback_archive;
                 ALTER TABLE playback_state DROP COLUMN queue_offset;
                 PRAGMA user_version = 7;
                 COMMIT;",
            )?;
        } else if version < 7 {
            self.connection.execute_batch("PRAGMA user_version = 7;")?;
        }
        if version < 8 {
            // What the last Local Files scan found. A row without a track is
            // a file that could not be read, kept so it is not probed again
            // until it changes.
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS local_files (
                     path TEXT PRIMARY KEY,
                     modified_ms INTEGER NOT NULL,
                     size INTEGER NOT NULL,
                     sort_key TEXT NOT NULL,
                     track_json TEXT
                 );
                 PRAGMA user_version = 8;
                 COMMIT;",
            )?;
        }
        if version < 9 {
            // Pinned albums. A new database already has this from its first
            // setup; one made by an earlier version did not, and every pin
            // failed for want of the table.
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS pinned_albums (
                     provider TEXT NOT NULL,
                     source_id TEXT NOT NULL,
                     album_json TEXT NOT NULL,
                     created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                     PRIMARY KEY (provider, source_id)
                 );
                 PRAGMA user_version = 9;
                 COMMIT;",
            )?;
        }
        Ok(())
    }

    fn migrate_to_4(&self, version: u32) -> Result<()> {
        if version == 0 {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;

             CREATE TABLE IF NOT EXISTS favorites (
                 provider TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 track_json TEXT NOT NULL,
                 created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                 PRIMARY KEY (provider, source_id)
             );

             CREATE TABLE IF NOT EXISTS pinned_playlists (
                 provider TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 playlist_json TEXT NOT NULL,
                 created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                 PRIMARY KEY (provider, source_id)
             );

             CREATE TABLE IF NOT EXISTS pinned_albums (
                 provider TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 album_json TEXT NOT NULL,
                 created_at INTEGER NOT NULL DEFAULT (unixepoch()),
                 PRIMARY KEY (provider, source_id)
             );

             CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY,
                 provider TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 track_json TEXT NOT NULL,
                 played_at INTEGER NOT NULL DEFAULT (unixepoch())
             );

             CREATE TABLE IF NOT EXISTS queue (
                 position INTEGER PRIMARY KEY,
                 item_id INTEGER NOT NULL,
                 track_json TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS liked_tracks_cache (
                 position INTEGER PRIMARY KEY,
                 track_json TEXT NOT NULL,
                 refreshed_at INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS playback_state (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 tracks_json TEXT NOT NULL,
                 current_index INTEGER NOT NULL,
                 position_ms INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL DEFAULT (unixepoch())
             );

             CREATE TABLE IF NOT EXISTS preferences (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );

             PRAGMA user_version = 4;
             COMMIT;",
            )?;
        } else if version == 1 {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE liked_tracks_cache (
                     position INTEGER PRIMARY KEY,
                     track_json TEXT NOT NULL,
                      refreshed_at INTEGER NOT NULL
                  );
                   CREATE TABLE playback_state (
                      id INTEGER PRIMARY KEY CHECK (id = 1),
                      tracks_json TEXT NOT NULL,
                      current_index INTEGER NOT NULL,
                      position_ms INTEGER NOT NULL,
                      updated_at INTEGER NOT NULL DEFAULT (unixepoch())
                   );
                   CREATE TABLE preferences (
                       key TEXT PRIMARY KEY,
                       value TEXT NOT NULL
                   );
                   PRAGMA user_version = 4;
                  COMMIT;",
            )?;
        } else if version == 2 {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                  CREATE TABLE playback_state (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     tracks_json TEXT NOT NULL,
                     current_index INTEGER NOT NULL,
                     position_ms INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL DEFAULT (unixepoch())
                  );
                  CREATE TABLE preferences (
                      key TEXT PRIMARY KEY,
                      value TEXT NOT NULL
                  );
                  PRAGMA user_version = 4;
                  COMMIT;",
            )?;
        } else {
            self.connection.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE preferences (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );
                 PRAGMA user_version = 4;
                 COMMIT;",
            )?;
        }
        Ok(())
    }

    pub fn preferences(&self) -> Result<AppPreferences> {
        let sidebar_collapsed = self
            .preference("sidebar_collapsed")?
            .is_some_and(|value| value == "true");
        let theme = match self.preference("theme")?.as_deref() {
            Some("light") => ThemePreference::Light,
            Some("dark") => ThemePreference::Dark,
            _ => ThemePreference::System,
        };
        let theme_style = match self.preference("theme_style")?.as_deref() {
            Some("y2k") => ThemeStyle::Y2k,
            Some("new") => ThemeStyle::New,
            Some("apple") => ThemeStyle::Apple,
            Some("no-frame") => ThemeStyle::NoFrame,
            _ => ThemeStyle::Classic,
        };
        let autoplay = self.preference("autoplay")?.as_deref() != Some("false");
        let shuffle = self.preference("shuffle")?.as_deref() == Some("true");
        let repeat = crate::model::Repeat::from_saved(self.preference("repeat")?.as_deref());
        let volume_percent = self
            .preference("volume_percent")?
            .and_then(|value| value.parse::<u8>().ok())
            .map_or(72, |percent| percent.min(100));
        let normalise_volume = self.preference("normalise_volume")?.as_deref() == Some("true");
        let share_with_spotify = self.preference("share_with_spotify")?.as_deref() != Some("false");
        let share_local_with_spotify =
            self.preference("share_local_with_spotify")?.as_deref() == Some("true");
        let keep_in_tray = self.preference("keep_in_tray")?.as_deref() == Some("true");
        let cover_gradient = self.preference("cover_gradient")?.as_deref() != Some("false");
        let striped_rows = self.preference("striped_rows")?.as_deref() != Some("false");
        let striped_lists = self.preference("striped_lists")?.as_deref() == Some("true");
        let launch_at_login = self.preference("launch_at_login")?.as_deref() == Some("true");
        let streaming_quality = self
            .preference("streaming_quality")?
            .and_then(|value| value.parse().ok())
            .and_then(StreamingQuality::from_kbps)
            .unwrap_or_default();
        let player = match self.preference("player")?.as_deref() {
            Some("soloist") => crate::playback::Engine::Soloist,
            _ => crate::playback::Engine::BuiltIn,
        };
        let lyrics_view = self
            .preference("lyrics_view")?
            .and_then(|value| LyricsView::from_key(&value))
            .unwrap_or_default();
        let equalizer = crate::equalizer::Settings {
            enabled: self.preference("eq_enabled")?.as_deref() == Some("true"),
            // A damaged value falls back to flat rather than a half curve.
            steps: self
                .preference("eq_steps")?
                .and_then(|value| crate::equalizer::Settings::decode_steps(&value))
                .unwrap_or_default(),
        };
        let selection_color = self.preference("selection_color")?;
        let ui_zoom = self
            .preference("ui_zoom")?
            .and_then(|value| value.parse().ok())
            // Earlier versions offered 75% and 125%; keep those listeners close.
            .map(|percent: u16| match percent {
                75 => 70,
                125 => 130,
                other => other,
            })
            .and_then(UiZoom::from_percent)
            .unwrap_or_default();
        Ok(AppPreferences {
            sidebar_collapsed,
            ui_zoom,
            theme,
            theme_style,
            selection_color: SelectionColor::ALL
                .into_iter()
                .find(|color| selection_color.as_deref() == Some(color.name()))
                .unwrap_or_default(),
            autoplay,
            shuffle,
            repeat,
            volume_percent,
            normalise_volume,
            share_with_spotify,
            share_local_with_spotify,
            keep_in_tray,
            cover_gradient,
            striped_rows,
            striped_lists,
            launch_at_login,
            streaming_quality,
            player,
            lyrics_view,
            equalizer,
        })
    }

    /// Voice play's settings. Anything unreadable falls back to the default,
    /// so a damaged value never blocks the app.
    pub(crate) fn voice_config(&self) -> Result<crate::voice::Config> {
        let default = crate::voice::Config::default();
        Ok(crate::voice::Config {
            enabled: self.preference("voice_enabled")?.as_deref() == Some("true"),
            hotkey: self
                .preference("voice_hotkey")?
                .and_then(|text| crate::voice::Hotkey::decode(&text))
                .unwrap_or(default.hotkey),
            model: self
                .preference("voice_model")?
                .and_then(|key| crate::voice::Model::from_key(&key))
                .unwrap_or(default.model),
            animation: self.preference("voice_animation")?.as_deref() == Some("true"),
            require_wake_word: self.preference("voice_require_wake_word")?.as_deref()
                == Some("true"),
        })
    }

    pub(crate) fn set_voice_config(&mut self, config: &crate::voice::Config) -> Result<()> {
        anyhow::ensure!(config.hotkey.is_usable(), "choose a different shortcut");
        let transaction = self.connection.transaction()?;
        for (key, value) in [
            (
                "voice_enabled",
                if config.enabled { "true" } else { "false" },
            ),
            ("voice_hotkey", config.hotkey.encode().as_str()),
            ("voice_model", config.model.key()),
            (
                "voice_animation",
                if config.animation { "true" } else { "false" },
            ),
            (
                "voice_require_wake_word",
                if config.require_wake_word {
                    "true"
                } else {
                    "false"
                },
            ),
        ] {
            transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub(crate) fn lastfm_config(&self) -> Result<crate::lastfm::Config> {
        Ok(crate::lastfm::Config {
            enabled: self.preference("lastfm_enabled")?.as_deref() == Some("true"),
            api_key: self.preference("lastfm_api_key")?.unwrap_or_default(),
            username: self.preference("lastfm_username")?.unwrap_or_default(),
        })
    }

    pub(crate) fn set_lastfm_config(&mut self, config: &crate::lastfm::Config) -> Result<()> {
        anyhow::ensure!(
            !config.enabled
                || (config.connected() && crate::lastfm::valid_credential(&config.api_key)),
            "connect a Last.fm account first"
        );
        let transaction = self.connection.transaction()?;
        for (key, value) in [
            (
                "lastfm_enabled",
                if config.enabled { "true" } else { "false" },
            ),
            ("lastfm_api_key", config.api_key.as_str()),
            ("lastfm_username", config.username.as_str()),
        ] {
            transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn set_lyrics_view(&mut self, view: LyricsView) -> Result<()> {
        self.set_preference("lyrics_view", view.key())
    }

    pub fn set_equalizer(&mut self, settings: crate::equalizer::Settings) -> Result<()> {
        self.set_preference(
            "eq_enabled",
            if settings.enabled { "true" } else { "false" },
        )?;
        self.set_preference("eq_steps", &settings.encode_steps())
    }

    /// Curves the listener saved by name. Unreadable data is no presets.
    pub fn equalizer_presets(&self) -> Result<Vec<crate::equalizer::CustomPreset>> {
        let mut presets: Vec<crate::equalizer::CustomPreset> = self
            .preference("eq_presets")?
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_default();
        presets.truncate(crate::equalizer::MAX_CUSTOM_PRESETS);
        Ok(presets)
    }

    pub fn set_equalizer_presets(
        &mut self,
        presets: &[crate::equalizer::CustomPreset],
    ) -> Result<()> {
        self.set_preference("eq_presets", &serde_json::to_string(presets)?)
    }

    pub fn set_autoplay(&mut self, autoplay: bool) -> Result<()> {
        self.set_preference("autoplay", if autoplay { "true" } else { "false" })
    }

    pub fn set_shuffle(&mut self, shuffle: bool) -> Result<()> {
        self.set_preference("shuffle", if shuffle { "true" } else { "false" })
    }

    pub fn set_repeat(&mut self, repeat: crate::model::Repeat) -> Result<()> {
        self.set_preference("repeat", repeat.as_str())
    }

    pub fn set_volume_percent(&mut self, percent: u8) -> Result<()> {
        self.set_preference("volume_percent", &percent.min(100).to_string())
    }

    pub fn set_normalise_volume(&mut self, normalise: bool) -> Result<()> {
        self.set_preference("normalise_volume", if normalise { "true" } else { "false" })
    }

    pub fn set_share_local_with_spotify(&mut self, share: bool) -> Result<()> {
        self.set_preference(
            "share_local_with_spotify",
            if share { "true" } else { "false" },
        )
    }

    pub fn set_share_with_spotify(&mut self, share: bool) -> Result<()> {
        self.set_preference("share_with_spotify", if share { "true" } else { "false" })
    }

    pub fn set_keep_in_tray(&mut self, keep: bool) -> Result<()> {
        self.set_preference("keep_in_tray", if keep { "true" } else { "false" })
    }

    pub fn set_cover_gradient(&mut self, on: bool) -> Result<()> {
        self.set_preference("cover_gradient", if on { "true" } else { "false" })
    }

    pub fn set_striped_rows(&mut self, on: bool) -> Result<()> {
        self.set_preference("striped_rows", if on { "true" } else { "false" })
    }

    pub fn set_striped_lists(&mut self, on: bool) -> Result<()> {
        self.set_preference("striped_lists", if on { "true" } else { "false" })
    }

    /// How the Apple theme's library was left: its chip, sort, "By You" and
    /// grid or list. Empty until the listener changes one.
    pub fn apple_library(&self) -> Result<String> {
        Ok(self.preference("apple_library")?.unwrap_or_default())
    }

    pub fn set_apple_library(&mut self, saved: &str) -> Result<()> {
        self.set_preference("apple_library", saved)
    }

    /// Name of the chosen audio output; empty follows the system default.
    pub fn output_device(&self) -> Result<String> {
        Ok(self.preference("output_device")?.unwrap_or_default())
    }

    pub fn set_output_device(&mut self, name: &str) -> Result<()> {
        self.set_preference("output_device", name)
    }

    /// How wide the listener dragged the lyrics panel, in rems; `None` until
    /// they have.
    pub fn lyrics_panel_width(&self) -> Result<Option<f32>> {
        Ok(self
            .preference("lyrics_panel_width")?
            .and_then(|value| value.parse().ok()))
    }

    pub fn set_lyrics_panel_width(&mut self, rems: f32) -> Result<()> {
        self.set_preference("lyrics_panel_width", &rems.to_string())
    }

    pub fn set_streaming_quality(&mut self, quality: StreamingQuality) -> Result<()> {
        self.set_preference("streaming_quality", &quality.kbps().to_string())
    }

    pub fn set_player(&mut self, player: crate::playback::Engine) -> Result<()> {
        self.set_preference(
            "player",
            match player {
                crate::playback::Engine::BuiltIn => "built-in",
                crate::playback::Engine::Soloist => "soloist",
            },
        )
    }

    pub fn set_launch_at_login(&mut self, launch: bool) -> Result<()> {
        self.set_preference("launch_at_login", if launch { "true" } else { "false" })
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) -> Result<()> {
        self.set_preference(
            "sidebar_collapsed",
            if collapsed { "true" } else { "false" },
        )
    }

    pub fn set_ui_zoom(&mut self, zoom: UiZoom) -> Result<()> {
        self.set_preference("ui_zoom", &zoom.percent().to_string())
    }

    pub fn set_selection_color(&mut self, color: SelectionColor) -> Result<()> {
        self.set_preference("selection_color", color.name())
    }

    pub fn set_theme_preference(&mut self, theme: ThemePreference) -> Result<()> {
        let value = match theme {
            ThemePreference::System => "system",
            ThemePreference::Light => "light",
            ThemePreference::Dark => "dark",
        };
        self.set_preference("theme", value)
    }

    pub fn set_theme_style(&mut self, style: ThemeStyle) -> Result<()> {
        let value = match style {
            ThemeStyle::Classic => "classic",
            ThemeStyle::Y2k => "y2k",
            ThemeStyle::New => "new",
            ThemeStyle::Apple => "apple",
            ThemeStyle::NoFrame => "no-frame",
        };
        self.set_preference("theme_style", value)
    }

    /// Whether the launch intro is still owed: until it has been played once,
    /// for everyone, whether they are new or had used Sonder before it existed.
    pub(crate) fn launch_intro_pending(&self) -> Result<bool> {
        Ok(self.preference(LAUNCH_INTRO_KEY)?.is_none())
    }

    /// Records that the intro has played, so it never plays again.
    pub(crate) fn mark_launch_intro_done(&mut self) -> Result<()> {
        self.set_preference(LAUNCH_INTRO_KEY, "played")
    }

    pub fn spotify_client_id(&self) -> Result<Option<String>> {
        Ok(self
            .preference("spotify_client_id")?
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()))
    }

    pub fn set_spotify_client_id(&mut self, client_id: &str) -> Result<()> {
        self.set_preference("spotify_client_id", client_id.trim())
    }

    pub fn configure_spotify(&mut self, client_id: &str) -> Result<()> {
        let transaction = self.connection.transaction()?;
        for (key, value) in [
            ("spotify_client_id", client_id.trim()),
            ("spotify_oauth_credentials_invalidated", "true"),
            ("spotify_playback_credentials_invalidated", "true"),
        ] {
            transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn remove_spotify_client_id(&mut self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM preferences WHERE key = ?1",
            params!["spotify_client_id"],
        )?;
        Ok(())
    }

    pub fn reset_spotify_configuration(&mut self) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM preferences WHERE key = ?1",
            params!["spotify_client_id"],
        )?;
        for key in [
            "spotify_oauth_credentials_invalidated",
            "spotify_playback_credentials_invalidated",
        ] {
            transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, 'true')
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn spotify_oauth_credentials_invalidated(&self) -> Result<bool> {
        Ok(self
            .preference("spotify_oauth_credentials_invalidated")?
            .is_some_and(|value| value == "true"))
    }

    pub fn set_spotify_oauth_credentials_invalidated(&mut self, invalidated: bool) -> Result<()> {
        self.set_preference(
            "spotify_oauth_credentials_invalidated",
            if invalidated { "true" } else { "false" },
        )
    }

    pub fn spotify_playback_credentials_invalidated(&self) -> Result<bool> {
        Ok(self
            .preference("spotify_playback_credentials_invalidated")?
            .is_some_and(|value| value == "true"))
    }

    pub fn set_spotify_playback_credentials_invalidated(
        &mut self,
        invalidated: bool,
    ) -> Result<()> {
        self.set_preference(
            "spotify_playback_credentials_invalidated",
            if invalidated { "true" } else { "false" },
        )
    }

    /// Which releases Home has already shown, and which are still new to the
    /// listener. `None` means the watch has never run, so the first pass should
    /// only learn what exists.
    pub fn release_watch(&self) -> Result<Option<ReleaseWatchState>> {
        Ok(self
            .preference("release_watch")?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn set_release_watch(&mut self, state: &ReleaseWatchState) -> Result<()> {
        self.set_preference("release_watch", &serde_json::to_string(state)?)
    }

    pub fn album_review(&self, album_id: &str) -> Result<Option<AlbumReview>> {
        Ok(self
            .preference(&format!("album_review:{album_id}"))?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn set_album_review(&mut self, album_id: &str, review: &AlbumReview) -> Result<()> {
        self.set_preference(
            &format!("album_review:{album_id}"),
            &serde_json::to_string(review)?,
        )
    }

    /// The folders Local Files reads, in the order they were added.
    pub fn local_folders(&self) -> Result<Vec<PathBuf>> {
        Ok(self
            .preference("local_folders")?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn set_local_folders(&mut self, folders: &[PathBuf]) -> Result<()> {
        self.set_preference("local_folders", &serde_json::to_string(folders)?)
    }

    /// The format and folder last chosen for saving a link, if any.
    pub fn link_download_choice(&self) -> Result<(Option<String>, Option<PathBuf>)> {
        Ok((
            self.preference("link_download_format")?,
            self.preference("link_download_folder")?.map(PathBuf::from),
        ))
    }

    pub fn set_link_download_choice(&mut self, format: &str, folder: Option<&Path>) -> Result<()> {
        self.set_preference("link_download_format", format)?;
        if let Some(folder) = folder {
            self.set_preference("link_download_folder", &folder.to_string_lossy())?;
        }
        Ok(())
    }

    /// The saved Local Files index, in display order.
    pub fn local_index(&self) -> Result<Vec<IndexEntry>> {
        let mut statement = self.connection.prepare(
            "SELECT path, modified_ms, size, sort_key, track_json
             FROM local_files ORDER BY sort_key",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut entries = Vec::new();
        for row in rows {
            let (path, modified_ms, size, sort_key, track_json) = row?;
            entries.push(IndexEntry {
                path,
                modified_ms,
                size: u64::try_from(size).unwrap_or_default(),
                sort_key,
                // A row an older or newer build cannot parse is rescanned.
                track: track_json.and_then(|json| serde_json::from_str(&json).ok()),
            });
        }
        Ok(entries)
    }

    /// Replaces the saved index with a new scan's result.
    pub fn replace_local_index(&mut self, entries: &[IndexEntry]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM local_files", [])?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO local_files (path, modified_ms, size, sort_key, track_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for entry in entries {
                let track_json = entry
                    .track
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                insert.execute(params![
                    entry.path,
                    entry.modified_ms,
                    i64::try_from(entry.size).unwrap_or(i64::MAX),
                    entry.sort_key,
                    track_json
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    fn preference(&self, key: &str) -> Result<Option<String>> {
        let mut statement = self
            .connection
            .prepare("SELECT value FROM preferences WHERE key = ?1")?;
        let mut rows = statement.query(params![key])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    fn set_preference(&mut self, key: &str, value: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn set_favorite(&mut self, track: &Track, favorite: bool) -> Result<()> {
        if favorite {
            self.connection.execute(
                "INSERT INTO favorites (provider, source_id, track_json)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (provider, source_id) DO UPDATE SET track_json = excluded.track_json",
                params![
                    track.provider.as_str(),
                    track.source_id,
                    serde_json::to_string(track)?
                ],
            )?;
        } else {
            self.connection.execute(
                "DELETE FROM favorites WHERE provider = ?1 AND source_id = ?2",
                params![track.provider.as_str(), track.source_id],
            )?;
        }
        Ok(())
    }

    pub fn favorites(&self) -> Result<Vec<Track>> {
        let mut statement = self
            .connection
            .prepare("SELECT track_json FROM favorites ORDER BY created_at DESC")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn set_playlist_pinned(&mut self, playlist: &Playlist, pinned: bool) -> Result<()> {
        if pinned {
            self.connection.execute(
                "INSERT INTO pinned_playlists (provider, source_id, playlist_json)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (provider, source_id) DO UPDATE SET playlist_json = excluded.playlist_json",
                params![
                    playlist.provider.as_str(),
                    playlist.source_id,
                    serde_json::to_string(playlist)?
                ],
            )?;
        } else {
            self.connection.execute(
                "DELETE FROM pinned_playlists WHERE provider = ?1 AND source_id = ?2",
                params![playlist.provider.as_str(), playlist.source_id],
            )?;
        }
        Ok(())
    }

    pub fn pinned_playlists(&self) -> Result<Vec<Playlist>> {
        let mut statement = self
            .connection
            .prepare("SELECT playlist_json FROM pinned_playlists ORDER BY created_at DESC")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn set_album_pinned(&mut self, album: &Album, pinned: bool) -> Result<()> {
        if pinned {
            self.connection.execute(
                "INSERT INTO pinned_albums (provider, source_id, album_json)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (provider, source_id) DO UPDATE SET album_json = excluded.album_json",
                params![
                    album.provider.as_str(),
                    album.source_id,
                    serde_json::to_string(album)?
                ],
            )?;
        } else {
            self.connection.execute(
                "DELETE FROM pinned_albums WHERE provider = ?1 AND source_id = ?2",
                params![album.provider.as_str(), album.source_id],
            )?;
        }
        Ok(())
    }

    /// Newest pin first.
    pub fn pinned_albums(&self) -> Result<Vec<Album>> {
        let mut statement = self
            .connection
            .prepare("SELECT album_json FROM pinned_albums ORDER BY created_at DESC, rowid DESC")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn add_history(&mut self, track: &Track) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO history (provider, source_id, track_json) VALUES (?1, ?2, ?3)",
            params![
                track.provider.as_str(),
                track.source_id,
                serde_json::to_string(track)?
            ],
        )?;
        transaction.execute(
            "DELETE FROM history
             WHERE provider = ?1 AND source_id = ?2 AND id <> last_insert_rowid()",
            params![track.provider.as_str(), track.source_id],
        )?;
        transaction.execute(
            "DELETE FROM history
             WHERE id NOT IN (SELECT id FROM history ORDER BY played_at DESC, id DESC LIMIT 500)",
            [],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn recent_tracks(&self, limit: usize) -> Result<Vec<Track>> {
        let mut statement = self.connection.prepare(
            "SELECT track_json
             FROM (
                 SELECT track_json, played_at, id,
                        ROW_NUMBER() OVER (
                            PARTITION BY provider, source_id
                            ORDER BY played_at DESC, id DESC
                        ) AS recency
                 FROM history
             )
             WHERE recency = 1
             ORDER BY played_at DESC, id DESC
             LIMIT ?1",
        )?;
        let limit = i64::try_from(limit).context("history limit exceeds SQLite range")?;
        let rows = statement.query_map([limit], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn replace_queue(&mut self, queue: &[QueueItem]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM queue", [])?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT INTO queue (position, item_id, track_json) VALUES (?1, ?2, ?3)",
            )?;
            for (position, item) in queue.iter().enumerate() {
                let position =
                    i64::try_from(position).context("queue position exceeds SQLite range")?;
                insert.execute(params![
                    position,
                    item.id,
                    serde_json::to_string(&item.track)?
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn queue(&self) -> Result<Vec<QueueItem>> {
        let mut statement = self
            .connection
            .prepare("SELECT item_id, track_json FROM queue ORDER BY position")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (id, json) = row?;
            Ok(QueueItem {
                id,
                track: serde_json::from_str(&json)?,
            })
        })
        .collect()
    }

    pub(crate) fn playback_playlist_cursor(&self) -> Result<Option<(Playlist, u32)>> {
        self.preference("playback_playlist_cursor")?
            .map(|value| serde_json::from_str(&value).context("invalid playlist playback cursor"))
            .transpose()
            .map(Option::flatten)
    }

    /// Save the queue and its unloaded continuation in one transaction. Restarting
    /// the app must not silently turn a large playlist into its first fifteen songs.
    pub(crate) fn set_playlist_playback_state(
        &self,
        tracks: &[Track],
        index: usize,
        position_ms: u32,
        cursor: &Option<(Playlist, u32)>,
    ) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        self.set_playback_state(tracks, index, position_ms)?;
        transaction.execute("INSERT INTO preferences (key, value) VALUES ('playback_playlist_cursor', ?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [serde_json::to_string(cursor)?])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn set_playback_state(
        &self,
        tracks: &[Track],
        index: usize,
        position_ms: u32,
    ) -> Result<()> {
        anyhow::ensure!(
            tracks.get(index).is_some(),
            "playback index is out of bounds"
        );
        self.connection.execute(
            "INSERT INTO playback_state (id, tracks_json, current_index, position_ms, updated_at)
             VALUES (1, ?1, ?2, ?3, unixepoch())
             ON CONFLICT (id) DO UPDATE SET
                 tracks_json = excluded.tracks_json,
                 current_index = excluded.current_index,
                 position_ms = excluded.position_ms,
                 updated_at = excluded.updated_at",
            params![
                serde_json::to_string(tracks)?,
                i64::try_from(index)?,
                i64::from(position_ms)
            ],
        )?;
        self.write_playback_index(index)?;
        self.write_playback_position(position_ms)
    }

    /// The current index is kept apart from the stored queue too, so moving to
    /// the next song rewrites two small rows instead of the whole queue.
    fn write_playback_index(&self, index: usize) -> Result<()> {
        self.connection.execute(
            "INSERT INTO preferences (key, value) VALUES ('playback_index', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [index.to_string()],
        )?;
        Ok(())
    }

    /// Moves to another song of the stored queue, without rewriting it.
    pub(crate) fn set_playback_index(
        &self,
        index: usize,
        cursor: &Option<(Playlist, u32)>,
    ) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        self.write_playback_index(index)?;
        self.write_playback_position(0)?;
        transaction.execute("INSERT INTO preferences (key, value) VALUES ('playback_playlist_cursor', ?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [serde_json::to_string(cursor)?])?;
        transaction.commit()?;
        Ok(())
    }

    /// The position lives in its own small row. Saving it every few seconds
    /// would otherwise rewrite the whole stored queue each time.
    fn write_playback_position(&self, position_ms: u32) -> Result<()> {
        self.connection.execute(
            "INSERT INTO preferences (key, value) VALUES ('playback_position_ms', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [position_ms.to_string()],
        )?;
        Ok(())
    }

    pub fn update_playback_position(&self, position_ms: u32) -> Result<()> {
        self.write_playback_position(position_ms)
    }

    pub fn playback_state(&self) -> Result<Option<PlaybackSnapshot>> {
        let state = self.connection.query_row(
            "SELECT tracks_json, current_index, position_ms FROM playback_state WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        );
        let (tracks_json, index, position_ms) = match state {
            Ok(state) => state,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let position_ms = self
            .preference("playback_position_ms")?
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(position_ms);
        let index = self
            .preference("playback_index")?
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(index);
        let tracks: Vec<Track> = serde_json::from_str(&tracks_json)?;
        let index = usize::try_from(index).context("stored playback index is invalid")?;
        anyhow::ensure!(
            tracks.get(index).is_some(),
            "stored playback index is out of bounds"
        );
        Ok(Some(PlaybackSnapshot {
            tracks,
            index,
            position_ms: u32::try_from(position_ms)
                .context("stored playback position is invalid")?,
        }))
    }

    pub fn clear_playback_state(&self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM preferences WHERE key = 'playback_playlist_cursor'",
            [],
        )?;
        self.connection.execute(
            "DELETE FROM preferences WHERE key IN ('playback_position_ms', 'playback_index')",
            [],
        )?;
        self.connection.execute("DELETE FROM playback_state", [])?;
        Ok(())
    }

    /// Replaces the cached library in one transaction, so the fingerprint can
    /// never describe contents other than the ones on disk.
    pub fn replace_library_cache(
        &mut self,
        tracks: &[Track],
        playlists: &[Playlist],
        fingerprint: Option<&LibraryFingerprint>,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM liked_tracks_cache", [])?;
        let mut insert_track = transaction.prepare_cached(
            "INSERT INTO liked_tracks_cache (position, track_json, refreshed_at)
             VALUES (?1, ?2, unixepoch())",
        )?;
        for (position, track) in tracks
            .iter()
            .filter(|track| track.is_displayable())
            .enumerate()
        {
            let position =
                i64::try_from(position).context("liked-track position exceeds SQLite range")?;
            insert_track.execute(params![position, serde_json::to_string(track)?])?;
        }
        drop(insert_track);
        transaction.execute("DELETE FROM playlists_cache", [])?;
        let mut insert_playlist = transaction.prepare_cached(
            "INSERT INTO playlists_cache (position, playlist_json) VALUES (?1, ?2)",
        )?;
        for (position, playlist) in playlists.iter().enumerate() {
            let position =
                i64::try_from(position).context("playlist position exceeds SQLite range")?;
            insert_playlist.execute(params![position, serde_json::to_string(playlist)?])?;
        }
        drop(insert_playlist);
        match fingerprint {
            Some(fingerprint) => transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![LIBRARY_FINGERPRINT_KEY, serde_json::to_string(fingerprint)?],
            )?,
            None => transaction.execute(
                "DELETE FROM preferences WHERE key = ?1",
                params![LIBRARY_FINGERPRINT_KEY],
            )?,
        };
        transaction.commit()?;
        Ok(())
    }

    /// Update only the affected cached row. Negative positions prepend without
    /// rewriting or renumbering the rest of the library.
    pub fn set_cached_track_liked(
        &mut self,
        track: &Track,
        liked: bool,
        fingerprint: Option<&LibraryFingerprint>,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM liked_tracks_cache WHERE json_extract(track_json, '$.provider') = ?1 AND json_extract(track_json, '$.source_id') = ?2",
            params![track.provider.as_str(), track.source_id],
        )?;
        if liked {
            transaction.execute(
                "INSERT INTO liked_tracks_cache (position, track_json, refreshed_at) SELECT COALESCE(MIN(position), 0) - 1, ?1, unixepoch() FROM liked_tracks_cache",
                params![serde_json::to_string(track)?],
            )?;
        }
        match fingerprint {
            Some(fingerprint) => transaction.execute(
                "INSERT INTO preferences (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![LIBRARY_FINGERPRINT_KEY, serde_json::to_string(fingerprint)?],
            )?,
            None => transaction.execute(
                "DELETE FROM preferences WHERE key = ?1",
                params![LIBRARY_FINGERPRINT_KEY],
            )?,
        };
        transaction.commit()?;
        Ok(())
    }

    pub fn clear_library_cache(&mut self) -> Result<()> {
        self.connection.execute(
            "DELETE FROM preferences WHERE key = 'new_releases_cache' OR key LIKE 'cache:%'",
            [],
        )?;
        self.replace_library_cache(&[], &[], None)
    }

    /// Takes one playlist out of the saved library and fixes the fingerprint to
    /// match, so the next start still finds the cache current. Everything else
    /// saved (liked songs, Home, profile) stays.
    pub fn forget_playlist(&mut self, source_id: &str) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let rows: Vec<(i64, String)> = {
            let mut statement = transaction
                .prepare("SELECT position, playlist_json FROM playlists_cache ORDER BY position")?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        let mut removed = false;
        for (position, json) in rows {
            let matches = serde_json::from_str::<Playlist>(&json)
                .is_ok_and(|playlist| playlist.source_id == source_id);
            if matches {
                transaction.execute(
                    "DELETE FROM playlists_cache WHERE position = ?1",
                    params![position],
                )?;
                removed = true;
            }
        }
        if removed {
            let fingerprint: Option<LibraryFingerprint> = transaction
                .query_row(
                    "SELECT value FROM preferences WHERE key = ?1",
                    params![LIBRARY_FINGERPRINT_KEY],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .and_then(|json| serde_json::from_str(&json).ok());
            if let Some(mut fingerprint) = fingerprint {
                fingerprint
                    .playlist_head
                    .retain(|(id, _, _)| id != source_id);
                fingerprint.playlist_total = fingerprint.playlist_total.saturating_sub(1);
                transaction.execute(
                    "INSERT INTO preferences (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![
                        LIBRARY_FINGERPRINT_KEY,
                        serde_json::to_string(&fingerprint)?
                    ],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// A saved answer from Spotify (or another service) and when it was saved
    /// (Unix seconds). Used so a launch can reuse yesterday's top items rather
    /// than ask again. Everything under `cache:` goes with the library cache.
    pub fn cached_json(&self, key: &str) -> Result<Option<(u64, String)>> {
        Ok(self.preference(&format!("cache:{key}"))?.and_then(|text| {
            let (saved_at, json) = text.split_once('\n')?;
            Some((saved_at.parse().ok()?, json.to_owned()))
        }))
    }

    pub fn set_cached_json(&mut self, key: &str, json: &str) -> Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        self.set_preference(&format!("cache:{key}"), &format!("{now}\n{json}"))
    }

    /// The last "new from your top artists" answer and when it was fetched (Unix
    /// seconds). It spares Spotify the dozen-request sweep on every launch.
    pub fn new_releases_cache(&self) -> Result<Option<(u64, Vec<crate::model::Album>)>> {
        Ok(self
            .preference("new_releases_cache")?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn set_new_releases_cache(&mut self, albums: &[crate::model::Album]) -> Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        self.set_preference(
            "new_releases_cache",
            &serde_json::to_string(&(now, albums))?,
        )
    }

    /// A fingerprint this build cannot read is dropped rather than failing the
    /// whole read: the contents still paint, and the next probe walks in full.
    pub fn cached_library(&self) -> Result<CachedLibrary> {
        let fingerprint = self
            .preference(LIBRARY_FINGERPRINT_KEY)?
            .and_then(|json| serde_json::from_str(&json).ok());
        Ok(CachedLibrary {
            liked_tracks: self.liked_tracks()?,
            playlists: self.cached_playlists()?,
            fingerprint,
        })
    }

    pub fn liked_tracks(&self) -> Result<Vec<Track>> {
        let mut statement = self
            .connection
            .prepare("SELECT track_json FROM liked_tracks_cache ORDER BY position")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?))
            .filter(|track: &Result<Track>| track.as_ref().is_ok_and(Track::is_displayable))
            .collect()
    }

    fn cached_playlists(&self) -> Result<Vec<Playlist>> {
        let mut statement = self
            .connection
            .prepare("SELECT playlist_json FROM playlists_cache ORDER BY position")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }
}

const LIBRARY_FINGERPRINT_KEY: &str = "library_fingerprint";
/// 0.8.45 used "launch_intro" and marked every existing install done without
/// showing it; a new key gives those installs their one play.
const LAUNCH_INTRO_KEY: &str = "launch_intro_played";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui_kit::SharedString;

    use super::{AppPreferences, IndexEntry, Store, ThemePreference};
    use crate::model::{Album, LibraryFingerprint, Playlist, Provider, QueueItem, Track};

    fn track(id: &str) -> Track {
        Track {
            provider: Provider::Spotify,
            source_id: id.to_owned(),
            spotify_uri: Some(format!("spotify:track:{id}")),
            isrc: None,
            title: format!("Track {id}").into(),
            artist: "Artist".into(),
            artists: Vec::new(),
            album: "Album".into(),
            album_ref: None,
            duration_ms: 180_000,
            artwork_url: None,
        }
    }

    #[test]
    fn favorites_can_be_added_and_removed() {
        let mut store = Store::in_memory().unwrap();
        let track = track("one");

        store.set_favorite(&track, true).unwrap();
        assert_eq!(store.favorites().unwrap(), vec![track.clone()]);

        store.set_favorite(&track, false).unwrap();
        assert!(store.favorites().unwrap().is_empty());
    }

    #[test]
    fn lastfm_configuration_requires_a_connection_and_persists() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(
            store.lastfm_config().unwrap(),
            crate::lastfm::Config::default()
        );
        let key = "0123456789abcdef0123456789abcdef".to_owned();
        let unconnected = crate::lastfm::Config {
            enabled: true,
            api_key: key.clone(),
            username: String::new(),
        };
        assert!(store.set_lastfm_config(&unconnected).is_err());
        assert!(!store.lastfm_config().unwrap().enabled);
        let connected = crate::lastfm::Config {
            enabled: true,
            api_key: key,
            username: "listener".into(),
        };
        store.set_lastfm_config(&connected).unwrap();
        assert_eq!(store.lastfm_config().unwrap(), connected);
    }

    #[test]
    fn voice_play_is_off_by_default_and_its_settings_persist() {
        let mut store = Store::open(":memory:").unwrap();
        assert_eq!(
            store.voice_config().unwrap(),
            crate::voice::Config::default()
        );
        assert!(!store.voice_config().unwrap().enabled);
        assert!(!store.voice_config().unwrap().require_wake_word);
        let config = crate::voice::Config {
            enabled: true,
            hotkey: crate::voice::Hotkey::from_keys(true, false, true, false, "f9").unwrap(),
            model: crate::voice::Model::ParakeetUnified,
            animation: true,
            require_wake_word: true,
        };
        store.set_voice_config(&config).unwrap();
        assert_eq!(store.voice_config().unwrap(), config);
        // A shortcut that would take over typing is refused, and nothing changes.
        let unusable = crate::voice::Config {
            hotkey: crate::voice::Hotkey {
                ctrl: false,
                alt: false,
                shift: false,
                win: false,
                key: "a".into(),
            },
            ..config.clone()
        };
        assert!(store.set_voice_config(&unusable).is_err());
        assert_eq!(store.voice_config().unwrap(), config);
        // Damaged saved values fall back instead of failing.
        store.set_preference("voice_hotkey", "nonsense").unwrap();
        store.set_preference("voice_model", "huge").unwrap();
        let repaired = store.voice_config().unwrap();
        assert_eq!(repaired.hotkey, crate::voice::Hotkey::default());
        assert_eq!(repaired.model, crate::voice::Config::default().model);
    }

    #[test]
    fn playlist_cursor_is_saved_with_queue_and_cleared_for_other_contexts() {
        let mut store = Store::in_memory().unwrap();
        let tracks = vec![track("one"), track("two")];
        let playlist = crate::model::Playlist {
            provider: crate::model::Provider::Spotify,
            source_id: "playlist".into(),
            name: "Playlist".into(),
            owner: "Owner".into(),
            track_count: 4000,
            artwork_url: None,
        };
        let cursor = Some((playlist, 15));
        store
            .set_playlist_playback_state(&tracks, 0, 123, &cursor)
            .unwrap();
        assert_eq!(store.playback_playlist_cursor().unwrap(), cursor);
        assert_eq!(store.playback_state().unwrap().unwrap().tracks, tracks);
        store
            .set_playlist_playback_state(&tracks, 1, 0, &None)
            .unwrap();
        assert_eq!(store.playback_playlist_cursor().unwrap(), None);
        for color in super::SelectionColor::ALL {
            store.set_selection_color(color).unwrap();
            assert_eq!(store.preferences().unwrap().selection_color, color);
        }
        store.clear_playback_state().unwrap();
        assert_eq!(store.playback_playlist_cursor().unwrap(), None);
    }

    #[test]
    fn zoom_preferences_are_bounded_and_persist_with_safe_defaults() {
        let mut store = Store::in_memory().unwrap();
        for zoom in super::UiZoom::ALL {
            store.set_ui_zoom(zoom).unwrap();
            assert_eq!(store.preferences().unwrap().ui_zoom, zoom);
        }
        for invalid in ["0", "5000", "-25", "NaN", "101"] {
            store.set_preference("ui_zoom", invalid).unwrap();
            assert_eq!(store.preferences().unwrap().ui_zoom.percent(), 100);
        }
    }

    #[test]
    fn new_releases_cache_round_trips_and_clears_with_the_library() {
        let mut store = Store::in_memory().unwrap();
        assert!(store.new_releases_cache().unwrap().is_none());
        let album = crate::model::Album {
            provider: crate::model::Provider::Spotify,
            source_id: "a".into(),
            spotify_uri: None,
            name: "A".into(),
            artists: Vec::new(),
            release_date: Some("2026-11-01".into()),
            artwork_url: None,
            track_count: None,
        };
        store
            .set_new_releases_cache(std::slice::from_ref(&album))
            .unwrap();
        let (fetched_at, albums) = store.new_releases_cache().unwrap().unwrap();
        assert!(fetched_at > 0);
        assert_eq!(albums, [album]);
        store.clear_library_cache().unwrap();
        assert!(store.new_releases_cache().unwrap().is_none());
    }

    #[test]
    fn saved_answers_round_trip_and_clear_with_the_library_cache() {
        let mut store = Store::in_memory().unwrap();
        assert!(store.cached_json("home").unwrap().is_none());
        store.set_cached_json("home", "{\"a\":1}").unwrap();
        let (saved_at, json) = store.cached_json("home").unwrap().unwrap();
        assert!(saved_at > 0);
        assert_eq!(json, "{\"a\":1}");
        store.clear_library_cache().unwrap();
        assert!(store.cached_json("home").unwrap().is_none());
    }

    #[test]
    fn album_reviews_round_trip_per_album() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(store.album_review("a").unwrap(), None);
        let review = super::AlbumReview {
            ratings: vec![4, 5, 0],
            comments: vec![String::new(), "peak".into(), String::new()],
        };
        store.set_album_review("a", &review).unwrap();
        assert_eq!(store.album_review("a").unwrap(), Some(review));
        assert_eq!(store.album_review("b").unwrap(), None);
    }

    #[test]
    fn the_launch_intro_is_owed_to_everyone_until_it_has_played_once() {
        // A new install, and an install that already holds settings (an
        // update), both owe it; once played it never comes back.
        let mut fresh = Store::in_memory().unwrap();
        assert!(fresh.launch_intro_pending().unwrap());
        let mut existing = Store::in_memory().unwrap();
        existing.set_sidebar_collapsed(true).unwrap();
        // The marker 0.8.45 left on installs that never saw it does not count.
        existing.set_preference("launch_intro", "done").unwrap();
        for store in [&mut fresh, &mut existing] {
            assert!(store.launch_intro_pending().unwrap());
            store.mark_launch_intro_done().unwrap();
            assert!(!store.launch_intro_pending().unwrap());
        }
    }

    #[test]
    fn a_new_install_and_an_unknown_theme_style_are_classic() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(
            store.preferences().unwrap().theme_style,
            super::ThemeStyle::Classic
        );
        store.set_preference("theme_style", "vaporwave").unwrap();
        assert_eq!(
            store.preferences().unwrap().theme_style,
            super::ThemeStyle::Classic
        );
    }

    #[test]
    fn the_theme_style_survives_a_reload() {
        let directory =
            std::env::temp_dir().join(format!("sonder-theme-style-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.db");
        let _ = std::fs::remove_file(&path);
        for style in [
            super::ThemeStyle::Y2k,
            super::ThemeStyle::New,
            super::ThemeStyle::Apple,
            super::ThemeStyle::NoFrame,
            super::ThemeStyle::Classic,
        ] {
            Store::open(&path).unwrap().set_theme_style(style).unwrap();
            assert_eq!(
                Store::open(&path)
                    .unwrap()
                    .preferences()
                    .unwrap()
                    .theme_style,
                style
            );
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn preferences_round_trip() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(store.preferences().unwrap(), AppPreferences::default());

        store.set_sidebar_collapsed(true).unwrap();
        store.set_theme_preference(ThemePreference::Dark).unwrap();
        store.set_autoplay(false).unwrap();
        store.set_shuffle(true).unwrap();
        store.set_repeat(crate::model::Repeat::One).unwrap();
        store.set_volume_percent(35).unwrap();
        let eq = crate::equalizer::Settings {
            enabled: true,
            steps: [12, -3, 0, 7, -24],
        };
        store.set_equalizer(eq).unwrap();
        store.set_normalise_volume(true).unwrap();
        store.set_share_with_spotify(false).unwrap();
        store.set_share_local_with_spotify(true).unwrap();
        store.set_keep_in_tray(true).unwrap();
        store.set_cover_gradient(false).unwrap();
        store.set_striped_rows(false).unwrap();
        store.set_striped_lists(true).unwrap();
        store.set_launch_at_login(true).unwrap();
        store
            .set_streaming_quality(super::StreamingQuality::High)
            .unwrap();
        store.set_lyrics_view(super::LyricsView::Strip).unwrap();
        store.set_player(crate::playback::Engine::Soloist).unwrap();
        assert_eq!(
            store.preferences().unwrap(),
            AppPreferences {
                sidebar_collapsed: true,
                theme: ThemePreference::Dark,
                theme_style: super::ThemeStyle::Classic,
                selection_color: super::SelectionColor::default(),
                ui_zoom: super::UiZoom::default(),
                autoplay: false,
                shuffle: true,
                repeat: crate::model::Repeat::One,
                volume_percent: 35,
                normalise_volume: true,
                share_with_spotify: false,
                share_local_with_spotify: true,
                keep_in_tray: true,
                cover_gradient: false,
                striped_rows: false,
                striped_lists: true,
                launch_at_login: true,
                streaming_quality: super::StreamingQuality::High,
                player: crate::playback::Engine::Soloist,
                lyrics_view: super::LyricsView::Strip,
                equalizer: eq,
            }
        );
        // Going back to the built-in player is remembered too, and anything
        // unreadable means the built-in one.
        store.set_player(crate::playback::Engine::BuiltIn).unwrap();
        assert_eq!(
            store.preferences().unwrap().player,
            crate::playback::Engine::BuiltIn
        );
        store.set_preference("player", "something-else").unwrap();
        assert_eq!(
            store.preferences().unwrap().player,
            crate::playback::Engine::BuiltIn
        );
    }

    #[test]
    fn the_equalizer_is_off_and_flat_until_set_and_damage_means_flat() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(
            store.preferences().unwrap().equalizer,
            crate::equalizer::Settings::default()
        );
        store.set_preference("eq_enabled", "true").unwrap();
        store.set_preference("eq_steps", "1,2,three,4,5").unwrap();
        let read = store.preferences().unwrap().equalizer;
        assert!(read.enabled);
        assert!(read.is_flat());
    }

    #[test]
    fn saved_equalizer_curves_round_trip_and_are_capped() {
        let mut store = Store::in_memory().unwrap();
        assert!(store.equalizer_presets().unwrap().is_empty());
        let presets: Vec<_> = (0..crate::equalizer::MAX_CUSTOM_PRESETS + 3)
            .map(|index| crate::equalizer::CustomPreset {
                name: format!("Mine {index}"),
                steps: [index as i8, 0, -1, 2, 0],
            })
            .collect();
        store.set_equalizer_presets(&presets).unwrap();
        let read = store.equalizer_presets().unwrap();
        assert_eq!(read.len(), crate::equalizer::MAX_CUSTOM_PRESETS);
        assert_eq!(read[0], presets[0]);
        store.set_preference("eq_presets", "not json").unwrap();
        assert!(store.equalizer_presets().unwrap().is_empty());
    }

    #[test]
    fn the_lyrics_panel_width_is_kept_once_dragged() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(store.lyrics_panel_width().unwrap(), None);
        store.set_lyrics_panel_width(31.5).unwrap();
        assert_eq!(store.lyrics_panel_width().unwrap(), Some(31.5));
    }

    #[test]
    fn the_output_device_is_kept_and_defaults_to_the_system_one() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(store.output_device().unwrap(), "");
        store.set_output_device("Headphones").unwrap();
        assert_eq!(store.output_device().unwrap(), "Headphones");
        store.set_output_device("").unwrap();
        assert_eq!(store.output_device().unwrap(), "");
    }

    #[test]
    fn streaming_quality_defaults_to_very_high_and_ignores_unknown_values() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(
            store.preferences().unwrap().streaming_quality,
            super::StreamingQuality::VeryHigh
        );
        for quality in super::StreamingQuality::ALL {
            store.set_streaming_quality(quality).unwrap();
            assert_eq!(store.preferences().unwrap().streaming_quality, quality);
        }
        store.set_preference("streaming_quality", "128").unwrap();
        assert_eq!(
            store.preferences().unwrap().streaming_quality,
            super::StreamingQuality::VeryHigh
        );
    }

    #[test]
    fn invalid_preferences_use_safe_defaults() {
        let mut store = Store::in_memory().unwrap();
        store
            .set_preference("sidebar_collapsed", "sometimes")
            .unwrap();
        store.set_preference("theme", "midnight").unwrap();

        assert_eq!(store.preferences().unwrap(), AppPreferences::default());
    }

    #[test]
    fn spotify_client_id_round_trips_and_can_be_removed() {
        let mut store = Store::in_memory().unwrap();

        assert_eq!(store.spotify_client_id().unwrap(), None);
        store
            .set_spotify_client_id(" 0123456789abcdef0123456789abcdef ")
            .unwrap();
        assert_eq!(
            store.spotify_client_id().unwrap().as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );

        store.remove_spotify_client_id().unwrap();
        assert_eq!(store.spotify_client_id().unwrap(), None);
    }

    #[test]
    fn blank_spotify_client_id_is_not_configured() {
        let mut store = Store::in_memory().unwrap();

        store.set_spotify_client_id("   ").unwrap();

        assert_eq!(store.spotify_client_id().unwrap(), None);
    }

    #[test]
    fn spotify_configuration_and_credential_invalidation_round_trip() {
        let mut store = Store::in_memory().unwrap();

        store
            .configure_spotify("0123456789abcdef0123456789abcdef")
            .unwrap();
        assert_eq!(
            store.spotify_client_id().unwrap().as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert!(store.spotify_oauth_credentials_invalidated().unwrap());
        assert!(store.spotify_playback_credentials_invalidated().unwrap());

        store
            .set_spotify_oauth_credentials_invalidated(false)
            .unwrap();
        store
            .set_spotify_playback_credentials_invalidated(false)
            .unwrap();
        assert!(!store.spotify_oauth_credentials_invalidated().unwrap());
        assert!(!store.spotify_playback_credentials_invalidated().unwrap());

        store.reset_spotify_configuration().unwrap();
        assert_eq!(store.spotify_client_id().unwrap(), None);
        assert!(store.spotify_oauth_credentials_invalidated().unwrap());
        assert!(store.spotify_playback_credentials_invalidated().unwrap());
    }

    #[test]
    fn queue_order_and_duplicates_are_persisted() {
        let mut store = Store::in_memory().unwrap();
        let queue = vec![
            QueueItem {
                id: 10,
                track: track("one"),
            },
            QueueItem {
                id: 11,
                track: track("two"),
            },
            QueueItem {
                id: 12,
                track: track("one"),
            },
        ];

        store.replace_queue(&queue).unwrap();
        assert_eq!(store.queue().unwrap(), queue);
    }

    #[test]
    fn playback_state_round_trips_and_clears() {
        let store = Store::in_memory().unwrap();
        let tracks = vec![track("one"), track("two")];

        store.set_playback_state(&tracks, 1, 42_000).unwrap();
        let state = store.playback_state().unwrap().unwrap();
        assert_eq!(state.tracks, tracks);
        assert_eq!(state.index, 1);
        assert_eq!(state.position_ms, 42_000);

        store.update_playback_position(45_000).unwrap();
        assert_eq!(store.playback_state().unwrap().unwrap().position_ms, 45_000);

        // Skipping within the stored queue saves only the index.
        store.set_playback_index(0, &None).unwrap();
        let state = store.playback_state().unwrap().unwrap();
        assert_eq!((state.index, state.position_ms), (0, 0));
        assert_eq!(state.tracks, tracks);
        // A new queue replaces both again.
        store.set_playback_state(&tracks, 1, 7).unwrap();
        let state = store.playback_state().unwrap().unwrap();
        assert_eq!((state.index, state.position_ms), (1, 7));

        store.clear_playback_state().unwrap();
        assert!(store.playback_state().unwrap().is_none());
    }

    #[test]
    fn migration_removes_old_queue_archive_and_preserves_saved_playback() {
        for version in [5, 6] {
            let store = Store::in_memory().unwrap();
            store.set_playback_state(&[track("saved")], 0, 123).unwrap();
            if version == 6 {
                store.connection.execute_batch(
                    "ALTER TABLE playback_state ADD COLUMN queue_offset INTEGER NOT NULL DEFAULT 0;
                     CREATE TABLE playback_archive (position INTEGER PRIMARY KEY, source_id TEXT NOT NULL, track_json TEXT NOT NULL);
                     CREATE INDEX playback_archive_source ON playback_archive(source_id);
                     INSERT INTO playback_archive VALUES (0, 'old', '{}');
                     UPDATE playback_state SET queue_offset = 100;",
                ).unwrap();
            }
            store
                .connection
                .pragma_update(None, "user_version", version)
                .unwrap();
            store.migrate().unwrap();
            let state = store.playback_state().unwrap().unwrap();
            assert_eq!(state.tracks, vec![track("saved")]);
            assert_eq!(state.index, 0);
            assert_eq!(state.position_ms, 123);
            assert_eq!(store.connection.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('playback_archive', 'playback_archive_source')", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
            store.set_playback_state(&[track("next")], 0, 456).unwrap();
            assert_eq!(
                store.playback_state().unwrap().unwrap().tracks,
                vec![track("next")]
            );
        }
    }

    #[test]
    fn local_files_keep_their_folders_and_index_in_display_order() {
        let mut store = Store::in_memory().unwrap();
        assert!(store.local_folders().unwrap().is_empty());
        let folders = vec![PathBuf::from("C:/Music"), PathBuf::from("D:/Rips")];
        store.set_local_folders(&folders).unwrap();
        assert_eq!(store.local_folders().unwrap(), folders);

        let entry = |path: &str, sort_key: &str, track: Option<Track>| IndexEntry {
            path: path.into(),
            modified_ms: 1_700_000_000_000,
            size: 4096,
            sort_key: sort_key.into(),
            track,
        };
        let mut local = track("C:/Music/b.mp3");
        local.provider = crate::model::Provider::Local;
        let entries = vec![
            entry("C:/Music/b.mp3", "b", Some(local)),
            entry("C:/Music/a.mp3", "a", None),
        ];
        store.replace_local_index(&entries).unwrap();
        let saved = store.local_index().unwrap();
        assert_eq!(saved, vec![entries[1].clone(), entries[0].clone()]);

        store.replace_local_index(&entries[..1]).unwrap();
        assert_eq!(store.local_index().unwrap(), entries[..1]);
    }

    #[test]
    fn a_like_persists_the_updated_fingerprint_with_the_cache_edit() {
        let mut store = Store::in_memory().unwrap();
        let fingerprint = LibraryFingerprint {
            liked_head: vec!["three".into(), "one".into()],
            liked_total: 3,
            playlist_head: Vec::new(),
            playlist_total: 0,
        };
        store
            .replace_library_cache(&[track("one")], &[], None)
            .unwrap();
        store
            .set_cached_track_liked(&track("three"), true, Some(&fingerprint))
            .unwrap();
        assert_eq!(
            store.cached_library().unwrap().fingerprint,
            Some(fingerprint)
        );
        store
            .set_cached_track_liked(&track("one"), false, None)
            .unwrap();
        assert_eq!(store.cached_library().unwrap().fingerprint, None);
    }

    #[test]
    fn spotify_like_cache_writes_prepend_deduplicate_and_preserve_other_state() {
        let mut store = Store::in_memory().unwrap();
        store
            .replace_library_cache(&[track("one"), track("two")], &[], None)
            .unwrap();
        store.set_favorite(&track("one"), true).unwrap();
        store
            .set_cached_track_liked(&track("three"), true, None)
            .unwrap();
        store
            .set_cached_track_liked(&track("three"), true, None)
            .unwrap();
        assert_eq!(
            store.liked_tracks().unwrap(),
            vec![track("three"), track("one"), track("two")]
        );
        store
            .set_cached_track_liked(&track("one"), false, None)
            .unwrap();
        assert_eq!(
            store.liked_tracks().unwrap(),
            vec![track("three"), track("two")]
        );
        assert_eq!(store.favorites().unwrap(), vec![track("one")]);
        assert!(store.cached_library().unwrap().fingerprint.is_none());
    }

    #[test]
    fn liked_track_cache_replaces_the_previous_snapshot() {
        let mut store = Store::in_memory().unwrap();
        store
            .replace_library_cache(&[track("one"), track("two")], &[], None)
            .unwrap();
        assert_eq!(
            store
                .liked_tracks()
                .unwrap()
                .into_iter()
                .map(|track| track.source_id)
                .collect::<Vec<_>>(),
            ["one", "two"]
        );

        store
            .replace_library_cache(&[track("three")], &[], None)
            .unwrap();
        assert_eq!(store.liked_tracks().unwrap(), vec![track("three")]);
    }

    #[test]
    fn library_cache_keeps_playlists_and_fingerprint_beside_liked_tracks() {
        let mut store = Store::in_memory().unwrap();
        let playlist = Playlist {
            provider: Provider::Spotify,
            source_id: "list".to_owned(),
            name: "Road".into(),
            owner: "me".into(),
            track_count: 3,
            artwork_url: None,
        };
        let fingerprint = LibraryFingerprint {
            liked_head: vec!["one".to_owned()],
            liked_total: 1,
            playlist_head: vec![("list".to_owned(), "Road".to_owned(), "snap".to_owned())],
            playlist_total: 1,
        };

        store
            .replace_library_cache(
                &[track("one")],
                std::slice::from_ref(&playlist),
                Some(&fingerprint),
            )
            .unwrap();
        let cached = store.cached_library().unwrap();
        assert_eq!(cached.liked_tracks, vec![track("one")]);
        assert_eq!(cached.playlists, vec![playlist]);
        assert_eq!(cached.fingerprint, Some(fingerprint));

        store.clear_library_cache().unwrap();
        let cleared = store.cached_library().unwrap();
        assert!(cleared.is_empty());
        assert_eq!(cleared.fingerprint, None);
    }

    #[test]
    fn deleting_a_playlist_leaves_the_rest_of_the_saved_library_alone() {
        let mut store = Store::in_memory().unwrap();
        let playlist = |id: &str| Playlist {
            provider: Provider::Spotify,
            source_id: id.to_owned(),
            name: id.into(),
            owner: "me".into(),
            track_count: 1,
            artwork_url: None,
        };
        let fingerprint = LibraryFingerprint {
            liked_head: vec!["one".to_owned()],
            liked_total: 1,
            playlist_head: vec![
                ("a".to_owned(), "a".to_owned(), "1".to_owned()),
                ("b".to_owned(), "b".to_owned(), "2".to_owned()),
            ],
            playlist_total: 2,
        };
        store
            .replace_library_cache(
                &[track("one")],
                &[playlist("a"), playlist("b")],
                Some(&fingerprint),
            )
            .unwrap();
        store.set_cached_json("home-mixes", "{}").unwrap();

        store.forget_playlist("a").unwrap();

        let cached = store.cached_library().unwrap();
        assert_eq!(cached.liked_tracks, vec![track("one")]);
        assert_eq!(cached.playlists, vec![playlist("b")]);
        let fingerprint = cached.fingerprint.unwrap();
        assert_eq!(fingerprint.playlist_total, 1);
        assert_eq!(fingerprint.playlist_head.len(), 1);
        assert!(store.cached_json("home-mixes").unwrap().is_some());
    }

    #[test]
    fn liked_track_cache_ignores_incomplete_tracks() {
        let mut store = Store::in_memory().unwrap();
        let mut incomplete = track("missing");
        incomplete.title = SharedString::default();
        incomplete.artist = SharedString::default();
        incomplete.duration_ms = 0;

        store
            .replace_library_cache(&[track("one"), incomplete.clone()], &[], None)
            .unwrap();
        assert_eq!(store.liked_tracks().unwrap(), vec![track("one")]);

        store
            .connection
            .execute(
                "INSERT INTO liked_tracks_cache (position, track_json, refreshed_at)
                 VALUES (1, ?1, unixepoch())",
                [serde_json::to_string(&incomplete).unwrap()],
            )
            .unwrap();
        assert_eq!(store.liked_tracks().unwrap(), vec![track("one")]);
    }

    #[test]
    fn recent_tracks_are_newest_first() {
        let mut store = Store::in_memory().unwrap();
        store.add_history(&track("one")).unwrap();
        store.add_history(&track("two")).unwrap();
        store.add_history(&track("one")).unwrap();

        let recent = store.recent_tracks(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].source_id, "one");
        assert_eq!(recent[1].source_id, "two");
    }

    #[test]
    fn playlists_can_be_pinned_and_unpinned() {
        let mut store = Store::in_memory().unwrap();
        let playlist = Playlist {
            provider: Provider::Spotify,
            source_id: "focus".to_owned(),
            name: "Focus".into(),
            owner: "Owner".into(),
            track_count: 10,
            artwork_url: None,
        };

        store.set_playlist_pinned(&playlist, true).unwrap();
        assert_eq!(store.pinned_playlists().unwrap(), vec![playlist.clone()]);

        store.set_playlist_pinned(&playlist, false).unwrap();
        assert!(store.pinned_playlists().unwrap().is_empty());
    }

    #[test]
    fn albums_can_be_pinned_and_unpinned_newest_first() {
        let mut store = Store::in_memory().unwrap();
        let album = |id: &str| Album {
            provider: Provider::Spotify,
            source_id: id.to_owned(),
            spotify_uri: Some(format!("spotify:album:{id}")),
            name: id.into(),
            artists: Vec::new(),
            release_date: Some("2020".to_owned()),
            artwork_url: None,
            track_count: Some(9),
        };

        store.set_album_pinned(&album("first"), true).unwrap();
        store.set_album_pinned(&album("second"), true).unwrap();
        // Pinning again refreshes the saved copy without duplicating it.
        store.set_album_pinned(&album("first"), true).unwrap();
        let pinned = store.pinned_albums().unwrap();
        assert_eq!(pinned.len(), 2);
        assert_eq!(pinned[0], album("second"));

        store.set_album_pinned(&album("second"), false).unwrap();
        assert_eq!(store.pinned_albums().unwrap(), vec![album("first")]);
    }

    #[test]
    fn a_database_from_before_pinned_albums_gets_the_table_so_pins_work() {
        // What an install from before 0.8.102 has: no table, at version 8.
        let mut store = Store::in_memory().unwrap();
        store
            .connection
            .execute_batch("DROP TABLE pinned_albums;")
            .unwrap();
        store
            .connection
            .pragma_update(None, "user_version", 8)
            .unwrap();
        assert!(store.pinned_albums().is_err());
        store.migrate().unwrap();
        let album = Album {
            provider: Provider::Spotify,
            source_id: "kept".into(),
            spotify_uri: None,
            name: "Kept".into(),
            artists: Vec::new(),
            release_date: None,
            artwork_url: None,
            track_count: None,
        };
        store.set_album_pinned(&album, true).unwrap();
        assert_eq!(store.pinned_albums().unwrap(), vec![album]);
        // Running it again changes nothing.
        store.migrate().unwrap();
        assert_eq!(store.pinned_albums().unwrap().len(), 1);
    }
}
