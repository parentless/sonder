//! The "What's new" page: a dated list of what each release added.
//!
//! The list is plain static data, so the page costs nothing until opened and
//! holds no timers or requests. Add the newest release at the top of [`MONTHS`]
//! when bumping the version.
use super::*;
use directories::ProjectDirs;
use gpui_kit::TestSupportExt as _;
use std::{fs, path::PathBuf};

#[derive(Clone, Copy)]
enum Tag {
    New,
    Better,
    Fixed,
}

struct Note(Tag, &'static str);

struct Release {
    version: &'static str,
    notes: &'static [Note],
}

struct Day {
    date: &'static str,
    releases: &'static [Release],
}

struct Month {
    name: &'static str,
    days: &'static [Day],
}

use Tag::{Better, Fixed, New};

/// Newest first. Dates are the day each release was published. Add the next
/// release at the top of the first month when bumping the version.
const MONTHS: &[Month] = &[
    Month {
        name: "December 2026",
        days: &[
            Day {
                date: "Dec 28, 2026",
                releases: &[
                    Release {
                        version: "0.8.118",
                        notes: &[Note(
                            Fixed,
                            "No frame theme: a faint line no longer shows down the window beside the sidebar.",
                        )],
                    },
                    Release {
                        version: "0.8.117",
                        notes: &[Note(
                            New,
                            "A No frame theme in Settings, Themes: the New theme without its black frame. One color, taken from the page's cover or the song playing, fills the whole window. It is off until you turn it on.",
                        )],
                    },
                ],
            },
            Day {
                date: "Dec 27, 2026",
                releases: &[Release {
                    version: "0.8.116",
                    notes: &[
                        Note(
                            New,
                            "An Apple theme in Settings, Themes: bright, with your library on the side, back and forward arrows and a big picture on artist pages. It is off until you turn it on.",
                        ),
                        Note(
                            New,
                            "Voice play can add a song to the queue, go back to the last one, and turn the music up or down.",
                        ),
                        Note(
                            Better,
                            "Voice play understands you when you ask in your own words.",
                        ),
                        Note(
                            Better,
                            "New theme: a flat back arrow, and Jump back in offers the albums you played last while you have no playlists.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Dec 24, 2026",
                releases: &[
                    Release {
                        version: "0.8.115",
                        notes: &[
                            Note(
                                Better,
                                "New theme: an artist's page shows Spotify's wide picture of them, edge to edge and sharp.",
                            ),
                            Note(
                                Fixed,
                                "New theme: an artist's photo no longer turns out blurry, or shows a thin line down its left side.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.114",
                        notes: &[
                            Note(
                                New,
                                "New theme: an artist's page wears their photo across the top and takes its colour from it, with Play and Shuffle under their name.",
                            ),
                            Note(
                                Better,
                                "New theme on Windows: no second title bar. Sonder draws the minimise, maximise and close buttons itself.",
                            ),
                            Note(
                                Better,
                                "New theme: the queue stands beside the page as its own card, and the sidebar is tidier. What's new is now in the account menu.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Dec 23, 2026",
                releases: &[Release {
                    version: "0.8.113",
                    notes: &[Note(
                        New,
                        "A New theme in Settings, Themes: a black frame around a rounded page, soft gradient buttons and a search bar that stays put. It is off until you turn it on.",
                    )],
                }],
            },
            Day {
                date: "Dec 22, 2026",
                releases: &[Release {
                    version: "0.8.112",
                    notes: &[Note(
                        New,
                        "Themes in Settings, with an optional Y2K look: glossy, blue, a pill-shaped player and a round time dial. It is off until you turn it on.",
                    )],
                }],
            },
            Day {
                date: "Dec 17, 2026",
                releases: &[
                    Release {
                        version: "0.8.111",
                        notes: &[
                            Note(
                                Fixed,
                                "Pinning an album works on installs from before pinned albums: their saved data was missing the place to keep pins, so every pin silently failed.",
                            ),
                            Note(
                                Fixed,
                                "Next on the player bar names the song that will actually play, including the one shuffle has picked, and shows nothing when there is no next song.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.110",
                        notes: &[Note(
                            Fixed,
                            "The card over Previous and Next paints above the player bar's line and the page, so it is no longer cut off or crossed by the line.",
                        )],
                    },
                    Release {
                        version: "0.8.109",
                        notes: &[
                            Note(
                                Fixed,
                                "Hovering Previous or Next now shows a card above the button with the song's cover, and it follows the queue as you skip.",
                            ),
                            Note(
                                Fixed,
                                "New releases on Home no longer show the old saved list while playback is still connecting at launch.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.108",
                        notes: &[
                            Note(
                                Better,
                                "New releases on Home now come from Spotify's own What's New feed: every artist you follow, one request, checked again every half hour.",
                            ),
                            Note(
                                New,
                                "Hovering Previous or Next on the player bar names the song it goes to. Holding the volume slider shows the level as a percentage.",
                            ),
                            Note(
                                New,
                                "On Fridays, Home calls out Release Radar as \"Friday drops, picked for you\".",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.107",
                        notes: &[Note(
                            New,
                            "Artist discography now works like Spotify: Popular releases, Albums and Singles and EPs as chips, and Show all for every release, newest first.",
                        )],
                    },
                ],
            },
            Day {
                date: "Dec 16, 2026",
                releases: &[
                    Release {
                        version: "0.8.106",
                        notes: &[Note(
                            Fixed,
                            "Show Sonder on Spotify now reports song changes, pauses, and going idle the same way Spotify Desktop does, so Discord and Spotify's apps keep up immediately.",
                        )],
                    },
                    Release {
                        version: "0.8.105",
                        notes: &[Note(
                            Better,
                            "Settings no longer has the separate Discord switch and Application ID. Show Sonder on Spotify now covers Discord.",
                        )],
                    },
                    Release {
                        version: "0.8.104",
                        notes: &[Note(
                            Better,
                            "New switch in Settings > Connections: Show Local Files on Spotify. It's off by default, because it sends each song's artist, album and title to Spotify.",
                        )],
                    },
                    Release {
                        version: "0.8.103",
                        notes: &[Note(
                            Better,
                            "Sonder tells Spotify more about each song it plays, which should make Discord's Spotify status switch to the new song sooner.",
                        )],
                    },
                    Release {
                        version: "0.8.102",
                        notes: &[
                            Note(
                                Better,
                                "Pin an album from its ... menu and it appears under Albums in the sidebar, below your playlists.",
                            ),
                            Note(
                                Better,
                                "A playlist's ... menu is now a round button the size of Play, with Pin and X-ray inside.",
                            ),
                            Note(
                                Fixed,
                                "The dashed Create playlist button now shrinks smoothly with the sidebar instead of jumping.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Dec 15, 2026",
                releases: &[Release {
                    version: "0.8.101",
                    notes: &[
                        Note(
                            Better,
                            "Click back into the search bar and the dropdown comes back for what you typed.",
                        ),
                        Note(
                            Better,
                            "The search bar is the same size on artist pages as everywhere else.",
                        ),
                        Note(
                            Fixed,
                            "Saving a link to Local Files no longer says it failed when the song saved, including songs with accents or other letters in the title.",
                        ),
                        Note(
                            Better,
                            "Playlists have an X-ray button. It shows each song's tempo (BPM), key and energy beside it, for the songs loaded so far.",
                        ),
                        Note(
                            Better,
                            "Sonder now shows up as a device in Spotify while you play, so Discord's Spotify status and your other Spotify apps can see what you're listening to. Turn it off in Settings > Connections.",
                        ),
                        Note(
                            Better,
                            "Song credits come from Spotify first, the same list its own app shows. They fall back to MusicBrainz when Spotify has none.",
                        ),
                        Note(
                            Fixed,
                            "“Back to live” in the lyrics only follows the song now. It no longer jumps the song back to the line under the button.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Dec 9, 2026",
                releases: &[
                    Release {
                        version: "0.8.100",
                        notes: &[
                            Note(
                                New,
                                "Scroll the lyrics with the wheel or the bar and they stay where you left them. A “Back to live” button glides you to the line being sung.",
                            ),
                            Note(
                                New,
                                "The lyrics panel is resizable: drag its left edge. Double-click the edge to reset. Sonder remembers the width.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.99",
                        notes: &[
                            Note(
                                Better,
                                "Voice play no longer requires saying “Sonder” first. Say a song or command straight away, or require it again in Settings.",
                            ),
                            Note(
                                Better,
                                "Playback settings — autoplay, streaming quality, output device, player, and volume normalization — now live together in the Audio tab.",
                            ),
                            Note(
                                Fixed,
                                "Scrollbars now show and stay inside bounds on Album, Artist, Playlists, Playlist, the sidebar, and playlist submenus.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.98",
                        notes: &[Note(
                            New,
                            "Every page that scrolls now has a scrollbar: Home, Settings, What’s new, Profile, Lyrics, the sidebar playlists and more.",
                        )],
                    },
                    Release {
                        version: "0.8.97",
                        notes: &[Note(
                            Fixed,
                            "Changing the output device takes effect right away, even mid-song. No restart needed.",
                        )],
                    },
                    Release {
                        version: "0.8.96",
                        notes: &[
                            Note(
                                New,
                                "Songs Spotify finds by their lyrics are labelled “Lyrics match” in search. Type a line you remember.",
                            ),
                            Note(
                                Better,
                                "Voice play keeps listening a moment after you let go, so the last word isn’t cut off, and adds quiet around your words for a more accurate result.",
                            ),
                            Note(
                                Better,
                                "Output device is now a tidy list that fits any number of devices.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Dec 8, 2026",
                releases: &[Release {
                    version: "0.8.95",
                    notes: &[
                        Note(
                            Fixed,
                            "Albums open again. Spotify stopped sending a field Sonder insisted on, which showed “missing field genres”.",
                        ),
                        Note(
                            Fixed,
                            "Saving a song from a link no longer reports an error when the song did save.",
                        ),
                        Note(
                            New,
                            "Choose where Sonder plays in Settings, Playback: any output device, or the system default.",
                        ),
                        Note(
                            New,
                            "Artist pictures get the same soft outline as album covers.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Dec 3, 2026",
                releases: &[
                    Release {
                        version: "0.8.94",
                        notes: &[Note(
                            New,
                            "Songs on an album and an artist's Popular list show how many plays they have, where the album name used to be. One request each, as on Spotify.",
                        )],
                    },
                    Release {
                        version: "0.8.93",
                        notes: &[
                            Note(
                                Better,
                                "Search puts the artist, album or song you play most at the top, and answers as you type.",
                            ),
                            Note(
                                Better,
                                "Artist, album and playlist pages open faster and are kept for a few minutes, so going back is instant.",
                            ),
                            Note(
                                Better,
                                "Playlists load 50 songs at a time, and liking a song updates the heart straight away.",
                            ),
                            Note(
                                Better,
                                "Lyrics come from Spotify first, and are kept for a month.",
                            ),
                            Note(
                                Better,
                                "Reloading your library only fetches what changed, and deleting a playlist keeps the rest of your saved library.",
                            ),
                            Note(
                                Better,
                                "Requests are compressed and images load in more parallel, so everything arrives sooner.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.92",
                        notes: &[
                            Note(
                                Better,
                                "Search now asks Spotify the way its own app does, so results are ranked for you: type la and The Kid LAROI comes first if he is who you play.",
                            ),
                            Note(
                                Better,
                                "New releases for you loads in two quick requests instead of about twenty, and the artist list is kept for a day.",
                            ),
                            Note(
                                New,
                                "Double-click the song that is already playing to start it again from the top.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Dec 2, 2026",
                releases: &[
                    Release {
                        version: "0.8.91",
                        notes: &[
                            Note(
                                New,
                                "On an album, the ... menu now has Play next, which queues the album right after this song, and Play after, which queues it behind songs you already queued.",
                            ),
                            Note(
                                New,
                                "Settings, Appearance: Stripes in your own lists puts the faint bands back on Liked Songs, playlists and local files. It is off by default.",
                            ),
                            Note(
                                Better,
                                "The queue and the lyrics slide and fade out when you close them, instead of vanishing.",
                            ),
                            Note(
                                Better,
                                "On album pages the Play and ... buttons sit a little lower and are the same size.",
                            ),
                            Note(
                                Better,
                                "The playlist menu in the sidebar always opens in the same place, beside the row.",
                            ),
                            Note(
                                Fixed,
                                "Deleting a playlist was refused by Spotify because Sonder did not ask for the follow permission. Sign out and back in once to allow it.",
                            ),
                            Note(
                                Fixed,
                                "The pale glow behind album covers drew visible rings instead of a smooth fade, so it is gone. The cover keeps its layered shadow.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.89",
                        notes: &[
                            Note(
                                New,
                                "Right-click a playlist in the sidebar to delete it, or to remove one you only follow. It asks first. If you signed in before 0.8.86, sign out and back in once to allow it.",
                            ),
                            Note(
                                Better,
                                "The playing song and the song under your pointer use a see-through wash instead of a flat grey, so the page colour shows through.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.88",
                        notes: &[
                            Note(
                                Better,
                                "Album and playlist pages open with a round Play button. On albums, a ... button beside it holds Add to queue and Review album.",
                            ),
                            Note(
                                Better,
                                "Covers have a faint edge so dark ones stand out, and a softer layered shadow.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.87",
                        notes: &[
                            Note(
                                New,
                                "Right-click a song, then Add to playlist, and pick one of your playlists from the list beside the menu. A note at the top says it was added.",
                            ),
                            Note(
                                New,
                                "Settings, Appearance: turn the cover gradient on albums and playlists off, and turn striped song lists on or off. Both are on by default.",
                            ),
                            Note(
                                Better,
                                "Albums, playlists, Liked Songs and Local Files now scroll as one page, with the cover and title scrolling away with the songs, instead of the song list scrolling in a box of its own.",
                            ),
                            Note(
                                Better,
                                "Song rows are clear instead of solid, so the cover colour shows through them. Every other row has a faint band.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Dec 1, 2026",
                releases: &[Release {
                    version: "0.8.86",
                    notes: &[
                        Note(
                            New,
                            "Create playlists. With none yet, a dashed Create playlist button sits under Playlists in the sidebar, and the Playlists page has a Create playlist button too. Name it and Sonder opens it. If it says it needs permission, sign out and back in once.",
                        ),
                        Note(
                            New,
                            "Album and playlist pages tint the top of the page with the colour most of the cover is made of, and playlist covers are now as big as album covers.",
                        ),
                        Note(
                            New,
                            "Hover a song and a heart appears beside its time, to like it or unlike it right from the list.",
                        ),
                        Note(
                            Better,
                            "New releases for you on Home (it was New from artists you play) now looks at every artist in one request through your playback connection, so it keeps showing up when Spotify is rate limiting Sonder.",
                        ),
                        Note(
                            Better,
                            "The lyrics panel slides in and its lines ripple out from the one being sung, and the queue slides in the same way.",
                        ),
                        Note(
                            Better,
                            "The lyrics button now sits with Mini player and Queue, with a new icon that is easier to tell apart from the queue's.",
                        ),
                        Note(Better, "Album titles are bold."),
                        Note(
                            Fixed,
                            "Albums by two or more artists no longer show a stray space before the comma, like “glaive , kurtains”.",
                        ),
                    ],
                }],
            },
        ],
    },
    Month {
        name: "November 2026",
        days: &[
            Day {
                date: "Nov 29, 2026",
                releases: &[
                    Release {
                        version: "0.8.85",
                        notes: &[
                            Note(
                                Fixed,
                                "Fewer rate limits: autoplay and radio now look up their songs in one request instead of about thirty, which was a common reason Spotify slowed people down after a voice play.",
                            ),
                            Note(
                                Better,
                                "Albums and artist pages keep working when Spotify is rate limiting Sonder, by loading through your playback connection instead.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.84",
                        notes: &[
                            Note(
                                Better,
                                "Lighter while you game: Voice play no longer checks your modifier keys on every key press, and its speech helper now runs at a lower priority so it never takes CPU from a game.",
                            ),
                            Note(
                                Better,
                                "Sonder no longer wakes the interface for windows that are hidden or minimized.",
                            ),
                            Note(
                                Better,
                                "Voice play no longer freezes the window for a moment while it looks through a big library.",
                            ),
                            Note(
                                Better,
                                "Liked-song hearts and lyrics use less CPU, and Home no longer redraws every second while a song plays.",
                            ),
                            Note(
                                Fixed,
                                "Opening Home no longer cancels the Made for you shelves while they load.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 28, 2026",
                releases: &[
                    Release {
                        version: "0.8.83",
                        notes: &[Note(
                            Better,
                            "Under the hood: updated the database engine (SQLite 3.54) and several libraries for speed and security fixes. Nothing changes in how Sonder looks or works.",
                        )],
                    },
                    Release {
                        version: "0.8.82",
                        notes: &[
                            Note(
                                New,
                                "Voice play: say “Sonder volume 40” to set the volume, from 0 to 100.",
                            ),
                            Note(
                                Better,
                                "Voice play now only listens when you start with “Sonder”. Anything else is ignored, so a nearby conversation cannot start a song.",
                            ),
                            Note(
                                Better,
                                "A song or file on this computer that matches what you said now plays before liked songs or Spotify results.",
                            ),
                            Note(
                                Better,
                                "The sidebar no longer shows the version line and the rule above What’s new.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.81",
                        notes: &[
                            Note(
                                New,
                                "Voice commands: say “Sonder play” to resume, “Sonder pause” to pause and “Sonder skip” to skip. “Sonder play” and a song still plays that song.",
                            ),
                            Note(
                                Better,
                                "Fewer speech models to choose from. Fast, Standard and Accurate now cover them all, with the two Parakeet models as Standard and Accurate. Whisper models you already downloaded keep working.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.80",
                        notes: &[Note(
                            New,
                            "Parakeet Unified English is a new speech model for Voice play, made by NVIDIA for English. It downloads about 660 MB from Settings > Voice and uses about 1.3 GB of memory only while you hold the shortcut.",
                        )],
                    },
                    Release {
                        version: "0.8.79",
                        notes: &[
                            Note(
                                Better,
                                "Voice play no longer needs to hear a song exactly. A word it mishears, like “seen” for “scene”, or only the end of a title, still finds the song you listen to.",
                            ),
                            Note(
                                Fixed,
                                "The listening animation is switched off for now, while a problem with it is fixed. Voice play itself is unchanged.",
                            ),
                            Note(
                                Fixed,
                                "Loading track lists show a cover placeholder in each row, as the real rows have.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.78",
                        notes: &[
                            Note(
                                Better,
                                "Once you open What’s new, it leaves the sidebar until the next update. You can open it again any time from Settings.",
                            ),
                            Note(
                                Fixed,
                                "Show more and Show fewer on an artist page no longer make the artist’s name and portrait disappear or jump.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.77",
                        notes: &[
                            Note(
                                New,
                                "When Spotify limits Sonder's requests, search still works. It now asks through your playback connection, which has no such limit, so Voice play and the search box keep finding songs and you can still play them.",
                            ),
                            Note(
                                New,
                                "A Reset Spotify limit button appears in Settings > Connections only while Spotify is limiting Sonder. It lets requests through again right away.",
                            ),
                            Note(
                                New,
                                "Voice play now looks in your library first. Songs you play and like often win over a vague search, and local files can be matched too.",
                            ),
                            Note(
                                New,
                                "An optional listening animation: a ring of dots reacts to your voice, then shows what Sonder heard. Turn it on in Settings > Voice.",
                            ),
                            Note(
                                New,
                                "Parakeet v3 is a new, more accurate speech model for Voice play. It downloads about 680 MB and uses about 1.3 GB of memory only while you hold the shortcut.",
                            ),
                            Note(
                                Better,
                                "Loading an album now shows placeholder rows that match real track rows exactly, with numbers and columns, so nothing shifts when tracks arrive.",
                            ),
                            Note(
                                Better,
                                "Smoother fades in track lists, lyrics and the sidebar.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 27, 2026",
                releases: &[
                    Release {
                        version: "0.8.76",
                        notes: &[
                            Note(
                                Better,
                                "Voice play uses no memory until you hold the shortcut. The speech model now loads in a helper while you speak and is gone as soon as it has your words, instead of staying in Sonder.",
                            ),
                            Note(
                                Better,
                                "Voice play answers about three times faster, and a new Fast model (32 MB) joins Standard and Accurate in Settings > Voice.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.75",
                        notes: &[
                            Note(
                                New,
                                "Voice play: hold a shortcut (Ctrl+Alt+Space by default), say a song and its artist, and let go. Sonder searches Spotify and plays it, even while a game is in front. Turn it on in Settings > Voice, where you can change the shortcut and download the speech model.",
                            ),
                            Note(
                                New,
                                "The speech model runs on your computer. Your voice is never sent anywhere or saved. Short tones tell you when it starts listening, when it stops and when it could not find the song.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.74",
                        notes: &[
                            Note(
                                New,
                                "Mini player: a small window with the cover, controls and a seek bar, or a slim strip for a corner of the screen. Open it from the player bar or with Ctrl+Shift+M.",
                            ),
                            Note(
                                New,
                                "Repeat button: off, all or one, remembered between launches.",
                            ),
                            Note(
                                New,
                                "Click the cover in the player bar to open a page with a large cover beside the lyrics.",
                            ),
                            Note(
                                Better,
                                "Made for you opens right away from what it showed last time, and Release Radar and Daily Mix tracks load in one request.",
                            ),
                            Note(
                                Better,
                                "Popular on an artist now follows Spotify's own ranking, and listener counts show a skeleton while they load.",
                            ),
                            Note(
                                Better,
                                "Rail rows highlight with the panel's own rounding and more room, and the artist backdrop fades out above Popular. The Everyone and You tabs are gone.",
                            ),
                            Note(
                                Fixed,
                                "Resizing the window no longer makes the mix shelves flicker, and clicking your avatar again closes its menu.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.73",
                        notes: &[
                            Note(
                                Better,
                                "Sonder opens larger, wide enough to show four albums in New from artists you play.",
                            ),
                            Note(
                                Better,
                                "The account menu opens with a quick fade and slide.",
                            ),
                            Note(
                                Fixed,
                                "Reopening the sidebar no longer makes What’s new and the version flicker while it widens.",
                            ),
                            Note(
                                Better,
                                "Lyrics glide from line to line more smoothly, even when the next line comes early, and sit on a slightly darker background.",
                            ),
                            Note(Better, "Save as playlist is gone from albums."),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 26, 2026",
                releases: &[Release {
                    version: "0.8.72",
                    notes: &[
                        Note(
                            New,
                            "Add to queue on an album page puts the whole album after the song that is playing.",
                        ),
                        Note(
                            Better,
                            "The sidebar opens and closes on a smooth spring: the labels fade and the playlist covers glide instead of jumping.",
                        ),
                        Note(
                            Better,
                            "Like hearts are plain white: outlined when not liked, filled when liked.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 24, 2026",
                releases: &[Release {
                    version: "0.8.71",
                    notes: &[
                        Note(
                            New,
                            "A heart beside the playing song to like or unlike it, and one on Spotify songs in the search dropdown.",
                        ),
                        Note(
                            Better,
                            "The highlighted search row is neutral grey instead of blue, and artist photos are larger.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 22, 2026",
                releases: &[Release {
                    version: "0.8.70",
                    notes: &[Note(
                        New,
                        "Equalizer in Settings > Audio. Drag five points on one smooth curve, pick a preset, compare with the original, or save your own.",
                    )],
                }],
            },
            Day {
                date: "Nov 21, 2026",
                releases: &[
                    Release {
                        version: "0.8.69",
                        notes: &[Note(
                            Better,
                            "Back to Sonder as it was in 0.8.65. The Window style and Design settings from 0.8.66 to 0.8.68 are removed.",
                        )],
                    },
                    Release {
                        version: "0.8.65",
                        notes: &[
                            Note(
                                New,
                                "Click an artist in your Profile's top artists to open their page.",
                            ),
                            Note(
                                Better,
                                "Profile shows your last answer at once and refreshes quietly, and warms up when you open the account menu.",
                            ),
                            Note(
                                Better,
                                "What's new now lives at the foot of the sidebar, and the account menu is just Profile, Settings and Logout.",
                            ),
                            Note(
                                Better,
                                "From link and Folders in Local Files are now neat icon buttons.",
                            ),
                            Note(
                                Better,
                                "Lighter when idle: fewer background wakeups, less work for artwork, and the system media controls no longer update every second.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 19, 2026",
                releases: &[Release {
                    version: "0.8.64",
                    notes: &[
                        Note(
                            New,
                            "A Profile page, opened from the account menu: when you listen across the day from your last 50 plays, your listening habit, your liked songs and playlists, the artists you follow, and your top artists with their genres. It uses only what Spotify shares, so nothing is counted on your computer. Sign in again once to allow it.",
                        ),
                        Note(
                            Fixed,
                            "Volume now stays as you left it when you close Sonder and open it again.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 18, 2026",
                releases: &[
                    Release {
                        version: "0.8.63",
                        notes: &[Note(
                            Fixed,
                            "Shuffle now stays on or off when you close Sonder and open it again.",
                        )],
                    },
                    Release {
                        version: "0.8.62",
                        notes: &[Note(
                            Better,
                            "A new search dropdown: cover art on every result, the letters you typed in bold, a quiet label on the right for songs, albums and artists, counts on each section, and placeholders while Spotify answers.",
                        )],
                    },
                    Release {
                        version: "0.8.61",
                        notes: &[Note(
                            Fixed,
                            "Saving a link that failed with an odd error, such as “Invalid argument”, now tries again in a plainer way before giving up, and a failed link shows its whole message.",
                        )],
                    },
                    Release {
                        version: "0.8.60",
                        notes: &[Note(
                            Fixed,
                            "Saving audio from a link works on far more pages. Sonder now looks through a page for the song itself, in a player, a download link or an embedded video, and checks it really is audio before saving. WAV saves no longer fail on songs that have cover art.",
                        )],
                    },
                    Release {
                        version: "0.8.59",
                        notes: &[Note(
                            Fixed,
                            "Local files play through Spotify’s own player too. They never needed Spotify, so they now play whichever player you use, and still play when Spotify can’t connect.",
                        )],
                    },
                    Release {
                        version: "0.8.58",
                        notes: &[
                            Note(
                                New,
                                "Spotify’s own player: when Spotify won’t stream to an account in Sonder’s built-in player, you can set up Spotify’s Soloist instead, or wait and try again. Settings has a Player choice too. It needs your own Soloist key from the Spotify developer dashboard, and picking “Sonder” in a Spotify app once.",
                            ),
                            Note(
                                Better,
                                "The refused-account message no longer blames accounts made since 2024. It says some accounts get refused for a while and others every time.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.57",
                        notes: &[
                            Note(
                                Better,
                                "Resume and Sample are smaller, quieter buttons with room around them, so they sit inside their card and row instead of out-weighing them.",
                            ),
                            Note(
                                Better,
                                "New from artists you play shows more albums as the window gets wider, instead of spreading three covers far apart.",
                            ),
                            Note(
                                Better,
                                "Your top tracks and the time range are gone from Home, which now ends after Worth a listen. Save as playlist stays on every album.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[Release {
                    version: "0.8.56",
                    notes: &[
                        Note(
                            New,
                            "Save as playlist: one button on Home's Your top tracks and on every album makes a private Spotify playlist from its songs. Spotify asks for the playlist permission once, so sign out of Sonder and sign in again the first time.",
                        ),
                        Note(
                            Better,
                            "New from artists you play now also looks at artists you follow on Spotify, not just the ones you play most. That needs the same one-time sign in again to share your follows.",
                        ),
                        Note(
                            Better,
                            "Home lines up: the shortcut tiles, the Continue card, the new albums and the Worth a listen rows share the same left and right edges, and covers fill their tiles at any zoom. Your top artists is gone; the time range now sits on Your top tracks.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[Release {
                    version: "0.8.55",
                    notes: &[
                        Note(
                            Better,
                            "Home's opening rows now follow the new design closely: tiles with the cover flush to the edge, a play button that appears on hover for Liked Songs, Recently played and Local Files, a Continue card with a progress bar, and larger new-release covers.",
                        ),
                        Note(
                            Better,
                            "The artist to try is now a short row with a Sample button and a close button for Not for me. The announced release sits beside it.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[Release {
                    version: "0.8.54",
                    notes: &[
                        Note(
                            New,
                            "Home starts with a greeting and shortcuts back to your Liked Songs, what you played lately, your latest album, a playlist and your top artist, then the song to carry on with and new albums from artists you play.",
                        ),
                        Note(
                            New,
                            "Right-click a song and choose Credits to see who wrote, produced, mixed and played on it. Credits come from MusicBrainz, so newer songs may not have any yet.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[Release {
                    version: "0.8.53",
                    notes: &[Note(
                        Fixed,
                        "The red dot on your avatar now holds still when reduced motion is on.",
                    )],
                }],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[Release {
                    version: "0.8.52",
                    notes: &[
                        Note(
                            New,
                            "Home suggests an artist to try next, found because they sound like ones you play. Hear their top songs right there, open them, or tap Not for me and they never come back.",
                        ),
                        Note(
                            New,
                            "Delete a Local Files song from its right-click menu. It goes to the Recycle Bin, so you can get it back.",
                        ),
                        Note(
                            Better,
                            "The time range now sits beside Your top artists, which is what it changes. Starting a song from a long list is lighter, and the app file is smaller.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 17, 2026",
                releases: &[
                    Release {
                        version: "0.8.51",
                        notes: &[
                            Note(
                                Fixed,
                                "The From link dialog starts empty every time, and its Download button stays in view however many downloads are listed.",
                            ),
                            Note(Better, "The dialog fades in while it settles into place."),
                        ],
                    },
                    Release {
                        version: "0.8.50",
                        notes: &[Note(
                            Better,
                            "From link now opens as a dialog in the middle of the window, with the page dimmed behind it. Close it with the × button, Escape, or a click outside.",
                        )],
                    },
                ],
            },
            Day {
                date: "Nov 16, 2026",
                releases: &[Release {
                    version: "0.8.49",
                    notes: &[
                        Note(
                            New,
                            "Local Files has a From link button. Paste a link to a song and Sonder saves it into one of your folders as Best, MP3, FLAC, M4A, Ogg or WAV, with its cover and tags. Paste several links at once, or a playlist, and they save in turn.",
                        ),
                        Note(
                            Better,
                            "The first time you save from a page that isn’t a plain audio file, Sonder fetches the downloader and converter it needs and keeps them up to date. Direct links to audio files need nothing extra.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 15, 2026",
                releases: &[Release {
                    version: "0.8.48",
                    notes: &[
                        Note(
                            Fixed,
                            "Buttons, cards, rows and sliders now show the hand cursor when you hover them, so it is clear what you can click.",
                        ),
                        Note(
                            Better,
                            "The volume slider is cleaner: the dot only appears while you hover or drag the line, and it no longer has a border.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Nov 14, 2026",
                releases: &[
                    Release {
                        version: "0.8.47",
                        notes: &[Note(
                            Better,
                            "The intro now plays through every time it appears, so it can no longer be skipped by clicking or pressing Escape. It still only plays once.",
                        )],
                    },
                    Release {
                        version: "0.8.46",
                        notes: &[Note(
                            New,
                            "The short intro now plays once for everyone, the first time you open Sonder after this update, with no reset needed. Click or press Escape to skip it.",
                        )],
                    },
                    Release {
                        version: "0.8.45",
                        notes: &[
                            Note(
                                New,
                                "A short intro plays the very first time you open Sonder: a glow lands on the icon and opens into the app. Click or press Escape to skip it.",
                            ),
                            Note(
                                Fixed,
                                "Album placeholders on artist pages now fill the rest of a half-empty row before starting a new one.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.44",
                        notes: &[
                            Note(
                                New,
                                "Home is now a briefing: story cards for new releases, announced releases and artists to come back to, beside your top artists with arrows for who moved.",
                            ),
                            Note(
                                Better,
                                "Artist pages show placeholder albums while releases load, and while more load in.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.43",
                        notes: &[
                            Note(
                                New,
                                "Home shows your top artists as an orbit: bigger bubbles for higher ranks, with arrows for who is rising or falling.",
                            ),
                            Note(
                                Better,
                                "The time range on Home is one menu instead of three buttons.",
                            ),
                            Note(
                                New,
                                "Artist pages have a You tab with your own top and liked songs, and show where the artist ranks for you.",
                            ),
                            Note(
                                Better,
                                "The lyrics button is always in the player, and Space plays or pauses after you click any button.",
                            ),
                            Note(
                                Better,
                                "Skipping songs, saving your place and loading covers use less work.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.42",
                        notes: &[
                            Note(
                                Better,
                                "Sonder checks for updates once your library has loaded, so startup stays fast.",
                            ),
                            Note(
                                Better,
                                "An available update shows in the sidebar only; the avatar dot is just for new notes.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.41",
                        notes: &[
                            Note(
                                Better,
                                "Artist pages show 5 popular songs, with Show more for the rest.",
                            ),
                            Note(
                                Better,
                                "A cleaner What’s new page: no borders around the months.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.40",
                        notes: &[
                            Note(
                                New,
                                "What’s new now lives in the account menu, with a red dot on your avatar until you open it.",
                            ),
                            Note(
                                New,
                                "The full history back to the first release, folded by month.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.39",
                        notes: &[
                            Note(New, "This What’s new page, in the sidebar and in Settings."),
                            Note(
                                New,
                                "An update card in the sidebar: update, or restart to finish, in one click.",
                            ),
                            Note(
                                New,
                                "Install updates automatically (off by default): downloads quietly while you listen and installs when you close Sonder.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.38",
                        notes: &[Note(
                            Better,
                            "Empty and error pages share one clear look: an icon, a title and what to do next.",
                        )],
                    },
                    Release {
                        version: "0.8.37",
                        notes: &[Note(
                            Better,
                            "When Spotify refuses a song, Sonder now explains why instead of skipping through your queue.",
                        )],
                    },
                    Release {
                        version: "0.8.36",
                        notes: &[
                            Note(
                                New,
                                "Album review: the next song unlocks once you have fully heard the current one.",
                            ),
                            Note(
                                Fixed,
                                "Copy image now pastes into Paint, Discord and Office.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.35",
                        notes: &[
                            Note(
                                Better,
                                "Artist name and cover glide out of the toolbar as you scroll.",
                            ),
                            Note(Better, "Lyrics use less memory while streaming."),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 13, 2026",
                releases: &[
                    Release {
                        version: "0.8.32 – 0.8.34",
                        notes: &[
                            Note(
                                New,
                                "Lyrics in a side panel, a full page or a subtitle strip (off by default).",
                            ),
                            Note(
                                Better,
                                "Larger album cover, a loading skeleton and smoother lyric glide.",
                            ),
                        ],
                    },
                    Release {
                        version: "0.8.31",
                        notes: &[
                            Note(New, "Live Spotify results in the search dropdown."),
                            Note(Better, "A flat logo with no rim."),
                        ],
                    },
                    Release {
                        version: "0.8.30",
                        notes: &[Note(
                            New,
                            "Local Files: play music from folders on this computer.",
                        )],
                    },
                ],
            },
            Day {
                date: "Nov 12, 2026",
                releases: &[
                    Release {
                        version: "0.8.29",
                        notes: &[Note(
                            New,
                            "Album review mode with a shareable image, search filters and a top result.",
                        )],
                    },
                    Release {
                        version: "0.8.28",
                        notes: &[Note(
                            Better,
                            "Remembers Spotify cooldowns across restarts so Home stops over-asking.",
                        )],
                    },
                    Release {
                        version: "0.8.27",
                        notes: &[Note(
                            Fixed,
                            "Coming soon asks MusicBrainz once per artist and keeps partial results.",
                        )],
                    },
                    Release {
                        version: "0.8.26",
                        notes: &[Note(
                            New,
                            "New-release watch: a NEW badge, a tray alert and a Coming soon row.",
                        )],
                    },
                    Release {
                        version: "0.8.25",
                        notes: &[Note(
                            New,
                            "New from artists on Home, a streaming quality setting and Copy Spotify link.",
                        )],
                    },
                ],
            },
            Day {
                date: "Nov 11, 2026",
                releases: &[
                    Release {
                        version: "0.8.24",
                        notes: &[
                            Note(
                                New,
                                "Home switches between the last 4 weeks, 6 months and all time.",
                            ),
                            Note(New, "Open on startup, and a 70–130% zoom scale."),
                        ],
                    },
                    Release {
                        version: "0.8.23",
                        notes: &[Note(
                            Better,
                            "The mascot is gone and the app has a new icon.",
                        )],
                    },
                    Release {
                        version: "0.8.22",
                        notes: &[Note(Better, "Renamed to Sonder, with a new ripple mark.")],
                    },
                    Release {
                        version: "0.8.21",
                        notes: &[Note(
                            New,
                            "Home: your top artists and tracks. The Favorites page is removed.",
                        )],
                    },
                    Release {
                        version: "0.8.20",
                        notes: &[Note(
                            New,
                            "A Premium-required screen, volume normalization and a tray icon.",
                        )],
                    },
                ],
            },
            Day {
                date: "Nov 10, 2026",
                releases: &[
                    Release {
                        version: "0.8.19",
                        notes: &[Note(
                            New,
                            "Settings tabs, an artwork cache on disk and opt-in Last.fm scrobbling.",
                        )],
                    },
                    Release {
                        version: "0.8.17 – 0.8.18",
                        notes: &[Note(
                            Better,
                            "Discographies load on demand, newest first, and visible artwork loads first.",
                        )],
                    },
                    Release {
                        version: "0.8.16",
                        notes: &[
                            Note(New, "Gallery search and album-artist links."),
                            Note(Better, "Sonder exits when its window closes on Windows."),
                        ],
                    },
                    Release {
                        version: "0.8.14 – 0.8.15",
                        notes: &[Note(
                            Better,
                            "Less memory for audio and artwork, and a seamless artist backdrop.",
                        )],
                    },
                ],
            },
            Day {
                date: "Nov 9, 2026",
                releases: &[
                    Release {
                        version: "0.8.12 – 0.8.13",
                        notes: &[
                            Note(New, "Cached search suggestions."),
                            Note(Fixed, "Rail tooltips and playlist recovery."),
                        ],
                    },
                    Release {
                        version: "0.8.10 – 0.8.11",
                        notes: &[Note(
                            Better,
                            "Smoother scrolling and steadier track navigation.",
                        )],
                    },
                    Release {
                        version: "0.8.8 – 0.8.9",
                        notes: &[
                            Note(New, "Spotify Likes and built-in Inter fonts."),
                            Note(Better, "Artists scroll as one page with a docking header."),
                        ],
                    },
                ],
            },
            Day {
                date: "Nov 8, 2026",
                releases: &[
                    Release {
                        version: "0.8.1 – 0.8.7",
                        notes: &[
                            Note(
                                New,
                                "Sidebar covers, row play controls and a saved UI zoom.",
                            ),
                            Note(New, "Lightweight shuffle and artist search."),
                            Note(Better, "Playlists load in pages as you scroll."),
                        ],
                    },
                    Release {
                        version: "0.8.0",
                        notes: &[Note(
                            New,
                            "The Windows version: native integration, a glass look and built-in updates.",
                        )],
                    },
                ],
            },
        ],
    },
    Month {
        name: "September 2026",
        days: &[
            Day {
                date: "Sep 28, 2026",
                releases: &[Release {
                    version: "0.7.2",
                    notes: &[Note(
                        Better,
                        "Every control reachable by keyboard, and reduced motion is honoured.",
                    )],
                }],
            },
            Day {
                date: "Sep 22, 2026",
                releases: &[
                    Release {
                        version: "0.7.1",
                        notes: &[Note(
                            Fixed,
                            "Audio recovers by itself after a Bluetooth route change.",
                        )],
                    },
                    Release {
                        version: "0.7.0",
                        notes: &[Note(
                            New,
                            "A draggable progress bar, and seeks land where you drop.",
                        )],
                    },
                ],
            },
            Day {
                date: "Sep 18, 2026",
                releases: &[Release {
                    version: "0.6.2",
                    notes: &[Note(
                        Fixed,
                        "History records a song once it plays, and unplayable songs are skipped instead of dropping the queue.",
                    )],
                }],
            },
            Day {
                date: "Sep 10, 2026",
                releases: &[
                    Release {
                        version: "0.6.1",
                        notes: &[Note(Better, "Updates stay manual.")],
                    },
                    Release {
                        version: "0.6.0",
                        notes: &[
                            Note(New, "Built-in updates."),
                            Note(
                                New,
                                "Artwork, title and artists in the player link to their pages.",
                            ),
                        ],
                    },
                ],
            },
            Day {
                date: "Sep 8, 2026",
                releases: &[Release {
                    version: "0.5.0 – 0.5.1",
                    notes: &[Note(
                        Better,
                        "A bundled icon set and signed macOS releases.",
                    )],
                }],
            },
            Day {
                date: "Sep 4, 2026",
                releases: &[Release {
                    version: "0.4.3",
                    notes: &[Note(
                        Better,
                        "Your cached library shows at launch, and Play waits until playback connects.",
                    )],
                }],
            },
            Day {
                date: "Sep 1, 2026",
                releases: &[Release {
                    version: "0.4.2",
                    notes: &[Note(New, "Player mascots (since removed).")],
                }],
            },
        ],
    },
    Month {
        name: "August 2026",
        days: &[
            Day {
                date: "Aug 24, 2026",
                releases: &[Release {
                    version: "0.4.1",
                    notes: &[Note(Better, "Audio output switched from SDL to CPAL.")],
                }],
            },
            Day {
                date: "Aug 21, 2026",
                releases: &[Release {
                    version: "0.4.0",
                    notes: &[
                        Note(
                            New,
                            "Autoplay keeps going with similar songs when the queue ends (a setting).",
                        ),
                        Note(Fixed, "Play after the queue ends."),
                        Note(
                            Better,
                            "Calmer Spotify requests, and the library refreshes when you return.",
                        ),
                    ],
                }],
            },
            Day {
                date: "Aug 18, 2026",
                releases: &[Release {
                    version: "0.3.0",
                    notes: &[Note(
                        Better,
                        "The library refreshes when Cadence comes to the front, and the search box clears with its results.",
                    )],
                }],
            },
            Day {
                date: "Aug 16, 2026",
                releases: &[
                    Release {
                        version: "0.2.0",
                        notes: &[Note(Better, "Safer sign-in, storage and background tasks.")],
                    },
                    Release {
                        version: "0.1.0",
                        notes: &[Note(New, "The first release of Cadence.")],
                    },
                ],
            },
        ],
    },
];

fn seen_path() -> Option<PathBuf> {
    Some(
        ProjectDirs::from("dev", "twoducks", "cadence")?
            .config_dir()
            .join("whats-new-seen.txt"),
    )
}

/// Whether this version's notes have not been opened yet. One small read when
/// the sidebar is built. Tests always report unseen so screenshots are stable.
pub(super) fn unseen() -> bool {
    if cfg!(test) {
        return true;
    }
    seen_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .is_none_or(|seen| seen.trim() != env!("CARGO_PKG_VERSION"))
}

pub(super) fn mark_seen() {
    if cfg!(test) {
        return;
    }
    let Some(path) = seen_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(error) = fs::write(path, env!("CARGO_PKG_VERSION")) {
        log::warn!("could not remember the opened notes: {error}");
    }
}

pub(super) struct WhatsNewPage {
    scroll: gpui_kit::ScrollHandle,
    /// Which months are unfolded. Folded months build no rows at all.
    open: Vec<bool>,
}

impl WhatsNewPage {
    pub(super) fn new() -> Self {
        Self {
            scroll: gpui_kit::ScrollHandle::new(),
            open: MONTHS.iter().enumerate().map(|(i, _)| i == 0).collect(),
        }
    }

    /// Back to the newest entry, with only the newest month open, whenever
    /// the page is opened again.
    pub(super) fn reopened(&mut self, cx: &mut Context<Self>) {
        for (index, open) in self.open.iter_mut().enumerate() {
            *open = index == 0;
        }
        self.scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)));
        cx.notify();
    }
}

fn tag_chip(palette: CadencePalette, tag: Tag) -> Div {
    let light = !palette.dark;
    let (label, fg, bg) = match (tag, light) {
        (New, true) => ("New", 0x1558B8, 0xDFEAFC),
        (Fixed, true) => ("Fixed", 0x1D7A45, 0xDCF1E4),
        (Better, true) => ("Better", 0x6B3FB0, 0xECE3F8),
        (New, false) => ("New", 0x7CB7FF, 0x1D3350),
        (Fixed, false) => ("Fixed", 0x8FD6A6, 0x1C3A28),
        (Better, false) => ("Better", 0xD9B4FF, 0x3A2A52),
    };
    div()
        .flex_none()
        .w(Rems(3.5))
        .flex()
        .justify_center()
        .py_0p5()
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(tokens::CAPTION_TEXT)
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(label)
}

fn notes_list(palette: CadencePalette, notes: &'static [Note]) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .children(notes.iter().map(|Note(tag, text)| {
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(div().pt_0p5().child(tag_chip(palette, *tag)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(tokens::BODY_TEXT)
                        .line_height(relative(1.5))
                        .text_color(rgb(palette.text))
                        .child(*text),
                )
        }))
}

/// The versions a month spans, such as "0.8.0 – 0.8.40", read from its notes.
fn month_range(month: &Month) -> String {
    let newest = month.days[0].releases[0].version;
    let oldest = month.days[month.days.len() - 1]
        .releases
        .last()
        .map_or("", |release| release.version);
    let high = newest.rsplit('–').next().unwrap_or(newest).trim();
    let low = oldest.split('–').next().unwrap_or(oldest).trim();
    format!("{low} – {high}")
}

/// How many releases a label such as "0.8.1 – 0.8.7" stands for.
fn release_count(version: &str) -> usize {
    let patch = |part: &str| {
        part.trim()
            .rsplit('.')
            .next()
            .and_then(|p| p.parse::<usize>().ok())
    };
    match version.split_once('–') {
        Some((first, last)) => match (patch(first), patch(last)) {
            (Some(first), Some(last)) if last >= first => last - first + 1,
            _ => 1,
        },
        None => 1,
    }
}

fn day_block(palette: CadencePalette, day: &'static Day, skip: usize) -> Option<Div> {
    let releases = &day.releases[skip..];
    if releases.is_empty() {
        return None;
    }
    Some(
        div()
            .relative()
            .pl_6()
            .pb_5()
            .child(
                div()
                    .absolute()
                    .left(Rems(0.28))
                    .top(Rems(0.9))
                    .bottom_0()
                    .w(px(1.))
                    .bg(rgb(palette.border)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(Rems(0.3125))
                    .size_2p5()
                    .rounded_full()
                    .map(|fill| components::accent_fill(fill, palette)),
            )
            .child(
                div()
                    .mb_2()
                    .text_color(rgb(palette.text_primary))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(day.date),
            )
            .children(releases.iter().map(|release| {
                div()
                    .mb_3()
                    .child(
                        div()
                            .mb_1()
                            .text_size(tokens::CAPTION_TEXT)
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_muted))
                            .child(format!("Version {}", release.version)),
                    )
                    .child(notes_list(palette, release.notes))
            })),
    )
}

impl Render for WhatsNewPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let newest = &MONTHS[0].days[0];
        let hero = &newest.releases[0];
        let months = MONTHS.iter().enumerate().map(|(index, month)| {
            let open = self.open[index];
            let count: usize = month
                .days
                .iter()
                .flat_map(|day| day.releases)
                .map(|release| release_count(release.version))
                .sum();
            div()
                .mb_3()
                .child(
                    components::bare_button(("whats-new-month", index))
                        .test_support()
                        .w_full()
                        .justify_start()
                        .gap_3()
                        .px_1()
                        .py_3p5()
                        .child(
                            div()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(palette.text_primary))
                                .child(month.name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(tokens::BODY_TEXT)
                                .text_color(rgb(palette.text_muted))
                                .child(format!("{count} updates · {}", month_range(month))),
                        )
                        .child(components::icon(
                            if open {
                                CadenceIcon::ChevronUp
                            } else {
                                CadenceIcon::ChevronDown
                            },
                            tokens::INLINE_ICON,
                            palette.text_muted,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open[index] = !this.open[index];
                            cx.notify();
                        })),
                )
                .when(open, |card| {
                    card.child(
                        div()
                            .px_4()
                            .pt_1()
                            .children(month.days.iter().enumerate().filter_map(
                                |(day_index, day)| {
                                    // The newest release is the card above.
                                    let skip = usize::from(index == 0 && day_index == 0);
                                    day_block(palette, day, skip)
                                },
                            )),
                    )
                })
        });
        div()
            .size_full()
            .relative()
            .flex()
            .justify_center()
            .child(
                div()
                    .relative()
                    .h_full()
                    .w_full()
                    .max_w(tokens::SETTINGS_MAX_WIDTH)
                    .child(
                        div()
                            .id("whats-new-page")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                div()
                                    .w_full()
                                    .px_10()
                                    .pt_7()
                                    .pb_16()
                                    .child(
                                        div()
                                            .mb_5()
                                            .text_size(tokens::BODY_TEXT)
                                            .text_color(rgb(palette.text_muted))
                                            .child("Everything added to Sonder, newest first."),
                                    )
                                    .child(
                                        div()
                                            .mb_6()
                                            .p_5()
                                            .rounded_2xl()
                                            .border_1()
                                            .border_color(rgb(palette.border))
                                            .bg(rgb(palette.surface_raised))
                                            .map(|card| components::card_material(card, palette))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2p5()
                                                    .mb_2()
                                                    .child(
                                                        div()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .map(|fill| {
                                                                components::accent_fill(
                                                                    fill, palette,
                                                                )
                                                            })
                                                            .text_color(rgb(
                                                                palette.on_fill(palette.canvas)
                                                            ))
                                                            .text_size(tokens::CAPTION_TEXT)
                                                            .font_weight(
                                                                gpui_kit::FontWeight::SEMIBOLD,
                                                            )
                                                            .child("Latest"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_lg()
                                                            .font_weight(
                                                                gpui_kit::FontWeight::SEMIBOLD,
                                                            )
                                                            .text_color(rgb(palette.text_primary))
                                                            .child(hero.version),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(tokens::BODY_TEXT)
                                                            .text_color(rgb(palette.text_muted))
                                                            .child(newest.date),
                                                    ),
                                            )
                                            .child(notes_list(palette, hero.notes)),
                                    )
                                    .child(div().children(months)),
                            ),
                    ),
            )
            .child(components::scrollbar(&self.scroll))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_label_counts_every_release_it_covers() {
        assert_eq!(release_count("0.8.39"), 1);
        assert_eq!(release_count("0.8.32 – 0.8.34"), 3);
        assert_eq!(release_count("0.5.0 – 0.5.1"), 2);
    }

    #[test]
    fn the_newest_release_matches_the_package_version() {
        assert_eq!(
            MONTHS[0].days[0].releases[0].version,
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn each_month_names_the_versions_it_spans() {
        // The newest month runs up to the version being built.
        let current = env!("CARGO_PKG_VERSION");
        assert_eq!(month_range(&MONTHS[0]), format!("0.8.86 – {current}"));
        assert_eq!(month_range(&MONTHS[1]), "0.8.0 – 0.8.85");
        assert_eq!(month_range(&MONTHS[MONTHS.len() - 1]), "0.1.0 – 0.4.1");
    }
}
