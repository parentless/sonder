use super::*;

/// The library's fallback refresh cadence. Window activation is the primary
/// trigger; this timer covers long stays in the app without a switch away.
const LIBRARY_REFRESH_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// Services that outlive any single window.
///
/// The backend survives view replacement and macOS window closure. On Windows,
/// closing the last window invokes app shutdown and releases these services.
pub(super) struct AppServices {
    /// Taken during shutdown so the worker thread stops before the process exits.
    backend: Option<Backend>,
    player: Entity<player::Player>,
    session: Entity<session::Session>,
    library: Entity<library::Library>,
    link_downloads: Entity<link_downloads::LinkDownloads>,
    voice_play: Entity<voice_play::VoicePlay>,
    image_cache: Entity<image_cache::BoundedImageCache>,
    brand_mark: Arc<gpui_kit::Image>,
    media_controls: Option<media_controls::SystemMediaControls>,
    /// Decides when Spotify is told what is playing.
    spotify_report: crate::connect_presence::Reporter,
    lastfm_config: crate::lastfm::Config,
    lastfm: Option<crate::lastfm::Scrobbler>,
    /// The window currently showing these services, if one is open.
    root: Option<gpui_kit::WeakEntity<Workspace>>,
    /// The open main and sign-in windows. Slots are cleared when gpui reports
    /// a window closed, so they are the authority on what is on screen.
    main_window: Option<gpui_kit::AnyWindowHandle>,
    mini_window: Option<gpui_kit::AnyWindowHandle>,
    onboarding_window: Option<gpui_kit::AnyWindowHandle>,
    /// The last session state the window sync acted on.
    last_connection_state: ConnectionState,
    /// Once the session has been ready, the main window is the listener's home
    /// and losing the session no longer tears it down.
    has_been_ready: bool,
    /// Whether the lyrics view was open, kept so a window opened after the
    /// last one closed comes back showing them.
    lyrics_open: bool,
    /// Drains backend events for the whole process, not just for a window.
    event_pump: Option<gpui_kit::Task<()>>,
    library_refresh: Option<gpui_kit::Task<()>>,
    lifecycle: Arc<InstanceLifecycle>,
    store: Option<Store>,
    /// Whether the first-launch intro is still owed. Set at startup until it
    /// has been played once, then cleared.
    launch_intro_pending: bool,
    /// The live preference values, so a window opened later starts from what
    /// the listener last chose rather than from what was on disk at launch.
    preferences: AppPreferences,
}

impl gpui_kit::Global for AppServices {}

impl AppServices {
    #[cfg(test)]
    pub(super) fn init_isolated(cx: &mut App, backend: Backend, preferences: AppPreferences) {
        let handle = backend.handle();
        let player =
            cx.new(|cx| player::Player::new(handle.clone(), cx.background_executor().now()));
        let session = cx.new(|_| session::Session::new(handle.clone()));
        let library = cx.new(|_| library::Library::new(handle.clone()));
        let voice_play = {
            let (player, library) = (player.clone(), library.clone());
            cx.new(|cx| {
                voice_play::VoicePlay::new(
                    crate::voice::Config::default(),
                    player,
                    library,
                    handle,
                    cx,
                )
            })
        };
        let link_downloads =
            cx.new(|cx| link_downloads::LinkDownloads::new(Default::default(), cx));
        let image_cache = image_cache::BoundedImageCache::new(cx);
        cx.set_global(Self {
            backend: Some(backend),
            player,
            session,
            library,
            link_downloads,
            voice_play,
            image_cache,
            brand_mark: Arc::new(gpui_kit::Image::from_bytes(
                gpui_kit::ImageFormat::Png,
                include_bytes!("../../assets/sonder-mark.png").to_vec(),
            )),
            media_controls: None,
            spotify_report: crate::connect_presence::Reporter::default(),
            lastfm_config: crate::lastfm::Config::default(),
            lastfm: None,
            root: None,
            main_window: None,
            mini_window: None,
            onboarding_window: None,
            last_connection_state: ConnectionState::Starting,
            has_been_ready: false,
            lyrics_open: false,
            event_pump: None,
            library_refresh: None,
            lifecycle: InstanceLifecycle::isolated(),
            store: Some(Store::in_memory().expect("in-memory settings")),
            launch_intro_pending: false,
            preferences,
        });
    }

    pub(super) fn init(
        cx: &mut App,
        lifecycle: Arc<InstanceLifecycle>,
        store: Option<Store>,
        preferences: AppPreferences,
    ) -> BackendHandle {
        // Before the backend can connect playback.
        crate::playback::set_normalisation(preferences.normalise_volume);
        crate::playback::set_output_device(
            store.as_ref().and_then(|store| store.output_device().ok()),
        );
        crate::playback::set_streaming_kbps(preferences.streaming_quality.kbps());
        crate::playback::set_engine(preferences.player);
        crate::equalizer::publish(preferences.equalizer, false);
        let (backend, events) = Backend::start();
        let handle = backend.handle();
        let player =
            cx.new(|cx| player::Player::new(handle.clone(), cx.background_executor().now()));
        player.update(cx, |player, _| {
            player.restore_shuffle(preferences.shuffle);
            player.restore_repeat(preferences.repeat);
            player.restore_volume(preferences.volume_percent);
        });
        let session = cx.new(|_| session::Session::new(handle.clone()));
        let library = cx.new(|_| library::Library::new(handle.clone()));
        let voice_config = store
            .as_ref()
            .and_then(|store| store.voice_config().ok())
            .unwrap_or_default();
        let voice_play = {
            let (player, library, handle) = (player.clone(), library.clone(), handle.clone());
            cx.new(|cx| voice_play::VoicePlay::new(voice_config, player, library, handle, cx))
        };
        let choice = store
            .as_ref()
            .and_then(|store| store.link_download_choice().ok())
            .unwrap_or_default();
        let link_downloads = cx.new(|cx| link_downloads::LinkDownloads::new(choice, cx));
        let image_cache = image_cache::BoundedImageCache::new(cx);
        let brand_mark = Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            include_bytes!("../../assets/sonder-mark.png").to_vec(),
        ));
        let player_for_media = player.clone();
        // Keep the system's now-playing panel in step with the player.
        cx.observe(&player, |player, cx| {
            let mut services = cx.remove_global::<Self>();
            if let Some(controls) = services.media_controls.as_mut() {
                controls.sync(player.read(cx));
            }
            services.publish_spotify(cx);
            services.publish_lastfm(cx);
            cx.set_global(services);
        })
        .detach();
        cx.on_app_quit(|cx| {
            Self::shutdown(cx);
            async {}
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            Self::prune_closed_windows(cx);
            if cx.windows().is_empty() {
                // Persist the final position before Windows quits, or before
                // macOS continues without a window.
                Self::player(cx).read(cx).save_position();
                Self::release_memory_when_idle(cx);
            }
        })
        .detach();
        cx.observe(&session, |_, cx| {
            let mut services = cx.remove_global::<Self>();
            services.publish_spotify(cx);
            services.publish_lastfm(cx);
            cx.set_global(services);
            windows::sync_windows(cx);
        })
        .detach();
        let media_controls = media_controls::SystemMediaControls::attach(player_for_media, cx);
        let lastfm_config = store
            .as_ref()
            .and_then(|store| store.lastfm_config().ok())
            .unwrap_or_default();
        let lastfm = if lastfm_config.enabled {
            crate::lastfm::Scrobbler::start(&lastfm_config)
                .map_err(|error| log::warn!("could not enable Last.fm: {error}"))
                .ok()
        } else {
            None
        };
        cx.set_global(Self {
            backend: Some(backend),
            player,
            session,
            library,
            link_downloads,
            voice_play,
            image_cache,
            brand_mark,
            media_controls,
            spotify_report: crate::connect_presence::Reporter::default(),
            lastfm_config,
            lastfm,
            root: None,
            main_window: None,
            mini_window: None,
            onboarding_window: None,
            last_connection_state: ConnectionState::Starting,
            has_been_ready: false,
            lyrics_open: false,
            event_pump: None,
            library_refresh: None,
            lifecycle,
            store,
            launch_intro_pending: false,
            preferences,
        });
        Self::pump(events, cx);
        Self::poll_library(cx);
        // Local Files costs nothing until a folder is added.
        let local_folders = cx
            .global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.local_folders().ok())
            .unwrap_or_default();
        if !local_folders.is_empty() {
            Self::library(cx).update(cx, |library, cx| {
                library.open_local_files(local_folders, cx)
            });
        }
        release_watch::start(cx);
        handle
    }

    pub(super) fn load_release_watch(cx: &App) -> Option<crate::storage::ReleaseWatchState> {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.release_watch().ok().flatten())
    }

    pub(super) fn save_release_watch(state: &crate::storage::ReleaseWatchState, cx: &mut App) {
        if let Some(store) = cx.global_mut::<Self>().store.as_mut()
            && let Err(error) = store.set_release_watch(state)
        {
            log::warn!("could not save the release watch: {error}");
        }
    }

    pub(super) fn load_album_review(
        album_id: &str,
        cx: &App,
    ) -> Option<crate::storage::AlbumReview> {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.album_review(album_id).ok().flatten())
    }

    pub(super) fn save_album_review(
        album_id: &str,
        review: &crate::storage::AlbumReview,
        cx: &mut App,
    ) {
        if let Some(store) = cx.global_mut::<Self>().store.as_mut()
            && let Err(error) = store.set_album_review(album_id, review)
        {
            log::warn!("could not save the album review: {error}");
        }
    }

    pub(super) fn lastfm_config(cx: &App) -> &crate::lastfm::Config {
        &cx.global::<Self>().lastfm_config
    }

    /// Saves the Last.fm settings and starts or stops the scrobbler to match.
    pub(super) fn set_lastfm_config(
        config: crate::lastfm::Config,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let mut services = cx.remove_global::<Self>();
        let result = (|| -> anyhow::Result<()> {
            let run = config.enabled && config.connected();
            let replacement = if run
                && (services.lastfm.is_none()
                    || services.lastfm_config.api_key != config.api_key
                    || services.lastfm_config.username != config.username)
            {
                Some(crate::lastfm::Scrobbler::start(&config)?)
            } else {
                None
            };
            services
                .store
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("settings storage is unavailable"))?
                .set_lastfm_config(&config)?;
            if !run {
                services.lastfm = None;
            } else if let Some(replacement) = replacement {
                services.lastfm = Some(replacement);
            }
            services.lastfm_config = config;
            services.publish_lastfm(cx);
            Ok(())
        })();
        cx.set_global(services);
        result
    }

    fn publish_lastfm(&mut self, cx: &App) {
        if let Some(lastfm) = self.lastfm.as_mut() {
            let player = self.player.read(cx);
            lastfm.sync(
                player.now_playing(),
                player.playing() && self.session.read(cx).is_ready(),
                player.position_ms(cx.background_executor().now()),
            );
        }
    }

    /// Tells Spotify what is playing, so the account's listening shows up in
    /// Discord and in Spotify's own apps.
    fn publish_spotify(&mut self, cx: &App) {
        let Some(backend) = self.backend.as_ref() else {
            return;
        };
        let player = self.player.read(cx);
        let now = cx.background_executor().now();
        let playing = player.playing() && self.session.read(cx).is_ready();
        // Switched off, nothing is playing as far as Spotify is concerned.
        let track = player
            .now_playing()
            .filter(|_| self.preferences.share_with_spotify)
            .filter(|track| !track.is_local() || self.preferences.share_local_with_spotify);
        // Wait out track switches and loading so Spotify sees one clean song
        // change instead of a burst of paused states before audio starts.
        if track.is_some() && player.transitioning() {
            return;
        }
        if let Some(report) = self.spotify_report.next(
            track,
            playing,
            player.position_ms(now),
            player.shuffle(),
            player.repeat(),
            std::time::Instant::now(),
        ) {
            backend
                .handle()
                .send(crate::backend::BackendCommand::ReportPlayback(report));
        }
    }

    pub(super) fn backend(cx: &App) -> BackendHandle {
        cx.global::<Self>()
            .backend
            .as_ref()
            .expect("services are shut down")
            .handle()
    }

    /// Playback outlives windows, so the player is owned here and shared by handle.
    pub(super) fn player(cx: &App) -> Entity<player::Player> {
        cx.global::<Self>().player.clone()
    }

    /// The signed-in account, which outlives any window showing it.
    pub(super) fn session(cx: &App) -> Entity<session::Session> {
        cx.global::<Self>().session.clone()
    }

    /// The listener's music, which outlives any window showing it.
    pub(super) fn library(cx: &App) -> Entity<library::Library> {
        cx.global::<Self>().library.clone()
    }

    /// Voice play, which listens for its shortcut for the whole process.
    pub(super) fn voice_play(cx: &App) -> Entity<voice_play::VoicePlay> {
        cx.global::<Self>().voice_play.clone()
    }

    /// Saves Voice play's settings and applies them. Nothing is saved if they
    /// cannot be applied.
    pub(super) fn set_voice_config(
        config: crate::voice::Config,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        let voice = Self::voice_play(cx);
        voice.update(cx, |voice, cx| voice.apply(config.clone(), cx))?;
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("settings storage is unavailable"))
            .and_then(|store| store.set_voice_config(&config))
    }

    /// The songs being saved from links.
    pub(super) fn link_downloads(cx: &App) -> Entity<link_downloads::LinkDownloads> {
        cx.global::<Self>().link_downloads.clone()
    }

    /// The Sonder mark, drawn by both the sidebar and the setup screen.
    pub(super) fn brand_mark(cx: &App) -> Arc<gpui_kit::Image> {
        cx.global::<Self>().brand_mark.clone()
    }

    /// Artwork is shared by every view, so the cache is not tied to one of them.
    /// Once the app has sat window-less in the tray for a while, drops the
    /// decoded artwork and lets Windows reclaim the pages. A quick peek at the
    /// tray menu never pays for the reload.
    fn release_memory_when_idle(cx: &mut App) {
        const IDLE: Duration = Duration::from_secs(30);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(IDLE).await;
            cx.update(|cx| {
                if !cx.windows().is_empty() {
                    return;
                }
                Self::image_cache(cx).update(cx, |cache, cx| cache.release_all(cx));
                crate::memory::trim_working_set();
            });
        })
        .detach();
    }

    pub(super) fn image_cache(cx: &App) -> Entity<image_cache::BoundedImageCache> {
        cx.global::<Self>().image_cache.clone()
    }

    /// Notifications that another launch of Sonder asked this instance to come
    /// to the front.
    pub(super) fn activations(cx: &App) -> async_channel::Receiver<()> {
        cx.global::<Self>().lifecycle.activation_receiver()
    }

    /// Notes whether the first-launch intro is owed (startup only).
    pub(super) fn set_launch_intro_pending(pending: bool, cx: &mut App) {
        cx.global_mut::<Self>().launch_intro_pending = pending;
    }

    /// Claims the first-launch intro: true exactly once per install. It is recorded as played before it starts, so
    /// quitting part-way never repeats it.
    pub(super) fn take_launch_intro(cx: &mut App) -> bool {
        let services = cx.global_mut::<Self>();
        if !std::mem::take(&mut services.launch_intro_pending) {
            return false;
        }
        if let Some(store) = services.store.as_mut()
            && let Err(error) = store.mark_launch_intro_done()
        {
            log::warn!("could not record the launch intro: {error:#}");
        }
        true
    }

    pub(super) fn preferences(cx: &App) -> AppPreferences {
        cx.global::<Self>().preferences
    }

    pub(super) fn set_ui_zoom(zoom: UiZoom, cx: &mut App) -> anyhow::Result<()> {
        let services = cx.global_mut::<Self>();
        services
            .store
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("settings storage is unavailable"))?
            .set_ui_zoom(zoom)?;
        services.preferences.ui_zoom = zoom;
        Ok(())
    }

    pub(super) fn set_selection_color(&mut self, color: SelectionColor) {
        self.preferences.selection_color = color;
        if let Some(store) = self.store.as_mut()
            && let Err(error) = store.set_selection_color(color)
        {
            log::error!("could not save selection color: {error}");
        }
    }

    pub(super) fn set_theme_preference(
        preference: ThemePreference,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        services.preferences.theme = preference;
        services
            .store
            .as_mut()
            .map(|store| store.set_theme_preference(preference))
    }

    pub(super) fn set_theme_style(style: ThemeStyle, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        services.preferences.theme_style = style;
        services
            .store
            .as_mut()
            .map(|store| store.set_theme_style(style))
    }

    pub(super) fn set_sidebar_collapsed(
        collapsed: bool,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        services.preferences.sidebar_collapsed = collapsed;
        services
            .store
            .as_mut()
            .map(|store| store.set_sidebar_collapsed(collapsed))
    }

    /// How Apple's library was left.
    pub(super) fn apple_library(cx: &App) -> String {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.apple_library().ok())
            .unwrap_or_default()
    }

    pub(super) fn set_apple_library(saved: &str, cx: &mut App) -> Option<anyhow::Result<()>> {
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.set_apple_library(saved))
    }

    /// Saves the folders Local Files reads.
    pub(super) fn set_local_folders(
        folders: &[std::path::PathBuf],
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.set_local_folders(folders))
    }

    pub(super) fn set_link_download_choice(
        format: &str,
        folder: Option<&std::path::Path>,
        cx: &mut App,
    ) {
        if let Some(store) = cx.global_mut::<Self>().store.as_mut()
            && let Err(error) = store.set_link_download_choice(format, folder)
        {
            log::warn!("could not save the download choice: {error:#}");
        }
    }

    pub(super) fn set_shuffle(shuffle: bool, cx: &mut App) {
        let services = cx.global_mut::<Self>();
        services.preferences.shuffle = shuffle;
        if let Some(Err(error)) = services
            .store
            .as_mut()
            .map(|store| store.set_shuffle(shuffle))
        {
            log::warn!("could not save shuffle: {error:#}");
        }
    }

    pub(super) fn set_repeat(repeat: model::Repeat, cx: &mut App) {
        let services = cx.global_mut::<Self>();
        services.preferences.repeat = repeat;
        if let Some(Err(error)) = services
            .store
            .as_mut()
            .map(|store| store.set_repeat(repeat))
        {
            log::warn!("could not save repeat: {error:#}");
        }
    }

    pub(super) fn set_volume(volume: f32, cx: &mut App) {
        let percent = (volume.clamp(0., 1.) * 100.).round() as u8;
        let services = cx.global_mut::<Self>();
        services.preferences.volume_percent = percent;
        if let Some(Err(error)) = services
            .store
            .as_mut()
            .map(|store| store.set_volume_percent(percent))
        {
            log::warn!("could not save the volume: {error:#}");
        }
    }

    /// Applies the equalizer to the sound now. Called on every move of a
    /// drag, so it touches memory only; [`Self::save_equalizer`] writes the
    /// file once the drag ends.
    pub(super) fn apply_equalizer(
        settings: crate::equalizer::Settings,
        bypass: bool,
        cx: &mut App,
    ) {
        cx.global_mut::<Self>().preferences.equalizer = settings;
        crate::equalizer::publish(settings, bypass);
    }

    pub(super) fn save_equalizer(
        settings: crate::equalizer::Settings,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.set_equalizer(settings))
    }

    /// What the settings file holds, not what is in memory: lets a test see
    /// whether a change was really written.
    #[cfg(test)]
    pub(super) fn stored_equalizer(cx: &App) -> Option<crate::equalizer::Settings> {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.preferences().ok())
            .map(|preferences| preferences.equalizer)
    }

    pub(super) fn equalizer_presets(cx: &App) -> Vec<crate::equalizer::CustomPreset> {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.equalizer_presets().ok())
            .unwrap_or_default()
    }

    pub(super) fn save_equalizer_presets(
        presets: &[crate::equalizer::CustomPreset],
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.set_equalizer_presets(presets))
    }

    pub(super) fn set_autoplay(autoplay: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        services.preferences.autoplay = autoplay;
        services
            .store
            .as_mut()
            .map(|store| store.set_autoplay(autoplay))
    }

    /// Whether Spotify is told what plays here. Turning it off marks the
    /// device idle at once.
    pub(super) fn set_share_local_with_spotify(
        share: bool,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let mut services = cx.remove_global::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_share_local_with_spotify(share));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.share_local_with_spotify = share;
            services.publish_spotify(cx);
        }
        cx.set_global(services);
        result
    }

    pub(super) fn set_share_with_spotify(share: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let mut services = cx.remove_global::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_share_with_spotify(share));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.share_with_spotify = share;
            services.publish_spotify(cx);
        }
        cx.set_global(services);
        result
    }

    pub(super) fn set_normalise_volume(
        normalise: bool,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_normalise_volume(normalise));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.normalise_volume = normalise;
            crate::playback::set_normalisation(normalise);
        }
        result
    }

    /// Remembers which player makes the sound. The backend has already
    /// switched; this keeps the choice for the next launch.
    pub(super) fn set_player(
        player: crate::playback::Engine,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        services.preferences.player = player;
        crate::playback::set_engine(player);
        services
            .store
            .as_mut()
            .map(|store| store.set_player(player))
    }

    /// Saves the choice, then adds or removes the Windows login entry. If the
    /// entry cannot be changed the saved choice is rolled back, so the switch
    /// never claims something Windows will not do.
    pub(super) fn set_launch_at_login(launch: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let store = services.store.as_mut()?;
        #[cfg(target_os = "windows")]
        if let Err(error) = crate::startup::set_enabled(launch) {
            return Some(Err(anyhow::anyhow!(error)));
        }
        let result = store.set_launch_at_login(launch);
        if result.is_ok() {
            services.preferences.launch_at_login = launch;
        } else {
            #[cfg(target_os = "windows")]
            let _ = crate::startup::set_enabled(!launch);
        }
        Some(result)
    }

    pub(super) fn set_lyrics_view(view: LyricsView, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_lyrics_view(view));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.lyrics_view = view;
        }
        result
    }

    /// The lyrics panel's width in rems, if the listener has dragged it.
    pub(super) fn lyrics_panel_width(cx: &App) -> Option<f32> {
        cx.global::<Self>()
            .store
            .as_ref()
            .and_then(|store| store.lyrics_panel_width().ok().flatten())
    }

    pub(super) fn set_lyrics_panel_width(rems: f32, cx: &mut App) -> Option<anyhow::Result<()>> {
        cx.global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.set_lyrics_panel_width(rems))
    }

    pub(super) fn set_output_device(name: String, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_output_device(&name));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            crate::playback::set_output_device(Some(name.clone()));
        }
        result
    }

    pub(super) fn set_streaming_quality(
        quality: StreamingQuality,
        cx: &mut App,
    ) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_streaming_quality(quality));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.streaming_quality = quality;
            // Read by the player the next time playback connects.
            crate::playback::set_streaming_kbps(quality.kbps());
        }
        result
    }

    pub(super) fn set_cover_gradient(on: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_cover_gradient(on));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.cover_gradient = on;
        }
        result
    }

    pub(super) fn set_striped_rows(on: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_striped_rows(on));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.striped_rows = on;
        }
        result
    }

    pub(super) fn set_striped_lists(on: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_striped_lists(on));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.striped_lists = on;
        }
        result
    }

    pub(super) fn set_keep_in_tray(keep: bool, cx: &mut App) -> Option<anyhow::Result<()>> {
        let services = cx.global_mut::<Self>();
        let result = services
            .store
            .as_mut()
            .map(|store| store.set_keep_in_tray(keep));
        if result.as_ref().is_some_and(|result| result.is_ok()) {
            services.preferences.keep_in_tray = keep;
            #[cfg(target_os = "windows")]
            super::tray_host::apply(keep, cx);
        }
        result
    }

    /// Revalidates the library on a timer, backstopping the activation
    /// trigger in the workspace. A revalidation is two head requests unless
    /// something actually changed, so the cadence is not the cost concern it
    /// was when every refresh walked the whole collection.
    fn poll_library(cx: &mut App) {
        let library = Self::library(cx);
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(LIBRARY_REFRESH_INTERVAL)
                    .await;
                // Nobody is looking while the app sits in the tray; the check
                // runs when the window comes back.
                cx.update(|cx| {
                    if !cx.windows().is_empty() {
                        library.update(cx, |library, cx| library.revalidate(cx));
                    }
                });
            }
        });
        cx.global_mut::<Self>().library_refresh = Some(task);
    }

    /// Notes which window should receive the events the services do not consume.
    pub(super) fn set_root(root: gpui_kit::WeakEntity<Workspace>, cx: &mut App) {
        cx.global_mut::<Self>().root = Some(root);
    }

    /// The main window's page, for the check that drives a real window.
    #[cfg(all(test, target_os = "windows"))]
    pub(super) fn root(cx: &App) -> Option<gpui_kit::WeakEntity<Workspace>> {
        cx.global::<Self>().root.clone()
    }

    pub(super) fn main_window(cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
        cx.global::<Self>().main_window
    }

    pub(super) fn mini_window(cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
        cx.global::<Self>().mini_window
    }

    pub(super) fn set_mini_window(handle: Option<gpui_kit::AnyWindowHandle>, cx: &mut App) {
        cx.global_mut::<Self>().mini_window = handle;
    }

    pub(super) fn onboarding_window(cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
        cx.global::<Self>().onboarding_window
    }

    pub(super) fn set_main_window(handle: Option<gpui_kit::AnyWindowHandle>, cx: &mut App) {
        cx.global_mut::<Self>().main_window = handle;
    }

    pub(super) fn set_onboarding_window(handle: Option<gpui_kit::AnyWindowHandle>, cx: &mut App) {
        cx.global_mut::<Self>().onboarding_window = handle;
    }

    pub(super) fn take_main_window(cx: &mut App) -> Option<gpui_kit::AnyWindowHandle> {
        cx.global_mut::<Self>().main_window.take()
    }

    pub(super) fn take_onboarding_window(cx: &mut App) -> Option<gpui_kit::AnyWindowHandle> {
        cx.global_mut::<Self>().onboarding_window.take()
    }

    pub(super) fn lyrics_open(cx: &App) -> bool {
        cx.global::<Self>().lyrics_open
    }

    pub(super) fn set_lyrics_open(open: bool, cx: &mut App) {
        cx.global_mut::<Self>().lyrics_open = open;
    }

    pub(super) fn has_been_ready(cx: &App) -> bool {
        cx.global::<Self>().has_been_ready
    }

    /// Records the session state, reporting whether it moved since the last
    /// call so the window sync acts on transitions only.
    pub(super) fn note_connection_state(state: ConnectionState, cx: &mut App) -> bool {
        let services = cx.global_mut::<Self>();
        if services.last_connection_state == state {
            return false;
        }
        services.last_connection_state = state;
        if state == ConnectionState::Ready {
            services.has_been_ready = true;
        }
        true
    }

    /// Drops window slots whose window gpui no longer lists as open.
    fn prune_closed_windows(cx: &mut App) {
        let open = cx.windows();
        let services = cx.global_mut::<Self>();
        if services
            .main_window
            .is_some_and(|handle| !open.contains(&handle))
        {
            services.main_window = None;
        }
        if services
            .mini_window
            .is_some_and(|handle| !open.contains(&handle))
        {
            services.mini_window = None;
        }
        if services
            .onboarding_window
            .is_some_and(|handle| !open.contains(&handle))
        {
            services.onboarding_window = None;
        }
    }

    /// Drains backend events for the process, so playback keeps advancing even
    /// when no window is open to watch it.
    fn pump(mut events: BackendEvents, cx: &mut App) {
        let task = cx.spawn(async move |cx| {
            while let Some(batch) = receive_backend_event_batch(&mut events).await {
                cx.update(|cx| Self::dispatch(batch, cx));
            }
        });
        cx.global_mut::<Self>().event_pump = Some(task);
    }

    fn dispatch(events: Vec<BackendEvent>, cx: &mut App) {
        let (player, session, library, root) = {
            let services = cx.global::<Self>();
            (
                services.player.clone(),
                services.session.clone(),
                services.library.clone(),
                services.root.clone(),
            )
        };
        let mut unhandled = Vec::new();
        for event in events {
            let Some(event) =
                player.update(cx, |player, cx| player.handle_backend_event(event, cx))
            else {
                continue;
            };
            let Some(event) =
                session.update(cx, |session, cx| session.handle_backend_event(event, cx))
            else {
                continue;
            };
            let generation = session.read(cx).generation();
            let Some(event) = library.update(cx, |library, cx| {
                library.handle_backend_event(event, generation, cx)
            }) else {
                continue;
            };
            unhandled.push(event);
        }
        if unhandled.is_empty() {
            return;
        }
        if let Some(root) = root.and_then(|root| root.upgrade()) {
            root.update(cx, |root, cx| root.handle_backend_events(unhandled, cx));
        } else {
            log::warn!(
                "dropping {} backend events with no main window open",
                unhandled.len()
            );
        }
    }

    /// Restarts the worker after a fatal failure. Handles already handed out
    /// keep working: `Backend::restart` redirects them at the new worker.
    pub(super) fn restart(cx: &mut App) {
        let handle = Self::backend(cx);
        let (backend, events) = Backend::restart(&handle);
        let session = {
            let services = cx.global_mut::<Self>();
            services.backend = Some(backend);
            services.session.clone()
        };
        session.update(cx, |session, cx| session.restarted(cx));
        Self::pump(events, cx);
    }

    /// Saves the live position and stops the worker thread. The process exits
    /// straight after `applicationWillTerminate:`, so nothing else will.
    fn shutdown(cx: &mut App) {
        cx.global_mut::<Self>().lastfm = None;
        let position_ms = Self::player(cx).read(cx).position_snapshot();
        // Stop the worker before writing, both because its shutdown drops any
        // command still queued behind it, and so it cannot write a later
        // position over this one on its way out.
        let backend = cx.global_mut::<Self>().backend.take();
        drop(backend);
        let Some(position_ms) = position_ms else {
            return;
        };
        let saved = cx
            .global_mut::<Self>()
            .store
            .as_mut()
            .map(|store| store.update_playback_position(position_ms));
        if let Some(Err(error)) = saved {
            log::error!("could not save the playback position: {error}");
        }
    }
}

/// The banner message for a preference that failed to save.
pub(super) fn preference_save_error(
    preference: &str,
    result: anyhow::Result<()>,
) -> Option<SharedString> {
    let error = result.err()?;
    Some(format!("Could not save {preference} preference: {error}").into())
}

/// Counts missing settings storage as a failed save, for a preference the
/// backend reads back from disk.
pub(super) fn require_settings_storage(result: Option<anyhow::Result<()>>) -> anyhow::Result<()> {
    result.unwrap_or_else(|| Err(anyhow::anyhow!("settings storage is unavailable")))
}
