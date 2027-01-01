//! Finds, downloads and starts a newer installer from the project's GitHub releases.
use crate::stations::http;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const LATEST: &str = "https://api.github.com/repos/BeliVukOF/BalkanRadio-Desktop/releases/latest";
/// The installer runs as administrator, so it may come from nowhere else.
const DOWNLOADS: &str = "https://github.com/BeliVukOF/BalkanRadio-Desktop/releases/download/";
const MAX_SIZE: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    /// Lower-case hex, computed by GitHub when the release was uploaded.
    sha256: String,
    size: u64,
}

#[cfg(any(test, debug_assertions))]
impl Update {
    pub fn for_test(version: &str) -> Self {
        Self {
            version: version.into(),
            url: String::new(),
            sha256: String::new(),
            size: 0,
        }
    }
}

/// Debug builds can test against a local server.
fn sources() -> (String, String) {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("BALKAN_RADIO_UPDATES") {
        return (format!("{base}/latest"), base);
    }
    (LATEST.into(), DOWNLOADS.into())
}

/// Blocking. Ok(None): this is the newest version.
pub fn check() -> Result<Option<Update>, ()> {
    let (latest, downloads) = sources();
    let mut response = http(Duration::from_secs(10))
        .get(latest)
        .call()
        .map_err(drop)?;
    let json = response.body_mut().read_to_vec().map_err(drop)?;
    let release = serde_json::from_slice(&json).map_err(drop)?;
    let update = parse(&release, &downloads).ok_or(())?;
    let newer = numbers(&update.version) > numbers(env!("CARGO_PKG_VERSION"));
    Ok(newer.then_some(update))
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|n| n.parse().ok()).collect();
    parts?.try_into().ok()
}

fn parse(release: &Value, downloads: &str) -> Option<Update> {
    let version = release["tag_name"].as_str()?.trim_start_matches('v');
    numbers(version)?;
    let name = format!("BalkanRadio-Setup-{version}.exe");
    let asset = release["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == *name)?;
    let url = asset["browser_download_url"].as_str()?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    let size = asset["size"].as_u64()?;
    (url.starts_with(downloads) && sha256.len() == 64 && size <= MAX_SIZE).then(|| Update {
        version: version.into(),
        url: url.into(),
        sha256: sha256.to_ascii_lowercase(),
        size,
    })
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut hash = [0; 32];
    // SAFETY: both buffers are valid for the call, which keeps neither.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }
        .is_ok()
        .then(|| hash.iter().map(|b| format!("{b:02x}")).collect())
}

/// Blocking. Reports whole percents; None when anything about the file is not as announced.
pub fn download(update: &Update, mut progress: impl FnMut(u8)) -> Option<PathBuf> {
    let agent = http(Duration::from_secs(15 * 60));
    let response = agent.get(&update.url).call().ok()?;
    let mut body = response.into_body().into_reader().take(update.size + 1);
    let (mut data, mut chunk, mut shown) = (vec![], vec![0; 64 * 1024], 0);
    loop {
        let read = body.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);
        let percent = (data.len() as u64 * 100 / update.size.max(1)).min(100) as u8;
        if percent != shown {
            shown = percent;
            progress(percent);
        }
    }
    if sha256(&data)? != update.sha256 {
        return None;
    }
    let path = std::env::temp_dir().join(format!("BalkanRadio-Setup-{}.exe", update.version));
    std::fs::write(&path, data).ok()?;
    Some(path)
}

/// Starts the installer, which asks for permission, closes this app and opens the new one.
/// When the user declines, nothing happens and the app keeps running.
pub fn install(setup: &Path) -> bool {
    let (file, args) = (
        HSTRING::from(setup),
        w!("/SILENT /SP- /NORESTART /RELAUNCH=1"),
    );
    // SAFETY: plain strings that outlive the call.
    let result = unsafe { ShellExecuteW(None, w!("open"), &file, args, None, SW_SHOWNORMAL) };
    // Documented: anything above 32 is success.
    result.0 as usize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, url: &str) -> Value {
        let name = format!("BalkanRadio-Setup-{}.exe", tag.trim_start_matches('v'));
        json!({"tag_name": tag, "assets": [
            {"name": "notes.txt"},
            {"name": name, "size": 3, "browser_download_url": url,
             "digest": format!("sha256:{}", sha256(b"abc").unwrap())},
        ]})
    }

    #[test]
    fn only_trusted_releases_count() {
        let good = format!("{DOWNLOADS}v1.10.0/BalkanRadio-Setup-1.10.0.exe");
        let update = parse(&release("v1.10.0", &good), DOWNLOADS).unwrap();
        assert_eq!((update.version.as_str(), update.size), ("1.10.0", 3));
        for bad in [
            release(
                "v1.10.0",
                "https://example.com/BalkanRadio-Setup-1.10.0.exe",
            ),
            release("v1.10", &good),
            release("v1.10.0\\..\\x", &good),
            json!({"tag_name": "v1.10.0", "assets": []}),
            json!({"message": "API rate limit exceeded"}),
        ] {
            assert_eq!(parse(&bad, DOWNLOADS), None);
        }
        let mut unsigned = release("v1.10.0", &good);
        unsigned["assets"][1]["digest"] = Value::Null;
        assert_eq!(parse(&unsigned, DOWNLOADS), None);
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(numbers("1.10.0") > numbers("1.9.9"));
        assert!(numbers("2.0.0") > numbers("1.99.99"));
        assert_eq!(numbers("1.0"), None);
        assert!(numbers(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn hashes_like_everyone_else() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").as_deref(), Some(abc));
    }

    #[test]
    fn a_changed_file_is_refused() {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for body in ["abc", "abd", "abcd"] {
                let (mut stream, _) = server.accept().unwrap();
                let _ = stream.read(&mut [0; 2048]);
                let _ = write!(stream, "HTTP/1.0 200 OK\r\n\r\n{body}");
            }
        });
        let update = Update {
            version: format!("0.0.{}", std::process::id()),
            url,
            sha256: sha256(b"abc").unwrap(),
            size: 3,
        };
        let mut last = 0;
        let path = download(&update, |percent| last = percent).unwrap();
        assert_eq!(
            (std::fs::read(&path).unwrap(), last),
            (b"abc".to_vec(), 100)
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(download(&update, |_| {}), None);
        assert_eq!(download(&update, |_| {}), None);
    }

    #[test]
    #[ignore = "network"]
    fn reads_the_real_release() {
        assert!(check().is_ok());
    }
}
