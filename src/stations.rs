//! Station catalogue: bundled ../stations/*.json, disk cache, network refresh.
use crate::prefs::{data_dir, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;
use ureq::{
    tls::{RootCerts, TlsConfig, TlsProvider},
    Agent,
};

pub const REGIONS: [&str; 8] = [
    "Albania",
    "Bosnia",
    "Bulgaria",
    "Croatia",
    "Greece",
    "Macedonia",
    "Montenegro",
    "Serbia",
];

/// Same order as REGIONS.
const BUNDLED: [&str; 8] = [
    include_str!("../stations/albania.json"),
    include_str!("../stations/bosnia.json"),
    include_str!("../stations/bulgaria.json"),
    include_str!("../stations/croatia.json"),
    include_str!("../stations/greece.json"),
    include_str!("../stations/macedonia.json"),
    include_str!("../stations/montenegro.json"),
    include_str!("../stations/serbia.json"),
];

const REMOTE: &str = "https://raw.githubusercontent.com/BeliVukOF/BalkanRadio/main/stations";
const CACHE: &str = "stations.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub name: String,
    pub stream_url: String,
    pub region: String,
}

/// Cached list, or the bundled one. Never empty, never touches the network.
pub fn load() -> Vec<Station> {
    let cache = data_dir()
        .and_then(|dir| std::fs::read(dir.join(CACHE)))
        .unwrap_or_default();
    REGIONS
        .iter()
        .zip(BUNDLED)
        .flat_map(|(region, bundled)| {
            let cached = parse(region, &cache);
            if cached.is_empty() {
                parse(region, bundled.as_bytes())
            } else {
                cached
            }
        })
        .collect()
}

/// Blocking: call from a thread. Merges into `existing` and writes the cache; a region that
/// fails keeps its entries. The bool is true only when every region came back.
pub fn refresh(existing: Vec<Station>) -> (Vec<Station>, bool) {
    let fetched = std::thread::scope(|scope| {
        let threads = REGIONS.map(|region| scope.spawn(move || fetch(region)));
        threads.map(|thread| thread.join().ok().flatten().unwrap_or_default())
    });
    if fetched.iter().all(Vec::is_empty) {
        return (existing, false);
    }
    let complete = fetched.iter().all(|stations| !stations.is_empty());
    let merged = merge(existing, fetched);
    // A failed cache write must never cost the user the fresh list.
    if let (Ok(dir), Ok(json)) = (data_dir(), serde_json::to_vec(&merged)) {
        let _ = write_atomic(&dir.join(CACHE), &json);
    }
    (merged, complete)
}

fn merge(existing: Vec<Station>, fetched: [Vec<Station>; 8]) -> Vec<Station> {
    REGIONS
        .iter()
        .zip(fetched)
        .flat_map(|(region, fresh)| {
            if fresh.is_empty() {
                existing
                    .iter()
                    .filter(|s| s.region == *region)
                    .cloned()
                    .collect()
            } else {
                fresh
            }
        })
        .collect()
}

/// The Windows TLS stack and certificate store (ureq defaults to rustls).
pub fn tls() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

/// HTTP client whose timeout covers the whole request.
pub fn http(timeout: Duration) -> Agent {
    Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn fetch(region: &str) -> Option<Vec<Station>> {
    let url = format!("{REMOTE}/{}.json", region.to_lowercase());
    let mut response = http(Duration::from_secs(10)).get(url).call().ok()?;
    Some(parse(region, &response.body_mut().read_to_vec().ok()?))
}

/// The valid stations of one region; one bad entry does not cost the others.
fn parse(region: &str, json: &[u8]) -> Vec<Station> {
    let items: Vec<serde_json::Value> = serde_json::from_slice(json).unwrap_or_default();
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Station>(item).ok())
        .filter(|s| s.region == region && is_name(&s.name) && is_http(&s.stream_url))
        // Two entries with the same stream are the same station.
        .filter(|s| seen.insert(s.stream_url.clone()))
        .collect()
}

/// An absurdly long name would stall the text layout.
fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 100
}

fn is_http(url: &str) -> bool {
    url.parse::<ureq::http::Uri>().is_ok_and(|uri| {
        matches!(uri.scheme_str(), Some("http" | "https"))
            && uri.host().is_some_and(|host| !host.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> Vec<Station> {
        REGIONS
            .iter()
            .zip(BUNDLED)
            .flat_map(|(r, json)| parse(r, json.as_bytes()))
            .collect()
    }

    #[test]
    fn every_bundled_entry_is_valid() {
        let entries: usize = BUNDLED
            .iter()
            .map(|json| {
                serde_json::from_str::<Vec<serde_json::Value>>(json)
                    .unwrap()
                    .len()
            })
            .sum();
        assert_eq!(bundled().len(), entries);
    }

    #[test]
    fn parse_drops_only_bad_entries() {
        let json = br#"[
            {"name":"Ok","streamUrl":"http://a.b:8000/;*.mp3","region":"Serbia"},
            {"name":"Again","streamUrl":"http://a.b:8000/;*.mp3","region":"Serbia"},
            {"name":" ","streamUrl":"http://a.b/1","region":"Serbia"},
            {"name":"File","streamUrl":"file:///c:/x","region":"Serbia"},
            {"name":"Junk","streamUrl":"http://","region":"Serbia"},
            {"name":"Elsewhere","streamUrl":"http://a.b/2","region":"Greece"},
            {"name":5}, 7]"#;
        let names: Vec<_> = parse("Serbia", json).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Ok"]);
        assert!(parse("Serbia", b"<html>").is_empty());
        assert!(is_name(&"š".repeat(100)) && !is_name(&"š".repeat(101)));
    }

    #[test]
    fn merge_keeps_failed_regions() {
        let before = bundled();
        let mut fetched: [Vec<Station>; 8] = Default::default();
        let fresh = Station {
            name: "New".into(),
            stream_url: "http://n".into(),
            region: "Serbia".into(),
        };
        fetched[7] = vec![fresh.clone()];
        let after = merge(before.clone(), fetched);
        let others = |list: &[Station]| {
            list.iter()
                .filter(|s| s.region != "Serbia")
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&after), others(&before));
        assert_eq!(after.last(), Some(&fresh));
        assert_eq!(after.len(), others(&before).len() + 1);
    }

    /// Needs BALKAN_RADIO_DATA pointing at a temp dir.
    #[test]
    #[ignore = "network"]
    fn live_refresh_and_cache() {
        let dir = std::env::var_os("BALKAN_RADIO_DATA").expect("set BALKAN_RADIO_DATA");
        let (list, complete) = refresh(load());
        println!("{} stations, complete: {complete}", list.len());
        assert!(complete);
        assert_eq!(load(), list);
        std::fs::write(std::path::Path::new(&dir).join(CACHE), "{corrupt").unwrap();
        assert_eq!(load(), bundled());
    }
}
