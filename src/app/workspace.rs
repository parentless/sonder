use super::*;
use gpui_kit::base::ElementExt as _;

use chrome::ToolbarEvent;

mod apple_shell;
mod no_frame_shell;
use router::Router;

/// The window's root: it owns where the listener is, composes the views around
/// the current page, and carries the failures and notices that outlive any one
/// of them. Everything it shows is a view entity of its own.
pub(super) struct Workspace {
    pub(super) router: Router,
    pub(super) last_error: Option<SharedString>,
    pub(super) action_notice: Option<SharedString>,
    pub(super) radio_request_id: u64,
    pub(super) pending_radio_request: Option<u64>,
    /// A playlist being saved; one at a time.
    pub(super) player: Entity<player::Player>,
    pub(super) session: Entity<session::Session>,
    pub(super) library: Entity<library::Library>,
    pub(super) liked_songs: Entity<library_pages::LibraryTracksPage>,
    pub(super) home: Entity<home::HomePage>,
    pub(super) recent: Entity<library_pages::LibraryTracksPage>,
    pub(super) local_files: Entity<library_pages::LibraryTracksPage>,
    pub(super) playlists: Entity<library_pages::PlaylistsPage>,
    pub(super) search: Entity<catalog::SearchPage>,
    pub(super) playlist: Entity<catalog::PlaylistPage>,
    pub(super) artist: Entity<catalog::ArtistPage>,
    pub(super) album: Entity<catalog::AlbumPage>,
    pub(super) settings: Entity<settings::Settings>,
    pub(super) whats_new: Entity<whats_new::WhatsNewPage>,
    pub(super) profile: Entity<profile::ProfilePage>,
    pub(super) sidebar: Entity<sidebar::Sidebar>,
    pub(super) sheet: y2k::SheetState,
    pub(super) toolbar: Entity<chrome::Toolbar>,
    /// Where the listener has been, for Apple's arrows.
    pub(super) history: apple::history::History,
    /// Set while an arrow is taking the listener somewhere.
    walking_history: bool,
    /// Apple's header colour, gliding between covers.
    tint: apple::TintFade,
    /// No frame's window colour, crossing over from page to page.
    window_colour: no_frame::WindowColour,
    pub(super) player_bar: Entity<player_bar::PlayerBar>,
    pub(super) queue_drawer: Entity<player_bar::QueueDrawer>,
    pub(super) lyrics: Entity<lyrics_view::LyricsPane>,
    pub(super) focus_handle: FocusHandle,
    /// The first-launch intro, while it plays over the window.
    pub(super) intro: Option<Entity<launch_intro::LaunchIntro>>,
    /// Who made a song, while that dialog is open.
    pub(super) credits: Option<CreditsOpen>,
    /// Counts openings of the credits, so each plays its own entrance.
    pub(super) credits_opened: u32,
    /// Setting up Spotify's own player, while that dialog is open.
    pub(super) soloist_setup: Option<SoloistSetupOpen>,
    /// The new-playlist dialog, while it is open, and a count of openings so
    /// each plays its own entrance.
    pub(super) create_playlist: Option<CreatePlaylistOpen>,
    pub(super) create_playlist_opened: u32,
    /// The delete-playlist confirmation, while it is open, and its count.
    pub(super) delete_playlist: Option<DeletePlaylistOpen>,
    pub(super) delete_playlist_opened: u32,
    /// Whether Apple's row lies over a picture, as last drawn.
    pub(super) apple_photo_ink: bool,
    wheel_scroll: Rc<std::cell::RefCell<smooth_scroll::WheelScroll>>,
    wheel_route: Option<Route>,
    _subscriptions: Vec<Subscription>,
}

/// The open Soloist setup and the subscription that follows it.
pub(super) struct SoloistSetupOpen {
    pub(super) dialog: Entity<soloist_setup::SoloistSetup>,
    pub(super) _subscription: Subscription,
}

/// The open new-playlist dialog and the subscription that follows it.
pub(super) struct CreatePlaylistOpen {
    pub(super) dialog: Entity<create_playlist_dialog::CreatePlaylistDialog>,
    pub(super) _subscription: Subscription,
}

/// The open delete-playlist confirmation and the subscription that follows it.
pub(super) struct DeletePlaylistOpen {
    pub(super) dialog: Entity<delete_playlist_dialog::DeletePlaylistDialog>,
    pub(super) _subscription: Subscription,
}

/// The open credits dialog and the subscription that closes it.
pub(super) struct CreditsOpen {
    pub(super) dialog: Entity<credits_dialog::CreditsDialog>,
    pub(super) _subscription: Subscription,
}

impl Workspace {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let preferences = services::AppServices::preferences(cx);
        let focus_handle = cx.focus_handle();
        appearance::Appearance::attach(window, cx);
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            this.update_system_appearance(window, cx);
        });
        // Coming back to the app is when staleness gets noticed. The check
        // costs two head requests behind the staleness window and the
        // rate-limit gate, so it is safe to run on every activation.
        let activation_subscription = cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                services::AppServices::library(cx).update(cx, |library, cx| library.revalidate(cx));
            }
        });
        let mut subscriptions = vec![appearance_subscription, activation_subscription];
        window.focus(&focus_handle, cx);
        let player = services::AppServices::player(cx);
        subscriptions.push(cx.subscribe(
            &player,
            |this, _, _: &player::PlaybackUnavailable, cx| {
                this.last_error = Some(SharedString::new_static(BACKEND_UNAVAILABLE));
                cx.notify();
            },
        ));
        let session = services::AppServices::session(cx);
        subscriptions.push(cx.subscribe_in(
            &session,
            window,
            |this, _, event: &session::SessionEvent, window, cx| {
                this.handle_session_event(event, window, cx)
            },
        ));
        let library = services::AppServices::library(cx);
        subscriptions.push(
            cx.subscribe(&library, |this, _, _: &library::LibraryLoaded, cx| {
                // Startup has finished its main work; the update check may begin.
                updater::startup_settled(cx);
                this.last_error = None;
                cx.notify();
            }),
        );
        subscriptions.push(cx.subscribe(
            &library,
            |this, _, notice: &library::LibraryNotice, cx| {
                this.action_notice = Some(notice.0.clone());
                cx.notify();
            },
        ));
        let backend = services::AppServices::backend(cx);
        let library_page = |section, cx: &mut Context<Self>| {
            cx.new(|cx| library_pages::LibraryTracksPage::new(section, cx))
        };
        let liked_songs = library_page(LibrarySection::LikedSongs, cx);
        let recent = library_page(LibrarySection::Recent, cx);
        let local_files = cx.new(|cx| {
            library_pages::LibraryTracksPage::new(LibrarySection::LocalFiles, cx).with_search(
                "Search in Local Files",
                window,
                cx,
            )
        });
        let playlists = cx.new(library_pages::PlaylistsPage::new);
        let home = cx.new(|cx| home::HomePage::new(backend.clone(), cx));
        let profile = cx.new(|cx| profile::ProfilePage::new(backend.clone(), cx));
        let search = cx.new(|cx| catalog::SearchPage::new(backend.clone(), cx));
        let playlist = cx.new(|cx| catalog::PlaylistPage::new(backend.clone(), cx));
        let artist = cx.new(|cx| catalog::ArtistPage::new(backend.clone(), cx));
        let album = cx.new(|cx| catalog::AlbumPage::new(backend.clone(), cx));
        subscriptions.extend([
            cx.subscribe(&liked_songs, Workspace::handle_page_event),
            cx.subscribe(&home, Workspace::handle_page_event),
            cx.subscribe(&profile, Workspace::handle_page_event),
            cx.subscribe(&recent, Workspace::handle_page_event),
            cx.subscribe(&local_files, Workspace::handle_page_event),
            cx.subscribe(&playlists, Workspace::handle_page_event),
            cx.subscribe(&search, Workspace::handle_page_event),
            cx.subscribe(&playlist, Workspace::handle_page_event),
            cx.subscribe(&artist, Workspace::handle_page_event),
            cx.subscribe(&album, Workspace::handle_page_event),
        ]);
        if let Some(status) = updater::status(cx) {
            subscriptions.push(cx.observe(&status, |this, status, cx| {
                let check = status.read(cx).check.clone();
                this.sidebar
                    .update(cx, |sidebar, cx| sidebar.observe_update(&check, cx));
            }));
        }
        let whats_new = cx.new(|_| whats_new::WhatsNewPage::new());
        let settings = cx.new(|cx| settings::Settings::new(window, cx));
        subscriptions.push(cx.subscribe_in(
            &settings,
            window,
            |this, _, event: &settings::SettingsEvent, window, cx| match event {
                settings::SettingsEvent::RequestAppChange => this.request_spotify_app_change(cx),
                settings::SettingsEvent::OpenWhatsNew => this.open_whats_new(cx),
                settings::SettingsEvent::SetTheme(preference) => {
                    this.set_theme_preference(*preference, window, cx)
                }
                settings::SettingsEvent::SetThemeStyle(style) => {
                    this.set_theme_style(*style, window, cx)
                }
                settings::SettingsEvent::SetZoom(zoom) => {
                    if let Err(error) = appearance::Appearance::set_ui_zoom(*zoom, cx) {
                        this.last_error = Some(format!("Could not save UI zoom: {error}").into());
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetAutoplay(autoplay) => {
                    // The backend reads this preference from disk, so a
                    // failed save means the toggle would lie about what
                    // playback will actually do.
                    let result = services::AppServices::set_autoplay(*autoplay, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("autoplay", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetShareWithSpotify(share) => {
                    let result = services::AppServices::set_share_with_spotify(*share, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) =
                        services::preference_save_error("sharing with Spotify", result)
                    {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetShareLocalWithSpotify(share) => {
                    let result = services::AppServices::set_share_local_with_spotify(*share, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) =
                        services::preference_save_error("sharing Local Files with Spotify", result)
                    {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetNormaliseVolume(normalise) => {
                    let result = services::AppServices::set_normalise_volume(*normalise, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) =
                        services::preference_save_error("volume normalization", result)
                    {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SaveEqualizer(equalizer) => {
                    let result = services::AppServices::save_equalizer(*equalizer, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("equalizer", result) {
                        this.last_error = Some(error);
                        cx.notify();
                    }
                }
                settings::SettingsEvent::SaveEqualizerPresets(presets) => {
                    let result = services::AppServices::save_equalizer_presets(presets, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) =
                        services::preference_save_error("equalizer presets", result)
                    {
                        this.last_error = Some(error);
                        cx.notify();
                    }
                }
                settings::SettingsEvent::SetPlayer(player) => {
                    this.choose_player(*player, cx);
                }
                settings::SettingsEvent::SetOutputDevice(name) => {
                    this.set_output_device(name.clone(), cx)
                }
                settings::SettingsEvent::SetStreamingQuality(quality) => {
                    let result = services::AppServices::set_streaming_quality(*quality, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) =
                        services::preference_save_error("streaming quality", result)
                    {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetLyricsView(view) => {
                    let result = services::AppServices::set_lyrics_view(*view, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("lyrics view", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetCoverGradient(on) => {
                    let result = services::AppServices::set_cover_gradient(*on, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("cover gradient", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetStripedLists(on) => {
                    let result = services::AppServices::set_striped_lists(*on, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("striped lists", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetStripedRows(on) => {
                    let result = services::AppServices::set_striped_rows(*on, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("striped rows", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetKeepInTray(keep) => {
                    let result = services::AppServices::set_keep_in_tray(*keep, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("tray setting", result) {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetLaunchAtLogin(launch) => {
                    let result = services::AppServices::set_launch_at_login(*launch, cx);
                    let result = services::require_settings_storage(result);
                    if let Some(error) = services::preference_save_error("startup setting", result)
                    {
                        this.last_error = Some(error);
                    }
                    cx.notify();
                }
                settings::SettingsEvent::SetLastfm(config) => {
                    if let Err(error) = services::AppServices::set_lastfm_config(config.clone(), cx)
                    {
                        this.last_error =
                            Some(format!("Could not save Last.fm settings: {error}").into());
                    }
                    this.settings.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            },
        ));
        let sidebar = cx.new(|cx| sidebar::Sidebar::new(preferences.sidebar_collapsed, cx));
        subscriptions.push(
            cx.subscribe(
                &sidebar,
                |this, _, event: &sidebar::SidebarEvent, cx| match event {
                    sidebar::SidebarEvent::Navigate(route) => this.navigate(*route, cx),
                    sidebar::SidebarEvent::OpenPlaylist { playlist, origin } => {
                        this.load_playlist(playlist.clone(), cx);
                        this.open_playlist(*origin, cx);
                    }
                    sidebar::SidebarEvent::OpenAlbum { album, origin } => {
                        this.open_album(album.clone(), *origin, cx)
                    }
                    sidebar::SidebarEvent::OpenArtist { artist, origin } => {
                        this.open_artist(artist.clone(), *origin, cx)
                    }
                    sidebar::SidebarEvent::CreatePlaylist => this.open_create_playlist(cx),
                    sidebar::SidebarEvent::DeletePlaylist(playlist) => {
                        this.open_delete_playlist(playlist.clone(), cx)
                    }
                    sidebar::SidebarEvent::Failed(error) => {
                        this.last_error = Some(error.clone());
                        cx.notify();
                    }
                },
            ),
        );
        let toolbar = cx.new(|cx| chrome::Toolbar::new(backend.clone(), window, cx));
        let artist_header = artist.read(cx).header_motion.clone();
        // Apple's window buttons turn with the row, when the artist's name
        // goes under it. Nothing else here follows the header.
        subscriptions.push(cx.observe(&artist_header, |this, _, cx| {
            if appearance::Appearance::palette(cx).apple()
                && this.apple_on_photo(cx) != this.apple_photo_ink
            {
                cx.notify();
            }
        }));
        toolbar.update(cx, |toolbar, cx| {
            toolbar.follow_artist_header(artist_header, cx)
        });
        subscriptions.push(cx.subscribe(
            &toolbar,
            |this, _, event: &ToolbarEvent, cx| match event {
                ToolbarEvent::QueryChanged(query) => {
                    let query = query.clone();
                    this.search
                        .update(cx, |search, cx| search.set_query(query, cx));
                }
                ToolbarEvent::SubmitSearch => this.submit_search(cx),
                ToolbarEvent::OpenArtist(artist) => {
                    let origin = this.router.route();
                    this.open_artist(artist.clone(), origin, cx);
                }
                ToolbarEvent::OpenAlbum(album) => {
                    let origin = this.router.route();
                    this.open_album(album.clone(), origin, cx);
                }
                ToolbarEvent::Navigate(route) => this.navigate(*route, cx),
                ToolbarEvent::OpenSettings => this.open_settings(cx),
                ToolbarEvent::Back => {
                    let visit = this.history.back();
                    this.walk_to(visit, cx);
                }
                ToolbarEvent::Forward => {
                    let visit = this.history.forward();
                    this.walk_to(visit, cx);
                }
                ToolbarEvent::OpenEqualizer => {
                    this.settings
                        .update(cx, |settings, cx| settings.show_audio_tab(cx));
                    this.open_settings(cx);
                }
                ToolbarEvent::Connect => {
                    this.session
                        .update(cx, |session, cx| session.set_connecting(cx));
                    this.authenticate(cx);
                }
                ToolbarEvent::Logout => this.logout(cx),
                ToolbarEvent::MenuOpened => {
                    this.close_queue(cx);
                    // Opening the menu is the first step toward Profile, so
                    // get its data moving now.
                    if this.session.read(cx).profile().is_some() {
                        this.profile.update(cx, |page, cx| page.warm(cx));
                    }
                }
            },
        ));
        // Apple's library marks what the playing songs were started from.
        let mut plays = player.read(cx).plays();
        subscriptions.push(cx.observe(&player, move |this, player, cx| {
            let now = player.read(cx).plays();
            if now != plays {
                plays = now;
                this.note_playing_from(cx);
            }
        }));
        let player_bar = cx.new(player_bar::PlayerBar::new);
        let sidebar_width = sidebar.read(cx).shown_width();
        player_bar.update(cx, |bar, _| bar.sidebar_width = sidebar_width);
        subscriptions.push(cx.subscribe(&player_bar, Workspace::handle_page_event));
        subscriptions.push(cx.subscribe(
            &player_bar,
            |this, _, event: &player_bar::apple_bar::ChooseOutput, cx| {
                this.set_output_device(event.0.clone(), cx)
            },
        ));
        subscriptions.push(cx.subscribe(
            &player_bar,
            |this, bar, _: &player_bar::ToggleQueue, cx| {
                if !bar.read(cx).queue_open() {
                    this.queue_drawer.update(cx, |drawer, cx| drawer.closed(cx));
                }
                if bar.read(cx).queue_open() {
                    this.close_account_menu(cx);
                    this.queue_drawer.update(cx, |drawer, cx| drawer.opened(cx));
                    if services::AppServices::preferences(cx).lyrics_view == LyricsView::Panel {
                        this.close_lyrics(cx);
                    }
                }
                cx.notify();
            },
        ));
        let lyrics = cx.new(|cx| lyrics_view::LyricsPane::new(backend.clone(), cx));
        subscriptions.push(
            cx.subscribe(&lyrics, |this, _, _: &lyrics_view::CloseLyrics, cx| {
                this.close_lyrics(cx)
            }),
        );
        subscriptions.push(cx.subscribe(
            &player_bar,
            |this, bar, _: &player_bar::ToggleLyrics, cx| {
                // The panel and the queue share the right edge.
                if bar.read(cx).lyrics_open()
                    && services::AppServices::preferences(cx).lyrics_view == LyricsView::Panel
                {
                    this.close_queue(cx);
                }
                if !bar.read(cx).lyrics_open() {
                    this.lyrics.update(cx, |lyrics, cx| lyrics.closed(cx));
                }
                if bar.read(cx).lyrics_open() {
                    this.close_account_menu(cx);
                    this.lyrics.update(cx, |lyrics, cx| lyrics.reopened(cx));
                }
                cx.notify();
            },
        ));
        let queue_drawer = cx.new(player_bar::QueueDrawer::new);
        subscriptions.push(cx.subscribe(&queue_drawer, Workspace::handle_page_event));
        subscriptions.push(cx.subscribe(
            &queue_drawer,
            |this, _, _: &player_bar::CloseQueue, cx| {
                this.close_queue(cx);
            },
        ));
        // Owed only on the very first launch; it is recorded as played here.
        // Reduced motion gets no intro at all rather than a lesser one.
        let intro = (services::AppServices::take_launch_intro(cx) && !cx.reduce_motion())
            .then(|| cx.new(launch_intro::LaunchIntro::new));
        if let Some(intro) = &intro {
            subscriptions.push(
                cx.subscribe(intro, |this, _, _: &launch_intro::IntroDone, cx| {
                    this.intro = None;
                    cx.notify();
                }),
            );
        }
        Self {
            router: Router::new(),
            intro,
            credits: None,
            credits_opened: 0,
            soloist_setup: None,
            create_playlist: None,
            create_playlist_opened: 0,
            delete_playlist: None,
            delete_playlist_opened: 0,
            apple_photo_ink: false,
            last_error: None,
            action_notice: None,
            radio_request_id: 0,
            pending_radio_request: None,
            player,
            session,
            library,
            liked_songs,
            home,
            recent,
            local_files,
            playlists,
            search,
            playlist,
            artist,
            album,
            settings,
            whats_new,
            profile,
            sidebar,
            sheet: y2k::SheetState::default(),
            toolbar,
            history: Default::default(),
            walking_history: false,
            tint: Default::default(),
            window_colour: Default::default(),
            player_bar,
            queue_drawer,
            lyrics,
            focus_handle,
            wheel_scroll: Rc::default(),
            wheel_route: None,
            _subscriptions: subscriptions,
        }
    }

    fn update_system_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if appearance::Appearance::follow_system(window, cx) {
            cx.notify();
        }
    }

    fn set_theme_preference(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        appearance::Appearance::set_preference(preference, window, cx);
        if let Some(result) = services::AppServices::set_theme_preference(preference, cx)
            && let Some(error) = services::preference_save_error("appearance", result)
        {
            self.last_error = Some(error);
        }
        self.close_account_menu(cx);
        cx.notify();
    }

    pub(super) fn set_theme_style(
        &mut self,
        style: ThemeStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        appearance::Appearance::set_style(style, window, cx);
        // New on Windows has its own controls; the others keep the system bar.
        title_bar::set_system_title_bar_hidden(window, title_bar::own_window_controls(style));
        if let Some(result) = services::AppServices::set_theme_style(style, cx)
            && let Some(error) = services::preference_save_error("theme", result)
        {
            self.last_error = Some(error);
        }
        cx.notify();
    }

    /// The page for the route the listener is on.
    fn page(&self) -> AnyElement {
        match self.router.route() {
            Route::Home => self.home.clone().into_any_element(),
            Route::LikedSongs => self.liked_songs.clone().into_any_element(),
            Route::Recent => self.recent.clone().into_any_element(),
            Route::LocalFiles => self.local_files.clone().into_any_element(),
            Route::Search => self.search.clone().into_any_element(),
            Route::Playlists => self.playlists.clone().into_any_element(),
            Route::Playlist => self.playlist.clone().into_any_element(),
            Route::Artist => self.artist.clone().into_any_element(),
            Route::Album => self.album.clone().into_any_element(),
            Route::Settings => self.settings.clone().into_any_element(),
            Route::Profile => self.profile.clone().into_any_element(),
            Route::WhatsNew => self.whats_new.clone().into_any_element(),
        }
    }

    fn action_notice_banner(
        &self,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let message = self.action_notice.clone()?;
        Some(components::action_notice_banner(
            palette,
            message,
            cx.listener(|this, _, _, cx| {
                this.action_notice = None;
                cx.notify();
            }),
        ))
    }

    /// Covers the workspace while there is no signed-in session. The sign-in
    /// window carries the actual flow; this only points at it.
    fn signed_out_scrim(&self, palette: CadencePalette, cx: &mut Context<Self>) -> Option<Div> {
        let state = *self.session.read(cx).state();
        let card = div()
            .p_7()
            .rounded_2xl()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface_raised))
            .shadow_lg()
            .map(|card| components::dialog_material(card, palette))
            .flex()
            .flex_col()
            .items_center()
            .gap_3();
        let card = match state {
            ConnectionState::Ready => return None,
            ConnectionState::Starting | ConnectionState::Connecting => {
                card.child(Spinner::new().large()).child(
                    div()
                        .text_size(tokens::BODY_TEXT)
                        .text_color(rgb(palette.text_muted))
                        .child("Connecting to Spotify…"),
                )
            }
            ConnectionState::PremiumRequired => card
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .child("Spotify Premium required"),
                )
                .child(
                    div()
                        .text_size(tokens::BODY_TEXT)
                        .text_color(rgb(palette.text_muted))
                        .child("This account is on the free plan."),
                )
                .child(
                    components::pill(palette, "open-sign-in-window", "Learn more", true)
                        .h_10()
                        .mt_2()
                        .on_click(cx.listener(|_, _, _, cx| {
                            windows::ensure_onboarding_window(cx);
                        })),
                ),
            ConnectionState::SetupRequired
            | ConnectionState::AuthorizationRequired
            | ConnectionState::Failed => card
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .child("Signed out of Spotify"),
                )
                .child(
                    div()
                        .text_size(tokens::BODY_TEXT)
                        .text_color(rgb(palette.text_muted))
                        .child("Finish signing in to keep listening."),
                )
                .child(
                    components::pill(palette, "open-sign-in-window", "Open sign-in", true)
                        .h_10()
                        .mt_2()
                        .on_click(cx.listener(|_, _, _, cx| {
                            windows::ensure_onboarding_window(cx);
                        })),
                ),
        };
        Some(
            div()
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(BLOCKING_SCRIM)
                .child(card),
        )
    }

    /// The new-playlist dialog, in the same dimmed layer the credits use.
    fn create_playlist_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.create_playlist.as_ref()?;
        Some(components::dialog_layer(
            "create-playlist-scrim",
            ("create-playlist-enter", "create-playlist-dim"),
            self.create_playlist_opened,
            window,
            cx,
            open.dialog.clone(),
            cx.listener(|this, _, _, cx| {
                this.close_create_playlist(cx);
            }),
        ))
    }

    /// Asks before a playlist is deleted, in the same dimmed layer.
    fn delete_playlist_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.delete_playlist.as_ref()?;
        Some(components::dialog_layer(
            "delete-playlist-scrim",
            ("delete-playlist-enter", "delete-playlist-dim"),
            self.delete_playlist_opened,
            window,
            cx,
            open.dialog.clone(),
            cx.listener(|this, _, _, cx| {
                this.close_delete_playlist(cx);
            }),
        ))
    }

    /// The credits dialog: the window dims and the card sits in its middle.
    fn credits_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.credits.as_ref()?;
        Some(components::dialog_layer(
            "credits-scrim",
            ("credits-card", "credits-dim"),
            self.credits_opened,
            window,
            cx,
            open.dialog.clone(),
            cx.listener(|this, _, _, cx| {
                this.close_credits(cx);
            }),
        ))
    }

    /// A playback problem only the listener can act on, while signed in.
    fn playback_help(
        &self,
        palette: CadencePalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.session.read(cx).is_ready() || self.soloist_setup.is_some() {
            return None;
        }
        let problem = self.player.read(cx).problem()?.clone();
        let account_name = self
            .session
            .read(cx)
            .profile()
            .map(|profile| profile.display_name.clone());
        let workspace = cx.entity().downgrade();
        Some(playback_help::playback_problem_dialog(
            palette,
            &problem,
            account_name,
            services::AppServices::preferences(cx).player,
            window,
            move |action, cx| {
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.act_on_playback_help(action, cx)
                });
            },
        ))
    }

    fn app_change_confirmation(&self, palette: CadencePalette, cx: &mut Context<Self>) -> Div {
        chrome::spotify_app_change_confirmation(
            palette,
            self.session.read(cx).profile().is_some(),
            cx.listener(|this, _, _, cx| this.cancel_spotify_app_change(cx)),
            cx.listener(|this, _, _, cx| this.confirm_spotify_app_change(cx)),
        )
    }
}

// Render derives the window from memory; all I/O stays behind the backend or
// the image cache.
impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Before anything reads the palette, which goes by it.
        self.colour_window(window, cx);
        let palette = appearance::Appearance::palette(cx);
        let own_controls = title_bar::own_window_controls(palette.style);
        let compact_layout = is_compact_content_layout(window);
        // While the session is not ready the sign-in window shows this
        // confirmation; rendering it here too would double the modal.
        let app_change_open = self.session.read(cx).app_change_confirmation_open()
            && self.session.read(cx).is_ready();
        let action_notice = self.action_notice_banner(palette, cx);

        let scrim = self.signed_out_scrim(palette, cx);
        let playback_help = self.playback_help(palette, window, cx);
        let apple = palette.apple();
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_compact_layout(compact_layout, cx);
            sidebar.set_look(apple, cx);
        });
        let route = self.router.route();
        let back_target = self.router.back_target();
        let error = self.last_error.clone();
        self.toolbar.update(cx, |toolbar, cx| {
            toolbar.show(route, back_target, error, cx)
        });

        // Compare is for listening in the Audio tab; leaving Settings ends it.
        if route != Route::Settings && self.settings.read(cx).comparing() {
            self.settings
                .update(cx, |settings, cx| settings.end_compare(cx));
        }
        // Artist, album and playlist pages colour the top of the page, so their
        // toolbar floats over it instead of sitting in a band of its own.
        let overlay_toolbar = matches!(route, Route::Artist | Route::Album | Route::Playlist);
        // Lyrics show when opened, in the chosen place.
        let lyrics_preferences = services::AppServices::preferences(cx);
        let bar = self.player_bar.read(cx);
        let lyrics_view = bar.lyrics_open().then_some(if bar.now_playing_view() {
            LyricsView::Page
        } else {
            lyrics_preferences.lyrics_view
        });
        if let Some(view) = lyrics_view {
            self.lyrics
                .update(cx, |lyrics, cx| lyrics.set_view(view, cx));
        }
        // A closed pane stays drawn until it has slid out.
        let lyrics_view = lyrics_view.or_else(|| self.lyrics.read(cx).leaving(cx));
        // New stands the queue beside the page as its own card while the
        // window has room for both.
        let queue_room = (palette.new_look() && self.player_bar.read(cx).queue_open())
            .then(|| {
                new_look::queue_room(
                    window.viewport_size().width,
                    window.rem_size(),
                    self.sidebar.read(cx).target_width(),
                )
            })
            .flatten();
        let queue_beside = queue_room.is_some();
        // Apple works out its own room.
        if !palette.apple() {
            new_look::set_queue_room(queue_room, cx);
            self.queue_drawer
                .update(cx, |drawer, _| drawer.beside = queue_beside);
        }
        let queue_shown =
            self.player_bar.read(cx).queue_open() || self.queue_drawer.read(cx).leaving(cx);
        if self.wheel_route != Some(route) {
            smooth_scroll::cancel(&self.wheel_scroll);
            self.wheel_route = Some(route);
        }

        div()
            .id("cadence-root")
            .key_context(WORKSPACE_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .capture_any_mouse_down(cx.listener(Self::focus_on_pointer_press))
            .on_action(cx.listener(Self::open_search))
            .on_action(
                cx.listener(|_, _: &ToggleMiniPlayer, _, cx| windows::toggle_mini_player(cx)),
            )
            .on_action(cx.listener(Self::close_window))
            .on_action(cx.listener(Self::dismiss_overlay))
            .on_action(cx.listener(Self::toggle_playback))
            .on_mouse_move(
                cx.listener(|this, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    this.player.update(cx, |player, cx| {
                        if player.volume_dragging() {
                            player.drag_volume(event.position.x, cx);
                        }
                    });
                }),
            )
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::end_volume_drag),
            )
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::end_volume_drag),
            )
            .on_scroll_wheel(cx.listener(|this, _, _, cx| this.close_track_menus(cx)))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(palette.canvas))
            .font_family(y2k::font_family(palette))
            .text_color(rgb(palette.text))
            .children(self.window_backdrop(palette, window, cx))
            .child(smooth_scroll::input(self.wheel_scroll.clone()))
            // Painted first, so whatever takes a click above it can block it.
            .when(own_controls, |root| {
                root.child(title_bar::drag_area(if palette.apple() {
                    apple::TOP_ROW_HEIGHT
                } else {
                    tokens::TOOLBAR_HEIGHT
                }))
            })
            .map(|root| {
                if palette.apple() {
                    let layers = apple_shell::Layers {
                        lyrics_view,
                        queue_shown,
                    };
                    return self.apple_window(root, palette, layers, window, cx);
                }
                // The page and everything that slides over it.
                let page = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // Y2K's sheet is already painted underneath.
                    // No frame's window has the page's colour.
                    .when(!palette.y2k() && !palette.no_frame(), |body| {
                        body.bg(rgb(palette.surface))
                    })
                    // A margin of one pixel leaves the sheet's edge showing.
                    .when(palette.y2k(), |body| body.mt(px(1.)).mx(px(1.)))
                    // New's toolbar is in the frame, never on the page.
                    .when(!overlay_toolbar && !palette.new_look(), |body| {
                        body.child(self.toolbar.clone())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            // No frame's lyrics have no fill to cover it with.
                            .when(
                                !palette.no_frame() || lyrics_view != Some(LyricsView::Page),
                                |body| body.child(self.page()),
                            ),
                    )
                    // Y2K's page fades out above the player instead of being cut.
                    .when(palette.y2k(), |body| body.child(y2k::page_fade(palette)))
                    .when(overlay_toolbar && !palette.new_look(), |body| {
                        body.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .child(self.toolbar.clone()),
                        )
                    })
                    .when(lyrics_view == Some(LyricsView::Page), |body| {
                        body.child(self.lyrics.clone())
                    });
                let strip = (lyrics_view == Some(LyricsView::Strip)).then(|| self.lyrics.clone());
                let row = div().relative().flex_1().min_h_0().flex();
                let panels = |row: Div| {
                    row.when(queue_shown && !queue_beside, |row| {
                        row.child(self.queue_drawer.clone())
                    })
                    .when(lyrics_view == Some(LyricsView::Panel), |row| {
                        row.child(self.lyrics.clone())
                    })
                };
                if palette.new_look() {
                    // The frame holds the rail, the toolbar and the player;
                    // the page and its panels share one rounded card, and the
                    // queue has a second one when there is room.
                    let card = div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .overflow_hidden()
                        .child(page);
                    // No frame has no card to round.
                    let corners = || (!palette.no_frame()).then(|| new_look::card_corners(palette));
                    let cards = div()
                        .flex_1()
                        .min_h_0()
                        .mr(new_look::CARD_MARGIN)
                        .flex()
                        .gap(new_look::CARD_MARGIN)
                        .child(panels(card).children(corners()))
                        .when(queue_beside, |cards| {
                            cards.child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .w(new_look::QUEUE_CARD_WIDTH)
                                    .min_h_0()
                                    .child(self.queue_drawer.clone())
                                    .children(corners()),
                            )
                        });
                    let column = div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(self.toolbar.clone())
                        .child(cards);
                    return root
                        .child(row.child(self.sidebar.clone()).child(column))
                        .children(strip)
                        .child(self.player_bar.clone());
                }
                if !palette.y2k() {
                    return root
                        .child(panels(row.child(self.sidebar.clone()).child(page)))
                        .children(strip)
                        .child(self.player_bar.clone());
                }
                // Y2K: the rail stands beside one sheet, which holds the page
                // and the player floating under it.
                let target = self.sidebar.read(cx).tab_target();
                let bounds = self.sheet.bounds.clone();
                let sheet = div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .my(y2k::SHEET_MARGIN)
                    .mr(y2k::SHEET_MARGIN)
                    .flex()
                    .flex_col()
                    .on_prepaint(move |value, _, _| bounds.set(Some(value)))
                    .child(panels(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(page)
                            .child(y2k::corner_canvas(&self.sheet, palette)),
                    ))
                    .children(strip)
                    .child(self.player_bar.clone());
                root.child(
                    row.child(y2k::sheet_canvas(&self.sheet, target, palette))
                        .child(self.sidebar.clone())
                        .child(sheet),
                )
            })
            .when_some(self.intro.clone(), |root, intro| root.child(intro))
            .when_some(scrim, |root, scrim| root.child(deferred(scrim)))
            .when_some(action_notice, |root, notice| root.child(notice))
            .when_some(self.credits_layer(window, cx), |root, layer| {
                root.child(layer)
            })
            .when_some(self.create_playlist_layer(window, cx), |root, layer| {
                root.child(layer)
            })
            .when_some(self.delete_playlist_layer(window, cx), |root, layer| {
                root.child(layer)
            })
            .when_some(playback_help, |root, dialog| root.child(deferred(dialog)))
            .when_some(
                self.soloist_setup.as_ref().map(|open| open.dialog.clone()),
                |root, dialog| root.child(deferred(dialog)),
            )
            .when(app_change_open, |root| {
                root.child(deferred(self.app_change_confirmation(palette, cx)))
            })
            // Above every scrim and dialog, as the system's buttons would be.
            .when(own_controls, |root| {
                // The launch intro's backdrop is dark in either appearance.
                let palette = if self.intro.is_some() {
                    new_look::DARK
                } else {
                    palette
                };
                // Apple's panel beside the page keeps its own top corner.
                let panel = self.queue_drawer.read(cx).beside
                    && (queue_shown || lyrics_view == Some(LyricsView::Panel));
                let inset = if palette.apple() && panel {
                    apple::PANEL_WIDTH
                } else {
                    Rems(0.)
                };
                // White over an artist's picture, like the rest of Apple's row.
                let ink = if palette.apple() && self.apple_photo_ink {
                    0xFFFFFF
                } else {
                    palette.text_primary
                };
                root.child(
                    deferred(title_bar::controls(palette, ink, inset, window)).with_priority(10),
                )
            })
            .into_any_element()
    }
}
