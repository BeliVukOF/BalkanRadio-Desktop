//! Song titles from the stations' own endpoints (port of now_playing_service.dart).
use crate::stations::http;
use serde_json::Value;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use tungstenite::Message;

const TIMEOUT: Duration = Duration::from_secs(8);

/// None of the audio streams carry ICY titles, so every station needs a side channel.
enum Source {
    /// Channel name in the text files the official player polls.
    ExtraFm(&'static str),
    /// Status page listing the title of every mount.
    Icecast(&'static str),
    /// Stream key of the official player's JSON endpoint.
    Otvoreni(&'static str),
    Melodia,
    PlayRadio,
}

fn source(url: &str) -> Option<Source> {
    // By mount id: the same channel is reachable through relay1 and relay2.
    Some(if url.contains("/radio/8190") {
        Source::ExtraFm("live")
    } else if url.contains("/radio/8170") {
        Source::ExtraFm("throwback")
    } else if url.contains("/radio/8360") {
        Source::ExtraFm("fresh")
    } else if url.contains("live.top-media.al") {
        Source::Icecast("https://live.top-media.al/status-json.xsl")
    } else if url.contains("168.119.74.185") {
        Source::Icecast("http://168.119.74.185:8150/status-json.xsl")
    } else if url.contains("stream.otvoreni.hr") {
        let keys = ["chill", "hot", "love", "fitness"];
        let mount = url.rsplit('/').next();
        Source::Otvoreni(
            keys.into_iter()
                .find(|k| mount == Some(k))
                .unwrap_or("otvoreni"),
        )
    } else if url.contains("stream.rcs.revma.com/8tdwa6ez1duvv") {
        Source::Melodia
    } else if url.contains("playradio.rs") {
        Source::PlayRadio
    } else {
        return None;
    })
}

pub fn supports_title(stream_url: &str) -> bool {
    source(stream_url).is_some()
}

/// Blocking, 8 s timeout in all (plus DNS for Play Radio): call from a thread. None = no source or nothing published.
pub fn fetch(stream_url: &str) -> Option<String> {
    let deadline = Instant::now() + TIMEOUT;
    let title = match source(stream_url)? {
        Source::ExtraFm(channel) => {
            let file = |kind| {
                get(
                    deadline,
                    &format!("https://streaming.extrafm.hr/stream/infoice/{channel}_{kind}.txt"),
                )
            };
            // The current-song file is sometimes written empty; the history always has the song.
            file("")
                .and_then(|t| clean(&t))
                .or_else(|| extra_fm_history(&file("h")?))
        }
        Source::Icecast(status) => icecast(&get(deadline, status)?, stream_url),
        Source::Otvoreni(key) => artist_title(&json(&get(
            deadline,
            &format!(
                "https://otvoreni.hr/umbraco/Surface/NowPlayingSurface/GetNowPlaying?stream={key}"
            ),
        )?)?),
        Source::Melodia => jsonp(&get(deadline, "https://radiomelodia.gr/api/nowonair/")?),
        Source::PlayRadio => play_radio(&play_radio_message(deadline)?),
    };
    clean(&title?)
}

/// One line, short enough that a hostile answer cannot stall the text layout.
fn clean(title: &str) -> Option<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then(|| title.chars().take(200).collect())
}

fn json(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

/// The song is in the cell before the one marked "CURRENT SONG".
fn extra_fm_history(html: &str) -> Option<String> {
    let before = html.split_once("<B>CURRENT SONG</B>")?.0;
    clean(before.rsplit("</TD>").nth(1)?.rsplit("<TD>").next()?)
}

fn icecast(status: &str, stream_url: &str) -> Option<String> {
    let path = stream_url.split(['?', '#']).next()?;
    let mount = format!("/{}", path.rsplit('/').next()?).to_lowercase();
    let status = json(status)?;
    let sources = &status["icestats"]["source"];
    // Icecast writes a bare object instead of a list when there is only one mount.
    let sources = sources
        .as_array()
        .map_or(std::slice::from_ref(sources), Vec::as_slice);
    sources
        .iter()
        .filter(|s| {
            s["listenurl"]
                .as_str()
                .is_some_and(|u| u.to_lowercase().ends_with(&mount))
        })
        .find_map(|s| clean(s["title"].as_str()?))
}

fn artist_title(data: &Value) -> Option<String> {
    let parts = ["artist", "title"].map(|key| data[key].as_str().unwrap_or_default().trim());
    clean(
        &parts
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" - "),
    )
}

/// NowOnAir({...})
fn jsonp(text: &str) -> Option<String> {
    artist_title(&json(text.split_once('(')?.1.rsplit_once(')')?.0)?)
}

fn play_radio(message: &str) -> Option<String> {
    artist_title(&json(message)?["nowPlaying"])
        // Sent while no song is playing.
        .filter(|title| !title.eq_ignore_ascii_case("PLAY RADIO - LIVE"))
}

fn get(deadline: Instant, url: &str) -> Option<String> {
    body(http(left(deadline)?).get(url).call())
}

/// Time until the deadline; None once it has passed.
fn left(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
}

fn body(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Option<String> {
    let bytes = response.ok()?.body_mut().read_to_vec().ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The websocket pushes the current song on connect and on every change; one message is enough.
fn play_radio_message(deadline: Instant) -> Option<String> {
    let answer = json(&body(
        http(left(deadline)?)
            .post("https://playradio.rs/ajax/getSocket.php")
            .send_empty(),
    )?)?;
    let url = answer["socket"]
        .as_str()
        .filter(|u| u.starts_with("wss://"))?;
    let uri: ureq::http::Uri = url.parse().ok()?;
    let address = (uri.host()?, uri.port_u16().unwrap_or(443))
        .to_socket_addrs()
        .ok()?
        .next()?;
    let stream = TcpStream::connect_timeout(&address, left(deadline)?).ok()?;
    let (mut socket, _) = tungstenite::client_tls(url, Timed { stream, deadline }).ok()?;
    loop {
        if let Message::Text(text) = socket.read().ok()? {
            let _ = socket.close(None);
            return Some(text.to_string());
        }
    }
}

/// A socket timeout restarts with every byte; this one covers the handshakes and all reads.
#[derive(Debug)]
struct Timed {
    stream: TcpStream,
    deadline: Instant,
}

impl Timed {
    fn left(&self) -> io::Result<Option<Duration>> {
        left(self.deadline)
            .map(Some)
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for Timed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(self.left()?)?;
        self.stream.read(buffer)
    }
}

impl Write for Timed {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(self.left()?)?;
        self.stream.write(buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_fm() {
        let html = r#"<TABLE><TR><TD><B>PLAYED @</B></TD><TD><B>SONG TITLE</B></TD></TR><TR><TD>2026-11-05 22:34:51</TD><TD>COBY - ZIVI KAD JE NOC</TD><TD STYLE="PADDING: 0 1EM;"><B>CURRENT SONG</B></TD></TR><TR><TD>22:32:50</TD><TD>POPOV</TD></TR>"#;
        assert_eq!(
            extra_fm_history(html).as_deref(),
            Some("COBY - ZIVI KAD JE NOC")
        );
        assert_eq!(extra_fm_history("<TABLE></TABLE>"), None);
        assert_eq!(extra_fm_history("<B>CURRENT SONG</B>"), None);
    }

    #[test]
    fn icecast_picks_the_mount() {
        let list = r#"{"icestats":{"source":[
            {"listenurl":"http://1.2.3.4:80/mmr","title":"Tiri X Besa - Nihna"},
            {"listenurl":"http://1.2.3.4:80/TAR","title":" Other  song\n"},
            {"listenurl":"http://1.2.3.4:80/empty","title":""}, 5]}}"#;
        let title = |mount: &str| icecast(list, &format!("https://live.top-media.al/{mount}"));
        assert_eq!(title("mmr").as_deref(), Some("Tiri X Besa - Nihna"));
        assert_eq!(title("tar?x=1/2").as_deref(), Some("Other song"));
        assert_eq!(title("empty"), None);
        assert_eq!(title("r"), None);
        let single = r#"{"icestats":{"source":{"listenurl":"http://h/live","title":"One"}}}"#;
        assert_eq!(icecast(single, "http://h:1/live").as_deref(), Some("One"));
        assert_eq!(icecast(r#"{"icestats":{}}"#, "http://h/live"), None);
        assert_eq!(icecast("<html>", "http://h/live"), None);
    }

    #[test]
    fn long_titles_are_cut() {
        assert_eq!(clean(&"š".repeat(5000)), Some("š".repeat(200)));
    }

    /// Sends one byte every 50 ms for ever.
    #[test]
    fn a_dripping_server_cannot_hold_the_thread() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut stream = server.accept().unwrap().0;
            while stream.write_all(b"H").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let start = Instant::now();
        let mut stream = Timed {
            stream: TcpStream::connect(address).unwrap(),
            deadline: start + Duration::from_millis(500),
        };
        assert!(stream.read_to_end(&mut Vec::new()).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn artist_and_title() {
        let join = |text: &str| artist_title(&json(text).unwrap());
        assert_eq!(
            join(r#"{"artist":" A ","title":"T"}"#).as_deref(),
            Some("A - T")
        );
        assert_eq!(join(r#"{"artist":"","title":"T"}"#).as_deref(), Some("T"));
        assert_eq!(join(r#"{"artist":"A","title":null}"#).as_deref(), Some("A"));
        assert_eq!(join("{}"), None);
        let melodia =
            r#"NowOnAir({"artist":"\u039d\u03cc\u03c4\u03b7\u03c2","title":"Song (Live) "});"#;
        assert_eq!(jsonp(melodia).as_deref(), Some("Νότης - Song (Live)"));
        assert_eq!(jsonp("nothing"), None);
        let socket = r#"{"nowPlaying":{"artist":"PINK","title":"SO WHAT"},"history":[]}"#;
        assert_eq!(play_radio(socket).as_deref(), Some("PINK - SO WHAT"));
        assert_eq!(
            play_radio(r#"{"nowPlaying":{"artist":"Play Radio","title":"Live"}}"#),
            None
        );
        assert_eq!(play_radio(r#"{"other":1}"#), None);
    }

    #[test]
    #[ignore = "network"]
    fn live_titles() {
        let stations = crate::stations::load();
        let missing = std::thread::scope(|scope| {
            let threads: Vec<_> = stations
                .iter()
                .filter(|s| supports_title(&s.stream_url))
                .map(|s| (s, scope.spawn(|| fetch(&s.stream_url))))
                .collect();
            assert_eq!(threads.len(), 10);
            threads
                .into_iter()
                .map(|(s, thread)| (s.name.as_str(), thread.join().unwrap()))
                .inspect(|(name, title)| println!("{name}: {title:?}"))
                .filter(|(_, title)| title.is_none())
                .count()
        });
        println!("{missing} without a title");
        // A station between songs may publish nothing, a broken port loses most of them.
        assert!(missing <= 3);
    }
}
