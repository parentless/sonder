//! Reads what was said as an order for the player: pause, skip, volume, queue.
//!
//! People ask for one thing in many ways, so this looks at which words were
//! used, not at whole sentences. A phrase is an order only when every word in
//! it belongs to that order; one word more and it is taken for a song, so
//! "turn it up" changes the volume and "turn down for what" plays.

use super::query::{Request, parse, strip_noise, words};

/// What was said besides a song to play: a word for the player itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Command {
    Play,
    Pause,
    Skip,
    Previous,
    /// A volume from 0 to 100.
    Volume(u8),
    /// Louder or quieter by this many points.
    VolumeBy(i8),
    Mute,
    Unmute,
}

/// A song asked for later instead of now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Queued {
    /// `None` is the song that is playing: "add this to the queue".
    pub song: Option<Request>,
    /// Right after this song, ahead of what is already queued.
    pub next: bool,
}

/// How far "turn it up" goes, and with "a bit" or "a lot".
const STEP: i8 = 10;
const SMALL_STEP: i8 = 5;
const LARGE_STEP: i8 = 25;

/// Said before an order without changing it. Longer ones first.
const POLITE_STARTS: &[&str] = &[
    "i would like you to",
    "i'd like you to",
    "i want you to",
    "i need you to",
    "would you please",
    "could you please",
    "can you please",
    "will you please",
    "can you just",
    "could you just",
    "go ahead and",
    "would you",
    "could you",
    "can you",
    "will you",
    "please",
    "okay",
    "just",
    "hey",
    "ok",
];

/// Said after one.
const POLITE_ENDS: &[&str] = &[
    "please",
    "thank you",
    "thanks",
    "for me",
    "right now",
    "now",
];

/// `text` in lower case with single spaces, without the politeness round it.
fn plain(text: &str) -> String {
    let lowered = strip_noise(text).to_lowercase().replace('’', "'");
    let joined = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = without_polite_start(trim(&joined));
    while let Some(shorter) = POLITE_ENDS.iter().find_map(|end| before(rest, end)) {
        rest = shorter;
    }
    rest.to_owned()
}

/// Lower-case `text` from where its politeness ends.
pub(super) fn without_polite_start(text: &str) -> &str {
    let mut rest = text;
    while let Some(shorter) = POLITE_STARTS.iter().find_map(|start| after(rest, start)) {
        rest = shorter;
    }
    rest
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| !c.is_alphanumeric())
}

/// What follows `start`, when `text` begins with those whole words and goes on.
fn after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(start)?;
    let whole = rest.starts_with(|c: char| !c.is_alphanumeric() && c != '\'');
    let rest = trim(rest);
    (whole && !rest.is_empty()).then_some(rest)
}

/// What comes before `end`, when `text` finishes with those whole words.
fn before<'a>(text: &'a str, end: &str) -> Option<&'a str> {
    let rest = text.strip_suffix(end)?;
    let whole = rest.ends_with(|c: char| !c.is_alphanumeric() && c != '\'');
    let rest = trim(rest);
    (whole && !rest.is_empty()).then_some(rest)
}

/// "pause", "skip to the next song", "turn it down 20": an order for the
/// player, not a song. "Play" alone carries on where it was; a name after
/// "play" is a song to look up.
pub(crate) fn command(text: &str) -> Option<Command> {
    let said = words(&plain(text));
    let said: Vec<&str> = said.iter().map(String::as_str).collect();
    transport(&said).or_else(|| volume(&said))
}

fn transport(said: &[&str]) -> Option<Command> {
    // After "play" nearly anything can be a song, so only these are not.
    if let ["play", rest @ ..] = said {
        let rest = match rest {
            ["the", rest @ ..] => rest,
            rest => rest,
        };
        return match rest {
            []
            | ["it" | "this" | "music" | "song" | "track"]
            | ["this" | "my", "song" | "track" | "music"] => Some(Command::Play),
            ["next"] | ["next" | "another" | "different", "song" | "track" | "one"] => {
                Some(Command::Skip)
            }
            ["a", "different", "song" | "track" | "one"] => Some(Command::Skip),
            ["previous"]
            | ["previous" | "last", "song" | "track" | "one"]
            | ["song" | "track" | "one", "before"]
            | ["song" | "track" | "one", "before", "this"] => Some(Command::Previous),
            _ => None,
        };
    }
    // "Take me back", but "next to me" is a song.
    let said = match said {
        ["take", "me", rest @ ..] => rest,
        said => said,
    };
    let names_a_song = said
        .iter()
        .any(|word| matches!(*word, "song" | "songs" | "track" | "one"));
    let core: Vec<&str> = said
        .iter()
        .copied()
        .filter(|word| {
            !matches!(
                *word,
                "the"
                    | "a"
                    | "to"
                    | "on"
                    | "this"
                    | "that"
                    | "it"
                    | "my"
                    | "go"
                    | "move"
                    | "take"
                    | "jump"
                    | "song"
                    | "songs"
                    | "track"
                    | "one"
                    | "music"
                    | "playback"
            )
        })
        .collect();
    match core.as_slice() {
        ["resume"]
        | ["continue"]
        | ["unpause"]
        | ["keep" | "start" | "continue" | "resume", "playing"]
        | ["keep", "going"]
        | ["carry"] => Some(Command::Play),
        // "Start" alone is a song's name as much as an order.
        ["start"] if said.len() > 1 => Some(Command::Play),
        ["pause"] | ["stop"] | ["hold"] | ["pause" | "stop", "playing"] => Some(Command::Pause),
        ["skip"]
        | ["next"]
        | ["forward"]
        | ["skip", "next" | "ahead" | "forward" | "over" | "past"] => Some(Command::Skip),
        ["change" | "another" | "different"] if names_a_song => Some(Command::Skip),
        ["previous"]
        | ["back"]
        | ["skip" | "return" | "back", "previous" | "back"]
        | ["back" | "skip" | "return", "last"] => Some(Command::Previous),
        ["last" | "before"] if names_a_song => Some(Command::Previous),
        _ => None,
    }
}

/// The volume in any words: "volume 40", "turn it down to 20", "lower the
/// volume by 15 percent", "a bit louder", "mute".
fn volume(said: &[&str]) -> Option<Command> {
    match said {
        ["mute"] | ["mute", "it" | "this" | "music" | "sound" | "audio"] => {
            return Some(Command::Mute);
        }
        [
            "mute",
            "the",
            "music" | "sound" | "audio" | "volume" | "song",
        ] => {
            return Some(Command::Mute);
        }
        ["unmute", ..] if said.len() <= 3 => return Some(Command::Unmute),
        // "set 40"
        ["set", rest @ ..] if number(rest).is_some() => return number(rest).map(Command::Volume),
        _ => {}
    }

    let mut direction: Option<i8> = None;
    let mut step = STEP;
    let mut spoken_number: Vec<&str> = Vec::new();
    // "to 20" is where to end up; "by 20" is how far to go.
    let (mut target, mut amount) = (false, false);
    let (mut names_volume, mut names_it, mut verb) = (false, false, false);
    let (mut sized, mut too, mut all_the_way, mut off) = (false, false, false, false);
    let mut level: Option<u8> = None;
    for (at, word) in said.iter().enumerate() {
        match *word {
            "volume" | "sound" | "audio" | "loudness" => names_volume = true,
            "it" | "music" | "song" | "this" | "that" | "everything" | "track" => names_it = true,
            "turn" | "make" | "set" | "put" | "change" | "bring" | "crank" | "adjust" | "take"
            | "keep" => verb = true,
            "up" | "raise" | "increase" | "boost" | "higher" | "high" => {
                direction.get_or_insert(1);
            }
            "louder" | "loud" => {
                direction.get_or_insert(1);
                sized = true;
            }
            "down" | "lower" | "decrease" | "reduce" | "low" => {
                direction.get_or_insert(-1);
            }
            // "Drop it" and "cut" are said of songs too, so they need "volume".
            "drop" | "cut" if said.contains(&"volume") => {
                direction.get_or_insert(-1);
            }
            "quieter" | "softer" | "quiet" => {
                direction.get_or_insert(-1);
                sized = true;
            }
            "to" | "at" => target = true,
            "by" => amount = true,
            "bit" | "little" | "slightly" | "tad" | "touch" => step = SMALL_STEP,
            "lot" | "much" | "way" if said.get(at.wrapping_sub(1)) != Some(&"the") => {
                step = LARGE_STEP;
            }
            "way" if at >= 2 && said[at - 2] == "all" => all_the_way = true,
            "too" => too = true,
            "off" => off = true,
            "max" | "maximum" | "full" => level = Some(100),
            "minimum" | "min" => level = Some(0),
            "half" | "halfway" => level = Some(50),
            word if number(&[word]).is_some() || word == "hundred" => spoken_number.push(word),
            "the" | "a" | "of" | "all" | "percent" | "percentage" | "my" | "its" | "is" | "be"
            | "some" | "more" | "notch" | "notches" | "point" | "points" | "just" => {}
            _ => return None,
        }
    }

    // "It's too loud" asks for the opposite of what it says.
    if too {
        direction = direction.map(|way| -way);
    }
    // Something has to be about loudness: "up" or "40" alone is not.
    let about_volume = names_volume || (names_it && (verb || direction.is_some())) || sized;
    if !about_volume {
        return None;
    }
    if off {
        return (verb && names_volume).then_some(Command::Mute);
    }
    let said_number = !spoken_number.is_empty();
    let value = number(&spoken_number);
    match (direction, value) {
        // A number nobody can set, such as 150, is not guessed at.
        (_, None) if said_number => None,
        (Some(_), Some(value)) if target && !amount => Some(Command::Volume(value)),
        (Some(way), Some(value)) => Some(Command::VolumeBy(way * value as i8)),
        // Without "up" or "down" it is a level, but "set it by 20" is neither.
        (None, Some(value)) => {
            (!amount && (names_volume || verb)).then_some(Command::Volume(value))
        }
        (Some(1), None) if all_the_way => Some(Command::Volume(100)),
        (Some(_), None) if all_the_way => Some(Command::Volume(0)),
        // "Cut it by half" would need the volume it is at now.
        (_, None) if level.is_some() => (!amount).then_some(level.map(Command::Volume)?),
        (Some(way), None) => Some(Command::VolumeBy(way * step)),
        (None, None) => None,
    }
}

/// A number from 0 to 100 said as digits ("50") or in words ("fifty", "one
/// hundred").
fn number(words: &[&str]) -> Option<u8> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    // "percent" and "a" ("a hundred") add nothing.
    let words: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !matches!(*word, "percent" | "a" | "and" | "to" | "at"))
        .collect();
    match words.as_slice() {
        [] => None,
        [only] => {
            if only.starts_with(|c: char| c.is_ascii_digit()) {
                // Too big to set, but still a number: the caller must know.
                return only.parse::<u8>().ok().filter(|value| *value <= 100);
            }
            if *only == "hundred" {
                return Some(100);
            }
            if let Some(at) = ONES.iter().position(|word| word == only) {
                return Some(at as u8);
            }
            TENS.iter()
                .position(|word| word == only)
                .map(|at| (at as u8 + 2) * 10)
        }
        ["one", "hundred"] => Some(100),
        [tens, ones] => {
            let tens = TENS.iter().position(|word| word == tens)? as u8 + 2;
            let ones = ONES[1..10].iter().position(|word| word == ones)? as u8 + 1;
            Some(tens * 10 + ones)
        }
        _ => None,
    }
}

/// How a request for the queue begins.
const QUEUE_STARTS: &[&str] = &[
    "queue up", "cue up", "line up", "enqueue", "queue", "cue", "add",
];

/// How it can begin when it also ends by naming the queue.
const LOOSE_STARTS: &[&str] = &["put on", "put", "throw", "stick", "play"];

/// "Queue" as speech models write it.
const QUEUE_NAMES: &[&str] = &["queue", "cue", "q", "kew"];

/// Reads "add blinding lights to the queue" and "queue up africa by toto".
/// `None` when nothing was asked of the queue.
pub(crate) fn queued(text: &str) -> Option<Queued> {
    let text = plain(text);
    let (body, tail) = match queue_end(&text) {
        Some((body, next)) => (body, Some(next)),
        None => (text.as_str(), None),
    };
    let strict = QUEUE_STARTS.iter().find_map(|start| after(body, start));
    let (song, next) = match (strict, tail) {
        (Some(song), Some(next)) => (song, next),
        // "Queue africa next": only here, as "play thank u, next" is a song.
        (Some(song), None) => match before(song, "up next").or_else(|| before(song, "next")) {
            Some(song) => (song, true),
            None => (song, false),
        },
        (None, Some(next)) => (
            LOOSE_STARTS.iter().find_map(|start| after(body, start))?,
            next,
        ),
        (None, None) => return None,
    };
    // "Add to the queue africa by toto" names it in the middle.
    let song = QUEUE_NAMES
        .iter()
        .flat_map(|name| {
            [
                format!("to the {name}"),
                format!("to my {name}"),
                format!("to {name}"),
            ]
        })
        .find_map(|middle| after(song, &middle))
        .unwrap_or(song);
    let song = after(song, "the song").unwrap_or(song);
    // "Queue by Dent May" is a song's name, not an order.
    if song.starts_with("by ") {
        return None;
    }
    if matches!(
        song,
        "this" | "it" | "that" | "this song" | "that song" | "this track" | "the current song"
    ) {
        return Some(Queued { song: None, next });
    }
    parse(song).map(|song| Queued {
        song: Some(song),
        next,
    })
}

/// Splits the words that name the queue off the end, with whether they ask
/// for the very next place in it.
fn queue_end(text: &str) -> Option<(&str, bool)> {
    for end in [
        "after this song",
        "after this track",
        "after this one",
        "after this",
        "after that",
    ] {
        if let Some(body) = before(text, end) {
            // "To the queue after this" says both.
            return Some(queue_end(body).map_or((body, true), |(body, _)| (body, true)));
        }
    }
    let (named, next) = match before(text, "next") {
        Some(named) => (named, true),
        None => (text, false),
    };
    for name in QUEUE_NAMES {
        let Some(mut body) = before(named, name) else {
            continue;
        };
        for word in ["the", "my"] {
            body = before(body, word).unwrap_or(body);
        }
        let front = before(body, "next in").or_else(|| before(body, "up next in"));
        if let Some(body) = front {
            return Some((body, true));
        }
        for word in ["into", "onto", "to", "in", "on"] {
            if let Some(body) = before(body, word) {
                return Some((body, next));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(expected: Command, phrases: &[&str]) {
        for said in phrases {
            assert_eq!(command(said), Some(expected), "{said}");
        }
    }

    fn song(said: &str) -> Option<(String, Option<String>, bool)> {
        let queued = queued(said)?;
        let song = queued.song?;
        Some((song.title, song.artist, queued.next))
    }

    #[test]
    fn playing_and_pausing_in_other_words() {
        all(
            Command::Play,
            &[
                "play",
                "play the music",
                "play it",
                "play this song",
                "resume",
                "resume playing",
                "Can you resume the music?",
                "unpause it",
                "keep playing",
                "start the music",
                "carry on",
            ],
        );
        all(
            Command::Pause,
            &[
                "pause",
                "pause please",
                "pause the music",
                "could you please stop the music",
                "stop playing",
                "stop this song",
                "hold on",
            ],
        );
    }

    #[test]
    fn skipping_in_other_words() {
        all(
            Command::Skip,
            &[
                "skip",
                "next",
                "next song",
                "Skip to next song.",
                "skip to the next song",
                "skip this song",
                "skip this one please",
                "skip ahead",
                "go to the next track",
                "move on to the next song",
                "play the next song",
                "play next",
                "play another song",
                "play a different song",
                "can you change the song",
                "next one, thanks",
            ],
        );
        all(
            Command::Previous,
            &[
                "previous",
                "previous song",
                "go to previous song",
                "go to the previous track",
                "go back",
                "go back a song",
                "go back one song",
                "take me back to the last song",
                "skip back",
                "last song",
                "play the previous song",
                "play the last song",
                "play the song before this",
                "the song before",
            ],
        );
    }

    #[test]
    fn a_volume_to_go_to() {
        for (said, expected) in [
            ("volume 100", 100),
            ("Volume ten.", 10),
            ("volume forty five", 45),
            ("volume one hundred", 100),
            ("set volume to 30 percent", 30),
            ("set the volume to 30%", 30),
            ("volume at 20", 20),
            ("volume zero", 0),
            ("set 40", 40),
            ("set it to 40", 40),
            ("turn it down to 20", 20),
            ("lower the volume to twenty percent", 20),
            ("turn the music up to 80", 80),
            ("change the volume to 55", 55),
            ("max volume", 100),
            ("full volume", 100),
            ("turn it up to the max", 100),
            ("turn it all the way up", 100),
            ("turn the volume all the way down", 0),
            ("half volume", 50),
            ("set the volume to half", 50),
        ] {
            assert_eq!(command(said), Some(Command::Volume(expected)), "{said}");
        }
    }

    #[test]
    fn a_volume_to_move_by() {
        for (said, expected) in [
            ("lower volume by 20", -20),
            ("lower the volume by 15 percent", -15),
            ("lower the volume 15%", -15),
            ("turn it down by twenty five", -25),
            ("turn it down 10", -10),
            ("reduce the volume by 30 percent", -30),
            ("decrease volume by five", -5),
            ("drop the volume by 20", -20),
            ("volume down 30", -30),
            ("raise the volume by 10", 10),
            ("turn it up by 20 percent", 20),
            ("increase volume 40", 40),
            ("volume up", 10),
            ("turn it up", 10),
            ("turn up the music", 10),
            ("turn the volume down", -10),
            ("louder", 10),
            ("make it louder", 10),
            ("quieter please", -10),
            ("a little quieter", -5),
            ("turn it down a bit", -5),
            ("turn it up just a little bit", 5),
            ("a lot louder", 25),
            ("much quieter", -25),
            ("turn it way down", -25),
            ("it's too loud", -10),
            ("this is too quiet", 10),
            ("turn it down a notch", -10),
        ] {
            assert_eq!(command(said), Some(Command::VolumeBy(expected)), "{said}");
        }
    }

    #[test]
    fn muting() {
        all(
            Command::Mute,
            &["mute", "mute it", "mute the music", "turn the sound off"],
        );
        all(Command::Unmute, &["unmute", "unmute the music"]);
    }

    #[test]
    fn songs_that_sound_like_orders_are_still_songs() {
        for said in [
            "play blinding lights",
            "play turn it up",
            "play next to me by emeli sande",
            "play don't stop the music",
            "play thank u next",
            "play go back to december",
            "play the one that got away",
            "play one more time",
            "play stop by spice girls",
            "play louder than words",
            "skipping stones",
            "turn down for what",
            "don't stop the music",
            "don't stop me now",
            "back to december",
            "back to black",
            "last christmas",
            "next to me",
            "up",
            "down",
            "higher",
            "higher by creed",
            "start",
            "sound of silence",
            "the sound",
            "drop it",
            "one",
            "7 rings",
            "forty",
            "volume",
            "volume 150",
            "queue",
        ] {
            assert_eq!(command(said), None, "{said}");
            assert_eq!(queued(said), None, "{said}");
        }
    }

    #[test]
    fn adding_a_song_to_the_queue_in_other_words() {
        for said in [
            "add africa by toto to queue",
            "Add Africa by Toto to the queue.",
            "add africa by toto to my queue please",
            "can you add africa by toto to the cue",
            "add africa by toto",
            "add the song africa by toto to the queue",
            "add to the queue africa by toto",
            "queue africa by toto",
            "queue up africa by toto",
            "cue up africa by toto",
            "put africa by toto in the queue",
            "put africa by toto on the queue",
            "throw africa by toto in the queue",
            "play africa by toto in the queue",
        ] {
            assert_eq!(
                song(said),
                Some(("africa".into(), Some("toto".into()), false)),
                "{said}"
            );
        }
        for said in [
            "queue africa by toto next",
            "add africa by toto to the queue next",
            "put africa by toto next in the queue",
            "play africa by toto after this",
            "play africa by toto after this song",
            "add africa by toto to the queue after this one",
        ] {
            assert_eq!(
                song(said),
                Some(("africa".into(), Some("toto".into()), true)),
                "{said}"
            );
        }
        assert_eq!(
            song("queue stand by me by ben e. king"),
            Some(("stand by me".into(), Some("ben e. king".into()), false))
        );
    }

    #[test]
    fn this_is_the_song_that_is_playing() {
        for said in [
            "add this to the queue",
            "add this song to queue",
            "queue this",
        ] {
            assert_eq!(
                queued(said),
                Some(Queued {
                    song: None,
                    next: false
                }),
                "{said}"
            );
        }
    }

    #[test]
    fn no_order_for_the_queue_is_also_an_order_for_the_player() {
        assert_eq!(command("add africa to the queue"), None);
        assert_eq!(command("queue this"), None);
        assert_eq!(queued("play africa by toto"), None);
        assert_eq!(queued("skip to the next song"), None);
        assert_eq!(queued("queue by dent may"), None);
    }
}
