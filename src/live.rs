//! Downloads a live MP3 or AAC stream itself and hands Windows one frame at a time.
//! Windows' own HTTP reader runs dry at a fixed point of these endless streams and then pauses for
//! about 3 s, however much the server has already sent.
use crate::stations::tls;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::core::{Error, Ref, Result, HRESULT};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::{
    AudioStreamDescriptor, MediaSource, MediaStreamSample, MediaStreamSource,
    MediaStreamSourceErrorStatus, MediaStreamSourceSampleRequest,
    MediaStreamSourceSampleRequestDeferral, MediaStreamSourceSampleRequestedEventArgs,
    MediaStreamSourceStartingEventArgs,
};
use windows::Media::MediaProperties::AudioEncodingProperties;
use windows::Storage::Streams::DataWriter;

/// Sound Windows collects before it starts, and again after a real network gap.
const RESERVE: Duration = Duration::from_secs(3);
/// Undelivered sound; a full queue makes the download wait, which the server notices.
const MAX_QUEUED: Duration = Duration::from_secs(60);
/// Some servers need more than 20 s to answer.
const ANSWER: Duration = Duration::from_secs(25);
/// No frame in this much data: not a format we know.
const MAX_JUNK: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    aac: bool,
    len: usize,
    rate: u32,
    channels: u32,
    /// Samples per channel.
    samples: u32,
}

impl Frame {
    /// Reads an MPEG layer III or ADTS header.
    fn parse(h: &[u8]) -> Option<Self> {
        if h.len() < 7 || h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
            return None;
        }
        if h[1] & 0xF6 == 0xF0 {
            const RATES: [u32; 13] = [
                96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000,
                7350,
            ];
            let channels = u32::from((h[2] & 1) << 2 | h[3] >> 6);
            let len = usize::from(h[3] & 3) << 11 | usize::from(h[4]) << 3 | usize::from(h[5] >> 5);
            return (matches!(channels, 1 | 2) && len > 7).then_some(Self {
                aac: true,
                len,
                rate: *RATES.get(usize::from(h[2] >> 2 & 15))?,
                channels,
                samples: 1024 * (u32::from(h[6] & 3) + 1),
            });
        }
        const V1: [u32; 15] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ];
        const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let version = h[1] >> 3 & 3; // 3 = MPEG 1, 2 = MPEG 2, 0 = MPEG 2.5
        if version == 1 || h[1] >> 1 & 3 != 1 {
            return None;
        }
        let bitrate = *(if version == 3 { V1 } else { V2 }).get(usize::from(h[2] >> 4))? * 1000;
        let rate = [44100, 48000, 32000].get(usize::from(h[2] >> 2 & 3))?
            >> [2, 0, 1, 0][usize::from(version)];
        let samples = if version == 3 { 1152 } else { 576 };
        (bitrate > 0).then_some(Self {
            aac: false,
            len: (samples / 8 * bitrate / rate) as usize + usize::from(h[2] >> 1 & 1),
            rate,
            channels: if h[3] >> 6 == 3 { 1 } else { 2 },
            samples,
        })
    }

    fn duration(&self) -> Duration {
        Duration::from_secs_f64(f64::from(self.samples) / f64::from(self.rate))
    }

    fn same_format(&self, other: &Self) -> bool {
        (self.aac, self.rate, self.channels) == (other.aac, other.rate, other.channels)
    }
}

/// Takes the next frame off the front of `data`, dropping what is not one. A frame counts only
/// when another header follows it, because sound data can look like a header.
fn next_frame(data: &mut Vec<u8>) -> Option<(Frame, Vec<u8>)> {
    let mut at = 0;
    while data.len() - at >= 7 {
        if let Some(frame) = Frame::parse(&data[at..]) {
            let Some(next) = data.get(at + frame.len..at + frame.len + 7) else {
                break;
            };
            if Frame::parse(next).is_some_and(|n| n.same_format(&frame)) {
                let bytes = data[at..at + frame.len].to_vec();
                data.drain(..at + frame.len);
                return Some((frame, bytes));
            }
        }
        at += 1;
    }
    data.drain(..at);
    None
}

#[derive(Default)]
struct Queue {
    frames: VecDeque<(Frame, Vec<u8>)>,
    queued: Duration,
    /// Where the next frame handed out belongs.
    position: Duration,
    /// Windows asked while the queue was empty.
    waiting: Option<(
        MediaStreamSourceSampleRequest,
        MediaStreamSourceSampleRequestDeferral,
    )>,
    ended: bool,
    closed: bool,
}

impl Queue {
    fn deliver(&mut self, request: &MediaStreamSourceSampleRequest) -> Result<()> {
        // Without a sample Windows takes the stream as finished.
        let Some((frame, bytes)) = self.frames.pop_front() else {
            return Ok(());
        };
        let writer = DataWriter::new()?;
        writer.WriteBytes(&bytes)?;
        let sample =
            MediaStreamSample::CreateFromBuffer(&writer.DetachBuffer()?, self.position.into())?;
        sample.SetDuration(frame.duration().into())?;
        sample.SetKeyFrame(true)?;
        self.position += frame.duration();
        self.queued = self.queued.saturating_sub(frame.duration());
        request.SetSample(&sample)
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the download when dropped.
pub struct Download(Shared);

impl Drop for Download {
    fn drop(&mut self) {
        let waiting = {
            let mut queue = lock(&self.0);
            queue.closed = true;
            queue.waiting.take()
        };
        self.0 .1.notify_all();
        if let Some((_, deferral)) = waiting {
            let _ = deferral.Complete();
        }
    }
}

/// Blocks until the first frame is in. Err means: let Windows open the address itself.
pub fn open(url: &str) -> Result<(MediaSource, Download)> {
    open_within(url, ANSWER)
}

/// `limit` holds for connecting, for the answer and for every silence after it.
fn open_within(url: &str, limit: Duration) -> Result<(MediaSource, Download)> {
    let unknown = || Error::from_hresult(HRESULT(0x80004005u32 as i32));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_connect(Some(limit))
        .timeout_recv_response(Some(limit))
        .timeout_per_read(Some(limit))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|_| unknown())?;
    let mut body = response.into_body().into_reader();
    let mut data = vec![];
    let mut chunk = vec![0; 8 * 1024];
    let (started, mut seen) = (Instant::now(), 0);
    let first = loop {
        let read = body.read(&mut chunk).map_err(|_| unknown())?;
        seen += read;
        data.extend_from_slice(&chunk[..read]);
        if let Some(frame) = next_frame(&mut data) {
            break frame;
        }
        if read == 0 || seen > MAX_JUNK || started.elapsed() > limit {
            return Err(unknown());
        }
    };
    let format = first.0;
    let bitrate = (first.1.len() as f64 * 8.0 / format.duration().as_secs_f64()) as u32;
    let properties = if format.aac {
        AudioEncodingProperties::CreateAacAdts(format.rate, format.channels, bitrate)?
    } else {
        AudioEncodingProperties::CreateMp3(format.rate, format.channels, bitrate)?
    };
    let stream =
        MediaStreamSource::CreateFromDescriptor(&AudioStreamDescriptor::Create(&properties)?)?;
    stream.SetBufferTime(RESERVE.into())?;
    stream.SetCanSeek(false)?;

    let shared: Shared = Arc::default();
    {
        let mut queue = lock(&shared);
        queue.queued = format.duration();
        queue.frames.push_back(first);
    }
    let source = shared.clone();
    stream.SampleRequested(&TypedEventHandler::new(
        move |_, args: Ref<'_, MediaStreamSourceSampleRequestedEventArgs>| {
            let request = args.ok()?.Request()?;
            let mut queue = lock(&source);
            if queue.frames.is_empty() && !queue.ended && !queue.closed {
                let deferral = request.GetDeferral()?;
                queue.waiting = Some((request, deferral));
                return Ok(());
            }
            let result = queue.deliver(&request);
            source.1.notify_all();
            result
        },
    ))?;
    stream.Starting(&TypedEventHandler::new(
        move |_, args: Ref<'_, MediaStreamSourceStartingEventArgs>| {
            args.ok()?
                .Request()?
                .SetActualStartPosition(TimeSpan::default())
        },
    ))?;
    let media = MediaSource::CreateFromMediaStreamSource(&stream)?;
    let download = Download(shared.clone());
    std::thread::spawn(move || {
        loop {
            while let Some((frame, bytes)) = next_frame(&mut data) {
                // Advertisements may come in another format; Windows was promised one.
                if !frame.same_format(&format) {
                    continue;
                }
                let mut queue = lock(&shared);
                while queue.queued > MAX_QUEUED && !queue.closed {
                    queue = shared.1.wait(queue).unwrap_or_else(PoisonError::into_inner);
                }
                if queue.closed {
                    return;
                }
                queue.queued += frame.duration();
                queue.frames.push_back((frame, bytes));
                if let Some((request, deferral)) = queue.waiting.take() {
                    let _ = queue.deliver(&request);
                    drop(queue);
                    let _ = deferral.Complete();
                }
            }
            match body.read(&mut chunk) {
                Ok(read) if read > 0 => data.extend_from_slice(&chunk[..read]),
                _ => break,
            }
            if lock(&shared).closed {
                return;
            }
        }
        let waiting = {
            let mut queue = lock(&shared);
            queue.ended = true;
            queue.waiting.take()
        };
        if let Some((_, deferral)) = waiting {
            let _ = deferral.Complete();
        }
        let _ = stream.NotifyError(MediaStreamSourceErrorStatus::ConnectionToServerLost);
    });
    Ok((media, download))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MPEG 1 layer III, 128 kbit/s, 44.1 kHz, stereo: 417 bytes.
    const MP3: [u8; 7] = [0xFF, 0xFB, 0x90, 0, 0, 0, 0];
    /// AAC LC in ADTS, 22.05 kHz (44.1 kHz with SBR), stereo, 100 bytes.
    const AAC: [u8; 7] = [0xFF, 0xF1, 0x5C, 0x80, 0x0C, 0x9F, 0xFC];

    fn frames(header: [u8; 7], len: usize, count: usize) -> Vec<u8> {
        let mut frame = vec![0; len];
        frame[..7].copy_from_slice(&header);
        frame.repeat(count)
    }

    #[test]
    fn headers() {
        let mp3 = Frame::parse(&MP3).unwrap();
        assert_eq!(
            (mp3.aac, mp3.len, mp3.rate, mp3.channels, mp3.samples),
            (false, 417, 44100, 2, 1152)
        );
        // MPEG 2, 64 kbit/s, 22.05 kHz, mono, padded.
        let low = Frame::parse(&[0xFF, 0xF3, 0x82, 0xC0, 0, 0, 0]).unwrap();
        assert_eq!(
            (low.len, low.rate, low.channels, low.samples),
            (209, 22050, 1, 576)
        );
        let aac = Frame::parse(&AAC).unwrap();
        assert_eq!(
            (aac.aac, aac.len, aac.rate, aac.channels, aac.samples),
            (true, 100, 22050, 2, 1024)
        );
        for bad in [[0u8; 7], [0xFF; 7], *b"OggS\0\x02\0", *b"#EXTM3U"] {
            assert_eq!(Frame::parse(&bad), None);
        }
    }

    #[test]
    fn frames_survive_any_split_and_junk() {
        for (header, len) in [(MP3, 417), (AAC, 100)] {
            // Joining a running stream starts in the middle of a frame, with a false header.
            let mut stream = vec![1, 2, 0xFF, 0xFB, 0x90, 9, 9, 9, 9, 9];
            stream.extend(frames(header, len, 5));
            for size in [1, 7, 100, stream.len()] {
                let (mut data, mut found) = (vec![], 0);
                for part in stream.chunks(size) {
                    data.extend_from_slice(part);
                    while let Some((frame, bytes)) = next_frame(&mut data) {
                        assert_eq!(
                            (frame.len, bytes.len(), &bytes[..7]),
                            (len, len, &header[..])
                        );
                        found += 1;
                    }
                }
                // The last one waits for the header behind it.
                assert_eq!(found, 4);
            }
        }
    }

    /// Serves one connection: `body` over and over, or once and then silence. The result arrives
    /// when the client hangs up.
    fn serve(body: Vec<u8>, endless: bool) -> (String, std::sync::mpsc::Receiver<()>) {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n");
            while stream.write_all(&body).is_ok() && endless {}
            while stream.read(&mut [0; 64]).is_ok_and(|n| n > 0) {}
            let _ = tx.send(());
        });
        (url, rx)
    }

    #[test]
    fn gives_up_on_unknown_and_silent_streams() {
        let limit = Duration::from_secs(1);
        let patience = Duration::from_secs(5);
        // An endless unknown format, and a server that never sends any sound.
        for (body, endless) in [(vec![0; 4096], true), (vec![], false)] {
            let (url, hung_up) = serve(body, endless);
            assert!(open_within(&url, limit).is_err());
            hung_up.recv_timeout(patience).unwrap();
        }
        // Silence in mid-stream ends the connection although the source is still held.
        let (url, hung_up) = serve(frames(MP3, 417, 20), false);
        let held = open_within(&url, limit).unwrap();
        hung_up.recv_timeout(patience).unwrap();
        drop(held);
    }

    /// Opens every bundled station without playing it.
    #[test]
    #[ignore = "network"]
    fn reads_the_bundled_stations() {
        let stations = crate::stations::load();
        let failed: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = stations
                .iter()
                .filter(|s| !s.stream_url.contains(".m3u8"))
                .map(|s| (s, scope.spawn(|| open(&s.stream_url).is_ok())))
                .collect();
            threads
                .into_iter()
                .filter_map(|(s, t)| (!t.join().unwrap()).then_some((&s.name, &s.stream_url)))
                .collect()
        });
        println!("left to Windows: {failed:?}");
        assert!(failed.len() < 10);
    }
}
