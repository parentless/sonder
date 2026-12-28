use super::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU16, Ordering};

/// Set by `--y2k-preview` or `--new-preview`, which draw the scenes in that
/// theme.
static PREVIEW_STYLE: OnceLock<ThemeStyle> = OnceLock::new();
/// Interface zoom for that preview, in percent. 0 leaves the default.
static PREVIEW_ZOOM: AtomicU16 = AtomicU16::new(0);

/// A theme preview's extra choices for the artist page, from the environment:
/// a made-up picture, a scroll distance, the queue card and the window height.
fn preview_choice(name: &str) -> Option<String> {
    PREVIEW_STYLE.get()?;
    std::env::var(format!("CADENCE_PREVIEW_{name}")).ok()
}

/// A made-up square photograph: a head and shoulders against a backdrop, in one
/// of a few palettes, so the artist page can be judged without anyone's picture.
fn made_up_picture(kind: &str) -> image::RgbaImage {
    let (back, skin, hair, shirt): ([u8; 3], [u8; 3], [u8; 3], [u8; 3]) = match kind {
        "white" => (
            [246, 244, 240],
            [236, 208, 190],
            [200, 184, 160],
            [232, 232, 236],
        ),
        "black" => ([8, 8, 10], [96, 72, 62], [14, 12, 12], [22, 22, 26]),
        "bw" => ([150, 150, 150], [196, 196, 196], [52, 52, 52], [90, 90, 90]),
        "red" => ([186, 34, 40], [232, 178, 150], [60, 22, 20], [120, 16, 24]),
        "yellow" => ([214, 190, 48], [226, 176, 132], [84, 58, 22], [40, 36, 20]),
        _ => ([86, 158, 227], [228, 180, 152], [62, 40, 32], [28, 42, 70]),
    };
    let size = 1000u32;
    image::RgbaImage::from_fn(size, size, |x, y| {
        let (x, y) = (x as f32 / size as f32, y as f32 / size as f32);
        let inside = |cx: f32, cy: f32, rx: f32, ry: f32| {
            ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.
        };
        let colour = if inside(0.43, 0.43, 0.022, 0.014) || inside(0.57, 0.43, 0.022, 0.014) {
            hair
        } else if inside(0.5, 0.6, 0.06, 0.012) {
            if kind == "bw" {
                hair
            } else {
                [skin[0] / 2, skin[1] / 3, skin[2] / 3]
            }
        } else if inside(0.5, 0.34, 0.19, 0.13) {
            hair
        } else if inside(0.5, 0.49, 0.17, 0.23) {
            skin
        } else if inside(0.5, 1.03, 0.4, 0.31) {
            shirt
        } else {
            // Light falling from the upper left, with some grain.
            let light = 1.18 - 0.36 * (x * 0.6 + y * 0.4);
            let grain = ((x * 91.).sin() * (y * 73.).cos()) * 7.;
            back.map(|channel| (f32::from(channel) * light + grain).clamp(0., 255.) as u8)
        };
        image::Rgba([colour[0], colour[1], colour[2], 255])
    })
}

#[derive(Clone, Copy)]
enum Scene {
    /// Settings on the Themes tab, drawn only by the theme previews.
    SettingsThemes,
    /// The small window in either shape, drawn only by the theme previews.
    Mini(crate::app::mini_player::Shape),
    /// The dial over an hour-long song, and with no song, for the preview.
    DialLong,
    DialEmpty,
    Artist,
    ArtistLoading,
    /// What only Apple has, drawn only by its preview.
    Apple(AppleScene),
    ArtistDiscography,
    ArtistShelves,
    ArtistAllReleases,
    ArtistPageLoading,
    ArtistPageFailure,
    TrackHover,
    TrackIndexHover,
    PlaylistDenied,
    TrackCredits,
    PinnedPlaylist,
    TrackMenu,
    Credits,
    CreatePlaylist,
    AlbumTint,
    AlbumNoGradient,
    AlbumNoStripes,
    AlbumScrolled,
    TrackMenuPlaylists,
    SidebarPlaylistMenu,
    DeletePlaylistDialog,
    SettingsVisual,
    AlbumLoading,
    AlbumReview,
    AlbumMore,
    PlaylistTail,
    ReadmeGlaive,
    ReadmeGlaiveDocked,
    PlaylistsLoading,
    PlaylistTracks,
    PlaylistXray,
    PlaylistMore,
    PlaylistHover,
    PlaylistCollapsed,
    UpdateAvailable,
    WhatsNew,
    Profile,
    ProfileLoading,
    ProfileEmpty,
    ProfileScrolled,
    PlaylistZoomSmall,
    PlaylistZoomLarge,
    ArtistMenu,
    ArtistPortrait,
    ArtistManyPopular,
    IntroGlow,
    IntroClick,
    IntroOpen,
    ArtistLandscape,
    ArtistZoomLarge,
    Settings,
    SettingsAutoplayOff,
    SettingsPlayback,
    SettingsCache,
    SettingsVoice,
    SettingsAudio,
    SettingsAudioShaped,
    LocalFiles,
    LinkEmpty,
    LinkFound,
    LinkSaving,
    SettingsLocalFiles,
    Lyrics,
    NowPlaying,
    /// Scrolled down with the wheel, reading what comes next.
    LyricsAhead,
    /// Scrolled up with the wheel, rereading what was sung.
    LyricsBehind,
    /// Scrolled by dragging the scrollbar.
    LyricsBar,
    /// The Now playing page, scrolled down with the wheel.
    NowPlayingAhead,
    Setup,
    SetupFilled,
    PremiumRequired,
    Home,
    HomeFriday,
    VolumeDrag,
    SkipCard,
    HomePermission,
    SearchEntered,
    SearchLive,
    SearchEmpty,
    CachedSearch,
    PlaybackPending,
    StreamingRefused,
    PlaybackNotConnected,
    PlaybackApproval,
    SoloistSetupKey,
    SoloistSetupPairing,
    SearchArtists,
    SearchGalleryScrolled,
    ShuffleOn,
    PlaylistTooltip,
    Queue {
        open: bool,
        hover: bool,
        pressed: bool,
    },
    QueueFocus {
        open: bool,
    },
}

#[derive(Clone, Copy)]
enum AppleScene {
    Home,
    Liked,
    Playlists,
    Playlist,
    LongNames,
    Albums,
    Artists,
    List,
    Find,
    Rail,
    Empty,
    Devices,
    Account,
    DeletePlaylist,
    /// Now playing for a song nobody has written the words of.
    Silent,
}

/// A made-up cover: two colours and a round shape, picture number `index`.
fn made_up_cover(index: usize) -> image::RgbaImage {
    const COLOURS: [([u8; 3], [u8; 3]); 6] = [
        ([255, 125, 134], [255, 28, 53]),
        ([84, 130, 220], [20, 34, 90]),
        ([255, 179, 0], [193, 78, 0]),
        ([120, 92, 232], [52, 20, 120]),
        ([40, 190, 130], [6, 80, 96]),
        ([120, 124, 130], [20, 22, 26]),
    ];
    let (light, deep) = COLOURS[index % COLOURS.len()];
    image::RgbaImage::from_fn(256, 256, |x, y| {
        let (x, y) = (x as f32 / 256., y as f32 / 256.);
        let mut t = (x + y) / 2.;
        if (x - 0.58).hypot(y - 0.46) < 0.24 {
            t = 1. - t;
        }
        let mix = |a: u8, b: u8| (f32::from(a) * (1. - t) + f32::from(b) * t) as u8;
        // Render images are blue first.
        image::Rgba([
            mix(light[2], deep[2]),
            mix(light[1], deep[1]),
            mix(light[0], deep[0]),
            255,
        ])
    })
}

fn cover_url(index: usize) -> String {
    format!("https://fixtures.invalid/apple-{}.png", index % 6)
}

/// A library with pins, saved albums and followed artists, and a song with a
/// cover playing.
fn apple_library(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    services::AppServices::image_cache(cx).update(cx, |cache, _| {
        for index in 0..6 {
            cache.seed_artist_fixture(
                &cover_url(index),
                Arc::new(gpui_kit::RenderImage::new([image::Frame::new(
                    made_up_cover(index),
                )])),
            );
        }
    });
    let names = [
        "2026",
        "Soft start",
        "Late",
        "Gym",
        "Candy voltage",
        "Morning radio",
        "Quiet hours",
        "Road trip",
    ];
    let playlists: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, name)| model::Playlist {
            provider: model::Provider::Spotify,
            source_id: format!("apple-playlist-{index}"),
            name: (*name).into(),
            owner: if index % 3 == 2 {
                "Sonder Ensemble"
            } else {
                "You"
            }
            .into(),
            track_count: 12 + index as u32,
            artwork_url: Some(cover_url(index)),
        })
        .collect();
    let album = |index: usize, name: &str| model::Album {
        provider: model::Provider::Spotify,
        source_id: format!("apple-album-{index}"),
        spotify_uri: None,
        name: name.to_owned().into(),
        artists: vec![model::ArtistRef {
            name: "Lunar Arcade".into(),
            source_id: Some("lunar".into()),
            spotify_uri: None,
        }],
        release_date: Some("2026-03-01".into()),
        artwork_url: Some(cover_url(index)),
        track_count: Some(11),
    };
    let artists: Vec<_> = ["glaive", "Mika Vale", "Lunar Arcade", "Sonder Ensemble"]
        .iter()
        .enumerate()
        .map(|(index, name)| model::Artist {
            picture_url: None,
            genres: Vec::new(),
            provider: model::Provider::Spotify,
            source_id: format!("apple-artist-{index}"),
            spotify_uri: None,
            name: (*name).into(),
            artwork_url: Some(cover_url(index + 2)),
        })
        .collect();
    let pins = vec![playlists[0].clone(), playlists[1].clone()];
    let mut playing = track(0);
    playing.title = "the prom".into();
    playing.artist = "glaive".into();
    playing.artwork_url = Some(cover_url(1));
    let liked: Vec<_> = (0..14)
        .map(|index| {
            let mut track = track(index);
            track.artwork_url = Some(cover_url(index));
            track
        })
        .collect();
    workspace.library.update(cx, |library, cx| {
        library.handle_backend_event(
            BackendEvent::LibraryLoaded {
                generation: 0,
                liked_tracks: liked.clone(),
                playlists,
            },
            0,
            cx,
        );
        library.handle_backend_event(
            BackendEvent::LocalStateLoaded {
                favorites: Vec::new(),
                pinned_playlists: pins,
                recently_played: liked[..6].to_vec(),
            },
            0,
            cx,
        );
        library.handle_backend_event(
            BackendEvent::PinnedAlbumsLoaded {
                albums: vec![album(3, "Low gravity"), album(4, "Candy voltage")],
            },
            0,
            cx,
        );
        library.fixture_collections(
            vec![
                album(1, "Night swim"),
                album(2, "Orbit"),
                album(5, "A record with a very long name that has to be cut short"),
            ],
            artists,
            cx,
        );
    });
    services::AppServices::player(cx).update(cx, |player, cx| {
        player.handle_backend_event(
            BackendEvent::PlaybackSnapshotLoaded {
                current: playing.clone(),
                next: (1..9).map(track).collect(),
                position_ms: 72_000,
            },
            cx,
        );
    });
}

fn scenes() -> Vec<(&'static str, Scene)> {
    vec![
        ("artist", Scene::Artist),
        ("artist-popular-more", Scene::ArtistManyPopular),
        ("artist-docked", Scene::ArtistDiscography),
        ("artist-shelves", Scene::ArtistShelves),
        ("artist-all-releases", Scene::ArtistAllReleases),
        ("artist-releases-loading", Scene::ArtistPageLoading),
        ("artist-releases-failure", Scene::ArtistPageFailure),
        ("artist-loading", Scene::ArtistLoading),
        ("track-hover", Scene::TrackHover),
        ("track-index-hover", Scene::TrackIndexHover),
        ("playlist-denied", Scene::PlaylistDenied),
        ("track-credits", Scene::TrackCredits),
        ("playlist-pinned", Scene::PinnedPlaylist),
        ("track-menu", Scene::TrackMenu),
        ("credits", Scene::Credits),
        ("create-playlist", Scene::CreatePlaylist),
        ("album-tint", Scene::AlbumTint),
        ("album-no-gradient", Scene::AlbumNoGradient),
        ("album-no-stripes", Scene::AlbumNoStripes),
        ("album-scrolled", Scene::AlbumScrolled),
        ("track-menu-playlists", Scene::TrackMenuPlaylists),
        ("sidebar-playlist-menu", Scene::SidebarPlaylistMenu),
        ("delete-playlist", Scene::DeletePlaylistDialog),
        ("settings-visual", Scene::SettingsVisual),
        ("album-loading", Scene::AlbumLoading),
        ("album-review", Scene::AlbumReview),
        ("album-more", Scene::AlbumMore),
        ("playlist-tail", Scene::PlaylistTail),
        ("artist-zoom-large", Scene::ArtistZoomLarge),
        ("artist-account-menu", Scene::ArtistMenu),
        ("playlists-loading", Scene::PlaylistsLoading),
        ("playlist-tracks", Scene::PlaylistTracks),
        ("playlist-xray", Scene::PlaylistXray),
        ("playlist-more", Scene::PlaylistMore),
        ("sidebar-playlist-hover", Scene::PlaylistHover),
        ("sidebar-collapsed", Scene::PlaylistCollapsed),
        ("update-available", Scene::UpdateAvailable),
        ("whats-new", Scene::WhatsNew),
        ("profile", Scene::Profile),
        ("profile-loading", Scene::ProfileLoading),
        ("profile-empty", Scene::ProfileEmpty),
        ("profile-scrolled", Scene::ProfileScrolled),
        ("playlist-zoom-small", Scene::PlaylistZoomSmall),
        ("playlist-zoom-large", Scene::PlaylistZoomLarge),
        ("settings", Scene::Settings),
        ("settings-cache", Scene::SettingsCache),
        ("settings-voice", Scene::SettingsVoice),
        ("settings-audio", Scene::SettingsAudio),
        ("settings-audio-shaped", Scene::SettingsAudioShaped),
        ("settings-autoplay-off", Scene::SettingsAutoplayOff),
        ("settings-playback", Scene::SettingsPlayback),
        ("local-files", Scene::LocalFiles),
        ("local-files-link-empty", Scene::LinkEmpty),
        ("local-files-link-found", Scene::LinkFound),
        ("local-files-link-saving", Scene::LinkSaving),
        ("settings-local-files", Scene::SettingsLocalFiles),
        ("lyrics", Scene::Lyrics),
        ("now-playing", Scene::NowPlaying),
        ("setup", Scene::Setup),
        ("setup-filled", Scene::SetupFilled),
        ("premium-required", Scene::PremiumRequired),
        ("home", Scene::Home),
        ("home-friday", Scene::HomeFriday),
        ("home-permission", Scene::HomePermission),
        ("launch-intro-glow", Scene::IntroGlow),
        ("launch-intro-click", Scene::IntroClick),
        ("launch-intro-open", Scene::IntroOpen),
        ("search-entered", Scene::SearchEntered),
        ("search-live", Scene::SearchLive),
        ("search-empty", Scene::SearchEmpty),
        ("search-cached", Scene::CachedSearch),
        ("playback-pending", Scene::PlaybackPending),
        ("volume-drag", Scene::VolumeDrag),
        ("skip-card", Scene::SkipCard),
        ("streaming-refused", Scene::StreamingRefused),
        ("playback-not-connected", Scene::PlaybackNotConnected),
        ("playback-approval", Scene::PlaybackApproval),
        ("soloist-setup-key", Scene::SoloistSetupKey),
        ("soloist-setup-pairing", Scene::SoloistSetupPairing),
        ("search-artists", Scene::SearchArtists),
        ("search-gallery-scrolled", Scene::SearchGalleryScrolled),
        ("shuffle-on", Scene::ShuffleOn),
        ("sidebar-tooltip", Scene::PlaylistTooltip),
        (
            "queue-closed",
            Scene::Queue {
                open: false,
                hover: false,
                pressed: false,
            },
        ),
        (
            "queue-hover",
            Scene::Queue {
                open: false,
                hover: true,
                pressed: false,
            },
        ),
        (
            "queue-pressed",
            Scene::Queue {
                open: false,
                hover: true,
                pressed: true,
            },
        ),
        (
            "queue-open",
            Scene::Queue {
                open: true,
                hover: false,
                pressed: false,
            },
        ),
        (
            "queue-open-hover",
            Scene::Queue {
                open: true,
                hover: true,
                pressed: false,
            },
        ),
        (
            "queue-open-pressed",
            Scene::Queue {
                open: true,
                hover: true,
                pressed: true,
            },
        ),
        ("queue-focus", Scene::QueueFocus { open: false }),
        ("queue-open-focus", Scene::QueueFocus { open: true }),
    ]
}

fn capture(scene: Scene, theme: ThemePreference, width: f32) -> image::RgbaImage {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(assets::CadenceAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        fonts::register(cx).expect("bundled Inter fonts");
    });
    let mut backend = cx.update(|cx| initialize(cx, theme));
    if let Some(&style) = PREVIEW_STYLE.get() {
        cx.update(|cx| {
            services::AppServices::set_theme_style(style, cx);
            if let Some(zoom) =
                crate::storage::UiZoom::from_percent(PREVIEW_ZOOM.load(Ordering::Relaxed))
            {
                appearance::Appearance::set_ui_zoom(zoom, cx).unwrap();
            }
        });
    }
    let height = if matches!(scene, Scene::ReadmeGlaiveDocked) {
        640.
    } else if matches!(scene, Scene::ReadmeGlaive) && PREVIEW_STYLE.get().is_none() {
        960.
    } else {
        preview_choice("HEIGHT").map_or(820., |height| height.parse().expect("a height"))
    };
    if let Scene::Mini(shape) = scene {
        let (width, height) = shape.size();
        cx.update(super::ready);
        let handle = cx
            .open_window(size(px(width), px(height)), |window, cx| {
                appearance::Appearance::attach(window, cx);
                services::AppServices::player(cx).update(cx, |player, cx| {
                    player.handle_backend_event(
                        BackendEvent::PlaybackSnapshotLoaded {
                            current: track(0),
                            next: vec![track(1)],
                            position_ms: 72_000,
                        },
                        cx,
                    );
                });
                cx.new(|cx| crate::app::mini_player::MiniPlayer::new(shape, cx))
            })
            .expect("mini player window");
        settle(&mut cx, handle.into());
        return cx
            .capture_screenshot(handle.into())
            .expect("native Metal screenshot");
    }
    let mut main_workspace = None;
    let mut _pending_artist_page = None;
    let handle = if matches!(
        scene,
        Scene::Setup | Scene::SetupFilled | Scene::PremiumRequired
    ) {
        cx.update(|cx| {
            services::AppServices::session(cx).update(cx, |session, cx| {
                let event = if matches!(scene, Scene::PremiumRequired) {
                    BackendEvent::PremiumRequired
                } else {
                    BackendEvent::SetupRequired
                };
                session.handle_backend_event(event, cx);
            });
        });
        cx.open_window(size(px(width), px(height)), |window, cx| {
            appearance::Appearance::attach(window, cx);
            let view = cx.new(|cx| onboarding::Onboarding::new(window, cx));
            if matches!(scene, Scene::SetupFilled) {
                view.update(cx, |view, cx| view.focus_setup_field(window, cx));
            }
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("setup window")
    } else {
        let (handle, workspace) = workspace(&mut cx, width, height);
        main_workspace = Some(workspace.clone());
        cx.update(|cx| {
            if PREVIEW_STYLE.get() == Some(&ThemeStyle::Apple) {
                workspace.update(cx, apple_library);
            }
            workspace.update(cx, |workspace, cx| match scene {
                Scene::Apple(scene) => match scene {
                    AppleScene::Home
                    | AppleScene::Account
                    | AppleScene::DeletePlaylist => workspace.navigate(Route::Home, cx),
                    AppleScene::Silent => {
                        services::AppServices::player(cx).update(cx, |player, cx| {
                            player.handle_backend_event(
                                BackendEvent::PlaybackSnapshotLoaded {
                                    current: track(0),
                                    next: vec![track(1)],
                                    position_ms: 72_000,
                                },
                                cx,
                            );
                        });
                        workspace
                            .player_bar
                            .update(cx, |bar, cx| bar.show_now_playing(cx));
                        cx.notify();
                    }
                    AppleScene::Liked => workspace.navigate(Route::LikedSongs, cx),
                    AppleScene::Playlists => workspace.navigate(Route::Playlists, cx),
                    AppleScene::Playlist | AppleScene::LongNames => {
                        let name = if matches!(scene, AppleScene::LongNames) {
                            "A playlist with an especially long title that has to stay within the page and the sidebar"
                        } else {
                            "Soft start"
                        };
                        let playlist = model::Playlist {
                            provider: model::Provider::Spotify,
                            source_id: "apple-playlist-1".into(),
                            name: name.into(),
                            owner: "You".into(),
                            track_count: 15,
                            artwork_url: Some(cover_url(0)),
                        };
                        workspace.load_playlist(playlist, cx);
                        workspace.navigate(Route::Playlist, cx);
                        while let Ok(command) = backend.commands.try_recv() {
                            if let BackendCommand::LoadPlaylist { respond, .. } = command {
                                let tracks = (0..15)
                                    .map(|index| {
                                        let mut track = track(index);
                                        track.artwork_url = Some(cover_url(index));
                                        if matches!(scene, AppleScene::LongNames) && index == 0 {
                                            track.title = "A song title that goes on and on, well past what any row has room for (remastered)".into();
                                        }
                                        track
                                    })
                                    .collect();
                                let _ = respond.send(Ok(model::PlaylistTrackPage {
                                    source_offsets: vec![],
                                    tracks,
                                    next_offset: None,
                                    total: 15,
                                }));
                            }
                        }
                    }
                    AppleScene::Empty => {
                        workspace.library.update(cx, |library, cx| {
                            library.clear(cx);
                            library.handle_backend_event(
                                BackendEvent::LibraryLoaded {
                                    generation: 0,
                                    liked_tracks: Vec::new(),
                                    playlists: Vec::new(),
                                },
                                0,
                                cx,
                            );
                        });
                        workspace.navigate(Route::Home, cx);
                    }
                    AppleScene::Rail => {
                        workspace
                            .sidebar
                            .update(cx, |sidebar, cx| sidebar.set_collapsed(true, cx));
                        workspace.navigate(Route::Home, cx);
                    }
                    AppleScene::Devices => {
                        workspace.navigate(Route::Home, cx);
                        workspace.player_bar.update(cx, |bar, cx| {
                            bar.show_devices(
                                vec![
                                    "Speakers (Realtek High Definition Audio)".into(),
                                    "Headphones (WH-1000XM5)".into(),
                                ],
                                cx,
                            )
                        });
                    }
                    _ => workspace.navigate(Route::Home, cx),
                },
                Scene::Artist | Scene::ArtistDiscography | Scene::ArtistShelves | Scene::ArtistAllReleases | Scene::ArtistPageLoading | Scene::ArtistPageFailure
                | Scene::ArtistMenu
                | Scene::ArtistPortrait
                | Scene::ArtistManyPopular
                | Scene::ArtistLandscape | Scene::ArtistZoomLarge => {
                    if matches!(scene, Scene::ArtistZoomLarge) { appearance::Appearance::set_ui_zoom(crate::storage::UiZoom::from_percent(130).unwrap(), cx).unwrap(); }
                    let (image_width, image_height) = match scene {
                        Scene::ArtistPortrait => (360, 1080),
                        Scene::ArtistLandscape => (1080, 360),
                        _ => (640, 640),
                    };
                    let url = "https://fixtures.invalid/artist.png";
                    let pixels = image::RgbaImage::from_fn(image_width, image_height, |x, y| {
                        // A local, deterministic artwork fixture; no network or
                        // copyrighted artist image is needed for layout checks.
                        let stripe = if (x / 70 + y / 110) % 2 == 0 { 20 } else { 0 };
                        image::Rgba([
                            80 + (x * 120 / image_width) as u8,
                            65 + (y * 120 / image_height) as u8,
                            140 + stripe,
                            255,
                        ])
                    });
                    let picture = preview_choice("PICTURE");
                    let pixels = match &picture {
                        Some(kind) if kind != "none" => {
                            let mut pixels = made_up_picture(kind);
                            // Render images are blue first.
                            for pixel in pixels.pixels_mut() {
                                pixel.0.swap(0, 2);
                            }
                            pixels
                        }
                        _ => pixels,
                    };
                    services::AppServices::image_cache(cx).update(cx, |cache, _| {
                        cache.seed_artist_fixture(
                            url,
                            Arc::new(gpui_kit::RenderImage::new([image::Frame::new(pixels)])),
                        );
                    });
                    // Previews can name another artist and give a listener count.
                    let artist_name = std::env::var("CADENCE_PREVIEW_ARTIST").unwrap_or_else(|_| "The Midnight".into());
                    let reference = model::ArtistRef {
                        name: artist_name.clone().into(),
                        source_id: Some("fixture-artist".into()),
                        spotify_uri: None,
                    };
                    workspace.open_artist(reference, Route::LikedSongs, cx);
                    match backend.commands.try_recv().expect("artist request") {
                        BackendCommand::LoadArtist { respond, .. } => {
                            respond
                                .send(Ok((
                                    model::Artist { picture_url: None, genres: Vec::new(),
                                        provider: model::Provider::Spotify,
                                        source_id: "fixture-artist".into(),
                                        spotify_uri: None,
                                        name: artist_name.clone().into(),
                                        artwork_url: (picture.as_deref() != Some("none")).then(|| url.into()),
                                    },
                                    if matches!(scene, Scene::ArtistManyPopular) { (0..10).map(track).collect() } else { vec![track(0), track(1), track(2)] },
                                    model::ArtistAlbumPage { albums: (0..match scene { Scene::ArtistPageLoading => 8, Scene::ArtistPageFailure => 10, _ => 20 })
                                        .map(|index| model::Album {
                                            provider: model::Provider::Spotify,
                                            source_id: format!("fixture-album-{index}"),
                                            spotify_uri: None,
                                            name: format!("Release {}", index + 1).into(),
                                            artists: Vec::new(),
                                            release_date: Some("2026-06-01".into()),
                                            artwork_url: Some(url.into()),
                                            track_count: Some(10),
                                        })
                                        .collect(), next_offset: match scene { Scene::ArtistPageLoading => Some(8), Scene::ArtistPageFailure => Some(10), _ => None }, total: 20 },
                                )))
                                .expect("artist fixture reply");
                        }
                        command => panic!("unexpected artist command: {command:?}"),
                    }
                    if matches!(scene, Scene::ArtistShelves | Scene::ArtistAllReleases) {
                        let release = |index: usize, kind: model::ReleaseKind| model::Release {
                            album: model::Album {
                                provider: model::Provider::Spotify,
                                source_id: format!("fixture-release-{index}"),
                                spotify_uri: None,
                                name: format!("Release {}", index + 1).into(),
                                artists: Vec::new(),
                                release_date: Some(format!("{}-06-01", 2026 - index / 3)),
                                artwork_url: Some(url.into()),
                                track_count: Some(if kind == model::ReleaseKind::Single { 5 } else { 12 }),
                            },
                            kind,
                            thumb_url: Some(url.into()),
                        };
                        let shelves = model::ArtistReleases {
                            popular: (0..8).map(|i| release(i, model::ReleaseKind::Album)).collect(),
                            albums: (0..8).map(|i| release(i, model::ReleaseKind::Album)).collect(),
                            singles: (0..8).map(|i| release(i, model::ReleaseKind::Single)).collect(),
                            compilations: Vec::new(),
                            total_albums: 8,
                            total_singles: 8,
                            total_compilations: 0,
                        };
                        let all = matches!(scene, Scene::ArtistAllReleases).then(|| {
                            (0..20).map(|i| release(i, if i % 3 == 0 { model::ReleaseKind::Single } else { model::ReleaseKind::Album })).collect()
                        });
                        workspace.artist.update(cx, |artist, cx| artist.fixture_releases(shelves, all, cx));
                    }
                    // Previews can show a banner, decoded as the page would.
                    if let Some(path) = preview_choice("BANNER") {
                        let url = "https://fixtures.invalid/banner.png";
                        let banner = image::open(path).expect("banner picture");
                        let width = banner.width() * 768 / banner.height();
                        let mut pixels = banner.resize_exact(width, 768, image::imageops::FilterType::Triangle).into_rgba8();
                        for pixel in pixels.pixels_mut() {
                            pixel.0.swap(0, 2);
                        }
                        services::AppServices::image_cache(cx).update(cx, |cache, _| {
                            cache.seed_artist_fixture(url, Arc::new(gpui_kit::RenderImage::new([image::Frame::new(pixels)])));
                        });
                        workspace.artist.update(cx, |artist, cx| artist.fixture_banner(url, cx));
                    }
                    if let Some(listeners) = std::env::var("CADENCE_PREVIEW_LISTENERS").ok().and_then(|text| text.parse::<u64>().ok()) {
                        workspace.artist.update(cx, |artist, cx| artist.fixture_monthly_listeners(listeners, cx));
                    }
                }
                Scene::ArtistLoading => workspace.open_artist(model::ArtistRef { name: "Artist".into(), source_id: Some("loading".into()), spotify_uri: None }, Route::LikedSongs, cx),
                Scene::AlbumLoading => workspace.open_album(model::AlbumRef { name: "Blue hours".into(), source_id: Some("blue-album".into()), ..Default::default() }, Route::LikedSongs, cx),
                Scene::AlbumTint | Scene::AlbumReview | Scene::AlbumMore | Scene::AlbumNoGradient | Scene::AlbumNoStripes | Scene::AlbumScrolled => {
                    if matches!(scene, Scene::AlbumNoGradient) {
                        services::AppServices::set_cover_gradient(false, cx);
                    }
                    if matches!(scene, Scene::AlbumNoStripes) {
                        services::AppServices::set_striped_rows(false, cx);
                    }
                    let url = "https://fixtures.invalid/blue-album.png";
                    let pixels = image::RgbaImage::from_pixel(64, 64, image::Rgba([210, 110, 70, 255]));
                    services::AppServices::image_cache(cx).update(cx, |cache, _| cache.seed_artist_fixture(url, Arc::new(gpui_kit::RenderImage::new([image::Frame::new(pixels)]))));
                    workspace.open_album(model::AlbumRef { name: "Blue hours".into(), source_id: Some("blue-album".into()), artwork_url: Some(url.into()), ..Default::default() }, Route::LikedSongs, cx);
                    let BackendCommand::LoadAlbum { respond, .. } = backend.commands.try_recv().unwrap() else { panic!() };
                    respond.send(Ok((model::Album { provider: model::Provider::Spotify, source_id: "blue-album".into(), spotify_uri: None, name: "Blue hours".into(), artists: vec![model::ArtistRef { name: "Sonder Ensemble".into(), source_id: Some("ensemble".into()), spotify_uri: None }], release_date: Some("2026-01-01".into()), artwork_url: Some(url.into()), track_count: Some(30) }, (0..30).map(track).collect()))).unwrap();
                }
                Scene::ReadmeGlaive | Scene::ReadmeGlaiveDocked => {
                    let path = std::env::var("CADENCE_README_FIXTURE").expect("README fixture path");
                    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                    let artist: model::Artist = serde_json::from_value(value["artist"].clone()).unwrap();
                    let tracks: Vec<model::Track> = serde_json::from_value(value["tracks"].clone()).unwrap();
                    let albums: Vec<model::Album> = serde_json::from_value(value["albums"].clone()).unwrap();
                    for artwork in value["artworks"].as_array().unwrap() {
                        let path = artwork["path"].as_str().unwrap();
                        let mut pixels = image::open(path).unwrap().to_rgba8();
                        for pixel in pixels.pixels_mut() { pixel.0.swap(0, 2); }
                        services::AppServices::image_cache(cx).update(cx, |cache, _| cache.seed_artist_fixture(artwork["url"].as_str().unwrap(), Arc::new(gpui_kit::RenderImage::new([image::Frame::new(pixels)]))));
                    }
                    workspace.open_artist(model::ArtistRef { name: artist.name.clone(), source_id: Some(artist.source_id.clone()), spotify_uri: artist.spotify_uri.clone() }, Route::LikedSongs, cx);
                    let BackendCommand::LoadArtist { respond, .. } = backend.commands.try_recv().unwrap() else { panic!() };
                    respond.send(Ok((artist, tracks.clone(), albums.into()))).unwrap();
                    // Optional extras: a listener count, a sidebar of playlists
                    // and another song playing.
                    if let Some(listeners) = value["listeners"].as_u64() {
                        workspace.artist.update(cx, |artist, cx| artist.fixture_monthly_listeners(listeners, cx));
                    }
                    if !value["playlists"].is_null() {
                        let playlists = serde_json::from_value(value["playlists"].clone()).unwrap();
                        workspace.library.update(cx, |library, cx| { library.handle_backend_event(BackendEvent::LibraryLoaded { generation: 0, liked_tracks: tracks.clone(), playlists }, 0, cx); });
                        workspace.toolbar.update(cx, |toolbar, cx| toolbar.clear_whats_new_badge(cx));
                    }
                    let playing: model::Track = serde_json::from_value(value["playing"].clone()).unwrap_or_else(|_| tracks[0].clone());
                    services::AppServices::player(cx).update(cx, |player, cx| {
                        player.handle_backend_event(BackendEvent::PlaybackSnapshotLoaded { current: playing.clone(), next: tracks[1..].to_vec(), position_ms: 92_000 }, cx);
                        player.handle_backend_event(BackendEvent::Playing { spotify_uri: playing.spotify_uri.clone().unwrap_or_default() }, cx);
                    });
                }
                Scene::TrackCredits => {
                    let mut full = super::interactions::credited_track();
                    full.title = "Multiple credited artists".into();
                    full.album = "Grease".into();
                    let mut partial = track(1);
                    partial.title = "Credits with incomplete older metadata".into();
                    partial.artist = "Tiffany Day, glaive".into();
                    partial.artists = vec![model::ArtistRef { name: "glaive".into(), source_id: Some("glaive-id".into()), spotify_uri: None }];
                    partial.album_ref = full.album_ref.clone();
                    workspace.library.update(cx, |library, cx| { library.handle_backend_event(BackendEvent::LibraryLoaded { generation: 0, liked_tracks: vec![full, partial], playlists: vec![] }, 0, cx); });
                }
                Scene::TrackMenuPlaylists | Scene::SidebarPlaylistMenu | Scene::DeletePlaylistDialog => {
                    let playlists = ["Late night drive", "Gym", "Sunday morning", "Road trip 2026"].iter().enumerate().map(|(index, name)| model::Playlist {
                        provider: model::Provider::Spotify, source_id: format!("mine-{index}"), name: (*name).into(), owner: "You".into(), track_count: 12 + index as u32, artwork_url: None,
                    }).collect();
                    workspace.library.update(cx, |library, cx| { library.handle_backend_event(BackendEvent::LibraryLoaded { generation: 0, liked_tracks: (0..4).map(track).collect(), playlists }, 0, cx); });
                }
                Scene::PlaylistsLoading => {
                    workspace.library.update(cx, |library, cx| library.clear(cx));
                    workspace.navigate(Route::Playlists, cx);
                }
                Scene::PlaylistDenied | Scene::PlaylistTracks | Scene::PlaylistXray | Scene::PlaylistMore | Scene::PlaylistHover | Scene::PlaylistZoomSmall | Scene::PlaylistZoomLarge | Scene::PlaylistCollapsed | Scene::PlaylistTooltip | Scene::PlaylistTail | Scene::PinnedPlaylist => {
                    let artwork_url = "https://fixtures.invalid/sidebar-cover.png";
                    let cover = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([45 + (x*2) as u8, 50 + (y*2) as u8, 160, 255]));
                    services::AppServices::image_cache(cx).update(cx, |cache, _| cache.seed_artist_fixture(artwork_url, Arc::new(gpui_kit::RenderImage::new([image::Frame::new(cover)]))));
                    if matches!(scene, Scene::PlaylistZoomSmall | Scene::PlaylistZoomLarge) {
                        let percent = if matches!(scene, Scene::PlaylistZoomSmall) { 70 } else { 130 };
                        appearance::Appearance::set_ui_zoom(crate::storage::UiZoom::from_percent(percent).unwrap(), cx).unwrap();
                    }
                    let playlists: Vec<_> = (0..200).map(|index| model::Playlist {
                        provider: model::Provider::Spotify, source_id: format!("fixture-playlist-{index}"),
                        name: if index == 0 { "A playlist with an especially long title that must stay within the sidebar".into() } else { format!("Playlist {}", index + 1).into() },
                        owner: "Sonder Ensemble".into(), track_count: 1000, artwork_url: (index % 2 == 0).then(|| artwork_url.into()),
                    }).collect();
                    let selected = playlists[0].clone();
                    let pins = if matches!(scene, Scene::PinnedPlaylist) { vec![playlists[1].clone(), playlists[3].clone()] } else { vec![] };
                    workspace.library.update(cx, |library, cx| {
                        library.handle_backend_event(BackendEvent::LibraryLoaded { generation: 0, liked_tracks: vec![track(0)], playlists }, 0, cx);
                        if !pins.is_empty() { library.handle_backend_event(BackendEvent::LocalStateLoaded { favorites: vec![], pinned_playlists: pins, recently_played: vec![] }, 0, cx); }
                    });
                    if matches!(scene, Scene::PlaylistCollapsed | Scene::PlaylistTooltip) { workspace.sidebar.update(cx, |sidebar, cx| sidebar.set_collapsed(true, cx)); }
                    workspace.load_playlist(selected, cx);
                    workspace.navigate(Route::Playlist, cx);
                    match backend.commands.try_recv().expect("playlist request") {
                        BackendCommand::LoadPlaylist { respond, .. } => {
                            if matches!(scene, Scene::PlaylistDenied) {
                                respond.send(Err(anyhow::anyhow!("Spotify denied access to this playlist. Development Mode apps can read tracks only in playlists you own or collaborate on. Save a copy to your library in Spotify, then open that copy here"))).unwrap();
                            } else { respond.send(Ok(model::PlaylistTrackPage { source_offsets: vec![], tracks: (0..15).map(track).collect(), next_offset: Some(15), total: 1000 })).unwrap(); }
                        }
                        _ => panic!("expected playlist request"),
                    }
                }
                Scene::SearchArtists | Scene::SearchGalleryScrolled => {
                    workspace.search.update(cx, |search, cx| {
                        search.set_query("gla".into(), cx);
                        search.submit(cx);
                    });
                    workspace.navigate(Route::Search, cx);
                    let BackendCommand::SearchCatalog { respond, .. } = backend.commands.try_recv().unwrap() else { panic!("search request") };
                    respond.send(Ok(super::gallery_results())).unwrap();
                }
                Scene::Home | Scene::HomeFriday | Scene::HomePermission | Scene::IntroGlow | Scene::IntroClick | Scene::IntroOpen => {
                    workspace.navigate(Route::Home, cx);
                    let BackendCommand::LoadHome { respond, .. } = backend.commands.try_recv().unwrap() else { panic!("home request") };
                    let BackendCommand::LoadNewReleases { respond: releases } = backend.commands.try_recv().unwrap() else { panic!("new releases request") };
                    if matches!(scene, Scene::HomePermission) {
                        respond.send(Err(model::HomePermissionMissing.into())).unwrap();
                        releases.send(Err(model::HomePermissionMissing.into())).unwrap();
                    } else {
                        releases.send(Ok(super::gallery_results().albums.into_iter().take(5).map(|mut album| { album.release_date = Some("2026-11-07".into()); album }).collect())).unwrap();
                        respond.send(Ok(model::HomeData {
                            artists: (0..7).map(|index| model::Artist { picture_url: None, genres: Vec::new(),
                                provider: model::Provider::Spotify,
                                source_id: format!("top-{index}"),
                                spotify_uri: None,
                                name: ["glaive", "Glass Animals", "Glasser", "Gladys Knight", "Glass Beams", "Glaive Jr", "Glasvegas"][index].into(),
                                artwork_url: None,
                            }).collect(),
                        })).unwrap();
                        // The all-time chart, in another order, so some artists rise and some fall.
                        let all_time: Vec<model::Artist> = [1, 0, 4, 2, 3, 6, 5].into_iter().map(|index: usize| model::Artist { picture_url: None, genres: Vec::new(),
                            provider: model::Provider::Spotify,
                            source_id: format!("top-{index}"),
                            spotify_uri: None,
                            name: "".into(),
                            artwork_url: None,
                        }).collect();
                        crate::app::top_listening::TopListening::existing(cx).update(cx, |top, cx| top.seed(model::HomeRange::AllTime, all_time, cx));
                        let mix = |name: &str, description: &str, id: &str| model::HomeMix {
                            playlist: model::Playlist {
                                provider: model::Provider::Spotify,
                                source_id: id.to_owned(),
                                name: name.to_owned().into(),
                                owner: "Spotify".into(),
                                track_count: 0,
                                artwork_url: None,
                            },
                            description: Some(description.to_owned()),
                        };
                        let mut mixes = model::HomeMixes {
                            made_for_you: vec![
                                mix("glaive Mix", "glaive, Ericdoa, 2hollis and more", "37i9dQZF1E3aaaaaaaaaa1"),
                                mix("Late night Mix", "Quiet songs for after midnight", "37i9dQZF1E3aaaaaaaaaa2"),
                                mix("On repeat", "Songs you keep coming back to", "37i9dQZF1E3aaaaaaaaaa3"),
                                mix("Throwback Mix", "What you played a year ago", "37i9dQZF1E3aaaaaaaaaa4"),
                            ],
                            top_mixes: vec![
                                mix("Top mix 1", "Ericdoa, brakence, midwxst", "37i9dQZF1E3aaaaaaaaaa5"),
                                mix("Top mix 2", "glaive, underscores, jane remover", "37i9dQZF1E3aaaaaaaaaa6"),
                                mix("Top mix 3", "Quiet pop and slow beats", "37i9dQZF1E3aaaaaaaaaa7"),
                                mix("Top mix 4", "Fast, loud, and short", "37i9dQZF1E3aaaaaaaaaa8"),
                            ],
                        };
                        if matches!(scene, Scene::HomeFriday) {
                            mixes.made_for_you.insert(0, mix("Release Radar", "Catch all the latest music from artists you follow, plus new singles picked for you.", "37i9dQZEVXbrKVayv60p6J"));
                            workspace.home.update(cx, |home, cx| home.fixture_friday(true, cx));
                        }
                        workspace
                            .home
                            .update(cx, |home, cx| home.fixture_mixes(mixes.clone(), cx));
                        // Home's request for the mixes gets the same answer;
                        // nothing else is asked for while a scene is photographed.
                        while let Ok(command) = backend.commands.try_recv() {
                            if let BackendCommand::LoadMadeForYou { respond, .. } = command {
                                respond.send(Ok(mixes.clone())).unwrap();
                            }
                        }
                        // The first-launch intro, held at one moment of its 2.3 s.
                        let intro_at = match scene {
                            Scene::IntroGlow => Some(600. / 2300.),
                            Scene::IntroClick => Some(1130. / 2300.),
                            Scene::IntroOpen => Some(1550. / 2300.),
                            _ => None,
                        };
                        if let Some(progress) = intro_at {
                            workspace.intro = Some(cx.new(|_| launch_intro::LaunchIntro::frozen(progress)));
                        }
                    }
                }
                Scene::PlaybackPending => { services::AppServices::player(cx).update(cx, |player, cx| player.set_loading(true, cx)); }
                Scene::StreamingRefused | Scene::PlaybackNotConnected | Scene::PlaybackApproval => {
                    let event = match scene {
                        Scene::StreamingRefused => BackendEvent::StreamingRefused,
                        Scene::PlaybackNotConnected => BackendEvent::PlaybackConnectFailed(
                            "could not refresh librespot playback credentials: invalid_grant: Refresh token revoked".into(),
                        ),
                        _ => BackendEvent::PlaybackApprovalRequested {
                            url: "https://accounts.spotify.com/authorize".into(),
                        },
                    };
                    services::AppServices::player(cx).update(cx, |player, cx| {
                        player.handle_backend_event(event, cx);
                    });
                    // The refused account also pauses the song it was opening.
                    while backend.commands.try_recv().is_ok() {}
                }
                Scene::SoloistSetupKey | Scene::SoloistSetupPairing => {
                    workspace.open_soloist_setup(cx);
                    workspace.soloist_setup_step(
                        if matches!(scene, Scene::SoloistSetupKey) {
                            crate::soloist::Step::NeedKey
                        } else {
                            crate::soloist::Step::Pairing
                        },
                        cx,
                    );
                    // Opening it asked the backend whether a key is saved.
                    while backend.commands.try_recv().is_ok() {}
                }
                Scene::ShuffleOn => { services::AppServices::player(cx).update(cx, |player, cx| player.toggle_shuffle(cx)); }
                Scene::UpdateAvailable => {
                    workspace.sidebar.update(cx, |sidebar, cx| {
                        sidebar.set_update(Some(crate::app::sidebar::UpdateOffer::Available("9.9.9".into())), cx)
                    });
                }
                Scene::WhatsNew => workspace.open_whats_new(cx),
                Scene::Profile | Scene::ProfileLoading | Scene::ProfileEmpty | Scene::ProfileScrolled => {
                    workspace.navigate(Route::Profile, cx);
                    workspace.profile.update(cx, |page, cx| match scene {
                        Scene::ProfileLoading => page.seed_loading(cx),
                        Scene::ProfileEmpty => page.seed(model::ProfileData { recent_hours: Some(Vec::new()), ..Default::default() }, cx),
                        _ => page.seed(profile_data(), cx),
                    });
                }
                Scene::Settings
                | Scene::SettingsAutoplayOff
                | Scene::SettingsPlayback
                | Scene::SettingsCache
                | Scene::SettingsVoice
                | Scene::SettingsAudio
                | Scene::SettingsAudioShaped
                | Scene::SettingsVisual
                | Scene::SettingsThemes => {
                    workspace.open_settings(cx);
                    if matches!(scene, Scene::SettingsAudioShaped) {
                        services::AppServices::apply_equalizer(
                            crate::equalizer::Settings {
                                enabled: true,
                                steps: [10, 4, -4, 6, 8],
                            },
                            false,
                            cx,
                        );
                    }
                    if matches!(scene, Scene::SettingsPlayback) {
                        workspace.settings.update(cx, |settings, cx| {
                            settings.show_playback_with(
                                vec![
                                    "Speakers (Realtek High Definition Audio)".into(),
                                    "Headphones (WH-1000XM5 Hands-Free AG Audio)".into(),
                                    "DELL U2723QE (NVIDIA High Definition Audio)".into(),
                                    "Line 1 (Virtual Audio Cable)".into(),
                                    "Speakers (USB Audio DAC)".into(),
                                    "Realtek HD Audio 2nd output".into(),
                                    "OBS Virtual Output".into(),
                                    "Bluetooth Speaker (JBL Flip 6 Stereo)".into(),
                                    "CABLE Input (VB-Audio Virtual Cable)".into(),
                                    "Focusrite USB Audio".into(),
                                    "Digital Audio (S/PDIF) (High Definition Audio Device)".into(),
                                    "A deliberately very long output device name that no sane driver would ever report but a stress test should still survive".into(),
                                ],
                                200.,
                                cx,
                            )
                        });
                    }
                    if matches!(scene, Scene::SettingsAutoplayOff) {
                        services::AppServices::set_autoplay(false, cx)
                            .expect("settings store")
                            .expect("save autoplay");
                        workspace.settings.update(cx, |_, cx| cx.notify());
                    }
                }
                Scene::LocalFiles | Scene::LinkEmpty | Scene::LinkFound | Scene::LinkSaving | Scene::SettingsLocalFiles => {
                    let tracks = super::local_library();
                    // Embedded artwork, seeded like any other cover.
                    let cover = image::RgbaImage::from_fn(64, 64, |x, y| {
                        image::Rgba([170 - (y * 2) as u8, 120 + x as u8, 96, 255])
                    });
                    services::AppServices::image_cache(cx).update(cx, |cache, _| {
                        cache.seed_artist_fixture(
                            tracks[0].artwork_url.as_ref().unwrap(),
                            Arc::new(gpui_kit::RenderImage::new([image::Frame::new(cover)])),
                        )
                    });
                    // The requests go out from a task; they are answered once
                    // the window has settled.
                    workspace.library.update(cx, |library, cx| {
                        library.open_local_files(super::local_folders(), cx)
                    });
                    if !matches!(scene, Scene::SettingsLocalFiles) {
                        services::AppServices::player(cx).update(cx, |player, cx| {
                            player.handle_backend_event(
                                BackendEvent::PlaybackSnapshotLoaded {
                                    current: tracks[0].clone(),
                                    next: tracks[1..].to_vec(),
                                    position_ms: 72_000,
                                },
                                cx,
                            );
                        });
                        workspace.navigate(Route::LocalFiles, cx);
                    } else {
                        workspace.open_settings(cx);
                        workspace
                            .settings
                            .update(cx, |settings, cx| settings.show_local_files(cx));
                    }
                }
                Scene::Lyrics
                | Scene::NowPlaying
                | Scene::LyricsAhead
                | Scene::LyricsBehind
                | Scene::LyricsBar
                | Scene::NowPlayingAhead => {
                    services::AppServices::player(cx).update(cx, |player, cx| {
                        player.handle_backend_event(
                            BackendEvent::PlaybackSnapshotLoaded {
                                current: track(0),
                                next: vec![track(1)],
                                position_ms: 72_000,
                            },
                            cx,
                        );
                    });
                    workspace.player_bar.update(cx, |bar, cx| {
                        if matches!(scene, Scene::NowPlaying | Scene::NowPlayingAhead) {
                            bar.show_now_playing(cx);
                        } else {
                            bar.set_lyrics_open(true, cx);
                        }
                    });
                    cx.notify();
                }
                Scene::Queue { open, .. } => {
                    workspace
                        .player_bar
                        .update(cx, |bar, cx| bar.set_queue_open(open, cx));
                    cx.notify();
                }
                _ => {}
            });
        });
        handle
    };
    if matches!(scene, Scene::DialLong | Scene::DialEmpty) {
        cx.update(|cx| {
            services::AppServices::player(cx).update(cx, |player, cx| {
                if matches!(scene, Scene::DialEmpty) {
                    player.clear(cx);
                } else {
                    let mut long = track(0);
                    long.duration_ms = 3_753_000;
                    player.handle_backend_event(
                        BackendEvent::PlaybackSnapshotLoaded {
                            current: long,
                            next: Vec::new(),
                            position_ms: 0,
                        },
                        cx,
                    );
                }
            });
        });
    }
    cx.update_window(handle.into(), |_, window, _| window.activate_window())
        .expect("activate fixture window");
    settle(&mut cx, handle.into());
    if let Scene::Apple(scene) = scene {
        use crate::app::apple::library_model::{Chip, Choices};
        let choices = Choices::default();
        let view = match scene {
            AppleScene::Albums => Some((
                Choices {
                    chip: Chip::Albums,
                    ..choices
                },
                None,
            )),
            AppleScene::Artists => Some((
                Choices {
                    chip: Chip::Artists,
                    ..choices
                },
                None,
            )),
            AppleScene::List => Some((
                Choices {
                    list: true,
                    ..choices
                },
                None,
            )),
            AppleScene::Find => Some((choices, Some("zz"))),
            _ => None,
        };
        if let (Some((choices, find)), Some(workspace)) = (view, &main_workspace) {
            cx.update_window(handle.into(), |_, window, cx| {
                workspace.update(cx, |workspace: &mut Workspace, cx| {
                    workspace.sidebar.update(cx, |sidebar, cx| {
                        sidebar.fixture_view(choices, find, window, cx)
                    });
                });
            })
            .expect("set the library's view");
            settle(&mut cx, handle.into());
        }
    }
    // Requests a scene leaves unanswered, kept so their replies stay pending.
    let mut held_commands = Vec::new();
    match scene {
        Scene::AlbumMore => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("album-more", cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::AlbumReview => {
            // Two tracks locked in, the third open with a rating chosen.
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("album-more", cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("album-review", cx)
            })
            .unwrap();
            let _ = backend.commands.try_recv();
            settle(&mut cx, handle.into());
            for stars in [4usize, 5] {
                // The song has been heard, so it can be rated.
                let workspace = main_workspace.clone().unwrap();
                cx.update(|cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace
                            .album
                            .update(cx, |album, cx| album.hear_review_track(cx))
                    })
                });
                settle(&mut cx, handle.into());
                cx.update_window(handle.into(), |_, window, cx| {
                    window.click(("review-star", stars), cx);
                    window.click("review-lock-in", cx);
                })
                .unwrap();
                settle(&mut cx, handle.into());
            }
            let workspace = main_workspace.clone().unwrap();
            cx.update(|cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace
                        .album
                        .update(cx, |album, cx| album.hear_review_track(cx))
                })
            });
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("review-star", 3usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::TrackCredits => {
            cx.update_window(handle.into(), |_, window, cx| {
                window
                    .within(("spotify-track", 0usize))
                    .hover(("track-artist", 1usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PinnedPlaylist => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("sidebar-playlist", 2usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
            let BackendCommand::LoadPlaylist { respond, .. } = backend.commands.try_recv().unwrap()
            else {
                panic!("recent playlist")
            };
            respond
                .send(Ok(model::PlaylistTrackPage {
                    tracks: (0..15).map(track).collect(),
                    source_offsets: vec![],
                    next_offset: Some(15),
                    total: 1000,
                }))
                .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                let bounds = window.find("track-scroll-viewport").bounds();
                window.dispatch_event(
                    MouseMoveEvent {
                        position: point(bounds.right() - px(8.), bounds.top() + px(8.)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                assert!(
                    window.find(("pinned-playlist", 3usize)).bounds().top()
                        < window.find(("sidebar-playlist", 2usize)).bounds().top()
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SkipCard => {
            cx.update_window(handle.into(), |_, window, cx| window.hover("next", cx))
                .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::VolumeDrag => {
            // The slider held at 60%, as while someone drags it.
            cx.update_window(handle.into(), |_, window, cx| {
                // The compact layout has no slider to hold.
                let Some(slider) = window.try_find("volume-slider") else {
                    return;
                };
                let slider = slider.bounds();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position: point(slider.left() + slider.size.width * 0.6, slider.center().y),
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::Home | Scene::HomeFriday | Scene::SettingsPlayback => {
            // The pointer over the page, as when someone reaches for the scrollbar.
            let page = if matches!(scene, Scene::Home | Scene::HomeFriday) {
                "home-scroll"
            } else {
                "settings-page"
            };
            cx.update_window(handle.into(), |_, window, cx| {
                let bounds = window.find(page).bounds();
                window.dispatch_event(
                    MouseMoveEvent {
                        position: point(bounds.right() - px(8.), bounds.center().y),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::ProfileScrolled => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position: window.find("profile-page").bounds().center(),
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-20000.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, _| {
                // The last artist and the footnote must be reachable.
                let last = window.find(("profile-artist", 4usize)).bounds();
                let viewport = window.find("profile-page").bounds();
                assert!(
                    last.top() >= viewport.top() && last.bottom() <= viewport.bottom(),
                    "last artist row is not reachable"
                );
            })
            .unwrap();
        }
        Scene::SearchGalleryScrolled => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position: window.find("search-scroll").bounds().center(),
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-20000.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, _| {
                // Albums are the last section; the end of the page must show them.
                let last = window.find(("search-album", 3usize)).bounds();
                let viewport = window.find("search-scroll").bounds();
                assert!(
                    last.top() >= viewport.top() && last.bottom() <= viewport.bottom(),
                    "last Gallery album is not reachable"
                );
            })
            .unwrap();
        }
        Scene::SettingsAudio | Scene::SettingsAudioShaped => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("settings-tab", 3usize), cx);
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find("settings-page").bounds().center();
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                        modifiers: Default::default(),
                        touch_phase: gpui_kit::TouchPhase::Moved,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SettingsThemes => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("settings-tab", 1usize), cx);
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SettingsAutoplayOff => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("settings-tab", 3usize), cx);
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SettingsVoice => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("settings-tab", 4usize), cx);
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SettingsCache => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("settings-tab", 5usize), cx);
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find("settings-page").bounds().center();
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                        modifiers: Default::default(),
                        touch_phase: gpui_kit::TouchPhase::Moved,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::ArtistPageLoading | Scene::ArtistPageFailure => {
            for _ in 0..4 {
                cx.update_window(handle.into(), |_, window, cx| {
                    window.dispatch_event(
                        gpui_kit::ScrollWheelEvent {
                            position: point(px(700.), px(400.)),
                            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                })
                .unwrap();
                settle(&mut cx, handle.into());
            }
            let BackendCommand::LoadArtistAlbums {
                offset: 8 | 10,
                respond,
                ..
            } = backend
                .commands
                .try_recv()
                .expect("visible discography requests next page")
            else {
                panic!("discography page request")
            };
            if matches!(scene, Scene::ArtistPageFailure) {
                respond
                    .send(Err(anyhow::anyhow!("Fixture network interruption")))
                    .unwrap();
            } else {
                // Keep a live sender so the screenshot captures pending work.
                _pending_artist_page = Some(respond);
            }
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, _| {
                let footer = window.find("artist-discography-footer").bounds();
                assert!(footer.bottom() <= window.viewport_size().height);
            })
            .unwrap();
        }
        Scene::ArtistDiscography | Scene::ArtistShelves | Scene::ReadmeGlaiveDocked => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find(("spotify-track", 0usize)).bounds().center();
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-450.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| window.hover("account", cx))
                .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::Credits => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find(("spotify-track", 1usize)).bounds().center();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                window.click(("track-menu-credits", 1usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
            // Invented names, in the order the dialog lists roles.
            let person = |name: &str, detail: Option<&str>| crate::credits::Person {
                name: name.to_owned(),
                detail: detail.map(str::to_owned),
            };
            let role = |label: &str, people: Vec<crate::credits::Person>| crate::credits::Role {
                label: label.to_owned(),
                people,
            };
            let credits = crate::credits::Credits {
                roles: vec![
                    role(
                        "Written by",
                        vec![person("Ana Lind", None), person("Jonas Weir", None)],
                    ),
                    role("Produced by", vec![person("Mara Quinn", None)]),
                    role("Mixed by", vec![person("Theo Park", None)]),
                    role("Mastered by", vec![person("Ines Alder", None)]),
                    role(
                        "Vocals",
                        vec![person("Ana Lind", Some("lead vocals, background vocals"))],
                    ),
                    role(
                        "Performed by",
                        vec![
                            person("Jonas Weir", Some("guitar, piano")),
                            person("Sol Marek", Some("drums (drum set)")),
                        ],
                    ),
                ],
            };
            let mut answered = false;
            while let Ok(command) = backend.commands.try_recv() {
                match command {
                    BackendCommand::LoadCredits { respond, .. } => {
                        respond.send(Ok(credits.clone())).unwrap();
                        answered = true;
                    }
                    other => held_commands.push(other),
                }
            }
            assert!(answered, "opening the credits asks for them");
            settle(&mut cx, handle.into());
        }
        Scene::CreatePlaylist => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("sidebar-create-playlist", cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::AlbumScrolled => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position: window.find(("spotify-track", 3usize)).bounds().center(),
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-420.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SettingsVisual => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position: window.find("settings-page").bounds().center(),
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-300.))),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::SidebarPlaylistMenu
        | Scene::DeletePlaylistDialog
        | Scene::Apple(AppleScene::DeletePlaylist) => {
            cx.update_window(handle.into(), |_, window, cx| {
                // The first entry in Apple's library is a pinned playlist.
                let row = if matches!(scene, Scene::Apple(_)) {
                    ("apple-library-entry", 0usize)
                } else {
                    ("sidebar-playlist", 1usize)
                };
                let position = window.find(row).bounds().center();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            if !matches!(scene, Scene::SidebarPlaylistMenu) {
                cx.update_window(handle.into(), |_, window, cx| {
                    window.click("sidebar-playlist-delete", cx)
                })
                .unwrap();
                settle(&mut cx, handle.into());
            }
        }
        Scene::TrackMenuPlaylists => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find(("spotify-track", 1usize)).bounds().center();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                window.hover(("track-menu-playlist", 1usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::TrackMenu => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find(("spotify-track", 1usize)).bounds().center();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::TrackIndexHover => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.hover(("spotify-track", 1usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::TrackHover => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.hover(("spotify-track", 1usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PlaylistMore => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("playlist-more", cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PlaylistXray => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("playlist-more", cx)
            })
            .unwrap();
            cx.update_window(handle.into(), |_, window, cx| {
                window.click("playlist-xray", cx)
            })
            .unwrap();
            let BackendCommand::LoadAudioFeatures { track_ids, respond } =
                backend.commands.try_recv().expect("song details request")
            else {
                panic!("expected a song details request")
            };
            let keys = [(9, 0), (4, 1), (0, 1), (7, 0), (2, 1)];
            respond
                .send(Ok(track_ids
                    .iter()
                    .enumerate()
                    .map(|(index, id)| {
                        let (key, mode) = keys[index % keys.len()];
                        (
                            id.clone(),
                            crate::xray::AudioFeatures {
                                tempo: 96. + (index as f32 * 7.3) % 50.,
                                key,
                                mode,
                                energy: 0.25 + (index as f32 * 0.17) % 0.7,
                                loudness: -8.,
                                danceability: 0.6,
                                valence: 0.5,
                            },
                        )
                    })
                    .collect()))
                .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PlaylistTail => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find(("spotify-track", 1usize)).bounds().center();
                window.dispatch_event(
                    gpui_kit::ScrollWheelEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                        modifiers: Default::default(),
                        touch_phase: gpui_kit::TouchPhase::Moved,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PlaylistTooltip => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.hover(("sidebar-playlist", 0usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::PlaylistHover => {
            cx.update_window(handle.into(), |_, window, cx| {
                window.hover(("sidebar-playlist", 0usize), cx)
            })
            .unwrap();
            settle(&mut cx, handle.into());
        }
        Scene::ArtistMenu | Scene::Apple(AppleScene::Account) => {
            cx.update_window(handle.into(), |_, window, cx| {
                let position = window.find("account").bounds().center();
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .expect("open artist account menu");
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, _| {
                assert!(window.find("account-profile").bounds().size.height > px(0.));
            })
            .expect("artist menu is visible over backdrop");
        }
        Scene::SearchEntered | Scene::CachedSearch | Scene::SearchLive | Scene::SearchEmpty => {
            press_key(
                &mut cx,
                handle.into(),
                if cfg!(target_os = "macos") {
                    "cmd-k"
                } else {
                    "ctrl-k"
                },
            );
            for character in (if matches!(scene, Scene::CachedSearch | Scene::SearchLive) {
                "Song"
            } else {
                "Blue Train"
            })
            .chars()
            {
                press_key(&mut cx, handle.into(), &character.to_string());
            }
            if matches!(scene, Scene::SearchLive) {
                // Typing pauses, and Spotify answers the live lookup.
                cx.advance_clock(Duration::from_millis(700));
                settle(&mut cx, handle.into());
                let mut answered = false;
                while let Ok(command) = backend.commands.try_recv() {
                    match command {
                        BackendCommand::SearchCatalog { respond, .. } => {
                            respond.send(Ok(super::gallery_results())).unwrap();
                            answered = true;
                        }
                        other => held_commands.push(other),
                    }
                }
                assert!(answered, "a pause in typing asks Spotify");
                settle(&mut cx, handle.into());
            }
            if matches!(scene, Scene::SearchEmpty) {
                // Return submits the search and Spotify finds nothing.
                press_key(&mut cx, handle.into(), "enter");
                settle(&mut cx, handle.into());
                let mut answered = false;
                while let Ok(command) = backend.commands.try_recv() {
                    match command {
                        BackendCommand::SearchCatalog { respond, .. } => {
                            respond.send(Ok(Default::default())).unwrap();
                            answered = true;
                        }
                        other => held_commands.push(other),
                    }
                }
                assert!(answered, "Return asks Spotify");
                settle(&mut cx, handle.into());
            }
            if matches!(scene, Scene::CachedSearch) {
                cx.update(|cx| {
                    main_workspace
                        .as_ref()
                        .unwrap()
                        .update(cx, |workspace, cx| {
                            workspace
                                .toolbar
                                .update(cx, |toolbar, cx| toolbar.seed_cached_suggestions(cx));
                        });
                });
                settle(&mut cx, handle.into());
            }
        }
        Scene::QueueFocus { open } => {
            press_key(
                &mut cx,
                handle.into(),
                if cfg!(target_os = "macos") {
                    "cmd-k"
                } else {
                    "ctrl-k"
                },
            );
            tab_to(&mut cx, handle.into(), "queue-toggle");
            if open {
                press_key(&mut cx, handle.into(), "space");
            }
        }
        Scene::SetupFilled => {
            for character in "0123456789abcdef0123456789abcdef".chars() {
                press_key(&mut cx, handle.into(), &character.to_string());
            }
        }
        Scene::Lyrics
        | Scene::NowPlaying
        | Scene::LyricsAhead
        | Scene::LyricsBehind
        | Scene::LyricsBar
        | Scene::NowPlayingAhead
        | Scene::Apple(AppleScene::Silent) => {
            // Invented words, timed so the song's 1:12 falls on the middle line.
            let lyrics = crate::lyrics::parse_synced(
                "[00:20.00]Harbour lights are low tonight\n[00:26.00]The tide keeps count of what we lost\n[00:50.00]Paper boats on silver water\n[00:56.00]Drifting where the shoreline crossed\n[01:02.00]Hold the line, don't let it fray\n[01:08.00]Morning finds us on the sand\n[01:14.00]Salt and glass and slow return\n[01:20.00]Every wave a steady hand\n[01:26.00]We were never really lost\n[01:32.00]Only turning toward the sea\n[01:38.00]Sing it back and let it show",
            );
            let mut answered = false;
            while let Ok(command) = backend.commands.try_recv() {
                match command {
                    BackendCommand::LoadLyrics { respond, .. } => {
                        let words = if matches!(scene, Scene::Apple(_)) {
                            crate::lyrics::parse_synced("")
                        } else {
                            lyrics.clone()
                        };
                        respond.send(Ok(words)).unwrap();
                        answered = true;
                    }
                    other => held_commands.push(other),
                }
            }
            assert!(answered, "the open lyrics ask for the song's words");
            // The column places itself over a few frames; let it settle on the
            // current line before anyone scrolls it.
            for _ in 0..6 {
                settle(&mut cx, handle.into());
            }
            match scene {
                Scene::LyricsAhead | Scene::NowPlayingAhead | Scene::LyricsBehind => {
                    let pixels = if matches!(scene, Scene::LyricsBehind) {
                        480.
                    } else {
                        -300.
                    };
                    cx.update_window(handle.into(), |_, window, cx| {
                        window.dispatch_event(
                            gpui_kit::ScrollWheelEvent {
                                position: window.find("lyrics-scroll").bounds().center(),
                                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(pixels))),
                                ..Default::default()
                            }
                            .to_platform_input(),
                            cx,
                        );
                    })
                    .unwrap();
                    for _ in 0..3 {
                        settle(&mut cx, handle.into());
                    }
                }
                Scene::LyricsBar => {
                    cx.update_window(handle.into(), |_, window, cx| {
                        let lines = window.find("lyrics-scroll").bounds();
                        let x = lines.right() - px(8.);
                        window.drag(
                            point(x, lines.center().y),
                            point(x, lines.center().y + px(200.)),
                            cx,
                        );
                    })
                    .unwrap();
                    for _ in 0..3 {
                        settle(&mut cx, handle.into());
                    }
                }
                _ => settle(&mut cx, handle.into()),
            }
        }
        Scene::LocalFiles
        | Scene::LinkEmpty
        | Scene::LinkFound
        | Scene::LinkSaving
        | Scene::SettingsLocalFiles => {
            // The saved index, then a rescan that finds the same files.
            let mut answered = 0;
            for _ in 0..4 {
                while let Ok(command) = backend.commands.try_recv() {
                    match command {
                        BackendCommand::LoadLocalFiles { respond, .. } => {
                            respond
                                .send(Ok(crate::local_files::LocalLibrary {
                                    tracks: super::local_library(),
                                    unreadable: 0,
                                    truncated: false,
                                }))
                                .unwrap();
                            answered += 1;
                        }
                        // Anything else stays pending, as in other scenes.
                        other => held_commands.push(other),
                    }
                }
                settle(&mut cx, handle.into());
            }
            assert_eq!(answered, 2, "the saved index and one rescan");
            if matches!(
                scene,
                Scene::LinkEmpty | Scene::LinkFound | Scene::LinkSaving
            ) {
                cx.update_window(handle.into(), |_, window, cx| {
                    window.click("local-files-link", cx)
                })
                .unwrap();
                settle(&mut cx, handle.into());
                let workspace = main_workspace.clone().unwrap();
                let popover = cx.update(|cx| {
                    workspace
                        .read(cx)
                        .local_files
                        .read(cx)
                        .link_popover()
                        .expect("the popover opened")
                });
                let probe = |title: &str, artist: &str| crate::link_download::Probe {
                    title: title.into(),
                    artist: Some(artist.into()),
                    duration_secs: Some(221.),
                    site: "example.com".into(),
                    ..Default::default()
                };
                let folder = super::local_folders()[0].clone();
                if matches!(scene, Scene::LinkFound) {
                    let found = "https://example.com/ana-lind/harbour-lights-live";
                    let refused = "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC";
                    cx.update(|cx| {
                        services::AppServices::link_downloads(cx).update(cx, |downloads, _| {
                            downloads.fixture_probe(
                                found,
                                link_downloads::ProbeState::Found(probe(
                                    "Harbour Lights (Live)",
                                    "Ana Lind",
                                )),
                            );
                            downloads.fixture_probe(
                                refused,
                                link_downloads::ProbeState::Failed(
                                    crate::link_download::refusal(refused).unwrap(),
                                ),
                            );
                        });
                    });
                    cx.update_window(handle.into(), |_, window, cx| {
                        popover.update(cx, |popover, cx| {
                            popover.fixture_type(&format!("{found} {refused}"), window, cx)
                        })
                    })
                    .unwrap();
                }
                if matches!(scene, Scene::LinkSaving) {
                    cx.update(|cx| {
                        services::AppServices::link_downloads(cx).update(cx, |downloads, _| {
                            let url = "https://example.com/song";
                            downloads.fixture_item(
                                url,
                                probe("Salt and Glass", "Ana Lind"),
                                folder.clone(),
                                link_downloads::Phase::Failed(
                                    "That link isn’t available any more.".into(),
                                ),
                            );
                            downloads.fixture_item(
                                url,
                                probe("Slow Return", "Ana Lind"),
                                folder.clone(),
                                link_downloads::Phase::Done(1),
                            );
                            downloads.fixture_item(
                                url,
                                probe("Night Bus (Demo)", "Ostrava Tapes"),
                                folder.clone(),
                                link_downloads::Phase::Converting,
                            );
                            downloads.fixture_item(
                                url,
                                probe("Harbour Lights (Live)", "Ana Lind"),
                                folder.clone(),
                                link_downloads::Phase::Working {
                                    fraction: Some(0.64),
                                    bytes_per_second: Some(1.1 * 1024. * 1024.),
                                    item: None,
                                },
                            );
                        });
                    });
                }
                settle(&mut cx, handle.into());
            }
        }
        _ => {}
    }
    if let Scene::Queue {
        hover: true,
        pressed,
        ..
    } = scene
    {
        let compact = uses_compact_player_layout(px(width), px(16.));
        let controls_width = if compact { 88. } else { 216. };
        let position = point(px(width - 24. - controls_width + 20.), px(height - 48.));
        cx.update_window(handle.into(), |_, window, cx| {
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            if pressed {
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            }
        })
        .expect("queue pointer state");
        settle(&mut cx, handle.into());
    }
    if preview_choice("QUEUE").is_some() {
        let workspace = main_workspace.clone().expect("workspace");
        cx.update(|cx| {
            workspace.update(cx, |workspace, cx| {
                workspace
                    .player_bar
                    .update(cx, |bar, cx| bar.set_queue_open(true, cx));
            });
        });
        settle(&mut cx, handle.into());
    }
    if let Some(distance) = preview_choice("SCROLL") {
        let distance: f32 = distance.parse().expect("a scroll distance");
        cx.update_window(handle.into(), |_, window, cx| {
            let position = point(px(width / 2.), px(height / 2.));
            window.dispatch_event(
                gpui_kit::ScrollWheelEvent {
                    position,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-distance))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("scrolled preview");
        for _ in 0..3 {
            settle(&mut cx, handle.into());
            cx.update_window(handle.into(), |_, window, cx| {
                window.simulate_next_frame(cx)
            })
            .expect("next frame");
        }
        settle(&mut cx, handle.into());
    }
    // These measure Classic's layout; the other looks place the page anew.
    if PREVIEW_STYLE.get().is_none()
        && matches!(
            scene,
            Scene::Artist
                | Scene::ArtistManyPopular
                | Scene::ArtistMenu
                | Scene::ArtistPortrait
                | Scene::ArtistLandscape
                | Scene::ArtistZoomLarge
        )
    {
        cx.update_window(handle.into(), |_, window, _| {
            let bounds = window.find("artist-portrait").bounds();
            // Fractional zoom levels round layout to half pixels.
            let expected = Rems(15.).to_pixels(window.rem_size());
            assert!((bounds.size.width - expected).abs() <= px(1.));
            assert!((bounds.size.height - expected).abs() <= px(1.));
            let popular = window.find("artist-popular-heading").bounds();
            let last_track = window.find(("spotify-track", 2usize)).bounds();
            assert!(popular.origin.y < last_track.origin.y);
            // Five rows and the Show more button push Discography below the
            // few-row spacing this checks, so that scene is checked on its own.
            if matches!(scene, Scene::ArtistManyPopular) {
                assert!(window.try_find("artist-popular-toggle").is_some());
            } else if let Some(discography) = window.try_find("artist-discography-heading") {
                let discography = discography.bounds();
                assert!(discography.origin.y >= last_track.bottom());
                assert!(
                    discography.origin.y - last_track.bottom()
                        <= Rems(2.).to_pixels(window.rem_size())
                );
            } else {
                // At increased zoom the taller header pushes this virtualized
                // section below the viewport; scrolling is tested separately.
                assert!(
                    last_track.bottom()
                        >= window.viewport_size().height - Rems(6.).to_pixels(window.rem_size())
                );
            }
            let backdrop = window.find("artist-backdrop-image").bounds();
            let header = window.find("artist-header").bounds();
            assert_eq!(
                backdrop.size.width, header.size.width,
                "backdrop must cover the full header width for every source aspect ratio"
            );
            // Fractional zoom levels round layout to whole pixels.
            let expected = header.size.height
                + Rems(crate::app::catalog::backdrop_extra_rems()).to_pixels(window.rem_size());
            assert!(
                (f32::from(backdrop.size.height) - f32::from(expected)).abs() <= 1.,
                "backdrop must extend past the header by the fade height"
            );
        })
        .expect("square artist portrait");
    }
    let screenshot = cx
        .capture_screenshot(handle.into())
        .expect("native Metal screenshot");
    if matches!(
        scene,
        Scene::Artist
            | Scene::ArtistManyPopular
            | Scene::ArtistPortrait
            | Scene::ArtistLandscape
            | Scene::ArtistZoomLarge
            | Scene::ReadmeGlaive
    )
        // A preview with no picture, or scrolled away, has no backdrop to check.
        && preview_choice("PICTURE").as_deref() != Some("none")
        && preview_choice("SCROLL").is_none()
        // No frame's is the window's, and the window goes on in a gradient.
        && PREVIEW_STYLE.get() != Some(&ThemeStyle::NoFrame)
    {
        let seam = cx
            .update_window(handle.into(), |_, window, _| {
                window
                    .find("artist-backdrop")
                    .bounds()
                    .to_device_pixels(window.scale_factor())
            })
            .unwrap();
        let bottom: i32 = seam.bottom().into();
        let left: i32 = seam.left().into();
        let right: i32 = seam.right().into();
        // The extended tail reaches the first row; sample the page gutters,
        // outside row hover fills and text.
        for x in [left + 8, right - 8] {
            assert_eq!(
                screenshot.get_pixel(x as u32, (bottom - 1) as u32),
                screenshot.get_pixel(x as u32, (bottom + 1) as u32),
                "artist backdrop must be solid page colour before the bottom edge"
            );
        }
    }
    if let Scene::QueueFocus { open } = scene {
        let bounds = cx
            .update_window(handle.into(), |_, window, _| {
                let button = window.find("queue-toggle");
                assert_eq!(button.focused(), Some(true), "queue keyboard focus");
                assert_eq!(button.expanded(), Some(open), "queue expansion");
                button
                    .bounds()
                    .dilate(px(4.))
                    .to_device_pixels(window.scale_factor())
            })
            .expect("queue focus bounds");
        image::imageops::crop_imm(
            &screenshot,
            bounds.origin.x.into(),
            bounds.origin.y.into(),
            bounds.size.width.into(),
            bounds.size.height.into(),
        )
        .to_image()
    } else {
        screenshot
    }
}

fn save_artifact(image: &image::RgbaImage, path: &Path) {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let file = std::fs::File::create(path).expect("create visual artifact");
    PngEncoder::new_with_quality(file, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .expect("write visual artifact");
}

fn compare(
    name: &str,
    actual: &image::RgbaImage,
    expected: &image::RgbaImage,
    artifacts: &Path,
) -> bool {
    if expected == actual {
        return true;
    }
    std::fs::create_dir_all(artifacts).expect("create visual artifacts directory");
    save_artifact(actual, &artifacts.join(format!("{name}-actual.png")));
    save_artifact(expected, &artifacts.join(format!("{name}-expected.png")));
    let difference = image::RgbaImage::from_fn(
        actual.width().max(expected.width()),
        actual.height().max(expected.height()),
        |x, y| {
            if actual.get_pixel_checked(x, y) == expected.get_pixel_checked(x, y) {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 0, 128, 255])
            }
        },
    );
    save_artifact(&difference, &artifacts.join(format!("{name}-diff.png")));
    eprintln!("pixel mismatch: {name}");
    false
}

pub(crate) fn run() {
    let baseline = std::env::var_os("CADENCE_UI_BASELINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/visual/baseline"));
    let artifacts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/ui-artifacts");
    // Every scene in another theme: --y2k-preview to target/y2k-review and
    // --new-preview to target/new-review. <PREFIX>_SCENES (comma-separated
    // names), <PREFIX>_WIDTHS and <PREFIX>_ZOOM narrow or change the set, with
    // the prefix Y2K, NEW, NOFRAME or APPLE.
    let preview = [
        ("--y2k-preview", ThemeStyle::Y2k, "Y2K", "y2k-review"),
        ("--new-preview", ThemeStyle::New, "NEW", "new-review"),
        (
            "--no-frame-preview",
            ThemeStyle::NoFrame,
            "NOFRAME",
            "no-frame-review",
        ),
        (
            "--apple-preview",
            ThemeStyle::Apple,
            "APPLE",
            "apple-review",
        ),
    ]
    .into_iter()
    .find(|(flag, ..)| std::env::args().any(|argument| argument == *flag));
    if let Some((_, style, prefix, folder)) = preview {
        PREVIEW_STYLE.set(style).expect("set once");
        let previews = artifacts.with_file_name(folder);
        std::fs::create_dir_all(&previews).expect("preview directory");
        let list = |name: &str| std::env::var(format!("{prefix}_{name}")).ok();
        let wanted = list("SCENES");
        let widths: Vec<f32> = list("WIDTHS")
            .unwrap_or_else(|| "1280,900".into())
            .split(',')
            .map(|width| width.parse().expect("a width"))
            .collect();
        let zoom = list("ZOOM").map_or(0, |zoom| zoom.parse().expect("a percentage"));
        PREVIEW_ZOOM.store(zoom, Ordering::Relaxed);
        // New and Apple draw Sonder's own window controls on Windows; the
        // previews show them unless <PREFIX>_CONTROLS=0 asks for the macOS look.
        crate::app::title_bar::force(
            matches!(
                style,
                ThemeStyle::New | ThemeStyle::NoFrame | ThemeStyle::Apple
            ) && list("CONTROLS").as_deref() != Some("0"),
        );
        let mut all = scenes();
        use crate::app::mini_player::Shape;
        all.push(("settings-themes", Scene::SettingsThemes));
        all.push(("mini-player", Scene::Mini(Shape::Mini)));
        all.push(("mini-strip", Scene::Mini(Shape::Strip)));
        all.push(("dial-long", Scene::DialLong));
        all.push(("dial-empty", Scene::DialEmpty));
        if matches!(style, ThemeStyle::Apple | ThemeStyle::NoFrame) {
            for (name, scene) in [
                ("apple-home", AppleScene::Home),
                ("apple-liked", AppleScene::Liked),
                ("apple-playlists", AppleScene::Playlists),
                ("apple-playlist", AppleScene::Playlist),
                ("apple-long-names", AppleScene::LongNames),
                ("apple-albums", AppleScene::Albums),
                ("apple-artists", AppleScene::Artists),
                ("apple-list", AppleScene::List),
                ("apple-find", AppleScene::Find),
                ("apple-rail", AppleScene::Rail),
                ("apple-empty", AppleScene::Empty),
                ("apple-devices", AppleScene::Devices),
                ("apple-account", AppleScene::Account),
                ("apple-delete", AppleScene::DeletePlaylist),
                ("apple-now-silent", AppleScene::Silent),
            ] {
                all.push((name, Scene::Apple(scene)));
            }
        }
        for (name, scene) in all {
            if let Some(wanted) = &wanted
                && !wanted.split(',').any(|wanted| wanted == name)
            {
                continue;
            }
            for (appearance, theme) in [
                ("dark", ThemePreference::Dark),
                ("light", ThemePreference::Light),
            ] {
                for width in &widths {
                    // Some scenes reach for a row a shorter page has not
                    // drawn. Note it and carry on.
                    let Ok(image) = std::panic::catch_unwind(|| capture(scene, theme, *width))
                    else {
                        println!("SKIPPED {name} {appearance} {width}");
                        continue;
                    };
                    let suffix = if zoom == 0 {
                        String::new()
                    } else {
                        format!("-zoom{zoom}")
                    };
                    let path = previews.join(format!("{name}-{appearance}-{width}{suffix}.png"));
                    save_artifact(&image, &path);
                    println!("{}", path.display());
                }
            }
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--lyrics-browse-preview") {
        let previews = artifacts.with_file_name("lyrics-browse-previews");
        std::fs::create_dir_all(&previews).expect("preview directory");
        for (name, scene, theme) in [
            ("following", Scene::Lyrics, ThemePreference::Dark),
            ("ahead-wheel", Scene::LyricsAhead, ThemePreference::Dark),
            ("behind-wheel", Scene::LyricsBehind, ThemePreference::Dark),
            ("scrollbar", Scene::LyricsBar, ThemePreference::Dark),
            ("page-ahead", Scene::NowPlayingAhead, ThemePreference::Dark),
            (
                "ahead-wheel-light",
                Scene::LyricsAhead,
                ThemePreference::Light,
            ),
        ] {
            let image = capture(scene, theme, 1280.);
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--rail-polish-preview") {
        let previews = artifacts.with_file_name("rail-polish-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, scene, width) in [
            ("tooltip", Scene::PlaylistTooltip, 1280.),
            ("tooltip-compact", Scene::PlaylistTooltip, 900.),
            ("track-play", Scene::TrackIndexHover, 1280.),
            ("playlist-denied", Scene::PlaylistDenied, 1280.),
        ] {
            let image = capture(scene, ThemePreference::Dark, width);
            let repeated = capture(scene, ThemePreference::Dark, width);
            assert!(compare(name, &image, &repeated, &previews));
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--page-scroll-preview") {
        let previews = artifacts.with_file_name("page-scroll-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, scene, width, theme) in [
            ("album-dark", Scene::AlbumTint, 1280., ThemePreference::Dark),
            (
                "album-light",
                Scene::AlbumTint,
                1280.,
                ThemePreference::Light,
            ),
            ("album-more", Scene::AlbumMore, 1280., ThemePreference::Dark),
            (
                "sidebar-menu",
                Scene::SidebarPlaylistMenu,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "delete-dialog",
                Scene::DeletePlaylistDialog,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "delete-dialog-light",
                Scene::DeletePlaylistDialog,
                1280.,
                ThemePreference::Light,
            ),
            (
                "album-more-light",
                Scene::AlbumMore,
                1280.,
                ThemePreference::Light,
            ),
            (
                "album-no-gradient",
                Scene::AlbumNoGradient,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "album-no-stripes",
                Scene::AlbumNoStripes,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "album-scrolled",
                Scene::AlbumScrolled,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "playlist",
                Scene::PlaylistTracks,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "menu",
                Scene::TrackMenuPlaylists,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "settings",
                Scene::SettingsVisual,
                1280.,
                ThemePreference::Dark,
            ),
        ] {
            let image = capture(scene, theme, width);
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--catalog-polish-preview") {
        let previews = artifacts.with_file_name("catalog-polish-previews");
        std::fs::create_dir_all(&previews).expect("preview directory");
        for (name, scene, width) in [
            ("artist", Scene::ReadmeGlaive, 1280.),
            ("album", Scene::AlbumTint, 1280.),
            ("suggestions", Scene::CachedSearch, 1280.),
            ("pending", Scene::PlaybackPending, 1280.),
        ] {
            let image = capture(scene, ThemePreference::Dark, width);
            let repeated = capture(scene, ThemePreference::Dark, width);
            assert!(compare(name, &image, &repeated, &previews));
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--navigation-preview") {
        let previews = artifacts.with_file_name("navigation-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, scene, width) in [
            ("credits", Scene::TrackCredits, 1280.),
            ("credits-compact", Scene::TrackCredits, 900.),
            ("pins-gutter", Scene::PinnedPlaylist, 1280.),
            ("pins-gutter-compact", Scene::PinnedPlaylist, 900.),
        ] {
            let image = capture(scene, ThemePreference::Dark, width);
            let repeated = capture(scene, ThemePreference::Dark, width);
            assert!(compare(name, &image, &repeated, &previews));
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--artist-scroll-preview") {
        let previews = artifacts.with_file_name("artist-scroll-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, scene) in [
            ("expanded", Scene::ReadmeGlaive),
            ("docked", Scene::ReadmeGlaiveDocked),
        ] {
            let image = capture(scene, ThemePreference::Dark, 1280.);
            let repeated = capture(scene, ThemePreference::Dark, 1280.);
            assert!(compare(name, &image, &repeated, &previews));
            save_artifact(&image, &previews.join(format!("{name}.png")));
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--detail-layout-preview") {
        let previews = artifacts.with_file_name("detail-layout-previews");
        std::fs::create_dir_all(&previews).expect("preview directory");
        for (name, scene, width, theme) in [
            (
                "glaive-profile",
                Scene::ReadmeGlaive,
                1280.,
                ThemePreference::Dark,
            ),
            (
                "artist-wide",
                Scene::ArtistDiscography,
                1920.,
                ThemePreference::Dark,
            ),
            ("artist-compact", Scene::Artist, 900., ThemePreference::Dark),
            ("album", Scene::AlbumTint, 1280., ThemePreference::Dark),
            (
                "playlist",
                Scene::PlaylistTracks,
                1280.,
                ThemePreference::Dark,
            ),
            ("artist-light", Scene::Artist, 1280., ThemePreference::Light),
        ] {
            let image = capture(scene, theme, width);
            let repeated = capture(scene, theme, width);
            assert!(
                compare(name, &image, &repeated, &previews),
                "preview must repeat exactly"
            );
            let path = previews.join(format!("{name}.png"));
            save_artifact(&image, &path);
            println!("{}", path.display());
        }
        return;
    }
    // The README's pictures: the New theme's artist page as Windows shows it,
    // from the artist in CADENCE_README_FIXTURE, to CADENCE_README_OUT.
    if std::env::args().any(|argument| argument == "--readme-artist") {
        let path = PathBuf::from(std::env::var("CADENCE_README_OUT").expect("README picture path"));
        PREVIEW_STYLE.set(ThemeStyle::New).expect("set once");
        crate::app::title_bar::force(true);
        let screenshot = capture(Scene::ReadmeGlaive, ThemePreference::Dark, 1280.);
        save_artifact(&screenshot, &path);
        println!("{}", path.display());
        return;
    }
    if std::env::args().any(|argument| argument == "--artist-header-preview") {
        let previews = artifacts.with_file_name("artist-header-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, artist, listeners, weight) in [
            ("a-medium", "glaive", "4213555", 500),
            ("b-semibold", "glaive", "4213555", 600),
            ("c-bold", "glaive", "4213555", 700),
            (
                "d-long-name",
                "Sleigh Bells of the Midnight Hour",
                "18734092",
                600,
            ),
            ("e-small-artist", "midwxst", "12408", 600),
        ] {
            // SAFETY: this preview runs on one thread before any scene is built.
            unsafe {
                std::env::set_var("CADENCE_PREVIEW_ARTIST", artist);
                std::env::set_var("CADENCE_PREVIEW_LISTENERS", listeners);
            }
            crate::app::artist_header::PREVIEW_WEIGHT
                .store(weight, std::sync::atomic::Ordering::Relaxed);
            let image = capture(Scene::Artist, ThemePreference::Dark, 1620.);
            let path = previews.join(format!("artist-{name}.png"));
            save_artifact(&image, &path);
            println!("{}", path.display());
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--artist-fade-preview") {
        let previews = artifacts.with_file_name("artist-fade-previews");
        std::fs::create_dir_all(&previews).unwrap();
        // SAFETY: this preview runs on one thread before any scene is built.
        unsafe {
            std::env::set_var("CADENCE_PREVIEW_ARTIST", "glaive");
            std::env::set_var("CADENCE_PREVIEW_LISTENERS", "4213555");
        }
        for (name, variant) in [
            "a-current",
            "b-longer",
            "c-eased",
            "d-eased-lighter",
            "e-very-soft",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, n)| (n, i))
        {
            crate::app::catalog::PREVIEW_FADE.store(variant, std::sync::atomic::Ordering::Relaxed);
            let image = capture(Scene::Artist, ThemePreference::Dark, 1620.);
            let path = previews.join(format!("fade-{name}.png"));
            save_artifact(&image, &path);
            println!("{}", path.display());
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--home-wide-preview") {
        let previews = artifacts.with_file_name("home-previews");
        std::fs::create_dir_all(&previews).unwrap();
        for (name, theme) in [
            ("dark", ThemePreference::Dark),
            ("light", ThemePreference::Light),
        ] {
            let image = capture(Scene::Home, theme, 1620.);
            let path = previews.join(format!("home-wide-{name}.png"));
            save_artifact(&image, &path);
            println!("{}", path.display());
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--artist-overlay-preview") {
        let previews = artifacts.with_file_name("artist-previews");
        std::fs::create_dir_all(&previews).expect("preview directory");
        for (layout, width) in [("regular", 1280.), ("compact", 900.)] {
            let image = capture(Scene::Artist, ThemePreference::Dark, width);
            let repeated = capture(Scene::Artist, ThemePreference::Dark, width);
            assert!(
                compare("artist-overlay-repeat", &image, &repeated, &previews),
                "overlay preview must repeat exactly"
            );
            let path = previews.join(format!("artist-overlay-{layout}-preview.png"));
            save_artifact(&image, &path);
            println!("{}", path.display());
            let menu = capture(Scene::ArtistMenu, ThemePreference::Dark, width);
            let repeated = capture(Scene::ArtistMenu, ThemePreference::Dark, width);
            assert!(compare("artist-menu-repeat", &menu, &repeated, &previews));
            let path = previews.join(format!("artist-glass-menu-{layout}-preview.png"));
            save_artifact(&menu, &path);
            println!("{}", path.display());
        }
        return;
    }
    if std::env::args().any(|argument| argument == "--artist-preview") {
        let previews = artifacts.with_file_name("artist-previews");
        std::fs::create_dir_all(&previews).expect("preview directory");
        for (theme_name, theme) in [
            ("light", ThemePreference::Light),
            ("dark", ThemePreference::Dark),
        ] {
            for (layout, width) in [("regular", 1280.), ("compact", 900.)] {
                for (aspect, scene) in [
                    ("square", Scene::Artist),
                    ("portrait", Scene::ArtistPortrait),
                    ("landscape", Scene::ArtistLandscape),
                ] {
                    let image = capture(scene, theme, width);
                    let repeated = capture(scene, theme, width);
                    assert!(
                        compare("artist-repeat", &image, &repeated, &previews),
                        "artist rendering must repeat exactly"
                    );
                    let path =
                        previews.join(format!("artist-{theme_name}-{layout}-{aspect}-preview.png"));
                    save_artifact(&image, &path);
                    println!("{}", path.display());
                }
            }
        }
        return;
    }
    if artifacts.exists() {
        std::fs::remove_dir_all(&artifacts).expect("clear previous visual artifacts");
    }
    let record = std::env::args().any(|argument| argument == "--record");
    if record {
        assert!(
            std::env::var_os("CADENCE_UI_BASELINE").is_some(),
            "Recording requires an explicit CADENCE_UI_BASELINE directory"
        );
        std::fs::create_dir_all(&baseline).expect("create baseline directory");
    }
    let mut mismatches = 0;
    let mut count = 0;
    for (theme_name, theme) in [
        ("light", ThemePreference::Light),
        ("dark", ThemePreference::Dark),
    ] {
        for (layout, width) in [("regular", 1280.), ("compact", 900.)] {
            for (name, scene) in scenes() {
                let name = format!("{theme_name}-{layout}-{name}");
                let actual = capture(scene, theme, width);
                let repeated = capture(scene, theme, width);
                assert!(
                    compare(&format!("{name}-repeat"), &repeated, &actual, &artifacts),
                    "nonrepeatable rendering: {name}"
                );
                if record {
                    actual
                        .save(baseline.join(format!("{name}.png")))
                        .expect("record baseline");
                } else {
                    let expected_path = baseline.join(format!("{name}.png"));
                    match image::open(&expected_path) {
                        Ok(expected) => {
                            if !compare(&name, &actual, &expected.to_rgba8(), &artifacts) {
                                mismatches += 1;
                            }
                        }
                        Err(error) => {
                            std::fs::create_dir_all(&artifacts)
                                .expect("create artifacts directory");
                            save_artifact(&actual, &artifacts.join(format!("{name}-actual.png")));
                            eprintln!("read {}: {error}", expected_path.display());
                            mismatches += 1;
                        }
                    }
                }
                count += 1;
            }
        }
    }
    assert_eq!(
        mismatches,
        0,
        "native visual regressions, see {}",
        artifacts.display()
    );
    println!("Native visual checks: {count} repeatable cases, {mismatches} mismatches");
}

/// A listener who plays most after dark, with five artists in their charts.
fn profile_data() -> model::ProfileData {
    let artist = |name: &str, genres: &[&str]| model::Artist {
        picture_url: None,
        genres: genres.iter().map(|genre| (*genre).to_owned()).collect(),
        provider: model::Provider::Spotify,
        source_id: name.to_lowercase(),
        spotify_uri: None,
        name: name.into(),
        artwork_url: None,
    };
    let artists = [
        artist("glaive", &["hyperpop", "digicore"]),
        artist("Ericdoa", &["hyperpop", "digicore"]),
        artist("midwxst", &["digicore", "pop rap"]),
        artist("Jane Remover", &["hyperpop", "dariacore"]),
        artist("brakence", &["alt z", "bedroom pop"]),
    ];
    let mut hours = Vec::new();
    for (hour, plays) in [
        (23u8, 12),
        (22, 7),
        (0, 6),
        (1, 4),
        (21, 5),
        (20, 3),
        (14, 4),
        (9, 3),
        (15, 2),
        (18, 2),
        (12, 1),
        (19, 1),
    ] {
        hours.extend(std::iter::repeat_n(hour, plays));
    }
    model::ProfileData {
        top: model::ProfileTop {
            ranges: [
                artists[1..4].to_vec(),
                artists.to_vec(),
                artists[..4].to_vec(),
            ],
            followed: Some(86),
        },
        recent_hours: Some(hours),
    }
}
