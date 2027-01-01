//! Song titles. Most stations that publish one send it inside the audio stream (see live.rs);
//! ../now_playing.json lists the others with the address their own website uses, and the texts
//! that are no song. The Android and web apps read the same file.
use crate::prefs::{data_dir, write_atomic};
use crate::stations::http;
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(8);
const BUNDLED: &str = include_str!("../now_playing.json");
const REMOTE: &str =
    "https://raw.githubusercontent.com/BeliVukOF/BalkanRadio/main/now_playing.json";
const CACHE: &str = "now_playing.json";

/// A request failed or its answer makes no sense, which says nothing about the song.
#[derive(Debug, PartialEq)]
pub struct Unusable;

#[derive(Clone)]
enum Kind {
    /// Inside the audio stream.
    Stream,
    /// What the station sends is wrong: show nothing.
    Nothing,
    /// Status page listing the title of every mount.
    Icecast,
    /// Paths such as `song.artist`.
    Json { artist: String, title: String },
    /// Patterns with one group.
    Html { artist: Regex, title: Regex },
}

#[derive(Clone)]
struct Source {
    /// Part of the stream address this entry is for.
    part: String,
    kind: Kind,
    url: String,
    /// The station sends "Title - Artist".
    title_first: bool,
}

impl Source {
    fn parse(entry: &Value) -> Option<Self> {
        let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
        let (part, url) = (text("match"), text("url"));
        let kind = match entry["type"].as_str()? {
            "stream" => Kind::Stream,
            "none" => Kind::Nothing,
            "icecast" => Kind::Icecast,
            "json" => Kind::Json {
                artist: text("artist"),
                title: text("title"),
            },
            "html" => Kind::Html {
                artist: Regex::new(&text("artist")).ok()?,
                title: Regex::new(&text("title")).ok()?,
            },
            _ => return None,
        };
        let polled = !matches!(kind, Kind::Stream | Kind::Nothing);
        let web = url.starts_with("http://") || url.starts_with("https://");
        (!part.is_empty() && (web || !polled)).then(|| Self {
            part,
            kind,
            url,
            title_first: entry["titleFirst"] == true,
        })
    }

    /// The song in the answer of `url`; Ok(None) between songs.
    fn read(&self, body: &str, stream_url: &str) -> Result<Option<String>, Unusable> {
        Ok(match &self.kind {
            Kind::Icecast => icecast(&json(body)?, stream_url),
            Kind::Json { artist, title } => {
                let data = json(without_callback(body))?;
                join([at(&data, artist), at(&data, title)])
            }
            Kind::Html { artist, title } => join([artist, title].map(|pattern| {
                let found = pattern.captures(body)?.get(1)?;
                Some(found.as_str().to_owned())
            })),
            Kind::Stream | Kind::Nothing => None,
        })
    }
}

/// How to learn the song of each station.
#[derive(Clone)]
pub struct TitleSources {
    sources: Vec<Source>,
    not_songs: Vec<Regex>,
}

impl TitleSources {
    /// None for a file this version cannot read; a single bad entry is skipped.
    fn parse(text: &str) -> Option<Self> {
        let data: Value = serde_json::from_str(text).ok()?;
        if data["version"] != 1 {
            return None;
        }
        let not_song = |pattern: &Value| {
            RegexBuilder::new(&format!("^(?:{})$", pattern.as_str()?))
                .case_insensitive(true)
                .build()
                .ok()
        };
        Some(Self {
            sources: data["stations"]
                .as_array()?
                .iter()
                .filter_map(Source::parse)
                .collect(),
            not_songs: data["notSongs"]
                .as_array()?
                .iter()
                .filter_map(not_song)
                .collect(),
        })
    }

    /// The last downloaded list, or the bundled one. Never touches the network.
    pub fn load() -> Self {
        data_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join(CACHE)))
            .ok()
            .and_then(|text| Self::parse(&text))
            .or_else(|| Self::parse(BUNDLED))
            .expect("the bundled list is tested")
    }

    /// Blocking: call from a thread. None keeps the list in use.
    pub fn download() -> Option<Self> {
        let text = get(REMOTE).ok()?;
        let sources = Self::parse(&text)?;
        if let Ok(dir) = data_dir() {
            let _ = write_atomic(&dir.join(CACHE), text.as_bytes());
        }
        Some(sources)
    }

    fn of(&self, stream_url: &str) -> Option<&Source> {
        self.sources.iter().find(|s| stream_url.contains(&s.part))
    }

    /// The title comes from an address next to the stream.
    pub fn is_polled(&self, stream_url: &str) -> bool {
        self.of(stream_url)
            .is_some_and(|s| !matches!(s.kind, Kind::Stream | Kind::Nothing))
    }

    /// Blocking: call from a thread. Ok(None) when the station is between songs.
    pub fn fetch(&self, stream_url: &str) -> Result<Option<String>, Unusable> {
        let source = self.of(stream_url).ok_or(Unusable)?;
        let title = source.read(&get(&source.url)?, stream_url)?;
        Ok(title.and_then(|title| self.clean(&title, source.title_first)))
    }

    /// The song in a title found inside the stream; None when that is not where it belongs.
    pub fn song_in_stream(&self, stream_url: &str, raw: &str) -> Option<String> {
        match self.of(stream_url) {
            Some(source) if !matches!(source.kind, Kind::Stream) => None,
            source => self.clean(raw, source.is_some_and(|s| s.title_first)),
        }
    }

    /// "Artist - Title", or None when it is no song.
    fn clean(&self, raw: &str, title_first: bool) -> Option<String> {
        let title = clean(raw, title_first)?;
        (!self.not_songs.iter().any(|p| p.is_match(&title))).then_some(title)
    }
}

/// One line, short enough that a hostile answer cannot stall the text layout.
fn clean(raw: &str, title_first: bool) -> Option<String> {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(?:(amp|quot|apos|lt|gt)|#(\d{1,6}));").unwrap());
    /// Notes of the station's own software at the end, like "[WW2]".
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\[[^\]]{1,6}\]$").unwrap());

    let text = ENTITY.replace_all(raw, |found: &regex::Captures| {
        match found.get(1).map(|name| name.as_str()) {
            Some("amp") => "&".to_owned(),
            Some("quot") => "\"".to_owned(),
            Some("apos") => "'".to_owned(),
            Some("lt") => "<".to_owned(),
            Some(_) => ">".to_owned(),
            None => found[2]
                .parse()
                .ok()
                .and_then(char::from_u32)
                .map_or_else(String::new, String::from),
        }
    });
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // A marker of Enter Zagreb's playout software.
    let text = match text.get(..4) {
        Some(start) if start.eq_ignore_ascii_case("ezg_") => &text[4..],
        _ => &text,
    };
    let text = TAG.replace(text, "");
    let mut parts: Vec<_> = text
        .split(" - ")
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != "-")
        .collect();
    // Some stations send the artist twice.
    if parts.len() > 2 && parts[0].to_lowercase() == parts[1].to_lowercase() {
        parts.remove(0);
    }
    if title_first {
        parts.reverse();
    }
    let title: String = parts.join(" - ").chars().take(200).collect();
    (!title.is_empty()).then_some(title)
}

fn join(parts: [Option<String>; 2]) -> Option<String> {
    let parts: Vec<_> = parts
        .iter()
        .flatten()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" - "))
}

fn json(text: &str) -> Result<Value, Unusable> {
    serde_json::from_str(text).map_err(|_| Unusable)
}

/// Some answers are a script: `NowOnAir({...})`.
fn without_callback(body: &str) -> &str {
    let text = body.trim();
    if text.starts_with(['{', '[']) {
        return text;
    }
    text.split_once('(')
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map_or(text, |(inner, _)| inner)
}

/// Follows `a.b.0.c`, also into JSON that is packed in a string.
fn at(data: &Value, path: &str) -> Option<String> {
    let mut value = data.clone();
    for key in path.split('.') {
        if let Value::String(packed) = &value {
            value = serde_json::from_str(packed).ok()?;
        }
        value = match &mut value {
            Value::Object(map) => map.remove(key)?,
            Value::Array(list) => list.get_mut(key.parse::<usize>().ok()?)?.take(),
            _ => return None,
        };
    }
    value.as_str().map(str::to_owned)
}

fn icecast(status: &Value, stream_url: &str) -> Option<String> {
    let path = stream_url.split(['?', '#']).next()?;
    let mount = format!("/{}", path.rsplit('/').next()?).to_lowercase();
    let sources = &status["icestats"]["source"];
    // Icecast writes a bare object instead of a list when there is only one mount.
    let sources = sources
        .as_array()
        .map_or(std::slice::from_ref(sources), Vec::as_slice);
    sources
        .iter()
        .find(|s| {
            s["listenurl"]
                .as_str()
                .is_some_and(|u| u.to_lowercase().ends_with(&mount))
        })
        .and_then(|s| s["title"].as_str())
        .map(str::to_owned)
}

fn get(url: &str) -> Result<String, Unusable> {
    let mut response = http(TIMEOUT).get(url).call().map_err(|_| Unusable)?;
    let bytes = response.body_mut().read_to_vec().map_err(|_| Unusable)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> TitleSources {
        TitleSources::parse(BUNDLED).unwrap()
    }

    /// What the app shows when the station's address gives this answer.
    fn answer(stream_url: &str, body: &str) -> Option<String> {
        let list = bundled();
        assert!(list.is_polled(stream_url));
        let source = list.of(stream_url).unwrap();
        list.clean(&source.read(body, stream_url).unwrap()?, source.title_first)
    }

    #[test]
    fn icecast_picks_the_mount() {
        let status = r#"{"icestats":{"source":[
            {"listenurl":"http://1.2.3.4:80/mmr","title":"Tiri X Besa - Nihna"},
            {"listenurl":"http://1.2.3.4:80/TAR","title":"Top 100 | TOP RADIO"}, 5]}}"#;
        let title = |mount: &str| answer(&format!("https://live.top-media.al/{mount}"), status);
        assert_eq!(title("mmr").as_deref(), Some("Tiri X Besa - Nihna"));
        assert_eq!(title("mmr?x=1/2").as_deref(), Some("Tiri X Besa - Nihna"));
        assert_eq!(title("tar"), None);
        assert_eq!(title("r"), None);
        let single = r#"{"icestats":{"source":{"listenurl":"http://h/live","title":"One"}}}"#;
        let boss = "http://168.119.74.185:8150/live";
        assert_eq!(answer(boss, single).as_deref(), Some("One"));
        assert_eq!(answer(boss, r#"{"icestats":{}}"#), None);
        let list = bundled();
        assert_eq!(
            list.of(boss).unwrap().read("<html>", boss),
            Err(Unusable),
            "a broken answer must not clear the title"
        );
    }

    /// Samples of the real answers, as in the Android app's tests.
    #[test]
    fn every_kind_of_answer() {
        for (stream, body, song) in [
            (
                "https://stream.otvoreni.hr/chill",
                r#"{"artist":"Gibonni","title":"Libar"}"#,
                "Gibonni - Libar",
            ),
            (
                "https://stream.rcs.revma.com/8tdwa6ez1duvv",
                r#"NowOnAir({"artist":"\u039d\u03cc\u03c4\u03b7\u03c2","title":"Song (Live) "});"#,
                "Νότης - Song (Live)",
            ),
            (
                "https://stream.radios.rs:9042/;*.mp3",
                r#"{"radio_id":"11","artist":"Justin Bieber","song":"Sorry"}"#,
                "Justin Bieber - Sorry",
            ),
            (
                "https://naxi128.streaming.rs:9152/;*.mp3",
                r#"{"fields":{"now_playing_json":{"stringValue":"{\"now_playing\":{\"title\":\"Uzalud Pitas\",\"artist\":\"Haustor\"}}"}}}"#,
                "Haustor - Uzalud Pitas",
            ),
            (
                "https://kissfm.live24.gr/kissfmathens",
                r#"<p class="a" data-type="np-artist">SIMON &amp; GARFUNKEL</p><p data-type="np-title" class="b">CECILIA</p>"#,
                "SIMON & GARFUNKEL - CECILIA",
            ),
            (
                "http://liferadio.ddns.net:8000/;",
                r#"{"now_playing":{"song":{"artist":"Bryan Ferry","title":"More than this"}}}"#,
                "Bryan Ferry - More than this",
            ),
            (
                "https://bss1.neterra.tv/veselina/veselina.m3u8",
                r#"{"performer":"Славка Калчева","name":"Бяла Роза"}"#,
                "Славка Калчева - Бяла Роза",
            ),
        ] {
            assert_eq!(answer(stream, body).as_deref(), Some(song));
        }
        assert_eq!(answer("https://stream.otvoreni.hr/chill", "{}"), None);
        let list = json(r#"{"a":[{"b":"x"}]}"#).unwrap();
        assert_eq!(at(&list, "a.0.b").as_deref(), Some("x"));
        assert_eq!(at(&list, "a.1.b"), None);
    }

    #[test]
    fn titles_inside_the_stream() {
        let list = bundled();
        let play = "http://stream.playradio.rs:8001/play.mp3";
        let song = |url: &str, raw: &str| list.song_in_stream(url, raw);
        assert_eq!(
            song(play, "PINK - SO WHAT").as_deref(),
            Some("PINK - SO WHAT")
        );
        let banovina = "https://audio.radio-banovina.hr:7008/stream";
        assert_eq!(
            song(banovina, "NE ZOVI MOJ BROJ - PIRATI").as_deref(),
            Some("PIRATI - NE ZOVI MOJ BROJ")
        );
        // Stuck, and one whose own address is better.
        let stuck = "http://cast5.asurahosting.com/proxy/soundset/stream";
        assert_eq!(song(stuck, "A - B"), None);
        assert_eq!(song("https://stream.otvoreni.hr/chill", "A - B"), None);
        for text in [
            "",
            " - ",
            "Instaliraj Play radio aplikaciju za Android Google smart TV",
            "Antenna5 Radio Network ",
            "RADIO MARIA MACEDONIA - Strumica",
            "Jagodina 91,9 FM - Radio Morava",
            "MUSIC SPOT 2",
            "Stil Radio - EDNOSTAVNO PORAZLICNI",
            "Top 100 Songs Of 2026 | TOP RADIO",
            "Life Radio - Not Available Right Now",
        ] {
            assert_eq!(song(play, text), None, "{text}");
        }
    }

    #[test]
    fn clean_up() {
        for (raw, title) in [
            ("ezg_A  -\n B [WW2]", "A - B"),
            ("ABBA - Abba - Waterloo", "Abba - Waterloo"),
            ("It&#39;s &lt;me&gt; &amp;amp; you", "It's <me> &amp; you"),
            ("č - š", "č - š"),
        ] {
            assert_eq!(clean(raw, false).as_deref(), Some(title));
        }
        assert_eq!(clean(&"š".repeat(5000), false), Some("š".repeat(200)));
    }

    #[test]
    fn every_entry_is_read_and_belongs_to_a_station() {
        let data = json(BUNDLED).unwrap();
        let list = bundled();
        assert_eq!(
            list.sources.len(),
            data["stations"].as_array().unwrap().len()
        );
        assert_eq!(
            list.not_songs.len(),
            data["notSongs"].as_array().unwrap().len()
        );
        let stations = crate::stations::bundled();
        for source in &list.sources {
            let station = stations
                .iter()
                .find(|s| s.stream_url.contains(&source.part))
                .unwrap_or_else(|| panic!("no station for {}", source.part));
            assert_eq!(list.of(&station.stream_url).unwrap().part, source.part);
        }
    }

    #[test]
    fn refuses_unknown_files_and_skips_bad_entries() {
        for bad in [
            "<html>",
            "{}",
            r#"{"version":2,"stations":[],"notSongs":[]}"#,
        ] {
            assert!(TitleSources::parse(bad).is_none());
        }
        let list = TitleSources::parse(
            r#"{"version":1,"notSongs":["(",5,"ad"],"stations":[
            {"match":"a","type":"new"},{"match":"b","type":"none"},{"match":"","type":"none"},
            {"match":"c","type":"json"},{"match":"d","type":"json","url":"file:///c:/x"},
            {"match":"e","type":"html","url":"https://x","artist":"(","title":""},7]}"#,
        )
        .unwrap();
        let parts: Vec<_> = list.sources.iter().map(|s| s.part.as_str()).collect();
        assert_eq!(parts, ["b"]);
        assert_eq!(list.song_in_stream("x", "AD"), None);
        assert_eq!(list.song_in_stream("x", "Adele").as_deref(), Some("Adele"));
    }

    /// Needs BALKAN_RADIO_DATA pointing at a temp dir.
    #[test]
    #[ignore = "network"]
    fn live_titles() {
        let list = TitleSources::download().expect("the list on GitHub");
        assert_eq!(TitleSources::load().sources.len(), list.sources.len());
        let stations = crate::stations::bundled();
        let failed = std::thread::scope(|scope| {
            let threads: Vec<_> = stations
                .iter()
                .filter(|s| list.is_polled(&s.stream_url))
                .map(|s| (s, scope.spawn(|| list.fetch(&s.stream_url))))
                .collect();
            println!("{} stations with an address", threads.len());
            threads
                .into_iter()
                .map(|(s, thread)| (s.name.as_str(), thread.join().unwrap()))
                .inspect(|(name, title)| println!("{name}: {title:?}"))
                .filter(|(_, title)| title.is_err())
                .count()
        });
        // A station's server may be down, a broken port loses most of them.
        assert!(failed <= 3);
    }
}
